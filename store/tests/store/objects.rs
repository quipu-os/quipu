// SPDX-License-Identifier: GPL-3.0-or-later

//! Files, folders and settings, and their versions.

use crate::support::disk::MemoryDisk;
use crate::support::random::Random;
use crate::support::{
    HOME, SETTINGS, bytes, contents, new_file, new_folder, new_store, open_again, save, start,
};
use crate::tool::check::{check, header};
use crate::tool::{checksum, u64_at};
use quipu_store::{Error, Item, Kind, ObjectNumber, Sizes, Store, Time, VersionNumber};

/// Sizes on each side of a limit: in the version, one block, 32 pointers in the
/// version, and one or more pointer blocks.
const FILE_SIZES: [usize; 12] = [
    0, 1, 1024, 1025, 4095, 4096, 4097, 131_072, 131_073, 1_396_736, 1_396_737, 2_000_000,
];

#[test]
fn file_has_the_same_contents_after_a_restart() {
    for size in FILE_SIZES {
        let data = bytes(1, size);
        let mut store = new_store();
        let run = start(&mut store, "edit");
        let file = new_file(&mut store, run, "notes.txt", &data);
        assert!(contents(&mut store, file, 1).unwrap() == data, "{size}");
        let mut store = open_again(store);
        assert_eq!(store.find(HOME, "notes.txt").unwrap(), Some(file));
        assert!(contents(&mut store, file, 1).unwrap() == data, "{size}");
    }
}

#[test]
fn any_part_of_a_file_can_be_read() {
    let data = bytes(1, 400_000);
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let file = new_file(&mut store, run, "large", &data);
    let version = store.current(file).unwrap().unwrap();
    assert_eq!(version.size(), 400_000);
    for (from, length) in [
        (0, 1),
        (0, 4096),
        (4095, 2),
        (131_071, 8194),
        (399_999, 1),
        (399_999, 100),
        (400_000, 5),
        (u64::MAX, 5),
        (7, 0),
    ] {
        let mut part = vec![0; length];
        let count = store.read(&version, from, &mut part).unwrap();
        let start = usize::try_from(from).unwrap_or(usize::MAX).min(data.len());
        let expected = &data[start..start.saturating_add(length).min(data.len())];
        assert!(&part[..count] == expected, "{from} {length}");
    }
}

#[test]
fn new_contents_make_a_new_version_and_the_old_one_stays() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let file = new_file(&mut store, run, "notes.txt", b"one");
    let item = Item::Contents {
        object: file,
        base: VersionNumber(1),
        contents: b"two",
    };
    let saved = save(&mut store, run, item).unwrap();
    assert_eq!(
        (saved.object, saved.old, saved.new),
        (file, Some(VersionNumber(1)), VersionNumber(2))
    );
    let mut store = open_again(store);
    assert_eq!(
        store.current(file).unwrap().unwrap().number,
        VersionNumber(2)
    );
    assert_eq!(contents(&mut store, file, 1).unwrap(), b"one");
    assert_eq!(contents(&mut store, file, 2).unwrap(), b"two");
    assert_eq!(store.version(file, VersionNumber(3)).unwrap(), None);
}

#[test]
fn file_keeps_its_number_and_history_when_its_place_changes() {
    let mut store = new_store();
    let run = start(&mut store, "rename");
    let data = bytes(3, 9000);
    let file = new_file(&mut store, run, "plan.txt", &data);
    let folder = new_folder(&mut store, run, "projects");
    let item = Item::Place {
        object: file,
        base: VersionNumber(1),
        folder,
        name: "old plan.txt",
    };
    save(&mut store, run, item).unwrap();
    let mut store = open_again(store);
    assert_eq!(store.find(HOME, "plan.txt").unwrap(), None);
    assert_eq!(store.find(folder, "old plan.txt").unwrap(), Some(file));
    let versions = store.versions(file).unwrap();
    let places: Vec<_> = versions
        .iter()
        .map(|v| (v.number.0, v.folder, v.name.as_str()))
        .collect();
    assert_eq!(places, [(1, HOME, "plan.txt"), (2, folder, "old plan.txt")]);
    assert!(contents(&mut store, file, 2).unwrap() == data);
}

