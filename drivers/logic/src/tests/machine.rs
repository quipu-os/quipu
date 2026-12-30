// SPDX-License-Identifier: GPL-3.0-or-later

//! A simulated machine with a virtio disk.
//!
//! The disk works only when the driver follows the rules of virtio. It does the
//! work of a request when the driver waits, so an answer that comes too early
//! has no data. Data is safe only after a flush.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::ops::Range;

use messages::call::{CallError, Index, Message, Use};
use messages::disk::{self, DiskError, Request};

use crate::disk::Disk;
use crate::machine::{Machine, Memory, MemoryOfMessage, Place};
use crate::virtio::DriverError;

/// The features: flush, version 1, and two that the driver does not know.
pub(super) const FLUSH: u64 = 1 << 9;
pub(super) const VERSION_1: u64 = 1 << 32;
const OTHERS: u64 = 1 << 6 | 1 << 40;

/// The physical addresses of the registers and of the normal memory.
const TABLE: u64 = 0xfeb0_0000;
const REGISTERS: u64 = 0x80_c000_0000;
const NORMAL: u64 = 0x10_0000;

/// The message that sends the interrupt.
const INTERRUPT: (u64, u64) = (0xfee0_1000, 0x31);

/// The device is the sixth one on the bus.
const DEVICE: usize = 5 * 0x8000;

/// The number of the notify register, and the distance between two of them.
const NOTIFY_NUMBER: u16 = 3;
const NOTIFY_DISTANCE: u32 = 4;

pub(super) const BLOCKS: u64 = 600;

/// The disk writes no result.
pub(super) const NO_RESULT: u8 = 0xff;

/// The simulated machine. A test changes a field to make an error.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each one is an independent error or state of the device"
)]
pub(super) struct World {
    /// The settings of the PCI devices.
    pub(super) list: Vec<u8>,
    normal: Vec<u8>,
    /// The next free byte of the normal memory.
    free: usize,
    /// The memory that messages give, and if it permits write.
    pub(super) memory: BTreeMap<u8, (Vec<u8>, bool)>,

    pub(super) features: u64,
    /// The largest number of buffers of the queue.
    pub(super) buffers: u16,
    pub(super) sectors: u64,
    /// The size of the disk when the driver reads the second half of it.
    pub(super) new_sectors: Option<u64>,
    /// The size changes at each read.
    pub(super) changes_always: bool,
    pub(super) refuses_reset: bool,
    pub(super) refuses_features: bool,
    pub(super) refuses_interrupt: bool,

    /// The common registers, as the driver wrote them.
    common: [u8; 56],
    accepted: [u32; 2],
    version: u8,
    was_reset: bool,
    table: [u32; 4],

    /// The data in the memory of the disk, and the data that is safe.
    pub(super) data: Vec<u8>,
    pub(super) safe: Vec<u8>,
    /// All requests: kind, sector and size of the data.
    pub(super) requests: Vec<(u32, u64, usize)>,
    /// Requests of this kind that contain this sector fail.
    pub(super) errors: BTreeSet<(u32, u64)>,
    /// The disk writes this result in place of the correct one.
    pub(super) result: Option<u8>,
    /// The disk completes a list with this number, and adds this to its count.
    pub(super) completed: (u32, u16),
    /// The disk stops at the next request.
    pub(super) stops: bool,
    /// The disk stops after the next result, with the same interrupt.
    pub(super) stops_after: bool,
    /// The number of interrupts without a reason before the next result.
    pub(super) old_interrupts: u32,
    given: u16,
    done: u16,
    has_request: bool,
    interrupt: bool,
}

/// The driver sees the machine only through this.
#[derive(Clone)]
pub(super) struct Simulated(pub(super) Rc<RefCell<World>>);

#[derive(Clone)]
enum Part {
    List,
    Common,
    Notify,
    Values,
    Table,
    Normal(usize),
    Message(u8),
}

#[derive(Clone)]
pub(super) struct Shared {
    world: Rc<RefCell<World>>,
    part: Part,
    size: u64,
}

fn number(bytes: &[u8]) -> u64 {
    let mut all = [0; 8];
    all[..bytes.len()].copy_from_slice(bytes);
    u64::from_le_bytes(all)
}

fn bytes(place: u64, size: usize) -> Range<usize> {
    let start = usize::try_from(place).unwrap();
    start..start + size
}

