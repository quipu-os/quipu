// SPDX-License-Identifier: MIT OR Apache-2.0

//! The base of each program for Quipu OS: its start, a function for each kernel
//! call, and lines for the log.
//!
//! ```ignore
//! #![no_std]
//! #![no_main]
//!
//! program::start!(main);
//!
//! /// The number comes from the program that started this one. The result goes
//! /// back to it, and 0 is good.
//! fn main(number: u64) -> u32 {
//!     0
//! }
//! ```
//!
//! On Linux, the library has only the parts without a kernel call, because the
//! kernel calls of Linux are different. Thus the commands for the full workspace also work there.

#![no_std]

#[cfg(target_os = "none")]
mod calls;
mod line;
#[cfg(target_os = "none")]
mod log;
#[cfg(target_os = "none")]
mod start;

pub use line::Line;
pub use messages;

#[cfg(target_os = "none")]
pub use calls::{
    NewProgram, access_copy, access_drop, connection_new, interrupt_new, log, memory_device,
    memory_map, memory_new, memory_new_for_device, memory_unmap, notify, port_new, program_give,
    program_new, program_start, program_stop, raw_call, receive, send, stop, time, timer,
};
#[cfg(target_os = "none")]
pub use log::use_log;
