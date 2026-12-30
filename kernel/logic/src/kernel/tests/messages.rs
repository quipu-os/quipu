// SPDX-License-Identifier: GPL-3.0-or-later

use ::messages::call::{
    CallError, Index, LARGEST_LOG, Level, Message, NEVER, Output, Received, Registers, Request,
    Rights, Use,
};
use ::messages::start::{DEVICE_RIGHT, LOG_RIGHT, START_RIGHT};

use super::machine::{DATA, FILE, START_UTC, STOPS, TURN, Test, lines};
use crate::memory::ProgramId;

const FIRST: Index = Index::FIRST;

fn index(number: u8) -> Index {
    Index::new(number).unwrap()
}

const fn notice(mark: u64, number: u64) -> Output {
    Output {
        message: Message::new([number, 0, 0, 0]),
        received: Some(Received { mark, answer: None }),
    }
}

/// Answers the message with the access 2, and waits for the next one.
fn answer(test: &mut Test, program: ProgramId, message: Message) {
    test.start_call(
        program,
        Request::Receive {
            port: FIRST,
            answer: Some((index(2), message)),
        },
    );
}

#[test]
fn message_and_answer_have_four_numbers_and_the_mark() {
    for receiver_is_first in [true, false] {
        let mut test = Test::new();
        let (receiver, sender) = test.two_programs();
        let message = Message::new([1, 2, 3, u64::MAX]);
        if receiver_is_first {
            test.receive(receiver, FIRST);
            assert_eq!(test.received(receiver), None);
        }
        let connection = FIRST;
        test.start_call(
            sender,
            Request::Send {
                connection,
                message,
            },
        );
        if !receiver_is_first {
            test.receive(receiver, FIRST);
        }
        assert_eq!(test.result(sender), None, "the sender waits for the answer");
        let received = Some(Received {
            mark: 5,
            answer: Some(index(2)),
        });
        let output = Output { message, received };
        assert_eq!(test.received(receiver), Some(Ok(output)));

        let message = Message::new([9, 8, 7, 6]);
        answer(&mut test, receiver, message);
        assert_eq!(test.result(sender), Some(Ok(message.into())));
        assert_eq!(test.received(receiver), None, "it waits again");
    }
}

#[test]
fn call_changes_only_the_registers_for_its_result() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let before = Registers {
        rax: 18,
        rdi: 1,
        rsi: 2,
        rdx: 3,
        r8: 4,
        r9: 5,
        r10: 6,
        r12: 7,
    };
    test.now = 1000;
    test.call_with(launcher, before);
    let after = Registers {
        rax: 0,
        rdi: 1,
        rsi: 1001,
        rdx: START_UTC,
        r8: 0,
        r9: 0,
        r10: 0,
        r12: 7,
    };
    assert_eq!(test.context(launcher).unwrap().call(), after);

    test.call_with(launcher, Registers { rax: 21, ..before });
    let error = Registers { rax: 3, ..before };
    assert_eq!(test.context(launcher).unwrap().call(), error);
}

#[test]
fn senders_get_their_turn_in_the_order_of_the_queue() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let stops = test.port(launcher);
    let senders = [10, 20, 30, 40].map(|mark| {
        let connection = test.connection(launcher, port, mark);
        test.start_at(Level::Service, stops, &[connection])
    });
    for (sender, _) in senders {
        test.send(sender, FIRST, 0);
    }
    // One of them stops in the middle, and one at the end.
    for number in [1, 3] {
        let program = senders[number].1;
        test.call(launcher, Request::ProgramStop { program })
            .unwrap();
    }
    let connection = test.connection(launcher, port, 50);
    let (last, _) = test.start_at(Level::Service, stops, &[connection]);
    test.send(last, FIRST, 0);
    for mark in [10, 30, 50] {
        test.receive(launcher, port);
        let output = test.received(launcher).unwrap().unwrap();
        assert_eq!(output.received.unwrap().mark, mark);
    }
    test.receive(launcher, port);
    assert_eq!(test.received(launcher), None);
}

#[test]
fn notice_does_not_wait_and_notices_with_one_mark_join() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let first = test.connection(launcher, port, 1);
    let second = test.connection(launcher, port, 2);
    for (connection, number) in [(first, 0b001), (second, 0), (first, 0b100)] {
        let notify = Request::Notify { connection, number };
        assert_eq!(test.call(launcher, notify), Ok(Message::default()));
    }
    test.receive(launcher, port);
    assert_eq!(test.received(launcher), Some(Ok(notice(1, 0b101))));
    test.receive(launcher, port);
    assert_eq!(test.received(launcher), Some(Ok(notice(2, 0))));
    test.receive(launcher, port);
    assert_eq!(test.received(launcher), None);
}

