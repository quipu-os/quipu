// SPDX-License-Identifier: GPL-3.0-or-later

//! The messages to the disk driver.

use alloc::vec;
use alloc::vec::Vec;

use messages::call::Message;
use messages::disk::{self, DiskError, Request};

use super::machine::{BLOCKS, NO_RESULT, Simulated, World, send};
use crate::virtio::DriverError;

const READ: u32 = 0;
const WRITE: u32 = 1;
const FLUSH: u32 = 4;

/// Returns blocks with a different contents in each block.
fn contents(count: u64, seed: u64) -> Vec<u8> {
    let numbers = (0..count * 512).map(|number| (number + 1).wrapping_mul(seed | 1));
    numbers.flat_map(u64::to_le_bytes).collect()
}

#[test]
fn blocks_go_to_their_place_on_the_disk_and_come_back() {
    let machine = Simulated::new();
    let mut disk = machine.start().unwrap();
    assert_eq!(send(&mut disk, Request::Blocks, None), Ok(BLOCKS));

    let mut expected = vec![0; usize::try_from(BLOCKS * 4096).unwrap()];
    for (first, count) in [(0, 1), (7, 3), (BLOCKS - 1, 1), (100, 256), (8, 1)] {
        let new = contents(count, first + 0x9e37_79b9_7f4a);
        let memory = machine.memory(9, new.clone(), false);
        let request = Request::Write { first, count };
        assert_eq!(send(&mut disk, request, Some(memory)), Ok(0));
        let start = usize::try_from(first * 4096).unwrap();
        expected[start..start + new.len()].copy_from_slice(&new);
        assert!(machine.0.borrow().data == expected, "{first} {count}");
    }
    for (first, count) in [(0, 256), (7, 3), (BLOCKS - 256, 256), (BLOCKS - 1, 1)] {
        // The memory is one block larger than the data.
        let size = usize::try_from(count * 4096).unwrap();
        let memory = machine.memory(9, vec![0x55; size + 4096], true);
        let request = Request::Read { first, count };
        assert_eq!(send(&mut disk, request, Some(memory)), Ok(0));
        let start = usize::try_from(first * 4096).unwrap();
        let world = machine.0.borrow();
        let (read, _) = &world.memory[&9];
        assert!(read[..size] == expected[start..start + size]);
        assert!(read[size..].iter().all(|byte| *byte == 0x55));
    }
}

#[test]
fn data_is_safe_after_the_answer_to_a_flush() {
    let machine = Simulated::new();
    let mut disk = machine.start().unwrap();
    let new = contents(1, 3);
    let memory = machine.memory(9, new.clone(), false);
    let request = Request::Write { first: 5, count: 1 };
    assert_eq!(send(&mut disk, request, Some(memory)), Ok(0));
    assert!(machine.0.borrow().safe.iter().all(|byte| *byte == 0));

    assert_eq!(send(&mut disk, Request::Flush, None), Ok(0));

    let world = machine.0.borrow();
    assert!(world.safe[5 * 4096..6 * 4096] == new);
    assert_eq!(world.requests, [(WRITE, 40, 4096), (FLUSH, 0, 0)]);
}

#[test]
fn blocks_that_are_not_on_the_disk_are_refused() {
    let machine = Simulated::new();
    let mut disk = machine.start().unwrap();
    let memory = machine.memory(9, vec![0; 257 * 4096], true);
    for (first, count) in [
        (0, 0),
        (0, 257),
        (BLOCKS, 1),
        (BLOCKS - 1, 2),
        (u64::MAX, 1),
        (u64::MAX, 2),
        (1, u64::MAX),
        (1 << 61, 1),
    ] {
        for request in [
            Request::Read { first, count },
            Request::Write { first, count },
        ] {
            let result = send(&mut disk, request, Some(memory));
            assert_eq!(result, Err(DiskError::BadBlocks), "{request:?}");
        }
    }
    assert_eq!(machine.0.borrow().requests, []);
}

#[test]
fn memory_that_does_not_fit_is_refused_and_the_disk_does_not_change() {
    let machine = Simulated::new();
    let mut disk = machine.start().unwrap();
    let small = machine.memory(9, vec![1; 4096], true);
    let only_read = machine.memory(10, vec![1; 2 * 4096], false);
    let (first, count) = (1, 2);
    let read = Request::Read { first, count };
    let write = Request::Write { first, count };
    let other = messages::call::Index::new(77);
    for (request, access) in [
        (write, None),
        (write, other),
        (write, Some(small)),
        (read, None),
        (read, other),
        (read, Some(small)),
        (read, Some(only_read)),
    ] {
        let result = send(&mut disk, request, access);
        assert_eq!(result, Err(DiskError::BadMemory), "{request:?} {access:?}");
    }
    assert!(machine.0.borrow().data.iter().all(|byte| *byte == 0));
    assert_eq!(send(&mut disk, write, Some(only_read)), Ok(0));
}

