// SPDX-License-Identifier: GPL-3.0-or-later

//! A program that adds the numbers of each message, and answers with the sum.
//!
//! Its accesses are: 1 the port for the messages, 2 the log right.

#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(target_os = "none")]
mod adder {
    use program::messages::call::{CallError, Index, Message};
    use program::{line, receive, use_log};

    program::start!(main);

    const PORT: Index = Index::FIRST;
    const LOG: Index = Index::FIRST.after(1);

    fn main(_: u64) -> u32 {
        use_log(LOG);
        let Err(error) = run();
        line!("the adder stops: {error}");
        1
    }

    fn run() -> Result<core::convert::Infallible, CallError> {
        let mut answer = None;
        loop {
            let (message, received) = receive(PORT, answer)?;
            let [first, second, ..] = message.numbers;
            let sum = first.wrapping_add(second);
            line!("{first} + {second} = {sum}");
            let message = Message::new([sum, 0, 0, 0]);
            // A notice has no access to answer it.
            answer = received.answer.map(|access| (access, message));
        }
    }
}

#[cfg(not(target_os = "none"))]
fn main() {
    println!("This program runs only in Quipu OS. Use: cargo xtask run");
}
