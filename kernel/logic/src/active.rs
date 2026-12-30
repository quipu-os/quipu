// SPDX-License-Identifier: GPL-3.0-or-later

//! The memory map that the processor uses.

use crate::kernel::Turn;
use crate::memory::ProgramId;
use crate::pages::Page;

/// In the register for the memory map: the address cache keeps its entries.
const KEEP_CACHE: u64 = 1 << 63;

/// The memory map and the program that the processor had last.
#[derive(Clone, Copy, Debug)]
pub struct ActiveMap {
    kernel: Page,
    active: Page,
    last: Option<ProgramId>,
}

/// What the processor has to do before a program runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    /// The new value of the register for the memory map (CR3), when it is
    /// different.
    pub map: Option<u64>,
    /// A different program ran before. Nothing from it can stay in the
    /// processor.
    pub other_program: bool,
}

impl ActiveMap {
    /// Starts with the map of the kernel, which has no program.
    #[must_use]
    pub const fn new(kernel: Page) -> Self {
        Self {
            kernel,
            active: kernel,
            last: None,
        }
    }

    /// Changes to the map of a program. `has_cache_numbers` says if the address
    /// cache of the processor can keep the entries of more than one map (PCID).
    pub fn enter(&mut self, turn: &Turn, has_cache_numbers: bool) -> Change {
        let map = (self.active != turn.map || turn.new_map).then(|| {
            let address = turn.map.address();
            match (has_cache_numbers, turn.new_map) {
                (false, _) => address,
                (true, true) => address | turn.cache_number,
                (true, false) => address | turn.cache_number | KEEP_CACHE,
            }
        });
        self.active = turn.map;
        Change {
            map,
            other_program: self.last.replace(turn.program) != Some(turn.program),
        }
    }

    /// Changes to the map of the kernel when the processor uses this one, which
    /// goes away. Returns the new value of the register.
    pub fn leave(&mut self, top: Page) -> Option<u64> {
        if self.active != top {
            return None;
        }
        self.active = self.kernel;
        Some(self.kernel.address())
    }
}

#[cfg(test)]
mod tests {
    use super::{ActiveMap, Change};
    use crate::kernel::{Context, Turn};
    use crate::memory::ProgramId;
    use crate::pages::Page;

    const KERNEL: Page = Page::with(0x1000);

    fn turn(slot: usize, map: u64, new_map: bool) -> Turn {
        Turn {
            program: ProgramId::first(slot).unwrap(),
            context: Context::default(),
            map: Page::with(map),
            cache_number: 7,
            new_map,
            until: 0,
        }
    }

    const fn change(map: Option<u64>, other_program: bool) -> Change {
        Change { map, other_program }
    }

    #[test]
    fn processor_changes_the_map_only_for_a_different_program() {
        let mut active = ActiveMap::new(KERNEL);
        let first = turn(1, 0x2000, false);
        let second = turn(2, 0x3000, false);
        assert_eq!(active.enter(&first, false), change(Some(0x2000), true));
        assert_eq!(active.enter(&first, false), change(None, false));
        assert_eq!(active.enter(&second, false), change(Some(0x3000), true));
        assert_eq!(active.enter(&first, false), change(Some(0x2000), true));
    }

    #[test]
    fn address_cache_keeps_the_entries_of_an_old_map_but_not_of_a_new_one() {
        let mut active = ActiveMap::new(KERNEL);
        let new = active.enter(&turn(1, 0x2000, true), true);
        assert_eq!(new, change(Some(0x2007), true));
        active.enter(&turn(2, 0x3000, true), true);
        let old = active.enter(&turn(1, 0x2000, false), true);
        assert_eq!(old, change(Some(1 << 63 | 0x2007), true));
        // A new map can have the same top table as the one before.
        let new = active.enter(&turn(1, 0x2000, true), true);
        assert_eq!(new, change(Some(0x2007), false));
    }

    #[test]
    fn processor_leaves_only_the_map_that_it_uses() {
        let mut active = ActiveMap::new(KERNEL);
        let first = turn(1, 0x2000, false);
        active.enter(&first, false);
        assert_eq!(active.leave(Page::with(0x3000)), None);
        assert_eq!(active.leave(Page::with(0x2000)), Some(0x1000));
        assert_eq!(active.leave(Page::with(0x2000)), None);
        assert_eq!(active.enter(&first, false), change(Some(0x2000), false));
    }
}
