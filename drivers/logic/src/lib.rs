// SPDX-License-Identifier: GPL-3.0-or-later

//! The parts of the drivers that do not touch hardware.
//!
//! - [`machine`] says what a driver needs from the machine. The real one uses
//!   kernel calls, and the tests have a simulated one.
//! - [`virtio`] starts a virtio device on the PCI bus and gives it requests.
//! - [`disk`] is the driver of the virtio disk.
//!
//! The code follows the standard "Virtual I/O Device (VIRTIO) Version 1.2" and
//! uses only the interface of version 1. The names of its parts are in the
//! comments.

#![no_std]

#[cfg(test)]
extern crate alloc;

pub mod disk;
pub mod machine;
mod pci;
mod queue;
#[cfg(test)]
mod tests;
pub mod virtio;