#[test]
fn notice_comes_before_messages_and_wakes_the_receiver() {
    let mut test = Test::new();
    let (receiver, sender) = test.two_programs();
    let copy = test.copy(sender, FIRST);
    test.receive(receiver, FIRST);
    let notify = Request::Notify {
        connection: copy,
        number: 3,
    };
    test.call(sender, notify).unwrap();
    assert_eq!(test.received(receiver), Some(Ok(notice(5, 3))));

    test.call(sender, notify).unwrap();
    test.send(sender, FIRST, 0);
    test.receive(receiver, FIRST);
    assert_eq!(test.received(receiver), Some(Ok(notice(5, 3))));
    test.receive(receiver, FIRST);
    let output = test.received(receiver).unwrap().unwrap();
    assert!(output.received.unwrap().answer.is_some());
}

#[test]
fn message_and_answer_move_an_access() {
    let mut test = Test::new();
    let (receiver, sender) = test.two_programs();
    let memory = test.memory(sender, 4096);
    test.receive(receiver, FIRST);
    let message = Message {
        numbers: [1; 4],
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
    assert_eq!(output.message.access, Some(index(2)));
    assert_eq!(output.received.unwrap().answer, Some(index(3)));

    let answer = Message {
        numbers: [2; 4],
        access: Some(index(2)),
    };
    test.start_call(
        receiver,
        Request::Receive {
            port: FIRST,
            answer: Some((index(3), answer)),
        },
    );
    let output = test.result(sender).unwrap().unwrap();
    assert_eq!(output.message.access, Some(memory), "the first free place");
    test.send(sender, FIRST, 0);
    let output = test.received(receiver).unwrap().unwrap();
    // The places 2 and 3 are free again.
    assert_eq!(output.received.unwrap().answer, Some(index(2)));
}

/// Returns the calls that need `access`. `other` is an access of a different
/// place.
fn calls_with(access: Index, other: Index) -> [Request; 16] {
    let (size, offset, address, mark, number) = (4096, 0, DATA, 0, 0);
    let message = Message::default();
    let bad = Message {
        access: Some(access),
        ..message
    };
    [
        Request::Notify {
            connection: access,
            number,
        },
        Request::Send {
            connection: access,
            message,
        },
        Request::Send {
            connection: other,
            message: bad,
        },
        Request::Receive {
            port: access,
            answer: None,
        },
        Request::Receive {
            port: other,
            answer: Some((access, message)),
        },
        Request::ConnectionNew { port: access, mark },
        Request::MemoryNew {
            device: Some(access),
            size,
        },
        Request::MemoryDevice {
            device: access,
            address: 0,
            size: 0,
        },
        Request::MemoryMap {
            memory: access,
            address,
            offset,
            size,
            usage: Use::Read,
        },
        Request::ProgramNew {
            right: access,
            file: access,
            limit: size,
            port: access,
            mark,
        },
        Request::ProgramGive {
            program: access,
            access,
        },
        Request::ProgramStart {
            program: access,
            level: Level::Program,
            number,
        },
        Request::ProgramStop { program: access },
        Request::InterruptNew {
            device: access,
            port: access,
            mark,
        },
        Request::Timer {
            port: access,
            mark,
            time: 0,
        },
        Request::Log {
            right: access,
            address,
            size: 1,
        },
    ]
}

#[test]
fn call_without_the_correct_access_gets_a_refusal() {
    let mut test = Test::new();
    let (receiver, sender) = test.two_programs();
    // The first program has a port, and the second one a connection. Place 9 is
    // empty in both.
    for (program, access) in [(receiver, index(9)), (sender, index(9))] {
        for request in calls_with(access, FIRST) {
            let result = test.call(program, request);
            assert_eq!(result, Err(CallError::NoAccess), "{request:?}");
        }
        for request in [
            Request::AccessDrop { access },
            Request::AccessCopy {
                access,
                rights: Rights::ALL,
            },
        ] {
            let result = test.call(program, request);
            assert_eq!(result, Err(CallError::NoAccess), "{request:?}");
        }
    }
    // The access exists, but it is of a different kind. Request 5 on is not for
    // a connection, and 3 to 5 and the timer are for a port.
    let port_calls = [3, 4, 5, 14];
    for (number, request) in calls_with(FIRST, index(9)).into_iter().enumerate() {
        if number > 2 {
            let result = test.call(sender, request);
            assert_eq!(result, Err(CallError::NoAccess), "{request:?}");
        }
        if !port_calls.contains(&number) {
            let result = test.call(receiver, request);
            assert_eq!(result, Err(CallError::NoAccess), "{request:?}");
        }
    }
}

#[test]
fn each_right_is_only_for_its_own_calls() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    for right in [START_RIGHT, LOG_RIGHT] {
        let size = 4096;
        let device = Some(right);
        let result = test.call(launcher, Request::MemoryNew { device, size });
        assert_eq!(result, Err(CallError::NoAccess));
        let device = right;
        let mark = 0;
        let result = test.call(launcher, Request::InterruptNew { device, port, mark });
        assert_eq!(result, Err(CallError::NoAccess));
        let address = 0xc000_0000;
        let request = Request::MemoryDevice {
            device,
            address,
            size,
        };
        assert_eq!(test.call(launcher, request), Err(CallError::NoAccess));
    }
    for right in [START_RIGHT, DEVICE_RIGHT] {
        let address = DATA;
        let size = 1;
        let request = Request::Log {
            right,
            address,
            size,
        };
        assert_eq!(test.call(launcher, request), Err(CallError::NoAccess));
    }
    for right in [DEVICE_RIGHT, LOG_RIGHT] {
        let request = Request::ProgramNew {
            right,
            file: FILE,
            limit: 1 << 20,
            port,
            mark: 0,
        };
        assert_eq!(test.call(launcher, request), Err(CallError::NoAccess));
    }
}

