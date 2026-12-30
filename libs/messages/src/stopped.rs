// SPDX-License-Identifier: MIT OR Apache-2.0

//! Why a program stopped.

use core::fmt::{Display, Formatter, Result};

/// Why a program stopped. The kernel sends it as the number of a notice to the
/// port that [`ProgramNew`](crate::call::Request::ProgramNew) names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stopped {
    /// The program stopped itself with this result. 0 is good.
    Finished(u32),
    /// A program with the access to it stopped it.
    ByOther,
    /// The program did something that is not permitted.
    Fault(Fault),
}

/// What a program did that is not permitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// It read from an address that it cannot use.
    Read,
    /// It wrote to an address that it cannot change.
    Write,
    /// It ran code from an address that does not permit this.
    Run,
    /// It used an instruction that does not exist or is not permitted. The
    /// number is the one that the processor gives to this error.
    Instruction(u8),
}

const FINISHED: u64 = 1;
const BY_OTHER: u64 = 2;
const READ: u64 = 3;
const WRITE: u64 = 4;
const RUN: u64 = 5;
const INSTRUCTION: u64 = 6;

impl Stopped {
    /// Returns the number of the notice. It is never 0.
    #[must_use]
    pub fn number(self) -> u64 {
        let (kind, detail) = match self {
            Self::Finished(result) => (FINISHED, result),
            Self::ByOther => (BY_OTHER, 0),
            Self::Fault(Fault::Read) => (READ, 0),
            Self::Fault(Fault::Write) => (WRITE, 0),
            Self::Fault(Fault::Run) => (RUN, 0),
            Self::Fault(Fault::Instruction(error)) => (INSTRUCTION, error.into()),
        };
        kind << 32 | u64::from(detail)
    }

    /// Reads the number of a notice. Returns `None` when it is not a number
    /// from [`Stopped::number`].
    #[must_use]
    pub fn from_number(number: u64) -> Option<Self> {
        let detail = u32::try_from(number & 0xffff_ffff).ok()?;
        let stopped = match number >> 32 {
            FINISHED => Self::Finished(detail),
            BY_OTHER => Self::ByOther,
            READ => Self::Fault(Fault::Read),
            WRITE => Self::Fault(Fault::Write),
            RUN => Self::Fault(Fault::Run),
            INSTRUCTION => Self::Fault(Fault::Instruction(u8::try_from(detail).ok()?)),
            _ => return None,
        };
        (stopped.number() == number).then_some(stopped)
    }
}

impl Display for Stopped {
    fn fmt(&self, formatter: &mut Formatter) -> Result {
        match self {
            Self::Finished(result) => write!(formatter, "it finished with the result {result}"),
            Self::ByOther => formatter.write_str("a different program stopped it"),
            Self::Fault(fault) => fault.fmt(formatter),
        }
    }
}

impl Display for Fault {
    fn fmt(&self, formatter: &mut Formatter) -> Result {
        match self {
            Self::Read => formatter.write_str("it read memory that is not permitted"),
            Self::Write => formatter.write_str("it wrote to memory that is not permitted"),
            Self::Run => formatter.write_str("it ran code in memory that is not permitted"),
            Self::Instruction(error) => {
                write!(
                    formatter,
                    "it used an instruction that is not permitted (error {error})"
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Fault, Stopped};

    #[test]
    fn receiver_of_the_notice_gets_the_same_reason() {
        for reason in [
            Stopped::Finished(0),
            Stopped::Finished(u32::MAX),
            Stopped::ByOther,
            Stopped::Fault(Fault::Read),
            Stopped::Fault(Fault::Write),
            Stopped::Fault(Fault::Run),
            Stopped::Fault(Fault::Instruction(13)),
        ] {
            assert_ne!(reason.number(), 0);
            assert_eq!(Stopped::from_number(reason.number()), Some(reason));
        }
    }

    #[test]
    fn other_numbers_are_not_a_reason() {
        for number in [0, 1, 2 << 32 | 1, 6 << 32 | 256, 7 << 32, u64::MAX] {
            assert_eq!(Stopped::from_number(number), None, "{number:#x}");
        }
    }
}
