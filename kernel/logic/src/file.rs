// SPDX-License-Identifier: GPL-3.0-or-later

//! The program file (ELF, 64 bits).

use core::ops::Range;

use crate::map::{PROGRAM_ADDRESSES, Permission};

/// The largest number of parts that a program file can have.
const PARTS: usize = 8;
/// The largest number of entries in the list of parts. Some entries are only
/// information and not a part.
const ENTRIES: u64 = 32;

/// The size of the head and of an entry, in numbers of 8 bytes.
const HEAD: u64 = 8;
const ENTRY: u64 = 7;

/// One part of a program file, which goes to one piece of the memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    /// The address of the first byte. It can be in the middle of a page.
    pub(crate) address: u64,
    /// The size in the memory in bytes.
    pub(crate) size: u64,
    /// The place in the file in bytes.
    pub(crate) offset: u64,
    /// The size in the file. The rest of the memory contains zeros.
    pub(crate) size_in_file: u64,
    pub(crate) permission: Permission,
}

impl Part {
    /// Returns the addresses of the part.
    pub(crate) const fn addresses(&self) -> Range<u64> {
        self.address..self.address.saturating_add(self.size)
    }
}

/// A program file that is correct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProgramFile {
    /// The address of the first instruction.
    pub(crate) start: u64,
    parts: [Option<Part>; PARTS],
}

impl ProgramFile {
    /// Reads the head of a file with `size` bytes. `number` returns the number
    /// of 8 bytes at a place, which it counts in numbers. Returns `None` when the
    /// file is not a program that the kernel can start.
    pub(crate) fn read(size: u64, number: impl Fn(u64) -> Option<u64>) -> Option<Self> {
        // The sign of ELF, 64 bits, little endian, version 1.
        if number(0)? << 8 != 0x0001_0102_464c_457f << 8 {
            return None;
        }
        // A program with fixed addresses, for x86-64.
        if number(2)? & 0xffff_ffff != 62 << 16 | 2 {
            return None;
        }
        // The processor makes an error in the kernel when the address of the
        // first instruction has a wrong form.
        let start = number(3).filter(|start| PROGRAM_ADDRESSES.contains(start))?;
        let list = number(4)?;
        // The size of this head, the size of an entry and their number.
        let sizes = number(6)? >> 32;
        let count = number(7)? & 0xffff;
        if sizes != 56 << 16 | 64 || count > ENTRIES || list % 8 != 0 || list / 8 < HEAD {
            return None;
        }
        let mut parts = [None; PARTS];
        let mut places = parts.iter_mut();
        for entry in 0..count {
            let place = (list / 8).checked_add(entry.checked_mul(ENTRY)?)?;
            let field = |index: u64| number(place.checked_add(index)?);
            let kind = field(0)?;
            // The kernel must only load the entries of the kind 1.
            if kind & 0xffff_ffff != 1 {
                continue;
            }
            let part = Part {
                address: field(2)?,
                size: field(5)?,
                offset: field(1)?,
                size_in_file: field(4)?,
                permission: match kind >> 32 {
                    0b100 => Permission::Read,
                    0b110 => Permission::ReadWrite,
                    0b101 => Permission::ReadExecute,
                    _ => return None,
                },
            };
            if part.size == 0 {
                continue;
            }
            let end = part.address.checked_add(part.size)?;
            let correct = part.address >= PROGRAM_ADDRESSES.start
                && end <= PROGRAM_ADDRESSES.end
                && part.size_in_file <= part.size
                && part.offset.checked_add(part.size_in_file)? <= size;
            if !correct {
                return None;
            }
            *places.next()? = Some(part);
        }
        Some(Self { start, parts })
    }

