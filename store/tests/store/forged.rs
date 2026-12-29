// SPDX-License-Identifier: GPL-3.0-or-later

//! Bytes that have a correct checksum, but that this format does not permit. They
//! come from a different version, or from a program with an error.

use alloc::collections::BTreeMap;

use quipu_store::{Error, Item, NewRun, ObjectNumber, Store, Time, VersionNumber};

use crate::support::disk::{Event, MemoryDisk};
use crate::support::{HOME, contents, new_file, new_store, start};
use crate::tool::check::{check, header};
use crate::tool::write::{Numbers, Writer, key, set_header};
use crate::tool::{BLOCK, FULL, checksum, force_checksum, u64_at};

const FILE: ObjectNumber = ObjectNumber(4);

/// Returns a new store with one save, and changes its header.
fn with_header(change: impl FnOnce(&mut Vec<u8>)) -> MemoryDisk {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    new_file(&mut store, run, "a", b"");
    let mut disk = store.into_disk();
    let mut data = header(&disk).to_vec();
    change(&mut data);
    set_header(&mut disk, 1, data);
    disk
}

#[test]
fn unknown_format_is_not_opened() {
    assert_eq!(Store::open(with_header(|_| ())).map(drop), Ok(()));
    // Format number, a part that a program must know, size of a block, blocks of
    // the disk, size of a node, and number of index blocks.
    for (byte, value) in [(8, 2), (12, 1), (21, 32), (25, 3), (113, 1), (148, 2)] {
        let disk = with_header(|header| header[byte] = value);
        assert_eq!(
            Store::open(disk).map(drop),
            Err(Error::UnknownFormat),
            "{byte}"
        );
    }
}

#[test]
fn parts_of_the_format_that_can_be_ignored_stay_in_the_header() {
    // Byte 144 says that a program must clear all free blocks.
    let disk = with_header(|header| (header[16], header[144]) = (5, 1));
    let mut store = Store::open(disk).unwrap();
    let run = start(&mut store, "edit");
    new_file(&mut store, run, "b", b"");
    let header = header(store.disk());
    assert_eq!((header[16], header[144], header[32]), (5, 1, 2));
}

/// Returns a store with one file. `end` is the end of its version.
fn with_file(end: impl FnOnce(&mut Writer) -> Vec<u8>) -> Store<MemoryDisk> {
    let mut disk = Writer::new(1024, FULL);
    let end = end(&mut disk);
    let start = [&[1_u64.to_le_bytes(); 3].concat(), [1].as_slice()].concat();
    let number = 1_u64.to_be_bytes();
    let version = key("O", &[&4_u64.to_be_bytes(), &[1, 0, 0, 0, 1]]);
    disk.record(version, &[&start, &end]);
    disk.record(key("N", &[&number, b"a"]), &[&4_u64.to_le_bytes()]);
    let numbers = Numbers {
        save: 1,
        next_object: 5,
        next_run: 2,
        next_change: 2,
        current: 0,
    };
    Store::open(disk.finish(&numbers)).unwrap()
}

/// The type of contents, the name and one level.
const NAME: [u8; 4] = [0, 1, b'a', 0];

#[test]
fn contents_with_a_wrong_size_are_damaged() {
    for (size, expected) in [(4097, Err(Error::ContentsDamaged)), (4096, Ok(1))] {
        let mut store = with_file(|disk| {
            let block = disk.block(&[7; BLOCK]);
            [NAME.as_slice(), &u64::to_le_bytes(size), &block].concat()
        });
        let version = store.current(FILE).unwrap().unwrap();
        assert_eq!(store.read(&version, size - 1, &mut [0; 1]), expected);
        assert!(!store.is_read_only());
    }
}

#[test]
fn pointer_after_the_end_of_the_store_is_damaged() {
    let mut store = with_file(|_| {
        // The disk is larger than the store, and has zeros there.
        let zeros = checksum(&[0; BLOCK]).to_le_bytes();
        [
            NAME.as_slice(),
            &u64::to_le_bytes(4096),
            &u64::to_le_bytes(1024),
            &zeros,
        ]
        .concat()
    });
    let version = store.current(FILE).unwrap().unwrap();
    let mut disk = store.into_disk();
    disk.size = 2000;
    let mut store = Store::open(disk).unwrap();
    assert_eq!(
        store.read(&version, 0, &mut [0; 1]),
        Err(Error::ContentsDamaged)
    );
}

#[test]
fn unknown_version_is_damaged() {
    // An unknown type of contents, and a name that is not text.
    for end in [[1, 1, b'a', 255], [0, 1, 0xff, 255]] {
        let mut store = with_file(|_| end.to_vec());
        assert_eq!(store.current(FILE), Err(Error::RecordDamaged));
        assert!(store.is_read_only());
        let run = store.start_run(&NewRun::new("edit", ""), Time(1)).unwrap();
        let item = Item::NewFolder {
            folder: HOME,
            name: "b",
        };
        assert_eq!(store.change(run, Time(1), &[item]), Err(Error::ReadOnly));
    }
}

