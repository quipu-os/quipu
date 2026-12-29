// SPDX-License-Identifier: GPL-3.0-or-later

//! The records of the tree: their types, their keys and their bytes.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::blocks::Pointer;
use crate::bytes::{Fields, put_u32, put_u64};
use crate::tree::{Key, Value};

/// The number of an object. It never changes and is never used again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ObjectNumber(pub u64);

impl ObjectNumber {
    /// The home folder.
    pub const HOME: Self = Self(1);
    /// The folder with all settings.
    pub const SETTINGS: Self = Self(2);
    /// The folder for private folders of the programs.
    pub const PROGRAMS: Self = Self(3);
    /// The first number that a new store gives to an object.
    pub(crate) const FIRST: u64 = 4;

    /// Returns true for the folders that are always there. They have no version.
    pub(crate) fn is_fixed(self) -> bool {
        (1..Self::FIRST).contains(&self.0)
    }
}

/// The number of a version of one object. The first version has the number 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct VersionNumber(pub u32);

/// The number of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RunNumber(pub u64);

/// The number of a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ChangeNumber(pub u64);

/// Milliseconds since 1 January 1970, UTC. In the record, 0 means "not known".
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Time(pub u64);

/// What an object is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A file.
    File,
    /// A folder.
    Folder,
    /// A setting. Its name is its full key, for example `format/width`.
    Setting,
}

/// The name, the folder and the contents of an object at one time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    /// The object.
    pub object: ObjectNumber,
    /// The number of this version.
    pub number: VersionNumber,
    /// The run that made this version.
    pub run: RunNumber,
    /// The change that made this version.
    pub change: ChangeNumber,
    /// The folder of the object.
    pub folder: ObjectNumber,
    /// The name of the object. A removed object keeps its last name.
    pub name: String,
    /// What the object is.
    pub kind: Kind,
    /// True when this version says that the object is removed.
    pub removed: bool,
    pub(crate) contents: Contents,
}

impl Version {
    /// Returns the size of the contents in bytes.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.contents.size()
    }
}

/// Where the contents of a version are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Contents {
    /// In the version itself.
    Inline(Vec<u8>),
    /// In blocks. With 0 levels, the pointers go to the blocks with the data.
    /// With more levels, pointer blocks are between.
    Blocks {
        levels: u8,
        size: u64,
        pointers: Vec<Pointer>,
    },
}

/// The contents of an object that did not exist.
pub(crate) static NO_CONTENTS: Contents = Contents::Inline(Vec::new());

impl Contents {
    pub(crate) fn size(&self) -> u64 {
        match self {
            Self::Inline(data) => u64::try_from(data.len()).unwrap_or(u64::MAX),
            Self::Blocks { size, .. } => *size,
        }
    }
}

/// The length and the checksum of a program file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProgramFile {
    /// The length in bytes.
    pub length: u32,
    /// The checksum.
    pub checksum: u32,
}

/// What the store must know at the start of a run.
#[derive(Clone, Copy, Debug)]
pub struct NewRun<'a> {
    /// The name of the program, or of the command of the shell.
    pub program: &'a str,
    /// The file of the program. It is empty for a command of the shell.
    pub file: ProgramFile,
    /// The full command.
    pub command: &'a str,
    /// The run that started this one, or `None` for the shell.
    pub started_by: Option<RunNumber>,
    /// True when the user works by hand in this run.
    pub by_hand: bool,
}

impl<'a> NewRun<'a> {
    /// Returns a run that the shell starts, without a program file.
    #[must_use]
    pub fn new(program: &'a str, command: &'a str) -> Self {
        Self {
            program,
            file: ProgramFile::default(),
            command,
            started_by: None,
            by_hand: false,
        }
    }
}

