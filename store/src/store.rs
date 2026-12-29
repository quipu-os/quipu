// SPDX-License-Identifier: GPL-3.0-or-later

//! The interface of the store.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::blocks::Blocks;
use crate::change::{Item, NewContents, Planned};
use crate::contents;
use crate::counters::Counters;
use crate::disk::{BLOCK_SIZE, Disk};
use crate::draft::Draft;
use crate::error::{Error, Result};
use crate::header::{Found, Header, LARGEST_DISK, PLACES, SMALLEST_DISK, Sizes};
use crate::names::check_program;
use crate::record::{
    Answers, Change, ChangeItem, ChangeNumber, Contents, Kind, Lines, NO_CONTENTS, NewRun,
    ObjectNumber, Read, Run, RunNumber, Time, Version, VersionNumber, change_from, change_key,
    change_of_item, change_value, item_key, items_key, lines_key, name_key, names_key, object_from,
    object_value, read_key, reader_key, readers_key, reads_key, run_items_key, run_key, time_value,
    version_key, versions_key,
};
use crate::tree::{Key, Tree, Updates, Value};

/// The most bytes of a command.
const LONGEST_COMMAND: usize = 1000;

/// One name in a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The name.
    pub name: String,
    /// The object with this name.
    pub object: ObjectNumber,
}

/// The store on one disk.
#[derive(Debug)]
pub struct Store<D> {
    blocks: Blocks<D>,
    /// The last complete save.
    header: Header,
    counters: Counters,
    tree: Tree,
    /// The runs that did not end yet.
    active: BTreeMap<RunNumber, ActiveRun>,
    /// The number of the next run. The header has it only after the next save.
    next_run: u64,
}

/// A run that did not end yet.
#[derive(Debug)]
struct ActiveRun {
    run: Run,
    /// True when `run` is on the disk as it is here.
    saved: bool,
    /// All versions that the run opened.
    reads: BTreeMap<(ObjectNumber, VersionNumber), ActiveRead>,
}

#[derive(Debug)]
struct ActiveRead {
    /// When the run opened the version the first time.
    time: Time,
    saved: bool,
}

impl ActiveRun {
    fn new(run: Run) -> Self {
        Self {
            run,
            saved: false,
            reads: BTreeMap::new(),
        }
    }

    /// Adds the records that are not on the disk yet.
    fn add_records(&self, updates: &mut Updates) {
        if !self.saved {
            updates.insert(run_key(self.run.number), Some(self.run.to_value()));
        }
        for read in self.all_reads() {
            let is_saved = self.reads.get(&(read.object, read.version));
            if is_saved.is_none_or(|read| !read.saved) {
                updates.insert(read_key(&read), Some(time_value(read.time)));
                updates.insert(reader_key(&read), Some(time_value(read.time)));
            }
        }
    }

    /// Returns all reads of the run, in the order of the objects.
    fn all_reads(&self) -> impl Iterator<Item = Read> {
        self.reads.iter().map(|(&(object, version), read)| Read {
            run: self.run.number,
            object,
            version,
            time: read.time,
        })
    }

    fn mark_saved(&mut self) {
        self.saved = true;
        for read in self.reads.values_mut() {
            read.saved = true;
        }
    }
}

impl<D: Disk> Store<D> {
    /// Opens the store on a disk. An empty disk gets a new store.
    ///
    /// It reads only the header. When the store exists, it writes nothing. The store
    /// is [read only](Store::is_read_only) from the start when the disk cannot read
    /// both copies of the header at one place, or cannot make the last save safe.
    ///
    /// # Errors
    ///
    /// - [`Error::NoStore`] when no header is correct, and the first 258 blocks
    ///   have data. The store never writes over other data.
    /// - [`Error::UnknownFormat`] when the store has a different format.
    /// - [`Error::DiskSize`] when the size of the disk is not permitted, or when
    ///   the disk is smaller than the store.
    /// - [`Error::ReadFailed`] when no header is correct, and the disk cannot read
    ///   the first 258 blocks.
    /// - [`Error::WriteFailed`] when the disk cannot write a new store.
    pub fn open(disk: D) -> Result<Self> {
        Self::open_with(disk, Sizes::default())
    }

