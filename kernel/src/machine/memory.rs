// SPDX-License-Identifier: GPL-3.0-or-later

//! The memory of the machine, and the memory map of the kernel.
//!
//! The map of Limine permits write and run for all memory. Thus the kernel
//! makes its own map. It contains three things: the kernel file at the addresses
//! that the linker selected, all memory that the kernel can give away, for read
//! and write, and the files of the start image, only for read. No page of the
//! kernel file is also in one of the other parts.

use core::ops::Range;
use core::slice;

use kernel_logic::map::{MapError, Mapped, PageMap, Permission, Tables};
use kernel_logic::memory::{Memory as ProgramMemory, PageState};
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
    states: &'static mut [PageState],
    map: Page,
    end: u64,
}

/// The memory of the machine at its virtual addresses for the kernel: the
/// physical address plus this distance.
#[derive(Clone, Copy)]
pub(super) struct Direct(u64);

/// The free pages, when the kernel makes its own map.
struct DirectPages {
    free: FreePages<'static>,
    direct: Direct,
}

/// What the kernel needs to run programs.
pub(super) struct Parts {
    /// The memory for the programs.
    pub(super) memory: ProgramMemory<'static>,
    pub(super) direct: Direct,
    /// The top table of the memory map of the kernel.
    pub(super) map: Page,
    /// The physical address after the last memory of the machine. The registers
    /// of devices come after it.
    pub(super) end: u64,
}

impl Memory {
    /// Takes the control of the memory from Limine. After this, the answers of
    /// Limine are not available any more. `files` is the memory with the files
    /// of the start image.
    pub(super) fn start(
        files: impl Iterator<Item = Range<u64>> + Clone,
    ) -> Result<Self, StartError> {
        // Without NX, the processor would refuse each page for data. The error
        // handler needs such a page too, so the machine would only restart.
        if !can_protect_data() {
            return Err(StartError::OldProcessor("NX"));
        }
        let direct = Direct(limine::direct_map_offset()?);
        // SAFETY: This function does not take a page after it adds the memory
        // of the list.
        let parts = unsafe { limine::memory() }?;

        // One piece of the memory is for the kernel. It has the list of free
        // pages, and what the kernel knows about each page.
        let end = parts.clone().map(|part| part.range.end).max().unwrap_or(0);
        let words = FreePages::words_for(end);
        let states = end / PAGE_SIZE;
        let states_start = words.saturating_mul(8).next_multiple_of(PAGE_SIZE);
        let states_size = states.saturating_mul(size_of_state());
        let size = states_start.saturating_add(states_size);
        let size = size.next_multiple_of(PAGE_SIZE);
        let place = parts
            .clone()
            .find(|part| {
                !part.free_later && part.range.end.saturating_sub(part.range.start) >= size
            })
            .ok_or(StartError::NoMemory)?
            .range
            .start;
        let words = usize::try_from(words).map_err(|_| StartError::NoMemory)?;
        let states = usize::try_from(states).map_err(|_| StartError::NoMemory)?;
        // SAFETY: This memory is free, and no page of it gets into the list of
        // free pages. Limine maps all free memory at the same place as the map
        // of the kernel. Each value of a `u64` is correct.
        let words = unsafe { slice::from_raw_parts_mut(direct.pointer(place), words) };
        let states_start = direct.pointer(place.saturating_add(states_start));
        // SAFETY: As before, and this part of the memory comes after the other
        // one. A `PageState` has only numbers, for which each value is correct.
        let states = unsafe { slice::from_raw_parts_mut(states_start, states) };
        let mut free = FreePages::new(words);
        for part in parts.clone().filter(|part| !part.free_later) {
            let mut range = part.range;
            if range.start == place {
                range.start = range.start.saturating_add(size);
            }
            free.add(range)?;
        }

        let mut pages = DirectPages { free, direct };
        let mut map = PageMap::new(&mut pages)?;
        for part in parts.clone() {
            pages.map_direct(&mut map, part.range, Permission::ReadWrite)?;
        }
        for file in files {
            pages.map_direct(&mut map, file, Permission::Read)?;
        }
        pages.map_kernel(&mut map, limine::kernel_offset()?)?;
        // SAFETY: The map has all parts of the kernel file at the same place as
        // before, and all other memory that the kernel uses.
        unsafe { use_map(map.top().address()) }

        for part in parts.filter(|part| part.free_later) {
            pages.free.add(part.range)?;
        }
        Ok(Self {
            pages,
            states,
            map: map.top(),
            end,
        })
    }

    /// Returns the size of the free memory in bytes.
    pub(super) const fn free_bytes(&self) -> u64 {
        self.pages.free.count().saturating_mul(PAGE_SIZE)
    }

    /// Gives the memory to the programs.
    pub(super) fn into_parts(self) -> Parts {
        Parts {
            memory: ProgramMemory::new(self.pages.free, self.states),
            direct: self.pages.direct,
            map: self.map,
            end: self.end,
        }
    }

    /// Takes a page that contains only zeros.
    #[cfg(feature = "tests")]
    pub(super) fn new_page(&mut self) -> Option<*mut u64> {
        let page = self.pages.new_table()?;
        Some(self.at(page.address()))
    }

    /// Returns the pointer to a physical address.
    #[cfg(feature = "tests")]
    pub(super) fn at<T>(&self, physical: u64) -> *mut T {
        self.pages.direct.pointer(physical)
    }
}

impl Direct {
    /// Returns the pointer to a physical address.
    pub(super) fn pointer<T>(self, physical: u64) -> *mut T {
        pointer(self.0.wrapping_add(physical))
    }

    /// Returns the pointer to one of the 512 numbers in a page.
    pub(super) fn number(self, page: Page, index: u64) -> *mut u64 {
        let place = (index % 512).wrapping_mul(8);
        self.pointer(page.address().wrapping_add(place))
    }
}

impl DirectPages {
    /// Puts physical memory into the map, where the kernel uses it directly.
    fn map_direct(
        &mut self,
        map: &mut PageMap,
        range: Range<u64>,
        permission: Permission,
    ) -> Result<(), MapError> {
        let Direct(offset) = self.direct;
        let start = offset.wrapping_add(range.start);
        let end = offset.wrapping_add(range.end);
        self.map(map, start, end, offset, permission)
    }

    /// Puts the parts of the kernel file into the map.
    fn map_kernel(&mut self, map: &mut PageMap, offset: u64) -> Result<(), MapError> {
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
            self.map(map, address(start), address(end), offset, permission)?;
        }
        Ok(())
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
            map.add(self, address, Mapped::new(page, permission))?;
            address = address.wrapping_add(PAGE_SIZE);
        }
        Ok(())
    }
}

impl Tables for DirectPages {
    fn new_table(&mut self) -> Option<Page> {
        let page = self.free.take()?;
        // SAFETY: The page was free, so no other code uses it. The memory map
        // has it for read and write.
        unsafe { self.direct.number(page, 0).write_bytes(0, 512) }
        Some(page)
    }

    fn read(&self, table: Page, index: u64) -> u64 {
        // SAFETY: `PageMap` uses only tables from `new_table`, and the entry is
        // in the table.
        unsafe { self.direct.number(table, index).read() }
    }

    fn write(&mut self, table: Page, index: u64, value: u64) {
        // SAFETY: `PageMap` uses only tables from `new_table`, and the entry is
        // in the table.
        unsafe { self.direct.number(table, index).write(value) }
    }
}

fn size_of_state() -> u64 {
    u64::try_from(size_of::<PageState>()).unwrap_or(0)
}
