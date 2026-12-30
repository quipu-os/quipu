// SPDX-License-Identifier: GPL-3.0-or-later

//! The change between programs and the kernel.
//!
//! The kernel has one stack, and nothing interrupts it while it works. Each
//! kernel call, error or interrupt of a program goes through [`enter`]. It
//! writes the registers of the next program to the place from which the
//! processor loads them.

use kernel_logic::kernel::{Kernel, Next, Resources};
use messages::Fault;
use messages::call::NEVER;

use super::hardware::Hardware;
use super::interrupts::{self, Event, Frame};
use super::limine::StartFiles;
use super::memory::Memory;
use super::protection::{Maps, Protection};
use super::serial::log;
use super::timer::Timer;
use super::{StartError, clock};

/// The programs and the machine.
struct Programs {
    kernel: Kernel<'static, Hardware>,
    protection: Protection,
    timer: Timer,
    /// The time of the next interrupt from the timer, or [`NEVER`].
    alarm: u64,
}

// Only `start` and `enter` use these two. They run one after the other, because
// nothing interrupts the kernel while it works.
static mut RESOURCES: Resources = Resources::new();
static mut PROGRAMS: Option<Programs> = None;

/// Starts the launcher. This function returns only with an error.
pub(super) fn start(memory: Memory, timer: Timer, files: &StartFiles) -> StartError {
    let protection = Protection::start();
    log!("protection: {protection}");
    let parts = memory.into_parts();
    let maps = Maps::new(protection, parts.map);
    let hardware = Hardware::new(parts.direct, parts.end, maps);
    // SAFETY: The kernel calls this function one time, so this is the only
    // reference.
    let Some(resources) = (unsafe { (&raw mut RESOURCES).as_mut() }) else {
        return StartError::NoMemory;
    };
    let mut kernel = Kernel::new(
        resources,
        parts.memory,
        hardware,
        parts.map,
        clock::start_utc(),
    );
    if let Err(error) = kernel.start_launcher(files.image()) {
        return StartError::Launcher(error);
    }
    let programs = Programs {
        kernel,
        protection,
        timer,
        alarm: NEVER,
    };
    // SAFETY: No program runs yet, so no other code uses the value.
    unsafe { (&raw mut PROGRAMS).write(Some(programs)) }
    let mut frame = Frame::default();
    if let Some(programs) = programs_of_kernel() {
        programs.run_next(&mut frame);
    }
    interrupts::leave(&frame)
}

/// Returns the programs. Only the first function of a chain of calls can use
/// this.
fn programs_of_kernel() -> Option<&'static mut Programs> {
    // SAFETY: `start` and `enter` use the reference only until a program runs,
    // and no program runs while the kernel works. Thus there is only one.
    let programs = unsafe { (&raw mut PROGRAMS).as_mut() };
    programs?.as_mut()
}

/// Does the work for one event of a program, and puts the next program into the
/// frame.
pub(super) fn enter(frame: &mut Frame, event: Event) {
    let Some(programs) = programs_of_kernel() else {
        return;
    };
    programs.protection.enter_kernel();
    programs.kernel.pause(frame.context(), clock::now());
    match event {
        Event::Call => programs.kernel.call(),
        Event::Timer => programs.alarm = NEVER,
        Event::Device(number) => programs.kernel.interrupt(number),
        Event::Fault(fault, address) => programs.stop(fault, address, frame),
    }
    programs.run_next(frame);
}

impl Programs {
    /// Selects the next program and prepares the processor for it. Waits until
    /// there is one.
    fn run_next(&mut self, frame: &mut Frame) {
        loop {
            match self.kernel.next(clock::now()) {
                Next::Run(turn) => {
                    frame.set_context(turn.context);
                    let until = turn.until;
                    self.kernel.machine().maps.enter(&turn);
                    self.set_alarm(until);
                    return;
                }
                Next::Wait(until) => {
                    self.set_alarm(until);
                    let waiting = interrupts::wait();
                    if waiting.timer {
                        self.alarm = NEVER;
                    }
                    for number in waiting.devices() {
                        self.kernel.interrupt(number);
                    }
                }
            }
        }
    }

    /// Makes sure that an interrupt comes at this time. An interrupt that comes
    /// before it does no harm. Thus the kernel sets the timer only when the time
    /// is before the one that it has, because this is slow in a virtual machine.
    fn set_alarm(&mut self, until: u64) {
        if until < self.alarm {
            self.alarm = until;
            self.timer.set(until.saturating_sub(clock::now()));
        }
    }

    fn stop(&mut self, fault: Fault, address: Option<u64>, frame: &Frame) {
        if let Some(program) = self.kernel.running() {
            let number = program.number();
            let place = frame.instruction();
            match address {
                Some(address) => {
                    log!("program {number} stopped: {fault}: {address:#x}, at {place:#x}");
                }
                None => log!("program {number} stopped: {fault}, at {place:#x}"),
            }
        }
        self.kernel.fault(fault);
    }
}