#[test]
fn unknown_message_is_refused_and_gives_its_memory_back() {
    let machine = Simulated::new();
    let mut disk = machine.start().unwrap();
    let access = Some(machine.memory(9, vec![0; 4096], true));
    for number in [0, 5, u64::MAX] {
        let numbers = [number, 0, 1, 0];
        let answer = disk.answer(Message { numbers, access }).unwrap();
        let result = disk::result(answer.numbers);
        assert_eq!(result, Err(DiskError::UnknownMessage));
        assert_eq!(answer.access, access);
    }
    assert_eq!(machine.0.borrow().requests, []);
}

#[test]
fn error_of_the_disk_goes_to_the_sender_and_the_driver_continues() {
    let machine = Simulated::new();
    let mut disk = machine.start().unwrap();
    {
        let mut world = machine.0.borrow_mut();
        world.errors.extend([(READ, 85), (WRITE, 95), (FLUSH, 0)]);
    }
    let memory = Some(machine.memory(9, vec![7; 2 * 4096], true));
    let count = 2;
    for (request, expected) in [
        (Request::Read { first: 9, count }, Err(DiskError::Failed)),
        (Request::Write { first: 10, count }, Err(DiskError::Failed)),
        (Request::Flush, Err(DiskError::Failed)),
        (Request::Read { first: 11, count }, Ok(0)),
        (Request::Write { first: 9, count }, Ok(0)),
    ] {
        assert_eq!(send(&mut disk, request, memory), expected, "{request:?}");
    }
    // A failed read does not change the memory of the sender.
    machine.memory(9, vec![7; 2 * 4096], true);
    let request = Request::Read { first: 9, count };
    assert_eq!(send(&mut disk, request, memory), Err(DiskError::Failed));
    let world = machine.0.borrow();
    assert!(world.memory[&9].0.iter().all(|byte| *byte == 7));
}

#[test]
fn request_that_the_disk_does_not_know_is_an_error_of_the_disk() {
    let machine = Simulated::new();
    let mut disk = machine.start().unwrap();
    machine.0.borrow_mut().result = Some(2);
    assert_eq!(
        send(&mut disk, Request::Flush, None),
        Err(DiskError::Failed)
    );
}

#[test]
fn old_interrupts_do_not_give_an_early_answer() {
    let machine = Simulated::new();
    let mut disk = machine.start().unwrap();
    machine.0.borrow_mut().data[..4096].fill(9);
    machine.0.borrow_mut().old_interrupts = 3;
    let memory = machine.memory(9, vec![0; 4096], true);
    let request = Request::Read { first: 0, count: 1 };
    assert_eq!(send(&mut disk, request, Some(memory)), Ok(0));
    let world = machine.0.borrow();
    assert_eq!(world.old_interrupts, 0);
    assert!(world.memory[&9].0.iter().all(|byte| *byte == 9));
}

#[test]
fn driver_stops_when_the_device_breaks_the_rules() {
    let changes: [fn(&mut World); 5] = [
        |world| world.stops = true,
        // The result is missing.
        |world| world.result = Some(NO_RESULT),
        |world| world.result = Some(3),
        // The device completes a different list, or two of them.
        |world| world.completed = (1, 1),
        |world| world.completed = (0, 2),
    ];
    for (number, change) in changes.into_iter().enumerate() {
        let machine = Simulated::new();
        let mut disk = machine.start().unwrap();
        assert_eq!(send(&mut disk, Request::Flush, None), Ok(0));
        change(&mut machine.0.borrow_mut());
        let message = Message::new(Request::Flush.numbers());
        let result = disk.answer(message);
        assert_eq!(result, Err(DriverError::BrokenDevice), "change {number}");
    }
}

#[test]
fn driver_stops_when_the_device_stopped_after_the_last_request() {
    let machine = Simulated::new();
    let mut disk = machine.start().unwrap();
    machine.0.borrow_mut().stops_after = true;
    assert_eq!(send(&mut disk, Request::Flush, None), Ok(0));
    // The only interrupt came already. A driver that waits now waits for ever.
    let result = disk.answer(Message::new(Request::Flush.numbers()));
    assert_eq!(result, Err(DriverError::BrokenDevice));
}

#[test]
fn queue_works_after_its_largest_number() {
    let machine = Simulated::new();
    let mut disk = machine.start().unwrap();
    // The queue counts its lists with 16 bits. The simulated flush copies the
    // full disk, so this test uses a small one.
    machine.0.borrow_mut().data.truncate(4096);
    for _ in 0..70_000 {
        assert_eq!(send(&mut disk, Request::Flush, None), Ok(0));
        machine.0.borrow_mut().requests.clear();
    }
}
