// SPDX-License-Identifier: GPL-3.0-or-later

//! The rules for names.

use crate::error::{Error, Result};

const LONGEST_NAME: usize = 255;

/// Checks the name of a file or a folder.
pub(crate) fn check_name(name: &str) -> Result<()> {
    let is_bad = |c: char| matches!(c, '/' | '*' | '"') || c.is_control();
    let is_place = matches!(name, "" | "." | "..");
    if is_place || name.len() > LONGEST_NAME || name.contains(is_bad) {
        return Err(Error::BadName);
    }
    Ok(())
}

/// Checks the name of a program: small letters and digits, and the first one is a
/// letter.
pub(crate) fn check_program(name: &str) -> Result<()> {
    let is_good = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    let is_letter = |c: char| c.is_ascii_lowercase();
    if name.len() > LONGEST_NAME || !name.starts_with(is_letter) || !name.chars().all(is_good) {
        return Err(Error::BadName);
    }
    Ok(())
}

/// Checks the key of a setting: the name of a program, `/` and a name.
pub(crate) fn check_key(key: &str) -> Result<()> {
    let (program, name) = key.split_once('/').ok_or(Error::BadName)?;
    check_program(program)?;
    check_name(name)?;
    if key.len() > LONGEST_NAME {
        return Err(Error::BadName);
    }
    Ok(())
}

/// Returns true for text: UTF-8 without a zero byte.
pub(crate) fn is_text(value: &[u8]) -> bool {
    core::str::from_utf8(value).is_ok() && !value.contains(&0)
}
