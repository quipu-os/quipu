// SPDX-License-Identifier: MIT OR Apache-2.0

//! The first and the last code of a program.

use core::panic::PanicInfo;

/// The result of a program that stopped with a panic.
const PANIC: u32 = 101;

/// Selects the main function of the program. It gets the number from the
/// program that started this one, and returns the result. The result 0 is good.
#[macro_export]
macro_rules! start {
    ($main:path) => {
        /// The first code of the program. The kernel gives it a stack, and the
        /// number in the register for the first argument.
        #[unsafe(no_mangle)]
        #[unsafe(naked)]
        extern "C" fn _start() -> ! {
            ::core::arch::naked_asm!("xor ebp, ebp", "call {run}", run = sym run_main)
        }

        extern "C" fn run_main(number: u64) -> ! {
            let main: fn(u64) -> u32 = $main;
            $crate::stop(main(number))
        }
    };
}

#[panic_handler]
fn panic(error: &PanicInfo) -> ! {
    match error.location() {
        Some(place) => crate::line!("PANIC: {}, at {place}", error.message()),
        None => crate::line!("PANIC: {}", error.message()),
    }
    crate::stop(PANIC)
}
