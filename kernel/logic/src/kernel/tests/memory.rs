// SPDX-License-Identifier: GPL-3.0-or-later

use ::messages::call::{
    CallError, FIRST_LIMIT, Index, LARGEST_PIECE, Level, Message, Request, Rights, Use,
};
use ::messages::start::{DEVICE_RIGHT, FIRST_FILE, LOG_RIGHT};

use super::machine::{CODE, DATA, FILE_PAGES, FREE, PAGES, START_PAGES, Test};

const FIRST: Index = Index::FIRST;

const fn map(memory: Index, address: u64, size: u64, usage: Use) -> Request {
    Request::MemoryMap {
        memory,
        address,
        offset: 0,
        size,
        usage,
    }
}

#[test]
fn new_memory_contains_zeros_and_stays_after_a_change() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let memory = test.memory(launcher, 3 * 4096);
    let request = Request::MemoryMap {
        memory,
        address: FREE,
        offset: 4096,
        size: 2 * 4096,
        usage: Use::ReadWrite,
    };
    test.call(launcher, request).unwrap();
    assert_eq!(*test.page(launcher, FREE), [0; 512]);
    assert_eq!(*test.page(launcher, FREE + 4096), [0; 512]);
    assert_eq!(test.entry(launcher, FREE + 2 * 4096), None);
    test.page(launcher, FREE)[0] = 42;

    let access = memory;
    test.call(launcher, map(memory, 2 * FREE, 3 * 4096, Use::Read))
        .unwrap();
    test.call(launcher, Request::AccessDrop { access }).unwrap();
    assert_eq!(test.page(launcher, 2 * FREE + 4096)[0], 42);
    assert_eq!(test.page(launcher, 2 * FREE)[0], 0);
}

#[test]
fn large_memory_has_different_pages() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let size = 1030 * 4096;
    let before = test.free();
    let memory = test.memory(launcher, size);
    test.call(launcher, map(memory, FREE, size, Use::ReadWrite))
        .unwrap();
    for number in 0..1030 {
        let page = test.page(launcher, FREE + number * 4096);
        assert_eq!(*page, [0; 512]);
        page[0] = number + 1;
    }
    for address in [FREE, FREE + 512 * 4096] {
        let size = 512 * 4096;
        test.call(launcher, Request::MemoryUnmap { address, size })
            .unwrap();
    }
    let size = 6 * 4096;
    let address = FREE + 1024 * 4096;
    test.call(launcher, Request::MemoryUnmap { address, size })
        .unwrap();
    test.call(launcher, Request::AccessDrop { access: memory })
        .unwrap();
    let [free, others @ ..] = test.free();
    assert_eq!(others, before[1..]);
    // Only the tables of the map stay: one for 1 GiB and three for 2 MiB.
    assert_eq!(before[0] - free, 3);
}

#[test]
fn processor_forgets_an_address_without_a_page() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let memory = test.memory(launcher, 2 * 4096);
    test.call(launcher, map(memory, FREE, 2 * 4096, Use::Read))
        .unwrap();
    let unmap = |address, size| Request::MemoryUnmap { address, size };
    let result = test.call(launcher, unmap(FREE, 3 * 4096));
    assert_eq!(result, Err(CallError::BadArgument));
    assert!(test.entry(launcher, FREE).is_some(), "nothing changed");
    test.call(launcher, unmap(FREE, 2 * 4096)).unwrap();
    assert_eq!(test.entry(launcher, FREE), None);
    assert_eq!(test.kernel.machine().forgotten, [FREE, FREE + 4096]);
}

