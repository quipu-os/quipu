// SPDX-License-Identifier: GPL-3.0-or-later

//! The header: where the last complete save is.

use alloc::vec::Vec;

use crate::blocks::Pointer;
use crate::bytes::{Fields, put_u32, put_u64};
use crate::checksum::crc32c;
use crate::disk::BLOCK_SIZE;
use crate::record::ObjectNumber;

/// The first bytes of each header.
const MAGIC: &[u8; 8] = b"QUIPUFMT";
/// The number of the disk format.
const FORMAT: u32 = 1;
/// Where the checksum of the header is. It covers all bytes before it.
const CHECKSUM: usize = 4092;
/// The most pointers to index blocks that fit in the header.
const INDEX_POINTERS: u64 = 328;
/// The first limit for old versions, in percent of the disk.
const OLD_VERSIONS_PERCENT: u32 = 25;

/// The number of blocks at the start of the disk, up to the last header. They must
/// be empty on a disk that gets a new store.
pub(crate) const FIRST_BLOCKS: u16 = 258;
/// 4 MiB.
pub(crate) const SMALLEST_DISK: u64 = 1024;
/// 320 GiB.
pub(crate) const LARGEST_DISK: u64 = 83_886_080;

/// The two places for the header. Each one has two copies, in two blocks.
pub(crate) const PLACES: [[u64; 2]; 2] = [[0, 1], [256, 257]];

/// One complete save.
#[derive(Clone, Debug)]
pub(crate) struct Header {
    /// Parts of the format that a program can ignore, also when it writes. This
    /// version knows none, and keeps the bits.
    pub(crate) can_ignore: u32,
    /// The number of blocks of the store.
    pub(crate) blocks: u64,
    /// The number of this save.
    pub(crate) save: u64,
    /// The root of the tree.
    pub(crate) root: Pointer,
    pub(crate) next_object: u64,
    pub(crate) next_run: u64,
    pub(crate) next_change: u64,
    /// Free blocks.
    pub(crate) free: u64,
    /// Blocks with contents of current versions.
    pub(crate) current: u64,
    /// Blocks with the tree and the counters.
    pub(crate) record: u64,
    /// Where the next search for a free block starts.
    pub(crate) next_block: u64,
    pub(crate) sizes: Sizes,
    /// Free blocks that only a removal of old versions can use.
    pub(crate) reserve: u32,
    /// The limit for old versions, in percent of the disk.
    pub(crate) old_versions_percent: u32,
    /// 1 when "Delete forever" must still write zeros.
    pub(crate) must_clear: u32,
    /// The index blocks of the counters.
    pub(crate) index: Vec<Option<Pointer>>,
}

/// What the store found in the place of a header.
pub(crate) enum Found {
    /// No complete header.
    Nothing,
    /// A header of a format that this library does not know.
    Unknown,
    Header(Header),
}

impl Header {
    /// Returns the header of a disk with no store. It has the save number 0, but
    /// no tree yet.
    pub(crate) fn new(blocks: u64, sizes: Sizes) -> Self {
        let percent = u32::try_from(blocks / 100).unwrap_or(u32::MAX);
        Self {
            can_ignore: 0,
            blocks,
            save: 0,
            root: Pointer {
                block: 0,
                checksum: 0,
            },
            next_object: ObjectNumber::FIRST,
            next_run: 1,
            next_change: 1,
            free: blocks,
            current: 0,
            record: 0,
            next_block: u64::from(FIRST_BLOCKS),
            sizes,
            reserve: percent.max(64),
            old_versions_percent: OLD_VERSIONS_PERCENT,
            must_clear: 0,
            index: Vec::new(),
        }
    }

    /// Returns the two blocks for this header.
    pub(crate) fn place(&self) -> [u64; 2] {
        let [even, odd] = PLACES;
        if self.save.is_multiple_of(2) {
            even
        } else {
            odd
        }
    }

    pub(crate) fn to_block(&self) -> Vec<u8> {
        let mut data = Vec::with_capacity(BLOCK_SIZE);
        data.extend_from_slice(MAGIC);
        put_u32(&mut data, FORMAT);
        put_u32(&mut data, 0);
        put_u32(&mut data, self.can_ignore);
        put_u32(&mut data, u32::try_from(BLOCK_SIZE).unwrap_or(0));
        put_u64(&mut data, self.blocks);
        put_u64(&mut data, self.save);
        self.root.put(&mut data);
        put_u32(&mut data, 0);
        put_u64(&mut data, self.next_object);
        put_u64(&mut data, self.next_run);
        put_u64(&mut data, self.next_change);
        put_u64(&mut data, self.free);
        put_u64(&mut data, self.current);
        put_u64(&mut data, self.record);
        put_u64(&mut data, self.next_block);
        put_u32(&mut data, self.sizes.node);
        put_u32(&mut data, self.sizes.pointer_block);
        put_u32(&mut data, self.sizes.version);
        put_u32(&mut data, self.sizes.counter_block);
        put_u32(&mut data, self.sizes.index_block);
        put_u32(&mut data, self.sizes.inline);
        put_u32(&mut data, self.reserve);
        put_u32(&mut data, self.old_versions_percent);
        put_u32(&mut data, self.must_clear);
        put_u32(&mut data, u32::try_from(self.index.len()).unwrap_or(0));
        for pointer in &self.index {
            Pointer::put_option(*pointer, &mut data);
        }
        data.resize(CHECKSUM, 0);
        let checksum = crc32c(&data);
        put_u32(&mut data, checksum);
        data
    }

