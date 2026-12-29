// SPDX-License-Identifier: GPL-3.0-or-later

//! The log of the kernel, on the first serial port.

use core::fmt::{Arguments, Result, Write};

use super::clock;
use super::processor::{read_port, write_port};

/// The first port of the serial device (type 16550).
const DATA: u16 = 0x3f8;
const INTERRUPTS: u16 = DATA + 1;
const FIFO: u16 = DATA + 2;
const LINE: u16 = DATA + 3;
const MODEM: u16 = DATA + 4;
const STATUS: u16 = DATA + 5;

/// In `STATUS`: the device sent all bytes that it had.
const EMPTY: u8 = 1 << 5;
/// The number of bytes that an empty device can take.
const FIFO_SIZE: usize = 16;

/// The serial port. It has no data in memory, so an error handler can use it
/// also when it interrupts a different write.
struct Serial;

impl Write for Serial {
    fn write_str(&mut self, text: &str) -> Result {
        for part in text.as_bytes().chunks(FIFO_SIZE) {
            // SAFETY: A read of the status changes only error bits that the
            // kernel does not use.
            while unsafe { read_port(STATUS) } & EMPTY == 0 {}
            for byte in part {
                // SAFETY: The FIFO was empty, and it has a place for each byte.
                unsafe { write_port(DATA, *byte) }
            }
        }
        Ok(())
    }
}

/// Prepares the serial port: 115,200 bits per second, 8 data bits, no parity
/// and one stop bit.
pub(super) fn start() {
    let steps = [
        (INTERRUPTS, 0),
        (LINE, 0x80), // The next two writes set the speed.
        (DATA, 1),
        (INTERRUPTS, 0),
        (LINE, 0x03),
        (FIFO, 0x07),  // On, and empty.
        (MODEM, 0x03), // Ready to send.
    ];
    for (port, value) in steps {
        // SAFETY: This is the start sequence of the 16550, and no other code
        // uses the device now.
        unsafe { write_port(port, value) }
    }
}

/// Writes one line to the log, with the time since the start. Use the macro `log!`.
pub(super) fn write_line(text: Arguments) {
    let microseconds = clock::now() / 1000;
    let (seconds, rest) = (microseconds / 1_000_000, microseconds % 1_000_000);
    // The serial port gives no errors.
    let _ = writeln!(Serial, "[{seconds:3}.{rest:06}] {text}");
}

/// Writes one line to the log, with the same rules as `format!`.
macro_rules! log {
    ($($part:tt)*) => {
        $crate::machine::serial::write_line(format_args!($($part)*))
    };
}
pub(super) use log;
