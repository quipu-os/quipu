// SPDX-License-Identifier: GPL-3.0-or-later

//! A fixed disk image from the small tool. The library must open it, now and in
//! each later version with the same format number.

use core::fmt::Write as _;
use std::path::Path;

use quipu_store::{
    Answers, ChangeItem, ChangeNumber, Error, Item, Kind, Lines, ObjectNumber, ProgramFile, Read,
    RunNumber, Store, Time, Undo, UndoKind, VersionNumber,
};

use crate::support::disk::MemoryDisk;
use crate::support::{HOME, SETTINGS, contents, open_again, save, start};
use crate::tool::check::check;
use crate::tool::write::{Numbers, Pointer, Writer, key};
use crate::tool::{BLOCK, FULL};

const FILE: &str = "tests/store/images/format-1.txt";
const NOTES: ObjectNumber = ObjectNumber(4);
const WIDTH: ObjectNumber = ObjectNumber(5);
const LARGE: ObjectNumber = ObjectNumber(6);
const FOLDER: ObjectNumber = ObjectNumber(7);
const OLD: ObjectNumber = ObjectNumber(9);

fn be(number: u64) -> [u8; 8] {
    number.to_be_bytes()
}

fn be4(number: u32) -> [u8; 4] {
    number.to_be_bytes()
}

fn le(number: u64) -> [u8; 8] {
    number.to_le_bytes()
}

fn le4(number: u32) -> [u8; 4] {
    number.to_le_bytes()
}

/// Block `number` of a file. Most of it is empty, so that the image stays small.
fn data(number: u8) -> Vec<u8> {
    let mut data = vec![0; BLOCK];
    data[0] = number;
    data[BLOCK - 1] = 200 - number;
    data
}

/// The start of a version: run, change, folder, kind, type of contents and name.
fn version(run: u64, change: u64, folder: u64, kind: u8, name: &str) -> Vec<u8> {
    let numbers = [le(run), le(change), le(folder)].concat();
    [
        &numbers,
        [kind, 0, name.len() as u8].as_slice(),
        name.as_bytes(),
    ]
    .concat()
}

/// A run: marks, kind of undo, undone run, started by, start, stop, result, length
/// and checksum of the program file, program and command.
fn run(
    marks: [u8; 2],
    numbers: [u64; 4],
    small: [u32; 3],
    program: &str,
    command: &str,
) -> Vec<u8> {
    let numbers = numbers.map(le).concat();
    let small = small.map(le4).concat();
    let size = [program.len() as u8];
    let texts = [size.as_slice(), program.as_bytes(), command.as_bytes()].concat();
    [marks.as_slice(), &numbers, &small, &texts].concat()
}

