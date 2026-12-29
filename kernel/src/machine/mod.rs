// SPDX-License-Identifier: GPL-3.0-or-later

//! The code that runs on the bare machine.

#![expect(
    unsafe_code,
    reason = "the kernel controls the processor, the memory and the devices"
)]

mod limine;
mod processor;
mod serial;

use core::convert::Infallible;
use core::fmt::{Display, Formatter, Result as FormatResult};
use core::panic::PanicInfo;

use serial::log;

/// The kernel cannot start.
enum StartError {
    /// Limine does not support the protocol of the kernel.
    OldLimine,
    /// Limine did not answer this request.
    NoAnswer(&'static str),
}

impl Display for StartError {
    fn fmt(&self, formatter: &mut Formatter) -> FormatResult {
        match self {
            Self::OldLimine => formatter.write_str("this version of Limine is too old"),
            Self::NoAnswer(request) => write!(formatter, "Limine gave no answer: {request}"),
        }
    }
}

/// The first code of the kernel. Limine calls it.
#[unsafe(no_mangle)]
extern "C" fn kernel_start() -> ! {
    serial::start();
    log!("Quipu OS {}", env!("CARGO_PKG_VERSION"));
    match start() {
        Err(error) => stop_with_error(format_args!("{error}")),
    }
}

fn start() -> Result<Infallible, StartError> {
    limine::check()?;
    limine::log_loader()?;
    processor::stop()
}

/// Writes the error to the log and stops the machine. The checks search for
/// the words "KERNEL ERROR".
fn stop_with_error(error: core::fmt::Arguments) -> ! {
    log!("KERNEL ERROR: {error}");
    processor::stop()
}

#[panic_handler]
fn panic(error: &PanicInfo) -> ! {
    stop_with_error(format_args!("{error}"))
}
