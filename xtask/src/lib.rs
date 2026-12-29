// SPDX-License-Identifier: GPL-3.0-or-later

//! Development tasks of the Quipu OS repository: the start image, the virtual
//! machine and the rule for external code.

pub mod deps;
pub mod disk;
pub mod image;
pub mod limine;
pub mod machine;
pub mod run;

use core::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The result of a task. The error says what the developer must correct.
pub type Result<T> = core::result::Result<T, Box<dyn Error + Send + Sync>>;

/// Returns the folder of the repository.
#[must_use]
pub fn repository() -> PathBuf {
    let xtask = Path::new(env!("CARGO_MANIFEST_DIR"));
    xtask.parent().unwrap_or(xtask).to_path_buf()
}

/// Runs a command to its end, and returns what it wrote.
fn output(command: &mut Command) -> Result<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("cannot start {name}: {error}"))?;
    if !output.status.success() {
        return Err(format!("{name} failed: {}", output.status).into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
