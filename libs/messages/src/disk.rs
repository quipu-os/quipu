// SPDX-License-Identifier: MIT OR Apache-2.0

//! The messages to the disk driver.
//!
//! A [`Request`] gives the numbers of the message, and [`result()`] reads the
//! numbers of the answer. A read or a write also gives an access to memory. The
//! data starts at the first byte of this memory. The answer always gives this
//! access back, also with an error.

use core::fmt::{Display, Formatter, Result as FormatResult};

/// The size of one block in bytes.
pub const BLOCK_SIZE: u64 = 4096;

/// The largest number of blocks for one read or write: 1 MiB.
pub const LARGEST_COUNT: u64 = 256;

/// What the disk driver can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// Asks for the number of blocks on the disk. It is the value of the answer.
    Blocks,
    /// Copies blocks from the disk to the memory, which must permit write.
    Read {
        /// The first block.
        first: u64,
        /// The number of blocks, from 1 to [`LARGEST_COUNT`].
        count: u64,
    },
    /// Copies blocks from the memory to the disk.
    ///
    /// The data is safe only after the next [`Flush`](Request::Flush). Before
    /// this, a power failure can lose any part of it.
    Write {
        /// The first block.
        first: u64,
        /// The number of blocks, from 1 to [`LARGEST_COUNT`].
        count: u64,
    },
    /// Waits until all writes that have an answer are safe on the disk.
    Flush,
}

const BLOCKS: u64 = 1;
const READ: u64 = 2;
const WRITE: u64 = 3;
const FLUSH: u64 = 4;

impl Request {
    /// Returns the numbers of the message.
    #[must_use]
    pub const fn numbers(self) -> [u64; 4] {
        match self {
            Self::Blocks => [BLOCKS, 0, 0, 0],
            Self::Read { first, count } => [READ, first, count, 0],
            Self::Write { first, count } => [WRITE, first, count, 0],
            Self::Flush => [FLUSH, 0, 0, 0],
        }
    }

    /// Reads the numbers of a message.
    ///
    /// # Errors
    ///
    /// Returns `UnknownMessage` when there is no message with this number.
    pub const fn from_numbers(numbers: [u64; 4]) -> Result<Self, DiskError> {
        let [number, first, count, _] = numbers;
        match number {
            BLOCKS => Ok(Self::Blocks),
            READ => Ok(Self::Read { first, count }),
            WRITE => Ok(Self::Write { first, count }),
            FLUSH => Ok(Self::Flush),
            _ => Err(DiskError::UnknownMessage),
        }
    }
}

/// The disk driver did not do a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskError {
    /// There is no message with this number.
    UnknownMessage,
    /// A block is not on the disk, or the number of blocks is 0 or too large.
    BadBlocks,
    /// The message gives no memory, or the memory is too small or does not
    /// permit this.
    BadMemory,
    /// The disk had an error. After a write or a flush with this error, nobody
    /// knows which data is on the disk.
    Failed,
}

const ERRORS: [(u64, DiskError); 4] = [
    (1, DiskError::UnknownMessage),
    (2, DiskError::BadBlocks),
    (3, DiskError::BadMemory),
    (4, DiskError::Failed),
];

impl core::error::Error for DiskError {}

impl Display for DiskError {
    fn fmt(&self, formatter: &mut Formatter) -> FormatResult {
        formatter.write_str(match self {
            Self::UnknownMessage => "unknown message",
            Self::BadBlocks => "the blocks are not on the disk, or their number is not correct",
            Self::BadMemory => "the memory is too small or does not permit this",
            Self::Failed => "the disk had an error",
        })
    }
}

/// Returns the numbers of an answer. The value is the number of blocks for
/// [`Request::Blocks`], and 0 for all others.
#[must_use]
pub fn answer(result: Result<u64, DiskError>) -> [u64; 4] {
    match result {
        Ok(value) => [0, value, 0, 0],
        Err(error) => {
            let number = ERRORS.iter().find(|(_, other)| *other == error);
            [number.map_or(u64::MAX, |(number, _)| *number), 0, 0, 0]
        }
    }
}

/// Reads the numbers of an answer, and returns its value.
///
/// # Errors
///
/// Returns the error of the driver.
pub fn result(numbers: [u64; 4]) -> Result<u64, DiskError> {
    let [number, value, ..] = numbers;
    if number == 0 {
        return Ok(value);
    }
    let error = ERRORS.iter().find(|(other, _)| *other == number);
    // The driver gives only the numbers of the list.
    Err(error.map_or(DiskError::Failed, |(_, error)| *error))
}

#[cfg(test)]
mod tests {
    use super::{DiskError, Request, answer, result};

    #[test]
    fn messages_have_the_numbers_of_the_specification() {
        let (first, count) = (1 << 40, 256);
        for (request, numbers) in [
            (Request::Blocks, [1, 0, 0, 0]),
            (Request::Read { first, count }, [2, first, count, 0]),
            (Request::Write { first, count }, [3, first, count, 0]),
            (Request::Flush, [4, 0, 0, 0]),
        ] {
            assert_eq!(request.numbers(), numbers);
            assert_eq!(Request::from_numbers(numbers), Ok(request));
        }
        for number in [0, 5, u64::MAX] {
            let request = Request::from_numbers([number, 1, 1, 0]);
            assert_eq!(request, Err(DiskError::UnknownMessage));
        }
    }

    #[test]
    fn answers_have_the_numbers_of_the_specification() {
        for (outcome, numbers) in [
            (Ok(262_144), [0, 262_144, 0, 0]),
            (Err(DiskError::UnknownMessage), [1, 0, 0, 0]),
            (Err(DiskError::BadBlocks), [2, 0, 0, 0]),
            (Err(DiskError::BadMemory), [3, 0, 0, 0]),
            (Err(DiskError::Failed), [4, 0, 0, 0]),
        ] {
            assert_eq!(answer(outcome), numbers);
            assert_eq!(result(numbers), outcome);
        }
    }

    #[test]
    fn unknown_error_is_never_a_success() {
        for number in [5, u64::MAX] {
            assert_eq!(result([number, 7, 0, 0]), Err(DiskError::Failed));
        }
    }
}
