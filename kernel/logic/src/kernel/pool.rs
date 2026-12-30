// SPDX-License-Identifier: GPL-3.0-or-later

//! A fixed number of places for the resources of the kernel.
//!
//! The kernel never asks for memory for its own resources while it runs. Each
//! program can make only a part of them, so one program cannot use all places.

use core::fmt::{self, Debug, Formatter};
use core::marker::PhantomData;
use core::num::NonZeroU16;

/// The place of a resource in its pool. The first place has the number 1, so that
/// a missing key needs no more memory than a key.
pub(super) struct Key<T> {
    number: NonZeroU16,
    kind: PhantomData<fn() -> T>,
}

impl<T> Key<T> {
    /// Returns the key of a place, counted from 0.
    fn new(place: u16) -> Self {
        Self {
            number: NonZeroU16::MIN.saturating_add(place),
            kind: PhantomData,
        }
    }

    fn place(self) -> usize {
        usize::from(self.number.get().wrapping_sub(1))
    }
}

// The compiler would ask that `T` has these properties too.
impl<T> Clone for Key<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Key<T> {}

impl<T> PartialEq for Key<T> {
    fn eq(&self, other: &Self) -> bool {
        self.number == other.number
    }
}

impl<T> Eq for Key<T> {}

impl<T> Debug for Key<T> {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        self.number.fmt(formatter)
    }
}

#[derive(Debug)]
pub(super) struct Pool<T, const SIZE: usize> {
    resources: [Option<T>; SIZE],
    /// For a place that was used before and is free now: the next free place.
    next: [Option<Key<T>>; SIZE],
    first_free: Option<Key<T>>,
    /// All places from here to the end were never used.
    end: u16,
}

impl<T, const SIZE: usize> Pool<T, SIZE> {
    pub(super) const fn new() -> Self {
        Self {
            resources: [const { None }; SIZE],
            next: [const { None }; SIZE],
            first_free: None,
            end: 0,
        }
    }

    /// Adds a resource. Returns `None` when there is no free place.
    pub(super) fn add(&mut self, resource: T) -> Option<Key<T>> {
        let key = self.first_free.unwrap_or_else(|| Key::new(self.end));
        let place = self.resources.get_mut(key.place())?;
        *place = Some(resource);
        if self.first_free.is_some() {
            let next = self.next.get_mut(key.place());
            self.first_free = next.and_then(Option::take);
        } else {
            self.end = self.end.saturating_add(1);
        }
        Some(key)
    }

    pub(super) fn is_full(&self) -> bool {
        self.first_free.is_none() && usize::from(self.end) == SIZE
    }

    pub(super) fn remove(&mut self, key: Key<T>) -> Option<T> {
        let resource = self.resources.get_mut(key.place()).and_then(Option::take)?;
        if let Some(next) = self.next.get_mut(key.place()) {
            *next = self.first_free;
            self.first_free = Some(key);
        }
        Some(resource)
    }

    pub(super) fn get(&self, key: Key<T>) -> Option<&T> {
        self.resources.get(key.place())?.as_ref()
    }

    pub(super) fn get_mut(&mut self, key: Key<T>) -> Option<&mut T> {
        self.resources.get_mut(key.place())?.as_mut()
    }

    /// Returns the key of each resource.
    pub(super) fn keys(&self) -> impl Iterator<Item = Key<T>> + use<T, SIZE> {
        // The resources can change while the caller uses the iterator, so it gives
        // each place that was used one time.
        (0..self.end).map(Key::new)
    }

    /// Returns the number of resources.
    #[cfg(test)]
    pub(super) fn count(&self) -> usize {
        self.resources.iter().flatten().count()
    }
}

#[cfg(test)]
mod tests {
    use super::Pool;

    #[test]
    fn resource_stays_at_its_key_until_it_is_removed() {
        let mut pool = Pool::<u32, 3>::new();
        let [first, second, third] = [1, 2, 3].map(|resource| pool.add(resource).unwrap());
        assert!(pool.is_full());
        assert_eq!(pool.add(4), None);

        assert_eq!(pool.remove(second), Some(2));
        assert_eq!(pool.remove(second), None);
        assert_eq!(pool.remove(first), Some(1));
        assert_eq!(pool.get(first), None);
        assert_eq!(pool.get(third), Some(&3));
        assert!(!pool.is_full());

        let [fifth, sixth] = [5, 6].map(|resource| pool.add(resource).unwrap());
        assert_eq!(pool.add(7), None);
        assert_eq!(
            [fifth, sixth, third].map(|key| *pool.get(key).unwrap()),
            [5, 6, 3]
        );
        assert_eq!(pool.count(), 3);
    }
}
