// SPDX-License-Identifier: GPL-3.0-or-later

//! The rules for a change, and the names and limits.

use crate::support::disk::MemoryDisk;
use crate::support::{
    HOME, SETTINGS, bytes, contents, new_file, new_folder, new_store, open_again, save, start,
};
use quipu_store::{Error, Item, Kind, NewRun, ObjectNumber, RunNumber, Store, Time, VersionNumber};

const FIRST: VersionNumber = VersionNumber(1);
const SECOND: VersionNumber = VersionNumber(2);

fn file<'a>(folder: ObjectNumber, name: &'a str, contents: &'a [u8]) -> Item<'a> {
    Item::NewFile {
        folder,
        name,
        contents,
    }
}

fn place(object: ObjectNumber, folder: ObjectNumber, name: &str) -> Item<'_> {
    Item::Place {
        object,
        base: FIRST,
        folder,
        name,
    }
}

fn remove(object: ObjectNumber) -> Item<'static> {
    Item::Remove {
        object,
        base: FIRST,
    }
}

/// Tries a change that the store must refuse. Then nothing is different, also on
/// the disk.
fn refused(store: &mut Store<MemoryDisk>, run: RunNumber, items: &[Item<'_>]) -> Error {
    let before = store.disk().log.len();
    let error = store.change(run, Time(9), items).unwrap_err();
    assert_eq!(store.disk().log.len(), before, "{error:?} after a write");
    assert!(!store.is_read_only());
    error
}

#[test]
fn change_from_an_old_version_is_refused() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let a = new_file(&mut store, run, "a", b"1");
    let write = |base| Item::Contents {
        object: a,
        base,
        contents: b"2",
    };
    save(&mut store, run, write(FIRST)).unwrap();
    let later = Error::ChangedLater {
        object: a,
        current: SECOND,
    };
    let place = Item::Place {
        object: a,
        base: FIRST,
        folder: HOME,
        name: "b",
    };
    for item in [write(FIRST), place, remove(a), write(VersionNumber(3))] {
        assert_eq!(refused(&mut store, run, &[item]), later);
    }
    // Also when only one item of many is old.
    let items = [file(HOME, "b", b""), write(FIRST)];
    assert_eq!(refused(&mut store, run, &items), later);
    assert_eq!(store.find(HOME, "b").unwrap(), None);
    save(
        &mut store,
        run,
        Item::Remove {
            object: a,
            base: SECOND,
        },
    )
    .unwrap();
    let later = Error::ChangedLater {
        object: a,
        current: VersionNumber(3),
    };
    assert_eq!(refused(&mut store, run, &[write(SECOND)]), later);
}

#[test]
fn one_change_has_one_item_for_each_object() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let a = new_file(&mut store, run, "a", b"1");
    let write = Item::Contents {
        object: a,
        base: FIRST,
        contents: b"2",
    };
    assert_eq!(
        refused(&mut store, run, &[write, remove(a)]),
        Error::SameObject
    );
    let setting = Item::NewSetting {
        key: "edit/width",
        value: "80",
    };
    assert_eq!(
        refused(&mut store, run, &[setting, setting]),
        Error::NameTaken
    );
}

#[test]
fn object_that_is_not_there_cannot_change() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let a = new_file(&mut store, run, "a", b"1");
    save(&mut store, run, remove(a)).unwrap();
    let removed = Item::Remove {
        object: a,
        base: SECOND,
    };
    assert_eq!(refused(&mut store, run, &[removed]), Error::NoObject);
    for object in [ObjectNumber(77), HOME, SETTINGS, ObjectNumber(0)] {
        assert_eq!(refused(&mut store, run, &[remove(object)]), Error::NoObject);
    }
}

#[test]
fn each_name_is_there_only_once_in_a_folder() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let a = new_file(&mut store, run, "a", b"1");
    let b = new_file(&mut store, run, "b", b"2");
    let folder = new_folder(&mut store, run, "f");
    let new_a = file(HOME, "a", b"");
    for items in [
        vec![new_a],
        vec![Item::NewFolder {
            folder: HOME,
            name: "b",
        }],
        vec![place(a, HOME, "b")],
        vec![file(HOME, "c", b""), file(HOME, "c", b"")],
        // `a` is in the change, but it keeps its name.
        vec![
            Item::Contents {
                object: a,
                base: FIRST,
                contents: b"",
            },
            new_a,
        ],
    ] {
        assert_eq!(refused(&mut store, run, &items), Error::NameTaken);
    }
    // Large and small letters are different, and so are folders.
    store
        .change(
            run,
            Time(2),
            &[file(HOME, "A", b""), file(folder, "a", b"")],
        )
        .unwrap();
    // The names change together.
    store
        .change(run, Time(3), &[place(a, HOME, "b"), place(b, HOME, "a")])
        .unwrap();
    let mut store = open_again(store);
    assert_eq!(store.find(HOME, "a").unwrap(), Some(b));
    assert_eq!(store.find(HOME, "b").unwrap(), Some(a));
    // A new file gets the name of a file that goes away in the same change.
    let run = start(&mut store, "edit");
    let gone = Item::Remove {
        object: a,
        base: SECOND,
    };
    let change = store
        .change(run, Time(4), &[gone, file(HOME, "b", b"new")])
        .unwrap();
    let new = change.items[1].object;
    assert_eq!(store.find(HOME, "b").unwrap(), Some(new));
    assert_eq!(contents(&mut store, new, 1).unwrap(), b"new");
}

