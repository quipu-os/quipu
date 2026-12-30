// SPDX-License-Identifier: MIT OR Apache-2.0

//! The kernel calls.
//!
//! A program puts a [`Request`] into its registers, and uses the instruction
//! `syscall`. The kernel puts the [`Output`] or a [`CallError`] into the same
//! registers. `rcx` and `r11` lose their value, because the processor uses them.
//! All other registers keep it, also those that a call does not name.

use core::fmt::{Display, Formatter, Result as FormatResult};
use core::num::NonZeroU8;

/// The size of a page of memory in bytes.
pub const PAGE_SIZE: u64 = 4096;

/// The largest size in bytes for one call of `memory_new`, `memory_map` or
/// `memory_unmap`: 16 MiB. The kernel does not interrupt itself, so a larger
/// call would stop the other programs for too long.
pub const LARGEST_PIECE: u64 = 16 << 20;

/// The largest text in bytes for one call of `log`.
pub const LARGEST_LOG: u64 = 1024;

/// The first memory limit for a program in bytes: 64 MiB.
pub const FIRST_LIMIT: u64 = 64 << 20;

/// The time of a timer that never comes. It stops a timer.
pub const NEVER: u64 = u64::MAX;

/// The registers of a kernel call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(missing_docs, reason = "each field has the name of its register")]
pub struct Registers {
    pub rax: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rdx: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r12: u64,
}

/// The name of an access: its place in the table of the program. The first
/// place is 1, because 0 means "no access".
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Index(NonZeroU8);

impl Index {
    /// The first place of the table.
    pub const FIRST: Self = Self(NonZeroU8::MIN);

    /// Returns the index that comes `steps` places after this one, but not more
    /// than the last one.
    #[must_use]
    pub const fn after(self, steps: u8) -> Self {
        Self(self.0.saturating_add(steps))
    }

    /// Returns the index with this number. Returns `None` for 0.
    #[must_use]
    pub const fn new(number: u8) -> Option<Self> {
        match NonZeroU8::new(number) {
            Some(number) => Some(Self(number)),
            None => None,
        }
    }

    /// Returns the number of the place, from 1 to 255.
    #[must_use]
    pub const fn number(self) -> u8 {
        self.0.get()
    }

    /// Reads an index that must exist.
    fn read(register: u64) -> Result<Self, CallError> {
        Self::read_optional(register)?.ok_or(CallError::NoAccess)
    }

    /// Reads an index that can be 0.
    fn read_optional(register: u64) -> Result<Option<Self>, CallError> {
        // The table has 256 places, so a larger number names no access.
        let number = u8::try_from(register).map_err(|_| CallError::NoAccess)?;
        Ok(Self::new(number))
    }

    /// Returns the value of a register for an index that can be missing.
    fn register(index: Option<Self>) -> u64 {
        index.map_or(0, |index| index.number().into())
    }
}

/// A message or an answer: four numbers, and one access when there is one.
///
/// The access goes to the receiver, and the sender does not have it any more. To
/// keep it, the sender makes a copy first. When the call gives an error, the
/// sender still has the access.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Message {
    /// The four numbers.
    pub numbers: [u64; 4],
    /// The access that the message gives.
    pub access: Option<Index>,
}

impl Message {
    /// Makes a message without an access.
    #[must_use]
    pub const fn new(numbers: [u64; 4]) -> Self {
        Self {
            numbers,
            access: None,
        }
    }
}

/// What an access to memory permits. The rights are bits, so that a copy can
/// have fewer of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rights(u64);

impl Rights {
    /// Read the memory.
    pub const READ: Self = Self(1);
    /// Read and write the memory.
    pub const READ_WRITE: Self = Self(0b011);
    /// Read the memory and run it as code.
    pub const READ_RUN: Self = Self(0b101);
    /// All rights.
    pub const ALL: Self = Self(0b111);

    /// Returns if these rights contain all of the `other` ones.
    #[must_use]
    pub const fn contain(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Returns the rights that are in both.
    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }
}

