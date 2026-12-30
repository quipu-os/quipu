// SPDX-License-Identifier: GPL-3.0-or-later

//! The parts of the kernel that do not touch hardware. Thus their tests run on
//! Linux, without a virtual machine.

#![no_std]

#[cfg(test)]
extern crate alloc;

pub mod active;
pub mod clock;
mod file;
pub mod kernel;
pub mod machine;
pub mod map;
pub mod memory;
pub mod pages;
mod schedule;
pub mod text;
