// SPDX-License-Identifier: GPL-3.0-or-later

//! Random work with a store. The model does the same work.

use alloc::rc::Rc;

use quipu_store::{
    BLOCK_SIZE, ChangeNumber, Error, Item, Kind, NewRun, ObjectNumber, ProgramFile, Run, RunNumber,
    Sizes, Store, Time, VersionNumber,
};

use super::disk::{Event, MemoryDisk};
use super::model::Model;
use super::power::{CLEAN, Failure, fail};
use super::random::Random;
use super::{HOME, SETTINGS};
use crate::tool::check::{check, header};
use crate::tool::{u32_at, u64_at};

/// An item of a change that owns its texts.
#[derive(Clone, Debug)]
struct Work {
    kind: WorkKind,
    object: ObjectNumber,
    base: VersionNumber,
    folder: ObjectNumber,
    name: String,
    contents: Vec<u8>,
}

#[derive(Clone, Copy, Debug)]
enum WorkKind {
    File,
    Folder,
    Setting,
    Contents,
    Place,
    Remove,
}

impl Work {
    fn item(&self) -> Item<'_> {
        let Self {
            object,
            base,
            folder,
            ref name,
            ref contents,
            ..
        } = *self;
        match self.kind {
            WorkKind::File => Item::NewFile {
                folder,
                name,
                contents,
            },
            WorkKind::Folder => Item::NewFolder { folder, name },
            WorkKind::Setting => Item::NewSetting {
                key: name,
                value: "80",
            },
            WorkKind::Contents => Item::Contents {
                object,
                base,
                contents,
            },
            WorkKind::Place => Item::Place {
                object,
                base,
                folder,
                name,
            },
            WorkKind::Remove => Item::Remove { object, base },
        }
    }
}

/// A store, and the model of it.
pub(crate) struct World {
    pub(crate) store: Store<MemoryDisk>,
    /// Everything that the store must show now.
    pub(crate) now: Model,
    /// What must be there after a restart.
    pub(crate) saved: Model,
    pub(crate) random: Random,
    active: Vec<RunNumber>,
    clock: u64,
    pub(crate) counts: Counts,
}

/// How often something happened. A test with random work shows them, because a test
/// where nothing happens is always good.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Counts {
    pub(crate) changes: usize,
    pub(crate) refused: usize,
    pub(crate) disk_full: usize,
    /// Changes that used the last available block.
    pub(crate) exact: usize,
    pub(crate) reads: usize,
    pub(crate) restarts: usize,
    /// Failures of the power or of a write, after which the change was not there.
    pub(crate) failures_before: usize,
    /// Failures after which the change was there.
    pub(crate) failures_after: usize,
}

impl Counts {
    pub(crate) fn add(&mut self, other: Self) {
        self.changes += other.changes;
        self.refused += other.refused;
        self.disk_full += other.disk_full;
        self.exact += other.exact;
        self.reads += other.reads;
        self.restarts += other.restarts;
        self.failures_before += other.failures_before;
        self.failures_after += other.failures_after;
    }
}

/// How often a test tries to find a change that the store saves.
const TRIES: usize = 50;

/// Small sizes, so that few files make a deep tree.
pub(crate) fn small_sizes(random: &mut Random) -> Sizes {
    Sizes {
        node: random.pick(&[512, 700, 1024]),
        pointer_block: random.pick(&[2, 3, 5]),
        version: random.pick(&[1, 2, 3]),
        counter_block: random.pick(&[16, 50, 128]),
        index_block: random.pick(&[1, 3, 8]),
        inline: random.pick(&[0, 10, 60]),
    }
}

impl World {
    /// `seed` decides everything that happens in this world.
    pub(crate) fn new(seed: u64) -> Self {
        let mut random = Random(seed);
        let sizes = if random.chance(80) {
            small_sizes(&mut random)
        } else {
            Sizes::default()
        };
        Self::with(sizes, random)
    }

    pub(crate) fn with(sizes: Sizes, mut random: Random) -> Self {
        let disk = MemoryDisk::new(1024 + random.below(40) as u64);
        Self {
            store: Store::open_with(disk, sizes).unwrap(),
            now: Model::default(),
            saved: Model::default(),
            random,
            active: Vec::new(),
            clock: 1000,
            counts: Counts::default(),
        }
    }

