// SPDX-License-Identifier: GPL-3.0-or-later

//! A virtio device on the PCI bus.

use core::fmt::{Display, Formatter, Result as FormatResult};

use messages::call::CallError;

use crate::machine::{Machine, Memory, Place};
use crate::pci::{Capability, Settings, halves};
pub use crate::queue::Buffer;
use crate::queue::{BUFFERS, FROM_DEVICE, LIST, QUEUE_SIZE, Queue, TO_DEVICE};

/// The size of the memory that [`Device::start`] uses.
pub const DEVICE_MEMORY: u64 = QUEUE_SIZE;

/// The capability that says where the registers of virtio are.
const VIRTIO_PART: u8 = 0x09;
/// The kinds of registers.
const COMMON: u8 = 1;
const NOTIFY: u8 = 2;
const VALUES: u8 = 4;
/// The size of the common registers.
const COMMON_SIZE: u32 = 56;

/// The common registers.
const OFFERED_SELECT: u64 = 0;
const OFFERED: u64 = 4;
const ACCEPTED_SELECT: u64 = 8;
const ACCEPTED: u64 = 12;
const CHANGE_INTERRUPT: u64 = 16;
const STATE: u64 = 20;
const VERSION_OF_VALUES: u64 = 21;
const QUEUE_SELECT: u64 = 22;
const QUEUE_BUFFERS: u64 = 24;
const QUEUE_INTERRUPT: u64 = 26;
const QUEUE_ON: u64 = 28;
const QUEUE_NOTIFY: u64 = 30;
const QUEUE_LIST: u64 = 32;
const QUEUE_TO_DEVICE: u64 = 40;
const QUEUE_FROM_DEVICE: u64 = 48;

/// The bits of the state. The driver adds the first four in this order.
const FOUND: u8 = 1;
const HAS_DRIVER: u8 = 2;
const RUNS: u8 = 4;
const FEATURES_OK: u8 = 8;
/// The device had an error and does nothing until its next start.
const NEEDS_RESET: u8 = 0x40;

/// The feature of each device that follows version 1 of the standard.
const VERSION_1: u64 = 1 << 32;

/// The largest number of reads for a register that changes. A device needs far
/// fewer.
const TRIES: u32 = 100_000;

/// The type of a device, and what the driver needs from it.
#[derive(Clone, Copy, Debug)]
pub struct Kind {
    /// The numbers on the PCI bus. The low half is the manufacturer.
    pub numbers: &'static [u32],
    /// The bits of the features that the device must have. The driver uses only
    /// these features.
    pub features: u64,
}

/// A driver cannot do its work any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriverError {
    /// There is no such device.
    NoDevice,
    /// The device does not say where the registers of virtio 1 are.
    NoRegisters,
    /// The device does not start again.
    NoReset,
    /// The device does not have a feature that the driver needs.
    NoFeature,
    /// The device has no queue for the driver.
    NoQueue,
    /// The device cannot send an interrupt for the queue.
    NoInterrupt,
    /// The device does not follow the rules of virtio, or it stopped because of
    /// an error.
    BrokenDevice,
    /// A kernel call gave an error.
    Kernel(CallError),
}

impl core::error::Error for DriverError {}

impl From<CallError> for DriverError {
    fn from(error: CallError) -> Self {
        Self::Kernel(error)
    }
}

impl Display for DriverError {
    fn fmt(&self, formatter: &mut Formatter) -> FormatResult {
        formatter.write_str(match self {
            Self::NoDevice => "there is no such device",
            Self::NoRegisters => "the device has no registers for virtio 1",
            Self::NoReset => "the device does not start again",
            Self::NoFeature => "the device does not have a feature that the driver needs",
            Self::NoQueue => "the device has no queue for the driver",
            Self::NoInterrupt => "the device cannot send an interrupt",
            Self::BrokenDevice => "the device stopped or does not follow the rules of virtio",
            Self::Kernel(error) => return write!(formatter, "a kernel call failed: {error}"),
        })
    }
}

