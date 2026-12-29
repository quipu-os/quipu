// SPDX-License-Identifier: GPL-3.0-or-later

//! One counter for each block: how many pointers go to it. 0 is a free block.
//!
//! The counters are in counter blocks, and index blocks have the pointers to
//! these. A changed counter block goes to a new place, like all other blocks.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;

use crate::blocks::{Blocks, Pointer};
use crate::bytes::{Fields, put_u32};
use crate::disk::{BLOCK_SIZE, Disk};
use crate::error::{Error, Result};
use crate::header::Sizes;

/// The counters of the last complete save.
#[derive(Debug)]
pub(crate) struct Counters {
    /// The number of blocks of the store.
    blocks: u64,
    /// Counters in one counter block.
    part_size: u64,
    /// Counter blocks in one index block.
    index_size: usize,
    parts: Vec<Part>,
    index: Vec<Index>,
}

/// One counter block.
#[derive(Clone, Debug)]
struct Part {
    /// `None` when all its counters are 0 and it was never written.
    pointer: Option<Pointer>,
    /// The number of its free blocks.
    free: u32,
    /// `None` when the counters are not in memory.
    counters: Option<Vec<u32>>,
}

/// One index block.
#[derive(Debug)]
struct Index {
    pointer: Option<Pointer>,
    /// True when its parts are in memory.
    loaded: bool,
}

/// The counters that a save changed.
#[derive(Debug)]
pub(crate) struct Changes {
    parts: BTreeMap<usize, Part>,
    index: BTreeMap<usize, Pointer>,
}

impl Counters {
    /// Returns the counters for a disk without any used block.
    pub(crate) fn empty(blocks: u64, sizes: &Sizes) -> Self {
        let part_size = u64::from(sizes.counter_block);
        let index_size = usize::try_from(sizes.index_block).unwrap_or(usize::MAX);
        let mut parts = Vec::new();
        let mut left = blocks;
        while left > 0 {
            let free = left.min(part_size);
            parts.push(Part {
                pointer: None,
                free: u32::try_from(free).unwrap_or(u32::MAX),
                counters: None,
            });
            left = left.saturating_sub(free);
        }
        let index = parts
            .chunks(index_size.max(1))
            .map(|_| Index {
                pointer: None,
                loaded: true,
            })
            .collect();
        Self {
            blocks,
            part_size,
            index_size,
            parts,
            index,
        }
    }

    /// Returns the counters that the index blocks at `pointers` have.
    pub(crate) fn open(blocks: u64, sizes: &Sizes, pointers: &[Option<Pointer>]) -> Self {
        let mut counters = Self::empty(blocks, sizes);
        for (index, pointer) in counters.index.iter_mut().zip(pointers) {
            index.pointer = *pointer;
            index.loaded = pointer.is_none();
        }
        counters
    }

    /// Puts the changes of a complete save into the counters.
    pub(crate) fn adopt(&mut self, changes: Changes) {
        for (number, part) in changes.parts {
            if let Some(old) = self.parts.get_mut(number) {
                *old = part;
            }
        }
        for (number, pointer) in changes.index {
            if let Some(index) = self.index.get_mut(number) {
                index.pointer = Some(pointer);
            }
        }
    }

    /// Returns the counter block of a block, and the place of its counter there.
    fn place(&self, block: u64) -> Option<(usize, usize)> {
        let part = usize::try_from(block.checked_div(self.part_size)?).ok()?;
        let place = usize::try_from(block.checked_rem(self.part_size)?).ok()?;
        (block < self.blocks).then_some((part, place))
    }

    /// Returns how many blocks of the disk have their counter in this part. The
    /// last part can have fewer than the others.
    fn size_of(&self, part: usize) -> u64 {
        let start = u64::try_from(part)
            .unwrap_or(u64::MAX)
            .saturating_mul(self.part_size);
        self.blocks.saturating_sub(start).min(self.part_size)
    }

    /// Returns the numbers of the parts that index block `index` has.
    fn parts_of(&self, index: usize) -> core::ops::Range<usize> {
        let start = index.saturating_mul(self.index_size);
        start..start.saturating_add(self.index_size).min(self.parts.len())
    }

    fn load_index<D: Disk>(&mut self, blocks: &mut Blocks<D>, number: usize) -> Result<()> {
        let range = self.parts_of(number);
        let Some(index) = self.index.get_mut(number) else {
            return Err(blocks.damaged());
        };
        if let (false, Some(pointer)) = (index.loaded, index.pointer) {
            let data = blocks.read_record(pointer)?;
            let mut fields = Fields::new(&data);
            for part in self.parts.get_mut(range).into_iter().flatten() {
                let (Some(pointer), Some(free)) = (Pointer::get_option(&mut fields), fields.u32())
                else {
                    return Err(blocks.damaged());
                };
                part.pointer = pointer;
                part.free = free;
            }
            index.loaded = true;
        }
        Ok(())
    }

