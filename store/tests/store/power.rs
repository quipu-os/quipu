// SPDX-License-Identifier: GPL-3.0-or-later

//! The power fails at each write of a save. The next start finds the last complete
//! save or the new one.

use quipu_store::{ChangeNumber, Error, Sizes, Store};

use crate::support::disk::{Event, MemoryDisk};
use crate::support::model::Model;
use crate::support::power::{CLEAN, Failure, fail, pending};
use crate::support::random::{Random, each_seed};
use crate::support::work::{World, small_sizes};
use crate::tool::check::check;

/// Everything that can be on the disk when the power fails after `events`.
fn failures(events: &[Event]) -> Vec<Failure> {
    let writes = pending(events).len();
    let one = (0..writes).flat_map(|write| [Failure::Without(write), Failure::Only(write)]);
    let some = [Failure::Sectors, Failure::Parts, Failure::Mixed];
    CLEAN
        .into_iter()
        .chain(one)
        .chain(some.into_iter().cycle().take(9))
        .collect()
}

/// Stops the power at each write of one save, in each way. Returns how often the
/// store had the state before the save, and the state after it.
fn stop_at_each_write(
    before: &Model,
    after: &Model,
    disk: &MemoryDisk,
    events: &[Event],
    random: &mut Random,
) -> [usize; 2] {
    let is_flush = |event: &Event| matches!(event, Event::Flush);
    assert_eq!(events.iter().filter(|event| is_flush(event)).count(), 2);
    assert!(
        is_flush(&events[events.len() - 1]),
        "a save ends with a flush"
    );
    let change = ChangeNumber(after.changes.len() as u64);
    let mut counts = [0, 0];
    for end in 0..=events.len() {
        let events = &events[..end];
        let flushes = events.iter().filter(|event| is_flush(event)).count();
        for failure in failures(events) {
            let failed = fail(disk, events, failure, random);
            check(&failed);
            let mut store = Store::open(failed).unwrap();
            let is_new = store.find_change(change).unwrap().is_some();
            match flushes {
                0 => assert!(!is_new, "a new state before its header"),
                2 => assert!(is_new, "the store lost a complete save"),
                _ => {}
            }
            let state = if is_new { after } else { before };
            assert_eq!(
                state.compare(&mut store),
                [],
                "{failure:?} after {end} events"
            );
            counts[usize::from(is_new)] += 1;
        }
    }
    counts
}

#[test]
fn power_failure_at_each_write_gives_the_old_state_or_the_new_one() {
    let all = each_seed(12, |seed| {
        let mut random = Random(seed);
        let sizes = if seed < 6 {
            small_sizes(&mut random)
        } else {
            Sizes::default()
        };
        let mut world = World::with(sizes, random);
        let mut counts = [0, 0, 0];
        for _ in 0..12 {
            for _ in 0..4 {
                world.step();
            }
            let (before, disk, events) = world.one_save().unwrap();
            let mut random = world.random.clone();
            let new = stop_at_each_write(&before, &world.saved, &disk, &events, &mut random);
            counts = [counts[0] + 1, counts[1] + new[0], counts[2] + new[1]];
        }
        counts
    });
    let sum = |place: usize| all.iter().map(|counts| counts[place]).sum::<usize>();
    let (saves, before, after) = (sum(0), sum(1), sum(2));
    println!("{saves} saves, {} power failures:", before + after);
    println!("{before} times the last save, {after} times the new one");
    assert!(before > 1000 && after > 1000);
}

/// The new store is the first save, so there is no earlier state.
#[test]
fn power_failure_while_the_store_is_new_gives_a_new_store() {
    let mut random = Random(1);
    let empty = MemoryDisk::new(1024);
    let events = Store::open(empty.clone()).unwrap().into_disk().log;
    for end in 0..=events.len() {
        for failure in failures(&events[..end]) {
            let failed = fail(&empty, &events[..end], failure, &mut random);
            // A header block with random data can also be the data of a different
            // system, so the store never writes over it.
            if matches!(failure, Failure::Mixed) {
                assert!(matches!(Store::open(failed), Ok(_) | Err(Error::NoStore)));
                continue;
            }
            let mut store = Store::open(failed).unwrap();
            assert_eq!(Model::default().compare(&mut store), []);
            check(store.disk());
        }
    }
}
