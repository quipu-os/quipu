// SPDX-License-Identifier: GPL-3.0-or-later

//! The timer of the processor. It is a part of the interrupt controller in the
//! processor (local APIC, in its mode x2APIC).

use core::arch::x86_64::__cpuid;
use core::sync::atomic::{AtomicU64, Ordering};

use kernel_logic::clock::{Rate, SECOND};

use super::processor::{read_register, wait_for_interrupt, write_register};
use super::serial::log;
use super::{StartError, clock, interrupts};

/// The registers of the interrupt controller.
const CONTROL: u32 = 0x1b;
const LOWEST_PRIORITY: u32 = 0x808;
const END_OF_INTERRUPT: u32 = 0x80b;
const NOTHING: u32 = 0x80f;
const TIMER: u32 = 0x832;
const TIMER_START: u32 = 0x838;
const TIMER_REST: u32 = 0x839;
const TIMER_DIVIDER: u32 = 0x83e;

/// In `CONTROL`: the controller is on, and it uses the mode x2APIC.
const ON: u64 = 1 << 11 | 1 << 10;
/// In `NOTHING`: the controller sends interrupts.
const SEND: u64 = 1 << 8;
/// In `TIMER_DIVIDER`: the timer uses each count.
const EACH_COUNT: u64 = 0b1011;

/// The largest time of the timer in counts.
const MAXIMUM: u64 = 0xffff_ffff;

/// The time in which the kernel measures the speed of the timer.
const MEASUREMENT: u64 = SECOND / 2000;

/// The number of interrupts from the timer.
static INTERRUPTS: AtomicU64 = AtomicU64::new(0);

/// The timer. It sends one interrupt after a given time.
pub(super) struct Timer {
    rate: Rate,
}

impl Timer {
    /// Prepares the timer, and checks that an interrupt comes.
    pub(super) fn start() -> Result<Self, StartError> {
        if __cpuid(1).ecx & 1 << 21 == 0 {
            return Err(StartError::OldProcessor("x2APIC"));
        }
        // SAFETY: Each processor with an x2APIC has this register.
        let control = unsafe { read_register(CONTROL) };
        // SAFETY: The processor has this mode.
        unsafe { write_register(CONTROL, control | ON) }
        for (register, value) in [
            (LOWEST_PRIORITY, 0),
            (NOTHING, SEND | interrupts::NOTHING),
            (TIMER_DIVIDER, EACH_COUNT),
            (TIMER, interrupts::TIMER),
        ] {
            // SAFETY: The registers exist in this mode. The kernel has code for
            // both interrupts.
            unsafe { write_register(register, value) }
        }
        let timer = Self {
            rate: measure().ok_or(StartError::OldProcessor("timer"))?,
        };
        let start = clock::now();
        timer.wait_until(start.saturating_add(SECOND / 1000));
        let time = clock::now().saturating_sub(start) / 1000;
        log!("timer: an interrupt came after {time} µs");
        Ok(timer)
    }

    /// Sends one interrupt after this time in nanoseconds. The interrupt can
    /// come too early, because the speed of the timer is not exact, and
    /// because a long time is not possible in one step.
    pub(super) fn set(&self, time: u64) {
        let counts = self.rate.counts(time).clamp(1, MAXIMUM);
        set_counts(counts);
    }

    /// Waits until this time since the start. The processor sleeps.
    pub(super) fn wait_until(&self, end: u64) {
        loop {
            let rest = end.saturating_sub(clock::now());
            if rest == 0 {
                return;
            }
            self.set(rest);
            wait_for_interrupt();
        }
    }
}

/// Handles the interrupt of the timer.
pub(super) fn interrupt() {
    INTERRUPTS.fetch_add(1, Ordering::Relaxed);
    end_interrupt();
}

/// Tells the interrupt controller that the kernel has the interrupt.
pub(super) fn end_interrupt() {
    // SAFETY: The controller waits for this write after each interrupt.
    unsafe { write_register(END_OF_INTERRUPT, 0) }
}

/// Returns the number of interrupts from the timer since the start.
#[cfg(feature = "tests")]
pub(super) fn interrupts() -> u64 {
    INTERRUPTS.load(Ordering::Relaxed)
}

/// Measures the speed of the timer with the clock.
///
/// The computer can stop the virtual machine during a measurement. The measured
/// time is then too long, and the speed too low, but never too high. Thus the
/// highest one of three results is the best one.
fn measure() -> Option<Rate> {
    let mut best = 0;
    for _ in 0..3 {
        let start = clock::now();
        set_counts(MAXIMUM);
        while clock::now().saturating_sub(start) < MEASUREMENT {}
        // SAFETY: The register exists in this mode.
        let rest = unsafe { read_register(TIMER_REST) };
        let time = clock::now().saturating_sub(start);
        let counts = MAXIMUM.saturating_sub(rest);
        let in_second = counts.saturating_mul(SECOND).checked_div(time)?;
        best = best.max(in_second);
    }
    set_counts(0);
    Rate::new(best)
}

/// Starts the timer. Zero stops it.
fn set_counts(counts: u64) {
    // SAFETY: The register exists in this mode, and the kernel has code for the
    // interrupt.
    unsafe { write_register(TIMER_START, counts) }
}
