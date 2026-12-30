// SPDX-License-Identifier: GPL-3.0-or-later

//! The launcher: the first program of Quipu OS.
//!
//! The kernel starts only this program, and gives it all access that exists at
//! the start. The launcher starts the other programs, and gives each one only
//! the access that it needs.

#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(target_os = "none")]
mod launcher;

#[cfg(not(target_os = "none"))]
fn main() {
    println!("The launcher runs only in Quipu OS. Use: cargo xtask run");
}