    /// A world with few free blocks.
    pub(crate) fn almost_full(seed: u64) -> Self {
        let mut world = Self::new(seed);
        let run = world.start();
        let left = world.random.below(80);
        for number in 0_usize.. {
            // First large files, and then small ones.
            let available = world.available();
            if available <= left + 10 {
                break;
            }
            let size = if available > left + 300 { 100 } else { 1 };
            // Different blocks, so that the versions do not share them.
            let block = |place: usize| {
                let mut block = [0; BLOCK_SIZE];
                block[..8].copy_from_slice(&(number * 100 + place).to_le_bytes());
                block
            };
            let contents = (0..size).flat_map(block).collect::<Vec<u8>>();
            let name = format!("full {number}");
            let (time, folder) = (world.time(), HOME);
            let item = Item::NewFile {
                folder,
                name: &name,
                contents: &contents,
            };
            // With small sizes, the pointers and the counters also need many blocks.
            let Ok(change) = world.store.change(run, time, &[item]) else {
                break;
            };
            assert_eq!(world.now.change(run, time, &[item]), Ok(change));
        }
        world.saved = world.now.clone();
        world.counts = Counts::default();
        world
    }

    /// The number of free blocks without the reserve.
    fn available(&self) -> usize {
        let header = header(self.store.disk());
        u64_at(&header, 80) as usize - u32_at(&header, 136) as usize
    }

    fn time(&mut self) -> Time {
        self.clock += 1;
        Time(self.clock)
    }

    /// Does one random thing.
    pub(crate) fn step(&mut self) {
        match self.random.below(100) {
            0..10 => {
                self.start();
            }
            10..18 => self.end(),
            18..36 => self.read(),
            36..90 => {
                self.change();
            }
            90..95 => self.restart(),
            95..98 => self.power_failure(),
            _ => self.write_error(),
        }
    }

    /// Starts a run, and returns its number.
    fn start(&mut self) -> RunNumber {
        let start = self.time();
        let started_by = self
            .active
            .last()
            .copied()
            .filter(|_| self.random.chance(30));
        let by_hand = self.random.chance(30);
        let program = self.random.pick(&["edit", "copy", "format"]);
        let command = self.random.pick(&["", "a \"b c\"", "größe"]);
        let file = ProgramFile {
            length: self.random.next() as u32,
            checksum: 7,
        };
        let new = NewRun {
            program,
            file,
            command,
            started_by,
            by_hand,
        };
        let number = self.store.start_run(&new, start).unwrap();
        let next = self.now.runs.keys().last().map_or(1, |last| last.0 + 1);
        assert_eq!(number, RunNumber(next));
        self.now.runs.insert(
            number,
            Run {
                number,
                program: program.into(),
                file,
                command: command.into(),
                started_by,
                by_hand,
                too_old: false,
                undo: None,
                start,
                stop: None,
                result: 0,
            },
        );
        self.active.push(number);
        number
    }

    /// Returns a run that did not end.
    fn active_run(&mut self) -> RunNumber {
        if self.active.is_empty() {
            return self.start();
        }
        self.random.pick(&self.active)
    }

    fn end(&mut self) {
        let run = self.active_run();
        let (stop, result) = (self.time(), self.random.below(3) as u32);
        let ended = self.store.end_run(run, stop, result);
        self.active.retain(|active| *active != run);
        if ended == Err(Error::DiskFull) {
            self.counts.disk_full += 1;
            // The end of this run is not in the record. This happens only on a full
            // disk, where no removal of old versions is possible yet.
            self.restart();
            return;
        }
        ended.unwrap();
        let ended = self.now.runs.get_mut(&run).unwrap();
        (ended.stop, ended.result) = (Some(stop), result);
        self.saved = self.now.clone();
    }

    fn read(&mut self) {
        let (run, time) = (self.active_run(), self.time());
        let object = self.object();
        let expected = self
            .now
            .current(object)
            .filter(|(_, version)| !version.removed);
        let found = self.store.open_object(run, object, time);
        let Some((number, _)) = expected else {
            assert_eq!(found, Err(Error::NoObject));
            return;
        };
        assert_eq!(found.unwrap().number, number);
        self.counts.reads += 1;
        self.now.reads.entry((run, object, number)).or_insert(time);
    }

    /// Returns the number of an object, or sometimes a wrong one.
    fn object(&mut self) -> ObjectNumber {
        ObjectNumber(3 + self.random.below(self.now.objects.len() + 2) as u64)
    }

