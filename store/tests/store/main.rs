// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests that use the store in the same way as its user, with a simulated disk.

#![expect(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::indexing_slicing,
    clippy::string_slice,
    clippy::unwrap_used,
    reason = "a panic in a test, also in its shared parts, is a failed test"
)]

extern crate alloc;

mod format;
mod histories;
mod images;
mod objects;
mod open;
mod record;
mod rules;
mod support;
mod tool;
