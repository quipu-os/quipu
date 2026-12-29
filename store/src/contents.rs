// SPDX-License-Identifier: GPL-3.0-or-later

//! The contents of a file: in the version itself, or in blocks.
//!
//! Two versions of an object share each block that is equal. In one version, no
//! block is used two times. Thus the number of blocks of a version comes from its
//! size alone.

use alloc::borrow::Cow;
use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use core::num::NonZero;

use crate::blocks::{Blocks, Pointer};
use crate::bytes::Fields;
use crate::change::MOST_CONTENTS;
use crate::checksum::crc32c;
use crate::disk::{BLOCK_SIZE, Disk};
use crate::draft::{Draft, padded};
use crate::error::{Error, Result};
use crate::header::Sizes;
use crate::record::Contents;

/// [`BLOCK_SIZE`] as a number of bytes in a file.
const BLOCK: u64 = 4096;

/// Returns how many blocks contents of this size use, with the pointer blocks.
pub(crate) fn block_count(size: u64, sizes: &Sizes) -> u64 {
    if size <= u64::from(sizes.inline) {
        return 0;
    }
    level_sizes(size, sizes).iter().sum()
}

/// Returns the number of blocks in each level. The first level has the data, and
/// the version has the pointers to the last one.
fn level_sizes(size: u64, sizes: &Sizes) -> Vec<u64> {
    let mut level = size.div_ceil(BLOCK);
    let mut all = vec![level];
    while level > u64::from(sizes.version.max(1)) {
        level = level.div_ceil(u64::from(sizes.pointer_block.max(2)));
        all.push(level);
    }
    all
}

/// Returns true when the levels and the pointers fit the size. Other contents are
/// damaged, and could give a very large number of blocks.
fn fit_together(sizes: &Sizes, levels: u8, size: u64, pointers: &[Pointer]) -> bool {
    let all = level_sizes(size, sizes);
    let last = all.last().and_then(|last| usize::try_from(*last).ok());
    usize::try_from(size).is_ok_and(|size| size <= MOST_CONTENTS)
        && all.len() == usize::from(levels).saturating_add(1)
        && last == Some(pointers.len())
}

/// Copies a part of the contents, from byte `from` on. Returns the number of
/// copied bytes. It is smaller than `to` only at the end of the contents.
pub(crate) fn read<D: Disk>(
    blocks: &mut Blocks<D>,
    sizes: &Sizes,
    contents: &Contents,
    from: u64,
    to: &mut [u8],
) -> Result<usize> {
    let left = contents.size().saturating_sub(from);
    let count = usize::try_from(left).map_or(to.len(), |left| left.min(to.len()));
    let to = to.get_mut(..count).unwrap_or_default();
    if to.is_empty() {
        return Ok(0);
    }
    match contents {
        Contents::Inline(data) => {
            let start = usize::try_from(from).unwrap_or(usize::MAX);
            let data = data.get(start..).and_then(|data| data.get(..count));
            to.copy_from_slice(data.ok_or(Error::ContentsDamaged)?);
        }
        Contents::Blocks {
            levels,
            size,
            pointers,
        } => {
            if !fit_together(sizes, *levels, *size, pointers) {
                return Err(Error::ContentsDamaged);
            }
            let first = from / BLOCK;
            let skip = usize::try_from(from % BLOCK).unwrap_or(0);
            let bytes = skip.saturating_add(count);
            let needed = bytes.div_ceil(BLOCK_SIZE);
            let data = data_pointers(blocks, sizes, *levels, pointers, first, needed)?;
            let mut rest = to;
            let mut skip = skip;
            for pointer in data {
                let block = blocks.read_contents(pointer)?;
                let block = block.get(skip..).unwrap_or_default();
                let length = block.len().min(rest.len());
                let (part, later) = rest.split_at_mut_checked(length).unwrap_or_default();
                part.copy_from_slice(block.get(..length).unwrap_or_default());
                (rest, skip) = (later, 0);
            }
            if !rest.is_empty() {
                return Err(Error::ContentsDamaged);
            }
        }
    }
    Ok(count)
}

