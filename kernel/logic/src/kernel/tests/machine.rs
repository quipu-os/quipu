// SPDX-License-Identifier: GPL-3.0-or-later

//! A simulated machine with one kernel. The tests do the kernel calls of its
//! programs.

use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::{format, vec};
use core::ops::Range;

use ::messages::Stopped;
use ::messages::call::{
    CallError, FIRST_LIMIT, Index, Level, Message, Output, Registers, Request, Rights,
};
use ::messages::start::{FIRST_FILE, LOG_RIGHT, SCREEN, START_RIGHT, Screen};

use super::super::{Context, Kernel, Next, Resources, StartFile, StartImage, StartScreen};
use crate::machine::Machine;
use crate::memory::{Memory, PageState, ProgramId};
use crate::pages::{FreePages, Page};

/// The first pages contain the files and the map of the kernel.
pub(super) const FILE_PAGES: usize = 8;
const OWN_MAP: Page = Page::with(7 * 4096);
/// All pages of the machine: 32 MiB.
pub(super) const PAGES: usize = 8192;

/// The addresses of the two parts and the stack in each program of the tests.
pub(super) const CODE: u64 = 0x40_0000;
pub(super) const DATA: u64 = 0x50_0000;
pub(super) const FREE: u64 = 0x1000_0000;
/// One page of code, two pages of data, and the stack.
pub(super) const START_PAGES: u64 = 3 + 32;

pub(super) const START_UTC: u64 = 1_800_000_000_000_000_000;
pub(super) const TURN: u64 = 5_000_000;

/// The file of the test program.
pub(super) const FILE: Index = FIRST_FILE.after(1);

/// The first port that the launcher makes. There is no screen, so its place is
/// free.
pub(super) const STOPS: Index = SCREEN;

/// The memory of a simulated machine, and what the kernel did with it.
pub(super) struct Simulated {
    pub(super) pages: Vec<[u64; 512]>,
    pub(super) log: Vec<String>,
    /// The addresses that the processor forgot.
    pub(super) forgotten: Vec<u64>,
    /// The maps that are not in use any more.
    pub(super) left: Vec<Page>,
}

impl Simulated {
    fn page(&self, page: Page) -> &[u64; 512] {
        &self.pages[usize::try_from(page.address() / 4096).unwrap()]
    }

    fn page_mut(&mut self, page: Page) -> &mut [u64; 512] {
        &mut self.pages[usize::try_from(page.address() / 4096).unwrap()]
    }

    fn bytes(&self, page: Page) -> Vec<u8> {
        let numbers = self.page(page).iter();
        numbers.flat_map(|number| number.to_le_bytes()).collect()
    }

    fn write_bytes(&mut self, page: Page, offset: usize, bytes: &[u8]) {
        let mut all = self.bytes(page);
        all[offset..offset + bytes.len()].copy_from_slice(bytes);
        for (number, bytes) in self.page_mut(page).iter_mut().zip(all.chunks(8)) {
            *number = u64::from_le_bytes(bytes.try_into().unwrap());
        }
    }
}

impl Machine for Simulated {
    fn read(&self, page: Page, index: u64) -> u64 {
        self.page(page)[usize::try_from(index).unwrap()]
    }

    fn write(&mut self, page: Page, index: u64, value: u64) {
        self.page_mut(page)[usize::try_from(index).unwrap()] = value;
    }

    fn clear(&mut self, page: Page) {
        *self.page_mut(page) = [0; 512];
    }

    fn copy(&mut self, from: (Page, u64), to: (Page, u64), size: u64) {
        let mut bytes = vec![0; usize::try_from(size).unwrap()];
        self.read_bytes(from.0, from.1, &mut bytes);
        self.write_bytes(to.0, usize::try_from(to.1).unwrap(), &bytes);
    }

    fn read_bytes(&self, page: Page, offset: u64, bytes: &mut [u8]) {
        let offset = usize::try_from(offset).unwrap();
        bytes.copy_from_slice(&self.bytes(page)[offset..offset + bytes.len()]);
    }

    fn leave_map(&mut self, top: Page) {
        self.left.push(top);
    }

    fn forget_address(&mut self, address: u64) {
        self.forgotten.push(address);
    }

    fn device_list(&self) -> Option<Range<u64>> {
        Some(0xe000_0000..0xe010_0000)
    }

    fn is_device(&self, addresses: &Range<u64>) -> bool {
        addresses.start >= u64::try_from(PAGES * 4096).unwrap()
    }

    fn interrupt_message(&self, number: usize) -> (u64, u64) {
        (0xfee0_0000, u64::try_from(number + 33).unwrap())
    }

    fn log(&mut self, program: ProgramId, text: &str) {
        self.log.push(format!("{}: {text}", program.number()));
    }
}

