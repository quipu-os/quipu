// SPDX-License-Identifier: GPL-3.0-or-later

//! Which program runs next.
//!
//! There are two levels. A service that is ready always runs before a program.
//! In one level, the first program of the queue runs. After its turn, it goes to
//! the end and gets a new turn.
//!
//! A program that waits keeps the rest of its turn. When it is ready again, it
//! goes to the start of the queue. Thus a program with many short messages does
//! not wait each time for the full turns of the others, but it also gets not
//! more time than they get.

use messages::call::Level;

use crate::memory::PROGRAMS;

/// The length of a turn in nanoseconds: 5 ms.
pub(crate) const TURN: u64 = 5_000_000;

#[derive(Debug)]
struct Queue {
    /// The places in the list of programs. The first `count` of them are ready.
    slots: [usize; PROGRAMS],
    count: usize,
}

impl Queue {
    const fn new() -> Self {
        Self {
            slots: [0; PROGRAMS],
            count: 0,
        }
    }

    fn ready(&mut self) -> &mut [usize] {
        self.slots.get_mut(..self.count).unwrap_or_default()
    }
}

/// The queues of the programs that are ready.
#[derive(Debug)]
pub(crate) struct Schedule {
    services: Queue,
    programs: Queue,
    /// The rest of the turn of each program.
    rests: [u64; PROGRAMS],
    /// The level and the place of the program that runs, and the time when it
    /// started.
    running: Option<(Level, usize, u64)>,
    /// The program that is now at the place of the one that runs, because that
    /// one waits for it.
    partner: Option<usize>,
}

impl Schedule {
    pub(crate) const fn new() -> Self {
        Self {
            services: Queue::new(),
            programs: Queue::new(),
            rests: [TURN; PROGRAMS],
            running: None,
            partner: None,
        }
    }

    const fn queue(&mut self, level: Level) -> &mut Queue {
        match level {
            Level::Service => &mut self.services,
            Level::Program => &mut self.programs,
        }
    }

    /// Returns the places of the programs that are ready in this level.
    #[cfg(test)]
    pub(crate) fn ready(&mut self, level: Level) -> &[usize] {
        self.queue(level).ready()
    }

    /// Adds a program that never ran before. It must not be in the queue.
    pub(crate) fn start(&mut self, level: Level, slot: usize) {
        if let Some(rest) = self.rests.get_mut(slot) {
            *rest = TURN;
        }
        self.add(level, slot);
    }

    /// Adds a program that waited. It must not be in the queue.
    pub(crate) fn add(&mut self, level: Level, slot: usize) {
        let used = self.rests.get(slot).is_some_and(|rest| *rest < TURN);
        let queue = self.queue(level);
        if let Some(place) = queue.slots.get_mut(queue.count) {
            *place = slot;
            queue.count = queue.count.saturating_add(1);
        }
        if used {
            queue.ready().rotate_right(1);
        }
    }

    /// Removes a program that waits now.
    pub(crate) fn remove(&mut self, level: Level, slot: usize) {
        let queue = self.queue(level);
        let mut ready = queue.ready().iter();
        let Some(place) = ready.position(|other| *other == slot) else {
            return;
        };
        if let Some(rest) = queue.ready().get_mut(place..) {
            rest.rotate_left(1);
        }
        queue.count = queue.count.saturating_sub(1);
    }

    /// Puts a program at the place of a different one in the same level, which
    /// waits for it now. Thus a message does not wait for the turns of other
    /// programs.
    pub(crate) fn replace(&mut self, level: Level, old: usize, new: usize) {
        self.partner = Some(new);
        let mut ready = self.queue(level).ready().iter_mut();
        if let Some(place) = ready.find(|slot| **slot == old) {
            *place = new;
        }
    }

    /// Counts the time of the program that ran until now, together with the time
    /// that the kernel worked for it. Otherwise a program with long kernel calls
    /// would get more time than the others.
    pub(crate) fn count_time(&mut self, now: u64) {
        let partner = self.partner.take();
        let Some((level, slot, start)) = self.running.take() else {
            return;
        };
        let Some(rest) = self.rests.get_mut(slot) else {
            return;
        };
        *rest = rest.saturating_sub(now.saturating_sub(start));
        if *rest == 0 {
            *rest = TURN;
            // The place in the queue goes to the end, also when a different
            // program has it now. Otherwise two programs could give it to each
            // other for ever. A program that only waits is not in the queue.
            let slot = partner.unwrap_or(slot);
            let ready = self.queue(level).ready();
            let place = ready.iter().position(|other| *other == slot);
            if let Some(rest) = place.and_then(|place| ready.get_mut(place..)) {
                rest.rotate_left(1);
            }
        }
    }

