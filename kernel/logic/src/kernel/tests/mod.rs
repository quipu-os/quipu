// SPDX-License-Identifier: GPL-3.0-or-later

//! The tests of the kernel. They do kernel calls as a program does them, and use
//! a simulated machine.

#![expect(
    clippy::arithmetic_side_effects,
    clippy::similar_names,
    reason = "a test stops when something is wrong"
)]

mod machine;
mod memory;
mod messages;
mod programs;
mod random;