    /// Returns one counter block. It reads the block when it is not in memory.
    fn load<D: Disk>(&mut self, blocks: &mut Blocks<D>, number: usize) -> Result<&[u32]> {
        self.load_index(blocks, number.checked_div(self.index_size).unwrap_or(0))?;
        let Some(part) = self.parts.get_mut(number) else {
            return Err(blocks.damaged());
        };
        if part.counters.is_none() {
            let size = usize::try_from(self.part_size).unwrap_or(0);
            part.counters = Some(match part.pointer {
                None => vec![0; size],
                Some(pointer) => {
                    let data = blocks.read_record(pointer)?;
                    let (counters, _) = data.as_chunks();
                    counters
                        .iter()
                        .take(size)
                        .map(|counter| u32::from_le_bytes(*counter))
                        .collect()
                }
            });
        }
        Ok(part.counters.as_deref().unwrap_or_default())
    }
}

/// The counters of the save that the store makes now.
///
/// The last complete save stays as it is until the new one is complete. When the
/// new save fails, the store drops the draft.
pub(crate) struct CounterDraft<'s> {
    base: &'s mut Counters,
    /// The changed counter blocks.
    changed: BTreeMap<usize, Vec<u32>>,
    /// Free blocks after this save.
    free: u64,
    /// Blocks that are free in the last save and in this one. Only these can be
    /// written, because the last save must stay complete.
    available: u64,
    /// Available blocks that this save cannot use.
    reserve: u64,
    /// The search for a free block starts here.
    next: u64,
}

impl<'s> CounterDraft<'s> {
    pub(crate) fn new(base: &'s mut Counters, free: u64, reserve: u64, next: u64) -> Self {
        Self {
            base,
            changed: BTreeMap::new(),
            free,
            available: free,
            reserve,
            next,
        }
    }

    /// Takes a free block, and gives it the counter 1.
    pub(crate) fn take<D: Disk>(&mut self, blocks: &mut Blocks<D>) -> Result<u64> {
        if self.available <= self.reserve {
            return Err(Error::DiskFull);
        }
        let mut start = self.next;
        // The search starts inside a part. Thus it sees this part two times.
        for _ in 0..=self.base.parts.len() {
            let Some((part, place)) = self.base.place(start) else {
                start = 0;
                continue;
            };
            if let Some(skip) = self.find(blocks, part, place)? {
                let block = start.saturating_add(skip);
                self.set(blocks, block, |_| Some(1))?;
                self.next = block.saturating_add(1);
                return Ok(block);
            }
            let used = u64::try_from(place).unwrap_or(0);
            start = start
                .saturating_sub(used)
                .saturating_add(self.base.part_size);
        }
        Err(Error::DiskFull)
    }

    /// Finds an available block in a part, from `place` on. Returns its distance
    /// from `place`.
    fn find<D: Disk>(
        &mut self,
        blocks: &mut Blocks<D>,
        part: usize,
        place: usize,
    ) -> Result<Option<u64>> {
        let index = part.checked_div(self.base.index_size).unwrap_or(0);
        self.base.load_index(blocks, index)?;
        if self.base.parts.get(part).is_none_or(|part| part.free == 0) {
            return Ok(None);
        }
        let on_disk = self.base.size_of(part);
        let old = self.base.load(blocks, part)?;
        let new = self.changed.get(&part).map_or(old, Vec::as_slice);
        Ok((0..on_disk)
            .zip(old.iter().zip(new))
            .skip(place)
            .map(|(_, counters)| counters)
            .zip(0..)
            .find(|(counters, _)| *counters == (&0, &0))
            .map(|(_, distance)| distance))
    }

    /// Gives a block the counter 1. This is for the headers of a new store, which
    /// have fixed places.
    pub(crate) fn claim<D: Disk>(&mut self, blocks: &mut Blocks<D>, block: u64) -> Result<()> {
        self.set(blocks, block, |_| Some(1))
    }

    /// Adds one pointer to a block.
    pub(crate) fn add<D: Disk>(&mut self, blocks: &mut Blocks<D>, block: u64) -> Result<()> {
        self.set(blocks, block, |counter| {
            // Only a block that is in use can get one more pointer.
            (counter > 0).then(|| counter.checked_add(1)).flatten()
        })
    }

    /// Removes one pointer from a block. After the last one, the block is free.
    pub(crate) fn remove<D: Disk>(&mut self, blocks: &mut Blocks<D>, block: u64) -> Result<()> {
        self.set(blocks, block, |counter| counter.checked_sub(1))
    }

