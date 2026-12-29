// SPDX-License-Identifier: GPL-3.0-or-later

//! Memory of one program and of two.

use kernel_tests::{Role, SHARED_NUMBER};
use program::messages::Stopped;
use program::messages::call::{
    CallError, FIRST_LIMIT, LARGEST_PIECE, Level, PAGE_SIZE, Rights, Use,
};
use program::{access_copy, access_drop, memory_new, memory_unmap, program_start};

use crate::tools::{Starter, map, number, set_number};

pub(crate) fn limit() {
    // The launcher has the same limit as each program.
    let mut pieces = 0;
    let mut last = None;
    loop {
        match memory_new(LARGEST_PIECE) {
            Ok(memory) => {
                pieces += 1;
                last = Some(memory);
            }
            Err(error) => {
                assert_eq!(error, CallError::NoMemory);
                break;
            }
        }
    }
    assert_eq!(
        pieces, 3,
        "64 MiB, without the memory of the program itself"
    );
    // It works again after the program releases a part.
    access_drop(last.unwrap()).unwrap();
    memory_new(LARGEST_PIECE).unwrap();

    let starter = Starter::new();
    for limit in [1 << 20, 2 << 20, FIRST_LIMIT] {
        let program = starter.make(limit, 1);
        let number = Role::TakeMemory.start_number(0);
        program_start(program, Level::Program, number).unwrap();
        let Stopped::Finished(pages) = starter.wait() else {
            panic!("the program must get an error and not stop");
        };
        let limit = limit / PAGE_SIZE;
        let pages = u64::from(pages);
        // Its file, its stack and the tables need about 50 pages. The lists of
        // the pieces need more.
        assert!(pages < limit && pages > limit - 100, "{pages} of {limit}");
        access_drop(program).unwrap();
    }
}

pub(crate) fn shared() {
    let starter = Starter::new();
    let memory = memory_new(PAGE_SIZE).unwrap();
    let page = map(memory, PAGE_SIZE, Use::ReadWrite);
    assert_eq!(number(page, 0), 0, "new memory has zeros");
    set_number(page, 0, SHARED_NUMBER);
    let read = access_copy(memory, Rights::READ).unwrap();
    let reason = starter.run(Role::ReadShared, 0, &[read]);
    assert_eq!(reason, Stopped::Finished(0));

    // A different program changes the page, and the launcher sees it.
    let memory = memory_new(PAGE_SIZE).unwrap();
    let page = map(memory, PAGE_SIZE, Use::ReadWrite);
    let copy = access_copy(memory, Rights::ALL).unwrap();
    starter.start(Role::Count, 5, &[copy]);
    let port = program::port_new().unwrap();
    program::timer(port, 1, program::time().0 + 20_000_000).unwrap();
    program::receive(port, None).unwrap();
    let count = number(page, 5);
    assert!(count > 1000, "{count}");

    let address = u64::try_from(page.addr()).unwrap();
    // SAFETY: The test does not use the page after this.
    unsafe { memory_unmap(address, PAGE_SIZE) }.unwrap();
    // SAFETY: As before.
    let again = unsafe { memory_unmap(address, PAGE_SIZE) };
    assert_eq!(again, Err(CallError::BadArgument));
}
