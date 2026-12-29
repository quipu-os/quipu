// SPDX-License-Identifier: GPL-3.0-or-later

//! A very simple model of the store. It keeps a full copy of each version, and it
//! checks the full state after each change.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::rc::Rc;

use quipu_store::{
    Answers, Change, ChangeItem, ChangeNumber, Entry, Error, Item, Kind, ObjectNumber, Read, Run,
    RunNumber, Store, Time, VersionNumber,
};

use super::disk::MemoryDisk;

/// One version with all its contents.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Copy {
    pub(crate) run: RunNumber,
    pub(crate) change: ChangeNumber,
    pub(crate) folder: ObjectNumber,
    pub(crate) name: String,
    pub(crate) kind: Kind,
    pub(crate) removed: bool,
    pub(crate) contents: Rc<[u8]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Model {
    pub(crate) objects: BTreeMap<ObjectNumber, Vec<Copy>>,
    pub(crate) runs: BTreeMap<RunNumber, Run>,
    pub(crate) changes: Vec<Change>,
    pub(crate) reads: BTreeMap<(RunNumber, ObjectNumber, VersionNumber), Time>,
}

impl Model {
    /// The number and the contents of the current version.
    pub(crate) fn current(&self, object: ObjectNumber) -> Option<(VersionNumber, &Copy)> {
        let versions = self.objects.get(&object)?;
        Some((VersionNumber(versions.len() as u32), versions.last()?))
    }

    /// All objects that are not removed.
    pub(crate) fn live(&self) -> impl Iterator<Item = (ObjectNumber, &Copy)> {
        let objects = self.objects.iter();
        let last = objects.filter_map(|(object, versions)| Some((*object, versions.last()?)));
        last.filter(|(_, version)| !version.removed)
    }

