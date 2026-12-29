// SPDX-License-Identifier: GPL-3.0-or-later

//! The virtual disk with the store.

use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::path::Path;

use crate::Result;

/// The size of a new disk: 1 GiB.
const SIZE: u64 = 1 << 30;

/// Makes the virtual disk when there is none. A disk that exists does not
/// change, because it has the files of the user.
///
/// # Errors
///
/// Returns an error when the file cannot be made.
pub fn prepare(disk: &Path) -> Result<()> {
    let new = OpenOptions::new().write(true).create_new(true).open(disk);
    let file = match new {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => return Ok(()),
        Err(error) => return Err(format!("cannot make {}: {error}", disk.display()).into()),
    };
    if let Err(error) = file.set_len(SIZE) {
        // A disk with a wrong size would stay for all later starts.
        fs::remove_file(disk)?;
        return Err(format!("cannot make {}: {error}", disk.display()).into());
    }
    Ok(())
}
