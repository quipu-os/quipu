// SPDX-License-Identifier: MIT OR Apache-2.0

//! One line of text without a heap.

use core::fmt::{Arguments, Result, Write};

/// The largest line in bytes. The rest of a longer text goes away.
const SIZE: usize = 256;

/// One line of text.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    bytes: [u8; SIZE],
    size: usize,
}

impl Line {
    /// Makes a line with this text. A line has 256 bytes, and the rest of a
    /// longer text goes away.
    #[must_use]
    pub fn new(text: Arguments) -> Self {
        let mut line = Self {
            bytes: [0; SIZE],
            size: 0,
        };
        // A text that is too long gives an error, and the line has its start.
        let _ = line.write_fmt(text);
        line
    }

    /// Returns the text.
    #[must_use]
    pub fn text(&self) -> &str {
        let text = self.bytes.get(..self.size).unwrap_or_default();
        str::from_utf8(text).unwrap_or_default()
    }
}

impl Write for Line {
    fn write_str(&mut self, text: &str) -> Result {
        for character in text.chars() {
            let end = self.size.saturating_add(character.len_utf8());
            let Some(place) = self.bytes.get_mut(self.size..end) else {
                return Err(core::fmt::Error);
            };
            character.encode_utf8(place);
            self.size = end;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::format;

    use super::Line;

    #[test]
    fn line_has_the_text() {
        assert_eq!(Line::new(format_args!("")).text(), "");
        let line = Line::new(format_args!("{} \u{e9}\u{1f600} {:#x}", 12, 255));
        assert_eq!(line.text(), "12 \u{e9}\u{1f600} 0xff");
    }

    #[test]
    fn long_text_loses_its_end_and_no_character_becomes_two_parts() {
        let start = "x".repeat(254);
        for (end, expected) in [
            ("ab", "ab"),
            ("abc", "ab"),
            ("a\u{e9}", "a"),
            ("\u{e9}b", "\u{e9}"),
        ] {
            let line = Line::new(format_args!("{start}{end}"));
            assert_eq!(line.text(), format!("{start}{expected}"));
        }
    }
}