#[test]
fn bad_address_or_size_gives_an_error_and_changes_nothing() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let memory = test.memory(launcher, 4 * 4096);
    let request = |address, offset, size| Request::MemoryMap {
        memory,
        address,
        offset,
        size,
        usage: Use::Read,
    };
    // The tables for this address exist after this, so that the number of free
    // pages does not change.
    test.call(launcher, request(DATA - 4096, 0, 4096)).unwrap();
    let before = test.free();
    let end = 0x7fff_ffff_f000;
    for (address, offset, size) in [
        (0, 0, 4096),
        (1, 0, 4096),
        (FREE, 0, 0),
        (FREE, 0, 4095),
        (FREE, 1, 4096),
        (FREE, 4096, 4 * 4096),
        (FREE, u64::MAX - 4095, 4096),
        (FREE, 0, u64::MAX - 4095),
        (end, 0, 4096),
        (0xffff_8000_0000_0000, 0, 4096),
        (u64::MAX - 4095, 0, 2 * 4096),
        // The second page is in use.
        (DATA - 2 * 4096, 0, 2 * 4096),
        (DATA, 0, 4096),
    ] {
        let result = test.call(launcher, request(address, offset, size));
        assert_eq!(
            result,
            Err(CallError::BadArgument),
            "{address:#x} {offset:#x} {size:#x}"
        );
    }
    assert_eq!(test.entry(launcher, DATA - 2 * 4096), None);
    assert_eq!(test.free(), before);
    for size in [0, 1, LARGEST_PIECE + 4096, u64::MAX] {
        let device = None;
        let result = test.call(launcher, Request::MemoryNew { device, size });
        assert_eq!(result, Err(CallError::BadArgument));
        let address = DATA;
        let result = test.call(launcher, Request::MemoryUnmap { address, size });
        assert_eq!(result, Err(CallError::BadArgument));
    }
}

#[test]
fn program_does_not_get_more_memory_than_its_limit() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let program = test.start(port, &[]);
    test.receive(launcher, port);
    // Of 64 MiB in this machine with 32 MiB, the launcher and the program can
    // get all pages. Thus this limit is smaller.
    let account = &mut test.kernel.memory;
    account.open(program, 100);
    let used = |test: &Test| test.kernel.memory.free_pages();
    let before = used(&test);
    let new = |pages: u64| Request::MemoryNew {
        device: None,
        size: pages * 4096,
    };
    let first = test.access(program, new(60));
    // The addresses of the 60 pages need one page more.
    assert_eq!(before - used(&test), 61);
    assert_eq!(test.call(program, new(39)), Err(CallError::NoMemory));
    assert_eq!(before - used(&test), 61, "a part of the pages did not stay");
    let second = test.access(program, new(38));
    assert_eq!(test.call(program, new(1)), Err(CallError::NoMemory));
    // A map needs pages for its tables.
    let result = test.call(program, map(first, 1 << 40, 4096, Use::Read));
    assert_eq!(result, Err(CallError::NoMemory));
    // The list of the pages is the last page of the limit.
    test.call(program, Request::AccessDrop { access: second })
        .unwrap();
    test.access(program, new(8));
    let before = used(&test);
    test.access(program, new(8));
    test.access(program, new(8));
    test.access(program, new(8));
    test.access(program, new(6));
    assert_eq!(before - used(&test), 30);
    assert_eq!(test.call(program, new(9)), Err(CallError::NoMemory));
    assert_eq!(before - used(&test), 30);
}

#[test]
fn page_that_the_machine_does_not_have_costs_nothing() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let right = test.copy(launcher, DEVICE_RIGHT);
    let program = test.start(port, &[right]);
    let mut last = None;
    for size in [LARGEST_PIECE, 1 << 20, 1 << 16, 4096] {
        let device = None;
        while let Ok(new) = test.call(launcher, Request::MemoryNew { device, size }) {
            // One large piece, so that there is enough memory after its end.
            last = last.or(new.access);
        }
    }
    test.receive(launcher, port);
    test.kernel.memory.open(program, 100);
    let new = |device, pages: u64| Request::MemoryNew {
        device,
        size: pages * 4096,
    };
    for device in [None, Some(FIRST)] {
        for _ in 0..60 {
            let result = test.call(program, new(device, 2));
            assert_eq!(result, Err(CallError::NoMemory));
        }
    }
    assert_eq!(test.kernel.memory.free_pages(), 0);
    let key = test.kernel.resources.take(launcher, last.unwrap());
    test.kernel.release(key);
    test.access(program, new(Some(FIRST), 100));
}

