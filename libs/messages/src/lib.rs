// SPDX-License-Identifier: MIT OR Apache-2.0

//! The kernel calls and the messages of Quipu OS.
//!
//! This crate is the only place that defines them. The kernel, the services and
//! the library for programs all use it, so no part can have a different
//! definition.
//!
//! - [`call`] has the kernel calls: their numbers, registers and errors.
//! - [`disk`] has the messages to the disk driver.
//! - [`start`] has what the kernel gives to the launcher at the start.

#![no_std]

pub mod call;
pub mod disk;
pub mod start;
mod stopped;

pub use stopped::{Fault, Stopped};
