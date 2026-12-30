// SPDX-License-Identifier: GPL-3.0-or-later

//! The text of programs in the log.

use core::fmt::{Display, Formatter, Result, Write};

/// The text of a program in one line. The text cannot make a line that looks
/// like a line of the kernel, and it cannot control the terminal.
#[derive(Clone, Copy, Debug)]
pub struct OneLine<'text>(pub &'text str);

impl Display for OneLine<'_> {
    fn fmt(&self, formatter: &mut Formatter) -> Result {
        for character in self.0.chars() {
            formatter.write_char(if character.is_control() {
                char::REPLACEMENT_CHARACTER
            } else {
                character
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::string::ToString;

    use super::OneLine;

    #[test]
    fn text_cannot_start_a_line_or_control_the_terminal() {
        let text = "a\n[  0.1] b\r\u{1b}[2J\u{9b}2J\0 \u{e9}\u{1f600}";
        let line = OneLine(text).to_string();
        assert_eq!(
            line,
            "a\u{fffd}[  0.1] b\u{fffd}\u{fffd}[2J\u{fffd}2J\u{fffd} \u{e9}\u{1f600}"
        );
    }
}
