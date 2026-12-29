// SPDX-License-Identifier: GPL-3.0-or-later

//! What can be on a disk after a power failure.

use alloc::rc::Rc;

use super::disk::{Block, Event, MemoryDisk};
use super::random::Random;

/// What happened to the writes after the last complete flush. The disk can do them
/// in each order, so each of them can be there or not.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Failure {
    /// No write arrived.
    Nothing,
    /// All writes arrived.
    All,
    /// All writes arrived, but not this one.
    Without(usize),
    /// Only this write arrived.
    Only(usize),
    /// Half of the sectors of each write arrived.
    Sectors,
    /// Each write stopped at some byte.
    Parts,
    /// Each write arrived, or did not arrive, or left random data.
    Mixed,
}

/// The kinds of failure that leave no random data.
pub(crate) const CLEAN: [Failure; 4] = [
    Failure::Nothing,
    Failure::All,
    Failure::Sectors,
    Failure::Parts,
];

/// Returns the writes after the last flush.
pub(crate) fn pending(events: &[Event]) -> &[Event] {
    let flush = events
        .iter()
        .rposition(|event| matches!(event, Event::Flush));
    &events[flush.map_or(0, |flush| flush + 1)..]
}

/// Returns `disk` after the power failed at the end of `events`.
pub(crate) fn fail(
    disk: &MemoryDisk,
    events: &[Event],
    failure: Failure,
    random: &mut Random,
) -> MemoryDisk {
    let mut disk = disk.clone();
    disk.log.clear();
    disk.good_writes = usize::MAX;
    let pending = pending(events);
    let done = events.len() - pending.len();
    for event in &events[..done] {
        if let Event::Write(number, data) = event {
            disk.blocks.insert(*number, Rc::clone(data));
        }
    }
    for (place, event) in pending.iter().enumerate() {
        let Event::Write(number, new) = event else {
            continue;
        };
        let old = disk.block(*number);
        let data = match failure {
            Failure::Nothing => old,
            Failure::All => Rc::clone(new),
            Failure::Without(lost) => {
                if lost == place {
                    old
                } else {
                    Rc::clone(new)
                }
            }
            Failure::Only(only) => {
                if only == place {
                    Rc::clone(new)
                } else {
                    old
                }
            }
            Failure::Sectors => sectors(&old, new, random),
            Failure::Parts => part(&old, new, random),
            Failure::Mixed => match random.below(5) {
                0 => old,
                1 => Rc::clone(new),
                2 => sectors(&old, new, random),
                3 => part(&old, new, random),
                _ => old.iter().map(|_| random.next() as u8).collect(),
            },
        };
        disk.blocks.insert(*number, data);
    }
    disk
}

/// Some sectors of 512 bytes are new.
fn sectors(old: &Block, new: &Block, random: &mut Random) -> Block {
    let is_new = random.next();
    let pairs = old.iter().zip(&**new).enumerate();
    let bytes = pairs.map(|(at, (old, new))| {
        let is_new = is_new >> (at / 512) & 1 == 1;
        if is_new { *new } else { *old }
    });
    bytes.collect()
}

/// The first bytes are new.
fn part(old: &Block, new: &Block, random: &mut Random) -> Block {
    let end = random.below(old.len() + 1);
    [&new[..end], &old[end..]].concat().into()
}
