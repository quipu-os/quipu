// SPDX-License-Identifier: GPL-3.0-or-later

//! The memory map: which virtual address uses which page, and for what.
//!
//! The processor reads the map as a tree with four levels. Each level is a page
//! with 512 entries, and 9 bits of the virtual address select one of them.

use crate::pages::{PAGE_SIZE, Page};

/// What the kernel can do with a page. No value permits write and run at the
/// same time, so a map with such a page is not possible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    /// Only read.
    Read,
    /// Read and write.
    ReadWrite,
    /// Read, and run as code.
    ReadExecute,
}

/// A page cannot get into the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapError {
    /// There is no free page for a table of the map.
    NoMemory,
    /// The virtual address is not the start of a page, or the processor does
    /// not support it.
    BadAddress,
    /// The virtual address already has a page.
    InUse,
}

/// The memory that contains the tables of a map.
pub trait Tables {
    /// Returns a new page that contains only zeros.
    fn new_table(&mut self) -> Option<Page>;

    /// Reads one of the 512 entries of a table.
    fn read(&self, table: Page, index: u64) -> u64;

    /// Writes one of the 512 entries of a table.
    fn write(&mut self, table: Page, index: u64, entry: u64);
}

const PRESENT: u64 = 1;
const WRITE: u64 = 1 << 1;
const NO_RUN: u64 = 1 << 63;
/// The bits of an entry that contain the address of a page.
const ADDRESS: u64 = 0x000f_ffff_ffff_f000;

/// The position of the 9 bits for each level, from the top of the tree.
const UPPER_LEVELS: [u32; 3] = [39, 30, 21];
const LAST_LEVEL: u32 = 12;

/// A memory map.
#[derive(Debug)]
pub struct PageMap {
    top: Page,
}

impl PageMap {
    /// Makes an empty map.
    ///
    /// # Errors
    ///
    /// Returns `NoMemory` when there is no free page.
    pub fn new(tables: &mut impl Tables) -> Result<Self, MapError> {
        let top = tables.new_table().ok_or(MapError::NoMemory)?;
        Ok(Self { top })
    }

    /// Returns the page with the top table. The processor needs its address.
    #[must_use]
    pub const fn top(&self) -> Page {
        self.top
    }

    /// Puts a page at a virtual address.
    ///
    /// # Errors
    ///
    /// See `MapError`. No address of the map then changed.
    pub fn add(
        &mut self,
        tables: &mut impl Tables,
        address: u64,
        page: Page,
        permission: Permission,
    ) -> Result<(), MapError> {
        if !address.is_multiple_of(PAGE_SIZE) || !is_supported(address) {
            return Err(MapError::BadAddress);
        }
        let mut table = self.top;
        for level in UPPER_LEVELS {
            let entry = tables.read(table, index(address, level));
            table = if entry & PRESENT == 0 {
                let new = tables.new_table().ok_or(MapError::NoMemory)?;
                // The processor uses the strictest permission of all levels. Thus
                // only the last level limits it.
                let entry = new.address() | PRESENT | WRITE;
                tables.write(table, index(address, level), entry);
                new
            } else {
                Page::with(entry & ADDRESS)
            };
        }
        let place = index(address, LAST_LEVEL);
        if tables.read(table, place) & PRESENT != 0 {
            return Err(MapError::InUse);
        }
        let permission = match permission {
            Permission::Read => NO_RUN,
            Permission::ReadWrite => WRITE | NO_RUN,
            Permission::ReadExecute => 0,
        };
        tables.write(table, place, page.address() | PRESENT | permission);
        Ok(())
    }
}

/// Returns the place in the table of this level.
const fn index(address: u64, level: u32) -> u64 {
    (address >> level) % 512
}

/// Returns if the highest 17 bits are equal. The processor uses only 48 bits,
/// and refuses other addresses.
const fn is_supported(address: u64) -> bool {
    matches!(address >> 47, 0 | 0x1_ffff)
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "a test stops when a number is too large"
)]
mod tests {
    extern crate alloc;

    use alloc::vec::Vec;

    use super::{MapError, PageMap, Permission, Tables};
    use crate::pages::Page;

    /// Simulated memory. The table with the number `n` is at `n * 4096`.
    struct Memory {
        tables: Vec<[u64; 512]>,
        limit: usize,
    }

    impl Memory {
        fn new(limit: usize) -> Self {
            Self {
                tables: Vec::new(),
                limit,
            }
        }

        fn number(table: Page) -> usize {
            usize::try_from(table.address() / 4096).unwrap()
        }

