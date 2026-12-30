// SPDX-License-Identifier: GPL-3.0-or-later

//! Interrupts and errors of the processor.
//!
//! The processor finds the code for each interrupt in tables. This file makes
//! the tables, and has the code that all interrupts go through.

use core::arch::{asm, naked_asm};
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use kernel_logic::kernel::{Context, General, INTERRUPTS as DEVICES};
use messages::Fault;

use super::processor::{
    address, page_fault_address, read_register, wait_for_interrupt, write_register,
};
use super::{programs, stop_with_error, timer};

/// The number of interrupts of the processor.
const COUNT: usize = 256;

/// The number of the interrupt from the timer. The processor uses the numbers
/// below 32 for its errors.
pub(super) const TIMER: u64 = 32;
/// The number of the first interrupt for devices.
pub(super) const FIRST_DEVICE: u64 = 33;
/// The number of an interrupt that the interrupt controller withdrew.
pub(super) const NOTHING: u64 = 255;

/// The number in the frame of a kernel call. No interrupt has it.
const CALL: u64 = 256;

/// The places in `SEGMENTS`, as the processor counts them: in bytes. The two
/// lowest bits of a segment for programs are 1.
const KERNEL_CODE: u16 = 0x08;
const KERNEL_DATA: u16 = 0x10;
const PROGRAM_DATA: u16 = 0x18 | PROGRAM;
const PROGRAM_CODE: u16 = 0x20 | PROGRAM;
const TASK: u16 = 0x28;
const PROGRAM: u16 = 0b11;

/// The registers for the instruction `syscall`.
const FUNCTIONS: u32 = 0xc000_0080;
const CALL_SEGMENTS: u32 = 0xc000_0081;
const CALL_ENTRY: u32 = 0xc000_0082;
const CALL_FLAGS: u32 = 0xc000_0084;
/// In `FUNCTIONS`: the processor has the instruction `syscall`.
const CALLS: u64 = 1;
/// The flags that the processor clears for a kernel call. The most important one
/// permits interrupts.
const CLEARED_FLAGS: u64 = 0x4_7700;

/// The size of the code for one interrupt in `entries`.
const ENTRY_SIZE: u64 = 16;

/// The errors that must work also when the stack is not usable: interrupt that
/// cannot be masked, double fault and machine check.
const WITH_ERROR_STACK: [usize; 3] = [2, 8, 18];

/// The error for an address that the code cannot use, and two bits of its error
/// number.
const PAGE_FAULT: u64 = 14;
const WRITE: u64 = 1 << 1;
const RUN: u64 = 1 << 4;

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
/// last five, and `common` the general ones.
#[repr(C)]
#[derive(Default)]
pub(super) struct Frame {
    general: General,
    number: u64,
    error: u64,
    instruction: u64,
    code_segment: u64,
    flags: u64,
    stack: u64,
    stack_segment: u64,
}

impl Frame {
    /// Returns the registers of a program.
    pub(super) const fn context(&self) -> Context {
        Context {
            general: self.general,
            instruction: self.instruction,
            flags: self.flags,
            stack: self.stack,
        }
    }

    /// Sets the registers for the program that runs next.
    pub(super) fn set_context(&mut self, context: Context) {
        *self = Self {
            general: context.general,
            number: 0,
            error: 0,
            instruction: context.instruction,
            code_segment: PROGRAM_CODE.into(),
            flags: context.flags,
            stack: context.stack,
            stack_segment: PROGRAM_DATA.into(),
        };
    }

    /// Returns the address of the instruction that was interrupted.
    pub(super) const fn instruction(&self) -> u64 {
        self.instruction
    }

    fn is_program(&self) -> bool {
        self.code_segment & u64::from(PROGRAM) == PROGRAM.into()
    }
}

/// Why the kernel works for a program.
#[derive(Clone, Copy)]
pub(super) enum Event {
    /// The program did a kernel call.
    Call,
    /// The program did something that is not permitted, possibly at this
    /// address.
    Fault(Fault, Option<u64>),
    /// The interrupt of the timer came.
    Timer,
    /// The interrupt of the device with this number came.
    Device(usize),
}

/// The interrupts that came while no program was ready.
pub(super) struct Waiting {
    pub(super) timer: bool,
    devices: u32,
}

impl Waiting {
    /// Returns the numbers of the devices.
    pub(super) fn devices(&self) -> impl Iterator<Item = usize> + use<> {
        let devices = self.devices;
        (0..DEVICES).filter(move |number| devices >> number & 1 != 0)
    }
}

const _: () = assert!(DEVICES == 32, "each device needs a bit");

// An interrupt sets these while the kernel waits.
static TIMER_CAME: AtomicBool = AtomicBool::new(false);
static DEVICES_CAME: AtomicU32 = AtomicU32::new(0);