/// Tries all that a user does with a file. Returns the results.
fn use_file(store: &mut Store<MemoryDisk>) -> [Result<(), Error>; 4] {
    let run = start(store, "edit");
    let item = Item::Contents {
        object: FILE,
        base: VersionNumber(1),
        contents: b"new",
    };
    [
        store.current(FILE).map(drop),
        store.list(HOME).map(drop),
        store.versions(FILE).map(drop),
        store.change(run, Time(2), &[item]).map(drop),
    ]
}

/// A node with a pointer to itself.
#[test]
fn record_without_an_end_is_damaged() {
    let mut disk = with_file(|_| vec![0, 1, b'a', 255]).into_disk();
    let mut header = header(&disk).to_vec();
    let (root, sum) = (u64_at(&header, 40), 7_u32);
    // The type, one item, and the used bytes. The key is smaller than all others.
    let mut node = vec![
        0x54, 0x51, 1, 0, 1, 0, 33, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 12, 0, b'A',
    ];
    node.extend(root.to_le_bytes());
    node.extend(sum.to_le_bytes());
    node.resize(BLOCK, 0);
    force_checksum(&mut node, 4000, sum);
    disk.set(root, &node);
    header[48..52].copy_from_slice(&sum.to_le_bytes());
    set_header(&mut disk, 1, header);
    for place in 0..4 {
        let mut store = Store::open(disk.clone()).unwrap();
        // After the first error the store is read only.
        let result = use_file(&mut store)[place];
        let expected = if place == 3 {
            Error::ReadOnly
        } else {
            Error::RecordDamaged
        };
        assert_eq!(result, Err(expected));
    }
    let mut store = Store::open(disk).unwrap();
    let run = start(&mut store, "edit");
    let item = Item::NewFolder {
        folder: HOME,
        name: "b",
    };
    assert_eq!(
        store.change(run, Time(1), &[item]),
        Err(Error::RecordDamaged)
    );
}

/// Three items must fit in a node, so that a save can always divide it.
#[test]
fn record_that_is_too_large_is_damaged() {
    for (size, expected) in [(1300, Ok(())), (1400, Err(Error::RecordDamaged))] {
        let mut store = with_file(|_| [&[0, 1, b'a', 255], vec![b'x'; size].as_slice()].concat());
        assert_eq!(use_file(&mut store)[0], expected, "{size}");
    }
}

/// The size gives the number of pointers. More levels of the same block could give
/// very many pointers for a small file.
#[test]
fn contents_with_too_many_pointers_are_damaged() {
    for levels in 1..=4 {
        let mut store = with_file(|disk| {
            let mut pointer = disk.block(&[7; BLOCK]);
            for _ in 0..levels {
                pointer = disk.block(&[pointer; 341].concat());
            }
            [
                [0, 1, b'a', levels].as_slice(),
                &u64::to_le_bytes(5000),
                &pointer,
            ]
            .concat()
        });
        let version = store.current(FILE).unwrap().unwrap();
        assert_eq!(
            store.read(&version, 0, &mut [0; 1]),
            Err(Error::ContentsDamaged)
        );
        let before = store.disk().reads;
        let run = start(&mut store, "edit");
        let new = [1; 5000];
        let item = Item::Contents {
            object: FILE,
            base: VersionNumber(1),
            contents: &new,
        };
        store.change(run, Time(2), &[item]).unwrap();
        assert!(store.disk().reads - before < 20, "{levels} levels");
        assert_eq!(contents(&mut store, FILE, 2).unwrap(), new);
    }
}

fn new_contents(base: u32, contents: &[u8]) -> Item<'_> {
    let base = VersionNumber(base);
    Item::Contents {
        object: FILE,
        base,
        contents,
    }
}

/// A program chooses its text so that a new node has the same checksum as an old
/// one, and gets the same block. The store must not take the old one from memory.
#[test]
fn node_with_the_checksum_of_an_old_node_is_new() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let mut contents = vec![b'a'; 1000];
    let file = new_file(&mut store, run, "a", &contents);
    let mut old = BTreeMap::new();
    let mut forced = 0;
    for base in 1_u32..400 {
        // The nodes that the store can have in memory.
        store.versions(file).unwrap();
        contents[..4].copy_from_slice(&base.to_le_bytes());
        // Tries the save on a copy, and looks for a node with the contents.
        let run = start(&mut store, "edit");
        let mut disk = store.disk().clone();
        disk.log.clear();
        let mut copy = Store::open(disk).unwrap();
        assert_eq!(start(&mut copy, "edit"), run);
        copy.change(run, Time(2), &[new_contents(base, &contents)])
            .unwrap();
        for event in &copy.disk().log {
            let Event::Write(block, data) = event else {
                continue;
            };
            let place = data.windows(1000).position(|part| part == contents);
            if let (Some(place), Some(sum)) = (place, old.get(block))
                && data[2] == 0
            {
                let mut node = data.to_vec();
                force_checksum(&mut node, place, *sum);
                contents[..4].copy_from_slice(&node[place..place + 4]);
                forced += 1;
                break;
            }
        }
        store
            .change(run, Time(2), &[new_contents(base, &contents)])
            .unwrap();
        let current = store.current(file).unwrap().unwrap();
        assert_eq!(current.number, VersionNumber(base + 1));
        for block in check(store.disk()).nodes {
            old.insert(block, checksum(&store.disk().block(block)));
        }
        if forced > 3 {
            return;
        }
    }
    panic!("only {forced} nodes with an old checksum");
}
