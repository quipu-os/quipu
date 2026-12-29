// SPDX-License-Identifier: GPL-3.0-or-later

//! The memory of the machine, and the memory map of the kernel.
//!
//! The map of Limine permits write and run for all memory. Thus the kernel
//! makes its own map. It contains two things: the kernel file at the addresses
//! that the linker selected, and all memory that the kernel can give away, for
//! read and write. No page of the kernel file is also in the second part.

use core::slice;

use kernel_logic::map::{MapError, PageMap, Permission, Tables};
use kernel_logic::pages::{FreePages, PAGE_SIZE, Page};

use super::processor::{address, can_protect_data, pointer, use_map};
use super::{StartError, limine};

// `kernel.ld` defines these places.
unsafe extern "C" {
    pub(super) static code_start: u8;
    static code_end: u8;
    static constants_start: u8;
    static constants_end: u8;
    static data_start: u8;
    static data_end: u8;
    static stack_start: u8;
    static stack_end: u8;
    static error_stack_start: u8;
    static error_stack_end: u8;
}

/// All memory that the kernel controls.
pub(super) struct Memory {
    pages: DirectPages,
}

/// The free pages. The kernel uses each one at its physical address plus
/// `offset`.
struct DirectPages {
    free: FreePages<'static>,
    offset: u64,
}

impl Memory {
    /// Takes the control of the memory from Limine. After this, the answers of
    /// Limine are not available any more.
    pub(super) fn start() -> Result<Self, StartError> {
        // Without NX, the processor would refuse each page for data. The error
        // handler needs such a page too, so the machine would only restart.
        if !can_protect_data() {
            return Err(StartError::OldProcessor("NX"));
        }
        let offset = limine::direct_map_offset()?;
        // SAFETY: This function does not take a page after it adds the memory
        // of the list.
        let parts = unsafe { limine::memory() }?;

        let end = parts.clone().map(|part| part.range.end).max().unwrap_or(0);
        let words = FreePages::words_for(end);
        let size = words.saturating_mul(8).next_multiple_of(PAGE_SIZE);
        let place = parts
            .clone()
            .find(|part| {
                !part.free_later && part.range.end.saturating_sub(part.range.start) >= size
            })
            .ok_or(StartError::NoMemory)?
            .range
            .start;
        let words = usize::try_from(words).map_err(|_| StartError::NoMemory)?;
        // SAFETY: This memory is free, and no page of it gets into the list of
        // free pages. Limine maps all free memory at `offset`, and so does the
        // map of the kernel. Each value of a `u64` is correct.
        let words =
            unsafe { slice::from_raw_parts_mut(pointer(offset.wrapping_add(place)), words) };
        let mut free = FreePages::new(words);
        for part in parts.clone().filter(|part| !part.free_later) {
            let mut range = part.range;
            if range.start == place {
                range.start = range.start.saturating_add(size);
            }
            free.add(range)?;
        }

        let mut pages = DirectPages { free, offset };
        let mut map = PageMap::new(&mut pages)?;
        for part in parts.clone() {
            let start = offset.wrapping_add(part.range.start);
            let end = offset.wrapping_add(part.range.end);
            pages.map(&mut map, start, end, offset, Permission::ReadWrite)?;
        }
        let kernel = limine::kernel_offset()?;
        for (start, end, permission) in [
            (
                &raw const code_start,
                &raw const code_end,
                Permission::ReadExecute,
            ),
            (
                &raw const constants_start,
                &raw const constants_end,
                Permission::Read,
            ),
            (
                &raw const data_start,
                &raw const data_end,
                Permission::ReadWrite,
            ),
            (
                &raw const stack_start,
                &raw const stack_end,
                Permission::ReadWrite,
            ),
            (
                &raw const error_stack_start,
                &raw const error_stack_end,
                Permission::ReadWrite,
            ),
        ] {
            pages.map(&mut map, address(start), address(end), kernel, permission)?;
        }
        // SAFETY: The map has all parts of the kernel file at the same place as
        // before, and all other memory that the kernel uses at `offset`.
        unsafe { use_map(map.top()) }

        for part in parts.filter(|part| part.free_later) {
            pages.free.add(part.range)?;
        }
        Ok(Self { pages })
    }

    /// Returns the size of the free memory in bytes.
    pub(super) const fn free_bytes(&self) -> u64 {
        self.pages.free.count().saturating_mul(PAGE_SIZE)
    }

    /// Takes a page that contains only zeros.
    #[cfg(feature = "tests")]
    pub(super) fn new_page(&mut self) -> Option<*mut u64> {
        let page = self.pages.take()?;
        Some(self.at(page.address()))
    }

    /// Returns the pointer to a physical address.
    #[cfg(feature = "tests")]
    pub(super) fn at<T>(&self, physical: u64) -> *mut T {
        pointer(self.pages.offset.wrapping_add(physical))
    }
}

impl DirectPages {
    /// Takes a free page and fills it with zeros.
    fn take(&mut self) -> Option<Page> {
        let page = self.free.take()?;
        // SAFETY: The page was free, so no other code uses it. The memory map
        // has it for read and write.
        unsafe { self.pointer(page).write_bytes(0, 512) }
        Some(page)
    }

    fn pointer(&self, page: Page) -> *mut u64 {
        pointer(self.offset.wrapping_add(page.address()))
    }

    /// Puts all pages between two virtual addresses into the map. `offset` is
    /// the distance to their physical addresses.
    fn map(
        &mut self,
        map: &mut PageMap,
        start: u64,
        end: u64,
        offset: u64,
        permission: Permission,
    ) -> Result<(), MapError> {
        let mut address = start;
        while address < end {
            let page = Page::with(address.wrapping_sub(offset));
            map.add(self, address, page, permission)?;
            address = address.wrapping_add(PAGE_SIZE);
        }
        Ok(())
    }
}

impl Tables for DirectPages {
    fn new_table(&mut self) -> Option<Page> {
        self.take()
    }

    fn read(&self, table: Page, index: u64) -> u64 {
        let entry = pointer::<u64>(entry_address(self.offset, table, index));
        // SAFETY: `PageMap` uses only tables from `new_table`, and the entry is
        // in the table.
        unsafe { entry.read() }
    }

    fn write(&mut self, table: Page, index: u64, value: u64) {
        let entry = pointer::<u64>(entry_address(self.offset, table, index));
        // SAFETY: `PageMap` uses only tables from `new_table`, and the entry is
        // in the table.
        unsafe { entry.write(value) }
    }
}

/// Returns the address of one of the 512 entries of a table.
const fn entry_address(offset: u64, table: Page, index: u64) -> u64 {
    let place = (index % 512).wrapping_mul(8);
    offset.wrapping_add(table.address()).wrapping_add(place)
}
