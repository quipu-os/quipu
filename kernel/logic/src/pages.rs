// SPDX-License-Identifier: GPL-3.0-or-later

//! The list of free memory pages.

use core::ops::Range;

/// The size of a page in bytes.
pub const PAGE_SIZE: u64 = 4096;

/// The number of pages for which one number of the list has space.
const PAGES_IN_WORD: u64 = 64;

/// One page of physical memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page(u64);

impl Page {
    /// Returns the page that contains this physical address.
    #[must_use]
    pub const fn with(address: u64) -> Self {
        Self(address & !(PAGE_SIZE.wrapping_sub(1)))
    }

    /// Returns the physical address of the first byte.
    #[must_use]
    pub const fn address(self) -> u64 {
        self.0
    }
}

/// A page cannot get into the list of free pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddError {
    /// The list has no place for this address.
    TooHigh,
    /// The page is already free. Two users would get the same page.
    AlreadyFree,
}

/// The free pages of the machine. The list has one bit for each page: 1 is
/// free.
#[derive(Debug)]
pub struct FreePages<'words> {
    words: &'words mut [u64],
    count: u64,
    /// No word before this one has a free page.
    first: usize,
}

impl<'words> FreePages<'words> {
    /// Makes a list without a free page. It uses the memory `words`.
    pub fn new(words: &'words mut [u64]) -> Self {
        words.fill(0);
        Self {
            words,
            count: 0,
            first: 0,
        }
    }

    /// Returns how many `u64` a list needs for all addresses below `end`.
    #[must_use]
    pub const fn words_for(end: u64) -> u64 {
        end.div_ceil(PAGE_SIZE).div_ceil(PAGES_IN_WORD)
    }

    /// Returns the number of free pages.
    #[must_use]
    pub const fn count(&self) -> u64 {
        self.count
    }

    /// Adds all pages that are fully in this range of physical addresses.
    ///
    /// # Errors
    ///
    /// Returns an error when a page has no place in the list, or when it is
    /// already free. The pages before it are then in the list.
    pub fn add(&mut self, range: Range<u64>) -> Result<(), AddError> {
        let first = range.start.div_ceil(PAGE_SIZE);
        let end = range.end / PAGE_SIZE;
        for page in first..end {
            let index = usize::try_from(page / PAGES_IN_WORD).map_err(|_| AddError::TooHigh)?;
            let word = self.words.get_mut(index).ok_or(AddError::TooHigh)?;
            let bit = 1 << (page % PAGES_IN_WORD);
            if *word & bit != 0 {
                return Err(AddError::AlreadyFree);
            }
            *word |= bit;
            self.count = self.count.saturating_add(1);
            self.first = self.first.min(index);
        }
        Ok(())
    }

    /// Takes one free page out of the list. Returns `None` when there is none.
    /// The page contains old data.
    pub fn take(&mut self) -> Option<Page> {
        let words = self.words.iter_mut().enumerate().skip(self.first);
        let (index, word) = words.into_iter().find(|(_, word)| **word != 0)?;
        let bit = word.trailing_zeros();
        *word &= !(1 << bit);
        self.first = index;
        self.count = self.count.saturating_sub(1);
        let page = u64::try_from(index).ok()?.checked_mul(PAGES_IN_WORD)?;
        let page = page.checked_add(u64::from(bit))?;
        page.checked_mul(PAGE_SIZE).map(Page)
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec::Vec;
    use core::iter;

    use super::{AddError, FreePages, Page};

    /// Takes all pages and returns their addresses, from low to high.
    fn take_all(free: &mut FreePages) -> Vec<u64> {
        // A list that gives a page again and again must not use up the memory
        // of the computer.
        let pages = iter::from_fn(|| free.take()).take(1000);
        let mut pages: Vec<u64> = pages.map(Page::address).collect();
        pages.sort_unstable();
        pages
    }

    #[test]
    fn each_free_page_is_given_one_time() {
        let mut words = [0; 2];
        let mut free = FreePages::new(&mut words);
        free.add(0x3000..0x5000).unwrap();
        free.add(0x4_1000..0x4_2000).unwrap();
        assert_eq!(free.count(), 3);

        assert_eq!(take_all(&mut free), [0x3000, 0x4000, 0x4_1000]);
        assert_eq!(free.count(), 0);
    }

    #[test]
    fn page_that_comes_back_is_given_again() {
        let mut words = [0; 2];
        let mut free = FreePages::new(&mut words);
        free.add(0x1000..0x1000 + 100 * 0x1000).unwrap();
        take_all(&mut free);

        free.add(0x2000..0x3000).unwrap();

        assert_eq!(take_all(&mut free), [0x2000]);
    }

    #[test]
    fn page_that_is_not_fully_in_the_range_is_not_free() {
        let mut words = [0; 1];
        let mut free = FreePages::new(&mut words);

        free.add(0x1001..0x3fff).unwrap();

        assert_eq!(take_all(&mut free), [0x2000]);
    }

    #[test]
    fn page_that_is_already_free_is_refused() {
        let mut words = [0; 1];
        let mut free = FreePages::new(&mut words);
        free.add(0x1000..0x2000).unwrap();

        assert_eq!(free.add(0x1000..0x2000), Err(AddError::AlreadyFree));
        assert_eq!(take_all(&mut free), [0x1000]);
    }

    #[test]
    fn list_has_a_place_for_each_page_below_the_end_and_no_more() {
        let end = 64 * 0x1000;
        assert_eq!(FreePages::words_for(end), 1);
        assert_eq!(FreePages::words_for(end + 1), 2);
        let mut words = [u64::MAX; 1];
        let mut free = FreePages::new(&mut words);

        free.add(end - 0x1000..end).unwrap();

        assert_eq!(free.add(end..end + 0x1000), Err(AddError::TooHigh));
        assert_eq!(take_all(&mut free), [end - 0x1000]);
    }
}
