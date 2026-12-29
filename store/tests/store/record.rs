// SPDX-License-Identifier: GPL-3.0-or-later

//! The record: runs, changes and reads.

use crate::support::disk::MemoryDisk;
use crate::support::{HOME, new_file, new_store, open_again, save, start};
use quipu_store::{
    ChangeNumber, Error, Item, NewRun, ProgramFile, Read, Run, RunNumber, Store, Time,
    VersionNumber,
};

const FORMAT: NewRun<'static> = NewRun {
    program: "format",
    file: ProgramFile {
        length: 7000,
        checksum: 0x1234_5678,
    },
    command: "format notes.txt \"my tasks.txt\"",
    started_by: None,
    by_hand: false,
};

#[test]
fn run_is_in_the_record_with_all_its_fields() {
    let mut store = new_store();
    assert_eq!(store.last_run(), None);
    let first = store.start_run(&FORMAT, Time(1000)).unwrap();
    let by_hand = NewRun {
        started_by: Some(first),
        by_hand: true,
        ..NewRun::new("edit", "edit")
    };
    let second = store.start_run(&by_hand, Time(1500)).unwrap();
    assert_eq!((first, second), (RunNumber(1), RunNumber(2)));
    let mut expected = Run {
        number: first,
        program: "format".into(),
        file: FORMAT.file,
        command: FORMAT.command.into(),
        started_by: None,
        by_hand: false,
        too_old: false,
        undo: None,
        start: Time(1000),
        stop: None,
        result: 0,
    };
    assert_eq!(store.run(first).unwrap(), Some(expected.clone()));
    store.end_run(first, Time(2000), 7).unwrap();
    (expected.stop, expected.result) = (Some(Time(2000)), 7);
    assert_eq!(store.run(first).unwrap(), Some(expected.clone()));
    let mut store = open_again(store);
    assert_eq!(store.run(first).unwrap(), Some(expected));
    let edit = store.run(second).unwrap().unwrap();
    assert_eq!(
        (edit.started_by, edit.by_hand, edit.stop),
        (Some(first), true, None)
    );
    assert_eq!(store.last_run(), Some(second));
    assert_eq!(store.run(RunNumber(3)).unwrap(), None);
    assert_eq!(start(&mut store, "show"), RunNumber(3));
}

#[test]
fn changes_of_a_run_are_in_the_record_in_their_order() {
    let mut store = new_store();
    let format = start(&mut store, "format");
    let edit = start(&mut store, "edit");
    let new = |name, contents| Item::NewFile {
        folder: HOME,
        name,
        contents,
    };
    let items = [new("a", b"1"), new("b", b"2")];
    let first = store.change(format, Time(10), &items).unwrap();
    let (a, b) = (first.items[0].object, first.items[1].object);
    let other = store.change(edit, Time(20), &[new("c", b"3")]).unwrap();
    let item = Item::Remove {
        object: b,
        base: VersionNumber(1),
    };
    let last = store.change(format, Time(30), &[item]).unwrap();
    assert_eq!(
        [first.number, other.number, last.number].map(|n| n.0),
        [1, 2, 3]
    );
    assert_eq!((first.run, first.time), (format, Time(10)));
    assert_eq!(
        first
            .items
            .iter()
            .map(|i| (i.object, i.old, i.new.0))
            .collect::<Vec<_>>(),
        [(a, None, 1), (b, None, 1)]
    );
    assert_eq!(
        (last.items[0].old, last.items[0].new.0),
        (Some(VersionNumber(1)), 2)
    );
    let mut store = open_again(store);
    assert_eq!(store.changes(format).unwrap(), [first, last.clone()]);
    assert_eq!(store.changes(edit).unwrap(), core::slice::from_ref(&other));
    assert_eq!(store.find_change(ChangeNumber(2)).unwrap(), Some(other));
    assert_eq!(store.find_change(ChangeNumber(4)).unwrap(), None);
    let version = store.current(b).unwrap().unwrap();
    assert_eq!((version.run, version.change), (format, last.number));
}

fn read(run: RunNumber, object: quipu_store::ObjectNumber, version: u32, time: u64) -> Read {
    Read {
        run,
        object,
        version: VersionNumber(version),
        time: Time(time),
    }
}

