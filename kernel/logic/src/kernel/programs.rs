// SPDX-License-Identifier: GPL-3.0-or-later

//! The start and the stop of programs.

use core::ops::Range;

use ::messages::Stopped;
use ::messages::call::{CallError, FIRST_LIMIT, Index, Level, Message, Output, Rights};
use ::messages::start::{self, INFO_SIZE, Screen, TooLarge};

use super::objects::{Access, Block, BlockPages, Context, General, Program, State};
use super::{Kernel, numbers};
use crate::file::ProgramFile;
use crate::machine::Machine;
use crate::map::{Cache, Mapped, PROGRAM_ADDRESSES, PageMap, Permission};
use crate::memory::{ProgramId, ProgramTables};
use crate::pages::{PAGE_SIZE, Page};

/// The size of the stack of a program: 128 KiB. No page is below it, so a stack
/// that becomes too long stops the program.
const STACK_SIZE: u64 = 128 << 10;

/// The flags of the processor for a new program: interrupts are on. The second
/// bit is always 1.
const FLAGS: u64 = 1 << 9 | 1 << 1;

/// The name of the first program in the start image.
const LAUNCHER: &str = "launcher";

/// One file of the start image. Its memory starts at a page, and the rest of the
/// last page belongs to the file too.
#[derive(Clone, Copy, Debug)]
pub struct StartFile<'text> {
    /// The name of the file.
    pub name: &'text str,
    /// The page with the first byte.
    pub start: Page,
    /// The size in bytes.
    pub size: u64,
}

/// The memory of the screen.
#[derive(Clone, Copy, Debug)]
pub struct StartScreen {
    /// The physical address of the first point.
    pub address: u64,
    /// The width, the height, the distance between two lines in bytes, and the
    /// bits of one point.
    pub form: Screen,
}

/// What the kernel gives to the launcher.
#[derive(Clone, Copy, Debug)]
pub struct StartImage<'text, Files> {
    /// All files. One of them has the name `launcher`.
    pub files: Files,
    /// The screen, when there is one.
    pub screen: Option<StartScreen>,
    /// The command line of the kernel.
    pub command_line: &'text str,
}

/// The launcher cannot start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartError {
    /// The start image has no file with the name `launcher`.
    NoLauncher,
    /// The launcher is not a correct program file, or there is no memory for it.
    BadLauncher(CallError),
    /// The start image has too many files, or a text is too long.
    TooLarge,
}

impl From<TooLarge> for StartError {
    fn from(_: TooLarge) -> Self {
        Self::TooLarge
    }
}

impl From<CallError> for StartError {
    fn from(error: CallError) -> Self {
        Self::BadLauncher(error)
    }
}

