// SPDX-License-Identifier: GPL-3.0-or-later

//! Interrupts and errors of the processor.
//!
//! The processor finds the code for each interrupt in tables. This file makes
//! the tables, and has the code that all interrupts go through.

use core::arch::{asm, naked_asm};
use core::mem::size_of;

use super::processor::{address, page_fault_address};
use super::{stop_with_error, timer};

/// The number of interrupts of the processor.
const COUNT: usize = 256;

/// The number of the interrupt from the timer. The processor uses the numbers
/// below 32 for its errors.
pub(super) const TIMER: u64 = 32;
/// The number of an interrupt that the interrupt controller withdrew.
pub(super) const NOTHING: u64 = 255;

/// The places in `SEGMENTS`, as the processor counts them: in bytes.
const KERNEL_CODE: u16 = 0x08;
const KERNEL_DATA: u16 = 0x10;
const TASK: u16 = 0x18;

/// The size of the code for one interrupt in `entries`.
const ENTRY_SIZE: u64 = 16;

/// The errors that must work also when the stack is not usable: interrupt that
/// cannot be masked, double fault and machine check.
const WITH_ERROR_STACK: [usize; 3] = [2, 8, 18];

/// The errors of the processor that have a simple name.
const NAMES: [(u64, &str); 10] = [
    (0, "division by zero"),
    (1, "debug"),
    (2, "interrupt that cannot be masked"),
    (3, "breakpoint"),
    (6, "invalid instruction"),
    (8, "double fault: the stack is possibly too long"),
    (12, "stack segment fault"),
    (13, "general protection fault"),
    (17, "address is not aligned"),
    (18, "machine check"),
];

/// The registers of the code that was interrupted. The processor writes the
/// last five, and `common` the others.
#[repr(C)]
struct Frame {
    general: [u64; 15],
    number: u64,
    error: u64,
    instruction: u64,
    code_segment: u64,
    flags: u64,
    stack: u64,
    stack_segment: u64,
}

/// The table with the stacks for interrupts (TSS).
#[repr(C, packed(4))]
struct Task {
    reserved: u32,
    stacks: [u64; 3],
    reserved_2: u64,
    error_stacks: [u64; 7],
    reserved_3: u64,
    reserved_4: u16,
    ports: u16,
}

/// The size of a table and its address, for the instructions that load it.
#[repr(C, packed)]
struct Pointer {
    limit: u16,
    address: u64,
}

impl Pointer {
    fn new<T>(table: *const T) -> Self {
        let last = size_of::<T>().saturating_sub(1);
        Self {
            limit: u16::try_from(last).unwrap_or(u16::MAX),
            address: address(table),
        }
    }
}

// Only `start` writes these tables, one time and before their first use. After
// this, only the processor reads them.
static mut TASKS: Task = Task {
    reserved: 0,
    stacks: [0; 3],
    reserved_2: 0,
    error_stacks: [0; 7],
    reserved_3: 0,
    reserved_4: 0,
    ports: 0,
};
static mut SEGMENTS: [u64; 5] = [0; 5];
static mut INTERRUPTS: [[u64; 2]; COUNT] = [[0; 2]; COUNT];

unsafe extern "C" {
    /// The end of the stack for errors. `kernel.ld` defines it.
    static error_stack_end: u8;
}

/// Loads the tables of the kernel. After this, an error of the processor is a
/// kernel error with a text, and not a restart of the machine.
pub(super) fn start() {
    load_segments();
    load_interrupts();
}

fn load_segments() {
    let task = &raw mut TASKS;
    let error_stack = address(&raw const error_stack_end);
    let size = size_of::<Task>();
    // SAFETY: No other code uses the table now.
    unsafe {
        task.write(Task {
            reserved: 0,
            stacks: [0; 3],
            reserved_2: 0,
            error_stacks: [error_stack, 0, 0, 0, 0, 0, 0],
            reserved_3: 0,
            reserved_4: 0,
            // Behind the end of the table: a program cannot use any port.
            ports: u16::try_from(size).unwrap_or(u16::MAX),
        });
    }

    let base = address(task);
    let limit = u64::try_from(size.saturating_sub(1)).unwrap_or(0);
    let segments = &raw mut SEGMENTS;
    // SAFETY: No other code uses the table now.
    unsafe {
        segments.write([
            0,
            0x00af_9b00_0000_ffff, // Code of the kernel, 64 bits
            0x00cf_9300_0000_ffff, // Data of the kernel
            limit | (base & 0xff_ffff) << 16 | 0x89 << 40 | (base >> 24 & 0xff) << 56,
            base >> 32,
        ]);
    }

    let pointer = Pointer::new(segments);
    // SAFETY: The table has correct entries at the places that are loaded, and
    // it stays in memory. The code continues at the next instruction.
    unsafe {
        asm!(
            "lgdt [{pointer}]",
            "push {code}",
            "lea {next}, [rip + 2f]",
            "push {next}",
            "retfq",
            "2:",
            "mov ds, {data:x}",
            "mov es, {data:x}",
            "mov ss, {data:x}",
            "ltr {task:x}",
            pointer = in(reg) &raw const pointer,
            code = in(reg) u64::from(KERNEL_CODE),
            next = out(reg) _,
            data = in(reg) KERNEL_DATA,
            task = in(reg) TASK,
        );
    }
}

