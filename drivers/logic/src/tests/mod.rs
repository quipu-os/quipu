// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::arithmetic_side_effects,
    reason = "the numbers in the tests are small, and an overflow stops the test"
)]

mod machine;
mod messages;
mod start;
