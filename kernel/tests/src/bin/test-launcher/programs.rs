// SPDX-License-Identifier: GPL-3.0-or-later

//! The life of programs, and what they cannot do.

use kernel_tests::{BAD_STACK, Role};
use program::messages::call::{CallError, Index, Level, Message, PAGE_SIZE, Rights, Use};
use program::messages::start::{LOG_RIGHT, SCREEN};
use program::messages::{Fault, Stopped};
use program::{
    access_copy, access_drop, line, memory_new, port_new, program_give, program_start,
    program_stop, receive, send, time, timer,
};

use crate::tools::{Starter, info, map, number};

/// The kernel can have this number of programs at the same time, with the
/// launcher.
const PROGRAMS: u32 = 32;

pub(crate) fn life_of_a_program() {
    let starter = Starter::new();
    let program = starter.make(1 << 20, 9);
    let log = access_copy(LOG_RIGHT, Rights::ALL).unwrap();
    assert_eq!(program_give(program, log), Ok(Index::FIRST));
    assert_eq!(program_give(program, log), Err(CallError::NoAccess));
    let start = |number| program_start(program, Level::Program, Role::Stop.start_number(number));
    start(42).unwrap();
    assert_eq!(start(42), Err(CallError::NoAccess), "it runs already");
    let (message, received) = receive(starter.stops, None).unwrap();
    assert_eq!(received.mark, 9);
    let reason = Stopped::from_number(message.numbers[0]);
    assert_eq!(reason, Some(Stopped::Finished(42)));
    // It is already stopped, so this does nothing.
    program_stop(program).unwrap();
    access_drop(program).unwrap();

    // Each program here has the only access to the one before. The kernel
    // releases all of them at the same time, and its stack is long enough.
    for _ in 0..3 {
        let mut last = starter.make(1 << 20, 1);
        for _ in 0..PROGRAMS - 2 {
            let program = starter.make(1 << 20, 1);
            program_give(program, last).unwrap();
            last = program;
        }
        access_drop(last).unwrap();
    }
}

pub(crate) fn no_access() {
    let starter = Starter::new();
    let reason = starter.run(Role::NoAccess, 0, &[]);
    assert_eq!(reason, Stopped::Finished(0), "calls that were permitted");
}

/// What a program does that is not permitted, and the fault that the launcher
/// must get. The place in the list is the number for `Role::Fail`.
const FAULTS: [(&str, Fault); 19] = [
    ("read from the address 0", Fault::Read),
    ("write to an address without memory", Fault::Write),
    ("write to its code", Fault::Write),
    ("read from the kernel", Fault::Read),
    ("write to the memory of the machine", Fault::Write),
    ("run its data", Fault::Run),
    ("run the kernel", Fault::Run),
    (
        "jump to an address that cannot exist",
        Fault::Instruction(13),
    ),
    (
        "use an instruction that does not exist",
        Fault::Instruction(6),
    ),
    ("switch off the interrupts", Fault::Instruction(13)),
    ("use a port of a device", Fault::Instruction(13)),
    ("start an interrupt of the kernel", Fault::Instruction(13)),
    ("divide by zero", Fault::Instruction(0)),
    ("use the large registers", Fault::Instruction(6)),
    ("change the memory map", Fault::Instruction(13)),
    ("fill its stack", Fault::Write),
    ("write to memory that it removed", Fault::Write),
    ("stop after each instruction", Fault::Instruction(1)),
    ("use the old registers for numbers", Fault::Instruction(7)),
];

pub(crate) fn faults() {
    let starter = Starter::new();
    let (_, connection) = starter.answerer(Level::Program);
    for (number, (name, fault)) in (0..).zip(FAULTS) {
        line!("a program tries to {name}");
        let reason = starter.run(Role::Fail, number, &[]);
        assert_eq!(reason, Stopped::Fault(fault), "{name}");
        // The other program still works.
        let answer = send(connection, Message::new([1, 2, 3, 4]));
        assert_eq!(answer, Ok(Message::new([2, 3, 4, 5])));
    }
    // A processor gives the error 12 for this, and QEMU without KVM gives 13.
    let reason = starter.run(Role::Fail, BAD_STACK, &[]);
    line!("a program with a stack that cannot exist: {reason}");
    assert!(
        [12, 13]
            .map(|error| Stopped::Fault(Fault::Instruction(error)))
            .contains(&reason)
    );
}

