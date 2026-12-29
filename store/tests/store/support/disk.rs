// SPDX-License-Identifier: GPL-3.0-or-later

//! A simulated disk in memory.

use alloc::collections::BTreeMap;
use alloc::rc::Rc;

use quipu_store::{BLOCK_SIZE, Disk, DiskError};

/// The contents of one block.
pub(crate) type Block = Rc<[u8]>;

/// Something that the store did with the disk.
#[derive(Clone, Debug)]
pub(crate) enum Event {
    Write(u64, Block),
    Flush,
}

/// A disk in memory. It keeps only the blocks that are not empty, so a test can
/// have many disks.
#[derive(Clone, Debug)]
pub(crate) struct MemoryDisk {
    pub(crate) size: u64,
    pub(crate) blocks: BTreeMap<u64, Block>,
    /// All writes and flushes in their order.
    pub(crate) log: Vec<Event>,
    /// The number of blocks that the store read.
    pub(crate) reads: usize,
    /// Writes and flushes that still work. After them, each one gives an error.
    pub(crate) good_writes: usize,
    /// Reading one of these blocks gives an error.
    pub(crate) bad_blocks: Vec<u64>,
}

impl MemoryDisk {
    pub(crate) fn new(size: u64) -> Self {
        Self {
            size,
            blocks: BTreeMap::new(),
            log: Vec::new(),
            reads: 0,
            good_writes: usize::MAX,
            bad_blocks: Vec::new(),
        }
    }

    /// The number of blocks that the store wrote.
    pub(crate) fn writes(&self) -> usize {
        let is_write = |event: &&Event| matches!(event, Event::Write(..));
        self.log.iter().filter(is_write).count()
    }

    /// The contents of a block. A block that nobody wrote has only zeros.
    pub(crate) fn block(&self, number: u64) -> Block {
        assert!(number < self.size, "block {number} is not on the disk");
        self.blocks
            .get(&number)
            .cloned()
            .unwrap_or_else(|| Rc::from([0; BLOCK_SIZE].as_slice()))
    }

    pub(crate) fn set(&mut self, number: u64, data: &[u8]) {
        assert!(number < self.size, "block {number} is not on the disk");
        assert_eq!(data.len(), BLOCK_SIZE);
        self.blocks.insert(number, Rc::from(data));
    }

    /// Changes one byte.
    pub(crate) fn flip(&mut self, number: u64, byte: usize, bits: u8) {
        let mut data = self.block(number).to_vec();
        data[byte] ^= bits;
        self.set(number, &data);
    }

    fn next_write(&mut self) -> Result<(), DiskError> {
        self.good_writes = self.good_writes.checked_sub(1).ok_or(DiskError)?;
        Ok(())
    }
}

impl Disk for MemoryDisk {
    fn blocks(&self) -> u64 {
        self.size
    }

    fn read(&mut self, first: u64, data: &mut [u8]) -> Result<(), DiskError> {
        for (number, part) in (first..).zip(data.as_chunks_mut::<BLOCK_SIZE>().0) {
            self.reads += 1;
            if self.bad_blocks.contains(&number) {
                return Err(DiskError);
            }
            assert!(number < self.size, "block {number} is not on the disk");
            match self.blocks.get(&number) {
                Some(block) => part.copy_from_slice(block),
                None => part.fill(0),
            }
        }
        Ok(())
    }

    fn write(&mut self, first: u64, data: &[u8]) -> Result<(), DiskError> {
        self.next_write()?;
        assert!(!data.is_empty() && data.len().is_multiple_of(BLOCK_SIZE));
        for (number, part) in (first..).zip(data.as_chunks::<BLOCK_SIZE>().0) {
            self.set(number, part);
            self.log
                .push(Event::Write(number, Rc::from(part.as_slice())));
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), DiskError> {
        self.next_write()?;
        self.log.push(Event::Flush);
        Ok(())
    }
}