#[test]
fn copy_has_fewer_rights_but_never_more() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let memory = test.memory(launcher, 4096);
    let mut copy = |access, rights| test.call(launcher, Request::AccessCopy { access, rights });
    let read = copy(memory, Rights::READ).unwrap().access.unwrap();
    let copy_of_copy = copy(read, Rights::ALL).unwrap().access.unwrap();
    let nothing = Rights::READ_RUN.and(Rights::READ_WRITE);
    assert!(copy(memory, nothing).is_ok(), "read is in both");
    // The bit 1 is the right to write. No page permits write without read.
    let mut write_only = Request::AccessCopy {
        access: memory,
        rights: Rights::ALL,
    }
    .registers();
    write_only.rsi = 0b10;
    test.call_with(launcher, write_only);
    let result = test.result(launcher).unwrap();
    assert_eq!(result, Err(CallError::BadArgument));
    for memory in [read, copy_of_copy] {
        let map = |usage| Request::MemoryMap {
            memory,
            address: 0x1000_0000 + u64::from(memory.number()) * 4096,
            offset: 0,
            size: 4096,
            usage,
        };
        let result = test.call(launcher, map(Use::ReadWrite));
        assert_eq!(result, Err(CallError::NoAccess));
        let result = test.call(launcher, map(Use::ReadRun));
        assert_eq!(result, Err(CallError::NoAccess));
        assert_eq!(test.call(launcher, map(Use::Read)), Ok(Message::default()));
    }
}

#[test]
fn port_answer_and_program_have_no_copy() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let program = test.new_program(port, 0).unwrap();
    for access in [port, program] {
        let rights = Rights::ALL;
        let result = test.call(launcher, Request::AccessCopy { access, rights });
        assert_eq!(result, Err(CallError::NoAccess));
    }

    let mut test = Test::new();
    let (receiver, sender) = test.two_programs();
    test.send(sender, FIRST, 0);
    test.receive(receiver, FIRST);
    let request = Request::AccessCopy {
        access: index(2),
        rights: Rights::ALL,
    };
    assert_eq!(test.call(receiver, request), Err(CallError::NoAccess));
}