#[test]
fn new_program_does_not_get_the_pages_of_an_old_one_back() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let new = Request::MemoryNew {
        device: None,
        size: 60 * 4096,
    };
    let connection = test.connection(launcher, port, 5);
    let (old, _) = test.start_at(Level::Service, port, &[connection]);
    let access = test.access(old, new);
    let message = Message {
        numbers: [0; 4],
        access: Some(access),
    };
    let connection = FIRST;
    test.start_call(
        old,
        Request::Send {
            connection,
            message,
        },
    );
    test.receive(launcher, port);
    let output = test.received(launcher).unwrap().unwrap();
    let access = output.message.access.unwrap();
    test.kernel.stop(old, None);

    let (program, _) = test.start_at(Level::Service, port, &[]);
    assert_eq!(program.slot(), old.slot());
    test.kernel.memory.open(program, 100);
    test.access(program, new);
    test.call(launcher, Request::AccessDrop { access }).unwrap();
    assert_eq!(test.call(program, new), Err(CallError::NoMemory));
}

#[test]
fn first_limit_counts_all_pages_of_the_program() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    // The pages of the file and the stack, and the tables of the map: the top,
    // and for each of the two parts of the addresses one of each level. The code
    // and the data use the same table for 1 GiB, but not the same last table.
    let needed = START_PAGES + 1 + 3 + 1 + 3;
    let request = |pages: u64| Request::ProgramNew {
        right: ::messages::start::START_RIGHT,
        file: super::machine::FILE,
        limit: pages * 4096,
        port,
        mark: 0,
    };
    let before = test.free();
    let result = test.call(launcher, request(needed - 2));
    assert_eq!(result, Err(CallError::NoMemory));
    assert_eq!(test.free(), before);
    for limit in [needed - 1, needed] {
        test.access(launcher, request(limit));
    }
    for limit in [0, FIRST_LIMIT + 1] {
        let request = Request::ProgramNew {
            right: ::messages::start::START_RIGHT,
            file: super::machine::FILE,
            limit,
            port,
            mark: 0,
        };
        assert_eq!(test.call(launcher, request), Err(CallError::BadArgument));
    }
}

#[test]
fn two_programs_share_memory() {
    let mut test = Test::new();
    let (receiver, sender) = test.two_programs();
    let memory = test.memory(sender, 4096);
    test.call(sender, map(memory, FREE, 4096, Use::ReadWrite))
        .unwrap();
    test.receive(receiver, FIRST);
    let message = Message {
        numbers: [0; 4],
        access: Some(memory),
    };
    let connection = FIRST;
    test.start_call(
        sender,
        Request::Send {
            connection,
            message,
        },
    );
    let output = test.received(receiver).unwrap().unwrap();
    let memory = output.message.access.unwrap();
    test.call(receiver, map(memory, 3 * FREE, 4096, Use::Read))
        .unwrap();
    test.page(sender, FREE)[7] = 1234;
    assert_eq!(test.page(receiver, 3 * FREE)[7], 1234);
    // The bit 1 of the entry permits write.
    assert_eq!(test.entry(sender, FREE).unwrap() & 2, 2);
    assert_eq!(test.entry(receiver, 3 * FREE).unwrap() & 2, 0);
}

#[test]
fn page_never_permits_write_and_run_at_the_same_time() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let memory = test.memory(launcher, 2 * 4096);
    let write = map(memory, FREE, 4096, Use::ReadWrite);
    let run = map(memory, 2 * FREE, 2 * 4096, Use::ReadRun);
    let unmap = |address, size| Request::MemoryUnmap { address, size };
    // This does not work, so the page has no address that permits run.
    let in_use = map(memory, CODE, 4096, Use::ReadRun);
    assert_eq!(test.call(launcher, in_use), Err(CallError::BadArgument));
    test.call(launcher, write).unwrap();
    assert_eq!(test.call(launcher, run), Err(CallError::NoAccess));
    test.call(launcher, unmap(FREE, 4096)).unwrap();
    test.call(launcher, run).unwrap();
    // The bit 63 of the entry forbids run.
    assert_eq!(test.entry(launcher, 2 * FREE).unwrap() >> 63, 0);
    assert_eq!(test.call(launcher, write), Err(CallError::NoAccess));
    test.call(launcher, unmap(2 * FREE, 2 * 4096)).unwrap();
    test.call(launcher, write).unwrap();
}