    /// Does the same as [`open`](Store::open), but a new store gets these sizes.
    ///
    /// # Errors
    ///
    /// The same as [`open`](Store::open). Sizes that are not permitted give
    /// [`Error::UnknownFormat`].
    pub fn open_with(mut disk: D, sizes: Sizes) -> Result<Self> {
        let size = disk.blocks();
        if size < SMALLEST_DISK {
            return Err(Error::DiskSize);
        }
        let mut last: Option<Header> = None;
        let mut can_read = true;
        for place in PLACES {
            let mut bad_copies = 0;
            for block in place {
                let mut data = vec![0; BLOCK_SIZE];
                if disk.read(block, &mut data).is_err() {
                    bad_copies = i32::saturating_add(bad_copies, 1);
                    continue;
                }
                match Header::from_block(&data) {
                    Found::Nothing => {}
                    Found::Unknown => return Err(Error::UnknownFormat),
                    Found::Header(header) => {
                        if last.as_ref().is_none_or(|last| last.save < header.save) {
                            last = Some(header);
                        }
                    }
                }
            }
            can_read &= bad_copies < 2;
        }
        let Some(header) = last else {
            return Self::create(disk, sizes);
        };
        if header.blocks > size {
            return Err(Error::DiskSize);
        }
        let mut blocks = Blocks::new(disk, header.blocks);
        // The disk can still have this save in its memory, when the store starts
        // again without a power failure. The next save writes over blocks that only
        // earlier saves use, so this one must be safe first. After an error, the
        // store is read only.
        let _: Result<()> = blocks.flush();
        if !can_read {
            // The disk cannot read both copies of one place, and this can be the
            // newest save. The next save would use its blocks.
            blocks.stop();
        }
        Ok(Self {
            blocks,
            counters: Counters::open(header.blocks, &header.sizes, &header.index),
            tree: Tree::open(header.root, header.sizes.node),
            active: BTreeMap::new(),
            next_run: header.next_run,
            header,
        })
    }

    /// Makes a new store on an empty disk.
    fn create(disk: D, sizes: Sizes) -> Result<Self> {
        let size = disk.blocks();
        if size > LARGEST_DISK {
            return Err(Error::DiskSize);
        }
        if !sizes.are_valid(size) {
            return Err(Error::UnknownFormat);
        }
        let mut header = Header::new(size, sizes);
        let mut blocks = Blocks::new(disk, size);
        let mut counters = Counters::empty(size, &sizes);
        let mut draft = Draft::new(&mut blocks, &mut counters, &header);
        draft.claim_headers()?;
        header.root = Tree::create(&mut draft)?;
        let new = draft.finish()?;
        new.describe(&mut header);
        if !blocks.can_get(&header)? {
            return Err(Error::NoStore);
        }
        new.write(&mut blocks, &header)?;
        counters.adopt(new.into_counters());
        Ok(Self {
            blocks,
            counters,
            tree: Tree::open(header.root, sizes.node),
            active: BTreeMap::new(),
            next_run: header.next_run,
            header,
        })
    }

    /// Gives the disk back. Reads that are not saved yet are lost.
    #[must_use]
    pub fn into_disk(self) -> D {
        self.blocks.into_disk()
    }

    /// Returns the disk, for example to see how many blocks were written.
    #[must_use]
    pub fn disk(&self) -> &D {
        self.blocks.disk()
    }

