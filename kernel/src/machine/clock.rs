// SPDX-License-Identifier: GPL-3.0-or-later

//! The time since the start, and the date of the start.

use core::sync::atomic::{AtomicU64, Ordering};

use kernel_logic::clock::{Date, Rate, Registers, SECOND};

use super::processor::{counter, read_port, write_port};
use super::serial::log;
use super::{StartError, limine};

/// The ports of the clock with the date (CMOS): number of the register, value.
const REGISTER: u16 = 0x70;
const VALUE: u16 = 0x71;

/// How often the kernel tries to read the date. The clock changes its registers
/// one time in each second, and this needs at most 2 ms.
const TRIES: u32 = 100_000;

/// The counter of the processor at the start of the kernel.
static START: AtomicU64 = AtomicU64::new(0);

/// The time of the start in nanoseconds since 1970-01-01, in UTC.
static START_UTC: AtomicU64 = AtomicU64::new(0);

/// The speed of the counter. Only `start` writes it, one time.
static mut RATE: Option<Rate> = None;

/// Says that the time of now is the start of the kernel.
pub(super) fn start() -> Result<(), StartError> {
    let frequency = limine::counter_frequency()?;
    let rate = Rate::new(frequency).ok_or(StartError::NoAnswer("counter frequency"))?;
    START.store(counter(), Ordering::Relaxed);
    // SAFETY: The kernel has one processor and no interrupts now, so no other
    // code uses the value.
    unsafe { (&raw mut RATE).write(Some(rate)) }
    Ok(())
}

/// Reads the date of the machine and writes it to the log.
pub(super) fn log_date() -> Result<(), StartError> {
    let date = read_date().ok_or(StartError::NoDate)?;
    let seconds = date.unix_seconds().saturating_mul(SECOND);
    START_UTC.store(seconds.saturating_sub(now()), Ordering::Relaxed);
    log!("clock: {date} UTC");
    Ok(())
}

/// Returns the time since the start in nanoseconds. It is 0 until the kernel
/// knows the speed of the counter.
pub(super) fn now() -> u64 {
    // SAFETY: `start` writes the value before the kernel permits interrupts.
    // After this, it does not change.
    let rate = unsafe { (&raw const RATE).read() };
    let counts = counter().saturating_sub(START.load(Ordering::Relaxed));
    rate.map_or(0, |rate| rate.nanoseconds(counts))
}

/// Returns the time of the start in nanoseconds since 1970-01-01, in UTC.
pub(super) fn start_utc() -> u64 {
    START_UTC.load(Ordering::Relaxed)
}

fn read_date() -> Option<Date> {
    for _ in 0..TRIES {
        // The clock changes its registers now when the highest bit is 1.
        if read_register(0x0a) & 0x80 != 0 {
            continue;
        }
        // The change can start between two reads. Then the results differ.
        let registers = read_registers();
        if registers == read_registers() {
            return registers.date();
        }
    }
    None
}

fn read_registers() -> Registers {
    Registers {
        second: read_register(0x00),
        minute: read_register(0x02),
        hour: read_register(0x04),
        day: read_register(0x07),
        month: read_register(0x08),
        year: read_register(0x09),
        century: read_register(0x32),
        format: read_register(0x0b),
    }
}

fn read_register(number: u8) -> u8 {
    // SAFETY: This only selects the register for the next read.
    unsafe { write_port(REGISTER, number) }
    // SAFETY: A read of these registers does not change the clock.
    unsafe { read_port(VALUE) }
}
