// SPDX-License-Identifier: GPL-3.0-or-later

//! The code that runs on the bare machine.

#![expect(
    unsafe_code,
    reason = "the kernel controls the processor, the memory and the devices"
)]

mod interrupts;
mod limine;
mod memory;
mod processor;
mod serial;
#[cfg(feature = "tests")]
mod tests;

use core::arch::naked_asm;
use core::convert::Infallible;
use core::fmt::{Arguments, Display, Formatter, Result as FormatResult};
use core::panic::PanicInfo;

use kernel_logic::map::MapError;
use kernel_logic::pages::AddError;

use memory::Memory;
use serial::log;

/// The kernel cannot start.
enum StartError {
    /// Limine does not support the protocol of the kernel.
    OldLimine,
    /// Limine did not answer this request.
    NoAnswer(&'static str),
    /// The machine has less memory than the kernel needs for itself.
    NoMemory,
    /// Two parts of the memory of the machine are at the same address.
    MemoryList(AddError),
    /// The memory map of the kernel cannot have one of its pages.
    MemoryMap(MapError),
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
            Self::NoMemory => formatter.write_str("the machine has too little memory"),
            Self::MemoryList(error) => write!(formatter, "the list of memory is wrong: {error:?}"),
            Self::MemoryMap(error) => write!(formatter, "the memory map is wrong: {error:?}"),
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
    log!("Quipu OS {}", env!("CARGO_PKG_VERSION"));
    match start() {
        Err(error) => stop_with_error(format_args!("{error}")),
    }
}

fn start() -> Result<Infallible, StartError> {
    interrupts::start();
    limine::check()?;
    limine::log_loader()?;
    #[cfg(feature = "tests")]
    let test = tests::Test::selected();
    let memory = Memory::start()?;
    log!("memory: {} KiB are free", memory.free_bytes() / 1024);
    #[cfg(feature = "tests")]
    tests::run(test, memory);
    #[cfg(not(feature = "tests"))]
    processor::stop()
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