    /// Returns true when the store does not write any more, because it found damage,
    /// or because the disk had an error in a write or a flush.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.blocks.is_stopped()
    }

    /// Starts a run. Its number is larger than the number of each run in the record.
    ///
    /// The run goes to the disk with the next save, or with its end. After a power
    /// failure before this, the run is not in the record, and the next run can get
    /// its number. But then the run also changed nothing.
    ///
    /// This also works when the store is read only.
    ///
    /// # Errors
    ///
    /// - [`Error::BadName`] when the name of the program has other characters than
    ///   small letters and digits, or does not start with a letter.
    /// - [`Error::TooLarge`] when the command has more than 1,000 bytes.
    pub fn start_run(&mut self, run: &NewRun<'_>, start: Time) -> Result<RunNumber> {
        check_program(run.program)?;
        if run.command.len() > LONGEST_COMMAND {
            return Err(Error::TooLarge);
        }
        let number = RunNumber(self.next_run);
        self.next_run = self.next_run.saturating_add(1);
        let run = Run {
            number,
            program: String::from(run.program),
            file: run.file,
            command: String::from(run.command),
            started_by: run.started_by,
            by_hand: run.by_hand,
            too_old: false,
            undo: None,
            start,
            stop: None,
            result: 0,
        };
        self.active.insert(number, ActiveRun::new(run));
        Ok(number)
    }

    /// Ends a run, and saves its reads. Later calls with this run give
    /// [`Error::NoRun`].
    ///
    /// # Errors
    ///
    /// - [`Error::NoRun`] when the run did not start, or it ended before.
    /// - [`Error::ReadOnly`] when the store does not write. The run ends, but its
    ///   last reads are not in the record.
    /// - The errors of a save, see [`change`](Store::change). The run ends too.
    pub fn end_run(&mut self, run: RunNumber, stop: Time, result: u32) -> Result<()> {
        let active = self.active.get_mut(&run).ok_or(Error::NoRun)?;
        active.run.stop = Some(stop);
        active.run.result = result;
        active.saved = false;
        let saved = self.save(Vec::new(), None);
        self.active.remove(&run);
        saved.map(drop)
    }

    /// Opens the current version of an object for a run, and puts this into the
    /// record. When the run opens the same version again, the first time stays.
    ///
    /// The read goes to the disk with the next save, or with the end of the run.
    /// When the store is read only, the read is not in the record.
    ///
    /// # Errors
    ///
    /// - [`Error::NoRun`] when the run did not start, or it ended.
    /// - [`Error::NoObject`] when the object does not exist, or it is removed.
    /// - [`Error::RecordDamaged`] when the store finds damage in the record.
    pub fn open_object(
        &mut self,
        run: RunNumber,
        object: ObjectNumber,
        time: Time,
    ) -> Result<Version> {
        if !self.active.contains_key(&run) {
            return Err(Error::NoRun);
        }
        let current = self.current(object)?;
        let version = current
            .filter(|version| !version.removed)
            .ok_or(Error::NoObject)?;
        if !self.is_read_only()
            && let Some(active) = self.active.get_mut(&run)
        {
            let first = ActiveRead { time, saved: false };
            active
                .reads
                .entry((object, version.number))
                .or_insert(first);
        }
        Ok(version)
    }

    /// Copies a part of a version into `to`, from byte `from` on. Returns the
    /// number of copied bytes. It is smaller than the size of `to` only at the end
    /// of the version.
    ///
    /// # Errors
    ///
    /// [`Error::ContentsDamaged`] when a block of this part is damaged. The bytes
    /// in `to` are then not usable. All other files are not affected.
    pub fn read(&mut self, version: &Version, from: u64, to: &mut [u8]) -> Result<usize> {
        contents::read(
            &mut self.blocks,
            &self.header.sizes,
            &version.contents,
            from,
            to,
        )
    }

    /// Saves a change: all its items or none. When this function returns, the
    /// change is safe on the disk.
    ///
    /// # Errors
    ///
    /// After an error, the store shows the same as before.
    ///
    /// - [`Error::NoRun`] when the run did not start, or it ended.
    /// - [`Error::ReadOnly`] when the store does not write any more.
    /// - [`Error::EmptyChange`], and [`Error::TooLarge`] for more than 1,024 items
    ///   or 16 MiB of contents, or for a value with more than 1,024 bytes.
    /// - [`Error::BadName`] and [`Error::NotText`] when a name or a value is not
    ///   permitted.
    /// - [`Error::NoObject`], [`Error::ChangedLater`] and [`Error::WrongKind`] when
    ///   an item does not fit its object.
    /// - [`Error::SameObject`] when two items have the same object.
    /// - [`Error::NameTaken`], [`Error::NoFolder`], [`Error::FolderNotEmpty`] and
    ///   [`Error::FolderInItself`] when the result does not fit together.
    /// - [`Error::DiskFull`] when there is no space for the change.
    /// - [`Error::RecordDamaged`] and [`Error::WriteFailed`]. After them, the store
    ///   is read only. After `WriteFailed`, the next start of the store can find
    ///   the change on the disk, or not.
    pub fn change(&mut self, run: RunNumber, time: Time, items: &[Item<'_>]) -> Result<Change> {
        if !self.active.contains_key(&run) {
            return Err(Error::NoRun);
        }
        if self.is_read_only() {
            return Err(Error::ReadOnly);
        }
        let plan = self.plan(items)?;
        let change = Change {
            number: ChangeNumber(self.header.next_change),
            run,
            time,
            items: Vec::with_capacity(plan.len()),
        };
        self.save(plan, Some(change))?.ok_or(Error::EmptyChange)
    }

    /// Finds the object with this name in a folder.
    ///
    /// # Errors
    ///
    /// [`Error::RecordDamaged`] when the store finds damage in the record.
    pub fn find(&mut self, folder: ObjectNumber, name: &str) -> Result<Option<ObjectNumber>> {
        let named = self.named(folder, name)?;
        Ok(named
            .filter(|version| !version.removed)
            .map(|version| version.object))
    }

    /// Returns all names in a folder, in the order of their bytes.
    ///
    /// # Errors
    ///
    /// - [`Error::NoFolder`] when the object is not a folder, or it is removed.
    /// - [`Error::RecordDamaged`] when the store finds damage in the record.
    pub fn list(&mut self, folder: ObjectNumber) -> Result<Vec<Entry>> {
        if !folder.is_fixed() {
            let version = self.current(folder)?.ok_or(Error::NoFolder)?;
            if version.removed || version.kind != Kind::Folder {
                return Err(Error::NoFolder);
            }
        }
        let prefix = names_key(folder);
        let records = self.tree.list(&mut self.blocks, &prefix)?;
        let mut entries = Vec::with_capacity(records.len());
        for (key, value) in records {
            let name = key.get(prefix.len()..).map(core::str::from_utf8);
            let (Some(Ok(name)), Some(object)) = (name, object_from(&value)) else {
                return Err(self.blocks.damaged());
            };
            // A removed setting keeps its name in the record.
            if folder == ObjectNumber::SETTINGS
                && self.current(object)?.is_none_or(|version| version.removed)
            {
                continue;
            }
            entries.push(Entry {
                name: String::from(name),
                object,
            });
        }
        Ok(entries)
    }

    /// Returns the current version of an object. It can say that the object is
    /// removed. This is not a read of a run, so it is not in the record.
    ///
    /// # Errors
    ///
    /// [`Error::RecordDamaged`] when the store finds damage in the record.
    pub fn current(&mut self, object: ObjectNumber) -> Result<Option<Version>> {
        let last = self.tree.last(&mut self.blocks, &versions_key(object))?;
        last.map(|(key, value)| {
            Version::from_record(&key, &value).ok_or_else(|| self.blocks.damaged())
        })
        .transpose()
    }

    /// Returns one version of an object.
    ///
    /// # Errors
    ///
    /// [`Error::RecordDamaged`] when the store finds damage in the record.
    pub fn version(
        &mut self,
        object: ObjectNumber,
        number: VersionNumber,
    ) -> Result<Option<Version>> {
        let key = version_key(object, number);
        let value = self.tree.get(&mut self.blocks, &key)?;
        value
            .map(|value| Version::from_record(&key, &value).ok_or_else(|| self.blocks.damaged()))
            .transpose()
    }

    /// Returns all versions of an object. The first one is the oldest.
    ///
    /// # Errors
    ///
    /// [`Error::RecordDamaged`] when the store finds damage in the record.
    pub fn versions(&mut self, object: ObjectNumber) -> Result<Vec<Version>> {
        let records = self.tree.list(&mut self.blocks, &versions_key(object))?;
        self.each(&records, Version::from_record)
    }

    /// Returns the number of the newest run, or `None` before the first one.
    #[must_use]
    pub fn last_run(&self) -> Option<RunNumber> {
        let last = self.next_run.saturating_sub(1);
        (last > 0).then_some(RunNumber(last))
    }

    /// Returns a run. A number can have no run in the record, because the power
    /// failed before the first save of this run.
    ///
    /// # Errors
    ///
    /// [`Error::RecordDamaged`] when the store finds damage in the record.
    pub fn run(&mut self, run: RunNumber) -> Result<Option<Run>> {
        if let Some(active) = self.active.get(&run) {
            return Ok(Some(active.run.clone()));
        }
        let value = self.tree.get(&mut self.blocks, &run_key(run))?;
        value
            .map(|value| Run::from_value(run, &value).ok_or_else(|| self.blocks.damaged()))
            .transpose()
    }

    /// Returns all changes of a run. The first one is the oldest.
    ///
    /// # Errors
    ///
    /// [`Error::RecordDamaged`] when the store finds damage in the record.
    pub fn changes(&mut self, run: RunNumber) -> Result<Vec<Change>> {
        let records = self.tree.list(&mut self.blocks, &run_items_key(run))?;
        let items = self.each(&records, |key, value| {
            Some((change_of_item(key)?, ChangeItem::from_value(value)?))
        })?;
        let mut changes = Vec::new();
        for group in items.chunk_by(|(a, _), (b, _)| a == b) {
            let Some((number, _)) = group.first() else {
                continue;
            };
            let value = self.tree.get(&mut self.blocks, &change_key(*number))?;
            let Some((_, time, count)) = value.and_then(|value| change_from(&value)) else {
                return Err(self.blocks.damaged());
            };
            if usize::try_from(count) != Ok(group.len()) {
                return Err(self.blocks.damaged());
            }
            changes.push(Change {
                number: *number,
                run,
                time,
                items: group.iter().map(|(_, item)| *item).collect(),
            });
        }
        Ok(changes)
    }

    /// Returns the change with this number.
    ///
    /// # Errors
    ///
    /// [`Error::RecordDamaged`] when the store finds damage in the record.
    pub fn find_change(&mut self, number: ChangeNumber) -> Result<Option<Change>> {
        let Some(value) = self.tree.get(&mut self.blocks, &change_key(number))? else {
            return Ok(None);
        };
        let (run, time, _) = change_from(&value).ok_or_else(|| self.blocks.damaged())?;
        let records = self.tree.list(&mut self.blocks, &items_key(run, number))?;
        Ok(Some(Change {
            number,
            run,
            time,
            items: self.each(&records, |_, value| ChangeItem::from_value(value))?,
        }))
    }

    /// Returns the lines of one item that have the undo `run` as their author. The
    /// first item of a change has the number 0.
    ///
    /// # Errors
    ///
    /// [`Error::RecordDamaged`] when the store finds damage in the record.
    pub fn answered_lines(
        &mut self,
        run: RunNumber,
        change: ChangeNumber,
        item: u32,
    ) -> Result<Vec<Lines>> {
        let records = self
            .tree
            .list(&mut self.blocks, &lines_key(run, change, item))?;
        let parts = self.each(&records, |_, value| Lines::from_value(value))?;
        Ok(parts.concat())
    }

    /// Returns all versions that a run read, in the order of the objects.
    ///
    /// # Errors
    ///
    /// [`Error::RecordDamaged`] when the store finds damage in the record.
    pub fn reads(&mut self, run: RunNumber) -> Result<Vec<Read>> {
        if let Some(active) = self.active.get(&run) {
            return Ok(active.all_reads().collect());
        }
        let records = self.tree.list(&mut self.blocks, &reads_key(run))?;
        self.each(&records, Read::from_record)
    }

    /// Returns all runs that read a version, in the order of the runs.
    ///
    /// # Errors
    ///
    /// [`Error::RecordDamaged`] when the store finds damage in the record.
    pub fn readers(&mut self, object: ObjectNumber, version: VersionNumber) -> Result<Vec<Read>> {
        let key = readers_key(object, version);
        let records = self.tree.list(&mut self.blocks, &key)?;
        let mut readers = self.each(&records, Read::from_reader_record)?;
        for active in self.active.values() {
            let reads = active.all_reads();
            readers.extend(reads.filter(|read| (read.object, read.version) == (object, version)));
        }
        readers.sort_by_key(|read| read.run);
        readers.dedup();
        Ok(readers)
    }

    /// Returns the number that the next new object gets.
    pub(crate) fn next_object(&self) -> ObjectNumber {
        ObjectNumber(self.header.next_object)
    }

    /// Returns the current version of the object that has this name in the record.
    /// A setting that is removed still has its name there.
    pub(crate) fn named(&mut self, folder: ObjectNumber, name: &str) -> Result<Option<Version>> {
        let key = name_key(folder, name);
        let Some(value) = self.tree.get(&mut self.blocks, &key)? else {
            return Ok(None);
        };
        let object = object_from(&value).ok_or_else(|| self.blocks.damaged())?;
        match self.current(object)? {
            Some(version) => Ok(Some(version)),
            None => Err(self.blocks.damaged()),
        }
    }

    /// Reads each record with `from`. A record that it cannot read is damaged.
    fn each<T>(
        &mut self,
        records: &[(Key, Value)],
        from: impl Fn(&[u8], &[u8]) -> Option<T>,
    ) -> Result<Vec<T>> {
        let items = records.iter().map(|(key, value)| from(key, value));
        items
            .collect::<Option<_>>()
            .ok_or_else(|| self.blocks.damaged())
    }

    /// Writes one save: a change, if there is one, and everything of the active
    /// runs that is not on the disk yet.
    fn save(&mut self, plan: Vec<Planned<'_>>, change: Option<Change>) -> Result<Option<Change>> {
        if self.is_read_only() {
            return Err(Error::ReadOnly);
        }
        let mut header = self.header.clone();
        let mut updates = Updates::new();
        for active in self.active.values() {
            active.add_records(&mut updates);
        }
        let mut draft = Draft::new(&mut self.blocks, &mut self.counters, &self.header);
        let change = match change {
            None => None,
            Some(mut change) => {
                let versions = new_versions(&mut draft, &mut header, plan, &change)?;
                change.items = add_change(&mut updates, &change, &versions)?;
                header.next_change = header.next_change.saturating_add(1);
                Some(change)
            }
        };
        header.root = self.tree.update(&mut draft, updates)?;
        let new = draft.finish()?;
        new.describe(&mut header);
        header.save = header.save.saturating_add(1);
        header.next_run = self.next_run;
        new.write(&mut self.blocks, &header)?;
        // The save is complete. Only now, the data in memory changes too.
        self.counters.adopt(new.into_counters());
        self.tree.adopt(header.root);
        self.header = header;
        for active in self.active.values_mut() {
            active.mark_saved();
        }
        Ok(change)
    }
}

