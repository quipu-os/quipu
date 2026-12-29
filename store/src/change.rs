// SPDX-License-Identifier: GPL-3.0-or-later

//! The items of a change, and the rules that each change must follow.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;

use crate::disk::Disk;
use crate::error::{Error, Result};
use crate::names::{check_key, check_name, is_text};
use crate::record::{Kind, ObjectNumber, Version, VersionNumber};
use crate::store::Store;

/// The most items in one change.
const MOST_ITEMS: usize = 1024;
/// The most bytes of contents in one change, and thus also in one file: 16 MiB.
pub(crate) const MOST_CONTENTS: usize = 16 << 20;
/// The largest value of a setting.
const LARGEST_VALUE: usize = 1024;

/// One item of a change.
///
/// An item for an object that exists has a `base`: the version that the program
/// started from. One change can have only one item for each object.
#[derive(Clone, Copy, Debug)]
pub enum Item<'a> {
    /// Makes a file.
    NewFile {
        /// The folder of the file.
        folder: ObjectNumber,
        /// The name of the file.
        name: &'a str,
        /// The contents of the file.
        contents: &'a [u8],
    },
    /// Makes a folder.
    NewFolder {
        /// The folder that gets the new folder.
        folder: ObjectNumber,
        /// The name of the new folder.
        name: &'a str,
    },
    /// Makes a setting. When there was a setting with this key before, it is the
    /// same object, and it keeps its history.
    NewSetting {
        /// The key, for example `format/width`.
        key: &'a str,
        /// The value.
        value: &'a str,
    },
    /// Gives new contents to a file, or a new value to a setting.
    Contents {
        /// The object.
        object: ObjectNumber,
        /// The version that the program started from.
        base: VersionNumber,
        /// The full new contents.
        contents: &'a [u8],
    },
    /// Gives a new name or a new folder to a file or a folder.
    Place {
        /// The object.
        object: ObjectNumber,
        /// The version that the program started from.
        base: VersionNumber,
        /// The new folder.
        folder: ObjectNumber,
        /// The new name.
        name: &'a str,
    },
    /// Removes an object. Its history stays.
    Remove {
        /// The object.
        object: ObjectNumber,
        /// The version that the program started from.
        base: VersionNumber,
    },
}

/// One new version. It follows all rules, but it is not saved yet.
#[derive(Debug)]
pub(crate) struct Planned<'a> {
    pub(crate) object: ObjectNumber,
    /// The version before the change.
    pub(crate) old: Option<Version>,
    pub(crate) folder: ObjectNumber,
    pub(crate) name: String,
    pub(crate) kind: Kind,
    pub(crate) removed: bool,
    pub(crate) contents: NewContents<'a>,
}

#[derive(Debug)]
pub(crate) enum NewContents<'a> {
    /// The contents of the old version.
    Old,
    New(&'a [u8]),
}

impl Planned<'_> {
    /// Returns true when the object gets a folder and a name that it did not have.
    fn has_new_place(&self) -> bool {
        !self.removed
            && self
                .old
                .as_ref()
                .is_none_or(|old| old.folder != self.folder || old.name != self.name)
    }
}

