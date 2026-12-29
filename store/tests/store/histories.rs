// SPDX-License-Identifier: GPL-3.0-or-later

//! Random histories. The store and a very simple model do the same work, and must
//! always agree.

use crate::support::random::each_seed;
use crate::support::work::{Counts, World};

/// Histories in each automatic check. `HISTORIES=4000000` changes this before a
/// release.
const HISTORIES: usize = 100_000;

/// Returns the number of histories for a test.
fn histories() -> usize {
    std::env::var("HISTORIES").map_or(HISTORIES, |number| number.parse().unwrap())
}

/// Does `work` for each seed, and adds what happened.
fn count_all(count: usize, work: impl Fn(u64) -> Counts + Sync) -> Counts {
    let mut counts = Counts::default();
    for new in each_seed(count, work) {
        counts.add(new);
    }
    println!("{count} histories: {counts:#?}");
    counts
}

#[test]
fn store_agrees_with_the_model() {
    let count = histories();
    let counts = count_all(count, |seed| {
        let mut world = World::new(seed);
        // Most histories are short, because a short one that fails is easier to
        // understand.
        let steps = if seed % 200 == 0 {
            400
        } else {
            world.random.below(40)
        };
        for _ in 0..steps {
            world.step();
        }
        world.compare();
        world.restart();
        world.check();
        world.counts
    });
    assert!(counts.changes > 3 * count && counts.refused > count);
    assert!(counts.disk_full < count / 10);
    assert!(counts.failures_before > count / 3 && counts.failures_after > count / 10);
}

/// The disk is almost full, so many changes do not fit.
#[test]
fn store_agrees_with_the_model_on_a_full_disk() {
    let count = histories() / 100;
    let counts = count_all(count, |seed| {
        let mut world = World::almost_full(seed);
        for _ in 0..40 {
            world.step();
        }
        world.compare();
        world.restart();
        world.check();
        world.counts
    });
    assert!(counts.disk_full > 3 * count && counts.changes > 3 * count);
    // The store uses all blocks up to the reserve.
    assert!(counts.exact > 0);
}
