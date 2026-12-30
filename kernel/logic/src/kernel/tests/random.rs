// SPDX-License-Identifier: GPL-3.0-or-later

//! Random kernel calls. No number in a register can stop the kernel, make it
//! lose memory, or give a program more than it has.

use alloc::vec::Vec;

use ::messages::Stopped;
use ::messages::call::{Index, Level, Registers, Request};
use ::messages::start::{DEVICE_RIGHT, LOG_RIGHT, START_RIGHT};

use super::super::Next;
use super::super::resources::{Access, State};
use super::machine::{FILE, FREE, STOPS, Test};
use crate::memory::PROGRAMS;

/// Gives random numbers (xorshift64*). Each start gives the same ones, so an
/// error comes again in the next run.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 8
    }

    fn below(&mut self, end: u64) -> u64 {
        self.next() % end
    }

    /// Gives a value for a register. Most of them have a meaning.
    fn register(&mut self) -> u64 {
        match self.below(16) {
            0 => self.next(),
            1 => u64::MAX - self.below(2),
            2..=4 => FREE + self.below(64) * 4096,
            5..=7 => (1 + self.below(20)) * 4096,
            8 => 0,
            _ => self.below(14),
        }
    }

    /// Gives the index of an access that the program has, or any small number.
    fn access(&mut self, table: &[Access], kind: impl Fn(&Access) -> bool) -> u64 {
        let of_kind: Vec<usize> = (0..table.len())
            .filter(|index| kind(&table[*index]))
            .collect();
        match u64::try_from(of_kind.len()).unwrap() {
            0 => self.below(14),
            count => {
                let selected = usize::try_from(self.below(count)).unwrap();
                of_kind[selected].try_into().unwrap()
            }
        }
    }

    /// Gives a call. The access is often of the correct kind, but the other
    /// numbers can have no meaning.
    fn call(&mut self, table: &[Access]) -> Registers {
        let mut rax = 1 + self.below(20);
        if rax == 4 && self.below(10) != 0 {
            rax = 2;
        }
        let mut registers = Registers {
            rax,
            rdi: self.register(),
            rsi: self.register(),
            rdx: self.register(),
            r8: self.register(),
            r9: self.register(),
            r10: self.register(),
            r12: self.register(),
        };
        if self.below(8) == 0 {
            return registers;
        }
        let port = self.access(table, |access| matches!(access, Access::Port(_)));
        let connection = self.access(table, |access| matches!(access, Access::Connection(_)));
        let memory = self.access(table, |access| matches!(access, Access::Memory(..)));
        let program = self.access(table, |access| matches!(access, Access::Program(_)));
        let any = self.access(table, |access| *access != Access::Empty);
        registers.rdi = match rax {
            1 | 3 => connection,
            2 | 6 | 19 => port,
            11 => memory,
            13 => self.access(table, |access| *access == Access::StartRight),
            14..=16 => program,
            10 | 17 => self.access(table, |access| *access == Access::DeviceRight),
            20 => self.access(table, |access| *access == Access::LogRight),
            _ => any,
        };
        match rax {
            1 | 14 if self.below(2) == 0 => registers.r10 = any,
            1 => registers.r10 = 0,
            2 => {
                registers.r10 = if self.below(2) == 0 { any } else { 0 };
                registers.r12 = self.access(table, |access| matches!(access, Access::Answer(_)));
            }
            9 if self.below(2) == 0 => registers.rdi = 0,
            11 | 12 => {
                registers.rsi = FREE + self.below(4) * 4096;
                registers.rdx = 4096 * u64::from(rax == 12);
                registers.r8 = (1 + self.below(2)) * 4096;
                registers.r9 = [1, 3, 5][usize::try_from(self.below(3)).unwrap()];
            }
            13 => {
                registers.rsi = memory;
                registers.rdx = (30 + self.below(100)) * 4096;
                registers.r8 = port;
            }
            15 => registers.rsi = 1 + self.below(2),
            17 => registers.rsi = port,
            _ => {}
        }
        registers
    }
}

/// Checks that each resource has as many users as its number says, and that each
/// program that waits is where it must be.
fn check(test: &mut Test) {
    check_schedule(test);
    let resources = &test.kernel.resources;
    let accesses = resources.tables.iter().flatten().copied();
    let accesses: Vec<Access> = accesses.filter(|one| *one != Access::Empty).collect();
    let count = |access: Access| accesses.iter().filter(|other| **other == access).count();
    for key in resources.ports.keys() {
        if resources.ports.get(key).is_some() {
            assert_eq!(count(Access::Port(key)), 1, "a port has one owner");
        }
    }
    for key in resources.blocks.keys() {
        if let Some(block) = resources.blocks.get(key) {
            let same =
                |access: &&Access| matches!(access, Access::Memory(other, _) if *other == key);
            let users = accesses.iter().filter(same).count();
            assert_eq!(users, usize::try_from(block.users).unwrap());
        }
    }
    let programs = || resources.programs.iter().flatten();
    for key in resources.marks.keys() {
        if let Some(mark) = resources.marks.get(key) {
            let stops = programs().filter(|program| program.stop_mark == Some(key));
            let interrupts = resources.interrupts.iter();
            let interrupts = interrupts.filter(|interrupt| **interrupt == Some(key));
            let users = count(Access::Connection(key)) + stops.count() + interrupts.count();
            assert_eq!(users, usize::try_from(mark.users).unwrap());
        }
    }
    for program in programs() {
        let answers = count(Access::Answer(program.id));
        let expected = usize::from(program.state == State::WaitsForAnswer);
        assert_eq!(answers, expected, "each sender gets one answer");
        if let State::Receives(port) = program.state {
            let port = resources.ports.get(port).unwrap();
            assert_eq!(port.receiver, Some(program.id));
            assert!(port.senders.first.is_none() && port.notices.first.is_none());
        }
    }
}