/// Waits for an interrupt, and returns all that came since the last call.
pub(super) fn wait() -> Waiting {
    wait_for_interrupt();
    Waiting {
        timer: TIMER_CAME.swap(false, Ordering::Relaxed),
        devices: DEVICES_CAME.swap(0, Ordering::Relaxed),
    }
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
static mut SEGMENTS: [u64; 7] = [0; 7];
static mut INTERRUPTS: [[u64; 2]; COUNT] = [[0; 2]; COUNT];

/// `call` keeps the stack of the program here for a short time.
static mut PROGRAM_STACK: u64 = 0;

unsafe extern "C" {
    /// The end of the stack. `kernel.ld` defines it.
    static stack_end: u8;
    /// The end of the stack for errors. `kernel.ld` defines it.
    static error_stack_end: u8;
}

/// Loads the tables of the kernel. After this, an error of the processor is a
/// kernel error with a text, and not a restart of the machine.
pub(super) fn start() {
    load_segments();
    load_interrupts();
    load_calls();
}

fn load_segments() {
    let task = &raw mut TASKS;
    let error_stack = address(&raw const error_stack_end);
    let size = size_of::<Task>();
    // SAFETY: No other code uses the table now.
    unsafe {
        task.write(Task {
            reserved: 0,
            stacks: [address(&raw const stack_end), 0, 0],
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
            0x00cf_f300_0000_ffff, // Data of a program
            0x00af_fb00_0000_ffff, // Code of a program, 64 bits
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

/// Permits the instruction `syscall`.
fn load_calls() {
    let entry: u64;
    // SAFETY: The instruction only calculates an address.
    unsafe {
        asm!("lea {}, [rip + {}]", out(reg) entry, sym call, options(nomem, nostack, preserves_flags));
    }
    // SAFETY: Each processor with 64 bits has this register.
    let functions = unsafe { read_register(FUNCTIONS) };
    for (register, value) in [
        // The processor calculates the segments for the data from this one.
        (CALL_SEGMENTS, u64::from(KERNEL_CODE) << 32),
        (CALL_ENTRY, entry),
        (CALL_FLAGS, CLEARED_FLAGS),
        (FUNCTIONS, functions | CALLS),
    ] {
        // SAFETY: Each processor with 64 bits has these registers. The code of
        // the entry selects the stack of the kernel.
        unsafe { write_register(register, value) }
    }
}

/// The start of each kernel call. The processor puts the address of the next
/// instruction into `rcx` and the flags into `r11`, and does not change the
/// stack. This code makes the same frame as an interrupt.
#[unsafe(naked)]
extern "C" fn call() {
    naked_asm!(
        "mov [rip + {program_stack}], rsp",
        "lea rsp, [rip + stack_end]",
        "push {data}",
        "push [rip + {program_stack}]",
        "push r11",
        "push {code}",
        "push rcx",
        "push 0",
        "push {number}",
        "jmp {common}",
        program_stack = sym PROGRAM_STACK,
        data = const PROGRAM_DATA,
        code = const PROGRAM_CODE,
        number = const CALL,
        common = sym common,
    )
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

/// Saves all registers, calls `interrupt`, and continues with the registers of
/// the frame. They can be those of a different program.
#[unsafe(naked)]
extern "C" fn common() {
    naked_asm!(
        "push rax", "push rbx", "push rcx", "push rdx", "push rsi",
        "push rdi", "push rbp", "push r8", "push r9", "push r10",
        "push r11", "push r12", "push r13", "push r14", "push r15",
        "cld",
        "mov rdi, rsp",
        "call {interrupt}",
        "mov rdi, rsp",
        "jmp {leave}",
        interrupt = sym interrupt,
        leave = sym leave,
    )
}

/// Loads all registers from a frame, and continues there.
#[unsafe(naked)]
pub(super) extern "C" fn leave(frame: &Frame) -> ! {
    naked_asm!(
        "mov rsp, rdi",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rbp",
        "pop rdi",
        "pop rsi",
        "pop rdx",
        "pop rcx",
        "pop rbx",
        "pop rax",
        "add rsp, 16", // The number and the error
        "iretq",
    )
}

extern "C" fn interrupt(frame: &mut Frame) {
    if let Some(event) = event(frame) {
        if frame.is_program() {
            programs::enter(frame, event);
        } else {
            keep(event, frame);
        }
    }
    #[cfg(feature = "tests")]
    super::tests::change_registers();
}

/// Finds the reason for the frame. Returns `None` when there is nothing to do.
fn event(frame: &Frame) -> Option<Event> {
    match frame.number {
        CALL => Some(Event::Call),
        TIMER => {
            timer::interrupt();
            Some(Event::Timer)
        }
        // The interrupt controller withdrew an interrupt. It expects no answer.
        NOTHING => None,
        number if number >= FIRST_DEVICE => {
            timer::end_interrupt();
            let device = usize::try_from(number.wrapping_sub(FIRST_DEVICE)).ok()?;
            // A device can have a wrong setting. This does not stop the kernel.
            (device < DEVICES).then_some(Event::Device(device))
        }
        number => {
            let error = usize::try_from(number).ok()?;
            if !frame.is_program() || WITH_ERROR_STACK.contains(&error) {
                stop_with_processor_error(frame);
            }
            Some(fault(frame))
        }
    }
}

/// Finds what a program did that is not permitted.
fn fault(frame: &Frame) -> Event {
    if frame.number == PAGE_FAULT {
        let fault = match frame.error {
            error if error & RUN != 0 => Fault::Run,
            error if error & WRITE != 0 => Fault::Write,
            _ => Fault::Read,
        };
        return Event::Fault(fault, Some(page_fault_address()));
    }
    let number = u8::try_from(frame.number).unwrap_or(u8::MAX);
    Event::Fault(Fault::Instruction(number), None)
}

/// Keeps an interrupt that came while the kernel waited.
fn keep(event: Event, frame: &Frame) {
    match event {
        Event::Timer => TIMER_CAME.store(true, Ordering::Relaxed),
        Event::Device(number) => {
            DEVICES_CAME.fetch_or(1 << number, Ordering::Relaxed);
        }
        // The kernel does no kernel calls.
        Event::Call | Event::Fault(..) => stop_with_processor_error(frame),
    }
}

/// Writes the error of the processor to the log and stops the kernel.
fn stop_with_processor_error(frame: &Frame) -> ! {
    let place = frame.instruction;
    if frame.number == PAGE_FAULT {
        let address = page_fault_address();
        let action = match frame.error {
            error if error & RUN != 0 => "run code at",
            error if error & WRITE != 0 => "write to",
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
