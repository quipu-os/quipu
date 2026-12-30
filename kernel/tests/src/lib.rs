// SPDX-License-Identifier: GPL-3.0-or-later

//! What the two test programs have in common.
//!
//! The start image for a test has `test-launcher` in place of the launcher. It
//! does one test and starts `test-program` for it. The kernel is the normal one,
//! so these tests see what each program sees. `xtask/tests/system.rs` starts the
//! virtual machine and reads the result in the log.

#![no_std]

/// Returns one of the 512 numbers in a block of the test data for the disk.
/// Each block, place and seed gives a different number.
#[must_use]
pub const fn block_number(block: u64, index: u64, seed: u64) -> u64 {
    // The index has 9 bits, and the seed has fewer than 16.
    seed << 48 | block << 9 | index
}

/// What `test-program` does. It is in the low 8 bits of its start number, and
/// the other bits are a number for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Role {
    /// Stops at once. The number is the result.
    Stop = 1,
    /// Answers each message. Access 1 is the port.
    Answer,
    /// Sends messages and checks the answers. Access 1 is the connection, and
    /// the number is how many. The result is the number of mistakes.
    Send,
    /// Adds 1 to a number in shared memory and never waits. Access 1 is the
    /// memory, and the number is the place in it.
    Count,
    /// Takes memory until an error comes. The result is the number of pages.
    TakeMemory,
    /// Tries calls without any access. The result is the number of calls that
    /// the kernel permits.
    NoAccess,
    /// Gives each register its own value and checks that it stays. The number
    /// is the time in milliseconds. The result is the number of mistakes.
    KeepRegisters,
    /// Does something that is not permitted. The number selects it.
    Fail,
    /// Tries to see, change and copy the mark of its connection, which is
    /// access 1. The result is the number of successes.
    FindMark,
    /// Reads the shared memory of access 1 and tries to change it. The result is
    /// the number of mistakes.
    ReadShared,
    /// Lets the kernel work all the time: gets 4 MiB of memory and releases it,
    /// again and again.
    KeepKernelBusy,
}

impl Role {
    /// All roles.
    pub const ALL: [Self; 11] = [
        Self::Stop,
        Self::Answer,
        Self::Send,
        Self::Count,
        Self::TakeMemory,
        Self::NoAccess,
        Self::KeepRegisters,
        Self::Fail,
        Self::FindMark,
        Self::ReadShared,
        Self::KeepKernelBusy,
    ];

    /// Returns the start number for this role.
    #[must_use]
    #[expect(clippy::as_conversions, reason = "the role has 8 bits")]
    pub const fn start_number(self, number: u32) -> u64 {
        (number as u64) << 8 | self as u64
    }
}

/// The number that `Role::ReadShared` expects in the shared memory.
pub const SHARED_NUMBER: u64 = 0x5061_6765_7320_3432;

/// The mark that `Role::FindMark` searches.
pub const MARK: u64 = 0x1dea_4a4a_4a4a;

/// The number for `Role::Fail` that selects a stack at an address that cannot
/// exist, and then does a kernel call.
pub const BAD_STACK: u32 = 100;