/// How a program uses the pages at an address. No value permits write and run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// Only read.
    Read,
    /// Read and write.
    ReadWrite,
    /// Read, and run as code.
    ReadRun,
}

impl Use {
    /// Returns the rights that an access needs for this use.
    #[must_use]
    pub const fn rights(self) -> Rights {
        match self {
            Self::Read => Rights::READ,
            Self::ReadWrite => Rights::READ_WRITE,
            Self::ReadRun => Rights::READ_RUN,
        }
    }

    const fn read(register: u64) -> Result<Self, CallError> {
        match register {
            1 => Ok(Self::Read),
            0b011 => Ok(Self::ReadWrite),
            0b101 => Ok(Self::ReadRun),
            _ => Err(CallError::BadArgument),
        }
    }
}

/// The level of a program. A service that is ready always runs before a
/// program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// A service or a driver.
    Service,
    /// All other programs.
    Program,
}

impl Level {
    const fn register(self) -> u64 {
        match self {
            Self::Service => 1,
            Self::Program => 2,
        }
    }

    const fn read(register: u64) -> Result<Self, CallError> {
        match register {
            1 => Ok(Self::Service),
            2 => Ok(Self::Program),
            _ => Err(CallError::BadArgument),
        }
    }
}

/// One kernel call.
///
/// The comments name the results that are in the [`Output`]. A size or an
/// address of memory is always a multiple of [`PAGE_SIZE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// Sends a message and waits for the answer.
    ///
    /// The output is the answer.
    Send {
        /// An access of the kind connection.
        connection: Index,
        /// The message.
        message: Message,
    },
    /// Answers a message, if there is one to answer, and waits for the next
    /// message.
    ///
    /// The output is the message, its mark, and the access to answer it. A
    /// notice has no access to answer, and its number is the first number. The
    /// program needs two free places in its table.
    ///
    /// When the program that waits for the answer stopped, the answer goes
    /// away. This is not an error.
    Receive {
        /// An access of the kind port.
        port: Index,
        /// An access of the kind answer, and the answer.
        answer: Option<(Index, Message)>,
    },
    /// Sends a notice and does not wait.
    Notify {
        /// An access of the kind connection.
        connection: Index,
        /// The number. The kernel joins it with OR to the number of a notice
        /// with the same mark that still waits.
        number: u64,
    },
    /// Stops this program.
    Stop {
        /// The result. 0 is good.
        result: u32,
    },
    /// Makes a port. The output has the access.
    PortNew,
    /// Makes a connection to a port. The output has the access.
    ConnectionNew {
        /// An access of the kind port.
        port: Index,
        /// The mark that the kernel puts on each message.
        mark: u64,
    },
    /// Makes a copy of an access. The output has the access.
    ///
    /// A copy is not possible for a port, an answer or a program, because each
    /// of them has one owner.
    AccessCopy {
        /// The access.
        access: Index,
        /// The rights that the copy of an access to memory can have. It gets
        /// only those that the access has too. For other kinds, this has no
        /// effect.
        rights: Rights,
    },
    /// Releases an access.
    ///
    /// Without its port, a waiting sender gets the error
    /// [`OtherStopped`](CallError::OtherStopped). The same occurs without the
    /// access to answer it. A program that did not start yet goes away.
    AccessDrop {
        /// The access.
        access: Index,
    },
    /// Gets new pages, which contain zeros. The output has an access to them
    /// with all rights.
    MemoryNew {
        /// The device right. With it, the pages are in one piece, and the first
        /// number of the output is their physical address. They never become
        /// free memory, because a device can still write to them when its driver
        /// stopped.
        device: Option<Index>,
        /// The size in bytes, up to [`LARGEST_PIECE`].
        size: u64,
    },
    /// Gives access to the registers of a device. The output has an access to
    /// read and write them.
    ///
    /// With 0 for the address and the size, it is the access to the list of
    /// devices (PCI). The first number of the output is then its size.
    MemoryDevice {
        /// The device right.
        device: Index,
        /// The physical address.
        address: u64,
        /// The size in bytes, up to [`LARGEST_PIECE`].
        size: u64,
    },
    /// Puts pages at an address.
    ///
    /// A page that one program can change cannot run as code at the same time,
    /// also not in a different program.
    MemoryMap {
        /// An access of the kind memory.
        memory: Index,
        /// The address for the first page.
        address: u64,
        /// The distance in bytes from the start of the memory.
        offset: u64,
        /// The size in bytes, up to [`LARGEST_PIECE`].
        size: u64,
        /// How the program uses the pages.
        usage: Use,
    },
    /// Removes pages from an address.
    MemoryUnmap {
        /// The address of the first page.
        address: u64,
        /// The size in bytes, up to [`LARGEST_PIECE`].
        size: u64,
    },
    /// Makes a program from a program file (ELF). The output has the access to
    /// the program, which does not run yet.
    ProgramNew {
        /// The start right.
        right: Index,
        /// An access to the memory with the file.
        file: Index,
        /// The memory limit in bytes.
        limit: u64,
        /// The port that gets a notice when the program stopped. The number of
        /// the notice is a [`Stopped`](crate::Stopped).
        port: Index,
        /// The mark of this notice.
        mark: u64,
    },
    /// Puts an access into the table of a program that did not start yet. The
    /// first number of the output is its index there. The first access gets the
    /// index 1, the next one 2, and so on.
    ProgramGive {
        /// An access of the kind program.
        program: Index,
        /// The access to give.
        access: Index,
    },
    /// Starts a program.
    ProgramStart {
        /// An access of the kind program.
        program: Index,
        /// The level at which it runs.
        level: Level,
        /// A number for the program. It is in the register `rdi` when the
        /// program starts.
        number: u64,
    },
    /// Stops a program. When it is already stopped, this does nothing.
    ProgramStop {
        /// An access of the kind program.
        program: Index,
    },
    /// Connects an interrupt of a device to a port.
    ///
    /// The first two numbers of the output are the address and the value that
    /// the device must write for this interrupt (MSI). The number of each
    /// notice is 1.
    InterruptNew {
        /// The device right.
        device: Index,
        /// An access of the kind port.
        port: Index,
        /// The mark of the notices.
        mark: u64,
    },
    /// The first number of the output is the time since the start. The second
    /// one is the time of the start in UTC, since 1970-01-01. Both are in
    /// nanoseconds.
    Time,
    /// Sends a notice to a port at a given time. The number of the notice is 1.
    ///
    /// For each port and mark, there is one timer. A second call changes its
    /// time.
    Timer {
        /// An access of the kind port.
        port: Index,
        /// The mark of the notice.
        mark: u64,
        /// The time since the start in nanoseconds, or [`NEVER`].
        time: u64,
    },
    /// Writes one line of text to the serial port.
    Log {
        /// The log right.
        right: Index,
        /// The address of the text (UTF-8).
        address: u64,
        /// Its size in bytes, up to [`LARGEST_LOG`].
        size: u64,
    },
}