/// One start of a program, or one command of the shell that changes something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The number of the run.
    pub number: RunNumber,
    /// The name of the program, or of the command of the shell.
    pub program: String,
    /// The file of the program.
    pub file: ProgramFile,
    /// The full command.
    pub command: String,
    /// The run that started this one, or `None` for the shell.
    pub started_by: Option<RunNumber>,
    /// True when the user works by hand in this run.
    pub by_hand: bool,
    /// True when a part of the run is no longer in the record.
    pub too_old: bool,
    /// Which run this one takes back, when it is an undo or a redo.
    pub undo: Option<Undo>,
    /// When the run started.
    pub start: Time,
    /// When the run stopped. `None` when it did not stop yet, or when the power
    /// failed during the run.
    pub stop: Option<Time>,
    /// The result number of the program. 0 is good.
    pub result: u32,
}

/// What an undo takes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Undo {
    /// The command that the user typed.
    pub kind: UndoKind,
    /// The run that is taken back.
    pub run: RunNumber,
}

/// The three commands that take back a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndoKind {
    /// `undo` without a name.
    Newest,
    /// `undo` with the name of a program or the number of a run.
    Named,
    /// `redo`.
    Redo,
}

/// One save: all its items are on the disk, or none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The number of the change.
    pub number: ChangeNumber,
    /// The run that made the change.
    pub run: RunNumber,
    /// When the change was made.
    pub time: Time,
    /// The changed objects.
    pub items: Vec<ChangeItem>,
}

/// One object in a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangeItem {
    /// The object.
    pub object: ObjectNumber,
    /// The version before the change, or `None` when the object did not exist.
    pub old: Option<VersionNumber>,
    /// The version that the change made.
    pub new: VersionNumber,
    /// The parts that have this undo as their author.
    pub answers: Answers,
}

/// The parts of a new version that have an undo as their author, because the
/// user decided about them in an answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Answers {
    /// The name.
    pub name: bool,
    /// The full contents.
    pub contents: bool,
    /// Some lines. [`Store::answered_lines`](crate::Store::answered_lines) gives
    /// them.
    pub lines: bool,
}

/// Some lines of a text that are next to each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lines {
    /// The first line. The first line of a text has the number 0.
    pub first: u32,
    /// The number of lines.
    pub count: u32,
}

/// A run opened a version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Read {
    /// The run.
    pub run: RunNumber,
    /// The object that it read.
    pub object: ObjectNumber,
    /// The version that it read.
    pub version: VersionNumber,
    /// When the run opened this version the first time.
    pub time: Time,
}

// Keys. Their numbers have the high byte first, so that they sort correctly.

/// Returns a key that starts with a letter and some numbers of 8 bytes.
fn key(letter: u8, numbers: &[u64]) -> Key {
    let mut key = vec![letter];
    for number in numbers {
        key.extend_from_slice(&number.to_be_bytes());
    }
    key
}

/// The start of the keys of all names in a folder.
pub(crate) fn names_key(folder: ObjectNumber) -> Key {
    key(b'N', &[folder.0])
}

/// `N`: finds a name.
pub(crate) fn name_key(folder: ObjectNumber, name: &str) -> Key {
    let mut key = names_key(folder);
    key.extend_from_slice(name.as_bytes());
    key
}

/// The start of the keys of all versions of an object.
pub(crate) fn versions_key(object: ObjectNumber) -> Key {
    let mut key = key(b'O', &[object.0]);
    key.push(1);
    key
}

/// `O`, 1: a version.
pub(crate) fn version_key(object: ObjectNumber, version: VersionNumber) -> Key {
    let mut key = versions_key(object);
    key.extend_from_slice(&version.0.to_be_bytes());
    key
}

/// The start of the keys of all runs that read a version.
pub(crate) fn readers_key(object: ObjectNumber, version: VersionNumber) -> Key {
    let mut key = key(b'O', &[object.0]);
    key.push(2);
    key.extend_from_slice(&version.0.to_be_bytes());
    key
}

/// `O`, 2: a run that read a version.
pub(crate) fn reader_key(read: &Read) -> Key {
    let mut key = readers_key(read.object, read.version);
    key.extend_from_slice(&read.run.0.to_be_bytes());
    key
}

