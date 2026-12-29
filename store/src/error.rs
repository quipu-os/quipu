// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt;

use crate::record::{ObjectNumber, VersionNumber};

/// The result of a function of the store.
pub type Result<T> = core::result::Result<T, Error>;

/// Why the store did not do something.
///
/// After an error, the store shows the same objects, versions and record as before
/// the call. Only after [`WriteFailed`](Error::WriteFailed) can the next start find
/// the change on the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The disk has no complete store, and it is not empty.
    NoStore,
    /// The store on the disk has a format that this library does not know.
    UnknownFormat,
    /// The disk is smaller than 4 MiB, larger than 320 GiB, or smaller than the
    /// store on it.
    DiskSize,
    /// A block of the record is damaged. The store does not write any more until
    /// the next start.
    RecordDamaged,
    /// The contents of this version are damaged. All other files are not affected.
    ContentsDamaged,
    /// The disk could not read one of its first blocks. So the store does not know if
    /// the disk is empty, and makes no new store.
    ReadFailed,
    /// The disk could not write. The store does not write any more until the next
    /// start, because it does not know which data arrived.
    WriteFailed,
    /// The store does not write, because it found damage before, or because the disk
    /// had an error.
    ReadOnly,
    /// There is no free block for this change.
    DiskFull,
    /// The run did not start, or it ended.
    NoRun,
    /// There is no object with this number, or it is removed.
    NoObject,
    /// The version in the item is not the current one.
    ChangedLater {
        /// The object that changed.
        object: ObjectNumber,
        /// Its current version.
        current: VersionNumber,
    },
    /// Two items of the change have the same object.
    SameObject,
    /// The folder does not exist or is removed, or it is not a folder.
    NoFolder,
    /// A folder that is not empty cannot be removed.
    FolderNotEmpty,
    /// A folder cannot be in itself.
    FolderInItself,
    /// An object in this folder has this name.
    NameTaken,
    /// The name, the key of a setting, or the name of the program is not
    /// permitted.
    BadName,
    /// The value of a setting is not text.
    NotText,
    /// The file, the change, the value or the command is larger than the limit.
    TooLarge,
    /// The kind of the object does not permit this: contents for a folder, or a
    /// new name for a setting.
    WrongKind,
    /// The change has no items.
    EmptyChange,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoStore => "the disk has no store, and it is not empty",
            Self::UnknownFormat => "the store on the disk has an unknown format",
            Self::DiskSize => "the size of the disk is not correct",
            Self::RecordDamaged => "the record is damaged",
            Self::ContentsDamaged => "the contents of this file are damaged",
            Self::ReadFailed => "the disk could not read its first blocks",
            Self::WriteFailed => "the disk could not write",
            Self::ReadOnly => "the store does not write, because of an earlier error",
            Self::DiskFull => "the disk is full",
            Self::NoRun => "the run did not start, or it ended",
            Self::NoObject => "there is no such object",
            Self::ChangedLater { .. } => "the object changed later",
            Self::SameObject => "two items have the same object",
            Self::NoFolder => "there is no such folder",
            Self::FolderNotEmpty => "the folder is not empty",
            Self::FolderInItself => "a folder cannot be in itself",
            Self::NameTaken => "the name is taken",
            Self::BadName => "the name is not permitted",
            Self::NotText => "the value is not text",
            Self::TooLarge => "the data is too large",
            Self::WrongKind => "the kind of the object does not permit this",
            Self::EmptyChange => "the change has no items",
        })
    }
}

impl core::error::Error for Error {}
