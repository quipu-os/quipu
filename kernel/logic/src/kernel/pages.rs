// SPDX-License-Identifier: GPL-3.0-or-later

//! The memory of programs, the registers of devices, and the log.

use core::ops::Range;
use core::str;

use ::messages::call::{
    CallError, Index, LARGEST_LOG, LARGEST_PIECE, Message, Output, Rights, Use,
};

use super::pool::Key;
use super::resources::{Access, BLOCKS_OF_PROGRAM, Block, BlockPages, Program};
use super::{Kernel, numbers};
use crate::machine::Machine;
use crate::map::{Cache, END_OF_ADDRESSES, MapError, Mapped, Permission};
use crate::memory::{Memory, NoMemory, ProgramId, ProgramTables};
use crate::pages::{PAGE_SIZE, Page};

/// The largest number of pages that a program can have at its addresses, when
/// each address counts: 256 MiB. The kernel removes all of them in one step when
/// the program stops, so there must be a limit.
const MAPPED_PAGES: u64 = 65_536;

/// The number of addresses in one page.
const ADDRESSES: u64 = PAGE_SIZE / 8;

impl From<MapError> for CallError {
    fn from(error: MapError) -> Self {
        match error {
            MapError::NoMemory => Self::NoMemory,
            MapError::BadAddress | MapError::InUse => Self::BadArgument,
        }
    }
}

impl BlockPages {
    /// Returns the page with this number.
    fn page(&self, machine: &impl Machine, number: u64) -> Option<Page> {
        match self {
            Self::Few(pages) => pages.get(usize::try_from(number).ok()?).copied(),
            Self::Many(tables) => {
                let table = usize::try_from(number / ADDRESSES).ok()?;
                let address = machine.read(*tables.get(table)?, number % ADDRESSES);
                Some(Page::with(address))
            }
            Self::Piece(first) => Some(first.after(number)),
        }
    }
}

impl Block {
    /// Reads a number of 8 bytes. `index` counts the numbers from the start.
    pub(super) fn number(&self, machine: &impl Machine, index: u64) -> Option<u64> {
        let page = index / ADDRESSES;
        if page >= self.count {
            return None;
        }
        let page = self.pages.page(machine, page)?;
        Some(machine.read(page, index % ADDRESSES))
    }

    /// Returns the size in bytes.
    pub(super) const fn size(&self) -> u64 {
        self.count.saturating_mul(PAGE_SIZE)
    }

    /// Copies bytes to one page. The block and the page must have them.
    pub(super) fn copy(
        &self,
        machine: &mut impl Machine,
        from: Range<u64>,
        page: Page,
        mut offset: u64,
    ) {
        let mut start = from.start;
        while start < from.end {
            let Some(source) = self.pages.page(machine, start / PAGE_SIZE) else {
                return;
            };
            let place = start % PAGE_SIZE;
            let rest = PAGE_SIZE.saturating_sub(place);
            let size = rest.min(from.end.saturating_sub(start));
            machine.copy((source, place), (page, offset), size);
            start = start.saturating_add(size);
            offset = offset.saturating_add(size);
        }
    }
}

