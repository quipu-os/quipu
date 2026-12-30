// SPDX-License-Identifier: GPL-3.0-or-later

//! The settings of a device on the PCI bus.

use crate::machine::{Memory, Place};

/// The distance between two devices in the list. A device has 8 functions with
/// 4 KiB each.
const DEVICE_SIZE: usize = 32 << 10;
const DEVICES: usize = 32;

/// The places of the settings that all devices have.
const COMMAND: u64 = 0x04;
const FIRST_ADDRESS: u64 = 0x10;
const FIRST_CAPABILITY: u64 = 0x34;

/// The bits of the command: the device answers at its addresses, and it can use
/// the memory of the machine.
const USE_REGISTERS: u32 = 1 << 1;
const USE_MEMORY: u32 = 1 << 2;
/// The bit of the state, which is above the command: there are capabilities.
const HAS_CAPABILITIES: u32 = 1 << 20;

/// The capability with the interrupts (MSI-X). Its first number also has the
/// bits to turn them on and to block all of them.
const INTERRUPTS: u8 = 0x11;
const INTERRUPTS_ON: u32 = 1 << 31;
const INTERRUPTS_BLOCKED: u32 = 1 << 30;
/// The size of one interrupt in the table.
const INTERRUPT_SIZE: u64 = 16;

/// The settings have 256 bytes for capabilities, and one has 4 bytes or more. A
/// longer list is a circle.
const CAPABILITIES: usize = 48;

/// The settings of one device.
pub(crate) struct Settings<M> {
    list: M,
    start: u64,
}

/// One entry in the list of capabilities. It says where a part of the device is.
#[derive(Clone, Copy)]
pub(crate) struct Capability {
    pub(crate) kind: u8,
    /// The distance from the start of the settings.
    pub(crate) place: u64,
}

impl<M: Memory> Settings<M> {
    /// Finds the first device with one of these numbers. The low half of a
    /// number is the manufacturer, and the high half is the type of the device.
    pub(crate) fn find(list: M, numbers: &[u32]) -> Option<Self> {
        let start = (0_u64..)
            .step_by(DEVICE_SIZE)
            .take(DEVICES)
            .find(|start| numbers.contains(&list.read_32(*start)))?;
        Some(Self { list, start })
    }

    pub(crate) fn read(&self, place: u64) -> u32 {
        self.list.read_32(self.start.saturating_add(place))
    }

    fn write(&self, place: u64, value: u32) {
        self.list.write_32(self.start.saturating_add(place), value);
    }

    /// Lets the device answer at its addresses.
    pub(crate) fn permit_registers(&self) {
        self.add_to_command(USE_REGISTERS);
    }

    /// Lets the device use the memory of the machine and send interrupts.
    pub(crate) fn permit_memory(&self) {
        self.add_to_command(USE_MEMORY);
    }

    fn add_to_command(&self, bit: u32) {
        // A 1 in the upper half would clear an error in the state.
        let command = self.read(COMMAND) & 0xffff;
        self.write(COMMAND, command | bit);
    }

    /// Returns all capabilities.
    pub(crate) fn capabilities(&self) -> impl Iterator<Item = Capability> {
        let has_some = self.read(COMMAND) & HAS_CAPABILITIES != 0;
        let mut next = if has_some {
            low_byte(self.read(FIRST_CAPABILITY))
        } else {
            0
        };
        let entries = core::iter::from_fn(move || {
            // The two low bits have no meaning.
            let place = u64::from(next & !0b11);
            if place == 0 {
                return None;
            }
            let head = self.read(place);
            next = low_byte(head >> 8);
            Some(Capability {
                kind: low_byte(head),
                place,
            })
        });
        entries.take(CAPABILITIES)
    }

    /// Returns the place of a part of the device. The number selects one of the
    /// 6 addresses of the device, and the part starts at `offset` from there.
    pub(crate) fn place(&self, number: u32, offset: u32, size: u64) -> Option<Place> {
        if number >= 6 {
            return None;
        }
        let place = FIRST_ADDRESS.checked_add(u64::from(number).checked_mul(4)?)?;
        let low = self.read(place);
        let high = match low & 0b111 {
            0b000 => 0,
            // An address of 64 bits uses two places.
            0b100 if number < 5 => self.read(place.checked_add(4)?),
            // The bit 0 is an address for the old instructions `in` and `out`.
            _ => return None,
        };
        let start = u64::from(high) << 32 | u64::from(low & !0b1111);
        if start == 0 {
            // The firmware did not give an address to the device.
            return None;
        }
        Some(Place {
            address: start.checked_add(offset.into())?,
            size,
        })
    }

    /// Returns the capability with the interrupts, and the place of the first
    /// interrupt in their table.
    pub(crate) fn interrupts(&self) -> Option<(Capability, Place)> {
        let mut all = self.capabilities();
        let found = all.find(|capability| capability.kind == INTERRUPTS)?;
        let table = self.read(found.place.checked_add(4)?);
        let place = self.place(table & 0b111, table & !0b111, INTERRUPT_SIZE)?;
        Some((found, place))
    }

    /// Writes the message of the first interrupt to its table, and turns the
    /// interrupts on.
    pub(crate) fn turn_on_interrupts(
        &self,
        capability: Capability,
        table: &M,
        (address, value): (u64, u64),
    ) {
        let [address_low, address_high] = halves(address);
        let [value, _] = halves(value);
        // The last number permits this interrupt.
        for (place, number) in [(0, address_low), (4, address_high), (8, value), (12, 0)] {
            table.write_32(place, number);
        }
        let head = self.read(capability.place);
        self.write(capability.place, head & !INTERRUPTS_BLOCKED | INTERRUPTS_ON);
    }
}

fn low_byte(number: u32) -> u8 {
    let [low, ..] = number.to_le_bytes();
    low
}

/// Returns the low and the high half.
pub(crate) fn halves(number: u64) -> [u32; 2] {
    // Each half has a place in 32 bits, so there is no error.
    [number & 0xffff_ffff, number >> 32].map(|half| u32::try_from(half).unwrap_or(0))
}