const SEND: u64 = 1;
const RECEIVE: u64 = 2;
const NOTIFY: u64 = 3;
const STOP: u64 = 4;
const PORT_NEW: u64 = 5;
const CONNECTION_NEW: u64 = 6;
const ACCESS_COPY: u64 = 7;
const ACCESS_DROP: u64 = 8;
const MEMORY_NEW: u64 = 9;
const MEMORY_DEVICE: u64 = 10;
const MEMORY_MAP: u64 = 11;
const MEMORY_UNMAP: u64 = 12;
const PROGRAM_NEW: u64 = 13;
const PROGRAM_GIVE: u64 = 14;
const PROGRAM_START: u64 = 15;
const PROGRAM_STOP: u64 = 16;
const INTERRUPT_NEW: u64 = 17;
const TIME: u64 = 18;
const TIMER: u64 = 19;
const LOG: u64 = 20;

impl Request {
    /// Returns the registers for this call.
    #[must_use]
    #[expect(clippy::too_many_lines, reason = "it has one part for each call")]
    pub fn registers(self) -> Registers {
        let call = |rax| Registers {
            rax,
            ..Registers::default()
        };
        let with = |rax, access: Index| Registers {
            rdi: access.number().into(),
            ..call(rax)
        };
        match self {
            Self::Send {
                connection,
                message,
            } => with(SEND, connection).message(message),
            Self::Receive { port, answer } => {
                let (answer, message) = answer.unzip();
                Registers {
                    r12: Index::register(answer),
                    ..with(RECEIVE, port).message(message.unwrap_or_default())
                }
            }
            Self::Notify { connection, number } => Registers {
                rsi: number,
                ..with(NOTIFY, connection)
            },
            Self::Stop { result } => Registers {
                rsi: result.into(),
                ..call(STOP)
            },
            Self::PortNew => call(PORT_NEW),
            Self::ConnectionNew { port, mark } => Registers {
                rsi: mark,
                ..with(CONNECTION_NEW, port)
            },
            Self::AccessCopy { access, rights } => Registers {
                rsi: rights.0,
                ..with(ACCESS_COPY, access)
            },
            Self::AccessDrop { access } => with(ACCESS_DROP, access),
            Self::MemoryNew { device, size } => Registers {
                rdi: Index::register(device),
                rsi: size,
                ..call(MEMORY_NEW)
            },
            Self::MemoryDevice {
                device,
                address,
                size,
            } => Registers {
                rsi: address,
                rdx: size,
                ..with(MEMORY_DEVICE, device)
            },
            Self::MemoryMap {
                memory,
                address,
                offset,
                size,
                usage,
            } => Registers {
                rsi: address,
                rdx: offset,
                r8: size,
                r9: usage.rights().0,
                ..with(MEMORY_MAP, memory)
            },
            Self::MemoryUnmap { address, size } => Registers {
                rsi: address,
                rdx: size,
                ..call(MEMORY_UNMAP)
            },
            Self::ProgramNew {
                right,
                file,
                limit,
                port,
                mark,
            } => Registers {
                rsi: file.number().into(),
                rdx: limit,
                r8: port.number().into(),
                r9: mark,
                ..with(PROGRAM_NEW, right)
            },
            Self::ProgramGive { program, access } => Registers {
                r10: access.number().into(),
                ..with(PROGRAM_GIVE, program)
            },
            Self::ProgramStart {
                program,
                level,
                number,
            } => Registers {
                rsi: level.register(),
                rdx: number,
                ..with(PROGRAM_START, program)
            },
            Self::ProgramStop { program } => with(PROGRAM_STOP, program),
            Self::InterruptNew { device, port, mark } => Registers {
                rsi: port.number().into(),
                rdx: mark,
                ..with(INTERRUPT_NEW, device)
            },
            Self::Time => call(TIME),
            Self::Timer { port, mark, time } => Registers {
                rsi: mark,
                rdx: time,
                ..with(TIMER, port)
            },
            Self::Log {
                right,
                address,
                size,
            } => Registers {
                rsi: address,
                rdx: size,
                ..with(LOG, right)
            },
        }
    }