/// The places of the registers.
struct Parts {
    common: Place,
    notify: Place,
    /// The distance between the notify registers of two queues.
    notify_distance: u32,
    values: Place,
}

/// A device that runs. It has one queue.
pub struct Device<M: Machine> {
    machine: M,
    common: M::Memory,
    notify: M::Memory,
    /// The place of the register that tells the device about a new list.
    notify_place: u64,
    /// The registers for this type of device.
    values: M::Memory,
    values_size: u64,
    queue: Queue<M::Memory>,
}

impl<M: Machine> Device<M> {
    /// Finds the device and starts it.
    ///
    /// The first [`DEVICE_MEMORY`] bytes of the memory are for the queue. The
    /// address is its physical address.
    ///
    /// # Errors
    ///
    /// Returns an error when there is no device of this kind, or when it is not
    /// possible to use it.
    pub fn start(
        mut machine: M,
        kind: Kind,
        memory: M::Memory,
        address: u64,
    ) -> Result<Self, DriverError> {
        let list = machine.device_list()?;
        let settings = Settings::find(list, kind.numbers).ok_or(DriverError::NoDevice)?;
        let parts = parts(&settings).ok_or(DriverError::NoRegisters)?;
        let (capability, table) = settings.interrupts().ok_or(DriverError::NoInterrupt)?;
        let common = machine.registers(parts.common)?;
        let notify = machine.registers(parts.notify)?;
        let values = machine.registers(parts.values)?;
        let table = machine.registers(table)?;

        // The firmware can have used the device. Without this reset, the device
        // could still write to the memory that the firmware gave to it.
        settings.permit_registers();
        reset(&common)?;
        settings.permit_memory();
        settings.turn_on_interrupts(capability, &table, machine.interrupt()?);

        common.write_8(STATE, FOUND);
        common.write_8(STATE, FOUND | HAS_DRIVER);
        select_features(&common, kind.features)?;
        let number = start_queue(&common, address)?;
        let notify_place = u64::from(number).saturating_mul(parts.notify_distance.into());
        // The register has 2 bytes.
        let end = notify_place.saturating_add(2);
        if !notify_place.is_multiple_of(2) || end > parts.notify.size {
            return Err(DriverError::NoRegisters);
        }
        common.write_8(STATE, FOUND | HAS_DRIVER | FEATURES_OK | RUNS);
        Ok(Self {
            machine,
            common,
            notify,
            notify_place,
            values,
            values_size: parts.values.size,
            queue: Queue::new(memory),
        })
    }

    /// Returns the machine.
    pub const fn machine(&mut self) -> &mut M {
        &mut self.machine
    }

    /// Reads a number of 8 bytes from the registers for this type of device.
    ///
    /// # Errors
    ///
    /// Returns an error when the device does not have the number, or when the
    /// number changes all the time.
    pub fn read_64(&self, place: u64) -> Result<u64, DriverError> {
        if place.saturating_add(8) > self.values_size {
            return Err(DriverError::NoRegisters);
        }
        for _ in 0..TRIES {
            let before = self.common.read_8(VERSION_OF_VALUES);
            let low = self.values.read_32(place);
            let high = self.values.read_32(place.saturating_add(4));
            // The number can change between the two reads.
            if self.common.read_8(VERSION_OF_VALUES) == before {
                return Ok(u64::from(high) << 32 | u64::from(low));
            }
        }
        Err(DriverError::BrokenDevice)
    }

    /// Gives a list of buffers to the device, and waits until it completed the
    /// request.
    ///
    /// # Errors
    ///
    /// Returns an error when the device stopped, or when it answers with a wrong
    /// list. The device can then still use the buffers.
    pub fn request<const COUNT: usize>(
        &mut self,
        buffers: [Buffer; COUNT],
    ) -> Result<(), DriverError> {
        // When the device stopped before this request, no new interrupt comes.
        self.check_state()?;
        self.queue.give(buffers);
        // The value is the number of the queue.
        self.notify.write_16(self.notify_place, 0);
        while !self.queue.is_complete()? {
            self.machine.wait()?;
            // An interrupt without a complete list can be an old one, or the
            // device tells that it stopped.
            if !self.queue.is_complete()? {
                self.check_state()?;
            }
        }
        Ok(())
    }

