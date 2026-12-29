// SPDX-License-Identifier: GPL-3.0-or-later

//! Makes a disk with given records. It puts the blocks at other places than the
//! library does.

use alloc::collections::BTreeMap;

use super::{BLOCK, HEADERS, Layout, checksum};
use crate::support::disk::MemoryDisk;

pub(crate) struct Writer {
    layout: Layout,
    disk: MemoryDisk,
    counters: Vec<u32>,
    records: BTreeMap<Vec<u8>, Vec<u8>>,
    /// The last used block. The next one is before it.
    last: u64,
    /// Blocks with the tree and the counters.
    record_blocks: u64,
}

/// The numbers in the header that do not come from the blocks.
pub(crate) struct Numbers {
    pub(crate) save: u64,
    pub(crate) next_object: u64,
    pub(crate) next_run: u64,
    pub(crate) next_change: u64,
    /// Blocks with contents of current versions.
    pub(crate) current: u64,
}

/// The number of a block and its checksum, as 12 bytes.
pub(crate) type Pointer = [u8; 12];

/// A key: a letter, and numbers with the high byte first.
pub(crate) fn key(letter: &str, numbers: &[&[u8]]) -> Vec<u8> {
    [letter.as_bytes(), &numbers.concat()].concat()
}

/// Writes the two copies of a header with its checksum.
pub(crate) fn set_header(disk: &mut MemoryDisk, save: u64, mut data: Vec<u8>) {
    let sum = checksum(&data[..BLOCK - 4]);
    data[BLOCK - 4..].copy_from_slice(&sum.to_le_bytes());
    for block in HEADERS[save as usize % 2] {
        disk.set(block, &data);
    }
}

impl Writer {
    pub(crate) fn new(blocks: u64, layout: Layout) -> Self {
        let mut counters = vec![0; blocks as usize];
        for block in HEADERS.into_iter().flatten() {
            counters[block as usize] = 1;
        }
        Self {
            layout,
            disk: MemoryDisk::new(blocks),
            counters,
            records: BTreeMap::new(),
            last: blocks,
            record_blocks: 0,
        }
    }

    pub(crate) fn record(&mut self, key: Vec<u8>, value: &[&[u8]]) {
        let old = self.records.insert(key, value.concat());
        assert_eq!(old, None, "two records with the same key");
    }

    /// Writes a block. It has the counter 1.
    pub(crate) fn block(&mut self, data: &[u8]) -> Pointer {
        // One block stays free between two used ones.
        self.last -= 2;
        self.counters[self.last as usize] = 1;
        let mut full = data.to_vec();
        full.resize(BLOCK, 0);
        self.disk.set(self.last, &full);
        let sum = checksum(&full).to_le_bytes();
        let pointer = [self.last.to_le_bytes().as_slice(), &sum].concat();
        pointer.try_into().unwrap()
    }

    /// Adds one more pointer to a block.
    pub(crate) fn share(&mut self, pointer: Pointer) -> Pointer {
        let block = u64::from_le_bytes(pointer[..8].try_into().unwrap());
        self.counters[block as usize] += 1;
        pointer
    }

    /// Writes the tree, the counters and the header.
    pub(crate) fn finish(mut self, numbers: &Numbers) -> MemoryDisk {
        let root = self.tree();
        let index = self.counters();
        let free = self
            .counters
            .iter()
            .filter(|counter| **counter == 0)
            .count();
        let blocks = self.disk.size;
        let mut data = Vec::new();
        let mut put = |bytes: &[u8]| data.extend_from_slice(bytes);
        put(b"QUIPUFMT");
        for number in [1_u32, 0, 0, 4096] {
            put(&number.to_le_bytes());
        }
        put(&blocks.to_le_bytes());
        put(&numbers.save.to_le_bytes());
        put(&root);
        put(&[0; 4]);
        for number in [
            numbers.next_object,
            numbers.next_run,
            numbers.next_change,
            free as u64,
            numbers.current,
            self.record_blocks,
            300,
        ] {
            put(&number.to_le_bytes());
        }
        let layout = self.layout;
        for number in [
            layout.node,
            layout.pointer_block,
            layout.version,
            layout.counter_block,
            layout.index_block,
            layout.inline,
            64.max(blocks as u32 / 100),
            25,
            0,
            index.len() as u32,
        ] {
            put(&number.to_le_bytes());
        }
        put(&index.concat());
        data.resize(BLOCK, 0);
        set_header(&mut self.disk, numbers.save, data);
        self.disk
    }

    /// Writes the nodes of the tree. Each one has three items, or the rest.
    fn tree(&mut self) -> Pointer {
        let mut kind = 0;
        let mut items: Vec<_> = core::mem::take(&mut self.records).into_iter().collect();
        loop {
            let mut above = Vec::new();
            for group in items.chunks(3) {
                let mut data = Vec::new();
                for (key, value) in group {
                    data.extend((key.len() as u16).to_le_bytes());
                    data.extend((value.len() as u16).to_le_bytes());
                    data.extend(key);
                    data.extend(value);
                }
                let used = (16 + data.len() as u16).to_le_bytes();
                let start = [0x54, 0x51, kind, 0, group.len() as u8, 0, used[0], used[1]];
                let pointer = self.block(&[start.as_slice(), &[0; 8], &data].concat());
                self.record_blocks += 1;
                above.push((group[0].0.clone(), pointer.to_vec()));
            }
            if let [(_, root)] = above.as_slice() {
                return root.as_slice().try_into().unwrap();
            }
            (items, kind) = (above, 1);
        }
    }

    /// Writes the counter blocks. Returns the pointers to the index blocks.
    fn counters(&mut self) -> Vec<Pointer> {
        let size = self.layout.counter_block as usize;
        let parts = self.counters.len().div_ceil(size);
        let index_size = self.layout.index_block as usize;
        let count = parts + parts.div_ceil(index_size);
        // First all places, because each one changes a counter.
        let before = self.last;
        for _ in 0..count {
            self.block(&[]);
        }
        self.last = before;
        self.record_blocks += count as u64;
        let counters = self.counters.clone();
        let mut entries = Vec::new();
        for part in counters.chunks(size) {
            let data: Vec<u8> = part
                .iter()
                .flat_map(|counter| counter.to_le_bytes())
                .collect();
            let free = part.iter().filter(|counter| **counter == 0).count() as u32;
            entries.extend(self.block(&data));
            entries.extend(free.to_le_bytes());
        }
        let index = entries.chunks(16 * index_size).map(<[u8]>::to_vec);
        index
            .collect::<Vec<_>>()
            .iter()
            .map(|data| self.block(data))
            .collect()
    }
}
