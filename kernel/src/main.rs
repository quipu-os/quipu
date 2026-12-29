// SPDX-License-Identifier: GPL-3.0-or-later

//! The microkernel of Quipu OS.
//!
//! The kernel runs only in the virtual machine. All its code is in `machine`,
//! which the compiler skips on Linux. Thus the commands for the full workspace
//! also work on Linux.

#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(target_os = "none")]
mod machine;

#[cfg(not(target_os = "none"))]
fn main() {
    println!("The kernel runs only in the virtual machine. Use: cargo xtask run");
}
