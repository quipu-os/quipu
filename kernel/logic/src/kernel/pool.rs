// SPDX-License-Identifier: GPL-3.0-or-later

//! A fixed number of places for the objects of the kernel.
//!
//! The kernel never asks for memory for its own objects while it runs. Each
//! program can make only a part of them, so one program cannot use all places.

use core::fmt::{self, Debug, Formatter};
use core::marker::PhantomData;

/// The place of an object in its pool.
pub(super) struct Key<T> {
    place: u16,
    kind: PhantomData<fn() -> T>,
}

impl<T> Key<T> {
    const fn new(place: u16) -> Self {
        Self {
            place,
            kind: PhantomData,
        }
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
        self.place == other.place
    }
}

impl<T> Eq for Key<T> {}

impl<T> Debug for Key<T> {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        self.place.fmt(formatter)
    }
}

#[derive(Debug)]
pub(super) struct Pool<T, const SIZE: usize> {
    objects: [Option<T>; SIZE],
    /// For a place that was used before and is free now: the next free place.
    next: [Option<Key<T>>; SIZE],
    first_free: Option<Key<T>>,
    /// All places from here to the end were never used.
    end: u16,
}

impl<T, const SIZE: usize> Pool<T, SIZE> {
    pub(super) const fn new() -> Self {
        Self {
            objects: [const { None }; SIZE],
            next: [const { None }; SIZE],
            first_free: None,
            end: 0,
        }
    }

    /// Adds an object. Returns `None` when there is no free place.
    pub(super) fn add(&mut self, object: T) -> Option<Key<T>> {
        let key = self.first_free.unwrap_or(Key::new(self.end));
        let place = self.objects.get_mut(usize::from(key.place))?;
        *place = Some(object);
        if self.first_free.is_some() {
            let next = self.next.get_mut(usize::from(key.place));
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
        let object = self
            .objects
            .get_mut(usize::from(key.place))
            .and_then(Option::take)?;
        if let Some(next) = self.next.get_mut(usize::from(key.place)) {
            *next = self.first_free;
            self.first_free = Some(key);
        }
        Some(object)
    }

    pub(super) fn get(&self, key: Key<T>) -> Option<&T> {
        self.objects.get(usize::from(key.place))?.as_ref()
    }

    pub(super) fn get_mut(&mut self, key: Key<T>) -> Option<&mut T> {
        self.objects.get_mut(usize::from(key.place))?.as_mut()
    }

    /// Returns the key of each object.
    pub(super) fn keys(&self) -> impl Iterator<Item = Key<T>> + use<T, SIZE> {
        // The objects can change while the caller uses the iterator, so it gives
        // each place that was used one time.
        (0..self.end).map(Key::new)
    }

    /// Returns the number of objects.
    #[cfg(test)]
    pub(super) fn count(&self) -> usize {
        self.objects.iter().flatten().count()
    }
}

#[cfg(test)]
mod tests {
    use super::Pool;

    #[test]
    fn object_stays_at_its_key_until_it_is_removed() {
        let mut pool = Pool::<u32, 3>::new();
        let [first, second, third] = [1, 2, 3].map(|object| pool.add(object).unwrap());
        assert!(pool.is_full());
        assert_eq!(pool.add(4), None);

        assert_eq!(pool.remove(second), Some(2));
        assert_eq!(pool.remove(second), None);
        assert_eq!(pool.remove(first), Some(1));
        assert_eq!(pool.get(first), None);
        assert_eq!(pool.get(third), Some(&3));
        assert!(!pool.is_full());

        let [fifth, sixth] = [5, 6].map(|object| pool.add(object).unwrap());
        assert_eq!(pool.add(7), None);
        assert_eq!(
            [fifth, sixth, third].map(|key| *pool.get(key).unwrap()),
            [5, 6, 3]
        );
        assert_eq!(pool.count(), 3);
    }
}
