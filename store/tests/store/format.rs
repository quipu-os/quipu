// SPDX-License-Identifier: GPL-3.0-or-later

//! The bytes on the disk.

use quipu_store::{Item, Sizes, Store, Time, VersionNumber};

use crate::support::disk::MemoryDisk;
use crate::support::{HOME, bytes, new_file, new_folder, new_store, save, start};
use crate::tool::check::check;
use crate::tool::{FULL, checksum};

#[test]
fn new_store_has_the_header_of_the_format() {
    let store = new_store();
    let header = store.disk().block(0);
    assert_eq!(header, store.disk().block(1));
    let image = check(store.disk());
    assert_eq!((image.save, image.depth, image.layout), (0, 1, FULL));
    assert_eq!(
        (image.next_object, image.next_run, image.next_change),
        (4, 1, 1)
    );
    // 4 blocks with the header, 1 node, 1 counter block and 1 index block.
    assert_eq!(image.free, 1024 - 7);
    assert!(image.records.is_empty());
}

#[test]
fn each_save_has_the_bytes_of_the_format() {
    let mut store = new_store();
    let edit = start(&mut store, "edit");
    let folder = new_folder(&mut store, edit, "folder");
    check(store.disk());
    let mut data = bytes(1, 150_000);
    let file = new_file(&mut store, edit, "file", &data);
    assert_eq!(check(store.disk()).contents.len(), 37 + 1);
    let copy = start(&mut store, "copy");
    store.open_object(copy, file, Time(5)).unwrap();
    data.extend(bytes(2, 9000));
    let base = VersionNumber(1);
    save(
        &mut store,
        copy,
        Item::Contents {
            object: file,
            base,
            contents: &data,
        },
    )
    .unwrap();
    // Two full blocks and the end of a third one are new, and the pointer block.
    assert_eq!(check(store.disk()).contents.len(), 38 + 4);
    let base = VersionNumber(2);
    save(
        &mut store,
        copy,
        Item::Place {
            object: file,
            base,
            folder,
            name: "new",
        },
    )
    .unwrap();
    assert_eq!(check(store.disk()).contents.len(), 42);
    let setting = Item::NewSetting {
        key: "copy/size",
        value: "1",
    };
    let setting = save(&mut store, copy, setting).unwrap().object;
    check(store.disk());
    let gone = |object, base| Item::Remove {
        object,
        base: VersionNumber(base),
    };
    store
        .change(
            edit,
            Time(8),
            &[gone(file, 3), gone(setting, 1), gone(folder, 1)],
        )
        .unwrap();
    check(store.disk());
    store.end_run(copy, Time(9), 1).unwrap();
    let image = check(store.disk());
    assert_eq!(image.save, 7);
    assert_eq!(
        (image.next_object, image.next_run, image.next_change),
        (7, 3, 7)
    );
}

#[test]
fn deep_tree_has_the_bytes_of_the_format() {
    let sizes = Sizes {
        node: 512,
        pointer_block: 3,
        version: 2,
        counter_block: 16,
        index_block: 8,
        inline: 0,
    };
    let mut store = Store::open_with(MemoryDisk::new(2000), sizes).unwrap();
    check(store.disk());
    let run = start(&mut store, "copy");
    let mut files = Vec::new();
    for number in 0..100_usize {
        let name = format!("file {:02} {}", number * 37 % 100, "x".repeat(number / 2));
        let data = bytes(number as u8, number * number * 8);
        files.push(new_file(&mut store, run, &name, &data));
        check(store.disk());
    }
    assert!(check(store.disk()).depth >= 3);
    for (number, object) in files.iter().enumerate() {
        let base = VersionNumber(1);
        let item = match number % 3 {
            0 => Item::Remove {
                object: *object,
                base,
            },
            1 => Item::Contents {
                object: *object,
                base,
                contents: b"small",
            },
            _ => Item::Place {
                object: *object,
                base,
                folder: HOME,
                name: &format!("{number}"),
            },
        };
        save(&mut store, run, item).unwrap();
        check(store.disk());
    }
}

/// Many names go away in one change, so nodes and also full parts of the tree
/// become empty.
#[test]
fn tree_shrinks_when_all_files_are_removed() {
    let sizes = Sizes {
        node: 512,
        ..Sizes::default()
    };
    for count in 1..=80 {
        let mut store = Store::open_with(MemoryDisk::new(1024), sizes).unwrap();
        let run = start(&mut store, "copy");
        let names: Vec<_> = (0..count)
            .map(|i| format!("{i:03}{}", "x".repeat(80)))
            .collect();
        let new = |name| Item::NewFile {
            folder: HOME,
            name,
            contents: b"",
        };
        let items: Vec<_> = names.iter().map(|name| new(name)).collect();
        let change = store.change(run, Time(1), &items).unwrap();
        let base = VersionNumber(1);
        let items = change.items.iter().map(|item| Item::Remove {
            object: item.object,
            base,
        });
        let items: Vec<_> = items.collect();
        store.change(run, Time(2), &items).unwrap();
        check(store.disk());
        assert_eq!(store.list(HOME).unwrap(), []);
    }
}

/// The disk images prove that the library has the same checksum as the tool.
#[test]
fn checksum_has_the_published_values() {
    // The check value of CRC-32C, and two examples of RFC 3720, B.4.
    assert_eq!(checksum(b"123456789"), 0xe306_9283);
    assert_eq!(checksum(&[0; 32]), 0x8a91_36aa);
    assert_eq!(checksum(&[0xff; 32]), 0x62a8_ab43);
}
