// SPDX-License-Identifier: GPL-3.0-or-later

//! The launcher of a start image for a test. It does the test that is on the
//! command line of the kernel, and writes the result to the log.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![cfg_attr(
    target_os = "none",
    expect(
        unsafe_code,
        clippy::unwrap_used,
        clippy::panic,
        clippy::arithmetic_side_effects,
        reason = "a test stops when something is wrong"
    )
)]

#[cfg(target_os = "none")]
mod devices;
#[cfg(target_os = "none")]
mod disk;
#[cfg(target_os = "none")]
mod memory;
#[cfg(target_os = "none")]
mod messages;
#[cfg(target_os = "none")]
mod programs;
#[cfg(target_os = "none")]
mod tools;

#[cfg(target_os = "none")]
program::start!(run);

#[cfg(target_os = "none")]
fn run(_: u64) -> u32 {
    use program::line;

    program::use_log(program::messages::start::LOG_RIGHT);
    let name = tools::info().command_line().trim_start_matches("test=");
    let test = match name {
        "device" => devices::device_and_interrupt,
        "disk-and-programs" => disk::other_programs,
        "disk-errors" => disk::errors,
        "disk-full-memory" => disk::full_memory,
        "disk-random" => disk::random,
        "disk-read" => disk::read,
        "disk-stopped" => disk::stopped_driver,
        "disk-write" => disk::write,
        "disk-wrong-messages" => disk::wrong_messages,
        "faults" => programs::faults,
        "limit" => memory::limit,
        "long-calls" => programs::long_calls,
        "loop" => programs::endless_loops,
        "mark" => messages::mark,
        "messages" => messages::messages,
        "message-time" => messages::message_time,
        "no-access" => programs::no_access,
        "notices" => messages::notices,
        "programs" => programs::life_of_a_program,
        "registers" => programs::registers,
        "shared" => memory::shared,
        "starts" => programs::ten_thousand_starts,
        "time" => messages::time_and_timer,
        _ => panic!("there is no test with the name {name:?}"),
    };
    test();
    line!("TEST PASSED");
    0
}

#[cfg(not(target_os = "none"))]
fn main() {
    println!("This program runs only in Quipu OS. Use: cargo xtask test");
}
