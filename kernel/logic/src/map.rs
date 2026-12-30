// SPDX-License-Identifier: GPL-3.0-or-later

//! The memory map: which virtual address uses which page, and for what.
//!
//! The processor reads the map as a tree with four levels. Each level is a page
//! with 512 entries, and 9 bits of the virtual address select one of them.
//!
//! The kernel uses the upper half of the addresses. Each program has its own map
//! with its pages in the lower half. The upper half is the same in all maps, and
//! a program cannot use it.

use core::ops::Range;

use crate::pages::{PAGE_SIZE, Page};

/// What the processor permits for a page. No value permits write and run at the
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

/// How the processor keeps the data of a page in its cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cache {
    /// Normal memory.
    Normal,
    /// The registers of a device. Each read and write goes to the device.
    Device,
    /// The memory of the screen. The processor joins small writes.
    Screen,
}

/// A page at a virtual address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mapped {
    /// The page.
    pub page: Page,
    /// What the processor permits.
    pub permission: Permission,
    /// How the processor uses its cache.
    pub cache: Cache,
}

/// A page cannot get into the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapError {
    /// There is no free page for a table of the map.
    NoMemory,
    /// The virtual address is not the start of a page, or it cannot be in this
    /// map.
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
/// A program can use the page. Without it, only the kernel can.
const PROGRAM: u64 = 1 << 2;
const NO_RUN: u64 = 1 << 63;
/// The bits of an entry that contain the address of a page.
const ADDRESS: u64 = 0x000f_ffff_ffff_f000;
/// The first physical address that an entry has no place for.
pub(crate) const END_OF_ADDRESSES: u64 = 1 << 52;

/// The bits that select one of the types of cache in the last level. The
/// bootloader sets the types (PAT): 3 is "no cache", and 5 joins writes.
const CACHE: u64 = 1 << 7 | 1 << 4 | 1 << 3;
const CACHE_DEVICE: u64 = 1 << 4 | 1 << 3;
const CACHE_SCREEN: u64 = 1 << 7 | 1 << 3;

/// The position of the 9 bits for each level, from the top of the tree.
const UPPER_LEVELS: [u32; 3] = [39, 30, 21];
const LAST_LEVEL: u32 = 12;

/// The entries of the top table for the upper half of the addresses.
const KERNEL_HALF: Range<u64> = 256..512;

/// The addresses that a program can use. The first page is not one of them, so
/// that a wrong pointer with the value 0 is an error. The last page is not one
/// of them, because some processors have an error there.
pub const PROGRAM_ADDRESSES: Range<u64> = PAGE_SIZE..0x7fff_ffff_f000;

/// A memory map.
#[derive(Clone, Copy, Debug)]
pub struct PageMap {
    top: Page,
    /// The map of a program and not the one of the kernel.
    program: bool,
}

impl PageMap {
    /// Makes an empty map for the kernel.
    ///
    /// # Errors
    ///
    /// Returns `NoMemory` when there is no free page.
    pub fn new(tables: &mut impl Tables) -> Result<Self, MapError> {
        let top = tables.new_table().ok_or(MapError::NoMemory)?;
        Ok(Self {
            top,
            program: false,
        })
    }

