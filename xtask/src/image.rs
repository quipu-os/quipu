// SPDX-License-Identifier: GPL-3.0-or-later

//! The start image: the file with the bootloader and the kernel.

use std::env;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};

use crate::{Result, limine, output, repository};

/// Two builds at the same time would write to the same files in `target`.
static BUILD: Mutex<()> = Mutex::new(());

const IMAGE_SIZE: u64 = 48 << 20;
const PARTITION_START: &str = "1M";
const PARTITION_SECTORS: &str = "96256";

/// Builds the kernel and writes the start image to `image`.
///
/// # Errors
///
/// Returns an error when a build step fails, or when the checksum of Limine is
/// wrong.
pub fn build(image: &Path) -> Result<()> {
    let _one_build = BUILD.lock().unwrap_or_else(PoisonError::into_inner);
    let limine = limine::files(&repository().join("target/limine"))?;
    let kernel = build_kernel()?;

    let files = image.with_extension("files");
    fs::create_dir_all(&files)?;
    let configuration = files.join("limine.conf");
    fs::write(
        &configuration,
        "timeout: 0\nquiet: yes\n\n/Quipu OS\n    protocol: limine\n    path: boot():/kernel\n",
    )?;

    let _ = fs::remove_file(image);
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
    fs::remove_dir_all(files)?;
    Ok(())
}

fn build_kernel() -> Result<std::path::PathBuf> {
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
            .arg(&target),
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