#[test]
fn reads_of_a_run_are_on_the_disk_with_its_next_change() {
    let mut store = new_store();
    let edit = start(&mut store, "edit");
    let a = new_file(&mut store, edit, "a", b"1");
    let b = new_file(&mut store, edit, "b", b"2");
    let report = start(&mut store, "report");
    assert_eq!(
        store.open_object(report, b, Time(50)).unwrap().number,
        VersionNumber(1)
    );
    store.open_object(report, a, Time(51)).unwrap();
    store.open_object(report, a, Time(52)).unwrap();
    // Before the save, the record has them too.
    let expected = [read(report, a, 1, 51), read(report, b, 1, 50)];
    assert_eq!(store.reads(report).unwrap(), expected);
    assert_eq!(store.readers(a, VersionNumber(1)).unwrap(), [expected[0]]);
    new_file(&mut store, report, "report", b"3");
    let mut store = open_again(store);
    assert_eq!(store.reads(report).unwrap(), expected);
    assert_eq!(store.readers(a, VersionNumber(1)).unwrap(), [expected[0]]);
    assert_eq!(store.readers(b, VersionNumber(1)).unwrap(), [expected[1]]);
    assert_eq!(store.readers(b, VersionNumber(2)).unwrap(), []);
    assert_eq!(store.reads(edit).unwrap(), []);
}

#[test]
fn reads_of_a_run_that_changes_nothing_are_on_the_disk_after_its_end() {
    let mut store = new_store();
    let edit = start(&mut store, "edit");
    let a = new_file(&mut store, edit, "a", b"1");
    let shows = [start(&mut store, "show"), start(&mut store, "show")];
    for (run, time) in shows.into_iter().zip([60, 61]) {
        store.open_object(run, a, Time(time)).unwrap();
        store.end_run(run, Time(70), 0).unwrap();
    }
    let mut store = open_again(store);
    let expected = [read(shows[0], a, 1, 60), read(shows[1], a, 1, 61)];
    assert_eq!(store.readers(a, VersionNumber(1)).unwrap(), expected);
    assert_eq!(store.reads(shows[1]).unwrap(), [expected[1]]);
}

#[test]
fn run_can_do_nothing_after_its_end() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let file = new_file(&mut store, run, "a", b"1");
    store.end_run(run, Time(5), 0).unwrap();
    for run in [run, RunNumber(99)] {
        let item = Item::Remove {
            object: file,
            base: VersionNumber(1),
        };
        assert_eq!(save(&mut store, run, item), Err(Error::NoRun));
        assert_eq!(store.open_object(run, file, Time(6)), Err(Error::NoRun));
        assert_eq!(store.end_run(run, Time(7), 0), Err(Error::NoRun));
    }
    let version = store.current(file).unwrap().unwrap();
    assert_eq!(version.number, VersionNumber(1));
}

#[test]
fn removed_object_cannot_be_opened() {
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let file = new_file(&mut store, run, "a", b"1");
    save(
        &mut store,
        run,
        Item::Remove {
            object: file,
            base: VersionNumber(1),
        },
    )
    .unwrap();
    for object in [file, quipu_store::ObjectNumber(500), HOME] {
        assert_eq!(
            store.open_object(run, object, Time(1)),
            Err(Error::NoObject)
        );
    }
    assert_eq!(store.reads(run).unwrap(), []);
}

/// The answer to a save comes only after the second flush of the save.
#[test]
fn change_and_end_of_a_run_are_on_the_disk_before_the_answer() {
    let on_disk = |store: &Store<MemoryDisk>| Store::open(store.disk().clone()).unwrap();
    let mut store = new_store();
    let run = start(&mut store, "edit");
    let file = new_file(&mut store, run, "a", b"1");
    let mut copy = on_disk(&store);
    assert_eq!(copy.find(HOME, "a").unwrap(), Some(file));
    assert_eq!(copy.run(run).unwrap().unwrap().stop, None);
    store.end_run(run, Time(9), 0).unwrap();
    assert_eq!(
        on_disk(&store).run(run).unwrap().unwrap().stop,
        Some(Time(9))
    );
}