impl World {
    fn new() -> Self {
        let blocks = usize::try_from(BLOCKS).unwrap();
        let mut world = Self {
            list: vec![0xff; 32 * 0x8000],
            normal: vec![0xdd; 0x20_0000],
            free: 0x3000,
            memory: BTreeMap::new(),
            features: FLUSH | VERSION_1 | OTHERS,
            buffers: 256,
            sectors: BLOCKS * 8 + 7,
            new_sectors: None,
            changes_always: false,
            refuses_reset: false,
            refuses_features: false,
            refuses_interrupt: false,
            common: [0; 56],
            accepted: [0; 2],
            version: 0,
            was_reset: false,
            table: [0, 0, 0, 1],
            data: vec![0; blocks * 4096],
            safe: vec![0; blocks * 4096],
            requests: Vec::new(),
            errors: BTreeSet::new(),
            result: None,
            completed: (0, 1),
            stops: false,
            stops_after: false,
            old_interrupts: 0,
            given: 0,
            done: 0,
            has_request: false,
            interrupt: false,
        };
        // The firmware used the device and did not stop it.
        world.common[20] = 0x0f;
        for (device, name) in [(0, 0x29c0_8086), (2, 0x1052_1af4)] {
            world.set_setting(device * 0x8000, name);
        }
        world.settings();
        world
    }

