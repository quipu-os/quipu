// SPDX-License-Identifier: GPL-3.0-or-later

//! The disk driver, with the messages that the store sends to it.

use kernel_tests::{Role, block_number};
use program::messages::call::{
    CallError, FIRST_LIMIT, Index, Level, Message, PAGE_SIZE, Rights, Use,
};
use program::messages::disk::{self, BLOCK_SIZE, DiskError, LARGEST_COUNT, Request};
use program::messages::start::{DEVICE_RIGHT, LOG_RIGHT, START_RIGHT};
use program::{
    NewProgram, access_copy, connection_new, line, memory_new, notify, port_new, program_give,
    program_new, program_start, send, time,
};

use crate::tools::{Starter, file, map, number, set_number};

/// The virtual disk has 1 GiB.
const BLOCKS: u64 = (1 << 30) / BLOCK_SIZE;

/// The places of the test data: the first block, the largest request, a request
/// after it, and the last block.
const PLACES: [(u64, u64); 4] = [(0, 1), (1000, 256), (1256, 3), (BLOCKS - 1, 1)];

/// A connection to the disk driver, and memory for its messages.
struct Disk {
    connection: Index,
    memory: Index,
    pages: *mut u64,
}

impl Disk {
    /// Starts the driver.
    fn start() -> Self {
        let port = port_new().unwrap();
        let connection = connection_new(port, 1).unwrap();
        let program = program_new(NewProgram {
            right: START_RIGHT,
            file: file("disk-driver"),
            limit: FIRST_LIMIT,
            port: port_new().unwrap(),
            mark: 1,
        })
        .unwrap();
        let copy = |right| access_copy(right, Rights::ALL).unwrap();
        for access in [port, copy(DEVICE_RIGHT), copy(LOG_RIGHT)] {
            program_give(program, access).unwrap();
        }
        program_start(program, Level::Service, 0).unwrap();
        let size = LARGEST_COUNT * BLOCK_SIZE;
        let memory = memory_new(size).unwrap();
        Self {
            connection,
            memory,
            pages: map(memory, size, Use::ReadWrite),
        }
    }

    /// Sends a request that gives this access. Returns the result and the
    /// access that came back.
    fn ask_with(
        &self,
        request: Request,
        access: Option<Index>,
    ) -> Result<(Result<u64, DiskError>, Option<Index>), CallError> {
        let numbers = request.numbers();
        let answer = send(self.connection, Message { numbers, access })?;
        assert_eq!(answer.access.is_some(), access.is_some());
        Ok((disk::result(answer.numbers), answer.access))
    }

    /// Sends a request with the memory.
    fn ask(&mut self, request: Request) -> Result<u64, DiskError> {
        let (result, access) = self.ask_with(request, Some(self.memory)).unwrap();
        // The answer gives the access back, but its index can be different.
        self.memory = access.unwrap();
        result
    }

    /// Returns the page with a block of the last request.
    fn page(&self, block: u64) -> *mut u64 {
        assert!(block < LARGEST_COUNT);
        self.pages
            .wrapping_add(usize::try_from(block * BLOCK_SIZE / 8).unwrap())
    }

    /// Writes the test data with this seed.
    fn write(&mut self, first: u64, count: u64, seed: u64) -> Result<u64, DiskError> {
        for block in 0..count {
            for (place, index) in (0..512).zip(0..) {
                let value = block_number(first + block, index, seed);
                set_number(self.page(block), place, value);
            }
        }
        self.ask(Request::Write { first, count })
    }

    /// Reads blocks, and checks each number with the seed of its block.
    fn check(&mut self, first: u64, count: u64, seed: impl Fn(u64) -> u64) {
        for block in 0..count {
            // Old data would hide a read that does nothing.
            for place in 0..512 {
                set_number(self.page(block), place, 0x0bad_0bad);
            }
        }
        assert_eq!(self.ask(Request::Read { first, count }), Ok(0));
        for block in 0..count {
            for (place, index) in (0..512).zip(0..) {
                let expected = block_number(first + block, index, seed(first + block));
                assert_eq!(number(self.page(block), place), expected);
            }
        }
    }
}

/// Writes data and makes it safe.
pub(crate) fn write() {
    let mut disk = Disk::start();
    assert_eq!(disk.ask(Request::Blocks), Ok(BLOCKS));
    for (first, count) in PLACES {
        assert_eq!(disk.write(first, count, 1), Ok(0));
        line!("wrote {count} blocks at block {first}");
    }
    assert_eq!(disk.ask(Request::Flush), Ok(0));
    line!("the data is safe on the disk");
}

/// Checks the data that `write` wrote before a restart.
pub(crate) fn read() {
    let mut disk = Disk::start();
    for (first, count) in PLACES {
        disk.check(first, count, |_| 1);
        line!("read {count} blocks at block {first}: correct");
    }
    // The blocks next to them did not change.
    for first in [1, 999, 1259, BLOCKS - 2] {
        assert_eq!(disk.ask(Request::Read { first, count: 1 }), Ok(0));
        assert!((0..512).all(|place| number(disk.page(0), place) == 0));
    }
}

