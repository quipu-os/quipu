// SPDX-License-Identifier: GPL-3.0-or-later

//! A changed byte in any block gives an error, never wrong data.

use quipu_store::{Error, Item, NewRun, Sizes, Store, Time, VersionNumber};

use crate::support::disk::MemoryDisk;
use crate::support::model::Model;
use crate::support::random::Random;
use crate::support::work::{World, small_sizes};
use crate::support::{HOME, bytes, contents, new_file, new_store, open_again, save, start};
use crate::tool::HEADERS;
use crate::tool::check::check;

/// Changes the store in a way that reads most of the tree and the counters.
fn try_to_save(store: &mut Store<MemoryDisk>) -> Result<(), Error> {
    let run = store.start_run(&NewRun::new("edit", ""), Time(1)).unwrap();
    let contents = bytes(3, 20_000);
    let item = Item::NewFile {
        folder: HOME,
        name: "a new name",
        contents: &contents,
    };
    store.change(run, Time(2), &[item]).map(drop)
}

/// Damages one block with contents. Only the objects that use it give an error.
fn damaged_contents(model: &Model, disk: MemoryDisk) {
    let mut store = Store::open(disk).unwrap();
    let errors = model.compare(&mut store);
    assert!(
        errors
            .iter()
            .all(|(_, error)| *error == Error::ContentsDamaged)
    );
    let first = errors.first().unwrap().0;
    // Versions of only one object share a block.
    assert!(
        errors.iter().all(|(object, _)| *object == first),
        "{errors:?}"
    );
    assert!(!store.is_read_only());
    try_to_save(&mut store).unwrap();
    // The damaged file can get new contents.
    let (base, version) = model.current(first).unwrap();
    if !version.removed {
        let run = start(&mut store, "edit");
        let mut new = version.contents.to_vec();
        new.push(1);
        let item = Item::Contents {
            object: first,
            base,
            contents: &new,
        };
        save(&mut store, run, item).unwrap();
        assert_eq!(contents(&mut store, first, base.0 + 1).unwrap(), new);
    }
}

/// Damages one block of the record. The store finds this when it reads the block,
/// and then it never writes.
fn damaged_record(model: &Model, disk: MemoryDisk, is_node: bool) -> usize {
    let mut store = Store::open(disk).unwrap();
    let writes = store.disk().writes();
    let errors = model.compare(&mut store);
    assert_eq!(
        !errors.is_empty(),
        is_node,
        "the reads use each node of the tree"
    );
    assert!(
        errors
            .iter()
            .all(|(_, error)| *error == Error::RecordDamaged)
    );
    assert_eq!(store.is_read_only(), !errors.is_empty());
    let saved = try_to_save(&mut store);
    match saved {
        // The save did not need this block of the counters.
        Ok(()) => assert_eq!(errors, []),
        Err(Error::ReadOnly) => assert_ne!(errors, []),
        Err(error) => assert_eq!(error, Error::RecordDamaged),
    }
    if saved.is_err() {
        assert!(store.is_read_only());
        assert_eq!(store.disk().writes(), writes, "a write after damage");
        assert_eq!(try_to_save(&mut store), Err(Error::ReadOnly));
    }
    usize::from(saved.is_err())
}

#[test]
fn changed_byte_in_any_block_gives_an_error_and_never_wrong_data() {
    let mut damaged = [0, 0];
    let mut found = 0;
    for seed in 0..40 {
        let mut random = Random(seed);
        let sizes = if seed % 4 > 0 {
            small_sizes(&mut random)
        } else {
            Sizes::default()
        };
        let mut world = World::with(sizes, random);
        for _ in 0..60 {
            world.step();
        }
        world.restart();
        let disk = world.store.disk().clone();
        let image = check(&disk);
        for block in image.counters.keys() {
            let mut disk = disk.clone();
            let bits = 1 << world.random.below(8);
            disk.flip(*block, world.random.below(4096), bits);
            if world.random.chance(10) {
                // The disk cannot read the block at all.
                disk.bad_blocks.push(*block);
            }
            if HEADERS.as_flattened().contains(block) {
                // The second copy of the header is still good.
                let mut store = Store::open(disk).unwrap();
                assert_eq!(world.saved.compare(&mut store), []);
            } else if image.contents.contains(block) {
                damaged[0] += 1;
                damaged_contents(&world.saved, disk);
            } else {
                damaged[1] += 1;
                found += damaged_record(&world.saved, disk, image.nodes.contains(block));
            }
        }
    }
    println!("damaged blocks with contents: {}, all found", damaged[0]);
    println!(
        "damaged blocks of the record: {}, found: {found}",
        damaged[1]
    );
    assert!(damaged[0] > 500 && found > 400);
}