impl<M: Machine> Kernel<'_, M> {
    pub(super) fn memory_new(
        &mut self,
        id: ProgramId,
        device: Option<Index>,
        size: u64,
    ) -> Result<Output, CallError> {
        if let Some(device) = device {
            self.check(id, device, Access::DeviceRight)?;
        }
        let count = count_pages(size)?;
        self.check_free_place(id)?;
        let mut address = 0;
        let pages = if device.is_some() {
            let first = self.memory.take_piece(&mut self.machine, id, count)?;
            address = first.address();
            BlockPages::Piece(first)
        } else {
            self.new_pages(id, count)?
        };
        let block = Block {
            pages,
            count,
            cache: Cache::Normal,
            users: 1,
            maker: Some(id),
        };
        let message = self.give_block(id, block, Rights::ALL)?;
        if device.is_some() {
            // The device can write to these pages at any time, also after its
            // driver stopped. Thus they never become free memory.
            for number in 0..count {
                self.memory.hold(Page::with(address).after(number));
            }
        }
        Ok(Message {
            numbers: [address, 0, 0, 0],
            ..message
        }
        .into())
    }

    pub(super) fn memory_device(
        &mut self,
        id: ProgramId,
        device: Index,
        address: u64,
        size: u64,
    ) -> Result<Output, CallError> {
        self.check(id, device, Access::DeviceRight)?;
        let addresses = if (address, size) == (0, 0) {
            let list = self.machine.device_list();
            list.ok_or(CallError::BadArgument)?
        } else if size > LARGEST_PIECE {
            return Err(CallError::BadArgument);
        } else {
            address..address.checked_add(size).ok_or(CallError::BadArgument)?
        };
        let size = addresses.end.saturating_sub(addresses.start);
        if size == 0
            || !size.is_multiple_of(PAGE_SIZE)
            || !addresses.start.is_multiple_of(PAGE_SIZE)
            || addresses.end > END_OF_ADDRESSES
            || !self.machine.is_device(&addresses)
        {
            return Err(CallError::BadArgument);
        }
        self.check_free_place(id)?;
        let block = Block {
            pages: BlockPages::Piece(Page::with(addresses.start)),
            count: size / PAGE_SIZE,
            cache: Cache::Device,
            users: 1,
            maker: Some(id),
        };
        let message = self.give_block(id, block, Rights::READ_WRITE)?;
        Ok(Message {
            numbers: [size, 0, 0, 0],
            ..message
        }
        .into())
    }

    pub(super) fn memory_map(
        &mut self,
        id: ProgramId,
        memory: Index,
        address: u64,
        part: Range<u64>,
        usage: Use,
    ) -> Result<Output, CallError> {
        let Access::Memory(key, rights) = self.resources.access(id, memory) else {
            return Err(CallError::NoAccess);
        };
        if !rights.contain(usage.rights()) {
            return Err(CallError::NoAccess);
        }
        let count = count_pages(part.end.saturating_sub(part.start))?;
        let block = self.resources.blocks.get(key).ok_or(CallError::NoAccess)?;
        if !part.start.is_multiple_of(PAGE_SIZE) || part.end > block.size() {
            return Err(CallError::BadArgument);
        }
        let (pages, cache) = (block.pages, block.cache);
        let permission = match usage {
            Use::Read => Permission::Read,
            Use::ReadWrite => Permission::ReadWrite,
            Use::ReadRun => Permission::ReadExecute,
        };
        let program = self.resources.program(id).ok_or(CallError::NoAccess)?;
        let mapped = program.mapped.saturating_add(count);
        if mapped > MAPPED_PAGES {
            return Err(CallError::NoMemory);
        }
        program.mapped = mapped;
        let first = part.start / PAGE_SIZE;
        for number in 0..count {
            let page = pages.page(&self.machine, first.saturating_add(number));
            let result = page.ok_or(CallError::BadArgument).and_then(|page| {
                let mapped = Mapped {
                    page,
                    permission,
                    cache,
                };
                let address = address.saturating_add(number.saturating_mul(PAGE_SIZE));
                self.memory.hold(page);
                self.add_page(id, address, mapped)
            });
            if let Err(error) = result {
                self.remove_pages(id, address, number);
                // The pages that did not get an address do not count.
                if let Some(program) = self.resources.program(id) {
                    let rest = count.saturating_sub(number);
                    program.mapped = program.mapped.saturating_sub(rest);
                }
                return Err(error);
            }
        }
        Ok(Output::default())
    }

    pub(super) fn memory_unmap(
        &mut self,
        id: ProgramId,
        address: u64,
        size: u64,
    ) -> Result<Output, CallError> {
        let count = count_pages(size)?;
        if !address.is_multiple_of(PAGE_SIZE) {
            return Err(CallError::BadArgument);
        }
        let program = self.resources.program(id).ok_or(CallError::NoAccess)?;
        let tables = ProgramTables {
            memory: &mut self.memory,
            machine: &mut self.machine,
            payer: id,
        };
        for number in 0..count {
            let address = address.saturating_add(number.saturating_mul(PAGE_SIZE));
            if program.map.find(&tables, address).is_none() {
                return Err(CallError::BadArgument);
            }
        }
        self.remove_pages(id, address, count);
        Ok(Output::default())
    }

    /// Puts a page, which has a user for this, at an address of a program. When
    /// this is not possible, the page loses the user.
    pub(super) fn add_page(
        &mut self,
        id: ProgramId,
        address: u64,
        mapped: Mapped,
    ) -> Result<(), CallError> {
        let Mapped {
            page, permission, ..
        } = mapped;
        if !self.memory.start_use(page, permission) {
            self.memory.release(page);
            return Err(CallError::NoAccess);
        }
        let program = self.resources.program(id).ok_or(CallError::NoAccess)?;
        let mut tables = ProgramTables {
            memory: &mut self.memory,
            machine: &mut self.machine,
            payer: id,
        };
        program
            .map
            .add(&mut tables, address, mapped)
            .map_err(|error| {
                self.memory.end_use(page, permission);
                self.memory.release(page);
                error.into()
            })
    }

    /// Removes pages from the addresses of the program that runs.
    fn remove_pages(&mut self, id: ProgramId, address: u64, count: u64) {
        let Some(program) = self.resources.program(id) else {
            return;
        };
        program.mapped = program.mapped.saturating_sub(count);
        for number in 0..count {
            let address = address.saturating_add(number.saturating_mul(PAGE_SIZE));
            let mut tables = ProgramTables {
                memory: &mut self.memory,
                machine: &mut self.machine,
                payer: id,
            };
            if let Some(mapped) = program.map.remove(&mut tables, address) {
                self.machine.forget_address(address);
                self.memory.end_use(mapped.page, mapped.permission);
                self.memory.release(mapped.page);
            }
        }
    }

    /// Releases all pages and tables of a program that stops.
    pub(super) fn release_map(&mut self, program: &Program) {
        self.machine.leave_map(program.map.top());
        let mut tables = ProgramTables {
            memory: &mut self.memory,
            machine: &mut self.machine,
            payer: program.id,
        };
        program.map.take_apart(
            &mut tables,
            &mut |tables, mapped| {
                tables.memory.end_use(mapped.page, mapped.permission);
                tables.memory.release(mapped.page);
            },
            &mut |tables, table| tables.memory.release(table),
        );
    }

    /// Adds a block and gives a program the access to it. The program must have
    /// a free place.
    pub(super) fn give_block(
        &mut self,
        id: ProgramId,
        block: Block,
        rights: Rights,
    ) -> Result<Message, CallError> {
        let is_full = self.resources.blocks.is_full();
        let maker = block.maker.and_then(|id| self.resources.program(id));
        if is_full || maker.is_some_and(|maker| maker.blocks >= BLOCKS_OF_PROGRAM) {
            release_pages(&mut self.memory, &self.machine, &block);
            return Err(CallError::NoMemory);
        }
        if let Some(maker) = block.maker.and_then(|id| self.resources.program(id)) {
            maker.blocks = maker.blocks.saturating_add(1);
        }
        let key = self
            .resources
            .blocks
            .add(block)
            .ok_or(CallError::NoMemory)?;
        Ok(self.give(id, Access::Memory(key, rights)))
    }

    /// Gives the launcher memory that exists before the kernel. The kernel
    /// cannot write to all of it, and also uses it itself. Thus its pages are
    /// never free.
    pub(super) fn give_start_block(
        &mut self,
        id: ProgramId,
        block: Block,
        rights: Rights,
    ) -> Result<(), CallError> {
        for number in 0..block.count {
            if let Some(page) = block.pages.page(&self.machine, number) {
                self.memory.hold(page);
            }
        }
        self.give_block(id, block, rights)?;
        Ok(())
    }

    /// Removes one access to a block.
    pub(super) fn release_block(&mut self, key: Key<Block>) {
        let Some(block) = self.resources.blocks.get_mut(key) else {
            return;
        };
        block.users = block.users.saturating_sub(1);
        if block.users != 0 {
            return;
        }
        let Some(block) = self.resources.blocks.remove(key) else {
            return;
        };
        release_pages(&mut self.memory, &self.machine, &block);
        if let Some(maker) = block.maker.and_then(|maker| self.resources.program(maker)) {
            maker.blocks = maker.blocks.saturating_sub(1);
        }
    }

    fn new_pages(&mut self, id: ProgramId, count: u64) -> Result<BlockPages, NoMemory> {
        let empty = [Page::with(0); 8];
        // The block releases exactly the pages that it has. Thus an error in
        // the middle does not lose a page.
        let mut block = Block {
            pages: if count <= 8 {
                BlockPages::Few(empty)
            } else {
                BlockPages::Many(empty)
            },
            count: 0,
            cache: Cache::Normal,
            users: 0,
            maker: None,
        };
        for number in 0..count {
            if let Err(error) = self.add_new_page(id, &mut block, number) {
                release_pages(&mut self.memory, &self.machine, &block);
                return Err(error);
            }
            block.count = number.saturating_add(1);
        }
        Ok(block.pages)
    }

    fn add_new_page(
        &mut self,
        id: ProgramId,
        block: &mut Block,
        number: u64,
    ) -> Result<(), NoMemory> {
        let mut take = || self.memory.take(&mut self.machine, id);
        let place = |index: u64| usize::try_from(index).map_err(|_| NoMemory);
        match &mut block.pages {
            BlockPages::Few(pages) => {
                *pages.get_mut(place(number)?).ok_or(NoMemory)? = take()?;
            }
            BlockPages::Many(tables) => {
                let index = place(number / ADDRESSES)?;
                let table = tables.get_mut(index).ok_or(NoMemory)?;
                let new_table = number.is_multiple_of(ADDRESSES);
                if new_table {
                    *table = take()?;
                }
                match take() {
                    Ok(page) => {
                        self.machine
                            .write(*table, number % ADDRESSES, page.address());
                    }
                    Err(error) => {
                        if new_table {
                            self.memory.release(*table);
                        }
                        return Err(error);
                    }
                }
            }
            BlockPages::Piece(_) => return Err(NoMemory),
        }
        Ok(())
    }

    pub(super) fn log(
        &mut self,
        id: ProgramId,
        address: u64,
        size: u64,
    ) -> Result<Output, CallError> {
        const SIZE: usize = 1024;
        const _: () = assert!(LARGEST_LOG == 1024, "`SIZE` must be the same number");

        let mut text = [0; SIZE];
        let size = usize::try_from(size).map_err(|_| CallError::BadArgument)?;
        let text = text.get_mut(..size).ok_or(CallError::BadArgument)?;
        let program = self.resources.program(id).ok_or(CallError::NoAccess)?;
        let mut address = address;
        let mut rest = &mut *text;
        while !rest.is_empty() {
            // The kernel does not use the address itself, so a wrong address
            // cannot stop it.
            let page_start = Page::with(address).address();
            let tables = ProgramTables {
                memory: &mut self.memory,
                machine: &mut self.machine,
                payer: id,
            };
            let mapped = program.map.find(&tables, page_start);
            let mapped = mapped.ok_or(CallError::BadArgument)?;
            if mapped.cache != Cache::Normal {
                return Err(CallError::BadArgument);
            }
            let offset = address.wrapping_sub(page_start);
            let in_page = PAGE_SIZE.saturating_sub(offset);
            let in_page = usize::try_from(in_page).map_err(|_| CallError::BadArgument)?;
            let (part, others) = rest.split_at_mut(in_page.min(rest.len()));
            self.machine.read_bytes(mapped.page, offset, part);
            rest = others;
            address = page_start.saturating_add(PAGE_SIZE);
        }
        let text = str::from_utf8(text).map_err(|_| CallError::BadArgument)?;
        self.machine.log(id, text);
        Ok(numbers([0; 4]))
    }
}

fn release_pages(memory: &mut Memory, machine: &impl Machine, block: &Block) {
    for number in 0..block.count {
        if let Some(page) = block.pages.page(machine, number) {
            memory.release(page);
        }
    }
    if let BlockPages::Many(tables) = block.pages {
        let count = usize::try_from(block.count.div_ceil(ADDRESSES)).unwrap_or(0);
        for table in tables.into_iter().take(count) {
            memory.release(table);
        }
    }
}

/// Returns the number of pages for the size of one call.
fn count_pages(size: u64) -> Result<u64, CallError> {
    if size == 0 || size > LARGEST_PIECE || !size.is_multiple_of(PAGE_SIZE) {
        return Err(CallError::BadArgument);
    }
    Ok(size / PAGE_SIZE)
}