/// The start of the keys of all items of the changes of a run.
pub(crate) fn run_items_key(run: RunNumber) -> Key {
    key(b'C', &[run.0])
}

/// The start of the keys of all items of a change.
pub(crate) fn items_key(run: RunNumber, change: ChangeNumber) -> Key {
    key(b'C', &[run.0, change.0])
}

/// `C`: one item of a change.
pub(crate) fn item_key(run: RunNumber, change: ChangeNumber, item: u32) -> Key {
    let mut key = items_key(run, change);
    key.extend_from_slice(&item.to_be_bytes());
    key
}

/// Returns the change in the key of an item.
pub(crate) fn change_of_item(key: &[u8]) -> Option<ChangeNumber> {
    let mut key = Fields::new(key);
    key.u8()?;
    key.key_u64()?;
    key.key_u64().map(ChangeNumber)
}

/// The start of the keys of all lines of an item that have the undo as author.
pub(crate) fn lines_key(run: RunNumber, change: ChangeNumber, item: u32) -> Key {
    let mut key = key(b'A', &[run.0, change.0]);
    key.extend_from_slice(&item.to_be_bytes());
    key
}

/// `T`: finds a change.
pub(crate) fn change_key(change: ChangeNumber) -> Key {
    key(b'T', &[change.0])
}

/// `R`: finds a run.
pub(crate) fn run_key(run: RunNumber) -> Key {
    key(b'R', &[run.0])
}

/// The start of the keys of all reads of a run.
pub(crate) fn reads_key(run: RunNumber) -> Key {
    key(b'D', &[run.0])
}

/// `D`: a version that a run read.
pub(crate) fn read_key(read: &Read) -> Key {
    let mut key = key(b'D', &[read.run.0, read.object.0]);
    key.extend_from_slice(&read.version.0.to_be_bytes());
    key
}

// Values. A function that reads one returns `None` when the bytes are not correct.

/// Added to the kind of a removed object.
const REMOVED: u8 = 128;
/// The type of contents in which versions share equal blocks.
const EQUAL_BLOCKS: u8 = 0;
/// The place of contents that are in the version itself.
const INLINE: u8 = 255;

pub(crate) fn object_value(object: ObjectNumber) -> Value {
    object.0.to_le_bytes().to_vec()
}

pub(crate) fn object_from(value: &[u8]) -> Option<ObjectNumber> {
    Fields::new(value).u64().map(ObjectNumber)
}

impl Version {
    pub(crate) fn to_value(&self) -> Value {
        let mut value = Vec::new();
        put_u64(&mut value, self.run.0);
        put_u64(&mut value, self.change.0);
        put_u64(&mut value, self.folder.0);
        let kind = match self.kind {
            Kind::File => 1,
            Kind::Folder => 2,
            Kind::Setting => 3,
        };
        value.push(if self.removed { kind | REMOVED } else { kind });
        value.push(EQUAL_BLOCKS);
        put_text(&mut value, &self.name);
        match &self.contents {
            Contents::Inline(data) => {
                value.push(INLINE);
                value.extend_from_slice(data);
            }
            Contents::Blocks {
                levels,
                size,
                pointers,
            } => {
                value.push(*levels);
                put_u64(&mut value, *size);
                for pointer in pointers {
                    pointer.put(&mut value);
                }
            }
        }
        value
    }