/// Does 2,000 random requests in a small part of the disk, and checks all data.
pub(crate) fn random() {
    const PART: u64 = 40;
    const START: u64 = 5000;
    let mut disk = Disk::start();
    // The seed of the data in each block.
    let mut seeds = [0; 40];
    let seed_of = |seeds: &[u64; 40], block| {
        let mut all = (START..).zip(seeds);
        *all.find(|(number, _)| *number == block).unwrap().1
    };
    assert_eq!(disk.write(START, PART, 0), Ok(0));
    let mut random = 7_u64;
    for round in 1..=2000 {
        random = random.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);
        let first = (random >> 40) % PART;
        let count = 1 + (random >> 50) % (PART - first).min(8);
        match (random >> 60) % 8 {
            0 => assert_eq!(disk.ask(Request::Flush), Ok(0)),
            1..4 => {
                assert_eq!(disk.write(START + first, count, round), Ok(0));
                let blocks = first..first + count;
                for (seed, _) in seeds
                    .iter_mut()
                    .zip(0..)
                    .filter(|(_, block)| blocks.contains(block))
                {
                    *seed = round;
                }
            }
            _ => disk.check(START + first, count, |block| seed_of(&seeds, block)),
        }
    }
    disk.check(START, PART, |block| seed_of(&seeds, block));
}

/// Sends wrong messages. The driver answers with an error and continues.
pub(crate) fn wrong_messages() {
    let mut disk = Disk::start();
    for (first, count) in [
        (0, 0),
        (0, 257),
        (BLOCKS, 1),
        (BLOCKS - 1, 2),
        (u64::MAX, 2),
    ] {
        let read = disk.ask(Request::Read { first, count });
        assert_eq!(read, Err(DiskError::BadBlocks));
        let write = disk.ask(Request::Write { first, count });
        assert_eq!(write, Err(DiskError::BadBlocks));
    }
    let numbers = [77, 0, 0, 0];
    let answer = send(disk.connection, Message::new(numbers)).unwrap();
    let result = disk::result(answer.numbers);
    assert_eq!(result, Err(DiskError::UnknownMessage));

    let (first, count) = (0, 2);
    let read = Request::Read { first, count };
    let write = Request::Write { first, count };
    let new = |size| Some(memory_new(size).unwrap());
    let only_read = || Some(access_copy(disk.memory, Rights::READ).unwrap());
    let port = || Some(connection_new(port_new().unwrap(), 1).unwrap());
    for (request, access) in [
        (read, None),
        (write, None),
        (read, new(BLOCK_SIZE)),
        (write, new(BLOCK_SIZE)),
        (read, port()),
        (write, port()),
        (read, only_read()),
    ] {
        let (result, _) = disk.ask_with(request, access).unwrap();
        assert_eq!(result, Err(DiskError::BadMemory));
    }
    let (result, _) = disk.ask_with(write, only_read()).unwrap();
    assert_eq!(result, Ok(0));
    // A notice is not a request.
    notify(disk.connection, 2).unwrap();
    // The places in the table of the driver do not run out.
    for _ in 0..1000 {
        assert_eq!(disk.ask(read), Ok(0));
    }
}

/// Reads from a slow disk. A program at the lower level works at the same time,
/// because the driver sleeps until the interrupt comes.
pub(crate) fn other_programs() {
    let mut disk = Disk::start();
    let memory = memory_new(PAGE_SIZE).unwrap();
    let page = map(memory, PAGE_SIZE, Use::ReadWrite);
    Starter::new().start(Role::Count, 0, &[memory]);
    let (first, count) = (0, LARGEST_COUNT);
    let mut longest = 0;
    let mut most = 0;
    for _ in 0..4 {
        let (start, before) = (time().0, number(page, 0));
        assert_eq!(disk.ask(Request::Read { first, count }), Ok(0));
        longest = longest.max(time().0 - start);
        most = most.max(number(page, 0) - before);
    }
    line!(
        "a read of {} ms: the program counted {most} steps",
        longest / 1_000_000
    );
    assert!(longest > 100_000_000, "the disk is not slow");
    assert!(most > 100_000);
}

/// Uses all memory of the machine before the first request. The driver has all
/// that it needs since its start.
pub(crate) fn full_memory() {
    let mut disk = Disk::start();
    assert_eq!(disk.ask(Request::Blocks), Ok(BLOCKS));
    let mut size = 4 << 20;
    while size >= PAGE_SIZE {
        if memory_new(size).is_err() {
            size /= 2;
        }
    }
    assert_eq!(disk.write(3, LARGEST_COUNT, 1), Ok(0));
    disk.check(3, LARGEST_COUNT, |_| 1);
}

/// Sends requests to a disk that has errors. The driver tells its user about
/// them, and continues.
pub(crate) fn errors() {
    let mut disk = Disk::start();
    assert_eq!(disk.write(3, 2, 5), Ok(0));
    assert_eq!(disk.ask(Request::Flush), Err(DiskError::Failed));
    line!("flush: {}", DiskError::Failed);
    let (first, count) = (5000, 1);
    let read = disk.ask(Request::Read { first, count });
    assert_eq!(read, Err(DiskError::Failed));
    line!("read: {}", DiskError::Failed);
    disk.check(3, 2, |_| 5);
}

/// Sends a request to a driver that cannot use its disk.
pub(crate) fn stopped_driver() {
    let disk = Disk::start();
    let result = disk.ask_with(Request::Blocks, None);
    assert_eq!(result, Err(CallError::OtherStopped));
}
