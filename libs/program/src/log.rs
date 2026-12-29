// SPDX-License-Identifier: MIT OR Apache-2.0

//! Lines for the log.

use core::fmt::{Arguments, Result, Write};
use core::sync::atomic::{AtomicU8, Ordering};

use messages::call::Index;

/// The largest line in bytes. The rest of a longer text goes away.
const SIZE: usize = 256;

/// The index of the log right, or 0.
static RIGHT: AtomicU8 = AtomicU8::new(0);

/// Selects the log right for the macro `line!` and for the text of a panic.
/// Without it, both write nothing.
pub fn use_log(right: Index) {
    RIGHT.store(right.number(), Ordering::Relaxed);
}

/// One line of text.
#[derive(Debug)]
pub struct Line {
    bytes: [u8; SIZE],
    size: usize,
}

impl Line {
    /// Makes a line with this text.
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

    /// Writes the line to the log.
    pub fn log(&self) {
        let text = self.bytes.get(..self.size).unwrap_or_default();
        let text = str::from_utf8(text).unwrap_or_default();
        if let Some(right) = Index::new(RIGHT.load(Ordering::Relaxed)) {
            // Without the right, there is no other place for the line.
            let _ = crate::log(right, text);
        }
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

/// Writes one line to the log, with the same rules as `format!`. The program
/// must select its log right before.
#[macro_export]
macro_rules! line {
    ($($part:tt)*) => {
        $crate::Line::new(::core::format_args!($($part)*)).log()
    };
}
