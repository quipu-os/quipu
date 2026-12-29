// SPDX-License-Identifier: GPL-3.0-or-later

//! Development tasks of the Quipu OS repository: the start image, the virtual
//! machine and the rule for external code.

pub mod deps;
pub mod disk;
pub mod image;
pub mod limine;
pub mod machine;
pub mod run;

use core::fmt::{self, Display, Formatter};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, io};

/// The result of a task.
pub type Result<T> = core::result::Result<T, Error>;

/// A task cannot do its work. The text says what the developer must correct.
#[derive(Debug)]
pub enum Error {
    /// The file from the internet is not the expected one. Without it, the task
    /// downloads the file again.
    WrongChecksum(PathBuf),
    /// Linux refused to read or write a file.
    File(io::Error),
    /// A program, a file or a rule of the repository is missing or wrong.
    Other(String),
}

impl core::error::Error for Error {}

impl Display for Error {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        match self {
            Self::WrongChecksum(file) => write!(
                formatter,
                "the checksum of {} is wrong. Remove this file to download it again.",
                file.display()
            ),
            Self::File(error) => error.fmt(formatter),
            Self::Other(text) => formatter.write_str(text),
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::File(error)
    }
}

impl From<String> for Error {
    fn from(text: String) -> Self {
        Self::Other(text)
    }
}

impl From<&str> for Error {
    fn from(text: &str) -> Self {
        Self::Other(text.to_owned())
    }
}

/// Returns the folder of the repository.
///
/// Cargo gives the folder at each start. The folder of the build can be wrong,
/// because the repository can move, and cargo does not build again then.
#[must_use]
pub fn repository() -> PathBuf {
    let xtask = env::var_os("CARGO_MANIFEST_DIR");
    let xtask = xtask.unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into());
    let xtask = Path::new(&xtask);
    xtask.parent().unwrap_or(xtask).to_path_buf()
}

/// Returns the command for the cargo that started this task.
#[must_use]
pub fn cargo() -> Command {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.current_dir(repository());
    cargo
}

/// Runs a command to its end, and returns what it wrote.
///
/// # Errors
///
/// Returns an error when the command does not start, or when it fails.
pub fn output(command: &mut Command) -> Result<String> {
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
