// SPDX-License-Identifier: GPL-3.0-or-later

//! The tests of the test kernel. They check rules that a user cannot see from
//! outside. `xtask/tests/system.rs` starts them and reads their results.

use core::arch::{asm, naked_asm};
use core::hint::black_box;

use kernel_logic::clock::SECOND;

use super::memory::Memory;
use super::processor::{address, map_address, pointer};
use super::serial::log;
use super::timer::{self, Timer};
use super::{Ready, StartError, clock, processor, programs, stop_with_error};

/// The test that this start does.
#[derive(Clone, Copy)]
enum Test {
    BadInstruction,
    LongStack,
    Map,
    NewPages,
    NoLauncher,
    Panic,
    Registers,
    RunData,
    Time,
    Timer,
    WriteCode,
    WriteConstant,
}

impl Test {
    /// Reads the name of the test from the command line.
    fn selected(line: &str) -> Self {
        match line.trim_start_matches("test=") {
            "bad-instruction" => Self::BadInstruction,
            "long-stack" => Self::LongStack,
            "map" => Self::Map,
            "new-pages" => Self::NewPages,
            "no-launcher" => Self::NoLauncher,
            "panic" => Self::Panic,
            "registers" => Self::Registers,
            "run-data" => Self::RunData,
            "time" => Self::Time,
            "timer" => Self::Timer,
            "write-code" => Self::WriteCode,
            "write-constant" => Self::WriteConstant,
            _ => stop_with_error(format_args!("there is no test with the name {line:?}")),
        }
    }
}

/// A constant with addresses, which the linker puts into its own section.
static CONSTANT: [&str; 2] = ["a", "b"];
static mut DATA: [u8; 16] = [0xc3; 16]; // The instruction `ret`

/// Does one test and stops. A test without a kernel error writes "TEST PASSED".
#[expect(clippy::panic, reason = "a test checks the panic")]
pub(super) fn run(ready: Ready) -> StartError {
    let Ready {
        memory,
        timer,
        files,
    } = ready;
    match Test::selected(files.command_line()) {
        Test::BadInstruction => {
            // SAFETY: `ud2` has only one effect: the processor calls the error
            // handler, which does not return.
            unsafe { asm!("ud2", options(nomem, nostack)) }
        }
        Test::LongStack => {
            let depth = fill_stack(1);
            log!("the stack has no end: {depth}");
        }
        Test::Map => check_map(&memory),
        Test::NewPages => check_new_pages(memory),
        Test::NoLauncher => return programs::start(memory, timer, &files),
        Test::Panic => panic!("the test asked for a panic"),
        Test::Registers => {
            timer.set(SECOND / 1000);
            if keeps_registers() == 0 {
                stop_with_error(format_args!("the interrupt changed a register"));
            }
        }
        Test::RunData => {
            // SAFETY: The data is the instruction `ret`. If the processor runs
            // it, the test continues and then fails.
            unsafe { asm!("call {}", in(reg) &raw const DATA) }
            stop_with_error(format_args!("the processor ran data"));
        }
        Test::Time => {
            log!("2 seconds start");
            timer.wait_until(clock::now().saturating_add(2 * SECOND));
            log!("2 seconds end");
        }
        Test::Timer => check_timer(&timer),
        Test::WriteCode => {
            let code: *mut u8 = pointer(address(&raw const super::memory::code_start));
            write_and_fail(code);
        }
        Test::WriteConstant => write_and_fail((&raw const CONSTANT).cast_mut().cast()),
    }
    log!("TEST PASSED");
    processor::stop()
}

fn write_and_fail(place: *mut u8) {
    // SAFETY: The kernel can read its code and its constants.
    let value = unsafe { place.read_volatile() };
    // SAFETY: The value does not change, so the kernel stays correct if the
    // processor permits the write.
    unsafe { place.write_volatile(value) }
    stop_with_error(format_args!("the processor permitted the write"));
}

/// Waits for the timer in a loop that does not stop the processor. Only an
/// interrupt can end this loop.
fn check_timer(timer: &Timer) {
    for time in [1_000_000, 5_000_000, 20_000_000] {
        let before = timer::interrupts();
        let start = clock::now();
        timer.set(time);
        // SAFETY: The kernel has code for each interrupt.
        unsafe { asm!("sti", options(nomem, nostack)) }
        while timer::interrupts() == before {}
        // SAFETY: Without interrupts, the kernel works as before.
        unsafe { asm!("cli", options(nomem, nostack)) }
        let real = clock::now().saturating_sub(start);
        log!("asked for {time} ns, interrupt after {real} ns");
        // The computer can stop the virtual machine for some time. Then the
        // interrupt is late, or the measured speed of the timer is too low and
        // the interrupt is early.
        if real < time / 2 || real > time.saturating_add(SECOND) {
            stop_with_error(format_args!("the timer is wrong"));
        }
    }
}

/// Changes each register that a function does not have to restore. Without
/// this, a small interrupt handler could keep some of them by chance.
pub(super) fn change_registers() {
    // SAFETY: The compiler knows that these registers change.
    unsafe {
        asm!(
            "mov eax, 99", "mov ecx, eax", "mov edx, eax", "mov esi, eax", "mov edi, eax",
            "mov r8d, eax", "mov r9d, eax", "mov r10d, eax", "mov r11d, eax",
            out("rax") _, out("rcx") _, out("rdx") _, out("rsi") _, out("rdi") _,
            out("r8") _, out("r9") _, out("r10") _, out("r11") _,
            options(nomem, nostack),
        );
    }
}