/// Makes the image. All bytes come from the text of the specification.
#[expect(clippy::too_many_lines, reason = "the image is one story")]
fn make_image() -> MemoryDisk {
    let mut disk = Writer::new(1500, FULL);
    // Run 1, by hand: a text with 3 blocks, a setting, a large file, two folders
    // and a file in one of them.
    disk.record(
        key("R", &[&be(1)]),
        &[&run(
            [2, 0],
            [0, 0, 100, 900],
            [0, 5000, 77],
            "edit",
            "edit notes",
        )],
    );
    let blocks: Vec<Pointer> = (1..=3).map(|number| disk.block(&data(number))).collect();
    let end = disk.block(b"end");
    let old = [blocks.concat(), end.to_vec()].concat();
    let notes = version(1, 1, 1, 1, "notes");
    disk.record(
        key("O", &[&be(4), &[1], &be4(1)]),
        &[&notes, &[0], &le(3 * 4096 + 3), &old],
    );
    let width = version(1, 1, 2, 3, "edit/width");
    disk.record(key("O", &[&be(5), &[1], &be4(1)]), &[&width, &[255], b"80"]);
    // 34 blocks need a pointer block.
    let large: Vec<Pointer> = (10..44).map(|number| disk.block(&data(number))).collect();
    let above = disk.block(&large.concat());
    let version_1 = version(1, 1, 1, 1, "large");
    disk.record(
        key("O", &[&be(6), &[1], &be4(1)]),
        &[&version_1, &[1], &le(34 * 4096), &above],
    );
    let folder = version(1, 1, 1, 2, "folder");
    disk.record(key("O", &[&be(7), &[1], &be4(1)]), &[&folder, &[255]]);
    let small = version(1, 1, 7, 1, "small");
    disk.record(
        key("O", &[&be(8), &[1], &be4(1)]),
        &[&small, &[255], b"text"],
    );
    let gone = version(1, 1, 1, 1, "gone");
    disk.record(
        key("O", &[&be(9), &[1], &be4(1)]),
        &[&gone, &[255], b"old text"],
    );
    disk.record(key("T", &[&be(1)]), &[&le(1), &le(500), &le4(6)]);
    for item in 0..6 {
        let value = [le(u64::from(item) + 4).as_slice(), &le4(0), &le4(1), &[0]].concat();
        disk.record(key("C", &[&be(1), &be(1), &be4(item)]), &[&value]);
    }
    // Run 2, started by run 1, too old: it reads the text and changes a block. It
    // removes a file and a setting.
    disk.record(
        key("R", &[&be(2)]),
        &[&run(
            [1, 0],
            [0, 1, 1000, 1200],
            [9, 7000, 78],
            "format",
            "",
        )],
    );
    disk.record(key("D", &[&be(2), &be(4), &be4(1)]), &[&le(1050)]);
    disk.record(key("O", &[&be(4), &[2], &be4(1), &be(2)]), &[&le(1050)]);
    let new = disk.block(&data(4));
    let blocks: Vec<Pointer> = [blocks[2], blocks[0]]
        .map(|pointer| disk.share(pointer))
        .to_vec();
    let notes = version(2, 2, 7, 1, "new notes");
    let blocks = [new.to_vec(), blocks.concat()].concat();
    disk.record(
        key("O", &[&be(4), &[1], &be4(2)]),
        &[&notes, &[0], &le(3 * 4096), &blocks],
    );
    let gone = version(2, 2, 1, 129, "gone");
    disk.record(key("O", &[&be(9), &[1], &be4(2)]), &[&gone, &[255]]);
    let width = version(2, 2, 2, 131, "edit/width");
    disk.record(key("O", &[&be(5), &[1], &be4(2)]), &[&width, &[255]]);
    disk.record(key("T", &[&be(2)]), &[&le(2), &le(1100), &le4(3)]);
    for (item, object) in [(0, 4), (1, 9), (2, 5)] {
        let value = [le(object).as_slice(), &le4(1), &le4(2), &[0]].concat();
        disk.record(key("C", &[&be(2), &be(2), &be4(item)]), &[&value]);
    }
    // Run 3 is `undo`. The user decided about the name and some lines of the text,
    // and about the contents of the large file.
    disk.record(
        key("R", &[&be(3)]),
        &[&run([0, 1], [2, 0, 2000, 2100], [0; 3], "undo", "undo")],
    );
    let notes = version(3, 3, 1, 1, "notes");
    disk.record(
        key("O", &[&be(4), &[1], &be4(3)]),
        &[&notes, &[255], b"a\nb\nc\n"],
    );
    let version_2 = version(3, 3, 1, 1, "large");
    disk.record(
        key("O", &[&be(6), &[1], &be4(2)]),
        &[&version_2, &[255], b"none"],
    );
    disk.record(key("T", &[&be(3)]), &[&le(3), &le(2050), &le4(2)]);
    let value = [le(4).as_slice(), &le4(2), &le4(3), &[0b101]].concat();
    disk.record(key("C", &[&be(3), &be(3), &be4(0)]), &[&value]);
    let value = [le(6).as_slice(), &le4(1), &le4(2), &[0b010]].concat();
    disk.record(key("C", &[&be(3), &be(3), &be4(1)]), &[&value]);
    // 130 groups of lines need two records.
    let lines: Vec<u8> = (0..130)
        .flat_map(|i| [le4(i * 3), le4(i + 1)].concat())
        .collect();
    disk.record(
        key("A", &[&be(3), &be(3), &be4(0), &be4(0)]),
        &[&lines[..1024]],
    );
    disk.record(
        key("A", &[&be(3), &be(3), &be4(0), &be4(1)]),
        &[&lines[1024..]],
    );
    // Run 4 is `undo` with a number, and run 5 is `redo`. The power failed in it.
    disk.record(
        key("R", &[&be(4)]),
        &[&run(
            [0, 2],
            [3, 0, 3000, 3100],
            [1, 0, 0],
            "undo",
            "undo 3",
        )],
    );
    disk.record(
        key("R", &[&be(5)]),
        &[&run([0, 3], [4, 0, 4000, 0], [0; 3], "redo", "redo")],
    );
    // The names of all objects that are not removed, and of all settings.
    for (folder, name, object) in [
        (1, "notes", 4),
        (2, "edit/width", 5),
        (1, "large", 6),
        (1, "folder", 7),
        (7, "small", 8),
    ] {
        disk.record(key("N", &[&be(folder), name.as_bytes()]), &[&le(object)]);
    }
    disk.finish(&Numbers {
        save: 41,
        next_object: 10,
        next_run: 6,
        next_change: 4,
        current: 0,
    })
}