/// Returns the pointers to `count` blocks with data, from block `first` on.
fn data_pointers<D: Disk>(
    blocks: &mut Blocks<D>,
    sizes: &Sizes,
    levels: u8,
    pointers: &[Pointer],
    first: u64,
    count: usize,
) -> Result<Vec<Pointer>> {
    let fan = u64::from(sizes.pointer_block);
    let mut level = pointers.to_vec();
    // The number of the first pointer in `level`, counted from the start of the
    // file.
    let mut start: u64 = 0;
    for height in (0..=u32::from(levels)).rev() {
        // One pointer of this level has this number of data blocks below it.
        let below = NonZero::new(fan.saturating_pow(height)).unwrap_or(NonZero::<u64>::MIN);
        let end = first.saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
        let wanted = first / below..end.div_ceil(below.get());
        level = (start..)
            .zip(level)
            .filter(|(number, _)| wanted.contains(number))
            .map(|(_, pointer)| pointer)
            .collect();
        if height > 0 {
            start = wanted.start.saturating_mul(fan);
            level = next_level(blocks, sizes, &level)?;
        }
    }
    Ok(level)
}

/// Returns all pointers in some pointer blocks.
fn next_level<D: Disk>(
    blocks: &mut Blocks<D>,
    sizes: &Sizes,
    level: &[Pointer],
) -> Result<Vec<Pointer>> {
    let mut next = Vec::new();
    for pointer in level {
        let data = blocks.read_contents(*pointer)?;
        let mut fields = Fields::new(&data);
        for _ in 0..sizes.pointer_block {
            // The last pointer block of a file can have fewer pointers.
            let Some(pointer) = Pointer::get(&mut fields) else {
                break;
            };
            next.push(pointer);
        }
    }
    Ok(next)
}

/// How many old blocks with the same checksum the store compares with a new block.
/// A program can make many different blocks with one checksum, and this must not
/// make its save slow for all others.
const MOST_COMPARED: usize = 8;

/// The blocks of one level of the old version, which the new version can share.
#[derive(Default)]
struct OldBlocks {
    /// `None` when the new version already uses this block.
    blocks: Vec<Option<Pointer>>,
    /// The places of all blocks with the same checksum.
    by_checksum: BTreeMap<u32, Vec<usize>>,
}

impl OldBlocks {
    fn new(level: Vec<Pointer>) -> Self {
        let mut by_checksum: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (place, pointer) in level.iter().enumerate() {
            by_checksum.entry(pointer.checksum).or_default().push(place);
        }
        Self {
            blocks: level.into_iter().map(Some).collect(),
            by_checksum,
        }
    }

    /// Finds a block with exactly this data. The first candidate is the block at
    /// the same place. Then equal pointer blocks stay equal.
    fn take<D: Disk>(
        &mut self,
        blocks: &mut Blocks<D>,
        place: usize,
        checksum: u32,
        data: &[u8],
    ) -> Option<Pointer> {
        let places = self.by_checksum.get(&checksum)?;
        let same = places.iter().filter(|other| **other == place);
        let mut compared = 0;
        for place in same.chain(places) {
            let Some(block) = self.blocks.get_mut(*place) else {
                continue;
            };
            let Some(pointer) = *block else {
                continue;
            };
            // Two different blocks can have the same checksum, so the bytes decide.
            // A damaged block is not equal to anything.
            if blocks.read_contents(pointer).is_ok_and(|old| old == data) {
                *block = None;
                return Some(pointer);
            }
            compared = usize::saturating_add(compared, 1);
            if compared == MOST_COMPARED {
                break;
            }
        }
        None
    }
}

/// Uses the full contents of the old version again. It reads no block.
pub(crate) fn share<D: Disk>(draft: &mut Draft<'_, '_, D>, contents: &Contents) -> Result<()> {
    if let Contents::Blocks { pointers, .. } = contents {
        for pointer in pointers {
            draft.share(*pointer)?;
        }
    }
    Ok(())
}

