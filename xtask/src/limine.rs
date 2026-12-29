// SPDX-License-Identifier: GPL-3.0-or-later

//! The bootloader Limine. The build uses one fixed release.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{Result, output};

/// The release of Limine that the start image contains.
pub const VERSION: &str = "12.12.0";

const SHA256: &str = "112c67884dcd7c9d3c2305fa039776915ac1bd7d3eb971cb3e744ebb9218ad30";

/// Returns the folder with the files of Limine, and downloads them if `folder`
/// does not have them.
///
/// Each call checks the archive and unpacks it again. Thus a file that changed
/// after the download cannot get into the start image.
///
/// # Errors
///
/// Returns an error when the download fails, or when the checksum of the
/// archive is wrong.
pub fn files(folder: &Path) -> Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let archive = folder.join(format!("limine-{VERSION}.tar.xz"));
    if !archive.exists() {
        download(&archive)?;
    }
    check(&archive)?;
    let files = folder.join("files");
    if files.exists() {
        fs::remove_dir_all(&files)?;
    }
    fs::create_dir(&files)?;
    output(
        Command::new("tar")
            .args(["--extract", "--strip-components=1", "--file"])
            .arg(&archive)
            .arg("--directory")
            .arg(&files),
    )?;
    // The archive has the tool that writes the BIOS part only as C code. Rust
    // needs a C compiler too, for its linker, so there is one.
    output(
        Command::new("cc")
            .arg(files.join("limine.c"))
            .arg("-o")
            .arg(files.join("limine")),
    )?;
    Ok(files)
}

fn check(archive: &Path) -> Result<()> {
    let sum = output(Command::new("sha256sum").arg("--binary").arg(archive))?;
    if sum.split_whitespace().next() == Some(SHA256) {
        return Ok(());
    }
    Err(format!(
        "the checksum of {} is wrong. Remove this file to download it again.",
        archive.display()
    )
    .into())
}

fn download(archive: &Path) -> Result<()> {
    let address = format!(
        "https://github.com/Limine-Bootloader/Limine/releases/download/v{VERSION}/limine-binary.tar.xz"
    );
    let part = archive.with_extension("part");
    output(
        Command::new("curl")
            .args(["--fail", "--location", "--silent", "--show-error"])
            .args(["--proto", "=https", "--output"])
            .arg(&part)
            .arg(address),
    )?;
    fs::rename(part, archive)?;
    Ok(())
}
