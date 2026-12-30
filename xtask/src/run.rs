// SPDX-License-Identifier: GPL-3.0-or-later

//! The start of the system for a developer.

use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::process::Stdio;

use crate::image::Content;
use crate::machine::{self, Firmware};
use crate::{Result, disk, image, repository};

/// Builds the start image and starts it in QEMU. The log of the kernel goes to
/// the terminal. The function returns when QEMU stops.
///
/// The disk is `disk.img` in the folder of the repository. `cargo clean` does
/// not delete it there.
///
/// # Errors
///
/// Returns an error when the build fails, or when QEMU does not start or stops
/// with an error.
pub fn run(firmware: Firmware) -> Result<()> {
    let target = repository().join("target");
    fs::create_dir_all(&target)?;
    let start = target.join("start.img");
    image::build(&start, Content::System)?;
    let store = repository().join("disk.img");
    disk::prepare(&store)?;

    let display = machine::display()?;
    if display == "none" {
        println!("QEMU has no window here. The log comes to this terminal.");
    }
    println!("Press Ctrl+C to stop.");
    let mut qemu = machine::command(firmware, &start, &store)?
        .args(["-display", display, "-serial", "stdio"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot start QEMU: {error}"))?;
    if let Some(output) = qemu.stdout.take() {
        for line in BufReader::new(output).split(b'\n') {
            // Without a reader, for example after `| head`, the task ends.
            writeln!(io::stdout(), "{}", text(&line?))?;
        }
    }
    let status = qemu.wait()?;
    if !status.success() {
        return Err(format!("QEMU stopped with an error: {status}").into());
    }
    if display == "none" {
        // Nobody can close a window here, and Ctrl+C also ends this task.
        return Err("the machine stopped, because the kernel restarted it".into());
    }
    Ok(())
}

/// Returns the text of a line from the serial port.
///
/// The firmware writes codes that clear the terminal of the developer and
/// change its size. The result does not contain them.
#[must_use]
pub fn text(line: &[u8]) -> String {
    let line = String::from_utf8_lossy(line);
    let mut text = String::new();
    let mut characters = line.trim_end().chars();
    while let Some(character) = characters.next() {
        if character != '\u{1b}' {
            text.push(character);
        } else if characters.next() == Some('[') {
            // A letter or a sign such as `~` is the end of a code.
            let _ = characters.find(|character| matches!(character, '@'..='~'));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_of_the_kernel_stays_as_it_is() {
        let line = "[  0.007520] timer: an interrupt came after 1048 µs";
        assert_eq!(text(line.as_bytes()), line);
    }

    #[test]
    fn codes_of_the_firmware_go_away() {
        let line = b"\x1b[2J\x1b[001;001H\x1b[=3h\x1b[8;042;160tBdsDxe: starting\r";
        assert_eq!(text(line), "BdsDxe: starting");
    }

    #[test]
    fn code_without_an_end_goes_away() {
        assert_eq!(text(b"Quipu\x1b[00"), "Quipu");
        assert_eq!(text(b"Quipu\x1b"), "Quipu");
    }
}