    fn set<D: Disk>(
        &mut self,
        blocks: &mut Blocks<D>,
        block: u64,
        change: impl FnOnce(u32) -> Option<u32>,
    ) -> Result<()> {
        let Some((part, place)) = self.base.place(block) else {
            return Err(blocks.damaged());
        };
        let base = self.base.load(blocks, part)?;
        let last_save = base.get(place).copied();
        let counters = self.changed.entry(part).or_insert_with(|| base.to_vec());
        let Some(counter) = counters.get_mut(place) else {
            return Err(blocks.damaged());
        };
        let old = *counter;
        let Some(new) = change(old) else {
            return Err(blocks.damaged());
        };
        *counter = new;
        let step = |number: u64| match (old, new) {
            (0, 1..) => number.checked_sub(1),
            (1.., 0) => number.checked_add(1),
            _ => Some(number),
        };
        let free = step(self.free);
        let available = if last_save == Some(0) {
            step(self.available)
        } else {
            Some(self.available)
        };
        let (Some(free), Some(available)) = (free, available) else {
            return Err(blocks.damaged());
        };
        (self.free, self.available) = (free, available);
        Ok(())
    }

    /// Gives each changed counter block a new place, and returns the blocks to
    /// write.
    pub(crate) fn finish<D: Disk>(mut self, blocks: &mut Blocks<D>) -> Result<Finished> {
        let mut parts: BTreeMap<usize, u64> = BTreeMap::new();
        let mut index: BTreeMap<usize, u64> = BTreeMap::new();
        let mut added = 0;
        // A new place changes more counters, so this goes on until each changed
        // block has a place.
        loop {
            let part = self.changed.keys().find(|part| !parts.contains_key(*part));
            let index_of = |part: &usize| part.checked_div(self.base.index_size).unwrap_or(0);
            let old = if let Some(part) = part.copied() {
                parts.insert(part, self.take(blocks)?);
                self.base.parts.get(part).and_then(|part| part.pointer)
            } else if let Some(number) = parts
                .keys()
                .map(index_of)
                .find(|number| !index.contains_key(number))
            {
                index.insert(number, self.take(blocks)?);
                self.base.index.get(number).and_then(|index| index.pointer)
            } else {
                break;
            };
            match old {
                Some(old) => self.remove(blocks, old.block)?,
                None => added = u64::saturating_add(added, 1),
            }
        }
        let mut output = Vec::new();
        let mut changes = Changes {
            parts: BTreeMap::new(),
            index: BTreeMap::new(),
        };
        for (number, place) in parts {
            let counters = self.changed.remove(&number).unwrap_or_default();
            let mut data = Vec::with_capacity(BLOCK_SIZE);
            for counter in &counters {
                put_u32(&mut data, *counter);
            }
            data.resize(BLOCK_SIZE, 0);
            let used = counters.iter().filter(|counter| **counter > 0).count();
            let on_disk = usize::try_from(self.base.size_of(number)).unwrap_or(0);
            let new = Part {
                pointer: Some(Pointer::new(place, &data)),
                free: u32::try_from(on_disk.saturating_sub(used)).unwrap_or(0),
                counters: Some(counters),
            };
            changes.parts.insert(number, new);
            output.push((place, data));
        }
        for (number, place) in index {
            let mut data = Vec::with_capacity(BLOCK_SIZE);
            for part in self.base.parts_of(number) {
                let new = changes.parts.get(&part);
                if let Some(part) = new.or_else(|| self.base.parts.get(part)) {
                    Pointer::put_option(part.pointer, &mut data);
                    put_u32(&mut data, part.free);
                }
            }
            data.resize(BLOCK_SIZE, 0);
            changes.index.insert(number, Pointer::new(place, &data));
            output.push((place, data));
        }
        let index = (0..).zip(&self.base.index);
        let index = index.map(|(number, old)| {
            let new = changes.index.get(&number).copied();
            new.or(old.pointer)
        });
        Ok(Finished {
            index: index.collect(),
            output,
            changes,
            added,
            free: self.free,
            next: self.next,
        })
    }
}

/// The counters of a save, ready for the disk.
pub(crate) struct Finished {
    /// The counter blocks and index blocks, with their places.
    pub(crate) output: Vec<(u64, Vec<u8>)>,
    /// The pointers to all index blocks.
    pub(crate) index: Vec<Option<Pointer>>,
    /// What the counters in memory need after the save.
    pub(crate) changes: Changes,
    /// Blocks with counters that the store did not have before.
    pub(crate) added: u64,
    /// Free blocks after the save.
    pub(crate) free: u64,
    /// Where the next search for a free block starts.
    pub(crate) next: u64,
}