    /// Does all items of a change. When the result does not follow the rules, it
    /// returns each error that the store can give.
    pub(crate) fn change(
        &mut self,
        run: RunNumber,
        time: Time,
        items: &[Item<'_>],
    ) -> Result<Change, Vec<Error>> {
        let mut new = self.clone();
        let mut errors = Vec::new();
        let number = ChangeNumber(self.changes.len() as u64 + 1);
        let mut change = Change {
            number,
            run,
            time,
            items: Vec::new(),
        };
        for item in items {
            let (object, version) = match self.new_version(item, run, number, new.objects.len()) {
                Ok(done) => done,
                Err(error) => {
                    errors.push(error);
                    continue;
                }
            };
            if let Some(old) = change.items.iter().find(|old| old.object == object) {
                errors.push(Error::ChangedLater {
                    object,
                    current: old.new,
                });
                errors.push(Error::NameTaken);
            }
            let versions = new.objects.entry(object).or_default();
            versions.push(version);
            let count = versions.len() as u32;
            change.items.push(ChangeItem {
                object,
                old: (count > 1).then(|| VersionNumber(count - 1)),
                new: VersionNumber(count),
                answers: Answers::default(),
            });
        }
        new.check(&mut errors);
        if !errors.is_empty() {
            return Err(errors);
        }
        new.changes.push(change.clone());
        *self = new;
        Ok(change)
    }

    /// Returns the object of an item, and its new version. Each item starts from the
    /// state before the change.
    fn new_version(
        &self,
        item: &Item<'_>,
        run: RunNumber,
        change: ChangeNumber,
        objects: usize,
    ) -> Result<(ObjectNumber, Copy), Error> {
        let next = ObjectNumber(objects as u64 + 4);
        let new = |folder, name: &str, kind, contents: &[u8]| Copy {
            run,
            change,
            folder,
            name: name.into(),
            kind,
            removed: false,
            contents: contents.into(),
        };
        let old = |object, base| {
            let (current, old) = self.current(object).ok_or(Error::NoObject)?;
            if current != base {
                return Err(Error::ChangedLater { object, current });
            }
            if old.removed {
                return Err(Error::NoObject);
            }
            Ok(Copy {
                run,
                change,
                ..old.clone()
            })
        };
        Ok(match *item {
            Item::NewFile {
                folder,
                name,
                contents,
            } => (next, new(folder, name, Kind::File, contents)),
            Item::NewFolder { folder, name } => (next, new(folder, name, Kind::Folder, &[])),
            Item::NewSetting { key, value } => {
                let mut objects = self.objects.iter();
                let old = objects.find(|(_, versions)| {
                    versions[0].kind == Kind::Setting && versions[0].name == key
                });
                let setting = new(ObjectNumber::SETTINGS, key, Kind::Setting, value.as_bytes());
                match old {
                    None => (next, setting),
                    Some((object, versions)) if versions[versions.len() - 1].removed => {
                        (*object, setting)
                    }
                    Some(_) => return Err(Error::NameTaken),
                }
            }
            Item::Contents {
                object,
                base,
                contents,
            } => {
                let old = old(object, base)?;
                if old.kind == Kind::Folder {
                    return Err(Error::WrongKind);
                }
                (
                    object,
                    Copy {
                        contents: contents.into(),
                        ..old
                    },
                )
            }
            Item::Place {
                object,
                base,
                folder,
                name,
            } => {
                let old = old(object, base)?;
                if old.kind == Kind::Setting {
                    return Err(Error::WrongKind);
                }
                (
                    object,
                    Copy {
                        folder,
                        name: name.into(),
                        ..old
                    },
                )
            }
            Item::Remove { object, base } => {
                let old = old(object, base)?;
                (
                    object,
                    Copy {
                        removed: true,
                        contents: Rc::from([]),
                        ..old
                    },
                )
            }
        })
    }

    /// Checks all names and folders.
    fn check(&self, errors: &mut Vec<Error>) {
        let mut names = BTreeSet::new();
        for (object, version) in self.live() {
            if !names.insert((version.folder, &version.name)) {
                errors.push(Error::NameTaken);
            }
            if version.kind == Kind::Setting {
                continue;
            }
            let mut folder = version.folder;
            let mut steps = 0;
            while folder != ObjectNumber::HOME && folder != ObjectNumber::PROGRAMS {
                if folder == object || steps > self.objects.len() {
                    errors.push(Error::FolderInItself);
                    break;
                }
                steps += 1;
                match self.current(folder) {
                    Some((_, above)) if !above.removed && above.kind == Kind::Folder => {
                        folder = above.folder;
                    }
                    _ => {
                        errors.extend([Error::NoFolder, Error::FolderNotEmpty]);
                        break;
                    }
                }
            }
        }
    }

    /// Reads everything in the store. Each answer must be the same as in the model,
    /// or an error. Returns the errors, with the object of each one.
    pub(crate) fn compare(&self, store: &mut Store<MemoryDisk>) -> Vec<(ObjectNumber, Error)> {
        let mut errors = Vec::new();
        let none = ObjectNumber(0);
        for (object, copies) in &self.objects {
            if let Some(versions) = good(store.versions(*object), *object, &mut errors) {
                assert_eq!(versions.len(), copies.len());
                let current = good(store.current(*object), *object, &mut errors);
                assert!(current.is_none_or(|current| current.as_ref() == versions.last()));
                for (number, (version, copy)) in (1..).zip(versions.iter().zip(copies)) {
                    let mut contents = vec![0; copy.contents.len() + 1];
                    let count = store.read(version, 0, &mut contents);
                    if let Some(count) = good(count, *object, &mut errors) {
                        assert!(
                            contents[..count] == *copy.contents,
                            "contents of {object:?}"
                        );
                    }
                    let found = Copy {
                        run: version.run,
                        change: version.change,
                        folder: version.folder,
                        name: version.name.clone(),
                        kind: version.kind,
                        removed: version.removed,
                        contents: Rc::clone(&copy.contents),
                    };
                    assert_eq!((version.object, version.number.0), (*object, number));
                    assert_eq!(found, *copy);
                    assert_eq!(version.size(), copy.contents.len() as u64);
                }
            }
            for number in 1..=copies.len() as u32 {
                let version = VersionNumber(number);
                let readers = good(store.readers(*object, version), *object, &mut errors);
                assert!(readers.is_none_or(|readers| {
                    readers
                        == self.reads_with(|read| (read.object, read.version) == (*object, version))
                }));
            }
        }
        self.compare_folders(store, &mut errors);
        for (number, run) in &self.runs {
            let found = good(store.run(*number), none, &mut errors);
            assert!(
                found.is_none_or(|found| found.as_ref() == Some(run)),
                "{run:?}"
            );
            let changes = self.changes.iter().filter(|change| change.run == *number);
            let found = good(store.changes(*number), none, &mut errors);
            assert!(found.is_none_or(|found| found.iter().eq(changes)));
            let found = good(store.reads(*number), none, &mut errors);
            assert!(found.is_none_or(|found| found == self.reads_with(|read| read.run == *number)));
        }
        for change in &self.changes {
            let found = good(store.find_change(change.number), none, &mut errors);
            assert!(found.is_none_or(|found| found.as_ref() == Some(change)));
        }
        assert_eq!(store.last_run(), self.runs.keys().last().copied());
        errors
    }

    fn compare_folders(
        &self,
        store: &mut Store<MemoryDisk>,
        errors: &mut Vec<(ObjectNumber, Error)>,
    ) {
        let folders = self
            .live()
            .filter(|(_, version)| version.kind == Kind::Folder);
        let folders = folders
            .map(|(object, _)| object)
            .chain([ObjectNumber::HOME, ObjectNumber::SETTINGS]);
        for folder in folders {
            let entries = self.live().filter(|(_, version)| version.folder == folder);
            let mut expected: Vec<_> = entries
                .map(|(object, version)| Entry {
                    name: version.name.clone(),
                    object,
                })
                .collect();
            expected.sort_by(|a, b| a.name.cmp(&b.name));
            for entry in &expected {
                let found = good(store.find(folder, &entry.name), folder, errors);
                assert!(found.is_none_or(|found| found == Some(entry.object)));
            }
            let found = good(store.list(folder), folder, errors);
            assert!(found.is_none_or(|found| found == expected));
        }
    }

    fn reads_with(&self, is_wanted: impl Fn(&Read) -> bool) -> Vec<Read> {
        let reads = self.reads.iter();
        let reads = reads.map(|(&(run, object, version), &time)| Read {
            run,
            object,
            version,
            time,
        });
        reads.filter(is_wanted).collect()
    }
}

/// Returns a good result, or puts the error into the list. Only damage can give an
/// error here.
fn good<T>(
    result: Result<T, Error>,
    object: ObjectNumber,
    errors: &mut Vec<(ObjectNumber, Error)>,
) -> Option<T> {
    match result {
        Ok(result) => Some(result),
        Err(error) => {
            assert!(
                matches!(error, Error::RecordDamaged | Error::ContentsDamaged),
                "{error:?}"
            );
            errors.push((object, error));
            None
        }
    }
}