    /// Returns the program that runs now, and the time when its turn ends. A
    /// program that is alone in its level has no end of its turn.
    pub(crate) fn choose(&mut self, now: u64) -> Option<(usize, Option<u64>)> {
        for level in [Level::Service, Level::Program] {
            let ready = self.queue(level).ready();
            let alone = ready.len() == 1;
            if let Some(slot) = ready.first().copied() {
                self.running = Some((level, slot, now));
                let rest = self.rests.get(slot).filter(|_| !alone);
                return Some((slot, rest.map(|rest| now.saturating_add(*rest))));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{Level, Schedule, TURN};

    const PROGRAM: Level = Level::Program;

    /// Runs the first program for this time, and returns it.
    fn run(schedule: &mut Schedule, now: &mut u64, time: u64) -> Option<usize> {
        let slot = schedule.choose(*now)?.0;
        *now = now.checked_add(time)?;
        schedule.count_time(*now);
        Some(slot)
    }

    #[test]
    fn programs_of_one_level_run_one_after_the_other() {
        let mut schedule = Schedule::new();
        let mut now = 100;
        (1..=3).for_each(|slot| schedule.start(PROGRAM, slot));
        let order = [(); 5].map(|()| run(&mut schedule, &mut now, TURN).unwrap());
        assert_eq!(order, [1, 2, 3, 1, 2]);
    }

    #[test]
    fn turn_has_5_milliseconds_also_with_interrupts() {
        let mut schedule = Schedule::new();
        let mut now = 0;
        schedule.start(PROGRAM, 1);
        schedule.start(PROGRAM, 2);
        assert_eq!(schedule.choose(0), Some((1, Some(5_000_000))));
        assert_eq!(run(&mut schedule, &mut now, 2_000_000), Some(1));
        assert_eq!(schedule.choose(now), Some((1, Some(5_000_000))));
        assert_eq!(run(&mut schedule, &mut now, 3_000_000), Some(1));
        assert_eq!(run(&mut schedule, &mut now, 1), Some(2));
    }

    #[test]
    fn service_runs_first_and_a_program_keeps_the_rest_of_its_turn() {
        let mut schedule = Schedule::new();
        let mut now = 0;
        schedule.start(PROGRAM, 1);
        schedule.start(PROGRAM, 2);
        run(&mut schedule, &mut now, TURN - 10);
        schedule.start(Level::Service, 3);
        assert_eq!(run(&mut schedule, &mut now, 1000), Some(3));
        // An endless loop in a service stops all programs. Services are trusted.
        assert_eq!(run(&mut schedule, &mut now, 100 * TURN), Some(3));
        schedule.remove(Level::Service, 3);
        assert_eq!(schedule.choose(now), Some((1, Some(now + 10))));
    }

    #[test]
    fn program_that_is_alone_needs_no_interrupt() {
        let mut schedule = Schedule::new();
        assert_eq!(schedule.choose(0), None);
        schedule.start(PROGRAM, 1);
        assert_eq!(schedule.choose(0), Some((1, None)));
        schedule.count_time(100 * TURN);
        assert_eq!(schedule.choose(100 * TURN), Some((1, None)));
    }

    #[test]
    fn program_that_waits_does_not_run_and_the_next_one_gets_a_full_turn() {
        let mut schedule = Schedule::new();
        let mut now = 0;
        (1..=3).for_each(|slot| schedule.start(PROGRAM, slot));
        run(&mut schedule, &mut now, TURN - 1);
        schedule.remove(PROGRAM, 1);
        assert_eq!(schedule.choose(now), Some((2, Some(now + TURN))));
        schedule.count_time(now + 1);
        schedule.remove(PROGRAM, 3);
        assert_eq!(schedule.choose(now), Some((2, None)));
    }

    #[test]
    fn new_program_does_not_get_the_turn_of_the_old_one_at_its_place() {
        let mut schedule = Schedule::new();
        let mut now = 0;
        schedule.start(PROGRAM, 1);
        run(&mut schedule, &mut now, TURN - 1);
        schedule.remove(PROGRAM, 1);
        schedule.start(PROGRAM, 1);
        schedule.start(PROGRAM, 2);
        assert_eq!(schedule.choose(now), Some((1, Some(now + TURN))));
    }

    #[test]
    fn receiver_runs_at_the_place_of_the_sender_with_its_own_turn() {
        let mut schedule = Schedule::new();
        let mut now = 0;
        schedule.start(PROGRAM, 1);
        schedule.start(PROGRAM, 2);
        run(&mut schedule, &mut now, TURN - 10);
        schedule.replace(PROGRAM, 1, 3);
        assert_eq!(schedule.choose(now), Some((3, Some(now + TURN))));
        schedule.count_time(now + 10);
        schedule.replace(PROGRAM, 3, 1);
        assert_eq!(schedule.choose(now), Some((1, Some(now + 10))));
    }

    #[test]
    fn program_with_short_waits_gets_as_much_time_as_an_endless_loop() {
        let mut schedule = Schedule::new();
        let mut now = 0;
        schedule.start(PROGRAM, 1);
        schedule.start(PROGRAM, 2);
        let mut times = [0; 3];
        for _ in 0..1000 {
            let slot = schedule.choose(now).unwrap().0;
            let time = if slot == 1 { TURN / 10 } else { TURN };
            now += time;
            times[slot] += time;
            schedule.count_time(now);
            if slot == 1 {
                schedule.remove(PROGRAM, 1);
                schedule.add(PROGRAM, 1);
            }
        }
        // One turn is 10 short runs of program 1, and then 1 run of program 2.
        assert!(times[1].abs_diff(times[2]) <= TURN, "{times:?}");
    }
}
