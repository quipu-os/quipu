// SPDX-License-Identifier: GPL-3.0-or-later

use alloc::vec::Vec;

use ::messages::call::{CallError, FIRST_LIMIT, Index, Level, Message, Request};
use ::messages::start::{
    DEVICE_RIGHT, FIRST_FILE, INFO, INFO_SIZE, Info, LOG_RIGHT, SCREEN, START_RIGHT, Screen,
};
use ::messages::{Fault, Stopped};

use super::super::{Next, StartError};
use super::machine::{CODE, DATA, FILE, FREE, STOPS, Test};

const FIRST: Index = Index::FIRST;

const FORM: Screen = Screen {
    width: 640,
    height: 480,
    pitch: 2560,
    offset: 0,
    bits: 32,
    colors: [16, 8, 0],
};

#[test]
fn launcher_starts_with_its_file_and_its_stack() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let context = test.context(launcher).unwrap();
    assert_eq!(context.instruction, CODE + 0x100);
    assert_eq!(context.stack, 0x7fff_ffff_f000);
    assert_eq!(context.flags, 0x202, "interrupts are on");
    assert_eq!(context.general, super::super::General::default());

    let mut first = [0; 512];
    let mut second = first;
    first[511] = 0x1111;
    second[0] = 0x2222;
    assert_eq!(*test.page(launcher, DATA), first);
    assert_eq!(*test.page(launcher, DATA + 4096), second);
    assert_eq!(*test.page(launcher, CODE), super::machine::file());
    assert_eq!(*test.page(launcher, context.stack - 4096), [0; 512]);
    assert!(test.entry(launcher, context.stack - (128 << 10)).is_some());
    let below = context.stack - (128 << 10) - 4096;
    assert_eq!(test.entry(launcher, below), None);
    // The upper half of the addresses is the one of the kernel.
    let map = test.kernel.resources.program(launcher).unwrap().map.top();
    let machine = &test.kernel.machine;
    let top = machine.pages[usize::try_from(map.address() / 4096).unwrap()];
    assert_eq!(top[256..], [0xabc_d003; 256]);
}

#[test]
fn launcher_gets_all_access_that_exists_at_the_start() {
    for screen in [None, Some(FORM)] {
        let mut test = Test::with(&["program", "launcher", "other"], screen);
        let launcher = test.launcher;
        let request = Request::MemoryMap {
            memory: INFO,
            address: FREE,
            offset: 0,
            size: 4096,
            usage: ::messages::call::Use::Read,
        };
        test.call(launcher, request).unwrap();
        let write = Request::MemoryMap {
            memory: INFO,
            address: 3 * FREE,
            offset: 0,
            size: 4096,
            usage: ::messages::call::Use::ReadWrite,
        };
        assert_eq!(test.call(launcher, write), Err(CallError::NoAccess));
        let page = test.page(launcher, FREE);
        let bytes: Vec<u8> = page
            .iter()
            .flat_map(|number| number.to_le_bytes())
            .collect();
        let bytes: [u8; INFO_SIZE] = bytes.try_into().unwrap();
        let info = Info::new(&bytes);
        assert_eq!(info.command_line(), "test=one");
        // The screen starts in the middle of a page.
        let offset = 0x800;
        let expected = screen.map(|form| Screen { offset, ..form });
        assert_eq!(info.screen(), expected);
        let files: Vec<_> = info
            .files()
            .map(|(index, file)| (index, file.name))
            .collect();
        let expected = [
            (FIRST_FILE, "program"),
            (FIRST_FILE.after(1), "launcher"),
            (FIRST_FILE.after(2), "other"),
        ];
        assert_eq!(files, expected);

        let port = test.port(launcher);
        let expected = if screen.is_some() {
            FIRST_FILE.after(3)
        } else {
            SCREEN
        };
        assert_eq!(port, expected, "the first free place");
        assert!(test.new_program(port, 0).is_ok());
        let size = 4096;
        let device = Some(DEVICE_RIGHT);
        assert!(
            test.call(launcher, Request::MemoryNew { device, size })
                .is_ok()
        );
        assert!(test.log(launcher, "text").is_ok());
        if screen.is_some() {
            let request = Request::MemoryMap {
                memory: SCREEN,
                address: 2 * FREE,
                offset: 0,
                size: 301 * 4096,
                usage: ::messages::call::Use::ReadWrite,
            };
            test.call(launcher, request).unwrap();
            let entry = test.entry(launcher, 2 * FREE + 300 * 4096).unwrap();
            let last = 0xc000_0000 + 300 * 4096;
            assert_eq!(entry & 0x000f_ffff_ffff_f000, last);
            // The type of cache 5 joins writes (bits 3 and 7).
            assert_eq!(entry & 0b1001_1000, 0b1000_1000);
        }
    }
}

