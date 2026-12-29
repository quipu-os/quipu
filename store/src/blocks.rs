// SPDX-License-Identifier: GPL-3.0-or-later

//! The disk with checksums: a read never gives wrong data.

use alloc::vec;
use alloc::vec::Vec;

use crate::bytes::{Fields, put_u32, put_u64};
use crate::checksum::crc32c;
use crate::disk::{BLOCK_SIZE, Disk, DiskError};
use crate::error::{Error, Result};
use crate::header::{FIRST_BLOCKS, Header};

/// The number of a block and the checksum of its contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pointer {
    pub(crate) block: u64,
    pub(crate) checksum: u32,
}

impl Pointer {
    /// The bytes of a pointer on the disk.
    pub(crate) const SIZE: usize = 12;

    /// Returns the pointer to `block`, which gets the contents `data`.
    pub(crate) fn new(block: u64, data: &[u8]) -> Self {
        Self {
            block,
            checksum: crc32c(data),
        }
    }

    pub(crate) fn put(self, to: &mut Vec<u8>) {
        put_u64(to, self.block);
        put_u32(to, self.checksum);
    }

    /// Writes a pointer that can be missing. Block 0 means "no block".
    pub(crate) fn put_option(pointer: Option<Self>, to: &mut Vec<u8>) {
        let none = Self {
            block: 0,
            checksum: 0,
        };
        pointer.unwrap_or(none).put(to);
    }

    /// Reads a pointer that must be there.
    pub(crate) fn get(fields: &mut Fields<'_>) -> Option<Self> {
        Self::get_option(fields)?
    }

    /// Reads a pointer that can be missing.
    #[expect(
        clippy::option_option,
        reason = "the outer one means too few bytes, and the inner one means no block"
    )]
    pub(crate) fn get_option(fields: &mut Fields<'_>) -> Option<Option<Self>> {
        let (block, checksum) = (fields.u64()?, fields.u32()?);
        Some((block != 0).then_some(Self { block, checksum }))
    }
}

/// The blocks of the store on its disk.
#[derive(Debug)]
pub(crate) struct Blocks<D> {
    disk: D,
    /// The number of blocks that the store uses. The disk can be larger.
    count: u64,
    /// True after damage in the record or an error of a write. Then the store
    /// writes nothing more.
    stopped: bool,
}

impl<D: Disk> Blocks<D> {
    pub(crate) fn new(disk: D, count: u64) -> Self {
        Self {
            disk,
            count,
            stopped: false,
        }
    }

    pub(crate) fn disk(&self) -> &D {
        &self.disk
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.stopped
    }

    pub(crate) fn into_disk(self) -> D {
        self.disk
    }

    /// Reads a block of the record. Damage stops all writing.
    pub(crate) fn read_record(&mut self, pointer: Pointer) -> Result<Vec<u8>> {
        self.read(pointer).map_err(|DiskError| self.damaged())
    }

    /// Reads a block with contents. Damage has an effect only on this file.
    pub(crate) fn read_contents(&mut self, pointer: Pointer) -> Result<Vec<u8>> {
        self.read(pointer)
            .map_err(|DiskError| Error::ContentsDamaged)
    }

    /// Stops all writing.
    pub(crate) fn stop(&mut self) {
        self.stopped = true;
    }

    /// Stops all writing, and returns the error for the caller.
    pub(crate) fn damaged(&mut self) -> Error {
        self.stop();
        Error::RecordDamaged
    }

    fn read(&mut self, pointer: Pointer) -> core::result::Result<Vec<u8>, DiskError> {
        if pointer.block >= self.count {
            return Err(DiskError);
        }
        let mut data = vec![0; BLOCK_SIZE];
        self.disk.read(pointer.block, &mut data)?;
        if crc32c(&data) == pointer.checksum {
            Ok(data)
        } else {
            Err(DiskError)
        }
    }

    /// Returns true when a new store with this header can use the disk.
    ///
    /// The first blocks of the disk must be empty, so that the store never writes
    /// over other data. A power failure while a store was new can leave a part of
    /// its header there. This part is permitted, because that store has no data.
    pub(crate) fn can_get(&mut self, header: &Header) -> Result<bool> {
        let copy = header.to_block();
        let place = header.place();
        let empty = vec![0; BLOCK_SIZE];
        let mut data = empty.clone();
        for block in 0..u64::from(FIRST_BLOCKS) {
            self.disk
                .read(block, &mut data)
                .map_err(|DiskError| Error::ReadFailed)?;
            let mut bytes = data.iter().zip(&copy);
            let is_part_of_header =
                place.contains(&block) && bytes.all(|(byte, new)| *byte == 0 || byte == new);
            if data != empty && !is_part_of_header {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(crate) fn write(&mut self, first: u64, data: &[u8]) -> Result<()> {
        let written = self.disk.write(first, data);
        self.check_write(written)
    }

    pub(crate) fn flush(&mut self) -> Result<()> {
        let flushed = self.disk.flush();
        self.check_write(flushed)
    }

    fn check_write(&mut self, result: core::result::Result<(), DiskError>) -> Result<()> {
        result.map_err(|DiskError| {
            self.stopped = true;
            Error::WriteFailed
        })
    }
}
