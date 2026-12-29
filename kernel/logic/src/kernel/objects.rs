// SPDX-License-Identifier: GPL-3.0-or-later

//! The objects of the kernel.

use messages::call::{Index, Level, Message, NEVER, Registers, Rights};

use super::pool::{Key, Pool};
use crate::map::{Cache, PageMap};
use crate::memory::{PROGRAMS, ProgramId};
use crate::pages::Page;
use crate::schedule::Schedule;

/// The number of places in the table of a program. Place 0 is always empty.
pub(super) const TABLE: usize = 256;

/// How many objects of each kind one program can make. When a program gives an
/// object to a different one, it still counts for the program that made it.
pub(super) const PORTS_OF_PROGRAM: u16 = 32;
pub(super) const MARKS_OF_PROGRAM: u16 = 128;
pub(super) const BLOCKS_OF_PROGRAM: u16 = 128;

const PORTS: usize = PROGRAMS * 32;
const MARKS: usize = PROGRAMS * 128;
const BLOCKS: usize = PROGRAMS * 128;

/// The number of interrupts for devices.
pub const INTERRUPTS: usize = 32;

/// One access in the table of a program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Access {
    #[default]
    Empty,
    Port(Key<Port>),
    Connection(Key<Mark>),
    /// The program that waits for the answer.
    Answer(ProgramId),
    Memory(Key<Block>, Rights),
    Program(ProgramId),
    StartRight,
    DeviceRight,
    LogRight,
}

/// The place where one program receives messages. It has one owner.
#[derive(Debug, Default)]
pub(super) struct Port {
    /// The program that waits for a message.
    pub(super) receiver: Option<ProgramId>,
    /// The programs that wait to send. `Program::next` is the next one.
    pub(super) senders: Ends<ProgramId>,
    /// All marks of the port. `Mark::next` is the next one.
    pub(super) marks: Option<Key<Mark>>,
    /// The marks with a notice that waits. `Mark::next_notice` is the next one.
    pub(super) notices: Ends<Key<Mark>>,
    pub(super) maker: Option<ProgramId>,
}

/// The first and the last one of a list.
#[derive(Debug)]
pub(super) struct Ends<T> {
    pub(super) first: Option<T>,
    pub(super) last: Option<T>,
}

impl<T> Default for Ends<T> {
    fn default() -> Self {
        Self {
            first: None,
            last: None,
        }
    }
}

/// One mark of a port. All connections with this mark use it, and it has the
/// place for the notice that waits. Thus a notice never needs new memory.
#[derive(Debug)]
pub(super) struct Mark {
    /// `None` when the port does not exist any more.
    pub(super) port: Option<Key<Port>>,
    pub(super) number: u64,
    /// The connections, programs and interrupts that can send with this mark.
    pub(super) users: u32,
    /// The notice that waits, or `None`.
    pub(super) notice: Option<u64>,
    /// The time of the timer, or `NEVER`.
    pub(super) timer: u64,
    pub(super) next: Option<Key<Mark>>,
    pub(super) next_notice: Option<Key<Mark>>,
    pub(super) maker: ProgramId,
}

impl Mark {
    pub(super) const fn new(port: Key<Port>, number: u64, maker: ProgramId) -> Self {
        Self {
            port: Some(port),
            number,
            users: 0,
            notice: None,
            timer: NEVER,
            next: None,
            next_notice: None,
            maker,
        }
    }
}

/// Some pages that a program can use with an access of the kind memory.
#[derive(Debug)]
pub(super) struct Block {
    pub(super) pages: BlockPages,
    /// The number of pages.
    pub(super) count: u64,
    pub(super) cache: Cache,
    /// The number of accesses.
    pub(super) users: u32,
    pub(super) maker: Option<ProgramId>,
}

/// Where the pages of a block are.
#[derive(Clone, Copy, Debug)]
pub(super) enum BlockPages {
    /// Up to 8 pages.
    Few([Page; 8]),
    /// Up to 8 tables, each with the addresses of 512 pages.
    Many([Page; 8]),
    /// All pages follow the first one.
    Piece(Page),
}

/// What a program does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    /// It did not start yet.
    New,
    /// It runs, or it is ready to run.
    Ready,
    /// Its message waits in the queue of a port.
    Sends(Key<Mark>, Message),
    /// The receiver has its message.
    WaitsForAnswer,
    /// It waits for a message.
    Receives(Key<Port>),
}

/// The registers of a program. The names are those of the processor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
#[expect(missing_docs, reason = "each field has the name of its register")]
pub struct General {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rbp: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rbx: u64,
    pub rax: u64,
}

