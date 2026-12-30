// SPDX-License-Identifier: GPL-3.0-or-later

//! The start image: the file with the bootloader, the kernel and the first
//! programs.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::{Result, cargo, limine, output, repository};

const IMAGE_SIZE: u64 = 48 << 20;
const PARTITION_START: &str = "1M";
const PARTITION_SECTORS: &str = "96256";

/// What a start image contains.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content<'name> {
    /// The system for a user: the kernel, the launcher and the programs.
    System,
    /// The system for a user, but the disk driver has an error.
    BrokenDriver,
    /// The test kernel without a program. It does the test with this name.
    /// `kernel/src/machine/tests.rs` has the names.
    KernelTest(&'name str),
    /// The normal kernel with a different launcher, which does the test with
    /// this name. `kernel/tests/src/bin/test-launcher/main.rs` has the names.
    ProgramTest(&'name str),
}

impl<'name> Content<'name> {
    /// Returns the packages with the programs, and each program: its name in
    /// the build, and its name in the start image.
    const fn programs(self) -> (&'static [&'static str], &'static [[&'static str; 2]]) {
        match self {
            Self::System => (
                &["launcher", "drivers", "programs"],
                &[
                    ["launcher", "launcher"],
                    ["disk-driver", "disk-driver"],
                    ["adder", "adder"],
                    ["asker", "asker"],
                ],
            ),
            Self::BrokenDriver => (
                &["launcher", "kernel-tests", "programs"],
                &[
                    ["launcher", "launcher"],
                    ["broken-driver", "disk-driver"],
                    ["adder", "adder"],
                    ["asker", "asker"],
                ],
            ),
            Self::KernelTest(_) => (&[], &[]),
            Self::ProgramTest(_) => (
                &["kernel-tests", "drivers"],
                &[
                    ["test-launcher", "launcher"],
                    ["test-program", "test-program"],
                    ["disk-driver", "disk-driver"],
                ],
            ),
        }
    }

    const fn test(self) -> Option<&'name str> {
        match self {
            Self::System | Self::BrokenDriver => None,
            Self::KernelTest(test) | Self::ProgramTest(test) => Some(test),
        }
    }
}

/// Builds the kernel and the programs, and writes the start image to `image`.
///
/// # Errors
///
/// Returns an error when a build step fails, or when the checksum of Limine is
/// wrong.
pub fn build(image: &Path, content: Content) -> Result<()> {
    let target = repository().join("target");
    fs::create_dir_all(&target)?;
    // Two builds use the same files in `target`, also when they are in two
    // processes. The second one waits here until the first one ends.
    let one_build = File::create(target.join("start-image.lock"))?;
    one_build.lock()?;

    let limine = limine::files(&target.join("limine"))?;
    let files = image.with_extension("files");
    fs::create_dir_all(&files)?;
    let mut copied = Vec::new();

    let features: &[&str] = match content {
        Content::KernelTest(_) => &["tests"],
        Content::System | Content::BrokenDriver | Content::ProgramTest(_) => &[],
    };
    let programs = build_for_quipu(&["kernel"], features)?;
    copied.push(files.join("kernel"));
    fs::copy(programs.join("kernel"), files.join("kernel"))?;
    let (packages, names) = content.programs();
    if !packages.is_empty() {
        build_for_quipu(packages, &[])?;
    }
    let mut modules = String::new();
    for [name, name_in_image] in names {
        let file = files.join(name_in_image);
        fs::copy(programs.join(name), &file)?;
        copied.push(file);
        modules = format!("{modules}    module_path: boot():/{name_in_image}\n");
    }

    let configuration = files.join("limine.conf");
    let command_line = content
        .test()
        .map_or(String::new(), |test| format!("test={test}"));
    // Old data in the memory shows an error that zeros would hide.
    let old_data = if content.test().is_some() {
        "yes"
    } else {
        "no"
    };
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
{modules}"
        ),
    )?;
    copied.push(configuration);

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
            .args(&copied)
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

/// Builds packages for the target of Quipu, and returns the folder with the
/// programs.
fn build_for_quipu(packages: &[&str], features: &[&str]) -> Result<PathBuf> {
    let target = repository().join("target");
    let mut build = cargo();
    build.args(["build", "--quiet", "--locked", "--release"]);
    for package in packages {
        build.args(["--package", package]);
    }
    for feature in features {
        build.args(["--features", feature]);
    }
    output(
        build
            .args(["--target", "x86_64-unknown-none", "--target-dir"])
            .arg(&target),
    )?;
    Ok(target.join("x86_64-unknown-none/release"))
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
