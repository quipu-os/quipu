// SPDX-License-Identifier: GPL-3.0-or-later

//! Messages, notices and time.

use kernel_tests::{MARK, Role};
use program::messages::Stopped;
use program::messages::call::{CallError, Level, Message, NEVER, Rights};
use program::{
    access_copy, access_drop, connection_new, line, memory_new, notify, port_new, program_stop,
    receive, send, time, timer,
};

use crate::tools::Starter;

pub(crate) fn messages() {
    let starter = Starter::new();
    // The launcher is a service. Both levels must work with it.
    for level in [Level::Service, Level::Program] {
        let (program, connection) = starter.answerer(level);
        for number in 0..100 {
            let answer = send(connection, Message::new([number, 10, 20, u64::MAX])).unwrap();
            assert_eq!(answer, Message::new([number + 1, 11, 21, 0]));
        }
        // An access goes to the program and comes back.
        let memory = memory_new(4096).unwrap();
        let message = Message {
            numbers: [1; 4],
            access: Some(memory),
        };
        let answer = send(connection, message).unwrap();
        assert_eq!(answer.access, Some(memory), "it has the same free place");
        access_drop(memory).unwrap();
        assert_eq!(access_drop(memory), Err(CallError::NoAccess));

        // Two programs send messages to each other, and the launcher sleeps.
        let copy = access_copy(connection, Rights::ALL).unwrap();
        let reason = starter.run(Role::Send, 1000, &[copy]);
        assert_eq!(reason, Stopped::Finished(0));

        program_stop(program).unwrap();
        assert_eq!(starter.wait(), Stopped::ByOther);
        let answer = send(connection, Message::default());
        assert_eq!(answer, Err(CallError::OtherStopped));
    }
}

pub(crate) fn notices() {
    let port = port_new().unwrap();
    let first = connection_new(port, 1).unwrap();
    let second = connection_new(port, 2).unwrap();
    // Nobody receives now, and the calls come back.
    notify(first, 0b0001).unwrap();
    notify(second, 0b0010).unwrap();
    notify(first, 0b0100).unwrap();
    for (mark, number) in [(1, 0b0101), (2, 0b0010)] {
        let (message, received) = receive(port, None).unwrap();
        assert_eq!((message.numbers[0], received.mark), (number, mark));
        assert_eq!(received.answer, None, "a notice has no answer");
    }

    // A notice comes to a program that waits for messages, and it does not stop
    // the sender.
    let starter = Starter::new();
    let (_, connection) = starter.answerer(Level::Program);
    for _ in 0..100 {
        notify(connection, 1).unwrap();
        assert!(send(connection, Message::default()).is_ok());
    }
    access_drop(port).unwrap();
    assert_eq!(notify(first, 1), Err(CallError::OtherStopped));
}

pub(crate) fn mark() {
    let starter = Starter::new();
    let port = port_new().unwrap();
    let connection = connection_new(port, MARK).unwrap();
    starter.start(Role::FindMark, 0, &[connection]);
    let mut answer = None;
    // Two messages and one notice, also with the copy of the connection.
    for _ in 0..3 {
        let (_, received) = receive(port, answer).unwrap();
        assert_eq!(received.mark, MARK);
        answer = received.answer.map(|access| (access, Message::default()));
    }
    if let Some((access, _)) = answer {
        access_drop(access).unwrap();
    }
    assert_eq!(starter.wait(), Stopped::Finished(0));
}

pub(crate) fn time_and_timer() {
    let port = port_new().unwrap();
    let (start, utc) = time();
    line!("2 seconds start, UTC {utc}");
    timer(port, 1, start + 2_000_000_000).unwrap();
    timer(port, 2, start + 300_000_000).unwrap();
    timer(port, 3, start + 1_000_000_000).unwrap();
    timer(port, 3, NEVER).unwrap();
    timer(port, 4, 0).unwrap();
    for (mark, end) in [(4, 0), (2, 300_000_000), (1, 2_000_000_000)] {
        let (message, received) = receive(port, None).unwrap();
        assert_eq!((message.numbers[0], received.mark), (1, mark));
        let (now, same_utc) = time();
        assert!(now >= start + end, "the notice {mark} came too early");
        // The timer with the mark 1 was set first, and must not delay the others.
        assert!(now < start + end + 1_000_000_000, "{mark} came too late");
        assert_eq!(same_utc, utc);
    }
    line!("2 seconds end");
}

/// Measures the time for a message and its answer. The limit is high, because a
/// slow computer is not an error.
pub(crate) fn message_time() {
    let starter = Starter::new();
    let (_, connection) = starter.answerer(Level::Service);
    let count = 200_000;
    for name in ["message and answer", "kernel call"] {
        let (start, _) = time();
        for number in 0..count {
            if name == "kernel call" {
                let _ = time();
            } else {
                send(connection, Message::new([number, 0, 0, 0])).unwrap();
            }
        }
        let (end, _) = time();
        let time = (end - start) / count;
        line!("{name}: {time} ns");
        assert!(time < 100_000);
    }
}