    /// Makes a map for a program. Its upper half is the one of the kernel. The
    /// kernel must not add a page to an unused part of its own map after this.
    ///
    /// # Errors
    ///
    /// Returns `NoMemory` when there is no free page.
    pub fn for_program(tables: &mut impl Tables, kernel: Page) -> Result<Self, MapError> {
        let top = tables.new_table().ok_or(MapError::NoMemory)?;
        for index in KERNEL_HALF {
            let entry = tables.read(kernel, index);
            tables.write(top, index, entry);
        }
        Ok(Self { top, program: true })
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
        mapped: Mapped,
    ) -> Result<(), MapError> {
        if !address.is_multiple_of(PAGE_SIZE) || !self.permits(address) {
            return Err(MapError::BadAddress);
        }
        let program = if self.program { PROGRAM } else { 0 };
        let mut table = self.top;
        for level in UPPER_LEVELS {
            let entry = tables.read(table, index(address, level));
            table = if entry & PRESENT == 0 {
                let new = tables.new_table().ok_or(MapError::NoMemory)?;
                // The processor uses the strictest permission of all levels. Thus
                // only the last level limits it.
                let entry = new.address() | PRESENT | WRITE | program;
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
        tables.write(table, place, mapped.entry() | program);
        Ok(())
    }

    /// Returns the page at a virtual address.
    #[must_use]
    pub fn find(&self, tables: &impl Tables, address: u64) -> Option<Mapped> {
        let (table, index) = self.last_table(tables, address)?;
        Mapped::read(tables.read(table, index))
    }

    /// Removes the page from a virtual address, and returns it. The processor
    /// can still have the old entry in its cache.
    pub fn remove(&mut self, tables: &mut impl Tables, address: u64) -> Option<Mapped> {
        let (table, index) = self.last_table(tables, address)?;
        let mapped = Mapped::read(tables.read(table, index))?;
        tables.write(table, index, 0);
        Some(mapped)
    }

    /// Takes the map of a program apart. The function calls `page` for each page
    /// at an address of the program, and `table` for each table. The processor
    /// must not use this map.
    pub fn take_apart<T: Tables>(
        self,
        tables: &mut T,
        page: &mut impl FnMut(&mut T, Mapped),
        table: &mut impl FnMut(&mut T, Page),
    ) {
        take_apart(tables, self.top, UPPER_LEVELS.len(), page, table);
    }

    fn last_table(&self, tables: &impl Tables, address: u64) -> Option<(Page, u64)> {
        if !self.permits(address) {
            return None;
        }
        let mut table = self.top;
        for level in UPPER_LEVELS {
            let entry = tables.read(table, index(address, level));
            if entry & PRESENT == 0 {
                return None;
            }
            table = Page::with(entry & ADDRESS);
        }
        Some((table, index(address, LAST_LEVEL)))
    }

    /// Returns if this map can have a page at the address. The processor uses
    /// only 48 bits, and refuses an address when its highest 17 bits are not
    /// equal.
    const fn permits(&self, address: u64) -> bool {
        if self.program {
            PROGRAM_ADDRESSES.start <= address && address < PROGRAM_ADDRESSES.end
        } else {
            matches!(address >> 47, 0 | 0x1_ffff)
        }
    }
}

impl Mapped {
    /// Returns a page of normal memory.
    #[must_use]
    pub const fn new(page: Page, permission: Permission) -> Self {
        Self {
            page,
            permission,
            cache: Cache::Normal,
        }
    }

    const fn entry(self) -> u64 {
        let permission = match self.permission {
            Permission::Read => NO_RUN,
            Permission::ReadWrite => WRITE | NO_RUN,
            Permission::ReadExecute => 0,
        };
        let cache = match self.cache {
            Cache::Normal => 0,
            Cache::Device => CACHE_DEVICE,
            Cache::Screen => CACHE_SCREEN,
        };
        self.page.address() | PRESENT | permission | cache
    }

    const fn read(entry: u64) -> Option<Self> {
        if entry & PRESENT == 0 {
            return None;
        }
        let permission = match (entry & WRITE != 0, entry & NO_RUN != 0) {
            (true, _) => Permission::ReadWrite,
            (false, true) => Permission::Read,
            (false, false) => Permission::ReadExecute,
        };
        let cache = match entry & CACHE {
            0 => Cache::Normal,
            CACHE_SCREEN => Cache::Screen,
            _ => Cache::Device,
        };
        Some(Self {
            page: Page::with(entry & ADDRESS),
            permission,
            cache,
        })
    }
}

/// `level` is the number of levels below this table.
fn take_apart<T: Tables>(
    tables: &mut T,
    table: Page,
    level: usize,
    page: &mut impl FnMut(&mut T, Mapped),
    free: &mut impl FnMut(&mut T, Page),
) {
    // Only the top table has entries of the kernel.
    let end = if level == UPPER_LEVELS.len() {
        KERNEL_HALF.start
    } else {
        KERNEL_HALF.end
    };
    for index in 0..end {
        let entry = tables.read(table, index);
        if entry & PRESENT == 0 {
            continue;
        }
        match level.checked_sub(1) {
            Some(level) => take_apart(tables, Page::with(entry & ADDRESS), level, page, free),
            None => {
                if let Some(mapped) = Mapped::read(entry) {
                    page(tables, mapped);
                }
            }
        }
    }
    free(tables, table);
}

/// Returns the place in the table of this level.
const fn index(address: u64, level: u32) -> u64 {
    (address >> level) % 512
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "a test stops when a number is too large"
)]
mod tests {
    extern crate alloc;