#[test]
fn device_memory_is_in_one_piece_with_its_physical_address() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let request = Request::MemoryNew {
        device: Some(DEVICE_RIGHT),
        size: 5 * 4096,
    };
    let message = test.call(launcher, request).unwrap();
    let memory = message.access.unwrap();
    test.call(launcher, map(memory, FREE, 5 * 4096, Use::ReadWrite))
        .unwrap();
    for number in 0..5 {
        let entry = test.entry(launcher, FREE + number * 4096).unwrap();
        let address = entry & 0x000f_ffff_ffff_f000;
        assert_eq!(address, message.numbers[0] + number * 4096);
    }
}

#[test]
fn device_registers_are_never_memory_of_the_machine() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let device = DEVICE_RIGHT;
    let request = |address, size| Request::MemoryDevice {
        device,
        address,
        size,
    };
    let message = test.call(launcher, request(0, 0)).unwrap();
    assert_eq!(message.numbers[0], 0x10_0000, "the size of the list");
    let list = message.access.unwrap();
    test.call(launcher, map(list, FREE, 4096, Use::ReadWrite))
        .unwrap();
    let entry = test.entry(launcher, FREE).unwrap();
    assert_eq!(entry & 0x000f_ffff_ffff_f000, 0xe000_0000);
    // A read by the kernel could change the device.
    let log = Request::Log {
        right: LOG_RIGHT,
        address: FREE,
        size: 4,
    };
    assert_eq!(test.call(launcher, log), Err(CallError::BadArgument));
    // The type of cache 3 is "no cache" (bits 3 and 4).
    assert_eq!(entry & 0b1001_1000, 0b0001_1000);
    let result = test.call(launcher, map(list, 2 * FREE, 4096, Use::ReadRun));
    assert_eq!(result, Err(CallError::NoAccess));

    for (address, size) in [(0xc000_0000, LARGEST_PIECE), ((1 << 52) - 4096, 4096)] {
        test.call(launcher, request(address, size)).unwrap();
    }
    for (address, size) in [
        (0x1000, 4096),
        (0xc000_0000, 0),
        (0xc000_0001, 4096),
        (0xc000_0000, 4095),
        (u64::MAX - 4095, 8192),
        (0xc000_0000, LARGEST_PIECE + 4096),
        // An entry of the memory map has no place for the bits from 52. Without
        // them, these are normal pages.
        ((1 << 52) - 4096, 8192),
        (1 << 52, 4096),
        (1 << 62 | 0x1000, 4096),
    ] {
        let result = test.call(launcher, request(address, size));
        assert_eq!(result, Err(CallError::BadArgument), "{address:#x}");
    }
}

#[test]
fn pages_in_the_map_of_one_program_have_a_limit() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let memory = test.memory(launcher, 4 << 20);
    let mut count = 0;
    loop {
        let address = FREE + count * (4 << 20);
        match test.call(launcher, map(memory, address, 4 << 20, Use::Read)) {
            Ok(_) => count += 1,
            Err(error) => {
                assert_eq!(error, CallError::NoMemory);
                break;
            }
        }
    }
    assert_eq!(count, 64, "256 MiB");
    let address = FREE;
    let size = 4096;
    test.call(launcher, Request::MemoryUnmap { address, size })
        .unwrap();
    // A call with an error does not count. The second page is in use.
    for _ in 0..3 {
        let result = test.call(launcher, map(memory, FREE, 2 * 4096, Use::Read));
        assert_eq!(result, Err(CallError::NoMemory), "one page is left");
        let result = test.call(launcher, map(memory, FREE + 4096, 4096, Use::Read));
        assert_eq!(result, Err(CallError::BadArgument));
    }
    test.call(launcher, map(memory, FREE, 4096, Use::Read))
        .unwrap();
}