    /// Reads a call from the registers.
    ///
    /// # Errors
    ///
    /// - `UnknownCall`: there is no call with this number.
    /// - `NoAccess`: an index is 0 or more than 255.
    /// - `BadArgument`: a different register has a value that has no meaning.
    pub fn read(registers: &Registers) -> Result<Self, CallError> {
        let access = || Index::read(registers.rdi);
        let request = match registers.rax {
            SEND => Self::Send {
                connection: access()?,
                message: registers.read_message()?,
            },
            RECEIVE => Self::Receive {
                port: access()?,
                answer: match Index::read_optional(registers.r12)? {
                    Some(answer) => Some((answer, registers.read_message()?)),
                    None => None,
                },
            },
            NOTIFY => Self::Notify {
                connection: access()?,
                number: registers.rsi,
            },
            STOP => Self::Stop {
                result: u32::try_from(registers.rsi).map_err(|_| CallError::BadArgument)?,
            },
            PORT_NEW => Self::PortNew,
            CONNECTION_NEW => Self::ConnectionNew {
                port: access()?,
                mark: registers.rsi,
            },
            ACCESS_COPY => Self::AccessCopy {
                access: access()?,
                rights: Rights(registers.rsi & Rights::ALL.0),
            },
            ACCESS_DROP => Self::AccessDrop { access: access()? },
            MEMORY_NEW => Self::MemoryNew {
                device: Index::read_optional(registers.rdi)?,
                size: registers.rsi,
            },
            MEMORY_DEVICE => Self::MemoryDevice {
                device: access()?,
                address: registers.rsi,
                size: registers.rdx,
            },
            MEMORY_MAP => Self::MemoryMap {
                memory: access()?,
                address: registers.rsi,
                offset: registers.rdx,
                size: registers.r8,
                usage: Use::read(registers.r9)?,
            },
            MEMORY_UNMAP => Self::MemoryUnmap {
                address: registers.rsi,
                size: registers.rdx,
            },
            PROGRAM_NEW => Self::ProgramNew {
                right: access()?,
                file: Index::read(registers.rsi)?,
                limit: registers.rdx,
                port: Index::read(registers.r8)?,
                mark: registers.r9,
            },
            PROGRAM_GIVE => Self::ProgramGive {
                program: access()?,
                access: Index::read(registers.r10)?,
            },
            PROGRAM_START => Self::ProgramStart {
                program: access()?,
                level: Level::read(registers.rsi)?,
                number: registers.rdx,
            },
            PROGRAM_STOP => Self::ProgramStop { program: access()? },
            INTERRUPT_NEW => Self::InterruptNew {
                device: access()?,
                port: Index::read(registers.rsi)?,
                mark: registers.rdx,
            },
            TIME => Self::Time,
            TIMER => Self::Timer {
                port: access()?,
                mark: registers.rsi,
                time: registers.rdx,
            },
            LOG => Self::Log {
                right: access()?,
                address: registers.rsi,
                size: registers.rdx,
            },
            _ => return Err(CallError::UnknownCall),
        };
        Ok(request)
    }
}

