// SPDX-License-Identifier: GPL-3.0-or-later

//! When the store makes a new store, opens one, or refuses the disk.

use crate::support::disk::{Event, MemoryDisk};
use crate::support::{new_file, start};
use quipu_store::{BLOCK_SIZE, Error, ObjectNumber, Sizes, Store};

/// 4 MiB, the smallest disk.
const SMALLEST: u64 = 1024;

fn new_store(size: u64) -> MemoryDisk {
    Store::open(MemoryDisk::new(size)).unwrap().into_disk()
}

#[test]
fn empty_disk_gets_a_new_store() {
    let disk = new_store(SMALLEST);
    // The header starts with this text and the format number 1.
    assert_eq!(&disk.block(0)[..12], b"QUIPUFMT\x01\0\0\0");
    // No parts of the format that a program must know, or can ignore.
    assert_eq!(disk.block(0)[12..20], [0; 8]);
    assert_eq!(disk.block(0), disk.block(1));
    let mut store = Store::open(disk).unwrap();
    assert_eq!(store.list(ObjectNumber::HOME).unwrap(), []);
    assert_eq!(store.last_run(), None);
}

#[test]
fn opening_a_store_writes_nothing() {
    let mut disk = new_store(SMALLEST);
    disk.log.clear();
    let disk = Store::open(disk).unwrap().into_disk();
    assert_eq!(disk.writes(), 0);
}

/// The store cannot know that the save is safe, so it must not write over blocks of
/// the save before it.
#[test]
fn store_on_a_disk_that_cannot_flush_is_read_only() {
    let mut disk = new_store(SMALLEST);
    disk.good_writes = 0;
    let mut store = Store::open(disk).unwrap();
    assert!(store.is_read_only());
    assert_eq!(store.list(ObjectNumber::HOME).unwrap(), []);
}

#[test]
fn disk_with_other_data_is_refused_and_not_changed() {
    for block in [0, 1, 2, 100, 256, 257] {
        let mut disk = MemoryDisk::new(SMALLEST);
        disk.flip(block, 77, 1);
        // The store takes the disk, so an error of a write shows that it wrote.
        disk.good_writes = 0;
        assert_eq!(Store::open(disk).unwrap_err(), Error::NoStore, "{block}");
    }
}

#[test]
fn data_after_the_first_258_blocks_does_not_stop_a_new_store() {
    let mut disk = MemoryDisk::new(SMALLEST);
    disk.flip(258, 0, 1);
    disk.flip(1023, 0, 1);
    Store::open(disk).unwrap();
}

#[test]
fn disk_with_a_wrong_size_is_refused() {
    let size = |blocks| Store::open(MemoryDisk::new(blocks)).map(drop);
    assert_eq!(size(0), Err(Error::DiskSize));
    assert_eq!(size(SMALLEST - 1), Err(Error::DiskSize));
    assert_eq!(size(SMALLEST), Ok(()));
    // 320 GiB.
    assert_eq!(size(83_886_080), Ok(()));
    assert_eq!(size(83_886_081), Err(Error::DiskSize));
}

#[test]
fn store_opens_on_a_disk_that_became_larger_but_not_smaller() {
    let mut disk = new_store(2000);
    disk.size = 3000;
    let mut disk = Store::open(disk).unwrap().into_disk();
    disk.size = 1999;
    assert_eq!(Store::open(disk).unwrap_err(), Error::DiskSize);
}

/// The new store is not complete, so nothing is lost when the store starts again.
#[test]
fn power_failure_while_the_store_is_new_does_not_make_the_disk_useless() {
    let disk = new_store(SMALLEST);
    let flush = |event: &Event| matches!(event, Event::Flush);
    let first = disk.log.iter().position(flush).unwrap();
    // Only the two copies of the header come after the first flush.
    let headers = &disk.log[first..];
    assert_eq!(headers.len(), 4);
    let header = disk.block(0);
    for cut in (0..=BLOCK_SIZE).step_by(64).chain([1, 9, 151, 4093, 4095]) {
        for start in [true, false] {
            let mut after = disk.clone();
            let mut half = header.to_vec();
            if start {
                half[cut..].fill(0);
            } else {
                half[..cut].fill(0);
            }
            after.set(0, &half);
            after.set(1, &[0; BLOCK_SIZE]);
            let mut store = Store::open(after).unwrap();
            assert_eq!(store.list(ObjectNumber::HOME).unwrap(), []);
        }
    }
}

#[test]
fn sizes_outside_the_format_are_refused() {
    let good = Sizes::default();
    for sizes in [
        Sizes { node: 4097, ..good },
        Sizes {
            counter_block: 8,
            ..good
        },
    ] {
        let store = Store::open_with(MemoryDisk::new(SMALLEST), sizes);
        assert_eq!(store.unwrap_err(), Error::UnknownFormat);
    }
}

#[test]
fn new_store_that_is_not_safe_on_the_disk_is_an_error() {
    let writes = new_store(SMALLEST).log.len();
    for good_writes in 0..4 {
        let mut disk = MemoryDisk::new(SMALLEST);
        disk.good_writes = good_writes;
        assert_eq!(Store::open(disk).unwrap_err(), Error::WriteFailed);
    }
    assert!(writes >= 4);
}

#[test]
fn disk_that_cannot_read_its_first_blocks_gets_no_store() {
    for block in [0, 100, 257] {
        let mut disk = MemoryDisk::new(SMALLEST);
        disk.bad_blocks.push(block);
        disk.good_writes = 0;
        assert_eq!(Store::open(disk).unwrap_err(), Error::ReadFailed);
    }
}

/// The save that the disk cannot read can be the newest one. A new save would use
/// its blocks.
#[test]
fn store_with_a_header_that_the_disk_cannot_read_is_read_only() {
    let mut store = Store::open(new_store(SMALLEST)).unwrap();
    let run = start(&mut store, "edit");
    new_file(&mut store, run, "a", b"");
    let disk = store.into_disk();
    for (bad, files, is_read_only) in [
        (vec![256, 257], 0, true),
        (vec![0, 1], 1, true),
        (vec![0, 256], 1, false),
        (vec![1, 257], 1, false),
    ] {
        let mut disk = disk.clone();
        disk.bad_blocks = bad;
        let mut store = Store::open(disk).unwrap();
        assert_eq!(store.list(ObjectNumber::HOME).unwrap().len(), files);
        assert_eq!(store.is_read_only(), is_read_only);
    }
}
