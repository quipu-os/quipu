// SPDX-License-Identifier: GPL-3.0-or-later

//! What a driver needs from the machine.

use messages::call::{CallError, Index, PAGE_SIZE, Use};

/// Memory that a device or a different program can read or change at any time:
/// the registers of a device, or normal memory that they share.
///
/// `place` is the distance in bytes from the start. It is a multiple of the size
/// of the number. Each call does exactly one read or write of this size. All
/// reads stay in their order, and all writes too. A copy uses the same memory.
///
/// A place outside of the memory works as an address on the bus where no device
/// answers: a read gives only ones, and a write does nothing.
pub trait Memory: Clone {
    /// Reads 1 byte.
    fn read_8(&self, place: u64) -> u8;
    /// Reads 2 bytes.
    fn read_16(&self, place: u64) -> u16;
    /// Reads 4 bytes.
    fn read_32(&self, place: u64) -> u32;
    /// Reads 8 bytes. The registers of a device do not permit this.
    fn read_64(&self, place: u64) -> u64;
    /// Writes 1 byte.
    fn write_8(&self, place: u64, value: u8);
    /// Writes 2 bytes.
    fn write_16(&self, place: u64, value: u16);
    /// Writes 4 bytes.
    fn write_32(&self, place: u64, value: u32);
    /// Writes 8 bytes. The registers of a device do not permit this.
    fn write_64(&self, place: u64, value: u64);
}

/// The place of the registers of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// The physical address of the first byte.
    pub address: u64,
    /// The size in bytes.
    pub size: u64,
}

impl Place {
    /// Returns the full pages that contain the registers, and the distance of
    /// the first register from the start of these pages. The kernel gives only
    /// full pages. Returns `None` when a number is too large.
    #[must_use]
    pub fn pages(self) -> Option<(Self, u64)> {
        let distance = self.address % PAGE_SIZE;
        let size = self.size.checked_add(distance)?;
        let pages = Self {
            address: self.address.checked_sub(distance)?,
            size: size.checked_next_multiple_of(PAGE_SIZE)?,
        };
        Some((pages, distance))
    }
}

/// What each driver needs from the machine.
pub trait Machine {
    /// The type of the memory.
    type Memory: Memory;

    /// Returns the settings of all devices on the first PCI bus. Each device has
    /// 32 KiB, and the first 4 KiB of them are for its function 0.
    ///
    /// # Errors
    ///
    /// Returns the error of the kernel.
    fn device_list(&mut self) -> Result<Self::Memory, CallError>;

    /// Returns the registers of a device.
    ///
    /// # Errors
    ///
    /// Returns the error of the kernel, for example when the place is not one
    /// of a device.
    fn registers(&mut self, place: Place) -> Result<Self::Memory, CallError>;

    /// Returns new memory that a device can use too, and its physical address.
    /// It contains zeros. `size` is a multiple of the size of a page.
    ///
    /// # Errors
    ///
    /// Returns the error of the kernel.
    fn memory_for_device(&mut self, size: u64) -> Result<(Self::Memory, u64), CallError>;

    /// Makes the interrupt for [`wait`](Machine::wait). Returns the address and
    /// the value that the device must write to send it.
    ///
    /// # Errors
    ///
    /// Returns the error of the kernel.
    fn interrupt(&mut self) -> Result<(u64, u64), CallError>;

    /// Waits until the interrupt came. An interrupt that came before the call
    /// also counts, and more than one of them count as one.
    ///
    /// # Errors
    ///
    /// Returns the error of the kernel.
    fn wait(&mut self) -> Result<(), CallError>;
}

/// What a driver needs that gets memory in a message.
pub trait MemoryOfMessage: Machine {
    /// Lets `work` use the first `size` bytes of the memory. `work` must not
    /// keep a copy of it.
    ///
    /// # Errors
    ///
    /// Returns the error of the kernel when the access is not one to memory,
    /// when the memory is too small, or when it does not permit this use.
    fn use_memory(
        &mut self,
        memory: Index,
        size: u64,
        usage: Use,
        work: impl FnOnce(&Self::Memory),
    ) -> Result<(), CallError>;
}