#[test]
fn removed_object_keeps_its_history_and_its_number_is_not_used_again() {
    let mut store = new_store();
    let run = start(&mut store, "delete");
    let file = new_file(&mut store, run, "notes.txt", b"text");
    save(
        &mut store,
        run,
        Item::Remove {
            object: file,
            base: VersionNumber(1),
        },
    )
    .unwrap();
    let mut store = open_again(store);
    let run = start(&mut store, "edit");
    assert_eq!(store.find(HOME, "notes.txt").unwrap(), None);
    assert_eq!(store.list(HOME).unwrap(), []);
    let removed = store.current(file).unwrap().unwrap();
    assert!(removed.removed);
    assert_eq!(
        (removed.name.as_str(), removed.folder, removed.size()),
        ("notes.txt", HOME, 0)
    );
    assert_eq!(contents(&mut store, file, 1).unwrap(), b"text");
    let new = new_file(&mut store, run, "notes.txt", b"new");
    assert_ne!(new, file);
    assert_eq!(store.find(HOME, "notes.txt").unwrap(), Some(new));
}

#[test]
fn folder_lists_only_its_own_names_in_order() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let folder = new_folder(&mut store, run, "projects");
    let b = new_file(&mut store, run, "b", b"");
    let a = new_file(&mut store, run, "a", b"");
    let item = Item::NewFile {
        folder,
        name: "inside",
        contents: b"",
    };
    let inside = save(&mut store, run, item).unwrap().object;
    let mut store = open_again(store);
    let mut list = |folder| -> Vec<(String, ObjectNumber)> {
        let entries = store.list(folder).unwrap();
        entries.into_iter().map(|e| (e.name, e.object)).collect()
    };
    assert_eq!(
        list(HOME),
        [
            ("a".into(), a),
            ("b".into(), b),
            ("projects".into(), folder)
        ]
    );
    assert_eq!(list(folder), [("inside".into(), inside)]);
    assert_eq!(list(SETTINGS), []);
}

#[test]
fn setting_is_the_same_object_after_it_was_removed() {
    let mut store = new_store();
    let run = start(&mut store, "set");
    let new = |value| Item::NewSetting {
        key: "format/width",
        value,
    };
    let first = save(&mut store, run, new("80")).unwrap();
    let setting = first.object;
    assert_eq!(store.current(setting).unwrap().unwrap().kind, Kind::Setting);
    save(
        &mut store,
        run,
        Item::Remove {
            object: setting,
            base: VersionNumber(1),
        },
    )
    .unwrap();
    assert_eq!(store.find(SETTINGS, "format/width").unwrap(), None);
    assert_eq!(store.list(SETTINGS).unwrap(), []);
    let mut store = open_again(store);
    let run = start(&mut store, "set");
    let again = save(&mut store, run, new("100")).unwrap();
    assert_eq!(
        (again.object, again.old, again.new),
        (setting, Some(VersionNumber(2)), VersionNumber(3))
    );
    assert_eq!(store.find(SETTINGS, "format/width").unwrap(), Some(setting));
    assert_eq!(contents(&mut store, setting, 1).unwrap(), b"80");
    assert_eq!(contents(&mut store, setting, 3).unwrap(), b"100");
}

/// The number of blocks that a save wrote, without the two copies of the header.
fn written(store: &mut Store<MemoryDisk>, work: impl FnOnce(&mut Store<MemoryDisk>)) -> usize {
    let before = store.disk().writes();
    work(store);
    store.disk().writes() - before - 2
}

#[test]
fn versions_share_equal_blocks() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let old = bytes(1, 400_000);
    let file = new_file(&mut store, run, "a", &old);
    let contents_of = |store: &Store<MemoryDisk>| check(store.disk()).contents.len();
    let before = contents_of(&store);
    let mut write = |base, contents: &[u8]| {
        let base = VersionNumber(base);
        save(
            &mut store,
            run,
            Item::Contents {
                object: file,
                base,
                contents,
            },
        )
        .unwrap();
        contents_of(&store)
    };
    // One changed byte needs one new block with data and one new pointer block.
    let mut new = old.clone();
    new[200_000] ^= 1;
    assert_eq!(write(1, &new), before + 2);
    // A new block at the start moves all others. Only the pointers are new.
    let moved = [&[9; 4096], new.as_slice()].concat();
    assert_eq!(write(2, &moved), before + 4);
    // The same contents again need nothing.
    assert_eq!(write(3, &moved), before + 4);
}

