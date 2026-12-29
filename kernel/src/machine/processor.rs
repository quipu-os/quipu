// SPDX-License-Identifier: GPL-3.0-or-later

//! Single instructions of the processor.

use core::arch::asm;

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
