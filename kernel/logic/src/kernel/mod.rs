// SPDX-License-Identifier: GPL-3.0-or-later

//! The kernel without its hardware: programs, access, messages and time.
//!
//! The code for the processor gives each kernel call, fault and interrupt to
//! [`Kernel`], and then asks which program runs next.

mod messages;
mod pages;
mod pool;
mod programs;
mod resources;
#[cfg(test)]
mod tests;

use ::messages::Fault;
use ::messages::call::{CallError, Index, Message, NEVER, Output, Request};

use crate::machine::Machine;
use crate::memory::{Memory, NoMemory, ProgramId};
use crate::pages::Page;
use crate::schedule::Schedule;

pub use programs::{StartError, StartFile, StartImage, StartScreen};
pub use resources::{Context, General, INTERRUPTS, Resources};

use resources::Access;

/// The kernel.
#[derive(Debug)]
pub struct Kernel<'kernel, M> {
    resources: &'kernel mut Resources,
    schedule: Schedule,
    memory: Memory<'kernel>,
    machine: M,
    /// The top table of the memory map of the kernel.
    own_map: Page,
    /// The program that made the call of now.
    running: Option<ProgramId>,
    /// The time since the start in nanoseconds.
    now: u64,
    /// The time of the start in nanoseconds since 1970-01-01, in UTC.
    start_utc: u64,
    /// No timer comes before this time.
    next_timer: u64,
}

/// What the processor does next.
#[derive(Clone, Copy, Debug)]
pub enum Next {
    /// It runs a program.
    Run(Turn),
    /// No program is ready. The processor waits for an interrupt, or until this
    /// time, or [`NEVER`].
    Wait(u64),
}

/// The next turn of a program.
#[derive(Clone, Copy, Debug)]
pub struct Turn {
    /// The number of the program.
    pub program: ProgramId,
    /// The registers of the program.
    pub context: Context,
    /// The top table of its memory map.
    pub map: Page,
    /// The number for its entries in the address cache of the processor (PCID).
    /// It is never 0.
    pub cache_number: u64,
    /// The cache can have entries of an older program with the same number.
    pub new_map: bool,
    /// The kernel must run again at this time, or [`NEVER`].
    pub until: u64,
}

/// A call gives its result now, or later, because the program waits.
type CallResult = Result<Option<Output>, CallError>;

impl From<NoMemory> for CallError {
    fn from(_: NoMemory) -> Self {
        Self::NoMemory
    }
}

impl<'kernel, M: Machine> Kernel<'kernel, M> {
    /// Makes a kernel without a program. `own_map` is the top table of the
    /// memory map of the kernel, and `start_utc` is the time of the start in
    /// nanoseconds since 1970-01-01.
    pub const fn new(
        resources: &'kernel mut Resources,
        memory: Memory<'kernel>,
        machine: M,
        own_map: Page,
        start_utc: u64,
    ) -> Self {
        Self {
            resources,
            schedule: Schedule::new(),
            memory,
            machine,
            own_map,
            running: None,
            now: 0,
            start_utc,
            next_timer: NEVER,
        }
    }

    /// Returns the program that runs.
    #[must_use]
    pub const fn running(&self) -> Option<ProgramId> {
        self.running
    }

    /// Returns the machine.
    pub const fn machine(&mut self) -> &mut M {
        &mut self.machine
    }

    /// Keeps the registers of the program that ran until now. `now` is the time
    /// since the start in nanoseconds.
    pub fn pause(&mut self, context: Context, now: u64) {
        self.now = now;
        if let Some(program) = self.running.and_then(|id| self.resources.program(id)) {
            program.context = context;
        }
    }

    /// Does the kernel call of the program that ran until now.
    pub fn call(&mut self) {
        let Some(id) = self.running else {
            return;
        };
        let Some(program) = self.resources.program(id) else {
            return;
        };
        let registers = program.context.call();
        let result = Request::read(&registers).and_then(|request| self.request(id, request));
        if let Some(result) = result.transpose() {
            self.set_result(id, result);
        }
    }

    /// Stops the program that ran until now, because it did something that is
    /// not permitted.
    pub fn fault(&mut self, fault: Fault) {
        if let Some(id) = self.running {
            self.stop(id, Some(::messages::Stopped::Fault(fault)));
        }
    }

    /// Sends the notice for the interrupt of a device.
    pub fn interrupt(&mut self, number: usize) {
        if let Some(Some(mark)) = self.resources.interrupts.get(number).copied() {
            self.notice(mark, 1);
        }
    }

