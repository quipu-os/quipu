// SPDX-License-Identifier: GPL-3.0-or-later

//! Single instructions of the processor.

use core::arch::asm;
use core::ptr;

use kernel_logic::pages::Page;

/// Writes one byte to a port of a device.
///
/// # Safety
///
/// The device must permit this value in its state of now.
pub(super) unsafe fn write_port(port: u16, value: u8) {
    // SAFETY: The caller promises that the device permits the value.
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags));
    }
}

/// Reads one byte from a port of a device.
///
/// # Safety
///
/// A read can change the state of the device. The caller must expect this.
pub(super) unsafe fn read_port(port: u16) -> u8 {
    let value;
    // SAFETY: The caller expects the effect of the read.
    unsafe {
        asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack, preserves_flags));
    }
    value
}

/// Stops the processor. Only a restart of the machine ends this state.
pub(super) fn stop() -> ! {
    loop {
        // SAFETY: Without interrupts, nothing runs after `hlt`, so no other
        // code can depend on the state of the processor.
        unsafe { asm!("cli", "hlt", options(nomem, nostack)) }
    }
}

/// Returns the address that the last page fault tried to use.
pub(super) fn page_fault_address() -> u64 {
    let address;
    // SAFETY: A read of this register has no effect.
    unsafe { asm!("mov {}, cr2", out(reg) address, options(nomem, nostack, preserves_flags)) }
    address
}

/// Returns the address that a pointer has, as the processor uses it.
#[expect(
    clippy::as_conversions,
    reason = "an address of this processor has 64 bits"
)]
pub(super) fn address<T>(pointer: *const T) -> u64 {
    pointer.addr() as u64
}

/// Returns the pointer to an address.
#[expect(
    clippy::as_conversions,
    reason = "an address of this processor has 64 bits"
)]
pub(super) fn pointer<T>(address: u64) -> *mut T {
    ptr::with_exposed_provenance_mut(address as usize)
}

/// Makes the processor use a different memory map.
///
/// # Safety
///
/// The map must have all code and data that the kernel uses after this, at the
/// same addresses as before.
pub(super) unsafe fn use_map(top: Page) {
    // SAFETY: The caller promises that the new map has the necessary memory.
    unsafe {
        asm!("mov cr3, {}", in(reg) top.address(), options(nostack, preserves_flags));
    }
}

/// Returns the physical address of the top table of the memory map.
#[cfg(feature = "tests")]
pub(super) fn map_address() -> u64 {
    let map: u64;
    // SAFETY: A read of this register has no effect.
    unsafe { asm!("mov {}, cr3", out(reg) map, options(nomem, nostack, preserves_flags)) }
    map & 0x000f_ffff_ffff_f000
}
