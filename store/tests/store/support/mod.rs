// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared parts of the tests.

pub(crate) mod disk;
pub(crate) mod model;
pub(crate) mod power;
pub(crate) mod random;
pub(crate) mod work;

use self::disk::MemoryDisk;
use quipu_store::{
    ChangeItem, Error, Item, NewRun, ObjectNumber, RunNumber, Store, Time, VersionNumber,
};

pub(crate) const HOME: ObjectNumber = ObjectNumber::HOME;
pub(crate) const SETTINGS: ObjectNumber = ObjectNumber::SETTINGS;

/// A store on a new disk of 4 MiB.
pub(crate) fn new_store() -> Store<MemoryDisk> {
    Store::open(MemoryDisk::new(1024)).unwrap()
}

/// Closes the store and opens it again, so that all data comes from the disk.
pub(crate) fn open_again(store: Store<MemoryDisk>) -> Store<MemoryDisk> {
    Store::open(store.into_disk()).unwrap()
}

pub(crate) fn start(store: &mut Store<MemoryDisk>, program: &str) -> RunNumber {
    let new = NewRun::new(program, program);
    store.start_run(&new, Time(1)).unwrap()
}

/// Saves one item, and returns what the change did.
pub(crate) fn save(
    store: &mut Store<MemoryDisk>,
    run: RunNumber,
    item: Item<'_>,
) -> Result<ChangeItem, Error> {
    let change = store.change(run, Time(2), &[item])?;
    assert_eq!(change.items.len(), 1);
    Ok(change.items[0])
}

/// Makes a file in the home folder.
pub(crate) fn new_file(
    store: &mut Store<MemoryDisk>,
    run: RunNumber,
    name: &str,
    contents: &[u8],
) -> ObjectNumber {
    let folder = HOME;
    let item = Item::NewFile {
        folder,
        name,
        contents,
    };
    save(store, run, item).unwrap().object
}

/// Makes a folder in the home folder.
pub(crate) fn new_folder(
    store: &mut Store<MemoryDisk>,
    run: RunNumber,
    name: &str,
) -> ObjectNumber {
    let item = Item::NewFolder { folder: HOME, name };
    save(store, run, item).unwrap().object
}

/// The full contents of a version.
pub(crate) fn contents(
    store: &mut Store<MemoryDisk>,
    object: ObjectNumber,
    number: u32,
) -> Result<Vec<u8>, Error> {
    let version = store.version(object, VersionNumber(number))?.unwrap();
    let mut data = vec![0; usize::try_from(version.size()).unwrap()];
    let count = store.read(&version, 0, &mut data)?;
    assert_eq!(count, data.len());
    Ok(data)
}

/// Bytes that are different in each block, and for each seed.
pub(crate) fn bytes(seed: u8, size: usize) -> Vec<u8> {
    (0..size)
        .map(|i| (i / 4096 * 7 + i % 251) as u8 ^ seed)
        .collect()
}
