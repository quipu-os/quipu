// SPDX-License-Identifier: GPL-3.0-or-later

//! What the drivers have in common: the machine as the kernel gives it to them.
//!
//! The rules of the devices are in the crate `driver-logic`, which also has
//! tests on Linux.

#![no_std]

#[cfg(target_os = "none")]
pub mod hardware;
