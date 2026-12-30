// SPDX-License-Identifier: GPL-3.0-or-later

//! A program that asks a different one to add numbers, and checks the answers.
//!
//! Its access 1 is the connection to the adder. It cannot write to the log. Its
//! result is the number of wrong answers.

#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(target_os = "none")]
mod asker {
    use program::messages::call::{Index, Message};
    use program::send;

    program::start!(main);

    const ADDER: Index = Index::FIRST;

    /// Two numbers and their sum.
    const TASKS: [[u64; 3]; 3] = [[2, 3, 5], [20, 22, 42], [999, 1, 1000]];

    fn main(_: u64) -> u32 {
        let mut wrong = 0_u32;
        for [first, second, sum] in TASKS {
            let answer = send(ADDER, Message::new([first, second, 0, 0]));
            if answer != Ok(Message::new([sum, 0, 0, 0])) {
                wrong = wrong.saturating_add(1);
            }
        }
        wrong
    }
}

#[cfg(not(target_os = "none"))]
fn main() {
    println!("This program runs only in Quipu OS. Use: cargo xtask run");
}