/// A new version, and the one before it.
struct NewVersion {
    old: Option<Version>,
    new: Version,
}

/// Puts the contents of all planned versions into the draft.
fn new_versions<'a, D: Disk>(
    draft: &mut Draft<'_, 'a, D>,
    header: &mut Header,
    plan: Vec<Planned<'a>>,
    change: &Change,
) -> Result<Vec<NewVersion>> {
    let sizes = header.sizes;
    let mut versions = Vec::with_capacity(plan.len());
    for planned in plan {
        let old = planned.old.as_ref();
        let old_contents = old.map_or(&NO_CONTENTS, |old| &old.contents);
        let contents = match planned.contents {
            NewContents::Old => {
                contents::share(draft, old_contents)?;
                old_contents.clone()
            }
            NewContents::New(data) => contents::write(draft, &sizes, data, old_contents)?,
        };
        let number = old.map_or(0, |old| old.number.0);
        let number = number.checked_add(1).ok_or(Error::TooLarge)?;
        let blocks = |contents: &Contents| contents::block_count(contents.size(), &sizes);
        header.current = header
            .current
            .saturating_add(blocks(&contents))
            .saturating_sub(blocks(old_contents));
        header.next_object = header.next_object.max(planned.object.0.saturating_add(1));
        let new = Version {
            object: planned.object,
            number: VersionNumber(number),
            run: change.run,
            change: change.number,
            folder: planned.folder,
            name: planned.name,
            kind: planned.kind,
            removed: planned.removed,
            contents,
        };
        versions.push(NewVersion {
            old: planned.old,
            new,
        });
    }
    Ok(versions)
}