fn load_interrupts() {
    let first: u64;
    // SAFETY: The instruction only calculates an address.
    unsafe {
        asm!("lea {}, [rip + {}]", out(reg) first, sym entries, options(nomem, nostack, preserves_flags));
    }
    let mut table = [[0; 2]; COUNT];
    let mut code = first;
    for (number, entry) in table.iter_mut().enumerate() {
        let stack = u64::from(WITH_ERROR_STACK.contains(&number));
        *entry = [
            code & 0xffff
                | u64::from(KERNEL_CODE) << 16
                | stack << 32
                | 0x8e << 40
                | (code >> 16 & 0xffff) << 48,
            code >> 32,
        ];
        code = code.wrapping_add(ENTRY_SIZE);
    }
    let interrupts = &raw mut INTERRUPTS;
    // SAFETY: No other code uses the table now.
    unsafe { interrupts.write(table) }
    let pointer = Pointer::new(interrupts);
    // SAFETY: Each entry of the table points to code in `entries`, and the
    // table stays in memory.
    unsafe {
        asm!("lidt [{}]", in(reg) &raw const pointer, options(readonly, nostack, preserves_flags));
    }
}

/// The code for each interrupt, 16 bytes for each one. The processor gives an
/// error number only for some errors, so the others add a zero.
#[unsafe(naked)]
extern "C" fn entries() {
    naked_asm!(
        ".set number, 0",
        ".rept {count}",
        ".balign {size}, 0xcc",
        ".if (number != 8) && (number < 10 || number > 14) && (number != 17) && (number != 21) && (number != 29) && (number != 30)",
        "pushq $0",
        ".endif",
        "pushq $number",
        "jmp {common}",
        ".set number, number + 1",
        ".endr",
        count = const COUNT,
        size = const ENTRY_SIZE,
        common = sym common,
        options(att_syntax),
    )
}

/// Saves all registers, calls `interrupt`, and continues the code that was
/// interrupted.
#[unsafe(naked)]
extern "C" fn common() {
    naked_asm!(
        "push rax", "push rbx", "push rcx", "push rdx", "push rsi",
        "push rdi", "push rbp", "push r8", "push r9", "push r10",
        "push r11", "push r12", "push r13", "push r14", "push r15",
        "cld",
        "mov rdi, rsp",
        "call {interrupt}",
        "pop r15", "pop r14", "pop r13", "pop r12", "pop r11",
        "pop r10", "pop r9", "pop r8", "pop rbp", "pop rdi",
        "pop rsi", "pop rdx", "pop rcx", "pop rbx", "pop rax",
        "add rsp, 16", // The number and the error
        "iretq",
        interrupt = sym interrupt,
    )
}

extern "C" fn interrupt(frame: &Frame) {
    match frame.number {
        TIMER => timer::interrupt(),
        // The interrupt controller withdrew an interrupt. There is nothing to
        // do, also no answer to the controller.
        NOTHING => {}
        _ => error(frame),
    }
    #[cfg(feature = "tests")]
    super::tests::change_registers();
}

/// Writes the error of the processor to the log and stops the kernel.
fn error(frame: &Frame) -> ! {
    let place = frame.instruction;
    if frame.number == 14 {
        let address = page_fault_address();
        let action = match frame.error {
            error if error & 1 << 4 != 0 => "run code at",
            error if error & 1 << 1 != 0 => "write to",
            _ => "read from",
        };
        stop_with_error(format_args!(
            "page fault: the instruction at {place:#x} cannot {action} {address:#x}"
        ));
    }
    let name = NAMES
        .iter()
        .find(|(number, _)| *number == frame.number)
        .map_or("interrupt without a name", |(_, name)| name);
    stop_with_error(format_args!(
        "{name} (interrupt {}, error {:#x}) at the instruction {place:#x}",
        frame.number, frame.error
    ))
}