/// Checks that each program that is ready is in the queue of its level.
fn check_schedule(test: &mut Test) {
    for level in [Level::Service, Level::Program] {
        let mut queue = test.kernel.schedule.ready(level).to_vec();
        queue.sort_unstable();
        let programs = test.kernel.resources.programs.iter().flatten();
        let ready =
            programs.filter(|program| program.state == State::Ready && program.level == level);
        let ready: Vec<usize> = ready.map(|program| program.id.slot()).collect();
        assert_eq!(queue, ready);
    }
}

/// Makes the launcher ready. It waits at its port for an interrupt.
fn wake_launcher(test: &mut Test) {
    test.kernel.interrupt(0);
    assert!(test.received(test.launcher).is_some());
}

/// Starts a program with some accesses. Its number selects them.
fn start_program(test: &mut Test, random: &mut Random, shared: Index) {
    let launcher = test.launcher;
    let mut accesses = Vec::new();
    for right in [START_RIGHT, DEVICE_RIGHT, LOG_RIGHT, FILE, shared, shared] {
        if random.below(3) != 0 {
            accesses.push(test.copy(launcher, right));
        }
    }
    // A port with a connection to it.
    let port = test.port(launcher);
    accesses.push(test.connection(launcher, port, 1));
    accesses.push(port);
    let level = if random.below(4) == 0 {
        Level::Service
    } else {
        Level::Program
    };
    let (_, access) = test.start_at(level, STOPS, &accesses);
    if random.below(2) == 0 {
        test.call(launcher, Request::AccessDrop { access }).unwrap();
    }
}

#[test]
fn random_calls_never_break_the_kernel() {
    let mut good = [0; 21];
    for seed in 1..=60 {
        let mut random = Random(0x9e37_79b9_7f4a_7c15 ^ seed);
        let mut test = Test::new();
        let launcher = test.launcher;
        assert_eq!(test.port(launcher), STOPS);
        let shared_port = test.port(launcher);
        let shared = test.connection(launcher, shared_port, 99);
        let interrupt = Request::InterruptNew {
            device: DEVICE_RIGHT,
            port: STOPS,
            mark: 0,
        };
        test.call(launcher, interrupt).unwrap();
        let before = test.free();
        let own_accesses = shared.number();
        // The first program gets the port that all others can use.
        test.start_at(Level::Program, STOPS, &[shared_port]);
        test.receive(launcher, STOPS);
        // Memory for a device never becomes free memory.
        let mut for_devices = 0;
        for _ in 0..1000 {
            if random.below(20) == 0 {
                let number = random.below(33);
                test.kernel.interrupt(usize::try_from(number).unwrap());
            }
            let programs = test.kernel.resources.programs.iter().flatten().count();
            let (program, mut context) = match test.kernel.next(test.now) {
                Next::Run(run) if programs > 4 || run.program == launcher => {
                    (run.program, run.context)
                }
                _ if programs == PROGRAMS => {
                    let first = test.kernel.resources.programs.iter().flatten().nth(1);
                    let id = first.unwrap().id;
                    test.kernel.stop(id, Some(Stopped::ByOther));
                    continue;
                }
                _ => {
                    wake_launcher(&mut test);
                    start_program(&mut test, &mut random, shared);
                    test.receive(launcher, STOPS);
                    continue;
                }
            };
            if program == launcher {
                test.receive(launcher, STOPS);
                continue;
            }
            let call = random.call(&test.kernel.resources.tables[program.slot()]);
            context.set_call(call);
            test.now += random.below(2_000_000);
            test.kernel.pause(context, test.now);
            test.kernel.call();
            check(&mut test);
            let is_good = match test.kernel.resources.program(program) {
                Some(program) => program.state != State::Ready || program.context.general.rax == 0,
                None => true,
            };
            good[usize::try_from(call.rax).unwrap()] += u32::from(is_good);
            if is_good && call.rax == 9 && call.rdi != 0 {
                for_devices += call.rsi / 4096;
            }
        }
        for slot in 1..PROGRAMS {
            if let Some(program) = &test.kernel.resources.programs[slot] {
                let id = program.id;
                test.kernel.stop(id, Some(Stopped::ByOther));
                check(&mut test);
            }
        }
        while test.received(launcher).is_some() {
            test.receive(launcher, STOPS);
        }
        wake_launcher(&mut test);
        for number in own_accesses + 1..=255 {
            let access = Index::new(number).unwrap();
            let _ = test.call(launcher, Request::AccessDrop { access });
        }
        // The shared port went away with the first program.
        let [pages, ports, marks, blocks] = before;
        let expected = [pages - for_devices, ports - 1, marks, blocks];
        assert_eq!(test.free(), expected, "seed {seed}");
    }
    // Otherwise the numbers are not good enough for this test.
    assert!(good[1..].iter().all(|count| *count > 50), "{good:?}");
}