    fn folder(&mut self) -> ObjectNumber {
        let live = self
            .now
            .live()
            .filter(|(_, version)| version.kind == Kind::Folder);
        let mut folders: Vec<_> = live.map(|(object, _)| object).collect();
        folders.extend([HOME, HOME, ObjectNumber::PROGRAMS]);
        match self.random.below(30) {
            0 => self.object(),
            1 => SETTINGS,
            _ => self.random.pick(&folders),
        }
    }

    fn work(&mut self) -> Work {
        use WorkKind::{Contents, File, Folder, Place, Remove, Setting};
        let kinds = [
            File, File, Folder, Setting, Contents, Contents, Contents, Place, Remove,
        ];
        let kind = self.random.pick(&kinds);
        let object = self.object();
        let (current, old) = match self.now.current(object) {
            Some((current, version)) => (current, Rc::clone(&version.contents)),
            None => (VersionNumber(1), Rc::from([])),
        };
        let is_setting = |(_, version): (_, &super::model::Copy)| version.kind == Kind::Setting;
        let contents = match kind {
            Contents if self.now.current(object).is_some_and(is_setting) => b"100".to_vec(),
            Contents if self.random.chance(80) => self.edit(&old),
            File | Contents => self.contents(),
            _ => Vec::new(),
        };
        let name = match kind {
            Setting => self.random.pick(&["edit/a", "edit/b", "copy/a"]),
            _ => self
                .random
                .pick(&["a", "b", "c", "d", "e", "f", "long name"]),
        };
        let too_old = self.random.chance(4);
        Work {
            kind,
            object,
            base: VersionNumber(current.0 - u32::from(too_old)),
            folder: self.folder(),
            name: name.into(),
            contents,
        }
    }

    /// Contents from few different blocks, so that many blocks are equal.
    fn contents(&mut self) -> Vec<u8> {
        let mut data = Vec::new();
        for _ in 0..self.random.below(6) {
            let seed = self.random.below(5);
            data.extend((0..BLOCK_SIZE).map(|at| (at % 251 * (seed + 1)) as u8));
        }
        let end = self.random.pick(&[0, 1, 10, 11, 100, 1024, 1025, 4095]);
        data.extend((0..end).map(|at: usize| at as u8));
        data
    }

    /// Changes a part of the contents, as a program for texts does.
    fn edit(&mut self, old: &[u8]) -> Vec<u8> {
        let mut data = old.to_vec();
        let at = self.random.below(data.len() + 1);
        let block = at / BLOCK_SIZE * BLOCK_SIZE;
        match self.random.below(7) {
            0 => data.truncate(at),
            1 => data.extend(self.contents()),
            2 => data.insert(at, 7),
            3 => drop(data.splice(block..block, [9; BLOCK_SIZE])),
            4 => drop(data.drain(block..(block + BLOCK_SIZE).min(old.len()))),
            5 => data.rotate_left(block),
            _ => {
                if let Some(byte) = data.get_mut(at) {
                    *byte ^= 1;
                }
            }
        }
        data.truncate(12 * BLOCK_SIZE);
        data
    }

    /// Tries a change with some random items. Returns true when the store saved it.
    pub(crate) fn change(&mut self) -> bool {
        let count = if self.random.chance(60) {
            1
        } else {
            1 + self.random.below(5)
        };
        let work: Vec<_> = (0..count).map(|_| self.work()).collect();
        let items: Vec<_> = work.iter().map(Work::item).collect();
        let (run, time) = (self.active_run(), self.time());
        let mut after = self.now.clone();
        let writes = self.store.disk().writes();
        let available = self.available();
        match (
            self.store.change(run, time, &items),
            after.change(run, time, &items),
        ) {
            (Ok(change), Ok(expected)) => {
                assert_eq!(change, expected);
                self.saved = after.clone();
                self.now = after;
                self.counts.changes += 1;
                // The header has two copies.
                let blocks = self.store.disk().writes() - writes - 2;
                assert!(
                    blocks <= available,
                    "{blocks} of {available} available blocks"
                );
                self.counts.exact += usize::from(blocks == available);
                return true;
            }
            (Err(Error::DiskFull), Ok(_)) => self.counts.disk_full += 1,
            (Err(Error::WriteFailed), Ok(_)) => {
                assert!(self.store.is_read_only());
                let again = self.store.change(run, time, &items);
                assert_eq!(again, Err(Error::ReadOnly));
                self.saved = after;
                return false;
            }
            (Err(error), Err(errors)) => {
                assert!(errors.contains(&error), "{error:?} and not {errors:?}");
                self.counts.refused += 1;
            }
            (found, expected) => panic!("{found:?} and not {expected:?} for {items:?}"),
        }
        assert_eq!(
            self.store.disk().writes(),
            writes,
            "a write without a change"
        );
        false
    }