    /// Returns an error when the device stopped because of an error.
    fn check_state(&self) -> Result<(), DriverError> {
        if self.common.read_8(STATE) & NEEDS_RESET == 0 {
            Ok(())
        } else {
            Err(DriverError::BrokenDevice)
        }
    }
}

fn parts(settings: &Settings<impl Memory>) -> Option<Parts> {
    let find = |kind| {
        let mut all = settings.capabilities();
        // The device can offer one part at different places. The first one is
        // the best one that the driver can use.
        all.find_map(|capability| part(settings, capability, kind))
    };
    let (common, _) = find(COMMON)?;
    let (notify, capability) = find(NOTIFY)?;
    let (values, _) = find(VALUES)?;
    Some(Parts {
        common,
        notify,
        notify_distance: settings.read(capability.place.saturating_add(16)),
        values,
    })
}

/// Returns the place of one kind of registers, when the capability has it.
fn part(
    settings: &Settings<impl Memory>,
    capability: Capability,
    kind: u8,
) -> Option<(Place, Capability)> {
    let read = |place| settings.read(capability.place.saturating_add(place));
    let [_, _, _, found] = read(0).to_le_bytes();
    if capability.kind != VIRTIO_PART || found != kind {
        return None;
    }
    let [number, ..] = read(4).to_le_bytes();
    let size = read(12);
    if size == 0 || kind == COMMON && size < COMMON_SIZE {
        return None;
    }
    let place = settings.place(number.into(), read(8), size.into())?;
    Some((place, capability))
}

fn reset(common: &impl Memory) -> Result<(), DriverError> {
    common.write_8(STATE, 0);
    // The device is ready again when the state is 0.
    let mut states = (0..TRIES).map(|_| common.read_8(STATE));
    if states.any(|state| state == 0) {
        Ok(())
    } else {
        Err(DriverError::NoReset)
    }
}

fn select_features(common: &impl Memory, features: u64) -> Result<(), DriverError> {
    let features = features | VERSION_1;
    for (select, wanted) in (0..).zip(halves(features)) {
        common.write_32(OFFERED_SELECT, select);
        if common.read_32(OFFERED) & wanted != wanted {
            return Err(DriverError::NoFeature);
        }
        common.write_32(ACCEPTED_SELECT, select);
        common.write_32(ACCEPTED, wanted);
    }
    common.write_8(STATE, FOUND | HAS_DRIVER | FEATURES_OK);
    // The device removes the bit when it cannot work with these features.
    if common.read_8(STATE) & FEATURES_OK == 0 {
        return Err(DriverError::NoFeature);
    }
    Ok(())
}

/// Starts the first queue at a physical address. Returns the number of its
/// notify register.
fn start_queue(common: &impl Memory, address: u64) -> Result<u16, DriverError> {
    common.write_16(QUEUE_SELECT, 0);
    if common.read_16(QUEUE_BUFFERS) < BUFFERS {
        return Err(DriverError::NoQueue);
    }
    common.write_16(QUEUE_BUFFERS, BUFFERS);
    // Both use the first interrupt. A device without a place for it gives a
    // different number back.
    for place in [CHANGE_INTERRUPT, QUEUE_INTERRUPT] {
        common.write_16(place, 0);
        if common.read_16(place) != 0 {
            return Err(DriverError::NoInterrupt);
        }
    }
    for (register, part) in [
        (QUEUE_LIST, LIST),
        (QUEUE_TO_DEVICE, TO_DEVICE),
        (QUEUE_FROM_DEVICE, FROM_DEVICE),
    ] {
        let [low, high] = halves(address.saturating_add(part));
        common.write_32(register, low);
        common.write_32(register.saturating_add(4), high);
    }
    common.write_16(QUEUE_ON, 1);
    Ok(common.read_16(QUEUE_NOTIFY))
}