impl<M: Machine> Kernel<'_, M> {
    /// Starts the launcher and gives it all access that exists at the start. The
    /// kernel starts no other program.
    ///
    /// # Errors
    ///
    /// Returns an error when the start image is not correct.
    pub fn start_launcher<'text>(
        &mut self,
        image: StartImage<'text, impl Iterator<Item = StartFile<'text>> + Clone>,
    ) -> Result<(), StartError> {
        let launcher = image.files.clone().find(|file| file.name == LAUNCHER);
        let launcher = launcher.ok_or(StartError::NoLauncher)?;
        let id = self.make_program(&launcher.block(), FIRST_LIMIT)?;

        let mut page = [0; INFO_SIZE];
        let files = image.files.clone().map(|file| start::File {
            name: file.name,
            size: file.size,
        });
        let screen = image.screen.map(|screen| Screen {
            offset: screen.address % PAGE_SIZE,
            ..screen.form
        });
        start::write(&mut page, screen, image.command_line, files)?;

        for right in [Access::StartRight, Access::DeviceRight, Access::LogRight] {
            self.give(id, right);
        }
        self.memory_new(id, None, PAGE_SIZE)?;
        if let Access::Memory(block, rights) = self.objects.access(id, start::INFO) {
            let page_of_launcher = self.objects.blocks.get(block).map(|block| block.pages);
            if let Some(BlockPages::Few([target, ..])) = page_of_launcher {
                for (index, number) in (0..).zip(page.as_chunks::<8>().0) {
                    self.machine
                        .write(target, index, u64::from_le_bytes(*number));
                }
            }
            self.objects.take(id, start::INFO);
            self.give(id, Access::Memory(block, rights.and(Rights::READ)));
        }
        // Without a screen, a right keeps its place empty until the files have
        // their places.
        if let Some(screen) = image.screen {
            self.give_block(id, screen.block(), Rights::READ_WRITE)?;
        } else {
            self.give(id, Access::LogRight);
        }
        for file in image.files {
            self.give_block(id, file.block(), Rights::READ)?;
        }
        if image.screen.is_none() {
            self.objects.take(id, start::SCREEN);
        }
        self.start(id, Level::Service, 0);
        Ok(())
    }

    pub(super) fn program_new(
        &mut self,
        id: ProgramId,
        file: Index,
        limit: u64,
        port: Index,
        mark: u64,
    ) -> Result<Output, CallError> {
        let Access::Memory(block, rights) = self.objects.access(id, file) else {
            return Err(CallError::NoAccess);
        };
        if !rights.contain(Rights::READ) {
            return Err(CallError::NoAccess);
        }
        let port = self.port(id, port)?;
        self.check_free_place(id)?;
        let block = self.objects.blocks.get(block).ok_or(CallError::NoAccess)?;
        if block.cache != Cache::Normal {
            return Err(CallError::BadArgument);
        }
        let block = Block { ..*block };
        let mark = self.use_mark(id, port, mark)?;
        let new = match self.make_program(&block, limit) {
            Ok(new) => new,
            Err(error) => {
                self.end_mark(mark);
                return Err(error);
            }
        };
        if let Some(program) = self.objects.program(new) {
            program.stop_mark = Some(mark);
        }
        Ok(self.give(id, Access::Program(new)).into())
    }

    pub(super) fn program_give(
        &mut self,
        id: ProgramId,
        program: Index,
        access: Index,
    ) -> Result<Output, CallError> {
        let new = self.new_program(id, program)?;
        // A program with the only access to itself would stay for ever.
        if access == program || self.objects.access(id, access) == Access::Empty {
            return Err(CallError::NoAccess);
        }
        if !self.objects.has_free(new, 1) {
            return Err(CallError::TableFull);
        }
        let access = self.objects.take(id, access);
        let index = self.objects.put(new, access);
        let index = index.map_or(0, |index| index.number().into());
        Ok(numbers([index, 0, 0, 0]))
    }

    pub(super) fn program_start(
        &mut self,
        id: ProgramId,
        program: Index,
        level: Level,
        number: u64,
    ) -> Result<Output, CallError> {
        let new = self.new_program(id, program)?;
        self.start(new, level, number);
        Ok(Output::default())
    }

    pub(super) fn program_stop(&mut self, id: ProgramId, program: Index) -> Result<(), CallError> {
        let Access::Program(program) = self.objects.access(id, program) else {
            return Err(CallError::NoAccess);
        };
        self.stop(program, Some(Stopped::ByOther));
        Ok(())
    }

    /// Handles that nobody has the access to a program any more. A program that
    /// runs continues, but one that did not start can never start.
    pub(super) fn release_program(&mut self, id: ProgramId) {
        let program = self.objects.program(id);
        if program.is_some_and(|program| program.state == State::New) {
            self.stop(id, None);
        }
    }

    /// Stops a program and takes back all that it has. With a reason, the kernel
    /// sends the notice.
    pub(super) fn stop(&mut self, id: ProgramId, reason: Option<Stopped>) {
        let Some(program) = self.objects.program(id) else {
            return;
        };
        let level = program.level;
        match program.state {
            State::New | State::WaitsForAnswer => {}
            State::Ready => self.objects.schedule.remove(level, id.slot()),
            State::Sends(mark, _) => self.remove_sender(mark, id),
            State::Receives(port) => {
                if let Some(port) = self.objects.ports.get_mut(port) {
                    port.receiver = None;
                }
            }
        }
        let place = self.objects.programs.get_mut(id.slot());
        let Some(program) = place.and_then(Option::take) else {
            return;
        };
        if self.running == Some(id) {
            self.running = None;
        }
        // The program does not exist any more. Thus an access that it has to
        // itself does nothing now.
        for number in 1..=u8::MAX {
            if let Some(index) = Index::new(number) {
                let access = self.objects.take(id, index);
                self.release(access);
            }
        }
        self.release_map(&program);
        self.memory.close(id);
        if let Some(mark) = program.stop_mark {
            if let Some(reason) = reason {
                self.notice(mark, reason.number());
            }
            self.end_mark(mark);
        }
    }

    /// Makes a program that did not start yet.
    fn make_program(&mut self, file: &Block, limit: u64) -> Result<ProgramId, CallError> {
        let start = ProgramFile::read(file.size(), |index| file.number(&self.machine, index));
        let head = start.ok_or(CallError::BadArgument)?;
        if limit == 0 || !limit.is_multiple_of(PAGE_SIZE) {
            return Err(CallError::BadArgument);
        }
        let mut places = self.objects.programs.iter().enumerate();
        let (id, next) = places
            .find_map(|(slot, program)| {
                let first = match self.objects.next_ids.get(slot)? {
                    Some(next) => Some(*next),
                    None => ProgramId::first(slot),
                };
                // At the last number, the place is never used again. Otherwise
                // an old access could mean a new program.
                let id = first.filter(|_| program.is_none())?;
                Some((id, id.next()?))
            })
            .ok_or(CallError::NoMemory)?;
        if let Some(place) = self.objects.next_ids.get_mut(id.slot()) {
            *place = Some(next);
        }

        self.memory.open(id, limit / PAGE_SIZE);
        let mut tables = ProgramTables {
            memory: &mut self.memory,
            machine: &mut self.machine,
            payer: id,
        };
        let map = match PageMap::for_program(&mut tables, self.own_map) {
            Ok(map) => map,
            Err(error) => {
                self.memory.close(id);
                return Err(error.into());
            }
        };
        if let Some(place) = self.objects.programs.get_mut(id.slot()) {
            *place = Some(Program {
                id,
                state: State::New,
                level: Level::Program,
                context: Context {
                    general: General::default(),
                    instruction: head.start,
                    flags: FLAGS,
                    stack: PROGRAM_ADDRESSES.end,
                },
                map,
                new_map: true,
                mapped: 0,
                next: None,
                stop_mark: None,
                ports: 0,
                marks: 0,
                blocks: 0,
            });
        }
        if let Err(error) = self.load(id, file, &head) {
            self.stop(id, None);
            return Err(error);
        }
        Ok(id)
    }

    /// Copies the parts of the file into the memory of a new program, and makes
    /// its stack.
    fn load(&mut self, id: ProgramId, file: &Block, head: &ProgramFile) -> Result<(), CallError> {
        for part in head.parts() {
            let addresses = part.addresses();
            let in_file = part.address..part.address.saturating_add(part.size_in_file);
            let mut start = Page::with(addresses.start).address();
            while start < addresses.end {
                let page = self.memory.take(&mut self.machine, id)?;
                let end = start.saturating_add(PAGE_SIZE);
                let copied: Range<u64> = in_file.start.max(start)..in_file.end.min(end);
                if !copied.is_empty() {
                    let offset = |address: u64| {
                        let distance = address.saturating_sub(part.address);
                        part.offset.saturating_add(distance)
                    };
                    let from = offset(copied.start)..offset(copied.end);
                    let place = copied.start.saturating_sub(start);
                    file.copy(&mut self.machine, from, page, place);
                }
                self.add_page(id, start, Mapped::new(page, part.permission))?;
                start = end;
            }
        }
        let end = PROGRAM_ADDRESSES.end;
        let mut start = end.saturating_sub(STACK_SIZE);
        while start < end {
            let page = self.memory.take(&mut self.machine, id)?;
            self.add_page(id, start, Mapped::new(page, Permission::ReadWrite))?;
            start = start.saturating_add(PAGE_SIZE);
        }
        Ok(())
    }

    fn start(&mut self, id: ProgramId, level: Level, number: u64) {
        if let Some(program) = self.objects.program(id) {
            program.state = State::Ready;
            program.level = level;
            program.context.general.rdi = number;
            self.objects.schedule.start(level, id.slot());
        }
    }

    /// Returns a program that did not start yet.
    fn new_program(&mut self, id: ProgramId, program: Index) -> Result<ProgramId, CallError> {
        let Access::Program(new) = self.objects.access(id, program) else {
            return Err(CallError::NoAccess);
        };
        match self.objects.program(new) {
            Some(program) if program.state == State::New => Ok(new),
            _ => Err(CallError::NoAccess),
        }
    }

    pub(super) fn interrupt_new(
        &mut self,
        id: ProgramId,
        device: Index,
        port: Index,
        mark: u64,
    ) -> Result<Output, CallError> {
        self.check(id, device, Access::DeviceRight)?;
        let port = self.port(id, port)?;
        let mut interrupts = self.objects.interrupts.iter();
        let number = interrupts
            .position(Option::is_none)
            .ok_or(CallError::NoMemory)?;
        let mark = self.use_mark(id, port, mark)?;
        if let Some(interrupt) = self.objects.interrupts.get_mut(number) {
            *interrupt = Some(mark);
        }
        let (address, value) = self.machine.interrupt_message(number);
        Ok(Message::new([address, value, 0, 0]).into())
    }
}

impl StartFile<'_> {
    const fn block(&self) -> Block {
        Block {
            pages: BlockPages::Piece(self.start),
            count: self.size.div_ceil(PAGE_SIZE),
            cache: Cache::Normal,
            users: 1,
            maker: None,
        }
    }
}

impl StartScreen {
    const fn block(&self) -> Block {
        let start = Page::with(self.address);
        let size = self.form.pitch.saturating_mul(self.form.height);
        let end = self.address.saturating_add(size);
        let size = end.saturating_sub(start.address());
        Block {
            pages: BlockPages::Piece(start),
            count: size.div_ceil(PAGE_SIZE),
            cache: Cache::Screen,
            users: 1,
            maker: None,
        }
    }
}