/// Writes an image as text: each block, and each line of it that is not empty.
fn to_text(disk: &MemoryDisk) -> String {
    let mut text = format!("disk {}\n", disk.size);
    for (number, block) in &disk.blocks {
        writeln!(text, "block {number}").unwrap();
        for (line, bytes) in block.chunks(32).enumerate() {
            if bytes.iter().any(|byte| *byte != 0) {
                write!(text, "{:03x} ", line * 32).unwrap();
                for byte in bytes {
                    write!(text, "{byte:02x}").unwrap();
                }
                text.push('\n');
            }
        }
    }
    text
}

fn from_text(text: &str) -> MemoryDisk {
    let mut lines = text.lines();
    let size = lines.next().unwrap().strip_prefix("disk ").unwrap();
    let mut disk = MemoryDisk::new(size.parse().unwrap());
    let mut number = 0;
    for line in lines {
        let (start, rest) = line.split_once(' ').unwrap();
        if start == "block" {
            number = rest.parse().unwrap();
            disk.set(number, &[0; BLOCK]);
            continue;
        }
        let start = usize::from_str_radix(start, 16).unwrap();
        let mut block = disk.block(number).to_vec();
        for (byte, digits) in rest.as_bytes().chunks(2).enumerate() {
            let digits = core::str::from_utf8(digits).unwrap();
            block[start + byte] = u8::from_str_radix(digits, 16).unwrap();
        }
        disk.set(number, &block);
    }
    disk
}

fn image() -> MemoryDisk {
    from_text(include_str!("images/format-1.txt"))
}

/// `NEW_IMAGE=1` writes the file again. Do this only with a new format number.
#[test]
fn image_in_the_repository_comes_from_the_tool() {
    let made = make_image();
    if std::env::var_os("NEW_IMAGE").is_some() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(FILE);
        std::fs::write(file, to_text(&made)).unwrap();
        return;
    }
    assert_eq!(to_text(&made), include_str!("images/format-1.txt"));
    check(&made);
}

#[test]
fn fixed_image_has_all_objects() {
    let mut store = Store::open(image()).unwrap();
    let names = |store: &mut Store<_>, folder| {
        let entries = store.list(folder).unwrap().into_iter();
        entries
            .map(|entry| (entry.name, entry.object.0))
            .collect::<Vec<_>>()
    };
    let home = [("folder", 7), ("large", 6), ("notes", 4)];
    assert_eq!(
        names(&mut store, HOME),
        home.map(|(name, object)| (name.into(), object))
    );
    assert_eq!(names(&mut store, FOLDER), [("small".into(), 8)]);
    // The setting is removed.
    assert_eq!(names(&mut store, SETTINGS), []);
    assert_eq!(store.find(SETTINGS, "edit/width").unwrap(), None);

    let mut first = [data(1), data(2), data(3)].concat();
    first.extend(b"end");
    assert_eq!(contents(&mut store, NOTES, 1).unwrap(), first);
    let second = [data(4), data(3), data(1)].concat();
    assert_eq!(contents(&mut store, NOTES, 2).unwrap(), second);
    assert_eq!(contents(&mut store, NOTES, 3).unwrap(), b"a\nb\nc\n");
    let large: Vec<u8> = (10..44).flat_map(data).collect();
    assert_eq!(contents(&mut store, LARGE, 1).unwrap(), large);
    assert_eq!(contents(&mut store, LARGE, 2).unwrap(), b"none");
    assert_eq!(contents(&mut store, WIDTH, 1).unwrap(), b"80");
    assert_eq!(contents(&mut store, ObjectNumber(8), 1).unwrap(), b"text");

    let versions = store.versions(NOTES).unwrap();
    let fields = versions
        .iter()
        .map(|v| (v.number.0, v.run.0, v.change.0, v.folder, &*v.name));
    let expected = [
        (1, 1, 1, HOME, "notes"),
        (2, 2, 2, FOLDER, "new notes"),
        (3, 3, 3, HOME, "notes"),
    ];
    assert_eq!(fields.collect::<Vec<_>>(), expected);
    let current = [NOTES, WIDTH, FOLDER, OLD].map(|object| store.current(object).unwrap().unwrap());
    assert_eq!(
        current
            .each_ref()
            .map(|version| (version.kind, version.removed)),
        [
            (Kind::File, false),
            (Kind::Setting, true),
            (Kind::Folder, false),
            (Kind::File, true),
        ]
    );
    assert_eq!(current[3].name, "gone");
}