#[test]
fn sender_gets_an_error_when_the_other_side_goes_away() {
    // The port goes away before or after the receiver took the message, or the
    // receiver releases only the access to answer.
    for (takes_message, released) in [(false, 1), (true, 1), (true, 2)] {
        let mut test = Test::new();
        let (receiver, sender) = test.two_programs();
        test.send(sender, FIRST, 0);
        if takes_message {
            test.receive(receiver, FIRST);
        }
        assert_eq!(test.result(sender), None);
        let access = index(released);
        test.call(receiver, Request::AccessDrop { access }).unwrap();
        if (takes_message, released) == (true, 1) {
            assert_eq!(test.result(sender), None, "an answer is still possible");
            test.start_call(receiver, Request::Stop { result: 0 });
            test.receive(test.launcher, STOPS);
        }
        assert_eq!(test.result(sender), Some(Err(CallError::OtherStopped)));

        if released == 1 {
            let connection = FIRST;
            let message = Message::default();
            let send = Request::Send {
                connection,
                message,
            };
            assert_eq!(test.call(sender, send), Err(CallError::OtherStopped));
            let number = 1;
            let notify = Request::Notify { connection, number };
            assert_eq!(test.call(sender, notify), Err(CallError::OtherStopped));
        }
    }
}

#[test]
fn answer_to_a_stopped_program_goes_away() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let stops = test.port(launcher);
    let port = test.port(launcher);
    let connection = test.connection(launcher, port, 5);
    let (sender, program) = test.start_at(Level::Service, stops, &[connection]);
    test.send(sender, FIRST, 0);
    test.receive(launcher, port);
    let output = test.received(launcher).unwrap().unwrap();
    let access = output.received.unwrap().answer.unwrap();
    test.call(launcher, Request::ProgramStop { program })
        .unwrap();
    // A new program can now have the same place. It must not get the answer.
    let connection = test.connection(launcher, port, 6);
    let (other, _) = test.start_at(Level::Service, stops, &[connection]);
    test.send(other, FIRST, 0);

    let before = test.free();
    let memory = test.memory(launcher, 4096);
    let message = Message {
        numbers: [1; 4],
        access: Some(memory),
    };
    test.start_call(
        launcher,
        Request::Receive {
            port,
            answer: Some((access, message)),
        },
    );
    let output = test.received(launcher).unwrap().unwrap();
    assert_eq!(output.received.unwrap().mark, 6);
    assert_eq!(test.result(other), None);
    assert_eq!(test.free(), before, "the memory went away with the answer");
}

#[test]
fn receive_needs_two_free_places_and_changes_nothing_on_an_error() {
    let mut test = Test::new();
    let (receiver, sender) = test.two_programs();
    let connection = test.connection(receiver, FIRST, 0);
    // Places 1 and 2 are in use. This uses all places from 3 to 254.
    for _ in 3..=254 {
        test.copy(receiver, connection);
    }
    let receive = Request::Receive {
        port: FIRST,
        answer: None,
    };
    assert_eq!(test.call(receiver, receive), Err(CallError::TableFull));
    let access = index(3);
    test.call(receiver, Request::AccessDrop { access }).unwrap();
    test.send(sender, FIRST, 0);
    test.receive(receiver, FIRST);
    let output = test.received(receiver).unwrap().unwrap();
    assert_eq!(output.received.unwrap().answer, Some(access));

    // The answer leaves one place, and place 255 is free too.
    test.start_call(
        receiver,
        Request::Receive {
            port: FIRST,
            answer: Some((access, Message::default())),
        },
    );
    assert!(test.result(sender).unwrap().is_ok());

    // With a full table, the answer does not go away.
    test.send(sender, FIRST, 0);
    assert!(test.received(receiver).unwrap().is_ok());
    let last = test.copy(receiver, connection);
    assert_eq!(last, index(255));
    let copy = Request::AccessCopy {
        access: connection,
        rights: Rights::ALL,
    };
    assert_eq!(test.call(receiver, copy), Err(CallError::TableFull));
    let receive = Request::Receive {
        port: FIRST,
        answer: Some((access, Message::default())),
    };
    assert_eq!(test.call(receiver, receive), Err(CallError::TableFull));
    assert_eq!(test.result(sender), None);
    // It works when the answer gives an access, because this leaves the second
    // place.
    let message = Message {
        numbers: [0; 4],
        access: Some(last),
    };
    test.start_call(
        receiver,
        Request::Receive {
            port: FIRST,
            answer: Some((access, message)),
        },
    );
    assert!(test.result(sender).unwrap().is_ok());
}

