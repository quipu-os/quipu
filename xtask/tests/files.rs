// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the files that a task gets or makes.

#![expect(clippy::unwrap_used, reason = "a test stops at the first wrong result")]

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use xtask::{disk, limine};

const GIB: u64 = 1 << 30;

/// Makes an empty folder for one test.
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn archive_of_limine_with_a_wrong_checksum_is_refused() {
    let folder = folder("wrong-checksum");
    fs::write(folder.join("limine-12.12.0.tar.xz"), "a different file").unwrap();

    let error = limine::files(&folder).unwrap_err().to_string();

    assert!(error.contains("checksum"), "{error}");
    assert!(!folder.join("files").exists());
}

#[test]
fn new_disk_has_1_gib_of_zeros_and_uses_no_space() {
    let disk = folder("new-disk").join("disk.img");

    disk::prepare(&disk).unwrap();

    let metadata = fs::metadata(&disk).unwrap();
    assert_eq!(metadata.len(), GIB);
    // A file without blocks reads as zeros, and uses no space on the computer.
    assert_eq!(metadata.blocks(), 0);
}

#[test]
fn disk_that_exists_does_not_change() {
    let disk = folder("old-disk").join("disk.img");
    fs::write(&disk, "my files").unwrap();

    disk::prepare(&disk).unwrap();

    // The size comes first, because a wrong file can be too large to read.
    assert_eq!(fs::metadata(&disk).unwrap().len(), 8);
    assert_eq!(fs::read(&disk).unwrap(), b"my files");
}