#[test]
#[expect(clippy::too_many_lines, reason = "it compares each field")]
fn fixed_image_has_the_record_of_undo() {
    let mut store = Store::open(image()).unwrap();
    assert_eq!(store.last_run(), Some(RunNumber(5)));
    let runs = [1, 2, 3, 4, 5].map(|number| store.run(RunNumber(number)).unwrap().unwrap());
    let undo = |kind, run| {
        Some(Undo {
            kind,
            run: RunNumber(run),
        })
    };
    assert_eq!(
        runs.each_ref().map(|run| run.undo),
        [
            None,
            None,
            undo(UndoKind::Newest, 2),
            undo(UndoKind::Named, 3),
            undo(UndoKind::Redo, 4),
        ]
    );
    assert_eq!(
        runs.each_ref().map(|run| run.by_hand),
        [true, false, false, false, false]
    );
    assert_eq!(
        runs.each_ref().map(|run| run.too_old),
        [false, true, false, false, false]
    );
    assert_eq!(runs.each_ref().map(|run| run.result), [0, 9, 0, 1, 0]);
    let stops = [Some(900), Some(1200), Some(2100), Some(3100), None];
    assert_eq!(
        runs.each_ref().map(|run| run.stop),
        stops.map(|stop| stop.map(Time))
    );
    assert_eq!(
        runs.each_ref().map(|run| run.start.0),
        [100, 1000, 2000, 3000, 4000]
    );
    assert_eq!(runs[1].started_by, Some(RunNumber(1)));
    assert_eq!(
        runs[0].file,
        ProgramFile {
            length: 5000,
            checksum: 77
        }
    );
    assert_eq!(
        (&*runs[0].program, &*runs[0].command),
        ("edit", "edit notes")
    );
    assert_eq!((&*runs[1].program, &*runs[1].command), ("format", ""));

    let changes = store.changes(RunNumber(3)).unwrap();
    assert_eq!(
        (changes.len(), changes[0].number, changes[0].time),
        (1, ChangeNumber(3), Time(2050))
    );
    let item = |object, old, answers| ChangeItem {
        object,
        old: Some(VersionNumber(old)),
        new: VersionNumber(old + 1),
        answers,
    };
    let text = Answers {
        name: true,
        contents: false,
        lines: true,
    };
    let large = Answers {
        name: false,
        contents: true,
        lines: false,
    };
    assert_eq!(
        changes[0].items,
        [item(NOTES, 2, text), item(LARGE, 1, large)]
    );
    assert_eq!(
        store.find_change(ChangeNumber(3)).unwrap(),
        Some(changes[0].clone())
    );
    let lines = store
        .answered_lines(RunNumber(3), ChangeNumber(3), 0)
        .unwrap();
    let expected: Vec<_> = (0..130)
        .map(|i| Lines {
            first: i * 3,
            count: i + 1,
        })
        .collect();
    assert_eq!(lines, expected);
    assert_eq!(
        store
            .answered_lines(RunNumber(3), ChangeNumber(3), 1)
            .unwrap(),
        []
    );

    let read = Read {
        run: RunNumber(2),
        object: NOTES,
        version: VersionNumber(1),
        time: Time(1050),
    };
    assert_eq!(store.reads(RunNumber(2)).unwrap(), [read]);
    assert_eq!(store.readers(NOTES, VersionNumber(1)).unwrap(), [read]);
}

#[test]
fn work_continues_on_the_fixed_image() {
    let mut store = Store::open(image()).unwrap();
    let run = start(&mut store, "edit");
    assert_eq!(run, RunNumber(6));
    let mut new = [data(1), data(5), data(2)].concat();
    let item = Item::Contents {
        object: NOTES,
        base: VersionNumber(3),
        contents: &new,
    };
    save(&mut store, run, item).unwrap();
    check(store.disk());
    new.extend(b"more");
    let item = Item::Contents {
        object: NOTES,
        base: VersionNumber(4),
        contents: &new,
    };
    save(&mut store, run, item).unwrap();
    // The new setting is the old object.
    let setting = Item::NewSetting {
        key: "edit/width",
        value: "90",
    };
    let setting = save(&mut store, run, setting).unwrap();
    assert_eq!((setting.object, setting.new), (WIDTH, VersionNumber(3)));
    let item = Item::Remove {
        object: OLD,
        base: VersionNumber(2),
    };
    assert_eq!(save(&mut store, run, item), Err(Error::NoObject));
    let item = Item::NewFile {
        folder: FOLDER,
        name: "gone",
        contents: b"",
    };
    assert_eq!(
        save(&mut store, run, item).unwrap().object,
        ObjectNumber(10)
    );
    store.end_run(run, Time(9000), 0).unwrap();
    assert_eq!(check(store.disk()).save, 46);
    let mut store = open_again(store);
    assert_eq!(contents(&mut store, NOTES, 5).unwrap(), new);
    assert_eq!(contents(&mut store, NOTES, 3).unwrap(), b"a\nb\nc\n");
}
