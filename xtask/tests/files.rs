// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the files that a task gets or makes.

#![expect(clippy::unwrap_used, reason = "a test stops at the first wrong result")]

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use xtask::{Error, disk, limine};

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

    let result = limine::files(&folder);

    assert!(matches!(result, Err(Error::WrongChecksum(_))), "{result:?}");
    assert!(!folder.join("files").exists());
}

#[test]
fn task_uses_the_repository_that_cargo_gives() {
    let repository = folder("moved");
    fs::create_dir_all(repository.join("docs")).unwrap();
    fs::write(repository.join("docs/dependencies.md"), "").unwrap();
    let source = "source = \"registry\"";
    let lock = format!("[[package]]\nname = \"only-here\"\nversion = \"1.0.0\"\n{source}\n");
    fs::write(repository.join("Cargo.lock"), lock).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("deps")
        .env("CARGO_MANIFEST_DIR", repository.join("xtask"))
        .output()
        .unwrap();

    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("only-here"), "{error}");
}

#[test]
fn name_that_selects_no_test_is_an_error() {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["test", "no-such-test"])
        .output()
        .unwrap();

    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(error.contains("no-such-test"), "{error}");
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
fn disk_with_a_partition_table_is_refused() {
    let disk = folder("partitions").join("disk.img");
    // The first and the second place of the table (GPT).
    for place in [512, 1024 * 1024 - 512] {
        let mut content = vec![0; 1024 * 1024];
        content[place..place + 8].copy_from_slice(b"EFI PART");
        fs::write(&disk, &content).unwrap();

        let error = disk::prepare(&disk).unwrap_err().to_string();

        assert!(error.contains("partition table"), "{error}");
        assert!(fs::read(&disk).unwrap() == content);
    }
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