#[test]
fn folder_must_exist() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let a = new_file(&mut store, run, "a", b"1");
    let old = new_folder(&mut store, run, "old");
    save(&mut store, run, remove(old)).unwrap();
    let folder = new_folder(&mut store, run, "f");
    for no_folder in [a, old, SETTINGS, ObjectNumber(0), ObjectNumber(500)] {
        let new = file(no_folder, "x", b"");
        assert_eq!(refused(&mut store, run, &[new]), Error::NoFolder);
        let moved = place(a, no_folder, "a");
        // A file is not a folder, so it can also not be in itself.
        let expected = if no_folder == a {
            Error::FolderInItself
        } else {
            Error::NoFolder
        };
        assert_eq!(refused(&mut store, run, &[moved]), expected);
        assert_eq!(
            store.list(no_folder),
            match no_folder {
                SETTINGS => Ok(vec![]),
                _ => Err(Error::NoFolder),
            }
        );
    }
    let items = [remove(folder), file(folder, "x", b"")];
    assert_eq!(refused(&mut store, run, &items), Error::NoFolder);
}

#[test]
fn folder_is_never_in_itself() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let [a, b, c] = ["a", "b", "c"].map(|name| new_folder(&mut store, run, name));
    let f = new_file(&mut store, run, "file", b"");
    assert_eq!(
        refused(&mut store, run, &[place(a, a, "a")]),
        Error::FolderInItself
    );
    // `a` in `b` and `b` in `a`, also when a different object goes into this ring.
    let ring = [place(a, b, "a"), place(b, a, "b")];
    assert_eq!(refused(&mut store, run, &ring), Error::FolderInItself);
    let ring = [place(f, a, "f"), ring[0], ring[1]];
    assert_eq!(refused(&mut store, run, &ring), Error::FolderInItself);
    store
        .change(run, Time(1), &[place(b, a, "b"), place(c, b, "c")])
        .unwrap();
    assert_eq!(
        refused(&mut store, run, &[place(a, c, "a")]),
        Error::FolderInItself
    );
}

#[test]
fn only_an_empty_folder_can_be_removed() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let folder = new_folder(&mut store, run, "f");
    let a = save(&mut store, run, file(folder, "a", b""))
        .unwrap()
        .object;
    let b = save(&mut store, run, file(folder, "b", b""))
        .unwrap()
        .object;
    let gone = remove(folder);
    for items in [
        vec![gone],
        vec![gone, remove(a)],
        vec![gone, remove(a), place(b, folder, "c")],
    ] {
        assert_eq!(refused(&mut store, run, &items), Error::FolderNotEmpty);
    }
    store
        .change(run, Time(2), &[gone, remove(a), place(b, HOME, "b")])
        .unwrap();
    assert_eq!(store.find(HOME, "f").unwrap(), None);
    assert_eq!(store.list(folder), Err(Error::NoFolder));
    assert_eq!(store.find(HOME, "b").unwrap(), Some(b));
}

#[test]
fn name_outside_the_rules_is_refused() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let a = new_file(&mut store, run, "a", b"");
    let long = "é".repeat(128);
    for name in [
        "", ".", "..", "a/b", "*", "a\"", "a\nb", "\u{7f}", "\u{85}", &long,
    ] {
        for item in [
            file(HOME, name, b""),
            Item::NewFolder { folder: HOME, name },
            place(a, HOME, name),
        ] {
            assert_eq!(
                refused(&mut store, run, &[item]),
                Error::BadName,
                "{name:?}"
            );
        }
    }
    let longest = "x".repeat(255);
    let good = [" ", "...", ".a", "a b", "Größe 文 😀", "a'b\\c", &longest];
    for name in good {
        new_file(&mut store, run, name, name.as_bytes());
    }
    let mut store = open_again(store);
    for name in good {
        let object = store.find(HOME, name).unwrap().unwrap();
        assert_eq!(store.current(object).unwrap().unwrap().name, name);
    }
}

