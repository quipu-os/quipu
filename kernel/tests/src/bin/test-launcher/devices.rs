// SPDX-License-Identifier: GPL-3.0-or-later

//! The calls for drivers, with the device `edu` of QEMU. It exists only for
//! tests: <https://www.qemu.org/docs/master/specs/edu.html>.

use program::messages::call::{CallError, Index, PAGE_SIZE, Use};
use program::messages::start::{DEVICE_RIGHT, LOG_RIGHT, SCREEN};
use program::{
    access_drop, interrupt_new, line, memory_device, memory_new_for_device, port_new, receive,
};

use crate::tools::{info, map, number, set_number};

const EDU: u32 = 0x11e8_1234;

/// The registers of the device, in bytes from their start.
const NEGATE: usize = 0x04;
const RAISE_INTERRUPT: usize = 0x60;
const CLEAR_INTERRUPT: usize = 0x64;
const COPY_FROM: usize = 0x80;
const COPY_TO: usize = 0x88;
const COPY_SIZE: usize = 0x90;
const COPY_COMMAND: usize = 0x98;
/// The number of the interrupt after a copy.
const COPY_INTERRUPT: u32 = 0x100;
/// The memory of the device, as its own copy function uses it.
const DEVICE_MEMORY: u64 = 0x4_0000;

/// The registers of a device in its memory.
#[derive(Clone, Copy)]
struct Registers(*mut u32);

impl Registers {
    /// Returns the address of a register. `place` is in bytes.
    fn register(self, place: usize) -> *mut u32 {
        assert!(place.is_multiple_of(4) && place < 4096);
        self.0.wrapping_add(place / 4)
    }

    fn read(self, place: usize) -> u32 {
        // SAFETY: The register is in the page of the device.
        unsafe { self.register(place).read_volatile() }
    }

    fn write(self, place: usize, value: u32) {
        // SAFETY: The register is in the page of the device, and only this test
        // uses the device.
        unsafe { self.register(place).write_volatile(value) }
    }
}

/// Writes a point to the last line of the screen and reads it again.
fn check_screen() {
    let screen = info().screen().unwrap();
    line!("the screen has {} x {} points", screen.width, screen.height);
    let size = (screen.offset + screen.pitch * screen.height).next_multiple_of(PAGE_SIZE);
    let pages = map(SCREEN, size, Use::ReadWrite);
    let last_page = pages.wrapping_add(usize::try_from((size - PAGE_SIZE) / 8).unwrap());
    set_number(last_page, 0, 0x00ff_8040_0010_2030);
    assert_eq!(number(last_page, 0), 0x00ff_8040_0010_2030);
}

pub(crate) fn device_and_interrupt() {
    check_screen();
    let refused = memory_device(LOG_RIGHT, 0, 0);
    assert_eq!(refused, Err(CallError::NoAccess));
    // The memory of the machine is not a device.
    let refused = memory_device(DEVICE_RIGHT, 0x10_0000, PAGE_SIZE);
    assert_eq!(refused, Err(CallError::BadArgument));

    // Each device on the first bus has 8 pages, and the first one is for its
    // function 0.
    let (list, size) = memory_device(DEVICE_RIGHT, 0, 0).unwrap();
    line!("the list of devices has {} MiB", size >> 20);
    let bus = map(list, 1 << 20, Use::ReadWrite).cast::<u32>();
    let device = (0..32)
        .map(|number| Registers(bus.wrapping_add(number * 8 * 1024)))
        .find(|device| device.read(0) == EDU)
        .unwrap();

    let address = u64::from(device.read(0x10) & 0xffff_fff0);
    let (memory, size) = memory_device(DEVICE_RIGHT, address, PAGE_SIZE).unwrap();
    assert_eq!(size, PAGE_SIZE);
    let edu = Registers(map(memory, PAGE_SIZE, Use::ReadWrite).cast());
    edu.write(NEGATE, 0x1234_5678);
    assert_eq!(edu.read(NEGATE), !0x1234_5678);

    // The device can use the memory and send messages (bits 1 and 2).
    device.write(0x04, device.read(0x04) | 0b110);
    let port = port_new().unwrap();
    check_interrupt(device, edu, port);
    check_copy(edu, port);
    // An interrupt for a port that went away does nothing.
    access_drop(port).unwrap();
    edu.write(RAISE_INTERRUPT, 1);
    edu.write(CLEAR_INTERRUPT, 1);
}

/// Lets the device send an interrupt.
fn check_interrupt(device: Registers, edu: Registers, port: Index) {
    let (address, value) = interrupt_new(DEVICE_RIGHT, port, 7).unwrap();
    // The settings for the interrupt are in a list. Its entries start with
    // their kind, and with the place of the next entry.
    let mut place = usize::try_from(device.read(0x34) & 0xff).unwrap();
    while device.read(place) & 0xff != 5 {
        place = usize::try_from(device.read(place) >> 8 & 0xff).unwrap();
        assert_ne!(place, 0, "the device has no MSI");
    }
    let settings = device.read(place);
    let value_place = if settings >> 16 & 0x80 == 0 { 8 } else { 12 };
    device.write(place + 4, u32::try_from(address).unwrap());
    if value_place == 12 {
        device.write(place + 8, 0);
    }
    device.write(place + value_place, u32::try_from(value).unwrap());
    device.write(place, settings | 1 << 16);

    for number in 1..=3 {
        edu.write(RAISE_INTERRUPT, number);
        let (message, received) = receive(port, None).unwrap();
        assert_eq!((message.numbers[0], received.mark), (1, 7));
        edu.write(CLEAR_INTERRUPT, number);
    }
}

/// Lets the device copy one page to its memory, and then to a second page. This
/// works only with the correct physical addresses. The device needs 0.1 s for
/// each copy and then sends an interrupt. No program runs at this time.
fn check_copy(edu: Registers, port: Index) {
    let size = 2 * PAGE_SIZE;
    let (memory, physical) = memory_new_for_device(DEVICE_RIGHT, size).unwrap();
    let pages: *mut u64 = map(memory, size, Use::ReadWrite);
    for (index, value) in (0..512).zip(0x1000..) {
        set_number(pages, index, value);
    }
    for (from, to, command) in [
        (physical, DEVICE_MEMORY, 0b101),
        (DEVICE_MEMORY, physical + PAGE_SIZE, 0b111),
    ] {
        // The upper half of each address is 0, because the machine has less
        // than 4 GiB.
        for (place, value) in [(COPY_FROM, from), (COPY_TO, to), (COPY_SIZE, PAGE_SIZE)] {
            edu.write(place, u32::try_from(value).unwrap());
        }
        edu.write(COPY_COMMAND, command);
        let (_, received) = receive(port, None).unwrap();
        assert_eq!(received.mark, 7);
        assert_eq!(edu.read(COPY_COMMAND) & 1, 0, "the copy is complete");
        edu.write(CLEAR_INTERRUPT, COPY_INTERRUPT);
    }
    let copy = pages.wrapping_add(512);
    for (index, value) in (0..512).zip(0x1000..) {
        assert_eq!(number(copy, index), value);
    }
}
