// SPDX-License-Identifier: GPL-3.0-or-later

//! The store of Quipu OS.
//!
//! The store keeps files, folders and settings as objects. Each change makes a
//! new version, and the record says which run made it. All data is on one disk,
//! in the format of the specification (`docs/specs/milestone-1.md`, section
//! "Disk format").
//!
//! The library does not know messages or devices. It uses the disk through the
//! trait [`Disk`], so it also works on Linux with a simulated disk.
//!
//! ```
//! # use quipu_store::{Disk, DiskError, BLOCK_SIZE};
//! # struct Memory(Vec<u8>);
//! # impl Disk for Memory {
//! #     fn blocks(&self) -> u64 { (self.0.len() / BLOCK_SIZE) as u64 }
//! #     fn read(&mut self, first: u64, data: &mut [u8]) -> Result<(), DiskError> {
//! #         let start = first as usize * BLOCK_SIZE;
//! #         data.copy_from_slice(&self.0[start..start + data.len()]);
//! #         Ok(())
//! #     }
//! #     fn write(&mut self, first: u64, data: &[u8]) -> Result<(), DiskError> {
//! #         let start = first as usize * BLOCK_SIZE;
//! #         self.0[start..start + data.len()].copy_from_slice(data);
//! #         Ok(())
//! #     }
//! #     fn flush(&mut self) -> Result<(), DiskError> { Ok(()) }
//! # }
//! # let disk = Memory(vec![0; 1024 * BLOCK_SIZE]);
//! use quipu_store::{Item, NewRun, ObjectNumber, Store, Time};
//!
//! let mut store = Store::open(disk)?;
//! let run = store.start_run(&NewRun::new("edit", "edit notes.txt"), Time(1000))?;
//! let change = store.change(run, Time(2000), &[Item::NewFile {
//!     folder: ObjectNumber::HOME,
//!     name: "notes.txt",
//!     contents: b"week plan\n",
//! }])?;
//! store.end_run(run, Time(3000), 0)?;
//!
//! assert_eq!(change.items[0].object, ObjectNumber(4));
//! assert_eq!(store.find(ObjectNumber::HOME, "notes.txt")?, Some(ObjectNumber(4)));
//! # Ok::<(), quipu_store::Error>(())
//! ```

#![no_std]

extern crate alloc;

mod blocks;
mod bytes;
mod change;
mod checksum;
mod contents;
mod counters;
mod disk;
mod draft;
mod error;
mod header;
mod names;
mod record;
mod store;
mod tree;

pub use change::Item;
pub use disk::{BLOCK_SIZE, Disk, DiskError};
pub use error::{Error, Result};
pub use header::Sizes;
pub use record::{
    Answers, Change, ChangeItem, ChangeNumber, Kind, Lines, NewRun, ObjectNumber, ProgramFile,
    Read, Run, RunNumber, Time, Undo, UndoKind, Version, VersionNumber,
};
pub use store::{Entry, Store};