/// A program file with one page of code, and with 16 bytes of data. They are at
/// the end of one page and at the start of the next one.
pub(super) fn file() -> [u64; 512] {
    let mut file = [0; 512];
    let parts = [
        [5 << 32 | 1, 0, CODE, 0, 0x1000, 0x1000, 0x1000],
        [6 << 32 | 1, 0x808, DATA + 0xff8, 0, 16, 0x1000, 0x1000],
    ];
    file[..8].copy_from_slice(&[
        0x0001_0102_464c_457f,
        0,
        0x0000_0001_003e_0002,
        CODE + 0x100,
        64,
        0,
        0x0038_0040_0000_0000,
        2,
    ]);
    file[8..22].copy_from_slice(parts.as_flattened());
    file[0x101] = 0x1111;
    file[0x102] = 0x2222;
    file[0x103] = 0x3333;
    file
}

/// A kernel with a launcher.
pub(super) struct Test {
    pub(super) kernel: Kernel<'static, Simulated>,
    pub(super) now: u64,
    pub(super) launcher: ProgramId,
}

impl Test {
    /// Starts the launcher.
    pub(super) fn new() -> Self {
        Self::with(&["launcher", "program"], None)
    }

    pub(super) fn with(names: &[&str], screen: Option<Screen>) -> Self {
        let mut machine = Simulated {
            pages: vec![[0xdead; 512]; PAGES],
            log: Vec::new(),
            forgotten: Vec::new(),
            left: Vec::new(),
        };
        machine.pages[0] = file();
        let own_map = 7;
        machine.pages[own_map] = core::array::from_fn(|index| {
            let entry = 0xabc_d003;
            if index < 256 { 0 } else { entry }
        });
        let memory = u64::try_from(PAGES * 4096).unwrap();
        let words = Vec::leak(vec![0; PAGES / 64 + 512]);
        let mut free = FreePages::new(words);
        free.add(u64::try_from(FILE_PAGES * 4096).unwrap()..memory)
            .unwrap();
        let states = Vec::leak(vec![PageState::default(); PAGES]);
        let resources = Box::leak(Box::new(const { Resources::new() }));
        let memory = Memory::new(free, states);
        let mut kernel = Kernel::new(resources, memory, machine, OWN_MAP, START_UTC);
        kernel
            .start_launcher(StartImage {
                files: names.iter().map(|name| StartFile {
                    name,
                    start: Page::with(0),
                    size: 4096,
                }),
                screen: screen.map(|form| StartScreen {
                    address: 0xc000_0800,
                    form,
                }),
                command_line: "test=one",
            })
            .unwrap();
        let mut test = Self {
            kernel,
            now: 0,
            launcher: ProgramId::first(0).unwrap(),
        };
        let first = test.next();
        assert_eq!(first, Some(test.launcher));
        test
    }

    /// Lets the kernel select a program, and returns it.
    pub(super) fn next(&mut self) -> Option<ProgramId> {
        match self.kernel.next(self.now) {
            Next::Run(run) => Some(run.program),
            Next::Wait(_) => None,
        }
    }

    /// Lets the programs run until this one runs, and returns its registers.
    /// Returns `None` when it does not run any more.
    pub(super) fn context(&mut self, program: ProgramId) -> Option<Context> {
        for _ in 0..100 {
            let context = match self.kernel.next(self.now) {
                Next::Run(run) if run.program == program => return Some(run.context),
                Next::Run(run) => run.context,
                Next::Wait(_) => return None,
            };
            self.now += TURN;
            self.kernel.pause(context, self.now);
        }
        None
    }

    /// Does a kernel call of a program, and does not wait for the result.
    pub(super) fn start_call(&mut self, program: ProgramId, request: Request) {
        self.call_with(program, request.registers());
    }

    pub(super) fn call_with(&mut self, program: ProgramId, registers: Registers) {
        let mut context = self.context(program).expect("the program must run");
        context.set_call(registers);
        self.now += 1;
        self.kernel.pause(context, self.now);
        self.kernel.call();
    }

    /// Returns the result of the last call of a program, or `None` when it still
    /// waits.
    pub(super) fn result(&mut self, program: ProgramId) -> Option<Result<Output, CallError>> {
        Some(self.context(program)?.call().result(false))
    }

    /// Returns the result of a `receive`, or `None` when the program still waits.
    pub(super) fn received(&mut self, program: ProgramId) -> Option<Result<Output, CallError>> {
        Some(self.context(program)?.call().result(true))
    }

    /// Does a kernel call that does not wait.
    pub(super) fn call(
        &mut self,
        program: ProgramId,
        request: Request,
    ) -> Result<Message, CallError> {
        self.start_call(program, request);
        let result = self.result(program).expect("the call must not wait");
        result.map(|output| output.message)
    }

    /// Does a kernel call that gives an access.
    pub(super) fn access(&mut self, program: ProgramId, request: Request) -> Index {
        self.call(program, request).unwrap().access.unwrap()
    }

    pub(super) fn port(&mut self, program: ProgramId) -> Index {
        self.access(program, Request::PortNew)
    }

    pub(super) fn connection(&mut self, program: ProgramId, port: Index, mark: u64) -> Index {
        self.access(program, Request::ConnectionNew { port, mark })
    }

    pub(super) fn copy(&mut self, program: ProgramId, access: Index) -> Index {
        let rights = Rights::ALL;
        self.access(program, Request::AccessCopy { access, rights })
    }

