// SPDX-License-Identifier: GPL-3.0-or-later

//! What the store needs from a disk.

/// The size of one block in bytes.
pub const BLOCK_SIZE: usize = 4096;

/// A disk with blocks of [`BLOCK_SIZE`] bytes.
///
/// The length of `data` is always a multiple of [`BLOCK_SIZE`], and all its
/// blocks are on the disk.
pub trait Disk {
    /// Returns the number of blocks on the disk.
    fn blocks(&self) -> u64;

    /// Reads blocks that are next to each other. `first` is the first one.
    ///
    /// # Errors
    ///
    /// Returns [`DiskError`] when the disk cannot read one of the blocks.
    fn read(&mut self, first: u64, data: &mut [u8]) -> Result<(), DiskError>;

    /// Writes blocks that are next to each other. `first` is the first one.
    ///
    /// The data is safe only after the next [`flush`](Disk::flush). Before this,
    /// a power failure can lose any part of it.
    ///
    /// # Errors
    ///
    /// Returns [`DiskError`] when the disk cannot write one of the blocks.
    fn write(&mut self, first: u64, data: &[u8]) -> Result<(), DiskError>;

    /// Waits until all earlier writes are safe.
    ///
    /// # Errors
    ///
    /// Returns [`DiskError`] when the disk cannot promise this.
    fn flush(&mut self) -> Result<(), DiskError>;
}

/// The disk could not do a read, a write or a flush.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskError;
