// SPDX-License-Identifier: GPL-3.0-or-later

//! The code for Quipu OS.

#![expect(
    unsafe_code,
    reason = "the launcher reads the memory that the kernel gives to it"
)]

use core::ptr;

use program::messages::Stopped;
use program::messages::call::{CallError, FIRST_LIMIT, Index, Level, PAGE_SIZE, Rights, Use};
use program::messages::start::{INFO, INFO_SIZE, Info, LOG_RIGHT, START_RIGHT};
use program::{
    NewProgram, access_copy, connection_new, line, memory_map, port_new, program_give, program_new,
    program_start, receive, use_log,
};

program::start!(main);

/// The address at which the launcher reads the list of files. The program file
/// is far below it.
const INFO_ADDRESS: usize = 0x1000_0000;

/// The marks of the notices when a program stopped.
const ADDER: u64 = 1;
const ASKER: u64 = 2;

fn main(_: u64) -> u32 {
    use_log(LOG_RIGHT);
    match run() {
        Ok(()) => 0,
        Err(error) => {
            line!("the launcher stops: {error}");
            1
        }
    }
}

/// Starts the two programs, and then writes each stop to the log.
fn run() -> Result<(), CallError> {
    let info = info()?;
    let stops = port_new()?;

    // The adder gets the port for its messages and the right to write to the
    // log. The asker gets only the connection to the adder.
    let port = port_new()?;
    let connection = connection_new(port, 1)?;
    let log = access_copy(LOG_RIGHT, Rights::ALL)?;
    start(info, "adder", stops, ADDER, &[port, log])?;
    start(info, "asker", stops, ASKER, &[connection])?;

    loop {
        let (message, received) = receive(stops, None)?;
        let name = if received.mark == ADDER {
            "adder"
        } else {
            "asker"
        };
        let [number, ..] = message.numbers;
        if let Some(reason) = Stopped::from_number(number) {
            line!("{name} stopped: {reason}");
        }
    }
}

/// Reads what the kernel tells the launcher.
fn info() -> Result<Info<'static>, CallError> {
    let address = u64::try_from(INFO_ADDRESS).map_err(|_| CallError::BadArgument)?;
    // SAFETY: No other code uses the address. The kernel wrote the page before
    // the launcher started, and nobody changes it.
    unsafe { memory_map(INFO, address, 0, PAGE_SIZE, Use::Read) }?;
    let page: *const [u8; INFO_SIZE] = ptr::with_exposed_provenance(INFO_ADDRESS);
    // SAFETY: The page is at this address until the launcher stops.
    Ok(Info::new(unsafe { &*page }))
}

/// Starts a program of the start image and gives it these accesses. They have
/// the indexes 1, 2 and so on there.
fn start(
    info: Info,
    name: &str,
    port: Index,
    mark: u64,
    accesses: &[Index],
) -> Result<(), CallError> {
    let mut files = info.files();
    let Some((file, _)) = files.find(|(_, file)| file.name == name) else {
        line!("the start image has no program {name}");
        return Err(CallError::BadArgument);
    };
    let program = program_new(NewProgram {
        right: START_RIGHT,
        file,
        limit: FIRST_LIMIT,
        port,
        mark,
    })?;
    for access in accesses {
        program_give(program, *access)?;
    }
    program_start(program, Level::Program, 0)?;
    line!("{name} started");
    Ok(())
}
