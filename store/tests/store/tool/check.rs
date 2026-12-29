// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads a full disk, and checks each byte that the store uses.

use alloc::collections::BTreeMap;

use super::{BLOCK, HEADERS, Layout, checksum, key_u32, key_u64, u16_at, u32_at, u64_at};
use crate::support::disk::{Block, MemoryDisk};

/// What is on a disk.
#[derive(Debug)]
pub(crate) struct Image {
    pub(crate) save: u64,
    pub(crate) next_object: u64,
    pub(crate) next_run: u64,
    pub(crate) next_change: u64,
    pub(crate) free: u64,
    pub(crate) layout: Layout,
    /// All records of the tree.
    pub(crate) records: BTreeMap<Vec<u8>, Vec<u8>>,
    /// The nodes from the root down to a record.
    pub(crate) depth: usize,
    /// All blocks in use, with the number of pointers to them.
    pub(crate) counters: BTreeMap<u64, u32>,
    /// The blocks with the tree.
    pub(crate) nodes: Vec<u64>,
    /// The blocks with contents, also the pointer blocks.
    pub(crate) contents: Vec<u64>,
}

/// One version, as its record has it.
#[derive(Debug)]
struct Version {
    run: u64,
    change: u64,
    folder: u64,
    kind: u8,
    removed: bool,
    name: Vec<u8>,
    /// The blocks that only this version needs, without sharing.
    blocks: u64,
}

struct Reader<'d> {
    disk: &'d MemoryDisk,
    layout: Layout,
    counters: BTreeMap<u64, u32>,
    contents: Vec<u64>,
}

/// Returns the header of the last complete save.
pub(crate) fn header(disk: &MemoryDisk) -> Block {
    let headers = HEADERS.into_iter().flatten().zip([0, 0, 1, 1]);
    let headers = headers.filter_map(|(block, odd)| {
        let data = disk.block(block);
        let is_complete =
            data.starts_with(b"QUIPUFMT") && u32_at(&data, 4092) == checksum(&data[..4092]);
        assert!(
            !is_complete || u64_at(&data, 32) % 2 == odd,
            "header in a wrong place"
        );
        is_complete.then_some(data)
    });
    headers.max_by_key(|data| u64_at(data, 32)).unwrap()
}

/// Checks the last complete save on a disk.
pub(crate) fn check(disk: &MemoryDisk) -> Image {
    let header = header(disk);
    assert_eq!((u32_at(&header, 8), u32_at(&header, 12)), (1, 0), "format");
    assert_eq!(u32_at(&header, 20), 4096, "size of a block");
    let blocks = u64_at(&header, 24);
    assert!((1024..=disk.size).contains(&blocks));
    assert_eq!(u32_at(&header, 52), 0);
    let layout = Layout {
        node: u32_at(&header, 112),
        pointer_block: u32_at(&header, 116),
        version: u32_at(&header, 120),
        counter_block: u32_at(&header, 124),
        index_block: u32_at(&header, 128),
        inline: u32_at(&header, 132),
    };
    assert_eq!(
        u64::from(u32_at(&header, 136)),
        (blocks / 100).max(64),
        "reserve"
    );
    assert_eq!((u32_at(&header, 140), u32_at(&header, 144)), (25, 0));

    let mut reader = Reader {
        disk,
        layout,
        counters: HEADERS
            .into_iter()
            .flatten()
            .map(|block| (block, 1))
            .collect(),
        contents: Vec::new(),
    };
    let mut records = BTreeMap::new();
    let root = (u64_at(&header, 40), u32_at(&header, 48));
    let (_, depth) = reader.node(root, true, &mut records);
    let is_header = |block: &u64| HEADERS.as_flattened().contains(block);
    let nodes = reader.counters.keys().copied();
    let nodes: Vec<_> = nodes.filter(|block| !is_header(block)).collect();
    let versions = reader.versions(&records);
    let used_by_record = nodes.len() + reader.counter_blocks(&header, blocks);
    let image = Image {
        save: u64_at(&header, 32),
        next_object: u64_at(&header, 56),
        next_run: u64_at(&header, 64),
        next_change: u64_at(&header, 72),
        free: u64_at(&header, 80),
        layout,
        records,
        depth,
        counters: reader.counters,
        nodes,
        contents: reader.contents,
    };
    assert_eq!(
        image.free,
        blocks - image.counters.len() as u64,
        "free blocks"
    );
    assert_eq!(
        u64_at(&header, 96),
        used_by_record as u64,
        "blocks of the record"
    );
    let mut current = BTreeMap::new();
    for ((object, _), version) in &versions {
        current.insert(object, version);
    }
    let blocks: u64 = current.values().map(|version| version.blocks).sum();
    assert_eq!(u64_at(&header, 88), blocks, "blocks of current versions");
    image.check_records(&versions);
    image
}