/// The new version takes an equal block at the same place first, so the pointer
/// blocks that did not change stay equal.
#[test]
fn versions_share_pointer_blocks_of_equal_contents() {
    let mut store = Store::open(MemoryDisk::new(2048)).unwrap();
    let run = start(&mut store, "edit");
    let mut data = vec![7; 1000 * 4096];
    let file = new_file(&mut store, run, "a", &data);
    let before = check(store.disk()).contents.len();
    data[0] = 8;
    let (object, base) = (file, VersionNumber(1));
    let contents = &data;
    save(
        &mut store,
        run,
        Item::Contents {
            object,
            base,
            contents,
        },
    )
    .unwrap();
    assert_eq!(check(store.disk()).contents.len(), before + 2);
}

#[test]
fn small_change_writes_few_blocks() {
    let mut store = Store::open(MemoryDisk::new(4096)).unwrap();
    let run = start(&mut store, "copy");
    let names: Vec<_> = (0..1000).map(|number| format!("file {number}")).collect();
    let new = |name| Item::NewFile {
        folder: HOME,
        name,
        contents: b"",
    };
    let items: Vec<_> = names.iter().map(|name| new(name)).collect();
    let change = store.change(run, Time(1), &items).unwrap();
    for item in &change.items {
        store.open_object(run, item.object, Time(2)).unwrap();
    }
    // The first save after the reads has all reads. The next one does not write
    // them again.
    let first = written(&mut store, |store| {
        new_file(store, run, "b", b"");
    });
    let second = written(&mut store, |store| {
        new_file(store, run, "c", b"");
    });
    assert!(first > 20, "{first} blocks");
    // For each kind of record, the leaf, and also the nodes above. Then the
    // counters.
    assert!(second <= 8, "{second} blocks");
}

/// Most new records come after all others of their kind. The tree must not leave
/// half of each node empty.
#[test]
fn tree_has_few_empty_places() {
    let mut store = Store::open(MemoryDisk::new(4096)).unwrap();
    let run = start(&mut store, "edit");
    let file = new_file(&mut store, run, "a", b"");
    for base in 1..2000 {
        let contents = base.to_string();
        let base = VersionNumber(base);
        let item = Item::Contents {
            object: file,
            base,
            contents: contents.as_bytes(),
        };
        save(&mut store, run, item).unwrap();
    }
    let used = used_part(&store);
    assert!(used > 85, "{used} percent");
    // The record of the run does not change any more, so its node stays.
    let blocks = written(&mut store, |store| {
        new_file(store, run, "b", b"");
    });
    assert!(blocks <= 7, "{blocks} blocks");
}

/// How much of the nodes has records, in percent.
fn used_part(store: &Store<MemoryDisk>) -> usize {
    let image = check(store.disk());
    let sizes = image
        .records
        .iter()
        .map(|(key, value)| 4 + key.len() + value.len());
    sizes.sum::<usize>() * 100 / (image.nodes.len() * 4096)
}

/// The names of new files come in a random order, so the new records go between the
/// others.
#[test]
fn tree_with_random_names_has_no_nodes_that_are_almost_empty() {
    let mut store = Store::open(MemoryDisk::new(4096)).unwrap();
    let mut random = Random(1);
    for _ in 0..2000 {
        let run = start(&mut store, "edit");
        let name = format!("{:x}{}", random.next(), "x".repeat(100));
        let file = new_file(&mut store, run, &name, b"");
        store.open_object(run, file, Time(1)).unwrap();
    }
    let used = used_part(&store);
    assert!(used > 72, "{used} percent");
}

