// SPDX-License-Identifier: GPL-3.0-or-later

//! The new blocks of one save, before the header makes them a part of the store.

use alloc::borrow::Cow;
use alloc::vec::Vec;

use crate::blocks::{Blocks, Pointer};
use crate::checksum::crc32c;
use crate::counters::{CounterDraft, CounterUpdates, Counters};
use crate::disk::{BLOCK_SIZE, Disk};
use crate::error::Result;
use crate::header::{Header, PLACES};

/// The most blocks that the store writes in one call.
const WRITE_BLOCKS: usize = 64;

/// The new blocks of one save.
///
/// All of them are only in memory, and the last save does not change. Thus an
/// error needs no repair: the store drops the draft.
pub(crate) struct Draft<'s, 'a, D> {
    pub(crate) blocks: &'s mut Blocks<D>,
    counters: CounterDraft<'s>,
    output: Vec<(u64, Cow<'a, [u8]>)>,
    /// Blocks with the tree and the counters.
    record: u64,
}

/// All new blocks of a save except the header.
pub(crate) struct NewBlocks<'a> {
    output: Vec<(u64, Cow<'a, [u8]>)>,
    /// What the counters in memory need after the save.
    counters: CounterUpdates,
    index: Vec<Option<Pointer>>,
    free: u64,
    record: u64,
    next_block: u64,
}

impl<'s, 'a, D: Disk> Draft<'s, 'a, D> {
    /// Starts a save after the one that `header` has.
    pub(crate) fn new(
        blocks: &'s mut Blocks<D>,
        counters: &'s mut Counters,
        header: &Header,
    ) -> Self {
        Self {
            blocks,
            counters: CounterDraft::new(
                counters,
                header.free,
                u64::from(header.reserve),
                header.next_block,
            ),
            output: Vec::new(),
            record: header.record,
        }
    }

    /// Adds a block with contents. `checksum` is the checksum of `data`.
    pub(crate) fn add_contents(&mut self, checksum: u32, data: Cow<'a, [u8]>) -> Result<Pointer> {
        let block = self.counters.take(self.blocks)?;
        self.output.push((block, data));
        Ok(Pointer { block, checksum })
    }

    /// Adds one more pointer to a block that is in use.
    pub(crate) fn share(&mut self, pointer: Pointer) -> Result<()> {
        self.counters.add(self.blocks, pointer.block)
    }

    /// Adds a block of the tree.
    pub(crate) fn add_node(&mut self, data: Vec<u8>) -> Result<Pointer> {
        self.record = self.record.saturating_add(1);
        self.add_contents(crc32c(&data), Cow::Owned(data))
    }

    /// Releases a block of the tree. The last save still uses it, so it is free
    /// only after this save.
    pub(crate) fn remove_node(&mut self, pointer: Pointer) -> Result<()> {
        self.record = self.record.saturating_sub(1);
        self.counters.remove(self.blocks, pointer.block)
    }

    /// Marks the blocks of the header as used, for a new store.
    pub(crate) fn claim_headers(&mut self) -> Result<()> {
        for block in PLACES.into_iter().flatten() {
            self.counters.claim(self.blocks, block)?;
        }
        Ok(())
    }

    /// Gives the counter blocks their places. Nothing is on the disk yet.
    pub(crate) fn finish(self) -> Result<NewBlocks<'a>> {
        let mut output = self.output;
        let counters = self.counters.finish(self.blocks)?;
        let new = counters.output.into_iter();
        output.extend(new.map(|(place, data)| (place, Cow::Owned(data))));
        output.sort_unstable_by_key(|(place, _)| *place);
        Ok(NewBlocks {
            output,
            counters: counters.changes,
            index: counters.index,
            free: counters.free,
            record: self.record.saturating_add(counters.added),
            next_block: counters.next,
        })
    }
}

impl NewBlocks<'_> {
    /// Puts what the new blocks changed into the header.
    pub(crate) fn describe(&self, header: &mut Header) {
        header.free = self.free;
        header.record = self.record;
        header.next_block = self.next_block;
        header.index.clone_from(&self.index);
    }

    /// Returns what the counters in memory need after the save.
    pub(crate) fn into_counters(self) -> CounterUpdates {
        self.counters
    }

    /// Writes the blocks and then the header. When this function returns, the
    /// save is complete and safe. When it returns an error, the store does not
    /// know which data arrived, and `blocks` permits no more writing.
    pub(crate) fn write<D: Disk>(&self, blocks: &mut Blocks<D>, header: &Header) -> Result<()> {
        // Blocks that are next to each other go to the disk in one write.
        let mut data = Vec::new();
        let is_next = |(a, _): &(u64, _), (b, _): &(u64, _)| a.checked_add(1) == Some(*b);
        for group in self.output.chunk_by(is_next) {
            for part in group.chunks(WRITE_BLOCKS) {
                data.clear();
                for (_, block) in part {
                    data.extend_from_slice(block);
                }
                if let Some((first, _)) = part.first() {
                    blocks.write(*first, &data)?;
                }
            }
        }
        blocks.flush()?;
        let [first, _] = header.place();
        let copy = header.to_block();
        blocks.write(first, &[copy.as_slice(), &copy].concat())?;
        blocks.flush()
    }
}

/// Returns a block that starts with `data` and has zeros after it.
pub(crate) fn padded(mut data: Vec<u8>) -> Vec<u8> {
    data.resize(BLOCK_SIZE, 0);
    data
}