impl<D: Disk> Store<D> {
    /// Checks the items of a change, and returns the new versions.
    ///
    /// All items are checked together, because only the result must follow the
    /// rules. For example, one change can give two files each other's name.
    pub(crate) fn plan<'a>(&mut self, items: &[Item<'a>]) -> Result<Vec<Planned<'a>>> {
        if items.is_empty() {
            return Err(Error::EmptyChange);
        }
        let sizes = items.iter().map(|item| match item {
            Item::NewFile { contents, .. } | Item::Contents { contents, .. } => contents.len(),
            Item::NewSetting { value, .. } => value.len(),
            Item::NewFolder { .. } | Item::Place { .. } | Item::Remove { .. } => 0,
        });
        if items.len() > MOST_ITEMS || sizes.fold(0, usize::saturating_add) > MOST_CONTENTS {
            return Err(Error::TooLarge);
        }
        let mut plan: BTreeMap<ObjectNumber, usize> = BTreeMap::new();
        let mut versions = Vec::with_capacity(items.len());
        let mut next = self.next_object();
        for (place, item) in items.iter().enumerate() {
            let version = self.plan_item(item, next)?;
            if version.object == next {
                next = ObjectNumber(next.0.saturating_add(1));
            }
            if plan.insert(version.object, place).is_some() {
                return Err(match item {
                    Item::NewSetting { .. } => Error::NameTaken,
                    _ => Error::SameObject,
                });
            }
            versions.push(version);
        }
        let after = After {
            versions: &versions,
            places: &plan,
        };
        self.check_places(&after)?;
        Ok(versions)
    }

    /// Checks one item alone. A new object gets the number `next`.
    fn plan_item<'a>(&mut self, item: &Item<'a>, next: ObjectNumber) -> Result<Planned<'a>> {
        let new = |folder, name: &str, kind, contents| Planned {
            object: next,
            old: None,
            folder,
            name: String::from(name),
            kind,
            removed: false,
            contents: NewContents::New(contents),
        };
        match *item {
            Item::NewFile {
                folder,
                name,
                contents,
            } => {
                check_name(name)?;
                Ok(new(folder, name, Kind::File, contents))
            }
            Item::NewFolder { folder, name } => {
                check_name(name)?;
                Ok(new(folder, name, Kind::Folder, &[]))
            }
            Item::NewSetting { key, value } => {
                check_key(key)?;
                check_value(value.as_bytes())?;
                let setting = new(ObjectNumber::SETTINGS, key, Kind::Setting, value.as_bytes());
                // A removed setting still has its name in the record.
                match self.named(ObjectNumber::SETTINGS, key)? {
                    None => Ok(setting),
                    Some(old) if old.removed => Ok(Planned {
                        object: old.object,
                        old: Some(old),
                        ..setting
                    }),
                    Some(_) => Err(Error::NameTaken),
                }
            }
            Item::Contents {
                object,
                base,
                contents,
            } => {
                let old = self.base(object, base)?;
                match old.kind {
                    Kind::File => {}
                    Kind::Folder => return Err(Error::WrongKind),
                    Kind::Setting => check_value(contents)?,
                }
                Ok(Planned {
                    contents: NewContents::New(contents),
                    ..unchanged(old)
                })
            }
            Item::Place {
                object,
                base,
                folder,
                name,
            } => {
                let old = self.base(object, base)?;
                if old.kind == Kind::Setting {
                    return Err(Error::WrongKind);
                }
                check_name(name)?;
                Ok(Planned {
                    folder,
                    name: String::from(name),
                    ..unchanged(old)
                })
            }
            Item::Remove { object, base } => Ok(Planned {
                removed: true,
                contents: NewContents::New(&[]),
                ..unchanged(self.base(object, base)?)
            }),
        }
    }

    /// Returns the current version of an object, if it is `base`.
    fn base(&mut self, object: ObjectNumber, base: VersionNumber) -> Result<Version> {
        let current = self.current(object)?.ok_or(Error::NoObject)?;
        if current.number != base {
            return Err(Error::ChangedLater {
                object,
                current: current.number,
            });
        }
        if current.removed {
            return Err(Error::NoObject);
        }
        Ok(current)
    }

    /// Checks that all names and folders fit together after the change.
    fn check_places(&mut self, after: &After<'_, '_>) -> Result<()> {
        let mut names = BTreeSet::new();
        let mut checked = BTreeSet::new();
        for version in after.versions {
            if version.removed {
                if version.kind == Kind::Folder {
                    self.check_empty(after, version.object)?;
                }
                continue;
            }
            if version.has_new_place() {
                self.check_folder(after, version, &mut checked)?;
                if let Some(other) = self.named(version.folder, &version.name)?
                    && after.get(other.object).is_none()
                {
                    return Err(Error::NameTaken);
                }
            }
            // An object in the change that keeps its place still has its name.
            if !names.insert((version.folder, version.name.as_str())) {
                return Err(Error::NameTaken);
            }
        }
        Ok(())
    }

    /// Checks that nothing is in a folder after the change.
    fn check_empty(&mut self, after: &After<'_, '_>, folder: ObjectNumber) -> Result<()> {
        for entry in self.list(folder)? {
            let stays = |version: &Planned<'_>| !version.removed && version.folder == folder;
            if after.get(entry.object).is_none_or(stays) {
                return Err(Error::FolderNotEmpty);
            }
        }
        Ok(())
    }

    /// Checks that an object can be in its new folder: the folder is there, and it
    /// is not in the object.
    ///
    /// `checked` has the folders that earlier items of the change went through.
    /// Thus many items in one deep folder do not go to the top again.
    fn check_folder(
        &mut self,
        after: &After<'_, '_>,
        version: &Planned<'_>,
        checked: &mut BTreeSet<ObjectNumber>,
    ) -> Result<()> {
        if version.kind == Kind::Setting {
            return Ok(());
        }
        let mut seen = BTreeSet::from([version.object]);
        let mut folder = version.folder;
        while !folder.is_fixed() && !checked.contains(&folder) {
            if !seen.insert(folder) {
                return Err(Error::FolderInItself);
            }
            let (kind, removed, above) = match after.get(folder) {
                Some(version) => (version.kind, version.removed, version.folder),
                None => match self.current(folder)? {
                    Some(version) => (version.kind, version.removed, version.folder),
                    None => return Err(Error::NoFolder),
                },
            };
            if removed || kind != Kind::Folder {
                return Err(Error::NoFolder);
            }
            folder = above;
        }
        if folder == ObjectNumber::SETTINGS {
            return Err(Error::NoFolder);
        }
        // The object itself can be a file.
        seen.remove(&version.object);
        checked.append(&mut seen);
        Ok(())
    }
}

/// The objects of a change, as they are after it.
struct After<'p, 'a> {
    versions: &'p [Planned<'a>],
    places: &'p BTreeMap<ObjectNumber, usize>,
}

impl<'p, 'a> After<'p, 'a> {
    /// Returns the new version of an object, or `None` when it is not in the
    /// change.
    fn get(&self, object: ObjectNumber) -> Option<&'p Planned<'a>> {
        self.versions.get(*self.places.get(&object)?)
    }
}

/// Returns a new version that is equal to the old one.
fn unchanged<'a>(old: Version) -> Planned<'a> {
    Planned {
        object: old.object,
        folder: old.folder,
        name: old.name.clone(),
        kind: old.kind,
        removed: false,
        contents: NewContents::Old,
        old: Some(old),
    }
}

fn check_value(value: &[u8]) -> Result<()> {
    if value.len() > LARGEST_VALUE {
        return Err(Error::TooLarge);
    }
    if !is_text(value) {
        return Err(Error::NotText);
    }
    Ok(())
}
