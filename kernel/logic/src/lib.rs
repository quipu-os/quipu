// SPDX-License-Identifier: GPL-3.0-or-later

//! The parts of the kernel that do not touch hardware. Thus their tests run on
//! Linux, without a virtual machine.

#![no_std]

pub mod clock;
pub mod map;
pub mod pages;
