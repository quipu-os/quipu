// SPDX-License-Identifier: GPL-3.0-or-later

//! Who uses each page of the machine, and who pays for it.
//!
//! The program that makes a page pays for it until the page is free, or until
//! this program stops. Thus a program cannot get more memory than its limit when
//! it gives memory to a different program.

use core::num::NonZeroU32;

use crate::machine::Machine;
use crate::map::{Permission, Tables};
use crate::pages::{FreePages, PAGE_SIZE, Page};

/// The largest number of programs at the same time.
pub const PROGRAMS: usize = 32;
const PROGRAMS_32: u32 = 32;
const _: () = assert!(PROGRAMS == 32, "the two numbers must be equal");

/// The number of one start of a program. No other start gets the same number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgramId(NonZeroU32);

impl ProgramId {
    /// Returns the first number for each place in the list of programs.
    pub(crate) fn first(slot: usize) -> Option<Self> {
        let number = u32::try_from(slot).ok()?.checked_add(1)?;
        NonZeroU32::new(number).map(Self)
    }

    /// Returns the next number for the same place. Returns `None` when all
    /// numbers were used.
    pub(crate) fn next(self) -> Option<Self> {
        self.0.checked_add(PROGRAMS_32).map(Self)
    }

    /// Returns the place in the list of programs.
    pub(crate) fn slot(self) -> usize {
        let slot = self.0.get().wrapping_sub(1) % PROGRAMS_32;
        usize::try_from(slot).unwrap_or(0)
    }

    /// Returns the number.
    #[must_use]
    pub const fn number(self) -> u32 {
        self.0.get()
    }
}

/// There is no free page, or the program is at its limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NoMemory;

/// What the kernel knows about one page.
#[derive(Clone, Copy, Debug, Default)]
pub struct PageState {
    /// How many times the page is in use: in a map, in an access to memory, or
    /// as a table. It is free at 0.
    users: u32,
    /// The program that pays for the page.
    payer: Option<ProgramId>,
    /// The number of addresses of programs that permit write.
    write: u32,
    /// The number of addresses of programs that permit run.
    run: u32,
}

#[derive(Clone, Copy, Debug)]
struct Account {
    owner: Option<ProgramId>,
    /// The number of pages.
    used: u64,
    limit: u64,
}

/// All memory that the kernel can give to programs.
#[derive(Debug)]
pub struct Memory<'memory> {
    free: FreePages<'memory>,
    /// One state for each page of the machine. A page behind the end belongs to
    /// a device.
    pages: &'memory mut [PageState],
    accounts: [Account; PROGRAMS],
}

impl<'memory> Memory<'memory> {
    /// Takes the control of the free pages. `pages` has one state for each page
    /// of the machine, from the address 0. A page that is not free now is never
    /// free.
    pub fn new(free: FreePages<'memory>, pages: &'memory mut [PageState]) -> Self {
        for (number, page) in (0..).zip(&mut *pages) {
            *page = PageState {
                users: u32::from(!free.is_free(number)),
                ..PageState::default()
            };
        }
        Self {
            free,
            pages,
            accounts: [Account {
                owner: None,
                used: 0,
                limit: 0,
            }; PROGRAMS],
        }
    }

    /// Returns the number of free pages.
    #[must_use]
    pub const fn free_pages(&self) -> u64 {
        self.free.count()
    }

    /// Starts to count the pages of a program.
    pub(crate) fn open(&mut self, owner: ProgramId, limit: u64) {
        if let Some(account) = self.accounts.get_mut(owner.slot()) {
            *account = Account {
                owner: Some(owner),
                used: 0,
                limit,
            };
        }
    }

    /// Ends the account of a program. Nobody pays for the pages that a different
    /// program still uses.
    pub(crate) fn close(&mut self, owner: ProgramId) {
        if let Some(account) = self.account(owner) {
            account.owner = None;
        }
    }

    /// Takes a page that contains only zeros. It has one user.
    pub(crate) fn take(
        &mut self,
        machine: &mut impl Machine,
        payer: ProgramId,
    ) -> Result<Page, NoMemory> {
        self.pay(payer, 1)?;
        let Some(page) = self.free.take() else {
            self.pay_back(payer);
            return Err(NoMemory);
        };
        self.start_page(machine, page, payer);
        Ok(page)
    }

