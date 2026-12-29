// SPDX-License-Identifier: GPL-3.0-or-later

//! Development tasks of the Quipu OS repository.
//!
//! Start a task with `cargo xtask <task>`.

mod deps;

use core::error::Error;
use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage: cargo xtask <task>

tasks:
  deps    check that each external crate has a reason in docs/dependencies.md";

fn main() -> ExitCode {
    let result = match env::args().nth(1).as_deref() {
        Some("deps") => check_deps(),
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

fn check_deps() -> Result<(), Box<dyn Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let lock = fs::read_to_string(root.join("Cargo.lock"))?;
    let document = fs::read_to_string(root.join("docs/dependencies.md"))?;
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
