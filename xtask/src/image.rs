// SPDX-License-Identifier: GPL-3.0-or-later

//! The start image: the file with the bootloader and the kernel.

use std::env;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::{Result, limine, output, repository};

const IMAGE_SIZE: u64 = 48 << 20;
const PARTITION_START: &str = "1M";
const PARTITION_SECTORS: &str = "96256";

/// Builds the kernel and writes the start image to `image`.
///
/// With a `test`, the image contains the test kernel, which does this one test
/// after its start. `kernel/src/machine/tests.rs` has the names of the tests.
///
/// # Errors
///
/// Returns an error when a build step fails, or when the checksum of Limine is
/// wrong.
pub fn build(image: &Path, test: Option<&str>) -> Result<()> {
    let target = repository().join("target");
    fs::create_dir_all(&target)?;
    // Two builds use the same files in `target`, also when they are in two
    // processes. The second one waits here until the first one ends.
    let one_build = File::create(target.join("start-image.lock"))?;
    one_build.lock()?;

    let limine = limine::files(&target.join("limine"))?;
    let kernel = build_kernel(test.is_some())?;

    let files = image.with_extension("files");
    fs::create_dir_all(&files)?;
    let configuration = files.join("limine.conf");
    let command_line = test.map_or(String::new(), |test| format!("test={test}"));
    // Old data in the memory shows an error that zeros would hide.
    let old_data = if test.is_some() { "yes" } else { "no" };
    fs::write(
        &configuration,
        format!(
            "timeout: 0
quiet: yes
randomise_memory: {old_data}

/Quipu OS
    protocol: limine
    path: boot():/kernel
    cmdline: {command_line}
"
        ),
    )?;

    // A different QEMU can use the old image, so that file does not change.
    let result = image;
    let image = &files.join("start.img");
    File::create(image)?.set_len(IMAGE_SIZE)?;
    make_partition(image)?;
    let mut partition = image.as_os_str().to_owned();
    partition.push(format!("@@{PARTITION_START}"));
    let mtools = |name: &str| {
        let mut command = Command::new(name);
        command
            .env("MTOOLS_SKIP_CHECK", "1")
            .arg("-i")
            .arg(&partition);
        command
    };
    output(mtools("mformat").args(["-F", "-T", PARTITION_SECTORS, "-h", "255", "-s", "63", "::"]))?;
    output(mtools("mmd").args(["::/EFI", "::/EFI/BOOT"]))?;
    output(
        mtools("mcopy")
            .arg(limine.join("BOOTX64.EFI"))
            .arg("::/EFI/BOOT/"),
    )?;
    output(
        mtools("mcopy")
            .arg(limine.join("limine-bios.sys"))
            .args([&configuration, &kernel])
            .arg("::/"),
    )?;
    output(
        Command::new(limine.join("limine"))
            .args(["bios-install", "--quiet"])
            .arg(image),
    )?;
    fs::rename(image, result)?;
    fs::remove_dir_all(files)?;
    Ok(())
}

fn build_kernel(test: bool) -> Result<PathBuf> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let target = repository().join("target");
    output(
        Command::new(cargo)
            .current_dir(repository())
            .args([
                "build",
                "--quiet",
                "--locked",
                "--release",
                "--package",
                "kernel",
            ])
            .args(["--target", "x86_64-unknown-none", "--target-dir"])
            .arg(&target)
            .args(test.then_some("--features=tests")),
    )?;
    Ok(target.join("x86_64-unknown-none/release/kernel"))
}

fn make_partition(image: &Path) -> Result<()> {
    let mut sfdisk = Command::new("sfdisk")
        .args(["--quiet", "--label", "dos"])
        .arg(image)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot start sfdisk: {error}"))?;
    if let Some(mut input) = sfdisk.stdin.take() {
        input.write_all(b"2048,,0xef,*\n")?;
    }
    if !sfdisk.wait()?.success() {
        return Err("sfdisk cannot make the partition of the start image".into());
    }
    Ok(())
}
