// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests that use the store in the same way as its user, with a simulated disk.

#![expect(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::string_slice,
    clippy::unwrap_used,
    reason = "a panic in a test is a failed test, and the numbers in a test are small"
)]

extern crate alloc;

mod damage;
mod forged;
mod format;
mod histories;
mod images;
mod objects;
mod open;
mod power;
mod record;
mod rules;
mod support;
mod tool;