/// A block of the new version.
struct NewBlock {
    pointer: Pointer,
    /// True when it is also a block of the old version.
    shared: bool,
}

/// Puts new contents into the draft. It shares each block that is equal to a block
/// of the old version.
pub(crate) fn write<'a, D: Disk>(
    draft: &mut Draft<'_, 'a, D>,
    sizes: &Sizes,
    data: &'a [u8],
    old: &Contents,
) -> Result<Contents> {
    let size = u64::try_from(data.len()).unwrap_or(u64::MAX);
    if size <= u64::from(sizes.inline) {
        return Ok(Contents::Inline(data.to_vec()));
    }
    let mut old_levels = old_levels(draft.blocks, sizes, old).into_iter();
    let mut old_blocks = old_levels.next().unwrap_or_default();
    let mut level = Vec::new();
    for (place, data) in data.chunks(BLOCK_SIZE).enumerate() {
        let data = if data.len() < BLOCK_SIZE {
            Cow::Owned(padded(data.to_vec()))
        } else {
            Cow::Borrowed(data)
        };
        level.push(place_block(draft, &mut old_blocks, place, data)?);
    }
    let mut levels: u8 = 0;
    let most = usize::try_from(sizes.version).unwrap_or(1);
    let fan = usize::try_from(sizes.pointer_block).unwrap_or(2).max(2);
    while level.len() > most {
        let mut old_blocks = old_levels.next().unwrap_or_default();
        let mut above = Vec::new();
        for (place, group) in level.chunks(fan).enumerate() {
            let mut data = Vec::with_capacity(BLOCK_SIZE);
            for block in group {
                block.pointer.put(&mut data);
            }
            let block = place_block(draft, &mut old_blocks, place, Cow::Owned(padded(data)))?;
            if !block.shared {
                count_shared(draft, group)?;
            }
            above.push(block);
        }
        level = above;
        levels = levels.saturating_add(1);
    }
    count_shared(draft, &level)?;
    Ok(Contents::Blocks {
        levels,
        size,
        pointers: level.into_iter().map(|block| block.pointer).collect(),
    })
}

/// Adds the pointers of a new place to the counters. A new block already has the
/// counter 1.
fn count_shared<D: Disk>(draft: &mut Draft<'_, '_, D>, blocks: &[NewBlock]) -> Result<()> {
    for block in blocks.iter().filter(|block| block.shared) {
        draft.share(block.pointer)?;
    }
    Ok(())
}

fn place_block<'a, D: Disk>(
    draft: &mut Draft<'_, 'a, D>,
    old: &mut OldBlocks,
    place: usize,
    data: Cow<'a, [u8]>,
) -> Result<NewBlock> {
    let checksum = crc32c(&data);
    if let Some(pointer) = old.take(draft.blocks, place, checksum, &data) {
        return Ok(NewBlock {
            pointer,
            shared: true,
        });
    }
    Ok(NewBlock {
        pointer: draft.add_contents(checksum, data)?,
        shared: false,
    })
}

/// Returns the blocks of a version for each level. The first level has the data.
///
/// When a pointer block is damaged, the blocks below it are not known, and the new
/// version shares fewer blocks. The user can still save new contents for a damaged
/// file.
fn old_levels<D: Disk>(
    blocks: &mut Blocks<D>,
    sizes: &Sizes,
    contents: &Contents,
) -> Vec<OldBlocks> {
    let Contents::Blocks {
        levels,
        size,
        pointers,
    } = contents
    else {
        return vec![];
    };
    if !fit_together(sizes, *levels, *size, pointers) {
        return vec![];
    }
    let mut all = vec![pointers.clone()];
    for _ in 0..*levels {
        let level = all.last().map_or_default(Vec::as_slice);
        let next = next_level(blocks, sizes, level).unwrap_or_default();
        all.push(next);
    }
    all.into_iter().rev().map(OldBlocks::new).collect()
}