    pub(crate) fn from_block(data: &[u8]) -> Found {
        let mut fields = Fields::new(data);
        let checksum = fields
            .bytes(CHECKSUM)
            .zip(fields.u32())
            .is_some_and(|(data, checksum)| crc32c(data) == checksum);
        if !checksum || !data.starts_with(MAGIC) {
            return Found::Nothing;
        }
        // The checksum is correct. Thus a value that is not possible here comes
        // from a different version of the format.
        Self::fields(Fields::new(data)).map_or(Found::Unknown, Found::Header)
    }

    fn fields(mut fields: Fields<'_>) -> Option<Self> {
        fields.bytes(MAGIC.len())?;
        let (format, must_know) = (fields.u32()?, fields.u32()?);
        if format != FORMAT || must_know != 0 {
            return None;
        }
        let can_ignore = fields.u32()?;
        if usize::try_from(fields.u32()?) != Ok(BLOCK_SIZE) {
            return None;
        }
        let blocks = fields.u64()?;
        let save = fields.u64()?;
        let root = Pointer::get(&mut fields)?;
        fields.u32()?;
        let header = Self {
            can_ignore,
            blocks,
            save,
            root,
            next_object: fields.u64()?,
            next_run: fields.u64()?,
            next_change: fields.u64()?,
            free: fields.u64()?,
            current: fields.u64()?,
            record: fields.u64()?,
            next_block: fields.u64()?,
            sizes: Sizes {
                node: fields.u32()?,
                pointer_block: fields.u32()?,
                version: fields.u32()?,
                counter_block: fields.u32()?,
                index_block: fields.u32()?,
                inline: fields.u32()?,
            },
            reserve: fields.u32()?,
            old_versions_percent: fields.u32()?,
            must_clear: fields.u32()?,
            index: Vec::new(),
        };
        let count = u64::from(fields.u32()?);
        if !(SMALLEST_DISK..=LARGEST_DISK).contains(&blocks)
            || !header.sizes.are_valid(blocks)
            || count != header.sizes.index_blocks(blocks)
        {
            return None;
        }
        let index = (0..count)
            .map(|_| Pointer::get_option(&mut fields))
            .collect::<Option<_>>()?;
        Some(Self { index, ..header })
    }
}

/// The sizes of the parts of a store.
///
/// They are in the header of the disk. A store in real use has the sizes of
/// [`Sizes::default`]. A test can use smaller sizes, and gets a deep tree with few
/// files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sizes {
    /// Bytes that a node of the tree can use: 512 to 4,096.
    pub node: u32,
    /// Pointers in a pointer block: 2 to 341.
    pub pointer_block: u32,
    /// Pointers in a version: 1 to 32.
    pub version: u32,
    /// Counters in a counter block: 16 to 1,024.
    pub counter_block: u32,
    /// Pointers in an index block of the counters: 1 to 256.
    pub index_block: u32,
    /// The largest contents in the version itself, in bytes: 0 to 1,024.
    pub inline: u32,
}

impl Default for Sizes {
    fn default() -> Self {
        Self {
            node: 4096,
            pointer_block: 341,
            version: 32,
            counter_block: 1024,
            index_block: 256,
            inline: 1024,
        }
    }
}

impl Sizes {
    /// Returns true when a store with these sizes can work on a disk with this
    /// number of blocks.
    pub(crate) fn are_valid(&self, blocks: u64) -> bool {
        (512..=4096).contains(&self.node)
            && (2..=341).contains(&self.pointer_block)
            && (1..=32).contains(&self.version)
            && (16..=1024).contains(&self.counter_block)
            && (1..=256).contains(&self.index_block)
            && self.inline <= 1024
            && self.index_blocks(blocks) <= INDEX_POINTERS
    }

    /// Returns the number of index blocks for a disk with this number of blocks.
    fn index_blocks(&self, blocks: u64) -> u64 {
        blocks
            .div_ceil(u64::from(self.counter_block.max(1)))
            .div_ceil(u64::from(self.index_block.max(1)))
    }
}
