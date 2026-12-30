// SPDX-License-Identifier: GPL-3.0-or-later

//! The code that runs on the bare machine.

#![expect(
    unsafe_code,
    reason = "the kernel controls the processor, the memory and the devices"
)]

mod clock;
mod hardware;
mod interrupts;
mod limine;
mod memory;
mod processor;
mod programs;
mod protection;
mod serial;
#[cfg(feature = "tests")]
mod tests;
mod timer;

use core::arch::naked_asm;
use core::fmt::{Arguments, Display, Formatter, Result as FormatResult};
use core::panic::PanicInfo;

use kernel_logic::kernel::StartError as LauncherError;
use kernel_logic::map::MapError;
use kernel_logic::pages::AddError;

use limine::StartFiles;
use memory::Memory;
use serial::log;
#[cfg(feature = "tests")]
use tests::run as after_start;
use timer::Timer;

/// The kernel cannot start.
enum StartError {
    /// Limine does not support the protocol of the kernel.
    OldLimine,
    /// Limine did not answer this request.
    NoAnswer(&'static str),
    /// The machine has less memory than the kernel needs for itself.
    NoMemory,
    /// The clock of the machine gives no date.
    NoDate,
    /// The processor does not have a function that the kernel needs.
    OldProcessor(&'static str),
    /// Two parts of the memory of the machine are at the same address.
    MemoryList(AddError),
    /// The memory map of the kernel cannot have one of its pages.
    MemoryMap(MapError),
    /// The launcher cannot start.
    Launcher(LauncherError),
}

impl From<AddError> for StartError {
    fn from(error: AddError) -> Self {
        Self::MemoryList(error)
    }
}

impl From<MapError> for StartError {
    fn from(error: MapError) -> Self {
        Self::MemoryMap(error)
    }
}

impl Display for StartError {
    fn fmt(&self, formatter: &mut Formatter) -> FormatResult {
        match self {
            Self::OldLimine => formatter.write_str("this version of Limine is too old"),
            Self::NoAnswer(request) => write!(formatter, "Limine gave no answer: {request}"),
            Self::NoDate => formatter.write_str("the clock of the machine gives no date"),
            Self::OldProcessor(function) => write!(formatter, "the processor has no {function}"),
            Self::NoMemory => formatter.write_str("the machine has too little memory"),
            Self::MemoryList(error) => write!(formatter, "the list of memory is wrong: {error:?}"),
            Self::MemoryMap(error) => write!(formatter, "the memory map is wrong: {error:?}"),
            Self::Launcher(LauncherError::NoLauncher) => {
                formatter.write_str("the start image has no launcher")
            }
            Self::Launcher(error) => write!(formatter, "the launcher cannot start: {error:?}"),
        }
    }
}

/// The first code of the kernel. Limine calls it. It selects the stack of the
/// kernel, because the memory with the stack of Limine gets a new use later.
#[unsafe(no_mangle)]
#[unsafe(naked)]
extern "C" fn kernel_start() -> ! {
    naked_asm!(
        "lea rsp, [rip + stack_end]",
        "xor ebp, ebp",
        "call {run}",
        run = sym run,
    )
}

extern "C" fn run() -> ! {
    serial::start();
    let error = match start() {
        Ok(ready) => after_start(ready),
        Err(error) => error,
    };
    stop_with_error(format_args!("{error}"))
}

/// The machine after the start of the kernel.
struct Ready {
    memory: Memory,
    timer: Timer,
    files: StartFiles,
}

/// Takes the control of the machine from Limine.
fn start() -> Result<Ready, StartError> {
    interrupts::start();
    limine::check()?;
    clock::start()?;
    log!("Quipu OS {}", env!("CARGO_PKG_VERSION"));
    limine::log_loader()?;
    clock::log_date()?;
    let files = StartFiles::read()?;
    let memory = Memory::start(files.memory())?;
    log!("memory: {} KiB are free", memory.free_bytes() / 1024);
    let timer = Timer::start()?;
    log!("the kernel is ready");
    Ok(Ready {
        memory,
        timer,
        files,
    })
}

/// Starts the launcher. Returns only with an error.
#[cfg(not(feature = "tests"))]
fn after_start(ready: Ready) -> StartError {
    programs::start(ready.memory, ready.timer, &ready.files)
}

/// Writes the error to the log and stops the machine. The checks search for
/// the words "KERNEL ERROR".
fn stop_with_error(error: Arguments) -> ! {
    log!("KERNEL ERROR: {error}");
    processor::stop()
}

#[panic_handler]
fn panic(error: &PanicInfo) -> ! {
    // The text of `PanicInfo` has two lines. One line is easier to find.
    match error.location() {
        Some(place) => stop_with_error(format_args!("{}, at {place}", error.message())),
        None => stop_with_error(format_args!("{}", error.message())),
    }
}