    /// Reads a version. `key` is the key of its record.
    pub(crate) fn from_record(key: &[u8], value: &[u8]) -> Option<Self> {
        let mut key = Fields::new(key);
        key.u8()?;
        let object = ObjectNumber(key.key_u64()?);
        key.u8()?;
        let number = VersionNumber(key.key_u32()?);
        let mut fields = Fields::new(value);
        let run = RunNumber(fields.u64()?);
        let change = ChangeNumber(fields.u64()?);
        let folder = ObjectNumber(fields.u64()?);
        let kind = fields.u8()?;
        if fields.u8()? != EQUAL_BLOCKS {
            return None;
        }
        let name = get_text(&mut fields)?;
        let contents = match fields.u8()? {
            INLINE => Contents::Inline(fields.rest().to_vec()),
            levels => {
                let size = fields.u64()?;
                let mut pointers = Vec::new();
                while !fields.rest().is_empty() {
                    pointers.push(Pointer::get(&mut fields)?);
                }
                Contents::Blocks {
                    levels,
                    size,
                    pointers,
                }
            }
        };
        Some(Self {
            object,
            number,
            run,
            change,
            folder,
            name,
            kind: match kind & !REMOVED {
                1 => Kind::File,
                2 => Kind::Folder,
                3 => Kind::Setting,
                _ => return None,
            },
            removed: kind & REMOVED != 0,
            contents,
        })
    }
}

/// Writes a text with its size in front. It has 255 bytes or less.
fn put_text(to: &mut Vec<u8>, text: &str) {
    to.push(u8::try_from(text.len()).unwrap_or(0));
    to.extend_from_slice(text.as_bytes());
}

fn get_text(fields: &mut Fields<'_>) -> Option<String> {
    let size = fields.u8()?;
    text(fields.bytes(usize::from(size))?)
}

fn text(bytes: &[u8]) -> Option<String> {
    core::str::from_utf8(bytes).ok().map(String::from)
}

const TOO_OLD: u8 = 1;
const BY_HAND: u8 = 2;

impl Run {
    pub(crate) fn to_value(&self) -> Value {
        let mut value = Vec::new();
        let too_old = if self.too_old { TOO_OLD } else { 0 };
        let by_hand = if self.by_hand { BY_HAND } else { 0 };
        value.push(too_old | by_hand);
        value.push(match self.undo.map(|undo| undo.kind) {
            None => 0,
            Some(UndoKind::Newest) => 1,
            Some(UndoKind::Named) => 2,
            Some(UndoKind::Redo) => 3,
        });
        put_u64(&mut value, self.undo.map_or(0, |undo| undo.run.0));
        put_u64(&mut value, self.started_by.map_or(0, |run| run.0));
        put_u64(&mut value, self.start.0);
        put_u64(&mut value, self.stop.map_or(0, |stop| stop.0));
        put_u32(&mut value, self.result);
        put_u32(&mut value, self.file.length);
        put_u32(&mut value, self.file.checksum);
        put_text(&mut value, &self.program);
        value.extend_from_slice(self.command.as_bytes());
        value
    }

    pub(crate) fn from_value(number: RunNumber, value: &[u8]) -> Option<Self> {
        let mut fields = Fields::new(value);
        let marks = fields.u8()?;
        let kind = match fields.u8()? {
            0 => None,
            1 => Some(UndoKind::Newest),
            2 => Some(UndoKind::Named),
            3 => Some(UndoKind::Redo),
            _ => return None,
        };
        let undone = RunNumber(fields.u64()?);
        let started_by = fields.u64()?;
        Some(Self {
            number,
            too_old: marks & TOO_OLD != 0,
            by_hand: marks & BY_HAND != 0,
            undo: kind.map(|kind| Undo { kind, run: undone }),
            started_by: (started_by != 0).then_some(RunNumber(started_by)),
            start: Time(fields.u64()?),
            stop: fields.u64().map(|stop| (stop != 0).then_some(Time(stop)))?,
            result: fields.u32()?,
            file: ProgramFile {
                length: fields.u32()?,
                checksum: fields.u32()?,
            },
            program: get_text(&mut fields)?,
            command: text(fields.rest())?,
        })
    }
}

const ANSWERED_NAME: u8 = 1;
const ANSWERED_CONTENTS: u8 = 2;
const ANSWERED_LINES: u8 = 4;