    use alloc::vec::Vec;

    use super::{Cache, MapError, Mapped, PAGE_SIZE, PageMap, Permission, Tables};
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
            map.add(
                &mut memory,
                address,
                Mapped::new(Page::with(page), permission),
            )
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
            Mapped::new(Page::with(0x1000), Permission::ReadExecute),
        )
        .unwrap();

        let result = map.add(
            &mut memory,
            CODE,
            Mapped::new(Page::with(0x2000), Permission::ReadWrite),
        );

        assert_eq!(result, Err(MapError::InUse));
        assert_eq!(memory.processor(&map, CODE), Some((0x1000, false, true)));
    }

    #[test]
    fn address_that_the_processor_does_not_support_is_refused() {
        let mut memory = Memory::new(100);
        let mut map = PageMap::new(&mut memory).unwrap();
        for address in [CODE + 1, 0x0000_8000_0000_0000, 0xffff_7fff_ffff_f000] {
            let result = map.add(
                &mut memory,
                address,
                Mapped::new(Page::with(0x1000), Permission::Read),
            );
            assert_eq!(result, Err(MapError::BadAddress), "{address:#x}");
        }
        // The two addresses next to the space that the processor refuses.
        for address in [0x0000_7fff_ffff_f000, DIRECT] {
            let result = map.add(
                &mut memory,
                address,
                Mapped::new(Page::with(0x1000), Permission::Read),
            );
            assert_eq!(result, Ok(()), "{address:#x}");
        }
    }

    #[test]
    fn map_without_memory_for_a_table_gives_an_error() {
        let mut memory = Memory::new(3);
        let mut map = PageMap::new(&mut memory).unwrap();

        let result = map.add(
            &mut memory,
            CODE,
            Mapped::new(Page::with(0x1000), Permission::Read),
        );

        assert_eq!(result, Err(MapError::NoMemory));
        assert_eq!(memory.processor(&map, CODE), None);
        assert!(PageMap::new(&mut Memory::new(0)).is_err());
    }

    const USER: u64 = 4;

    /// Returns if the processor permits a program to use the address.
    fn program_can_use(memory: &Memory, map: &PageMap, address: u64) -> bool {
        let mut table = map.top();
        [39, 30, 21, 12].into_iter().all(|level| {
            let index = usize::try_from((address >> level) % 512).unwrap();
            let entry = memory.tables[Memory::number(table)][index];
            table = Page::with(entry & 0x000f_ffff_ffff_ffff);
            entry & (1 | USER) == 1 | USER
        })
    }

    /// A map of the kernel with one page, and the map of a program.
    fn program_map(memory: &mut Memory) -> PageMap {
        let mut kernel = PageMap::new(memory).unwrap();
        let page = Mapped::new(Page::with(0x10_0000), Permission::ReadWrite);
        kernel.add(memory, DIRECT, page).unwrap();
        PageMap::for_program(memory, kernel.top()).unwrap()
    }

    #[test]
    fn program_can_use_its_pages_but_not_those_of_the_kernel() {
        let mut memory = Memory::new(100);
        let mut map = program_map(&mut memory);
        let page = Mapped::new(Page::with(0x20_0000), Permission::Read);
        map.add(&mut memory, 0x40_0000, page).unwrap();

        // The kernel finds its own page also in the map of the program.
        assert_eq!(
            memory.processor(&map, DIRECT),
            Some((0x10_0000, true, false))
        );
        assert!(!program_can_use(&memory, &map, DIRECT));
        assert!(program_can_use(&memory, &map, 0x40_0000));
    }

    #[test]
    fn program_gets_no_page_at_an_address_of_the_kernel_or_at_zero() {
        let mut memory = Memory::new(100);
        let mut map = program_map(&mut memory);
        let page = Mapped::new(Page::with(0x20_0000), Permission::Read);
        for address in [0, 0x7fff_ffff_f000, DIRECT, DIRECT + 0x1000, CODE] {
            let result = map.add(&mut memory, address, page);
            assert_eq!(result, Err(MapError::BadAddress), "{address:#x}");
            assert_eq!(map.find(&memory, address), None, "{address:#x}");
            assert_eq!(map.remove(&mut memory, address), None, "{address:#x}");
        }
        for address in [0x1000, 0x7fff_ffff_e000] {
            assert_eq!(map.add(&mut memory, address, page), Ok(()), "{address:#x}");
        }
    }

    #[test]
    fn page_in_the_map_is_found_and_removed_as_it_was_added() {
        let mut memory = Memory::new(100);
        let mut map = program_map(&mut memory);
        let mut address = PAGE_SIZE;
        for permission in [
            Permission::Read,
            Permission::ReadWrite,
            Permission::ReadExecute,
        ] {
            for cache in [Cache::Normal, Cache::Device, Cache::Screen] {
                let mapped = Mapped {
                    page: Page::with(address + 0x10_0000),
                    permission,
                    cache,
                };
                map.add(&mut memory, address, mapped).unwrap();
                assert_eq!(map.find(&memory, address), Some(mapped));
                assert_eq!(map.remove(&mut memory, address), Some(mapped));
                assert_eq!(map.find(&memory, address), None);
                assert_eq!(map.remove(&mut memory, address), None);
                assert_eq!(memory.processor(&map, address), None);
                address += PAGE_SIZE;
            }
        }
    }

    #[test]
    fn cache_types_are_those_of_the_bootloader() {
        let mut memory = Memory::new(100);
        let mut map = program_map(&mut memory);
        // The number of the type has the bits 3, 4 and 7 of the entry.
        for (address, cache, kind) in [
            (0x1000, Cache::Normal, 0),
            (0x2000, Cache::Device, 3),
            (0x3000, Cache::Screen, 5),
        ] {
            let mapped = Mapped {
                page: Page::with(0x20_0000),
                permission: Permission::Read,
                cache,
            };
            map.add(&mut memory, address, mapped).unwrap();
            let table = memory.tables.last().unwrap();
            let entry = table[usize::try_from(address / 4096).unwrap()];
            assert_eq!(entry >> 3 & 0b11 | entry >> 5 & 0b100, kind);
        }
    }

    #[test]
    fn map_that_is_taken_apart_gives_each_page_and_each_table_one_time() {
        let mut memory = Memory::new(100);
        let mut map = program_map(&mut memory);
        let first_table = Memory::number(map.top());
        let mut expected = Vec::new();
        for address in [0x1000, 0x2000, 0x40_0000, 0x7fff_ffff_e000] {
            let page = Page::with(address + 0x10_0000);
            map.add(&mut memory, address, Mapped::new(page, Permission::Read))
                .unwrap();
            expected.push(page);
        }
        let end = memory.tables.len();

        let (mut pages, mut tables) = (Vec::new(), Vec::new());
        map.take_apart(
            &mut memory,
            &mut |_, mapped| pages.push(mapped.page),
            &mut |_, table| tables.push(Memory::number(table)),
        );

        assert_eq!(pages, expected);
        tables.sort_unstable();
        assert!(tables.into_iter().eq(first_table..end));
    }
}