    fn set_setting(&mut self, place: usize, value: u32) {
        self.list[place..place + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// Changes one number in the settings of the disk.
    pub(super) fn set(&mut self, place: usize, value: u32) {
        self.set_setting(DEVICE + place, value);
    }

    pub(super) fn get(&self, place: usize) -> u32 {
        let place = DEVICE + place;
        u32::from_le_bytes(self.list[place..place + 4].try_into().unwrap())
    }

    fn settings(&mut self) {
        for (place, value) in [
            (0x00, 0x1001_1af4),
            // An error in the state, and capabilities.
            (0x04, 0x4010 << 16),
            // The addresses: one for `in` and `out`, one of 32 bits, none, none,
            // one of 64 bits.
            (0x10, 0xc001),
            (0x14, 0xfeb0_0000),
            (0x18, 0),
            (0x1c, 0),
            (0x20, 0xc000_000c),
            (0x24, 0x80),
            (0x34, 0x99),
            // The interrupts: two of them, turned off and blocked. The table is
            // at the address 1.
            (0x98, 0x4001 << 16 | 0xc011),
            (0x9c, 0x0000_0001),
            (0xa0, 0x0000_0801),
            // A different capability with the same numbers as a part of virtio.
            (0xc0, 0x0110_8412),
            (0xc4, 4),
            (0xc8, 0x5000),
            (0xcc, 0x1000),
            // The parts of virtio. The first one is at an address for `in`.
            (0x84, 0x0110_7009),
            (0x88, 0),
            (0x8c, 0),
            (0x90, 0x1000),
            (0x70, 0x0110_a809),
            (0x74, 4),
            (0x78, 0),
            (0x7c, 0x1000),
            // This one is longer. Its last number is the distance.
            (0xa8, 0x0214_4c09),
            (0xac, 4),
            (0xb0, 0x3000),
            (0xb4, 0x1000),
            (0xb8, NOTIFY_DISTANCE),
            (0x4c, 0x0414_3c09),
            (0x50, 4),
            (0x54, 0x2000),
            (0x58, 0x1000),
            (0x3c, 0x0310_0009),
            (0x40, 4),
            (0x44, 0x1000),
            (0x48, 0x1000),
        ] {
            self.set(place, value);
        }
    }

    fn common_16(&self, place: usize) -> u16 {
        u16::from_le_bytes([self.common[place], self.common[place + 1]])
    }

    fn state(&self) -> u8 {
        self.common[20]
    }

    fn read(&mut self, part: &Part, place: u64, size: usize) -> u64 {
        match part {
            Part::List => {
                assert_eq!(size, 4);
                number(&self.list[bytes(place, size)])
            }
            Part::Common => self.read_common(place, size),
            Part::Notify => panic!("the notify register has nothing to read"),
            Part::Values => {
                assert_eq!(size, 4, "the size has two numbers of 4 bytes");
                let value = self.sectors.to_le_bytes();
                if place == 0
                    && let Some(sectors) = self.new_sectors.take()
                {
                    self.sectors = sectors;
                    self.version += 1;
                }
                if self.changes_always {
                    self.version = self.version.wrapping_add(1);
                }
                number(&value[bytes(place, size)])
            }
            Part::Table => panic!("the driver does not need to read the table"),
            Part::Normal(start) => {
                number(&self.normal[bytes(place + u64::try_from(*start).unwrap(), size)])
            }
            Part::Message(index) => number(&self.memory[index].0[bytes(place, size)]),
        }
    }

    fn read_common(&self, place: u64, size: usize) -> u64 {
        assert!(self.get(0x04) & 0b10 != 0, "the device does not answer yet");
        let value = match (place, size) {
            (4, 4) => {
                let select = self.common[0];
                let [low, high] = [self.features, self.features >> 32];
                return [low, high][usize::from(select)] & 0xffff_ffff;
            }
            (16 | 26, 2) if self.refuses_interrupt => return 0xffff,
            (20, 1) if self.refuses_reset => return 1,
            (21, 1) => return self.version.into(),
            (24, 2) => return self.buffers.into(),
            (30, 2) => return NOTIFY_NUMBER.into(),
            (20, 1) | (16 | 22 | 26 | 28, 2) => &self.common[bytes(place, size)],
            _ => panic!("no register at {place} with {size} bytes"),
        };
        number(value)
    }

    fn write(&mut self, part: &Part, place: u64, size: usize, value: u64) {
        let value_bytes = &value.to_le_bytes()[..size];
        match part {
            Part::List => {
                assert_eq!(size, 4);
                if place == u64::try_from(DEVICE + 4).unwrap() {
                    assert_eq!(value >> 16, 0, "this clears an error of the device");
                    let may_use_memory = value & 0b100 != 0;
                    assert!(!may_use_memory || self.was_reset, "the reset comes first");
                    self.set(4, 0x4010 << 16 | u32::try_from(value).unwrap());
                } else {
                    self.list[bytes(place, size)].copy_from_slice(value_bytes);
                }
            }
            Part::Common => self.write_common(place, size, value),
            Part::Notify => {
                let expected = u64::from(NOTIFY_NUMBER) * u64::from(NOTIFY_DISTANCE);
                assert_eq!((place, size, value), (expected, 2, 0));
                self.has_request = true;
            }
            Part::Values => panic!("the driver cannot change the disk"),
            Part::Table => {
                assert_eq!(size, 4);
                let place = usize::try_from(place / 4).unwrap();
                self.table[place] = u32::try_from(value).unwrap();
            }
            Part::Normal(start) => {
                let place = place + u64::try_from(*start).unwrap();
                self.normal[bytes(place, size)].copy_from_slice(value_bytes);
            }
            Part::Message(index) => {
                let (memory, permits_write) = self.memory.get_mut(index).unwrap();
                assert!(*permits_write);
                memory[bytes(place, size)].copy_from_slice(value_bytes);
            }
        }
    }

    fn write_common(&mut self, place: u64, size: usize, value: u64) {
        assert!(self.get(0x04) & 0b10 != 0, "the device does not answer yet");
        let state = self.state();
        match (place, size) {
            (0 | 8, 4) | (16 | 22 | 24 | 26 | 28, 2) => {}
            (12, 4) => {
                assert_eq!(state, 3, "the features come after the first two bits");
                let select = usize::from(self.common[8]);
                self.accepted[select] = u32::try_from(value).unwrap();
            }
            (20, 1) => {
                self.write_state(u8::try_from(value).unwrap());
                return;
            }
            (32..56, 4) => assert_eq!(state, 0b1011, "the queue comes after the features"),
            _ => panic!("no register at {place} with {size} bytes"),
        }
        self.common[bytes(place, size)].copy_from_slice(&value.to_le_bytes()[..size]);
    }

    fn write_state(&mut self, state: u8) {
        let old = self.state();
        self.common[20] = match state {
            0 => {
                self.common = [0; 56];
                self.was_reset = true;
                0
            }
            0b0001 | 0b0011 => state,
            0b1011 => {
                let [low, high] = self.accepted.map(u64::from);
                assert_eq!(high << 32 | low, VERSION_1 | FLUSH, "only these are in use");
                if self.refuses_features { 0b0011 } else { state }
            }
            0b1111 => {
                assert_eq!(self.common_16(28), 1, "the queue is on");
                assert!(self.common_16(24).is_power_of_two());
                state
            }
            _ => panic!("the state {state:#b} is not correct"),
        };
        if state != 0 {
            assert_eq!(old | state, state, "a bit went away");
            assert!(
                (old ^ state).count_ones() <= 1,
                "two steps at the same time"
            );
        }
    }

    /// Reads normal memory in the same way as the device.
    fn device_read(&self, address: u64, size: usize) -> &[u8] {
        assert!(
            self.get(0x04) & 0b100 != 0,
            "the device cannot use the memory"
        );
        &self.normal[bytes(address - NORMAL, size)]
    }

    fn queue_part(&self, place: usize) -> u64 {
        number(&self.common[place..place + 8])
    }

    /// Does the request that waits.
    fn work(&mut self) {
        assert_eq!(self.state(), 0b1111, "the device runs");
        let size = self.common_16(24);
        let [list, to_device, from_device] = [32, 40, 48].map(|place| self.queue_part(place));
        assert_eq!([list % 16, to_device % 2, from_device % 4], [0; 3]);

        let given = number(self.device_read(to_device + 2, 2));
        self.given = self.given.wrapping_add(1);
        assert_eq!(given, self.given.into(), "one new list");
        let slot = u64::from((self.given.wrapping_sub(1)) % size);
        let mut next = number(self.device_read(to_device + 4 + 2 * slot, 2));
        let mut buffers = Vec::new();
        loop {
            assert!(next < size.into());
            let entry = list + 16 * next;
            let address = number(self.device_read(entry, 8));
            let length = number(self.device_read(entry + 8, 4));
            let bits = number(self.device_read(entry + 12, 2));
            assert!(bits < 4);
            buffers.push((address, usize::try_from(length).unwrap(), bits & 2 != 0));
            if bits & 1 == 0 {
                break;
            }
            next = number(self.device_read(entry + 14, 2));
        }
        let result = self.do_request(&buffers);
        let (address, length, device_writes) = *buffers.last().unwrap();
        assert_eq!((length, device_writes), (1, true));
        let result = self.result.unwrap_or(result);
        if result != NO_RESULT {
            self.normal[usize::try_from(address - NORMAL).unwrap()] = result;
        }

        let slot = u64::from(self.done % size);
        let entry = usize::try_from(from_device - NORMAL + 4 + 8 * slot).unwrap();
        let (list_number, count) = self.completed;
        self.normal[entry..entry + 4].copy_from_slice(&list_number.to_le_bytes());
        self.done = self.done.wrapping_add(count);
        let place = usize::try_from(from_device - NORMAL + 2).unwrap();
        self.normal[place..place + 2].copy_from_slice(&self.done.to_le_bytes());
    }

    fn do_request(&mut self, buffers: &[(u64, usize, bool)]) -> u8 {
        let (address, length, device_writes) = buffers[0];
        assert_eq!((length, device_writes), (16, false));
        let head = self.device_read(address, 16);
        let kind = u32::try_from(number(&head[..4])).unwrap();
        assert_eq!(number(&head[4..8]), 0);
        let sector = number(&head[8..]);
        let (address, length, device_writes) = match buffers.len() {
            3 => buffers[1],
            _ => (NORMAL, 0, false),
        };
        self.requests.push((kind, sector, length));
        let sectors = sector..sector + u64::try_from(length / 512).unwrap().max(1);
        if sectors
            .clone()
            .any(|one| self.errors.contains(&(kind, one)))
        {
            return 1;
        }
        let memory = bytes(address - NORMAL, length);
        let place = bytes(sector * 512, length);
        match kind {
            0 => {
                assert!(device_writes && length != 0);
                self.normal[memory].copy_from_slice(&self.data[place]);
            }
            1 => {
                assert!(!device_writes && length != 0);
                self.data[place].copy_from_slice(&self.normal[memory]);
            }
            4 => {
                assert_eq!((buffers.len(), sector), (2, 0));
                self.safe.clone_from(&self.data);
            }
            _ => return 2,
        }
        0
    }

    /// Lets the device send its interrupt. Returns `false` when the settings do
    /// not permit it.
    fn can_interrupt(&self) -> bool {
        let head = self.get(0x98) >> 30;
        let (address, value) = INTERRUPT;
        let table = [address, address >> 32, value, 0].map(|part| part & 0xffff_ffff);
        head == 0b10
            && self.table.map(u64::from) == table
            && self.common_16(16) == 0
            && self.common_16(26) == 0
    }
}

impl Shared {
    fn is_outside(&self, place: u64, size: usize) -> bool {
        let size = u64::try_from(size).unwrap();
        assert!(place.is_multiple_of(size), "{place} for {size} bytes");
        place + size > self.size
    }

    fn read(&self, place: u64, size: usize) -> u64 {
        if self.is_outside(place, size) {
            return u64::MAX >> (64 - 8 * size);
        }
        self.world.borrow_mut().read(&self.part, place, size)
    }

    fn write(&self, place: u64, size: usize, value: u64) {
        if !self.is_outside(place, size) {
            let mut world = self.world.borrow_mut();
            world.write(&self.part, place, size, value);
        }
    }
}

impl Memory for Shared {
    fn read_8(&self, place: u64) -> u8 {
        self.read(place, 1).try_into().unwrap()
    }

    fn read_16(&self, place: u64) -> u16 {
        self.read(place, 2).try_into().unwrap()
    }

    fn read_32(&self, place: u64) -> u32 {
        self.read(place, 4).try_into().unwrap()
    }

    fn read_64(&self, place: u64) -> u64 {
        self.read(place, 8)
    }

    fn write_8(&self, place: u64, value: u8) {
        self.write(place, 1, value.into());
    }

    fn write_16(&self, place: u64, value: u16) {
        self.write(place, 2, value.into());
    }

    fn write_32(&self, place: u64, value: u32) {
        self.write(place, 4, value.into());
    }

    fn write_64(&self, place: u64, value: u64) {
        self.write(place, 8, value);
    }
}

impl Simulated {
    pub(super) fn new() -> Self {
        Self(Rc::new(RefCell::new(World::new())))
    }

    fn shared(&self, part: Part, size: u64) -> Shared {
        Shared {
            world: Rc::clone(&self.0),
            part,
            size,
        }
    }

    /// Starts the driver.
    pub(super) fn start(&self) -> Result<Disk<Self>, DriverError> {
        Disk::start(self.clone())
    }

    /// Makes memory that a message can give. Its index is the number.
    pub(super) fn memory(&self, number: u8, contents: Vec<u8>, permits_write: bool) -> Index {
        let mut world = self.0.borrow_mut();
        world.memory.insert(number, (contents, permits_write));
        Index::new(number).unwrap()
    }
}

impl Machine for Simulated {
    type Memory = Shared;

    fn device_list(&mut self) -> Result<Shared, CallError> {
        Ok(self.shared(Part::List, 32 * 0x8000))
    }

    fn registers(&mut self, place: Place) -> Result<Shared, CallError> {
        let Place { address, size } = place;
        let part = match address {
            TABLE => Part::Table,
            REGISTERS => Part::Common,
            _ if address == REGISTERS + 0x2000 => Part::Values,
            _ if address == REGISTERS + 0x3000 => Part::Notify,
            _ => return Err(CallError::BadArgument),
        };
        Ok(self.shared(part, size))
    }

    fn memory_for_device(&mut self, size: u64) -> Result<(Shared, u64), CallError> {
        assert!(size.is_multiple_of(4096));
        let mut world = self.0.borrow_mut();
        let start = world.free;
        let end = start + usize::try_from(size).unwrap();
        world.free = end;
        world.normal[start..end].fill(0);
        drop(world);
        let address = NORMAL + u64::try_from(start).unwrap();
        Ok((self.shared(Part::Normal(start), size), address))
    }

    fn interrupt(&mut self) -> Result<(u64, u64), CallError> {
        Ok(INTERRUPT)
    }

    fn wait(&mut self) -> Result<(), CallError> {
        let mut world = self.0.borrow_mut();
        if world.old_interrupts != 0 {
            world.old_interrupts -= 1;
            return Ok(());
        }
        if world.has_request {
            world.has_request = false;
            if world.stops {
                world.common[20] |= 0x40;
            } else {
                world.work();
                if world.stops_after {
                    world.common[20] |= 0x40;
                }
            }
            world.interrupt = world.can_interrupt();
        }
        let interrupt = core::mem::take(&mut world.interrupt);
        assert!(
            interrupt,
            "no interrupt comes, so the driver waits for ever"
        );
        Ok(())
    }
}

impl MemoryOfMessage for Simulated {
    fn use_memory(
        &mut self,
        memory: Index,
        size: u64,
        usage: Use,
        work: impl FnOnce(&Shared),
    ) -> Result<(), CallError> {
        let world = self.0.borrow();
        let found = world.memory.get(&memory.number());
        let (contents, permits_write) = found.ok_or(CallError::NoAccess)?;
        if usage == Use::ReadWrite && !permits_write {
            return Err(CallError::NoAccess);
        }
        if u64::try_from(contents.len()).unwrap() < size {
            return Err(CallError::BadArgument);
        }
        drop(world);
        work(&self.shared(Part::Message(memory.number()), size));
        Ok(())
    }
}

/// Sends a message to the driver, and returns its result. The driver must not
/// stop, and it must give the memory back.
pub(super) fn send(
    disk: &mut Disk<Simulated>,
    request: Request,
    access: Option<Index>,
) -> Result<u64, DiskError> {
    let message = Message {
        numbers: request.numbers(),
        access,
    };
    let answer = disk.answer(message).unwrap();
    assert_eq!(answer.access, access, "the sender gets its memory back");
    disk::result(answer.numbers)
}