impl ChangeItem {
    pub(crate) fn to_value(self) -> Value {
        let mut value = Vec::new();
        put_u64(&mut value, self.object.0);
        put_u32(&mut value, self.old.map_or(0, |old| old.0));
        put_u32(&mut value, self.new.0);
        let name = if self.answers.name { ANSWERED_NAME } else { 0 };
        let contents = if self.answers.contents {
            ANSWERED_CONTENTS
        } else {
            0
        };
        let lines = if self.answers.lines {
            ANSWERED_LINES
        } else {
            0
        };
        value.push(name | contents | lines);
        value
    }

    pub(crate) fn from_value(value: &[u8]) -> Option<Self> {
        let mut fields = Fields::new(value);
        let object = ObjectNumber(fields.u64()?);
        let old = fields.u32()?;
        let new = VersionNumber(fields.u32()?);
        let answers = fields.u8()?;
        Some(Self {
            object,
            old: (old != 0).then_some(VersionNumber(old)),
            new,
            answers: Answers {
                name: answers & ANSWERED_NAME != 0,
                contents: answers & ANSWERED_CONTENTS != 0,
                lines: answers & ANSWERED_LINES != 0,
            },
        })
    }
}

impl Lines {
    /// Reads the value of a record `A`: up to 128 groups of lines.
    pub(crate) fn from_value(value: &[u8]) -> Option<Vec<Self>> {
        let mut fields = Fields::new(value);
        let mut lines = Vec::new();
        while !fields.rest().is_empty() {
            lines.push(Self {
                first: fields.u32()?,
                count: fields.u32()?,
            });
        }
        Some(lines)
    }
}

/// The value of a record `T`.
pub(crate) fn change_value(run: RunNumber, time: Time, items: u32) -> Value {
    let mut value = Vec::new();
    put_u64(&mut value, run.0);
    put_u64(&mut value, time.0);
    put_u32(&mut value, items);
    value
}

/// Returns the run and the time of a change, and the number of its items.
pub(crate) fn change_from(value: &[u8]) -> Option<(RunNumber, Time, u32)> {
    let mut fields = Fields::new(value);
    Some((RunNumber(fields.u64()?), Time(fields.u64()?), fields.u32()?))
}

pub(crate) fn time_value(time: Time) -> Value {
    time.0.to_le_bytes().to_vec()
}

impl Read {
    /// Reads a record `D`.
    pub(crate) fn from_record(key: &[u8], value: &[u8]) -> Option<Self> {
        let mut key = Fields::new(key);
        key.u8()?;
        Some(Self {
            run: RunNumber(key.key_u64()?),
            object: ObjectNumber(key.key_u64()?),
            version: VersionNumber(key.key_u32()?),
            time: Time(Fields::new(value).u64()?),
        })
    }

    /// Reads a record `O`, 2.
    pub(crate) fn from_reader_record(key: &[u8], value: &[u8]) -> Option<Self> {
        let mut key = Fields::new(key);
        key.u8()?;
        let object = ObjectNumber(key.key_u64()?);
        key.u8()?;
        let version = VersionNumber(key.key_u32()?);
        Some(Self {
            run: RunNumber(key.key_u64()?),
            object,
            version,
            time: Time(Fields::new(value).u64()?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{ChangeItem, Run, RunNumber};

    /// The fields that only an undo writes.
    #[test]
    fn records_of_an_undo_stay_the_same() {
        for (marks, kind) in [(0, 1), (1, 2), (2, 3), (3, 0)] {
            let numbers = [if kind == 0 { 0 } else { 3 }, 5, 7, 11];
            let numbers = numbers.map(u64::to_le_bytes).concat();
            let start = [[marks, kind].as_slice(), &numbers, &[13; 12]].concat();
            let value = [start.as_slice(), b"\x04undoundo 3"].concat();
            assert_eq!(
                Run::from_value(RunNumber(9), &value).unwrap().to_value(),
                value
            );
        }
        for answers in 0..8 {
            let value = [[1; 16].as_slice(), &[answers]].concat();
            assert_eq!(ChangeItem::from_value(&value).unwrap().to_value(), value);
        }
    }
}