/// Adds all records of a change. Returns its items.
fn add_change(
    updates: &mut Updates,
    change: &Change,
    versions: &[NewVersion],
) -> Result<Vec<ChangeItem>> {
    // First all old names go away. Thus an object can get the name that a
    // different object had before. A removed setting keeps its name, so that the same
    // key is always the same object.
    for NewVersion { old, .. } in versions {
        if let Some(old) = old
            && old.kind != Kind::Setting
        {
            updates.insert(name_key(old.folder, &old.name), None);
        }
    }
    let mut items = Vec::with_capacity(versions.len());
    for (number, NewVersion { old, new }) in (0..).zip(versions) {
        if !new.removed {
            let key = name_key(new.folder, &new.name);
            updates.insert(key, Some(object_value(new.object)));
        }
        updates.insert(version_key(new.object, new.number), Some(new.to_value()));
        let item = ChangeItem {
            object: new.object,
            old: old.as_ref().map(|old| old.number),
            new: new.number,
            answers: Answers::default(),
        };
        let key = item_key(change.run, change.number, number);
        updates.insert(key, Some(item.to_value()));
        items.push(item);
    }
    let count = u32::try_from(items.len()).map_err(|_| Error::TooLarge)?;
    let value = change_value(change.run, change.time, count);
    updates.insert(change_key(change.number), Some(value));
    Ok(items)
}
