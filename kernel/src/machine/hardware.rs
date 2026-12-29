// SPDX-License-Identifier: GPL-3.0-or-later

//! The real machine for the logic of the kernel.

use core::arch::x86_64::__cpuid;
use core::fmt::{Display, Formatter, Result as FormatResult, Write};
use core::ops::Range;

use kernel_logic::machine::Machine;
use kernel_logic::memory::ProgramId;
use kernel_logic::pages::Page;

use super::interrupts::FIRST_DEVICE;
use super::memory::Direct;
use super::processor::{forget_address, read_port_32, write_port_32};
use super::protection::Maps;
use super::serial::log;

/// The ports to read the settings of a PCI device: address, value.
const PCI_ADDRESS: u16 = 0xcf8;
const PCI_VALUE: u16 = 0xcfc;

/// The number of the PCI controller in the machine type q35.
const Q35: u32 = 0x29c0_8086;

/// The machine with its memory and its processor.
pub(super) struct Hardware {
    direct: Direct,
    /// The end of the memory of the machine.
    memory_end: u64,
    device_list: Option<Range<u64>>,
    pub(super) maps: Maps,
}

impl Hardware {
    pub(super) fn new(direct: Direct, memory_end: u64, maps: Maps) -> Self {
        Self {
            direct,
            memory_end,
            device_list: find_device_list(),
            maps,
        }
    }
}

impl Machine for Hardware {
    fn read(&self, page: Page, index: u64) -> u64 {
        // SAFETY: The logic of the kernel uses only pages of the machine, and
        // the memory map of the kernel has them.
        unsafe { self.direct.number(page, index).read() }
    }

    fn write(&mut self, page: Page, index: u64, value: u64) {
        // SAFETY: The logic of the kernel writes only to pages that it gave to a
        // program or to a table. The kernel has no reference to them.
        unsafe { self.direct.number(page, index).write(value) }
    }

    fn clear(&mut self, page: Page) {
        // SAFETY: The page was free, so no other code uses it.
        unsafe { self.direct.number(page, 0).write_bytes(0, 512) }
    }

    fn copy(&mut self, from: (Page, u64), to: (Page, u64), size: u64) {
        let from: *mut u8 = self.direct.pointer(from.0.address().wrapping_add(from.1));
        let to: *mut u8 = self.direct.pointer(to.0.address().wrapping_add(to.1));
        let size = usize::try_from(size).unwrap_or(0);
        // SAFETY: The logic of the kernel copies only inside two pages of the
        // machine, and the second one is new, so they are different.
        unsafe { from.copy_to_nonoverlapping(to, size) }
    }

    fn read_bytes(&self, page: Page, offset: u64, bytes: &mut [u8]) {
        let from: *mut u8 = self.direct.pointer(page.address().wrapping_add(offset));
        // SAFETY: The bytes are in one page of the machine. A program can use
        // the page, but no program runs now.
        unsafe { from.copy_to_nonoverlapping(bytes.as_mut_ptr(), bytes.len()) }
    }

    fn leave_map(&mut self, top: Page) {
        self.maps.leave(top);
    }

    fn forget_address(&mut self, address: u64) {
        // The processor still uses the map of the program that made the call.
        forget_address(address);
    }

    fn device_list(&self) -> Option<Range<u64>> {
        self.device_list.clone()
    }

    fn is_device(&self, addresses: &Range<u64>) -> bool {
        addresses.start >= self.memory_end
    }

    fn interrupt_message(&self, number: usize) -> (u64, u64) {
        // The address selects the processor (Intel manual, volume 3, "Message
        // Signalled Interrupts").
        let processor = u64::from(__cpuid(1).ebx >> 24);
        let number = u64::try_from(number).unwrap_or(0);
        (
            0xfee0_0000 | processor << 12,
            FIRST_DEVICE.saturating_add(number),
        )
    }

    fn log(&mut self, program: ProgramId, text: &str) {
        log!("program {}: {}", program.number(), Line(text));
    }
}

/// The text of a program in one line. The text cannot make a line that looks
/// like a line of the kernel, and it cannot control the terminal.
struct Line<'text>(&'text str);

impl Display for Line<'_> {
    fn fmt(&self, formatter: &mut Formatter) -> FormatResult {
        for character in self.0.chars() {
            formatter.write_char(if character.is_control() {
                char::REPLACEMENT_CHARACTER
            } else {
                character
            })?;
        }
        Ok(())
    }
}

/// Finds the memory with the settings of all PCI devices. The firmware selects
/// its place and writes it to a register of the PCI controller.
fn find_device_list() -> Option<Range<u64>> {
    if read_pci_controller(0) != Q35 {
        return None;
    }
    let low = read_pci_controller(0x60);
    let high = read_pci_controller(0x64);
    if low & 1 == 0 {
        return None;
    }
    // The size is 1 MiB for each bus.
    let size = match low >> 1 & 0b11 {
        0 => 256 << 20,
        1 => 128 << 20,
        2 => 64 << 20,
        _ => return None,
    };
    let start = u64::from(high) << 32 | u64::from(low & 0xfc00_0000);
    Some(start..start.checked_add(size)?)
}

/// Reads a register of the first PCI device, which is the controller.
fn read_pci_controller(register: u8) -> u32 {
    // SAFETY: This only selects the register for the next read. The highest bit
    // says that the address is correct.
    unsafe { write_port_32(PCI_ADDRESS, 1 << 31 | u32::from(register)) }
    // SAFETY: A read of these registers does not change the controller.
    unsafe { read_port_32(PCI_VALUE) }
}