/// The result of a call. The parts that a call does not use are empty.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Output {
    /// The numbers and the access that the call gives.
    pub message: Message,
    /// Only for `receive`: the mark of the message, and the access to answer it.
    pub received: Option<Received>,
}

impl From<Message> for Output {
    fn from(message: Message) -> Self {
        Self {
            message,
            received: None,
        }
    }
}

/// What `receive` gives in addition to the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Received {
    /// The mark of the connection that sent the message.
    pub mark: u64,
    /// The access to answer the message. A notice has none.
    pub answer: Option<Index>,
}

/// A kernel call did nothing, because of this error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallError {
    /// The index is empty, or the access does not permit this.
    NoAccess,
    /// The receiver stopped before it answered.
    OtherStopped,
    /// There is no call with this number.
    UnknownCall,
    /// A number or an address is not correct.
    BadArgument,
    /// The memory limit of the program is reached, or the memory is full.
    NoMemory,
    /// The table of the program has no free place.
    TableFull,
}

const ERRORS: [(u64, CallError); 6] = [
    (1, CallError::NoAccess),
    (2, CallError::OtherStopped),
    (3, CallError::UnknownCall),
    (4, CallError::BadArgument),
    (5, CallError::NoMemory),
    (6, CallError::TableFull),
];

impl core::error::Error for CallError {}