#[test]
fn damaged_headers_never_give_wrong_data() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let a = new_file(&mut store, run, "a", b"1");
    let item = Item::Contents {
        object: a,
        base: VersionNumber(1),
        contents: b"2",
    };
    save(&mut store, run, item).unwrap();
    // Save 2 is in blocks 0 and 1, and save 1 is in blocks 256 and 257.
    let disk = store.into_disk();
    let damage = |blocks: &[u64]| {
        let mut disk = disk.clone();
        for block in blocks {
            disk.flip(*block, 200, 1);
        }
        disk.log.clear();
        disk
    };
    let mut store = Store::open(damage(&[1, 256, 257])).unwrap();
    assert_eq!(contents(&mut store, a, 2).unwrap(), b"2");
    // When a save is not complete, the one before it is the last complete save.
    let mut store = Store::open(damage(&[0, 1])).unwrap();
    assert_eq!(store.current(a).unwrap().unwrap().number, VersionNumber(1));
    assert_eq!(contents(&mut store, a, 1).unwrap(), b"1");
    // No header is correct. The store never makes a new store there.
    let error = Store::open(damage(&[0, 1, 256, 257])).unwrap_err();
    assert_eq!(error, Error::NoStore);
}

/// Two different blocks can have the same checksum. Then the store compares the
/// bytes, and does not share the block.
#[test]
fn different_blocks_with_the_same_checksum_are_not_shared() {
    // These bits are the polynomial of the checksum, so they do not change it.
    let same_checksum = [0xf1, 0x76, 0xec, 0x05, 0x01];
    let first = bytes(1, 8192);
    let mut second = first.clone();
    for (byte, bits) in second[100..].iter_mut().zip(same_checksum) {
        *byte ^= bits;
    }
    let checksum = |data: &[u8]| crate::tool::checksum(&data[..4096]);
    assert_eq!(checksum(&first), checksum(&second));
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let object = new_file(&mut store, run, "a", &first);
    let item = Item::Contents {
        object,
        base: VersionNumber(1),
        contents: &second,
    };
    save(&mut store, run, item).unwrap();
    let mut store = open_again(store);
    assert!(contents(&mut store, object, 1).unwrap() == first);
    assert!(contents(&mut store, object, 2).unwrap() == second);
    assert_eq!(check(store.disk()).contents.len(), 3);
}

#[test]
fn run_ends_and_reads_are_not_kept_when_the_store_is_read_only() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let file = new_file(&mut store, run, "a", b"");
    let mut disk = store.into_disk();
    // The flush at the start still works.
    disk.good_writes = 1;
    let mut store = Store::open(disk).unwrap();
    let runs = [start(&mut store, "edit"), start(&mut store, "copy")];
    assert_eq!(store.end_run(runs[0], Time(2), 0), Err(Error::WriteFailed));
    assert_eq!(store.end_run(runs[0], Time(2), 0), Err(Error::NoRun));
    store.open_object(runs[1], file, Time(3)).unwrap();
    assert_eq!(store.reads(runs[1]).unwrap(), []);
    assert_eq!(store.end_run(runs[1], Time(4), 0), Err(Error::ReadOnly));
    assert_eq!(store.end_run(runs[1], Time(4), 0), Err(Error::NoRun));
}