#[test]
fn setting_outside_the_rules_is_refused() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let long = format!("edit/{}", "x".repeat(251));
    let set = |key, value| Item::NewSetting { key, value };
    for key in [
        "",
        "width",
        "edit/",
        "/width",
        "Edit/width",
        "4edit/w",
        "edit/a/b",
        "é/w",
        &long,
    ] {
        assert_eq!(
            refused(&mut store, run, &[set(key, "")]),
            Error::BadName,
            "{key:?}"
        );
    }
    let longest = "é".repeat(512);
    let too_long = format!("{longest}x");
    assert_eq!(
        refused(&mut store, run, &[set("edit/a", &too_long)]),
        Error::TooLarge
    );
    assert_eq!(
        refused(&mut store, run, &[set("edit/a", "a\0")]),
        Error::NotText
    );
    let a = save(&mut store, run, set("edit/a", &longest))
        .unwrap()
        .object;
    let write = |contents| Item::Contents {
        object: a,
        base: FIRST,
        contents,
    };
    assert_eq!(
        refused(&mut store, run, &[write(too_long.as_bytes())]),
        Error::TooLarge
    );
    assert_eq!(refused(&mut store, run, &[write(b"\xff")]), Error::NotText);
    assert_eq!(
        refused(&mut store, run, &[set("edit/a", "")]),
        Error::NameTaken
    );
    assert_eq!(
        refused(&mut store, run, &[place(a, HOME, "a")]),
        Error::WrongKind
    );
    save(&mut store, run, write(b"80")).unwrap();
    save(&mut store, run, set(&long[..255], "")).unwrap();
    let setting = store.current(a).unwrap().unwrap();
    assert_eq!((setting.kind, setting.folder), (Kind::Setting, SETTINGS));
    assert_eq!(contents(&mut store, a, 2).unwrap(), b"80");
}

#[test]
fn folder_has_no_contents() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let object = new_folder(&mut store, run, "f");
    let item = Item::Contents {
        object,
        base: FIRST,
        contents: b"",
    };
    assert_eq!(refused(&mut store, run, &[item]), Error::WrongKind);
}

#[test]
fn change_over_a_limit_is_refused() {
    let mut store = Store::open(MemoryDisk::new(16 << 10)).unwrap();
    let run = start(&mut store, "copy");
    assert_eq!(refused(&mut store, run, &[]), Error::EmptyChange);
    let names: Vec<_> = (0..1025).map(|i| format!("file {i}")).collect();
    let items: Vec<_> = names.iter().map(|name| file(HOME, name, b"")).collect();
    assert_eq!(refused(&mut store, run, &items), Error::TooLarge);
    store.change(run, Time(2), &items[..1024]).unwrap();
    assert_eq!(store.list(HOME).unwrap().len(), 1024);

    let data = bytes(1, (16 << 20) + 1);
    assert_eq!(
        refused(&mut store, run, &[file(HOME, "large", &data)]),
        Error::TooLarge
    );
    let (first, second) = data.split_at(8 << 20);
    let items = [file(HOME, "one", first), file(HOME, "two", second)];
    assert_eq!(refused(&mut store, run, &items), Error::TooLarge);
    let large = new_file(&mut store, run, "large", &data[..16 << 20]);
    let mut store = open_again(store);
    assert!(contents(&mut store, large, 1).unwrap() == data[..16 << 20]);
}

#[test]
fn run_with_a_wrong_program_or_command_is_refused() {
    let mut store = new_store();
    for program in ["", "Edit", "4edit", "my program", "é"] {
        let error = store.start_run(&NewRun::new(program, ""), Time(1));
        assert_eq!(error, Err(Error::BadName), "{program:?}");
    }
    let longest = "a".repeat(255);
    let error = store.start_run(&NewRun::new(&format!("{longest}a"), ""), Time(1));
    assert_eq!(error, Err(Error::BadName));
    let command = "é".repeat(500);
    let long = format!("{command}x");
    let error = store.start_run(&NewRun::new("edit2", &long), Time(1));
    assert_eq!(error, Err(Error::TooLarge));
    let run = store
        .start_run(&NewRun::new(&longest, &command), Time(1))
        .unwrap();
    assert_eq!(run, RunNumber(1));
    store.end_run(run, Time(2), 0).unwrap();
    let mut store = open_again(store);
    assert_eq!(store.run(run).unwrap().unwrap().command, command);
}

#[test]
fn full_disk_keeps_the_reserve_and_all_files() {
    let mut store = Store::open(MemoryDisk::new(1024)).unwrap();
    let run = start(&mut store, "copy");
    let mut files = Vec::new();
    let error = loop {
        let name = format!("file {}", files.len());
        let data = bytes(files.len() as u8, 100_000);
        match save(&mut store, run, file(HOME, &name, &data)) {
            Ok(item) => files.push((item.object, data)),
            Err(error) => break error,
        }
    };
    assert_eq!(error, Error::DiskFull);
    assert!(!store.is_read_only());
    // A new store uses 7 of the 1,024 blocks, 64 are the reserve, and each file
    // needs 25 blocks and some for the record.
    assert!((30..=38).contains(&files.len()), "{} files", files.len());
    // A small change can still fit. The reserve stays free.
    let mut small = 0;
    while save(&mut store, run, file(HOME, &format!("small {small}"), b"")).is_ok() {
        small += 1;
    }
    let mut store = open_again(store);
    let run = start(&mut store, "copy");
    assert_eq!(
        refused(&mut store, run, &[file(HOME, "x", &[1; 5000])]),
        Error::DiskFull
    );
    assert_eq!(store.list(HOME).unwrap().len(), files.len() + small);
    for (object, data) in files {
        assert!(contents(&mut store, object, 1).unwrap() == data);
    }
}