    /// Opens the store again, from the data on its disk.
    pub(crate) fn restart(&mut self) {
        let mut disk = self.store.disk().clone();
        disk.log.clear();
        self.counts.restarts += 1;
        self.restart_with(disk);
    }

    fn restart_with(&mut self, disk: MemoryDisk) {
        self.store = Store::open(disk).unwrap();
        self.now = self.saved.clone();
        self.active.clear();
    }

    /// Checks that the store shows the same as the model.
    pub(crate) fn compare(&mut self) {
        assert_eq!(self.now.compare(&mut self.store), []);
        assert!(!self.store.is_read_only());
    }

    /// Checks that the store shows the same as the model, and checks each block.
    pub(crate) fn check(&mut self) {
        self.compare();
        check(self.store.disk());
    }

    /// Makes a change that writes. Returns the model before the change, the disk
    /// before it, and all writes. On a full disk there can be no such change.
    pub(crate) fn one_save(&mut self) -> Option<(Model, MemoryDisk, Vec<Event>)> {
        for _ in 0..TRIES {
            self.restart();
            let (before, disk) = (self.saved.clone(), self.store.disk().clone());
            let start = disk.log.len();
            if self.change() {
                let events = self.store.disk().log[start..].to_vec();
                return Some((before, disk, events));
            }
        }
        None
    }

    /// The store starts again without a power failure, before the last flush of a
    /// save. So the disk still has data that is not safe. Then the store makes one
    /// more save. Returns the disk before both saves, all writes, and the number of
    /// writes when the store was open again.
    pub(crate) fn save_after_a_restart(&mut self) -> Option<(MemoryDisk, Vec<Event>, usize)> {
        let (_, before, mut events) = self.one_save()?;
        events.pop();
        let mut disk = self.store.disk().clone();
        disk.log = events;
        self.restart_with(disk);
        let open = self.store.disk().log.len();
        (0..TRIES)
            .any(|_| self.change())
            .then(|| (before, self.store.disk().log.clone(), open))
    }

    /// The power fails at some time in a change.
    fn power_failure(&mut self) {
        let Some((before, disk, events)) = self.one_save() else {
            return;
        };
        let end = self.random.below(events.len() + 1);
        let failure = match self.random.below(8) {
            4 => Failure::Without(self.random.below(end + 1)),
            5 => Failure::Only(self.random.below(end + 1)),
            6.. => Failure::Mixed,
            clean => CLEAN[clean],
        };
        let failed = fail(&disk, &events[..end], failure, &mut self.random);
        let is_new = self.after_failure(before, failed);
        assert!(
            is_new || end < events.len(),
            "the store lost a complete save"
        );
        let is_header = events[..end]
            .iter()
            .any(|event| matches!(event, Event::Flush));
        assert!(
            !is_new || is_header,
            "the change is there before its header"
        );
    }

    /// The disk gives an error at some time in a change.
    fn write_error(&mut self) {
        let mut disk = self.store.disk().clone();
        // The start of the store does one flush.
        disk.good_writes = 1 + self.random.below(12);
        self.restart_with(disk);
        let mut before = self.saved.clone();
        for _ in 0..TRIES {
            if self.change() {
                before = self.saved.clone();
            }
            if self.store.is_read_only() {
                break;
            }
        }
        if !self.store.is_read_only() {
            let mut disk = self.store.disk().clone();
            disk.good_writes = usize::MAX;
            self.restart_with(disk);
            return;
        }
        // The store does not write now, but it still shows everything.
        assert_eq!(self.now.compare(&mut self.store), []);
        let mut disk = self.store.disk().clone();
        disk.good_writes = usize::MAX;
        self.after_failure(before, disk);
    }

    /// Opens the store after a failure in a change. It must have all of the change
    /// or nothing. Returns true when the change is there.
    fn after_failure(&mut self, before: Model, mut disk: MemoryDisk) -> bool {
        disk.log.clear();
        self.store = Store::open(disk.clone()).unwrap();
        let change = ChangeNumber(self.saved.changes.len() as u64);
        let is_new = self.store.find_change(change).unwrap().is_some();
        if is_new {
            self.counts.failures_after += 1;
        } else {
            self.counts.failures_before += 1;
            self.saved = before;
        }
        self.restart_with(disk);
        self.check();
        is_new
    }
}
