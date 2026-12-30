// SPDX-License-Identifier: MIT OR Apache-2.0

//! Lines for the log.

use core::sync::atomic::{AtomicU8, Ordering};

use messages::call::Index;

use crate::Line;

/// The index of the log right, or 0.
static RIGHT: AtomicU8 = AtomicU8::new(0);

/// Selects the log right for the macro `line!` and for the text of a panic.
/// Without it, both write nothing.
pub fn use_log(right: Index) {
    RIGHT.store(right.number(), Ordering::Relaxed);
}

impl Line {
    /// Writes the line to the log.
    pub fn log(&self) {
        if let Some(right) = Index::new(RIGHT.load(Ordering::Relaxed)) {
            // Without the right, there is no other place for the line.
            let _ = crate::log(right, self.text());
        }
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