    pub(super) fn memory(&mut self, program: ProgramId, size: u64) -> Index {
        self.access(program, Request::MemoryNew { device: None, size })
    }

    pub(super) fn receive(&mut self, program: ProgramId, port: Index) {
        self.start_call(program, Request::Receive { port, answer: None });
    }

    pub(super) fn send(&mut self, program: ProgramId, connection: Index, number: u64) {
        let message = Message::new([number, 0, 0, 0]);
        self.start_call(
            program,
            Request::Send {
                connection,
                message,
            },
        );
    }

    /// Makes a program that did not start. Its stop notice goes to the port.
    pub(super) fn new_program(&mut self, port: Index, mark: u64) -> Result<Index, CallError> {
        let request = Request::ProgramNew {
            right: START_RIGHT,
            file: FILE,
            limit: FIRST_LIMIT,
            port,
            mark,
        };
        let message = self.call(self.launcher, request)?;
        Ok(message.access.unwrap())
    }

    /// Starts a program with some accesses of the launcher, and returns its
    /// number.
    pub(super) fn start(&mut self, port: Index, accesses: &[Index]) -> ProgramId {
        self.start_at(Level::Program, port, accesses).0
    }

    pub(super) fn start_at(
        &mut self,
        level: Level,
        port: Index,
        accesses: &[Index],
    ) -> (ProgramId, Index) {
        let program = self.new_program(port, 77).unwrap();
        for access in accesses {
            let access = *access;
            self.call(self.launcher, Request::ProgramGive { program, access })
                .unwrap();
        }
        let start = Request::ProgramStart {
            program,
            level,
            number: 0,
        };
        self.call(self.launcher, start).unwrap();
        let programs = self.kernel.resources.programs.iter().flatten();
        let newest = programs.map(|program| program.id);
        let newest = newest.max_by_key(|id| id.number()).unwrap();
        (newest, program)
    }

    /// Starts two programs. The first one gets a port as access 1, and the
    /// second one gets a connection with the mark 5 to it as access 1.
    pub(super) fn two_programs(&mut self) -> (ProgramId, ProgramId) {
        let launcher = self.launcher;
        let stops = self.port(launcher);
        assert_eq!(stops, STOPS);
        let port = self.port(launcher);
        let connection = self.connection(launcher, port, 5);
        let receiver = self.start(stops, &[port]);
        let sender = self.start(stops, &[connection]);
        // The launcher is a service. It waits, so that the programs run.
        self.receive(launcher, stops);
        (receiver, sender)
    }

    /// Waits for the notice that a program stopped.
    pub(super) fn stopped(&mut self, port: Index) -> Option<(u64, Stopped)> {
        self.receive(self.launcher, port);
        let output = self.received(self.launcher)?.unwrap();
        let received = output.received.unwrap();
        assert_eq!(received.answer, None);
        let reason = Stopped::from_number(output.message.numbers[0]).unwrap();
        Some((received.mark, reason))
    }

    /// Returns the physical page and the entry at an address of a program.
    pub(super) fn entry(&mut self, program: ProgramId, address: u64) -> Option<u64> {
        let mut table = self.kernel.resources.program(program).unwrap().map.top();
        let mut entry = 0;
        for level in [39, 30, 21, 12] {
            entry = self.kernel.machine.read(table, (address >> level) % 512);
            if entry % 2 == 0 {
                return None;
            }
            table = Page::with(entry & 0x000f_ffff_ffff_f000);
        }
        Some(entry)
    }

    /// Returns the page of the machine at an address of a program.
    pub(super) fn page(&mut self, program: ProgramId, address: u64) -> &mut [u64; 512] {
        let entry = self.entry(program, address).unwrap();
        self.kernel
            .machine
            .page_mut(Page::with(entry & 0x000f_ffff_ffff_f000))
    }

    /// Puts a text at the data of a program and writes it to the log.
    pub(super) fn log(&mut self, program: ProgramId, text: &str) -> Result<Message, CallError> {
        let entry = self.entry(program, DATA).unwrap();
        let page = Page::with(entry & 0x000f_ffff_ffff_f000);
        self.kernel.machine.write_bytes(page, 0, text.as_bytes());
        let log = Request::Log {
            right: LOG_RIGHT,
            address: DATA,
            size: u64::try_from(text.len()).unwrap(),
        };
        self.call(program, log)
    }

    /// Returns the number of free pages, and how many resources of each kind are
    /// in use.
    pub(super) fn free(&self) -> [u64; 4] {
        let resources = &self.kernel.resources;
        [
            self.kernel.memory.free_pages(),
            u64::try_from(resources.ports.count()).unwrap(),
            u64::try_from(resources.marks.count()).unwrap(),
            u64::try_from(resources.blocks.count()).unwrap(),
        ]
    }
}

/// Returns the lines of the log.
pub(super) fn lines(test: &Test) -> Vec<String> {
    let log = test.kernel.machine.log.iter();
    log.map(ToString::to_string).collect()
}
