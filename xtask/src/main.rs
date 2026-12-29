// SPDX-License-Identifier: GPL-3.0-or-later

//! Development tasks of the Quipu OS repository.
//!
//! Start a task with `cargo xtask <task>`.

use std::env;
use std::fs;
use std::process::{Command, ExitCode};

use xtask::machine::Firmware;
use xtask::{Result, deps, repository, run};

const USAGE: &str = "usage: cargo xtask <task>

tasks:
  run [--bios]   build the start image and start it in QEMU, with UEFI or with
                 BIOS. The disk is the file disk.img.
  test [NAME]    start the system in QEMU and check it, or only the tests with
                 NAME in their name
  deps           check that each external crate has a reason in
                 docs/dependencies.md";

fn main() -> ExitCode {
    let words: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let result = match words.as_slice() {
        ["run"] => run::run(Firmware::Uefi),
        ["run", "--bios"] => run::run(Firmware::Bios),
        ["test"] => test(None),
        ["test", name] => test(Some(name)),
        ["deps"] => check_deps(),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn test(name: Option<&str>) -> Result<()> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .current_dir(repository())
        .args(["test", "--locked", "--package", "xtask", "--test", "system"])
        .args(["--", "--ignored"])
        .args(name)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err("a test of the system failed".into())
    }
}

fn check_deps() -> Result<()> {
    let lock = fs::read_to_string(repository().join("Cargo.lock"))?;
    let document = fs::read_to_string(repository().join("docs/dependencies.md"))?;
    let missing = deps::without_reason(&lock, &document);
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "no reason in docs/dependencies.md for: {}",
        missing.join(", ")
    )
    .into())
}