#[test]
fn disk_is_full_only_when_few_blocks_are_free() {
    for size in [1024, 1025, 1100] {
        let mut store = Store::open(MemoryDisk::new(size)).unwrap();
        let run = start(&mut store, "edit");
        let file = new_file(&mut store, run, "a", &bytes(0, 3000));
        let error = (1..).find_map(|base| {
            let contents = &[bytes(0, 3000), u32::to_le_bytes(base).to_vec()].concat();
            let base = VersionNumber(base);
            save(
                &mut store,
                run,
                Item::Contents {
                    object: file,
                    base,
                    contents,
                },
            )
            .err()
        });
        assert_eq!(error, Some(Error::DiskFull));
        // 64 blocks are the reserve, and one save needs about 6 blocks.
        let free = u64_at(&header(store.disk()), 80);
        assert!(
            (64..64 + 12).contains(&free),
            "{free} free blocks of {size}"
        );
    }
}

/// A program can make blocks that are different and have the same checksum.
#[test]
fn equal_checksums_do_not_make_a_save_slow() {
    // Adding this pattern at any place does not change a CRC-32C.
    let pattern = (0x1_05ec_76f1_u64 << 7).to_le_bytes();
    let block = |number: usize| {
        let mut block = [0; 4096];
        for bit in 0..10 {
            if number >> bit & 1 == 1 {
                block[bit * 8..][..8].copy_from_slice(&pattern);
            }
        }
        block
    };
    assert_eq!(checksum(&block(3)), checksum(&block(0)));
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let old: Vec<_> = (0..200).flat_map(block).collect();
    let new: Vec<_> = (200..400).flat_map(block).collect();
    let file = new_file(&mut store, run, "a", &old);
    let before = store.disk().reads;
    let base = VersionNumber(1);
    save(
        &mut store,
        run,
        Item::Contents {
            object: file,
            base,
            contents: &new,
        },
    )
    .unwrap();
    let reads = store.disk().reads - before;
    assert!(reads < 200 * 10, "{reads} blocks read");
    assert!(contents(&mut store, file, 2).unwrap() == new);
    // The store still finds an equal block after some different ones.
    let old: Vec<_> = (0..6).flat_map(block).collect();
    let new: Vec<_> = (0..6).rev().flat_map(block).collect();
    let file = new_file(&mut store, run, "b", &old);
    let before = check(store.disk()).contents.len();
    let (object, base, contents) = (file, VersionNumber(1), &new);
    save(
        &mut store,
        run,
        Item::Contents {
            object,
            base,
            contents,
        },
    )
    .unwrap();
    assert_eq!(check(store.disk()).contents.len(), before);
}

/// The store checks that no folder is in itself. The way to the top is long here,
/// and the store goes there only one time for all items of a change.
#[test]
fn change_in_a_deep_folder_is_not_slow() {
    let sizes = Sizes {
        node: 512,
        ..Sizes::default()
    };
    let mut store = Store::open_with(MemoryDisk::new(1 << 16), sizes).unwrap();
    let run = start(&mut store, "copy");
    let name = "x".repeat(100);
    let mut next = 4;
    for _ in 0..14 {
        let folders = (next..next + 1024).map(|number| {
            let folder = if number == 4 {
                HOME
            } else {
                ObjectNumber(number - 1)
            };
            Item::NewFolder {
                folder,
                name: &name,
            }
        });
        store
            .change(run, Time(1), &folders.collect::<Vec<_>>())
            .unwrap();
        next += 1024;
    }
    let mut store = open_again(store);
    let run = start(&mut store, "copy");
    let names: Vec<_> = (0..20).map(|number| format!("{number}")).collect();
    let folder = ObjectNumber(next - 1);
    let files = names.iter().map(|name| Item::NewFile {
        folder,
        name,
        contents: b"",
    });
    let before = store.disk().reads;
    store
        .change(run, Time(1), &files.collect::<Vec<_>>())
        .unwrap();
    let reads = store.disk().reads - before;
    // More nodes than the store keeps in memory, so a second way reads them again.
    assert!((4096..3 * 4096).contains(&reads), "{reads} blocks read");
}

#[test]
fn record_stays_in_memory() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    for number in 0..200 {
        new_file(&mut store, run, &format!("file {number}"), b"");
    }
    let first = store.list(HOME).unwrap();
    let before = store.disk().reads;
    assert_eq!(store.list(HOME).unwrap(), first);
    assert_eq!(store.disk().reads, before);
}
