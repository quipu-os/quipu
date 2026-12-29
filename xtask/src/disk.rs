// SPDX-License-Identifier: GPL-3.0-or-later

//! The virtual disk with the store.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::FileExt;
use std::path::Path;

use crate::Result;

/// The size of a new disk: 1 GiB.
const SIZE: u64 = 1 << 30;

/// Makes the virtual disk when there is none. A disk that exists does not
/// change, because it has the files of the user.
///
/// # Errors
///
/// Returns an error when the file cannot be made or read, or when it has a
/// partition table.
pub fn prepare(disk: &Path) -> Result<()> {
    let new = OpenOptions::new().write(true).create_new(true).open(disk);
    let file = match new {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => return check(disk),
        Err(error) => return Err(format!("cannot make {}: {error}", disk.display()).into()),
    };
    if let Err(error) = file.set_len(SIZE) {
        // A disk with a wrong size would stay for all later starts.
        fs::remove_file(disk)?;
        return Err(format!("cannot make {}: {error}", disk.display()).into());
    }
    Ok(())
}

/// Refuses a disk with a partition table (GPT). UEFI corrects a damaged table,
/// and would then write to the disk before the kernel starts.
fn check(disk: &Path) -> Result<()> {
    let error = |error: io::Error| format!("cannot read {}: {error}", disk.display());
    let file = File::open(disk).map_err(error)?;
    let end = file.metadata()?.len();
    // The table is in the second sector, and again in the last one.
    for place in [512, end.saturating_sub(512)] {
        let mut start = [0; 8];
        // The rest stays zero when the disk ends before it.
        let _ = file.read_at(&mut start, place).map_err(error)?;
        if start == *b"EFI PART" {
            return Err(format!(
                "{} has a partition table, so it is not a disk of Quipu",
                disk.display()
            )
            .into());
        }
    }
    Ok(())
}
