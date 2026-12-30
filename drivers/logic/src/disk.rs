// SPDX-License-Identifier: GPL-3.0-or-later

//! The driver of the virtio disk.

use messages::call::{CallError, Message, PAGE_SIZE, Use};
use messages::disk::{self, BLOCK_SIZE, DiskError, LARGEST_COUNT, Request};

use crate::machine::{Machine, Memory, MemoryOfMessage};
use crate::virtio::{Buffer, DEVICE_MEMORY, Device, DriverError, Kind};

/// The disk must have a flush. Without it, nobody knows when data is safe.
const DISK: Kind = Kind {
    // The second one is a disk that also works with drivers from before
    // version 1.
    numbers: &[0x1042_1af4, 0x1001_1af4],
    features: 1 << 9,
};

/// The place of the size of the disk in the registers. It counts sectors.
const SIZE: u64 = 0;
const SECTOR_SIZE: u64 = 512;
const SECTORS_IN_BLOCK: u64 = BLOCK_SIZE / SECTOR_SIZE;

/// The places in the memory that the driver shares with the device. The head and
/// the result of a request are in the page of the queue.
const HEAD: u64 = DEVICE_MEMORY;
const HEAD_SIZE: u32 = 16;
const RESULT: u64 = HEAD + 16;
const DATA: u64 = PAGE_SIZE;
const DATA_SIZE: u64 = LARGEST_COUNT * BLOCK_SIZE;
const _: () = assert!(RESULT < DATA, "the first page has no place for the result");

/// The kinds of requests.
const READ: u32 = 0;
const WRITE: u32 = 1;
const FLUSH: u32 = 4;

/// The results of a request: good, an error of the disk, not possible.
const GOOD: u8 = 0;
const FAILED: u8 = 1;
const NOT_POSSIBLE: u8 = 2;
/// The device never writes this number.
const NO_RESULT: u8 = 0xff;

/// Why a request has no good result.
enum Stop {
    /// The sender of the message gets this error.
    Answer(DiskError),
    /// The driver cannot continue.
    Driver(DriverError),
}

impl From<DiskError> for Stop {
    fn from(error: DiskError) -> Self {
        Self::Answer(error)
    }
}

impl From<DriverError> for Stop {
    fn from(error: DriverError) -> Self {
        Self::Driver(error)
    }
}

/// The disk.
pub struct Disk<M: Machine> {
    device: Device<M>,
    /// The memory that the driver shares with the device.
    memory: M::Memory,
    /// Its physical address.
    address: u64,
    blocks: u64,
}

impl<M: MemoryOfMessage> Disk<M> {
    /// Finds the disk and starts it. This does not change the data on the disk.
    ///
    /// # Errors
    ///
    /// Returns an error when there is no disk, or when it is not possible to use
    /// it.
    pub fn start(mut machine: M) -> Result<Self, DriverError> {
        let (memory, address) = machine.memory_for_device(DATA.saturating_add(DATA_SIZE))?;
        let device = Device::start(machine, DISK, memory.clone(), address)?;
        let blocks = device.read_64(SIZE)? / SECTORS_IN_BLOCK;
        Ok(Self {
            device,
            memory,
            address,
            blocks,
        })
    }

    /// Returns the number of blocks on the disk.
    #[must_use]
    pub const fn blocks(&self) -> u64 {
        self.blocks
    }

    /// Does what a message says, and returns the answer.
    ///
    /// # Errors
    ///
    /// Returns an error when the device does not work any more. The driver must
    /// then stop, because the device can still use the memory of the driver.
    pub fn answer(&mut self, message: Message) -> Result<Message, DriverError> {
        let result = match self.work(message) {
            Ok(value) => Ok(value),
            Err(Stop::Answer(error)) => Err(error),
            Err(Stop::Driver(error)) => return Err(error),
        };
        Ok(Message {
            numbers: disk::answer(result),
            access: message.access,
        })
    }

    fn work(&mut self, message: Message) -> Result<u64, Stop> {
        match Request::from_numbers(message.numbers)? {
            Request::Blocks => return Ok(self.blocks),
            Request::Read { first, count } => {
                let (sector, size) = self.check(first, count)?;
                let access = message.access.ok_or(DiskError::BadMemory)?;
                self.request(READ, sector, Some(self.data(size, true)))?;
                let data = self.memory.clone();
                let result =
                    self.device
                        .machine()
                        .use_memory(access, size, Use::ReadWrite, |target| {
                            copy(&data, DATA, target, 0, size);
                        });
                result.map_err(bad_memory)?;
            }
            Request::Write { first, count } => {
                let (sector, size) = self.check(first, count)?;
                let access = message.access.ok_or(DiskError::BadMemory)?;
                let data = self.memory.clone();
                let result = self
                    .device
                    .machine()
                    .use_memory(access, size, Use::Read, |source| {
                        copy(source, 0, &data, DATA, size);
                    });
                result.map_err(bad_memory)?;
                self.request(WRITE, sector, Some(self.data(size, false)))?;
            }
            Request::Flush => self.request(FLUSH, 0, None)?,
        }
        Ok(0)
    }

    /// Checks that all blocks are on the disk. Returns the first sector and the
    /// size in bytes.
    fn check(&self, first: u64, count: u64) -> Result<(u64, u64), DiskError> {
        let end = first.checked_add(count).ok_or(DiskError::BadBlocks)?;
        if count == 0 || count > LARGEST_COUNT || end > self.blocks {
            return Err(DiskError::BadBlocks);
        }
        Ok((
            first.saturating_mul(SECTORS_IN_BLOCK),
            count.saturating_mul(BLOCK_SIZE),
        ))
    }

    /// Returns the buffer for the data.
    fn data(&self, size: u64, device_writes: bool) -> Buffer {
        Buffer {
            address: self.address.saturating_add(DATA),
            // `check` permits only 1 MiB.
            size: u32::try_from(size).unwrap_or(0),
            device_writes,
        }
    }

    fn request(&mut self, kind: u32, sector: u64, data: Option<Buffer>) -> Result<(), Stop> {
        self.memory.write_32(HEAD, kind);
        self.memory.write_32(HEAD.saturating_add(4), 0);
        self.memory.write_64(HEAD.saturating_add(8), sector);
        self.memory.write_8(RESULT, NO_RESULT);
        let head = Buffer {
            address: self.address.saturating_add(HEAD),
            size: HEAD_SIZE,
            device_writes: false,
        };
        let result = Buffer {
            address: self.address.saturating_add(RESULT),
            size: 1,
            device_writes: true,
        };
        match data {
            Some(data) => self.device.request([head, data, result])?,
            None => self.device.request([head, result])?,
        }
        match self.memory.read_8(RESULT) {
            GOOD => Ok(()),
            FAILED | NOT_POSSIBLE => Err(DiskError::Failed.into()),
            _ => Err(DriverError::BrokenDevice.into()),
        }
    }
}

/// The memory comes from the sender of the message, and the driver needs no new
/// memory to use it. So an error of the kernel is an error of the sender.
const fn bad_memory(_: CallError) -> DiskError {
    DiskError::BadMemory
}

fn copy<M: Memory>(source: &M, from: u64, target: &M, to: u64, size: u64) {
    for place in (0..size).step_by(8) {
        let value = source.read_64(from.saturating_add(place));
        target.write_64(to.saturating_add(place), value);
    }
}
