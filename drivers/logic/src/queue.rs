// SPDX-License-Identifier: GPL-3.0-or-later

//! The queue between a driver and a virtio device ("split virtqueue").
//!
//! The driver writes a list of buffers and adds the list to the first ring. The
//! device does the work and adds the list to the second ring. This queue has
//! only one list at a time.

use crate::machine::Memory;
use crate::virtio::DriverError;

/// The number of buffers in the queue. The device permits only a power of 2.
pub(crate) const BUFFERS: u16 = 4;
/// The size of the queue in bytes.
pub(crate) const QUEUE_SIZE: u64 = 256;

/// The places of the three parts ("descriptor table", "available ring", "used
/// ring"). They are correct for 4 buffers.
pub(crate) const LIST: u64 = 0;
pub(crate) const TO_DEVICE: u64 = 64;
pub(crate) const FROM_DEVICE: u64 = 128;

/// The marks of a buffer: there is a next one, and the device writes to it.
const HAS_NEXT: u16 = 1;
const DEVICE_WRITES: u16 = 2;

/// One piece of memory for a request.
#[derive(Clone, Copy, Debug)]
pub struct Buffer {
    /// The physical address.
    pub address: u64,
    /// The size in bytes.
    pub size: u32,
    /// The device writes to the memory. Otherwise, it only reads.
    pub device_writes: bool,
}

pub(crate) struct Queue<M> {
    memory: M,
    /// The number of lists that the driver gave to the device. After the
    /// largest number comes 0.
    given: u16,
}

impl<M: Memory> Queue<M> {
    /// Makes a queue at the start of the memory, which contains zeros.
    pub(crate) const fn new(memory: M) -> Self {
        Self { memory, given: 0 }
    }

    /// Gives a list of buffers to the device. The device must not have one now.
    pub(crate) fn give<const COUNT: usize>(&mut self, buffers: [Buffer; COUNT]) {
        const { assert!(COUNT <= 4, "the queue has 4 buffers") }
        let mut rest = buffers.iter().zip((LIST..).step_by(16)).zip(1..).peekable();
        while let Some(((buffer, place), next)) = rest.next() {
            let has_next = if rest.peek().is_some() { HAS_NEXT } else { 0 };
            let writes = if buffer.device_writes {
                DEVICE_WRITES
            } else {
                0
            };
            self.memory.write_64(place, buffer.address);
            self.memory.write_32(place.saturating_add(8), buffer.size);
            self.memory
                .write_16(place.saturating_add(12), has_next | writes);
            self.memory.write_16(place.saturating_add(14), next);
        }
        // The list always starts at the buffer 0.
        let place = u64::from(self.given % BUFFERS).saturating_mul(2);
        let ring = TO_DEVICE.saturating_add(4);
        self.memory.write_16(ring.saturating_add(place), 0);
        // This write comes last, because the device can then use the list.
        self.given = self.given.wrapping_add(1);
        self.memory
            .write_16(TO_DEVICE.saturating_add(2), self.given);
    }

    /// Returns if the device completed the list.
    pub(crate) fn is_complete(&self) -> Result<bool, DriverError> {
        let before = self.given.wrapping_sub(1);
        let completed = self.memory.read_16(FROM_DEVICE.saturating_add(2));
        if completed == before {
            return Ok(false);
        }
        let place = u64::from(before % BUFFERS).saturating_mul(8);
        let ring = FROM_DEVICE.saturating_add(4);
        let first = self.memory.read_32(ring.saturating_add(place));
        if completed == self.given && first == 0 {
            Ok(true)
        } else {
            Err(DriverError::BrokenDevice)
        }
    }
}