    /// Takes pages in one piece, and returns the first one. Each one contains
    /// only zeros and has one user.
    pub(crate) fn take_piece(
        &mut self,
        machine: &mut impl Machine,
        payer: ProgramId,
        count: u64,
    ) -> Result<Page, NoMemory> {
        self.pay(payer, count)?;
        let Some(first) = self.free.take_piece(count) else {
            (0..count).for_each(|_| self.pay_back(payer));
            return Err(NoMemory);
        };
        for number in 0..count {
            self.start_page(machine, first.after(number), payer);
        }
        Ok(first)
    }

    /// Adds a user to a page.
    pub(crate) fn hold(&mut self, page: Page) {
        if let Some(state) = self.state(page) {
            state.users = state.users.saturating_add(1);
        }
    }

    /// Removes a user from a page. After the last one, the page is free.
    pub(crate) fn release(&mut self, page: Page) {
        let Some(state) = self.state(page) else {
            return;
        };
        state.users = state.users.saturating_sub(1);
        if state.users != 0 {
            return;
        }
        let payer = state.payer.take();
        let start = page.address();
        // The page is in the machine and not free, so this gives no error.
        let _ = self.free.add(start..start.saturating_add(PAGE_SIZE));
        if let Some(payer) = payer {
            self.pay_back(payer);
        }
    }

    /// Notes that a program can use the page at one more address. Returns
    /// `false` when the page would then permit write and run.
    pub(crate) fn start_use(&mut self, page: Page, permission: Permission) -> bool {
        let Some(state) = self.state(page) else {
            // The registers of a device are never code.
            return permission != Permission::ReadExecute;
        };
        let (count, other) = match permission {
            Permission::Read => return true,
            Permission::ReadWrite => (&mut state.write, state.run),
            Permission::ReadExecute => (&mut state.run, state.write),
        };
        if other != 0 {
            return false;
        }
        *count = count.saturating_add(1);
        true
    }

    /// Notes that one address of a page is not in use any more.
    pub(crate) fn end_use(&mut self, page: Page, permission: Permission) {
        let Some(state) = self.state(page) else {
            return;
        };
        let count = match permission {
            Permission::Read => return,
            Permission::ReadWrite => &mut state.write,
            Permission::ReadExecute => &mut state.run,
        };
        *count = count.saturating_sub(1);
    }

    fn start_page(&mut self, machine: &mut impl Machine, page: Page, payer: ProgramId) {
        machine.clear(page);
        if let Some(state) = self.state(page) {
            *state = PageState {
                users: 1,
                payer: Some(payer),
                write: 0,
                run: 0,
            };
        }
    }

    fn state(&mut self, page: Page) -> Option<&mut PageState> {
        let number = usize::try_from(page.address() / PAGE_SIZE).ok()?;
        self.pages.get_mut(number)
    }

    fn account(&mut self, owner: ProgramId) -> Option<&mut Account> {
        let account = self.accounts.get_mut(owner.slot())?;
        (account.owner == Some(owner)).then_some(account)
    }

    fn pay(&mut self, payer: ProgramId, count: u64) -> Result<(), NoMemory> {
        let account = self.account(payer).ok_or(NoMemory)?;
        let used = account.used.saturating_add(count);
        if used > account.limit {
            return Err(NoMemory);
        }
        account.used = used;
        Ok(())
    }

    fn pay_back(&mut self, payer: ProgramId) {
        if let Some(account) = self.account(payer) {
            account.used = account.used.saturating_sub(1);
        }
    }
}

/// The tables for the memory map of one program, which pays for them.
pub(crate) struct ProgramTables<'kernel, 'memory, M> {
    pub(crate) memory: &'kernel mut Memory<'memory>,
    pub(crate) machine: &'kernel mut M,
    pub(crate) payer: ProgramId,
}

impl<M: Machine> Tables for ProgramTables<'_, '_, M> {
    fn new_table(&mut self) -> Option<Page> {
        self.memory.take(self.machine, self.payer).ok()
    }

    fn read(&self, table: Page, index: u64) -> u64 {
        self.machine.read(table, index)
    }

    fn write(&mut self, table: Page, index: u64, entry: u64) {
        self.machine.write(table, index, entry);
    }
}