    /// Selects the program that runs next. `now` is the time since the start in
    /// nanoseconds.
    pub fn next(&mut self, now: u64) -> Next {
        self.now = now;
        self.schedule.count_time(now);
        self.send_timers();
        self.running = None;
        let next_timer = self.next_timer;
        let Some((slot, end)) = self.schedule.choose(now) else {
            return Next::Wait(next_timer);
        };
        let Some(Some(program)) = self.resources.programs.get_mut(slot) else {
            // Only programs that exist are in the schedule.
            return Next::Wait(now);
        };
        self.running = Some(program.id);
        Next::Run(Turn {
            program: program.id,
            context: program.context,
            map: program.map.top(),
            cache_number: u64::try_from(slot).unwrap_or(0).saturating_add(1),
            new_map: core::mem::replace(&mut program.new_map, false),
            until: next_timer.min(end.unwrap_or(NEVER)),
        })
    }

    fn request(&mut self, id: ProgramId, request: Request) -> CallResult {
        let output = match request {
            Request::Send {
                connection,
                message,
            } => return self.send(id, connection, message),
            Request::Receive { port, answer } => return self.receive(id, port, answer),
            Request::Notify { connection, number } => self.notify(id, connection, number)?,
            Request::Stop { result } => {
                self.stop(id, Some(::messages::Stopped::Finished(result)));
                return Ok(None);
            }
            Request::PortNew => self.port_new(id)?,
            Request::ConnectionNew { port, mark } => self.connection_new(id, port, mark)?,
            Request::AccessCopy { access, rights } => self.access_copy(id, access, rights)?,
            Request::AccessDrop { access } => self.access_drop(id, access)?,
            Request::MemoryNew { device, size } => self.memory_new(id, device, size)?,
            Request::MemoryDevice {
                device,
                address,
                size,
            } => self.memory_device(id, device, address, size)?,
            Request::MemoryMap {
                memory,
                address,
                offset,
                size,
                usage,
            } => self.memory_map(
                id,
                memory,
                address,
                offset..offset.saturating_add(size),
                usage,
            )?,
            Request::MemoryUnmap { address, size } => self.memory_unmap(id, address, size)?,
            Request::ProgramNew {
                right,
                file,
                limit,
                port,
                mark,
            } => {
                self.check(id, right, Access::StartRight)?;
                self.program_new(id, file, limit, port, mark)?
            }
            Request::ProgramGive { program, access } => self.program_give(id, program, access)?,
            Request::ProgramStart {
                program,
                level,
                number,
            } => self.program_start(id, program, level, number)?,
            Request::ProgramStop { program } => {
                self.program_stop(id, program)?;
                // A program can have the access to itself.
                if self.resources.program(id).is_none() {
                    return Ok(None);
                }
                Output::default()
            }
            Request::InterruptNew { device, port, mark } => {
                self.interrupt_new(id, device, port, mark)?
            }
            Request::Time => numbers([self.now, self.start_utc, 0, 0]),
            Request::Timer { port, mark, time } => self.timer(id, port, mark, time)?,
            Request::Log {
                right,
                address,
                size,
            } => {
                self.check(id, right, Access::LogRight)?;
                self.log(id, address, size)?
            }
        };
        Ok(Some(output))
    }

    fn set_result(&mut self, id: ProgramId, result: Result<Output, CallError>) {
        if let Some(program) = self.resources.program(id) {
            let mut registers = program.context.call();
            registers.set_result(result);
            program.context.set_call(registers);
        }
    }

    /// Checks that an access is this right.
    fn check(&self, id: ProgramId, index: Index, right: Access) -> Result<(), CallError> {
        if self.resources.access(id, index) == right {
            Ok(())
        } else {
            Err(CallError::NoAccess)
        }
    }

    /// Checks that the program has a place for one more access.
    fn check_free_place(&self, id: ProgramId) -> Result<(), CallError> {
        if self.resources.has_free(id, 1) {
            Ok(())
        } else {
            Err(CallError::TableFull)
        }
    }

    /// Gives a new access to a program, which has a free place for it.
    fn give(&mut self, id: ProgramId, access: Access) -> Message {
        Message {
            numbers: [0; 4],
            access: self.resources.put(id, access),
        }
    }
}

/// Returns an output with only numbers.
const fn numbers(numbers: [u64; 4]) -> Output {
    Output {
        message: Message::new(numbers),
        received: None,
    }
}