impl Display for CallError {
    fn fmt(&self, formatter: &mut Formatter) -> FormatResult {
        formatter.write_str(match self {
            Self::NoAccess => "no access",
            Self::OtherStopped => "the other program stopped",
            Self::UnknownCall => "unknown call",
            Self::BadArgument => "a number or an address is not correct",
            Self::NoMemory => "no memory",
            Self::TableFull => "the table is full",
        })
    }
}

impl Registers {
    fn message(self, message: Message) -> Self {
        let [rsi, rdx, r8, r9] = message.numbers;
        Self {
            rsi,
            rdx,
            r8,
            r9,
            r10: Index::register(message.access),
            ..self
        }
    }

    fn read_message(&self) -> Result<Message, CallError> {
        Ok(Message {
            numbers: [self.rsi, self.rdx, self.r8, self.r9],
            access: Index::read_optional(self.r10)?,
        })
    }

    /// Puts the result of a call into the registers. An error changes only
    /// `rax`. Only a result of `receive` changes `rdi` and `r12`.
    pub fn set_result(&mut self, result: Result<Output, CallError>) {
        match result {
            Ok(output) => {
                self.rax = 0;
                *self = self.message(output.message);
                if let Some(received) = output.received {
                    self.rdi = received.mark;
                    self.r12 = Index::register(received.answer);
                }
            }
            Err(error) => {
                let number = ERRORS.iter().find(|(_, other)| *other == error);
                self.rax = number.map_or(u64::MAX, |(number, _)| *number);
            }
        }
    }