#[test]
fn send_needs_a_free_place_for_the_answer() {
    let mut test = Test::new();
    let (_, sender) = test.two_programs();
    for _ in 2..=255 {
        test.copy(sender, FIRST);
    }
    let send = |message| Request::Send {
        connection: FIRST,
        message,
    };
    let result = test.call(sender, send(Message::default()));
    assert_eq!(result, Err(CallError::TableFull));
    let access = Some(index(255));
    let numbers = [0; 4];
    test.start_call(sender, send(Message { numbers, access }));
    assert_eq!(test.result(sender), None, "the message is in the queue");
}

#[test]
fn port_with_a_receiver_cannot_go_away_in_its_own_answer() {
    let mut test = Test::new();
    let (receiver, sender) = test.two_programs();
    test.send(sender, FIRST, 0);
    test.receive(receiver, FIRST);
    for given in [FIRST, index(2)] {
        let message = Message {
            numbers: [0; 4],
            access: Some(given),
        };
        let receive = Request::Receive {
            port: FIRST,
            answer: Some((index(2), message)),
        };
        assert_eq!(test.call(receiver, receive), Err(CallError::NoAccess));
    }
}

#[test]
fn timer_sends_a_notice_at_its_time() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let start = test.now;
    for (mark, time) in [(1, 9000), (2, 3000), (3, 5000), (1, 7000), (3, NEVER)] {
        let time = if time == NEVER { NEVER } else { start + time };
        let timer = Request::Timer { port, mark, time };
        assert_eq!(test.call(launcher, timer), Ok(Message::default()));
    }
    test.receive(launcher, port);
    let mut times = [0; 3];
    for time in &mut times {
        let super::super::Next::Wait(next) = test.kernel.next(test.now) else {
            panic!("no program is ready");
        };
        *time = next.wrapping_sub(start);
        if next == NEVER {
            break;
        }
        test.now = next - 1;
        assert_eq!(test.received(launcher), None, "it is not the time yet");
        test.now = next;
        let output = test.received(launcher).unwrap().unwrap();
        assert_eq!(output.message.numbers, [1, 0, 0, 0]);
        test.receive(launcher, port);
    }
    assert_eq!(times, [3000, 7000, NEVER.wrapping_sub(start)]);
}

#[test]
fn interrupt_sends_a_notice_until_its_port_goes_away() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let device = DEVICE_RIGHT;
    let new = |mark| Request::InterruptNew { device, port, mark };
    for number in 0..32 {
        let message = test.call(launcher, new(number)).unwrap();
        assert_eq!(message.numbers, [0xfee0_0000, 33 + number, 0, 0]);
    }
    assert_eq!(test.call(launcher, new(0)), Err(CallError::NoMemory));
    test.kernel.interrupt(31);
    test.kernel.interrupt(4);
    test.kernel.interrupt(31);
    test.receive(launcher, port);
    assert_eq!(test.received(launcher), Some(Ok(notice(31, 1))));
    test.receive(launcher, port);
    assert_eq!(test.received(launcher), Some(Ok(notice(4, 1))));

    let access = port;
    test.call(launcher, Request::AccessDrop { access }).unwrap();
    test.kernel.interrupt(4);
    let port = test.port(launcher);
    let mark = 9;
    let new = Request::InterruptNew { device, port, mark };
    assert_eq!(test.call(launcher, new).unwrap().numbers[1], 33);
    test.kernel.interrupt(4);
    test.receive(launcher, port);
    assert_eq!(test.received(launcher), None);
    test.kernel.interrupt(0);
    assert_eq!(test.received(launcher), Some(Ok(notice(9, 1))));
}

#[test]
fn log_writes_only_text_that_the_program_can_read() {
    let mut test = Test::new();
    let launcher = test.launcher;
    test.log(launcher, "good \u{1f600}").unwrap();
    assert_eq!(lines(&test), ["1: good \u{1f600}"]);

    let log = |address, size| Request::Log {
        right: LOG_RIGHT,
        address,
        size,
    };
    test.page(launcher, DATA)[511] = u64::from_le_bytes(*b"two page");
    test.page(launcher, DATA + 4096)[0] = u64::from_le_bytes(*b"s\0\0\0\0\0\0\0");
    test.call(launcher, log(DATA + 4088, 9)).unwrap();
    assert_eq!(lines(&test)[1], "1: two pages");

    test.page(launcher, DATA)[0] = u64::MAX;
    for (address, size) in [
        (DATA, 1),
        (DATA + 2 * 4096 - 1, 2),
        (0, 1),
        (0xffff_8000_0000_0000, 1),
        (u64::MAX, 2),
        (DATA, u64::MAX),
    ] {
        let result = test.call(launcher, log(address, size));
        assert_eq!(result, Err(CallError::BadArgument), "{address:#x} {size}");
    }
    assert_eq!(lines(&test).len(), 2);

    let text = u64::from_le_bytes(*b"textText");
    test.page(launcher, DATA).fill(text);
    test.call(launcher, log(DATA, LARGEST_LOG)).unwrap();
    let result = test.call(launcher, log(DATA, LARGEST_LOG + 1));
    assert_eq!(result, Err(CallError::BadArgument));
    assert_eq!(lines(&test).len(), 3);
}