/// Two programs with an endless loop, a program with much work, and a service
/// with a timer.
pub(crate) fn endless_loops() {
    let starter = Starter::new();
    let memory = memory_new(PAGE_SIZE).unwrap();
    let page = map(memory, PAGE_SIZE, Use::ReadWrite);
    for place in 0..2 {
        let copy = access_copy(memory, Rights::ALL).unwrap();
        starter.start(Role::Count, place, &[copy]);
    }
    // The launcher is a service. Its timer comes also during the loops, and it
    // runs at once and not after the turns of the two programs.
    let port = port_new().unwrap();
    let mut late = [0; 50];
    for time_late in &mut late {
        let end = time().0 + 1_000_000;
        timer(port, 1, end).unwrap();
        receive(port, None).unwrap();
        *time_late = time().0 - end;
    }
    late.sort_unstable();
    line!("the timer was {} µs late", late[25] / 1000);
    assert!(late[25] < 2_500_000, "a turn has 5 ms");

    // The program with messages ends, and both loops made progress.
    let (_, connection) = starter.answerer(Level::Program);
    let (start, _) = time();
    let reason = starter.run(Role::Send, 2000, &[connection]);
    assert_eq!(reason, Stopped::Finished(0));
    // Only the time of each program counts. If each message waited until the
    // turns of the loops end, this would need 20 s.
    let milliseconds = (time().0 - start) / 1_000_000;
    line!("2000 messages needed {milliseconds} ms");
    assert!(milliseconds < 2000);
    timer(port, 1, time().0 + 100_000_000).unwrap();
    receive(port, None).unwrap();
    let counts = [0, 1].map(|place| number(page, place));
    line!("the loops counted to {} and {}", counts[0], counts[1]);
    assert!(counts[0] > counts[1] / 4 && counts[1] > counts[0] / 4);
}

/// A program with long kernel calls gets no more time than an endless loop.
pub(crate) fn long_calls() {
    let starter = Starter::new();
    let memory = memory_new(PAGE_SIZE).unwrap();
    let page = map(memory, PAGE_SIZE, Use::ReadWrite);
    let copy = access_copy(memory, Rights::ALL).unwrap();
    starter.start(Role::Count, 0, &[copy]);
    let port = port_new().unwrap();
    let count = || {
        let start = number(page, 0);
        timer(port, 1, time().0 + 500_000_000).unwrap();
        receive(port, None).unwrap();
        number(page, 0) - start
    };
    let alone = count();
    starter.start(Role::KeepKernelBusy, 0, &[]);
    let together = count();
    line!("the loop counted {alone} alone, and {together} with the long calls");
    // One half is correct. Other work of the computer changes the numbers.
    assert!(together > alone / 5);
}

pub(crate) fn registers() {
    let starter = Starter::new();
    // Three programs change the registers at the same time, and take turns.
    for number in [100, 101, 102] {
        starter.start(Role::KeepRegisters, number, &[]);
    }
    let mut stopped = 0;
    // Three stops with one mark can join to one notice.
    while stopped < 3 {
        let (message, _) = receive(starter.stops, None).unwrap();
        let reason = Stopped::from_number(message.numbers[0]);
        assert_eq!(reason, Some(Stopped::Finished(0)));
        stopped += 1;
    }
}

/// Returns how many pages one program can get when it has no limit.
fn free_pages(starter: &Starter) -> u32 {
    take_memory(starter, starter.make(1 << 40, 1))
}

/// Starts a program that takes memory until an error comes.
fn take_memory(starter: &Starter, program: Index) -> u32 {
    program_start(program, Level::Program, Role::TakeMemory.start_number(0)).unwrap();
    let Stopped::Finished(pages) = starter.wait() else {
        panic!("the program must get an error and not stop");
    };
    access_drop(program).unwrap();
    pages
}

pub(crate) fn ten_thousand_starts() {
    let starter = Starter::new();
    let before = free_pages(&starter);
    line!("{before} pages are free");
    assert!(before > 50_000, "the program did not get all memory");
    let (start, _) = time();
    for number in 0..10_000 {
        // Each fourth program does not stop itself.
        let role = if number % 4 == 0 {
            Role::Fail
        } else {
            Role::Stop
        };
        let expected = if number % 4 == 0 {
            Stopped::Fault(Fault::Instruction(6))
        } else {
            Stopped::Finished(8)
        };
        // With this page, each second program gets other pages than the program
        // before it. Thus it fails when the processor still knows the old ones.
        let page = (number % 2 == 0).then(|| memory_new(PAGE_SIZE).unwrap());
        assert_eq!(starter.run(role, 8, &[]), expected);
        if let Some(page) = page {
            access_drop(page).unwrap();
        }
    }
    let (end, _) = time();
    line!("one start needs {} µs", (end - start) / 10_000_000);
    assert_eq!(free_pages(&starter), before, "the kernel lost memory");

    // The memory of the start image never belongs to a program, because the
    // kernel cannot write to it.
    let program = starter.make(1 << 40, 1);
    for (access, _) in info().files() {
        access_drop(access).unwrap();
    }
    access_drop(SCREEN).unwrap();
    assert_eq!(take_memory(&starter, program), before);
}