        /// Finds an address as the processor does it (Intel manual, volume 3,
        /// "4-level paging"). Returns the physical address, and if the
        /// processor permits write and run.
        fn processor(&self, map: &PageMap, address: u64) -> Option<(u64, bool, bool)> {
            let mut table = map.top();
            let (mut write, mut run) = (true, true);
            for level in [39, 30, 21, 12] {
                let index = usize::try_from((address >> level) % 512).unwrap();
                let entry = self.tables[Self::number(table)][index];
                if entry % 2 == 0 {
                    return None;
                }
                write &= entry & 2 != 0;
                run &= entry >> 63 == 0;
                table = Page::with(entry & 0x000f_ffff_ffff_ffff);
            }
            Some((table.address() + address % 4096, write, run))
        }
    }

    impl Tables for Memory {
        fn new_table(&mut self) -> Option<Page> {
            if self.tables.len() == self.limit {
                return None;
            }
            self.tables.push([0; 512]);
            let number = u64::try_from(self.tables.len() - 1).unwrap();
            Some(Page::with(number * 4096))
        }

        fn read(&self, table: Page, index: u64) -> u64 {
            self.tables[Self::number(table)][usize::try_from(index).unwrap()]
        }

        fn write(&mut self, table: Page, index: u64, entry: u64) {
            self.tables[Self::number(table)][usize::try_from(index).unwrap()] = entry;
        }
    }

    const CODE: u64 = 0xffff_ffff_8000_0000;
    const DIRECT: u64 = 0xffff_8000_0000_0000;

    #[test]
    fn processor_finds_each_page_with_its_permission() {
        let mut memory = Memory::new(100);
        let mut map = PageMap::new(&mut memory).unwrap();
        for (address, page, permission) in [
            (CODE, 0x10_0000, Permission::ReadExecute),
            (CODE + 0x1000, 0x20_0000, Permission::Read),
            (CODE + 0x20_0000, 0x30_0000, Permission::ReadWrite),
            (DIRECT, 0x10_0000, Permission::Read),
        ] {
            map.add(&mut memory, address, Page::with(page), permission)
                .unwrap();
        }

        let at = |address| memory.processor(&map, address);
        assert_eq!(at(CODE + 0x123), Some((0x10_0123, false, true)));
        assert_eq!(at(CODE + 0x1fff), Some((0x20_0fff, false, false)));
        assert_eq!(at(CODE + 0x20_0000), Some((0x30_0000, true, false)));
        assert_eq!(at(DIRECT), Some((0x10_0000, false, false)));
        assert_eq!(at(CODE + 0x2000), None);
        assert_eq!(at(0), None);
    }

    #[test]
    fn address_that_has_a_page_does_not_change() {
        let mut memory = Memory::new(100);
        let mut map = PageMap::new(&mut memory).unwrap();
        map.add(
            &mut memory,
            CODE,
            Page::with(0x1000),
            Permission::ReadExecute,
        )
        .unwrap();

        let result = map.add(&mut memory, CODE, Page::with(0x2000), Permission::ReadWrite);

        assert_eq!(result, Err(MapError::InUse));
        assert_eq!(memory.processor(&map, CODE), Some((0x1000, false, true)));
    }

    #[test]
    fn address_that_the_processor_does_not_support_is_refused() {
        let mut memory = Memory::new(100);
        let mut map = PageMap::new(&mut memory).unwrap();
        for address in [CODE + 1, 0x0000_8000_0000_0000, 0xffff_7fff_ffff_f000] {
            let result = map.add(&mut memory, address, Page::with(0x1000), Permission::Read);
            assert_eq!(result, Err(MapError::BadAddress), "{address:#x}");
        }
        // The two addresses next to the space that the processor refuses.
        for address in [0x0000_7fff_ffff_f000, DIRECT] {
            let result = map.add(&mut memory, address, Page::with(0x1000), Permission::Read);
            assert_eq!(result, Ok(()), "{address:#x}");
        }
    }

    #[test]
    fn map_without_memory_for_a_table_gives_an_error() {
        let mut memory = Memory::new(3);
        let mut map = PageMap::new(&mut memory).unwrap();

        let result = map.add(&mut memory, CODE, Page::with(0x1000), Permission::Read);

        assert_eq!(result, Err(MapError::NoMemory));
        assert_eq!(memory.processor(&map, CODE), None);
        assert!(PageMap::new(&mut Memory::new(0)).is_err());
    }
}