    /// Returns the result of a call. `received` says if the call was `receive`.
    ///
    /// # Errors
    ///
    /// Returns the error of the call.
    pub fn result(&self, received: bool) -> Result<Output, CallError> {
        if self.rax != 0 {
            let error = ERRORS.iter().find(|(number, _)| *number == self.rax);
            // The kernel gives only the numbers of the list.
            return Err(error.map_or(CallError::UnknownCall, |(_, error)| *error));
        }
        let received = if received {
            Some(Received {
                mark: self.rdi,
                answer: Index::read_optional(self.r12)?,
            })
        } else {
            None
        };
        Ok(Output {
            message: self.read_message()?,
            received,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CallError, Index, Level, Message, Output, Received, Registers, Request, Rights, Use,
    };

    const A: Index = Index::new(7).unwrap();
    const B: Index = Index::new(255).unwrap();
    const MESSAGE: Message = Message {
        numbers: [1, 2, 3, u64::MAX],
        access: Some(B),
    };

    /// One call of each kind, in the order of the specification.
    const CALLS: [Request; 20] = [
        Request::Send {
            connection: A,
            message: MESSAGE,
        },
        Request::Receive {
            port: A,
            answer: Some((B, MESSAGE)),
        },
        Request::Notify {
            connection: A,
            number: 5,
        },
        Request::Stop { result: 5 },
        Request::PortNew,
        Request::ConnectionNew { port: A, mark: 5 },
        Request::AccessCopy {
            access: A,
            rights: Rights::READ_RUN,
        },
        Request::AccessDrop { access: A },
        Request::MemoryNew {
            device: Some(A),
            size: 5,
        },
        Request::MemoryDevice {
            device: A,
            address: 5,
            size: 6,
        },
        Request::MemoryMap {
            memory: A,
            address: 5,
            offset: 6,
            size: 7,
            usage: Use::ReadRun,
        },
        Request::MemoryUnmap {
            address: 5,
            size: 6,
        },
        Request::ProgramNew {
            right: A,
            file: B,
            limit: 5,
            port: A,
            mark: 6,
        },
        Request::ProgramGive {
            program: A,
            access: B,
        },
        Request::ProgramStart {
            program: A,
            level: Level::Program,
            number: 5,
        },
        Request::ProgramStop { program: A },
        Request::InterruptNew {
            device: A,
            port: B,
            mark: 5,
        },
        Request::Time,
        Request::Timer {
            port: A,
            mark: 5,
            time: 6,
        },
        Request::Log {
            right: A,
            address: 5,
            size: 6,
        },
    ];

    #[test]
    fn calls_have_the_numbers_of_the_specification() {
        for (number, call) in (1..).zip(CALLS) {
            assert_eq!(call.registers().rax, number, "{call:?}");
        }
    }

    #[test]
    fn kernel_reads_the_same_call_from_the_registers() {
        for call in CALLS {
            assert_eq!(Request::read(&call.registers()), Ok(call));
        }
        for call in [
            Request::Receive {
                port: A,
                answer: None,
            },
            Request::MemoryNew {
                device: None,
                size: 5,
            },
        ] {
            assert_eq!(Request::read(&call.registers()), Ok(call));
        }
    }

    #[test]
    fn messages_use_the_registers_of_the_specification() {
        let message = Registers {
            rdi: 7,
            rsi: 1,
            rdx: 2,
            r8: 3,
            r9: u64::MAX,
            r10: 255,
            ..Registers::default()
        };
        let [send, receive, ..] = CALLS.map(Request::registers);
        assert_eq!(send, Registers { rax: 1, ..message });
        let expected = Registers {
            rax: 2,
            r12: 255,
            ..message
        };
        assert_eq!(receive, expected);
    }

    #[test]
    fn number_without_a_call_is_unknown() {
        for rax in [0, 21, u64::MAX] {
            let registers = Registers {
                rax,
                rdi: 1,
                ..Registers::default()
            };
            assert_eq!(Request::read(&registers), Err(CallError::UnknownCall));
        }
    }

    #[test]
    fn index_that_is_not_in_the_table_is_no_access() {
        for rdi in [0, 256, 257, u64::MAX] {
            let registers = Registers {
                rdi,
                ..CALLS[0].registers()
            };
            assert_eq!(Request::read(&registers), Err(CallError::NoAccess));
        }
        let give = Registers {
            r10: 256,
            ..CALLS[0].registers()
        };
        assert_eq!(Request::read(&give), Err(CallError::NoAccess));
    }

    #[test]
    fn no_use_of_memory_permits_write_and_run() {
        let map = CALLS[10].registers();
        for r9 in [0, 2, 4, 0b110, 0b111, 1 << 32 | 1] {
            let registers = Registers { r9, ..map };
            assert_eq!(Request::read(&registers), Err(CallError::BadArgument));
        }
    }

    #[test]
    fn program_reads_the_output_of_the_kernel() {
        let mut registers = CALLS[1].registers();
        let output = Output {
            message: MESSAGE,
            received: Some(Received {
                mark: 41,
                answer: Some(A),
            }),
        };
        registers.set_result(Ok(output));
        assert_eq!(registers.result(true), Ok(output));
    }

    #[test]
    fn only_receive_changes_the_first_and_the_last_register() {
        let mut registers = CALLS[1].registers();
        registers.set_result(Ok(Output::default()));
        assert_eq!((registers.rdi, registers.r12), (7, 255));
        assert_eq!(registers.result(false), Ok(Output::default()));
    }

    #[test]
    fn errors_have_the_numbers_of_the_specification() {
        for (number, error) in (1..).zip([
            CallError::NoAccess,
            CallError::OtherStopped,
            CallError::UnknownCall,
            CallError::BadArgument,
            CallError::NoMemory,
            CallError::TableFull,
        ]) {
            let before = CALLS[1].registers();
            let mut registers = before;
            registers.set_result(Err(error));
            assert_eq!(
                registers,
                Registers {
                    rax: number,
                    ..before
                }
            );
            assert_eq!(registers.result(true), Err(error));
        }
    }

    #[test]
    fn copy_never_has_more_rights() {
        let rights = Rights::READ_WRITE.and(Rights::READ_RUN);
        assert_eq!(rights, Rights::READ);
        assert!(!rights.contain(Rights::READ_WRITE));
        assert!(Rights::ALL.contain(Rights::READ_RUN));
    }
}