    pub(crate) fn parts(&self) -> impl Iterator<Item = Part> {
        self.parts.into_iter().flatten()
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec;
    use alloc::vec::Vec;

    use super::{Part, ProgramFile};
    use crate::map::Permission;

    /// The head of a small file. The numbers come from the ELF specification.
    /// The first entry of the list is a part, and the second one is not.
    fn file() -> Vec<u64> {
        vec![
            0x0001_0102_464c_457f, // Sign, 64 bits, little endian, version
            0,
            0x0000_0001_003e_0002, // Fixed addresses, x86-64
            0x0040_1000,           // First instruction
            64,                    // Place of the list
            0,
            0x0038_0040_0000_0000, // Size of the head and of an entry
            2,                     // Number of entries
            // Entry 1: kind, permission, place, address, sizes
            5 << 32 | 1,
            0x10,
            0x0040_1010,
            0,
            0x20,
            0x2000,
            0x1000,
            // Entry 2: information for the linker
            6 << 32 | 0x6474_e551,
            0,
            0,
            0,
            0,
            0,
            0,
        ]
    }

    const SIZE: u64 = 0x1000;

    fn read(file: &[u64]) -> Option<ProgramFile> {
        ProgramFile::read(SIZE, |index| {
            file.get(usize::try_from(index).unwrap()).copied()
        })
    }

    #[test]
    fn parts_and_first_instruction_come_from_the_file() {
        let program = read(&file()).unwrap();
        assert_eq!(program.start, 0x40_1000);
        let part = Part {
            address: 0x40_1010,
            size: 0x2000,
            offset: 0x10,
            size_in_file: 0x20,
            permission: Permission::ReadExecute,
        };
        assert_eq!(program.parts().collect::<Vec<_>>(), [part]);
    }

    #[test]
    fn wrong_file_is_refused() {
        for (index, value, reason) in [
            (0, 0x0001_0102_464c_457e, "not an ELF file"),
            (0, 0x0001_0101_464c_457f, "32 bits"),
            (2, 0x0000_0001_003e_0003, "addresses are not fixed"),
            (2, 0x0000_0001_00b7_0002, "different processor"),
            (3, 0x7fff_ffff_f000, "first instruction behind the end"),
            (3, 1 << 63, "address that the processor does not have"),
            (4, 65, "list between two numbers"),
            (4, 0, "list in the head"),
            (4, u64::MAX - 7, "list behind the end"),
            (6, 0x0039_0040_0000_0000, "different size of an entry"),
            (7, 3, "list longer than the file"),
            (8, 7 << 32 | 1, "write and run"),
            (8, 1, "no permission"),
            (9, SIZE - 0x1f, "part behind the end of the file"),
            (9, u64::MAX, "place is too large"),
            (10, 0, "address 0"),
            (10, 0x7fff_ffff_e000, "address behind the end"),
            (10, 0xffff_ffff_8000_0000, "address of the kernel"),
            (10, u64::MAX, "address is too large"),
            (13, 0x1f, "more in the file than in the memory"),
        ] {
            let mut file = file();
            file[index] = value;
            assert_eq!(read(&file), None, "{reason}");
        }
    }

    #[test]
    fn part_can_end_at_the_last_address_and_at_the_end_of_the_file() {
        let mut file = file();
        file[9] = SIZE - 0x20;
        file[10] = 0x7fff_ffff_d000;
        assert!(read(&file).is_some());
    }

    #[test]
    fn part_without_a_size_is_not_a_part() {
        let mut file = file();
        file[12] = 0;
        file[13] = 0;
        assert_eq!(read(&file).unwrap().parts().count(), 0);
    }

    #[test]
    fn file_with_more_than_32_entries_is_refused() {
        for (count, correct) in [(32, true), (33, false)] {
            let mut file = file();
            file[7] = count;
            // All other entries are only information.
            file.resize(8 + 33 * 7, 0);
            assert_eq!(read(&file).is_some(), correct, "{count}");
        }
    }

    #[test]
    fn file_with_more_than_8_parts_is_refused() {
        for (count, correct) in [(8, true), (9, false)] {
            let mut file = file();
            file[7] = count;
            let part = file[8..15].to_vec();
            file.truncate(8);
            for _ in 0..count {
                file.extend(&part);
            }
            assert_eq!(read(&file).is_some(), correct, "{count}");
        }
    }
}
