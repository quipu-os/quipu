// SPDX-License-Identifier: GPL-3.0-or-later

//! The start of the disk, also with a device that the driver cannot use.

use messages::call::CallError;

use super::machine::{BLOCKS, FLUSH, Simulated, VERSION_1, World};
use crate::machine::Place;
use crate::virtio::DriverError;

/// Changes the machine, and returns the result of the start.
fn start_with(change: impl FnOnce(&mut World)) -> Result<u64, DriverError> {
    let machine = Simulated::new();
    change(&mut machine.0.borrow_mut());
    Ok(machine.start()?.blocks())
}

#[test]
fn driver_starts_the_disk_and_reads_its_size() {
    // The rest of 7 sectors is not a full block.
    assert_eq!(start_with(|_| {}), Ok(BLOCKS));
    assert_eq!(start_with(|world| world.sectors = 7), Ok(0));
    let large = start_with(|world| world.sectors = 1 << 40);
    assert_eq!(large, Ok(1 << 37));
}

#[test]
fn start_changes_nothing_on_the_disk() {
    let machine = Simulated::new();
    machine.start().unwrap();
    assert_eq!(machine.0.borrow().requests, []);
}

#[test]
fn disk_only_for_version_1_has_a_different_number() {
    assert_eq!(start_with(|world| world.set(0, 0x1042_1af4)), Ok(BLOCKS));
}

#[test]
fn size_that_changes_between_two_reads_is_never_mixed() {
    let blocks = start_with(|world| {
        world.sectors = 0xffff_fff8;
        world.new_sectors = Some(0x1_0000_0008);
    });
    assert_eq!(blocks, Ok(0x1_0000_0008 / 8));
}

#[test]
fn size_that_changes_all_the_time_is_an_error() {
    let result = start_with(|world| world.changes_always = true);
    assert_eq!(result, Err(DriverError::BrokenDevice));
}

#[test]
fn machine_without_a_disk_is_an_error() {
    let network = start_with(|world| world.set(0, 0x1000_1af4));
    assert_eq!(network, Err(DriverError::NoDevice));
    let empty_bus = start_with(|world| world.list.fill(0xff));
    assert_eq!(empty_bus, Err(DriverError::NoDevice));
}

#[test]
fn disk_without_the_registers_of_version_1_is_an_error() {
    let changes: [fn(&mut World); 11] = [
        // There are no capabilities.
        |world| world.set(0x04, 0x4000 << 16),
        |world| world.set(0x34, 0b11),
        // One of the three parts is missing.
        |world| world.set(0x70, 0x0810_a809),
        |world| world.set(0xa8, 0x0814_4c09),
        |world| world.set(0x4c, 0x0814_3c09),
        // The firmware gave no address, or the part is too small.
        |world| {
            world.set(0x20, 0xc);
            world.set(0x24, 0);
        },
        |world| world.set(0x7c, 55),
        |world| world.set(0xb4, 0),
        // The register to notify the device is at the bytes 12 and 13.
        |world| world.set(0xb4, 13),
        // An odd place for this register.
        |world| world.set(0xb8, 1),
        |world| world.set(0x58, 7),
    ];
    for (number, change) in changes.into_iter().enumerate() {
        let result = start_with(change);
        assert_eq!(result, Err(DriverError::NoRegisters), "change {number}");
    }
}

#[test]
fn list_of_capabilities_without_an_end_is_not_an_endless_loop() {
    // The last capability says that the first one is the next one.
    assert_eq!(start_with(|world| world.set(0x3c, 0x0310_9809)), Ok(BLOCKS));
    // The interrupts are missing, and the list is a circle.
    let circle = start_with(|world| {
        world.set(0x98, 0xc005);
        world.set(0x3c, 0x0310_9809);
    });
    assert_eq!(circle, Err(DriverError::NoInterrupt));
}

#[test]
fn part_at_an_address_that_does_not_exist_is_an_error() {
    // The address 2 is empty, and the numbers 6 and more do not exist. The
    // settings after the last address can contain all numbers.
    for number in [2, 6, 7, 255] {
        let result = start_with(|world| {
            world.set(0x74, number);
            world.set(0x28, 0xfeb0_0000);
        });
        assert_eq!(result, Err(DriverError::NoRegisters), "{number}");
    }
    // The last address has no place for an upper half.
    let result = start_with(|world| {
        world.set(0x24, 0x84);
        world.set(0x74, 5);
    });
    assert_eq!(result, Err(DriverError::NoRegisters));
}

#[test]
fn error_of_the_kernel_stops_the_start() {
    // The kernel does not permit this address.
    let result = start_with(|world| world.set(0x24, 0));
    assert_eq!(result, Err(DriverError::Kernel(CallError::BadArgument)));
}

#[test]
fn disk_that_does_not_do_its_part_of_the_start_is_an_error() {
    let changes: [(fn(&mut World), _); 7] = [
        (|world| world.refuses_reset = true, DriverError::NoReset),
        (|world| world.features = FLUSH, DriverError::NoFeature),
        (
            |world| world.refuses_features = true,
            DriverError::NoFeature,
        ),
        (|world| world.buffers = 0, DriverError::NoQueue),
        (|world| world.buffers = 2, DriverError::NoQueue),
        (|world| world.set(0x98, 0xc005), DriverError::NoInterrupt),
        (
            |world| world.refuses_interrupt = true,
            DriverError::NoInterrupt,
        ),
    ];
    for (change, error) in changes {
        assert_eq!(start_with(change), Err(error));
    }
}

#[test]
fn disk_without_a_flush_is_an_error() {
    // Without it, the driver cannot know when data is safe.
    let result = start_with(|world| world.features = VERSION_1);
    assert_eq!(result, Err(DriverError::NoFeature));
}

#[test]
fn driver_gets_the_full_pages_that_contain_the_registers() {
    let place = |address, size| Place { address, size };
    for (registers, pages, distance) in [
        (place(0x5000, 0x1000), place(0x5000, 0x1000), 0),
        (place(0x5000, 56), place(0x5000, 0x1000), 0),
        (place(0x5010, 0x1000), place(0x5000, 0x2000), 0x10),
        (place(0x5ff0, 16), place(0x5000, 0x1000), 0xff0),
        (place(0x5ff8, 16), place(0x5000, 0x2000), 0xff8),
    ] {
        assert_eq!(registers.pages(), Some((pages, distance)), "{registers:?}");
    }
    assert_eq!(place(0x5010, u64::MAX).pages(), None);
    assert_eq!(place(0x5000, u64::MAX).pages(), None);
}