#[test]
fn memory_that_a_stopped_program_made_stays_for_the_others() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let connection = test.connection(launcher, port, 5);
    let (sender, _) = test.start_at(Level::Service, port, &[connection]);
    let memory = test.memory(sender, 4096);
    let message = Message {
        numbers: [0; 4],
        access: Some(memory),
    };
    test.start_call(
        sender,
        Request::Send {
            connection: FIRST,
            message,
        },
    );
    test.receive(launcher, port);
    let output = test.received(launcher).unwrap().unwrap();
    let access = output.message.access.unwrap();
    let answer = output.received.unwrap().answer.unwrap();
    test.call(launcher, Request::AccessDrop { access: answer })
        .unwrap();
    test.start_call(sender, Request::Stop { result: 0 });
    test.call(launcher, map(access, FREE, 4096, Use::ReadWrite))
        .unwrap();
    test.page(launcher, FREE)[0] = 1;
    // New memory does not use the same page.
    let other = test.memory(launcher, 4 << 20);
    test.call(launcher, map(other, 2 * FREE, 4 << 20, Use::Read))
        .unwrap();
    let page = test.entry(launcher, FREE).unwrap() >> 12;
    for number in 0..1024 {
        let entry = test.entry(launcher, 2 * FREE + number * 4096).unwrap();
        assert_ne!(entry << 12 >> 24, page << 24 >> 24);
    }
}

#[test]
fn file_of_the_start_image_never_becomes_free_memory() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let before = test.kernel.memory.free_pages();
    for access in [FIRST_FILE, FIRST_FILE.after(1)] {
        test.call(launcher, Request::AccessDrop { access }).unwrap();
    }
    // The files do not count for the number of pieces of the launcher.
    for _ in 0..126 {
        test.memory(launcher, 4096);
    }
    let before = before - 126;
    // The kernel cannot write to these pages, so no program can get them.
    assert_eq!(test.kernel.memory.free_pages(), before);
    test.kernel.stop(launcher, None);
    let all = u64::try_from(PAGES - FILE_PAGES).unwrap();
    assert_eq!(test.kernel.memory.free_pages(), all);
}

#[test]
fn memory_for_a_device_never_becomes_free_memory() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let right = test.copy(launcher, DEVICE_RIGHT);
    let before = test.kernel.memory.free_pages();
    let program = test.start(port, &[right]);
    test.receive(launcher, port);
    let new = |pages: u64| Request::MemoryNew {
        device: Some(FIRST),
        size: pages * 4096,
    };
    // A device can still write to the memory when its driver stopped, and also
    // when the driver released the memory too early.
    let access = test.access(program, new(3));
    test.call(program, Request::AccessDrop { access }).unwrap();
    test.access(program, new(4));
    test.kernel.stop(program, None);
    assert_eq!(before - test.kernel.memory.free_pages(), 7);
}

#[test]
fn copy_of_the_code_does_not_permit_write() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let code = test.entry(launcher, CODE).unwrap();
    let data = test.entry(launcher, DATA).unwrap();
    assert_eq!((code & 2, code >> 63), (0, 0));
    assert_eq!((data & 2, data >> 63), (2, 1));
    // The file has only the right to read.
    let file = super::machine::FILE;
    let result = test.call(launcher, map(file, FREE, 4096, Use::ReadWrite));
    assert_eq!(result, Err(CallError::NoAccess));
    let rights = Rights::ALL;
    let copy = test.access(
        launcher,
        Request::AccessCopy {
            access: file,
            rights,
        },
    );
    let result = test.call(launcher, map(copy, FREE, 4096, Use::ReadWrite));
    assert_eq!(result, Err(CallError::NoAccess));
}