#[test]
fn program_can_make_only_its_part_of_the_resources() {
    let mut test = Test::new();
    let (receiver, sender) = test.two_programs();
    let first = test.port(receiver);
    for _ in 1..32 {
        test.port(receiver);
    }
    let result = test.call(receiver, Request::PortNew);
    assert_eq!(result, Err(CallError::NoMemory));
    test.port(sender);

    // It does not get more when it releases the access but the mark is still in
    // use.
    let port = first;
    let connection = |mark| Request::ConnectionNew { port, mark };
    for mark in 0..128 {
        test.access(receiver, connection(mark));
    }
    let result = test.call(receiver, connection(128));
    assert_eq!(result, Err(CallError::NoMemory));
    let access = test.access(receiver, connection(127));
    let access_drop = Request::AccessDrop { access };
    test.call(receiver, access_drop).unwrap();
    let result = test.call(receiver, connection(128));
    assert_eq!(result, Err(CallError::NoMemory));
    let access = first;
    test.call(receiver, Request::AccessDrop { access }).unwrap();
    test.port(receiver);

    let new = Request::MemoryNew {
        device: None,
        size: 4096,
    };
    for _ in 0..128 {
        test.access(sender, new);
    }
    let before = test.free();
    assert_eq!(test.call(sender, new), Err(CallError::NoMemory));
    assert_eq!(test.free(), before);
    test.access(receiver, new);
}

#[test]
fn message_does_not_wait_for_the_turns_of_other_programs() {
    let mut test = Test::new();
    let launcher = test.launcher;
    assert_eq!(test.port(launcher), STOPS);
    let port = test.port(launcher);
    let connection = test.connection(launcher, port, 5);
    let receiver = test.start(STOPS, &[port]);
    let sender = test.start(STOPS, &[connection]);
    // This one is ready all the time, and never gets a turn here.
    test.start(STOPS, &[]);
    test.receive(launcher, STOPS);

    // The receiver waits exactly at the end of its turn. Thus it has a full new
    // turn, and would go to the end of the queue without the message.
    let mut context = test.context(receiver).unwrap();
    let request = Request::Receive {
        port: FIRST,
        answer: None,
    };
    context.set_call(request.registers());
    test.now += TURN;
    test.kernel.pause(context, test.now);
    test.kernel.call();

    test.send(sender, FIRST, 0);
    assert_eq!(test.next(), Some(receiver));
    answer(&mut test, receiver, Message::default());
    assert_eq!(test.next(), Some(sender));
}

#[test]
fn work_of_the_kernel_takes_time_from_the_turn_of_the_program() {
    let mut test = Test::new();
    let (caller, other) = test.two_programs();
    let mut calls = 0;
    let mut order = alloc::vec::Vec::new();
    while order.len() < 4 {
        let super::super::Next::Run(turn) = test.kernel.next(test.now) else {
            panic!("two programs are ready");
        };
        if order.last() != Some(&turn.program) {
            order.push(turn.program);
        }
        let mut context = turn.context;
        if turn.program == caller {
            // The program does almost nothing itself, but the kernel needs one
            // third of a turn for each call.
            context.set_call(Request::Time.registers());
            test.now += 1;
            test.kernel.pause(context, test.now);
            test.kernel.call();
            test.now += TURN / 3;
            calls += 1;
        } else {
            test.now = turn.until;
            test.kernel.pause(context, test.now);
        }
    }
    assert_eq!(order, [caller, other, caller, other]);
    assert_eq!(calls, 6);
}

