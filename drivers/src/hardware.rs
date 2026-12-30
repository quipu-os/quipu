// SPDX-License-Identifier: GPL-3.0-or-later

//! The machine of a driver: its parts come from kernel calls.

#![expect(
    unsafe_code,
    reason = "a driver uses the registers and the memory of its device"
)]

use core::ptr;

use driver_logic::machine::{Machine, Memory, MemoryOfMessage, Place};
use program::messages::call::{CallError, Index, PAGE_SIZE, Use};
use program::{
    access_drop, interrupt_new, memory_device, memory_map, memory_new, memory_new_for_device,
    memory_unmap, port_new, receive,
};

/// The address for the memory of a message. The program file is far below it.
const OF_MESSAGE: u64 = 0x1000_0000;
/// The first address for all other memory. It stays there until the driver
/// stops.
const FIRST_FREE: u64 = 0x2000_0000;

/// The size of the settings of one PCI bus.
const BUS_SIZE: u64 = 1 << 20;

/// The machine of one driver.
pub struct Hardware {
    device_right: Index,
    /// Only the interrupt of the device sends notices to this port.
    interrupts: Index,
    /// The next address that no memory uses.
    free: u64,
}

/// Memory at an address of this program.
#[derive(Clone)]
pub struct Shared {
    address: u64,
    size: u64,
}

impl Hardware {
    /// Makes the machine for the driver with this device right.
    ///
    /// After this, the driver needs no new memory to use the memory of a
    /// message. Thus it also works when no memory is free.
    ///
    /// # Errors
    ///
    /// Returns the error of the kernel.
    pub fn new(device_right: Index) -> Result<Self, CallError> {
        let mut hardware = Self {
            device_right,
            interrupts: port_new()?,
            free: FIRST_FREE,
        };
        // The kernel makes its table for these addresses at the first use, and
        // keeps it. One table is sufficient for 2 MiB, and a message has 1 MiB
        // or less.
        let page = memory_new(PAGE_SIZE)?;
        hardware.use_memory(page, PAGE_SIZE, Use::Read, |_| ())?;
        access_drop(page)?;
        Ok(hardware)
    }

    /// Puts memory at a new address. `size` is a multiple of the size of a page.
    fn map(&mut self, memory: Index, size: u64) -> Result<Shared, CallError> {
        let address = self.free;
        // An empty page comes between two pieces of memory.
        let next = address.checked_add(size);
        let next = next.and_then(|next| next.checked_add(PAGE_SIZE));
        self.free = next.ok_or(CallError::BadArgument)?;
        // SAFETY: No other code uses the address, and `Shared` uses the memory
        // only with volatile operations.
        unsafe { memory_map(memory, address, 0, size, Use::ReadWrite) }?;
        Ok(Shared { address, size })
    }
}

impl Machine for Hardware {
    type Memory = Shared;

    fn device_list(&mut self) -> Result<Shared, CallError> {
        let (list, size) = memory_device(self.device_right, 0, 0)?;
        self.map(list, size.min(BUS_SIZE))
    }

    fn registers(&mut self, place: Place) -> Result<Shared, CallError> {
        let (pages, distance) = place.pages().ok_or(CallError::BadArgument)?;
        let (memory, _) = memory_device(self.device_right, pages.address, pages.size)?;
        let pages = self.map(memory, pages.size)?;
        Ok(Shared {
            address: pages.address.saturating_add(distance),
            size: place.size,
        })
    }

    fn memory_for_device(&mut self, size: u64) -> Result<(Shared, u64), CallError> {
        let (memory, address) = memory_new_for_device(self.device_right, size)?;
        Ok((self.map(memory, size)?, address))
    }

    fn interrupt(&mut self) -> Result<(u64, u64), CallError> {
        interrupt_new(self.device_right, self.interrupts, 0)
    }

    fn wait(&mut self) -> Result<(), CallError> {
        receive(self.interrupts, None).map(drop)
    }
}

impl MemoryOfMessage for Hardware {
    fn use_memory(
        &mut self,
        memory: Index,
        size: u64,
        usage: Use,
        work: impl FnOnce(&Shared),
    ) -> Result<(), CallError> {
        let address = OF_MESSAGE;
        // SAFETY: Only this function uses the address, and `Shared` uses the
        // memory only with volatile operations.
        unsafe { memory_map(memory, address, 0, size, usage) }?;
        work(&Shared { address, size });
        // SAFETY: `work` keeps no copy. With a copy, a later use would stop the
        // driver or read the memory of a later message, and that memory is
        // never a part of the memory of Rust.
        unsafe { memory_unmap(address, size) }
    }
}

impl Shared {
    /// Returns the pointer to a number, or `None` when it is outside of the
    /// memory.
    fn pointer<T>(&self, place: u64) -> Option<*mut T> {
        let size = u64::try_from(size_of::<T>()).ok()?;
        let end = place.checked_add(size)?;
        if !place.is_multiple_of(size) || end > self.size {
            return None;
        }
        let address = usize::try_from(self.address.checked_add(place)?).ok()?;
        let pointer: *mut T = ptr::with_exposed_provenance_mut(address);
        pointer.is_aligned().then_some(pointer)
    }

    /// Reads a number, or returns `outside`.
    fn read<T: Copy>(&self, place: u64, outside: T) -> T {
        self.pointer::<T>(place).map_or(outside, |pointer| {
            // SAFETY: `pointer` checked the place, and the memory stays there.
            // `T` is a number, so all bits are correct.
            unsafe { pointer.read_volatile() }
        })
    }

    fn write<T: Copy>(&self, place: u64, value: T) {
        if let Some(pointer) = self.pointer::<T>(place) {
            // SAFETY: `pointer` checked the place, and the memory stays there.
            // Only this driver uses the device, and Rust has no reference to
            // this memory.
            unsafe { pointer.write_volatile(value) }
        }
    }
}

impl Memory for Shared {
    fn read_8(&self, place: u64) -> u8 {
        self.read(place, u8::MAX)
    }

    fn read_16(&self, place: u64) -> u16 {
        self.read(place, u16::MAX)
    }

    fn read_32(&self, place: u64) -> u32 {
        self.read(place, u32::MAX)
    }

    fn read_64(&self, place: u64) -> u64 {
        self.read(place, u64::MAX)
    }

    fn write_8(&self, place: u64, value: u8) {
        self.write(place, value);
    }

    fn write_16(&self, place: u64, value: u16) {
        self.write(place, value);
    }

    fn write_32(&self, place: u64, value: u32) {
        self.write(place, value);
    }

    fn write_64(&self, place: u64, value: u64) {
        self.write(place, value);
    }
}
