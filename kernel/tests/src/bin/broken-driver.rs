// SPDX-License-Identifier: GPL-3.0-or-later

//! A driver with an error. A start image for a test has it in place of the disk
//! driver.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![cfg_attr(
    target_os = "none",
    expect(unsafe_code, reason = "the error is a use of wrong memory")
)]

#[cfg(target_os = "none")]
mod broken_driver {
    use core::ptr;

    program::start!(main);

    fn main(_: u64) -> u32 {
        let registers: *mut u32 = ptr::without_provenance_mut(0x50);
        // SAFETY: This is the error. The kernel stops the program here, because
        // it has no memory at this address.
        unsafe { registers.write_volatile(1) };
        0
    }
}

#[cfg(not(target_os = "none"))]
fn main() {
    println!("This program runs only in Quipu OS. Use: cargo xtask test");
}