impl Reader<'_> {
    /// Counts one more pointer to a block. Returns its data the first time.
    fn follow(&mut self, (block, sum): (u64, u32)) -> Option<Vec<u8>> {
        let counter = self.counters.entry(block).or_default();
        *counter += 1;
        let is_new = *counter == 1;
        let data = self.disk.block(block);
        assert_eq!(checksum(&data), sum, "checksum of block {block}");
        is_new.then(|| data.to_vec())
    }

    /// Reads a node and all nodes below it. Returns its first key and its depth.
    fn node(
        &mut self,
        pointer: (u64, u32),
        is_root: bool,
        records: &mut BTreeMap<Vec<u8>, Vec<u8>>,
    ) -> (Vec<u8>, usize) {
        let data = self.follow(pointer).unwrap();
        assert_eq!(u16_at(&data, 0), 0x5154, "start of a node");
        assert!(data[2] <= 1 && data[3] == 0);
        let (count, used) = (u16_at(&data, 4), u16_at(&data, 6));
        assert_eq!(u64_at(&data, 8), 0);
        assert!(used <= self.layout.node as usize, "node with {used} bytes");
        assert!(data[used..].iter().all(|byte| *byte == 0));
        assert!(is_root || count > 0, "empty node");
        let mut at = 16;
        let mut first_key = Vec::new();
        let mut last_key: Option<Vec<u8>> = None;
        let mut depth = 1;
        for item in 0..count {
            let (key_size, value_size) = (u16_at(&data, at), u16_at(&data, at + 2));
            let key = data[at + 4..][..key_size].to_vec();
            let value = &data[at + 4 + key_size..][..value_size];
            at += 4 + key_size + value_size;
            assert!(key_size + value_size <= (self.layout.node as usize - 16) / 3 - 4);
            assert!(last_key.is_none_or(|last| last < key), "order of the keys");
            if item == 0 {
                first_key.clone_from(&key);
            }
            if data[2] == 1 {
                assert_eq!(value_size, 12);
                assert!(count > 1 || !is_root, "a root with one pointer");
                let pointer = (u64_at(value, 0), u32_at(value, 8));
                let (first, below) = self.node(pointer, false, records);
                assert_eq!(first, key, "key of a pointer");
                assert!(item == 0 || depth == below + 1, "depth of the tree");
                depth = below + 1;
            } else {
                records.insert(key.clone(), value.to_vec());
            }
            last_key = Some(key);
        }
        assert_eq!(at, used);
        (first_key, depth)
    }

    /// Reads all versions, with all their blocks.
    fn versions(&mut self, records: &BTreeMap<Vec<u8>, Vec<u8>>) -> BTreeMap<(u64, u32), Version> {
        let is_version = |key: &[u8]| key[0] == b'O' && key[9] == 1;
        let records = records.iter().filter(|(key, _)| is_version(key));
        let versions = records.map(|(key, value)| {
            assert_eq!(key.len(), 14);
            let name_end = 27 + usize::from(value[26]);
            assert_eq!(value[25], 0, "type of contents");
            let version = Version {
                run: u64_at(value, 0),
                change: u64_at(value, 8),
                folder: u64_at(value, 16),
                kind: value[24] & 127,
                removed: value[24] >= 128,
                name: value[27..name_end].to_vec(),
                blocks: self.contents_of(&value[name_end..]),
            };
            ((key_u64(key, 1), key_u32(key, 10)), version)
        });
        versions.collect()
    }

    /// Checks the contents of one version. Returns the number of its blocks.
    fn contents_of(&mut self, value: &[u8]) -> u64 {
        if value[0] == 255 {
            assert!(value.len() - 1 <= self.layout.inline as usize);
            return 0;
        }
        let size = u64_at(value, 1);
        assert!(size > u64::from(self.layout.inline));
        // The number of pointers in each level, from the data up.
        let mut counts = vec![size.div_ceil(BLOCK as u64)];
        while counts[counts.len() - 1] > u64::from(self.layout.version) {
            let last = counts[counts.len() - 1];
            counts.push(last.div_ceil(u64::from(self.layout.pointer_block)));
        }
        assert_eq!(usize::from(value[0]), counts.len() - 1, "levels");
        let mut all: Vec<u64> = Vec::new();
        // A pointer in a block that a different version also uses is not new.
        let mut level: Vec<_> = pointers(&value[9..])
            .into_iter()
            .map(|pointer| (pointer, true))
            .collect();
        for (height, count) in counts.iter().enumerate().rev() {
            assert_eq!(level.len() as u64, *count, "pointers in level {height}");
            let mut below = Vec::new();
            for (place, (pointer, is_new)) in level.iter().enumerate() {
                all.push(pointer.0);
                let data = if *is_new { self.follow(*pointer) } else { None };
                let is_new = data.is_some();
                self.contents.extend(data.as_ref().map(|_| pointer.0));
                let data = data.unwrap_or_else(|| self.disk.block(pointer.0).to_vec());
                if height > 0 {
                    let end = 12 * self.layout.pointer_block as usize;
                    assert!(data[end..].iter().all(|byte| *byte == 0));
                    let next = pointers(&data[..end]).into_iter();
                    below.extend(next.map(|pointer| (pointer, is_new)));
                } else if place + 1 == level.len() {
                    let end = (size - 1) as usize % BLOCK + 1;
                    assert!(data[end..].iter().all(|byte| *byte == 0));
                }
            }
            level = below;
        }
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count, "a version uses a block two times");
        count as u64
    }

    /// Compares the counters on the disk with the counted ones. Returns the number
    /// of blocks that have the counters.
    fn counter_blocks(&mut self, header: &[u8], blocks: u64) -> usize {
        let parts = blocks.div_ceil(u64::from(self.layout.counter_block)) as usize;
        let count = parts.div_ceil(self.layout.index_block as usize);
        assert_eq!(u32_at(header, 148) as usize, count, "index blocks");
        let end = 152 + 12 * count;
        assert!(header[end..4092].iter().all(|byte| *byte == 0));
        let before = self.counters.len();
        // The number of free blocks and the counters of each part.
        let mut found = Vec::new();
        for index in header[152..end].chunks(12) {
            let first = found.len();
            let count = (parts - first).min(self.layout.index_block as usize);
            if u64_at(index, 0) == 0 {
                found.extend((0..count).map(|_| (None, Vec::new())));
                continue;
            }
            let data = self.follow((u64_at(index, 0), u32_at(index, 8))).unwrap();
            assert!(data[16 * count..].iter().all(|byte| *byte == 0));
            for entry in data[..16 * count].chunks(16) {
                let free = Some(u32_at(entry, 12));
                let counters = match u64_at(entry, 0) {
                    0 => Vec::new(),
                    block => self.follow((block, u32_at(entry, 8))).unwrap(),
                };
                found.push((free, counters));
            }
        }
        let size = self.layout.counter_block as usize;
        for (number, (free, counters)) in found.iter().enumerate() {
            let first = number * size;
            let on_disk = size.min(blocks as usize - first);
            let mut zeros = 0;
            for place in 0..on_disk {
                let block = (first + place) as u64;
                let expected = self.counters.get(&block).copied().unwrap_or_default();
                let counter = if counters.is_empty() {
                    0
                } else {
                    u32_at(counters, 4 * place)
                };
                assert_eq!(counter, expected, "counter of block {block}");
                zeros += u32::from(counter == 0);
            }
            assert!(
                free.is_none_or(|free| free == zeros),
                "free blocks of part {number}"
            );
            if !counters.is_empty() {
                assert!(counters[4 * on_disk..].iter().all(|byte| *byte == 0));
            }
        }
        self.counters.len() - before
    }
}