/// Gives each register its own number, waits for an interrupt, and compares the
/// numbers. Returns 0 when one of them is different.
#[unsafe(naked)]
extern "C" fn keeps_registers() -> u64 {
    naked_asm!(
        "push rbx",
        "push rbp",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "mov eax, 1",
        "mov ebx, 2",
        "mov ecx, 3",
        "mov edx, 4",
        "mov esi, 5",
        "mov edi, 6",
        "mov ebp, 7",
        "mov r8d, 8",
        "mov r9d, 9",
        "mov r10d, 10",
        "mov r11d, 11",
        "mov r12d, 12",
        "mov r13d, 13",
        "mov r14d, 14",
        "mov r15d, 15",
        "sti",
        "hlt",
        "cli",
        "cmp rax, 1",
        "jne 2f",
        "cmp rbx, 2",
        "jne 2f",
        "cmp rcx, 3",
        "jne 2f",
        "cmp rdx, 4",
        "jne 2f",
        "cmp rsi, 5",
        "jne 2f",
        "cmp rdi, 6",
        "jne 2f",
        "cmp rbp, 7",
        "jne 2f",
        "cmp r8, 8",
        "jne 2f",
        "cmp r9, 9",
        "jne 2f",
        "cmp r10, 10",
        "jne 2f",
        "cmp r11, 11",
        "jne 2f",
        "cmp r12, 12",
        "jne 2f",
        "cmp r13, 13",
        "jne 2f",
        "cmp r14, 14",
        "jne 2f",
        "cmp r15, 15",
        "jne 2f",
        "jmp 3f",
        "2:",
        "xor eax, eax",
        "3:",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop rbp",
        "pop rbx",
        "ret",
    )
}

/// Calls itself until the stack is full.
#[expect(
    unconditional_recursion,
    reason = "the test needs a stack without an end"
)]
fn fill_stack(depth: u64) -> u64 {
    let place = black_box([depth; 16]);
    let deeper = fill_stack(depth.wrapping_add(1));
    place
        .iter()
        .fold(deeper, |sum, part| sum.wrapping_add(*part))
}

/// Takes all pages. Each one must contain only zeros. The test then fills it,
/// so a page that has two users does not contain zeros the second time.
fn check_new_pages(mut memory: Memory) {
    let expected = memory.free_bytes() / 4096;
    let mut count = 0_u64;
    while let Some(page) = memory.new_page() {
        for index in 0..512 {
            // SAFETY: The page has 512 numbers.
            let number = unsafe { page.add(index) };
            // SAFETY: Only this test uses the page.
            if unsafe { number.read_volatile() } != 0 {
                stop_with_error(format_args!("page {count} contains old data"));
            }
            // SAFETY: Only this test uses the page.
            unsafe { number.write_volatile(u64::MAX) }
        }
        count = count.saturating_add(1);
    }
    if count != expected || count < 50_000 {
        stop_with_error(format_args!("{count} pages, and not {expected}"));
    }
}

/// One page in the memory map of the processor.
struct Mapped {
    physical: u64,
    write: bool,
    run: bool,
}

/// Reads the map in the same way as the processor, without the code that made
/// it. No physical page can permit write at one address and run at one address.
fn check_map(memory: &Memory) {
    let (mut pages, mut write, mut run) = (0_u64, 0_u64, 0_u64);
    each_page(memory, |page| {
        pages = pages.saturating_add(1);
        write = write.saturating_add(page.write.into());
        run = run.saturating_add(page.run.into());
        if !page.run {
            return;
        }
        each_page(memory, |other| {
            if other.write && other.physical == page.physical {
                stop_with_error(format_args!("write and run: {:#x}", page.physical));
            }
        });
    });
    log!("{pages} pages, {write} permit write, {run} permit run");
    // The test must see the real map: 256 MiB have about 60,000 pages.
    if pages < 50_000 || run == 0 || write == 0 {
        stop_with_error(format_args!("the test did not see the full map"));
    }
}

fn each_page(memory: &Memory, mut use_page: impl FnMut(Mapped)) {
    walk(memory, map_address(), 4, true, true, &mut use_page);
}

fn walk(
    memory: &Memory,
    table: u64,
    level: u8,
    write: bool,
    run: bool,
    use_page: &mut impl FnMut(Mapped),
) {
    for index in 0..512_u64 {
        let place = table.wrapping_add(index.wrapping_mul(8));
        // SAFETY: The processor uses this table now, and nothing changes it.
        let entry = unsafe { memory.at::<u64>(place).read_volatile() };
        if entry & 1 == 0 {
            continue;
        }
        let write = write && entry & 2 != 0;
        let run = run && entry >> 63 == 0;
        let physical = entry & 0x000f_ffff_ffff_f000;
        // On the levels in the middle, bit 7 makes one large page.
        if level > 1 && entry & 0x80 != 0 {
            stop_with_error(format_args!("a large page at {physical:#x}"));
        }
        if level == 1 {
            use_page(Mapped {
                physical,
                write,
                run,
            });
        } else {
            walk(
                memory,
                physical,
                level.saturating_sub(1),
                write,
                run,
                use_page,
            );
        }
    }
}