#[test]
fn kernel_does_not_start_without_a_correct_launcher() {
    let mut test = Test::new();
    let mut start = |name, page, size| {
        let file = super::super::StartFile {
            name,
            start: crate::pages::Page::with(page),
            size,
        };
        test.kernel.start_launcher(super::super::StartImage {
            files: [file].into_iter(),
            screen: None,
            command_line: "",
        })
    };
    assert_eq!(start("launch", 0, 4096), Err(StartError::NoLauncher));
    let bad = Err(StartError::BadLauncher(CallError::BadArgument));
    assert_eq!(start("launcher", 4096, 4096), bad);
    assert_eq!(start("launcher", 0, 0), bad);
}

#[test]
fn new_program_has_only_the_access_that_the_launcher_gives() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let program = test.new_program(port, 3).unwrap();
    let log = test.copy(launcher, LOG_RIGHT);
    let connection = test.connection(launcher, port, 8);
    for (access, place) in [(log, 1), (connection, 2)] {
        let give = Request::ProgramGive { program, access };
        assert_eq!(test.call(launcher, give).unwrap().numbers, [place, 0, 0, 0]);
        assert_eq!(test.call(launcher, give), Err(CallError::NoAccess));
    }
    let give = Request::ProgramGive {
        program,
        access: program,
    };
    assert_eq!(test.call(launcher, give), Err(CallError::NoAccess));
    let start = Request::ProgramStart {
        program,
        level: Level::Program,
        number: 1234,
    };
    test.call(launcher, start).unwrap();
    assert_eq!(test.call(launcher, start), Err(CallError::NoAccess));
    let access = test.copy(launcher, LOG_RIGHT);
    let give = Request::ProgramGive { program, access };
    assert_eq!(test.call(launcher, give), Err(CallError::NoAccess));

    test.receive(launcher, port);
    let Next::Run(run) = test.kernel.next(test.now) else {
        panic!("the program is ready");
    };
    assert_eq!(run.context.general.rdi, 1234);
    let new = run.program;
    let port_of_new = test.port(new);
    assert_eq!(port_of_new, Index::new(3).unwrap());
    let notify = Request::Notify {
        connection: Index::new(2).unwrap(),
        number: 1,
    };
    test.start_call(new, notify);
    let output = test.received(launcher).unwrap().unwrap();
    assert_eq!(output.received.unwrap().mark, 8);
}

#[test]
fn program_with_a_full_table_gets_no_access() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let program = test.new_program(port, 3).unwrap();
    for _ in 0..255 {
        let access = test.copy(launcher, LOG_RIGHT);
        test.call(launcher, Request::ProgramGive { program, access })
            .unwrap();
    }
    let access = test.copy(launcher, LOG_RIGHT);
    let result = test.call(launcher, Request::ProgramGive { program, access });
    assert_eq!(result, Err(CallError::TableFull));
    // The launcher still has the access.
    test.call(launcher, Request::AccessDrop { access }).unwrap();
}

#[test]
fn launcher_gets_the_reason_when_a_program_stopped() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);

    let program = test.start(port, &[]);
    test.receive(launcher, port);
    test.start_call(program, Request::Stop { result: 7 });
    let output = test.received(launcher).unwrap().unwrap();
    assert_eq!(output.received.unwrap().mark, 77);
    let reason = Stopped::from_number(output.message.numbers[0]);
    assert_eq!(reason, Some(Stopped::Finished(7)));

    let (_, program) = test.start_at(Level::Program, port, &[]);
    let stop = Request::ProgramStop { program };
    test.call(launcher, stop).unwrap();
    assert_eq!(test.stopped(port), Some((77, Stopped::ByOther)));
    // It is already stopped.
    test.call(launcher, stop).unwrap();
    assert_eq!(test.stopped(port), None);
}

#[test]
fn fault_stops_only_the_program_that_made_it() {
    let mut test = Test::new();
    let (receiver, sender) = test.two_programs();
    let context = test.context(sender).unwrap();
    test.kernel.pause(context, test.now);
    test.kernel.fault(Fault::Write);
    let output = test.received(test.launcher).unwrap().unwrap();
    let reason = Stopped::from_number(output.message.numbers[0]);
    assert_eq!(reason, Some(Stopped::Fault(Fault::Write)));
    assert!(test.kernel.resources.program(sender).is_none());
    test.receive(test.launcher, STOPS);
    assert!(test.call(receiver, Request::Time).is_ok());
}

#[test]
fn program_that_never_starts_goes_away_with_its_access() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let before = test.free();
    let outer = test.new_program(port, 1).unwrap();
    let inner = test.new_program(port, 2).unwrap();
    let access = inner;
    let program = outer;
    test.call(launcher, Request::ProgramGive { program, access })
        .unwrap();
    assert_ne!(test.free(), before);
    let access = outer;
    test.call(launcher, Request::AccessDrop { access }).unwrap();
    assert_eq!(test.free(), before);
    assert_eq!(test.stopped(port), None, "there is no notice");
}