/// Reads pointers up to the first empty one.
fn pointers(data: &[u8]) -> Vec<(u64, u32)> {
    let all: Vec<_> = data
        .chunks(12)
        .map(|item| (u64_at(item, 0), u32_at(item, 8)))
        .collect();
    let count = all.iter().take_while(|(block, _)| *block != 0).count();
    assert!(all[count..].iter().all(|pointer| *pointer == (0, 0)));
    all[..count].to_vec()
}

impl Image {
    fn with(&self, letter: u8) -> impl Iterator<Item = (&Vec<u8>, &Vec<u8>)> {
        self.records.range(vec![letter]..vec![letter + 1])
    }

    /// Checks that the records agree with each other.
    fn check_records(&self, versions: &BTreeMap<(u64, u32), Version>) {
        let has = |letter: u8, number: u64| {
            let key = [&[letter], number.to_be_bytes().as_slice()].concat();
            self.records.contains_key(&key)
        };
        assert!(self.records.keys().all(|key| b"NOCATRD".contains(&key[0])));
        // Names.
        let mut names = BTreeMap::new();
        for (key, value) in self.with(b'N') {
            assert_eq!(value.len(), 8);
            names.insert((key_u64(key, 1), key[9..].to_vec()), u64_at(value, 0));
        }
        let mut current = BTreeMap::new();
        for (&(object, number), version) in versions {
            assert!((4..self.next_object).contains(&object));
            assert!(has(b'T', version.change) && has(b'R', version.run));
            let last = current.insert(object, (number, version));
            assert_eq!(
                last.map_or(0, |(last, _)| last) + 1,
                number,
                "numbers of versions"
            );
        }
        for (_, version) in current.values() {
            assert!((1..=3).contains(&version.kind));
            assert!(version.kind != 3 || version.folder == 2);
        }
        let with_name = current
            .iter()
            .filter(|(_, (_, version))| !version.removed || version.kind == 3);
        let expected: BTreeMap<_, _> = with_name
            .map(|(object, (_, version))| ((version.folder, version.name.clone()), *object))
            .collect();
        assert_eq!(names, expected, "names");
        // Changes. Each version has exactly one item.
        let mut items = BTreeMap::new();
        let mut made = 0;
        for (key, value) in self.with(b'C') {
            assert_eq!((key.len(), value.len()), (21, 17));
            let (run, change, item) = (key_u64(key, 1), key_u64(key, 9), key_u32(key, 17));
            let count = items.entry((run, change)).or_insert(0);
            assert_eq!(*count, item, "numbers of items");
            *count += 1;
            let version = &versions[&(u64_at(value, 0), u32_at(value, 12))];
            assert_eq!((version.run, version.change), (run, change));
            assert_eq!(u32_at(value, 8) + 1, u32_at(value, 12), "old version");
            let lines = [b"A", &key[1..]].concat();
            let lines = self.records.range(lines.clone()..).next();
            let has_lines =
                lines.is_some_and(|(line, _)| line[0] == b'A' && line[1..21] == key[1..]);
            assert_eq!(value[16] & 4 != 0, has_lines, "lines of an answer");
            assert!(value[16] < 8);
            made += 1;
        }
        assert_eq!(made, versions.len());
        let changes = self.with(b'T').map(|(key, value)| {
            assert_eq!((key.len(), value.len()), (9, 20));
            assert!((1..self.next_change).contains(&key_u64(key, 1)));
            ((u64_at(value, 0), key_u64(key, 1)), u32_at(value, 16))
        });
        assert_eq!(items, changes.collect(), "changes");
        // Runs.
        for (key, value) in self.with(b'R') {
            assert!((1..self.next_run).contains(&key_u64(key, 1)));
            assert!(value[0] < 4 && value[1] < 4);
            assert_eq!(value[1] == 0, u64_at(value, 2) == 0);
            assert!(value.len() >= 47 + usize::from(value[46]));
        }
        // Reads are two times in the record: by run and by version.
        let by_run = self.with(b'D').map(|(key, value)| {
            assert_eq!(key.len(), 21);
            let (run, object, version) = (key_u64(key, 1), key_u64(key, 9), key_u32(key, 17));
            assert!(has(b'R', run) && versions.contains_key(&(object, version)));
            ((run, object, version), u64_at(value, 0))
        });
        let by_version = self
            .with(b'O')
            .filter(|(key, _)| key[9] != 1)
            .map(|(key, value)| {
                assert_eq!((key.len(), key[9]), (22, 2));
                let read = (key_u64(key, 14), key_u64(key, 1), key_u32(key, 10));
                (read, u64_at(value, 0))
            });
        let by_run: BTreeMap<_, _> = by_run.collect();
        assert_eq!(by_run, by_version.collect(), "reads");
    }
}