/// All registers that the kernel keeps for a program that does not run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Context {
    /// The registers for numbers.
    pub general: General,
    /// The address of the next instruction.
    pub instruction: u64,
    /// The state of the processor for this program.
    pub flags: u64,
    /// The address of the stack.
    pub stack: u64,
}

impl Context {
    pub(super) const fn call(&self) -> Registers {
        let General {
            rax,
            rdi,
            rsi,
            rdx,
            r8,
            r9,
            r10,
            r12,
            ..
        } = self.general;
        Registers {
            rax,
            rdi,
            rsi,
            rdx,
            r8,
            r9,
            r10,
            r12,
        }
    }

    pub(super) const fn set_call(&mut self, registers: Registers) {
        let Registers {
            rax,
            rdi,
            rsi,
            rdx,
            r8,
            r9,
            r10,
            r12,
        } = registers;
        self.general = General {
            r12,
            r10,
            r9,
            r8,
            rdi,
            rsi,
            rdx,
            rax,
            ..self.general
        };
    }
}

/// One start of a program.
#[derive(Debug)]
pub(super) struct Program {
    pub(super) id: ProgramId,
    pub(super) state: State,
    pub(super) level: Level,
    pub(super) context: Context,
    pub(super) map: PageMap,
    /// The processor did not use the map yet, so its address cache can have old
    /// entries for this place.
    pub(super) new_map: bool,
    /// The number of addresses of blocks in the map.
    pub(super) mapped: u64,
    /// The next program that waits to send to the same port.
    pub(super) next: Option<ProgramId>,
    /// The mark for the notice that this program stopped.
    pub(super) stop_mark: Option<Key<Mark>>,
    pub(super) ports: u16,
    pub(super) marks: u16,
    pub(super) blocks: u16,
}

/// All objects of the kernel. This is large, so the kernel has one fixed place
/// for it and never copies it.
#[derive(Debug)]
pub struct Objects {
    pub(super) programs: [Option<Program>; PROGRAMS],
    pub(super) tables: [[Access; TABLE]; PROGRAMS],
    /// The number that the next program at this place gets. `None` before the
    /// first one.
    pub(super) next_ids: [Option<ProgramId>; PROGRAMS],
    pub(super) ports: Pool<Port, PORTS>,
    pub(super) marks: Pool<Mark, MARKS>,
    pub(super) blocks: Pool<Block, BLOCKS>,
    pub(super) interrupts: [Option<Key<Mark>>; INTERRUPTS],
    pub(super) schedule: Schedule,
}

impl Objects {
    /// Returns the objects of a kernel without a program.
    #[must_use]
    #[expect(
        clippy::new_without_default,
        clippy::large_stack_arrays,
        reason = "the kernel makes this value before it starts, so it is never on the stack"
    )]
    pub const fn new() -> Self {
        Self {
            programs: [const { None }; PROGRAMS],
            tables: [[Access::Empty; TABLE]; PROGRAMS],
            next_ids: [None; PROGRAMS],
            ports: Pool::new(),
            marks: Pool::new(),
            blocks: Pool::new(),
            interrupts: [None; INTERRUPTS],
            schedule: Schedule::new(),
        }
    }

    pub(super) fn program(&mut self, id: ProgramId) -> Option<&mut Program> {
        let program = self.programs.get_mut(id.slot())?.as_mut()?;
        (program.id == id).then_some(program)
    }

    /// Returns the access of a program. An empty place gives `Access::Empty`.
    pub(super) fn access(&self, program: ProgramId, index: Index) -> Access {
        let table = self.tables.get(program.slot());
        let access = table.and_then(|table| table.get(usize::from(index.number())));
        access.copied().unwrap_or_default()
    }

    /// Takes the access of a program out of its table.
    pub(super) fn take(&mut self, program: ProgramId, index: Index) -> Access {
        let table = self.tables.get_mut(program.slot());
        let access = table.and_then(|table| table.get_mut(usize::from(index.number())));
        access.map_or_default(core::mem::take)
    }

    /// Puts an access into the first free place. Returns `None` when there is
    /// none.
    pub(super) fn put(&mut self, program: ProgramId, access: Access) -> Option<Index> {
        let table = self.tables.get_mut(program.slot())?;
        for number in 1..=u8::MAX {
            let place = table.get_mut(usize::from(number))?;
            if *place == Access::Empty {
                *place = access;
                return Index::new(number);
            }
        }
        None
    }

    /// Returns if the table of a program has so many free places.
    pub(super) fn has_free(&self, program: ProgramId, count: usize) -> bool {
        let table = self.tables.get(program.slot()).into_iter().flatten();
        let free = table.skip(1).filter(|access| **access == Access::Empty);
        free.take(count).count() == count
    }
}
