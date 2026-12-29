// SPDX-License-Identifier: GPL-3.0-or-later

//! Bytes that have a correct checksum, but that this format does not permit. They
//! come from a different version, or from a program with an error.

use quipu_store::{Error, Item, NewRun, ObjectNumber, Store, Time};

use crate::support::disk::MemoryDisk;
use crate::support::{HOME, new_file, new_store, start};
use crate::tool::check::header;
use crate::tool::write::{Numbers, Writer, key, set_header};
use crate::tool::{BLOCK, FULL};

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
    let disk = with_header(|header| header[16] = 5);
    let mut store = Store::open(disk).unwrap();
    let run = start(&mut store, "edit");
    new_file(&mut store, run, "b", b"");
    let header = header(store.disk());
    assert_eq!((header[16], header[32]), (5, 2));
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
        let zeros = crate::tool::checksum(&[0; BLOCK]).to_le_bytes();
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