#[test]
fn two_programs_that_wait_at_the_end_of_their_turns_do_not_stop_the_others() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let own = test.port(launcher);
    let port = test.port(launcher);
    let connection = test.connection(launcher, port, 1);
    let (victim, _) = test.start_at(Level::Program, own, &[]);
    let (receiver, _) = test.start_at(Level::Program, own, &[port]);
    let (sender, _) = test.start_at(Level::Program, own, &[connection]);
    test.start_call(
        launcher,
        Request::Receive {
            port: own,
            answer: None,
        },
    );
    let message = Message {
        numbers: [0; 4],
        access: None,
    };
    let mut answer = None;
    let mut end_of_victim = test.now;
    let mut turns_of_victim = 0;
    for _ in 0..100 {
        let super::super::Next::Run(turn) = test.kernel.next(test.now) else {
            panic!("the victim is always ready");
        };
        let mut context = turn.context;
        if turn.program == victim {
            let pause = test.now - end_of_victim;
            assert!(pause <= 2 * TURN + 1000, "{pause} ns without the victim");
            test.now = turn.until;
            end_of_victim = test.now;
            turns_of_victim += 1;
            test.kernel.pause(context, test.now);
            continue;
        }
        let request = if turn.program == sender {
            Request::Send {
                connection: FIRST,
                message,
            }
        } else {
            assert_eq!(turn.program, receiver);
            // The first message comes while the receiver does not wait yet.
            let request = Request::Receive {
                port: FIRST,
                answer: answer.map(|access| (access, message)),
            };
            answer = Some(index(2));
            request
        };
        // The turn ends while the kernel works on the call.
        test.now = turn.until - 100;
        context.set_call(request.registers());
        test.kernel.pause(context, test.now);
        test.kernel.call();
        test.now += 200;
    }
    assert!(turns_of_victim >= 33, "{turns_of_victim} turns");
}

#[test]
fn timer_of_a_stopped_program_goes_away() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let stops = test.port(launcher);
    let port = test.port(launcher);
    let connection = test.connection(launcher, port, 5);
    // A timer of a different program stays.
    let own = Request::Timer {
        port,
        mark: 6,
        time: 1 << 40,
    };
    test.call(launcher, own).unwrap();
    let before = test.free();
    for _ in 0..40 {
        let given = test.copy(launcher, connection);
        let (program, access) = test.start_at(Level::Service, stops, &[given]);
        let port_of_program = test.port(program);
        for mark in 0..127 {
            let port = port_of_program;
            let time = u64::MAX - 1;
            test.call(program, Request::Timer { port, mark, time })
                .unwrap();
        }
        let message = Message {
            numbers: [0; 4],
            access: Some(port_of_program),
        };
        let connection = FIRST;
        test.start_call(
            program,
            Request::Send {
                connection,
                message,
            },
        );
        test.receive(launcher, port);
        let output = test.received(launcher).unwrap().unwrap();
        let answer = output.received.unwrap().answer.unwrap();
        test.kernel.stop(program, None);
        for access in [answer, access] {
            test.call(launcher, Request::AccessDrop { access }).unwrap();
        }
    }
    let [_, ports, marks, _] = test.free();
    assert_eq!(ports, before[1] + 40);
    assert_eq!(marks, before[2]);
    test.receive(launcher, port);
    test.now = 1 << 40;
    test.kernel.next(test.now);
    let output = test.received(launcher).unwrap().unwrap();
    assert_eq!(output.received.unwrap().mark, 6);
}

#[test]
fn endless_loop_does_not_stop_the_others_and_a_service_runs_first() {
    let mut test = Test::new();
    let launcher = test.launcher;
    let port = test.port(launcher);
    let looping = test.start(port, &[]);
    let other = test.start(port, &[]);
    let mark = 1;
    let time = test.now + 3 * TURN + TURN / 2;
    let timer = Request::Timer { port, mark, time };
    test.call(launcher, timer).unwrap();
    test.receive(launcher, port);

    let mut order = alloc::vec::Vec::new();
    for _ in 0..5 {
        let super::super::Next::Run(run) = test.kernel.next(test.now) else {
            panic!("two programs are ready");
        };
        let (program, context) = (run.program, run.context);
        order.push(program);
        if program == launcher {
            break;
        }
        assert!(run.until <= test.now + TURN, "the kernel gets control back");
        test.now = run.until;
        test.kernel.pause(context, test.now);
    }
    assert_eq!(order, [looping, other, looping, other, launcher]);
    assert_eq!(test.now, time, "the timer stops the turn of a program");
}
