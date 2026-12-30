// SPDX-License-Identifier: GPL-3.0-or-later

//! Tools for all tests.

use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering};

use kernel_tests::Role;
use program::messages::Stopped;
use program::messages::call::{FIRST_LIMIT, Index, Level, PAGE_SIZE, Use};
use program::messages::start::{INFO, INFO_SIZE, Info, START_RIGHT};
use program::{
    NewProgram, access_drop, connection_new, memory_map, port_new, program_give, program_new,
    program_start, receive,
};

/// The next address that no code uses.
static FREE: AtomicU64 = AtomicU64::new(0x1000_0000);

/// Returns addresses that no other code uses. After them, there is a gap.
pub(crate) fn addresses(size: u64) -> u64 {
    FREE.fetch_add(size + PAGE_SIZE, Ordering::Relaxed)
}

/// Puts memory at a free address, and returns it.
pub(crate) fn map(memory: Index, size: u64, usage: Use) -> *mut u64 {
    let address = addresses(size);
    // SAFETY: No other code uses the address.
    unsafe { memory_map(memory, address, 0, size, usage) }.unwrap();
    pointer(address)
}

pub(crate) fn pointer<T>(address: u64) -> *mut T {
    ptr::with_exposed_provenance_mut(usize::try_from(address).unwrap())
}

/// Reads one of the 512 numbers of a page that `map` returned.
pub(crate) fn number(page: *mut u64, index: usize) -> u64 {
    assert!(index < 512);
    // SAFETY: The number is in the page.
    let place = unsafe { page.add(index) };
    // SAFETY: The tests do not remove a page that they still read.
    unsafe { place.read_volatile() }
}

/// Writes one of the 512 numbers of a page that `map` returned.
pub(crate) fn set_number(page: *mut u64, index: usize, value: u64) {
    assert!(index < 512);
    // SAFETY: The number is in the page.
    let place = unsafe { page.add(index) };
    // SAFETY: The tests do not remove a page that they still use.
    unsafe { place.write_volatile(value) }
}

pub(crate) fn info() -> Info<'static> {
    let page: *const [u8; INFO_SIZE] = map(INFO, PAGE_SIZE, Use::Read).cast();
    // SAFETY: The page stays at this address, and nobody changes it.
    Info::new(unsafe { &*page })
}

/// The access to the memory with the file of a program.
pub(crate) fn file(name: &str) -> Index {
    let mut files = info().files();
    let file = files.find(|(_, file)| file.name == name);
    file.unwrap().0
}

/// Starts programs with one file and one port for their stops.
pub(crate) struct Starter {
    file: Index,
    pub(crate) stops: Index,
}

impl Starter {
    pub(crate) fn new() -> Self {
        Self {
            file: file("test-program"),
            stops: port_new().unwrap(),
        }
    }

    /// Makes a program that does not run yet.
    pub(crate) fn make(&self, limit: u64, mark: u64) -> Index {
        program_new(NewProgram {
            right: START_RIGHT,
            file: self.file,
            limit,
            port: self.stops,
            mark,
        })
        .unwrap()
    }

    /// Starts a program at the lower level. It gets these accesses.
    pub(crate) fn start(&self, role: Role, number: u32, accesses: &[Index]) -> Index {
        self.start_at(Level::Program, role, number, accesses)
    }

    pub(crate) fn start_at(
        &self,
        level: Level,
        role: Role,
        number: u32,
        accesses: &[Index],
    ) -> Index {
        let program = self.make(FIRST_LIMIT, 1);
        for access in accesses {
            program_give(program, *access).unwrap();
        }
        program_start(program, level, role.start_number(number)).unwrap();
        program
    }

    /// Waits until a program stopped, and returns the reason.
    pub(crate) fn wait(&self) -> Stopped {
        let (message, received) = receive(self.stops, None).unwrap();
        assert_eq!(received.answer, None);
        Stopped::from_number(message.numbers[0]).unwrap()
    }

    /// Does the work of a role to its end, and returns the reason of the stop.
    pub(crate) fn run(&self, role: Role, number: u32, accesses: &[Index]) -> Stopped {
        let program = self.start(role, number, accesses);
        let reason = self.wait();
        access_drop(program).unwrap();
        reason
    }

    /// Starts a program that answers messages, and returns the program and a
    /// connection with this mark.
    pub(crate) fn answerer(&self, level: Level) -> (Index, Index) {
        let port = port_new().unwrap();
        let connection = connection_new(port, 1).unwrap();
        let program = self.start_at(level, Role::Answer, 0, &[port]);
        (program, connection)
    }
}