#[test]
fn program_runs_on_without_the_access_to_it() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let (program, access) = test.start_at(Level::Program, port, &[]);
    test.call(launcher, Request::AccessDrop { access }).unwrap();
    test.receive(launcher, port);
    assert!(test.call(program, Request::Time).is_ok());
}

#[test]
fn wrong_file_gives_an_error_and_uses_no_memory() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let memory = test.memory(launcher, 4096);
    let before = test.free();
    let request = Request::ProgramNew {
        right: START_RIGHT,
        file: memory,
        limit: FIRST_LIMIT,
        port,
        mark: 0,
    };
    assert_eq!(test.call(launcher, request), Err(CallError::BadArgument));
    let request = Request::ProgramNew {
        right: START_RIGHT,
        file: FILE,
        limit: 0,
        port,
        mark: 0,
    };
    assert_eq!(test.call(launcher, request), Err(CallError::BadArgument));
    assert_eq!(test.free(), before);
}

#[test]
fn there_can_be_32_programs() {
    let mut test = Test::new();
    let port = test.port(test.launcher);
    for mark in 1..32 {
        test.new_program(port, mark).unwrap();
    }
    assert_eq!(test.new_program(port, 32), Err(CallError::NoMemory));
}

#[test]
fn ten_thousand_starts_do_not_use_up_the_memory() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let connection = test.connection(launcher, port, 5);
    let before = test.free();
    for number in 0..10_000 {
        let copy = test.copy(launcher, connection);
        let (program, access) = test.start_at(Level::Service, port, &[copy]);
        // The program makes one resource of each kind, and does not release them.
        let own = test.port(program);
        let to_self = test.connection(program, own, 1);
        let memory = test.memory(program, 9 * 4096);
        let map = Request::MemoryMap {
            memory,
            address: FREE,
            offset: 0,
            size: 9 * 4096,
            usage: ::messages::call::Use::ReadWrite,
        };
        test.call(program, map).unwrap();
        let timer = Request::Timer {
            port: own,
            mark: 2,
            time: u64::MAX - 1,
        };
        test.call(program, timer).unwrap();
        // It stops in different states.
        match number % 4 {
            0 => test.start_call(program, Request::Stop { result: 0 }),
            1 => test.send(program, FIRST, 0),
            2 => test.receive(program, own),
            _ => {
                test.send(program, to_self, 0);
            }
        }
        test.call(launcher, Request::ProgramStop { program: access })
            .unwrap();
        test.call(launcher, Request::AccessDrop { access }).unwrap();
        assert!(test.stopped(port).is_some());
        assert_eq!(test.free(), before);
        test.kernel.machine().left.clear();
    }
    assert_eq!(test.call(launcher, Request::Time).unwrap().access, None);
}

#[test]
fn access_to_a_stopped_program_never_means_a_new_one() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let (old, access) = test.start_at(Level::Program, port, &[]);
    let stop = Request::ProgramStop { program: access };
    test.call(launcher, stop).unwrap();
    assert!(test.stopped(port).is_some());
    let new = test.start(port, &[]);
    assert_eq!(new.slot(), old.slot());
    test.call(launcher, stop).unwrap();
    assert_eq!(test.stopped(port), None);
    assert!(test.context(new).is_some());
}

#[test]
fn processor_leaves_the_map_of_a_stopped_program() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let (program, access) = test.start_at(Level::Program, port, &[]);
    let map = test.kernel.resources.program(program).unwrap().map.top();
    test.call(launcher, Request::ProgramStop { program: access })
        .unwrap();
    assert_eq!(test.kernel.machine().left, [map]);

    // The next program at this place has a new map with the same cache number.
    let mut seen = Vec::new();
    let (program, _) = test.start_at(Level::Program, port, &[]);
    // The first notice waits.
    assert!(test.stopped(port).is_some());
    test.receive(launcher, port);
    for _ in 0..2 {
        let Next::Run(run) = test.kernel.next(test.now) else {
            panic!("the program is ready");
        };
        assert_eq!(run.program, program);
        seen.push((run.cache_number, run.new_map));
    }
    assert_eq!(seen, [(2, true), (2, false)]);
}

#[test]
fn program_with_the_access_to_a_different_one_starts_and_stops_it() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let program = test.new_program(port, 1).unwrap();
    // A program can get the access to a different one, and stop it.
    let other = test.new_program(port, 2).unwrap();
    let access = other;
    test.call(launcher, Request::ProgramGive { program, access })
        .unwrap();
    let start = Request::ProgramStart {
        program,
        level: Level::Service,
        number: 0,
    };
    test.call(launcher, start).unwrap();
    let new = test.kernel.resources.programs[1].as_ref().unwrap().id;
    let start = Request::ProgramStart {
        program: FIRST,
        level: Level::Service,
        number: 0,
    };
    assert_eq!(test.call(new, start), Ok(Message::default()));
    assert!(
        test.call(new, Request::ProgramStop { program: FIRST })
            .is_ok()
    );
    assert_eq!(test.stopped(port), Some((2, Stopped::ByOther)));
}
