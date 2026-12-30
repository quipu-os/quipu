// SPDX-License-Identifier: GPL-3.0-or-later

//! What the logic of the kernel needs from the machine.

use core::ops::Range;

use crate::memory::ProgramId;
use crate::pages::Page;

/// The machine. The kernel has one for the real processor, and the tests have a
/// simulated one.
pub trait Machine {
    /// Reads one of the 512 numbers in a page.
    fn read(&self, page: Page, index: u64) -> u64;

    /// Writes one of the 512 numbers in a page.
    fn write(&mut self, page: Page, index: u64, value: u64);

    /// Fills a page with zeros.
    fn clear(&mut self, page: Page);

    /// Copies `size` bytes. Each place is a page and a distance from its start,
    /// and the bytes must be fully in the page.
    fn copy(&mut self, from: (Page, u64), to: (Page, u64), size: u64);

    /// Reads bytes that are fully in the page, from this distance.
    fn read_bytes(&self, page: Page, offset: u64, bytes: &mut [u8]);

    /// Stops the use of a memory map, because its tables will be free. `top` is
    /// its top table.
    fn leave_map(&mut self, top: Page);

    /// Removes one address of the program that runs from the address cache of
    /// the processor.
    fn forget_address(&mut self, address: u64);

    /// Returns the physical addresses of the list of devices (PCI).
    fn device_list(&self) -> Option<Range<u64>>;

    /// Returns if these physical addresses can belong to a device. The memory of
    /// the machine does not.
    fn is_device(&self, addresses: &Range<u64>) -> bool;

    /// Returns the address and the value that a device writes for the interrupt
    /// with this number.
    fn interrupt_message(&self, number: usize) -> (u64, u64);

    /// Writes one line of a program to the log.
    fn log(&mut self, program: ProgramId, text: &str);
}
