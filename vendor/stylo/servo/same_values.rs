/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 93: elements with equal values share them. The engine copies a group of values, such
//! as all about the background, as soon as a rule names one of them, even if the result is what it
//! was before. The comments below a film look alike, and each had its own copy of everything.

use servo_arc::{Arc, UniqueArc};

/// The last different ones that this thread has made, the newest first. So many are compared at most.
pub struct Recent<T, const KEPT: usize = 24>(Vec<Arc<T>>);

impl<T, const KEPT: usize> Default for Recent<T, KEPT> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T, const KEPT: usize> Recent<T, KEPT> {
    /// The same one, if it is among them.
    pub fn find(&mut self, is_equal: impl Fn(&T) -> bool) -> Option<Arc<T>> {
        let place = self.0.iter().position(|known| is_equal(known))?;
        self.0[..=place].rotate_right(1);
        Some(self.0[0].clone())
    }

    /// Puts a new one in front. The oldest goes.
    pub fn keep(&mut self, new: &Arc<T>) {
        self.0.truncate(KEPT - 1);
        self.0.insert(0, new.clone());
    }

    /// The same values, if this thread has made them before.
    pub fn share(&mut self, own: UniqueArc<T>) -> Arc<T>
    where
        T: PartialEq,
    {
        self.find(|known| *known == *own).unwrap_or_else(|| {
            let own = own.shareable();
            self.keep(&own);
            own
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_ones_are_shared_and_the_oldest_go() {
        let mut recent = Recent::<i32, 9>::default();
        let first = recent.share(UniqueArc::new(1));
        assert!(Arc::ptr_eq(&first, &recent.share(UniqueArc::new(1))));
        let second = recent.share(UniqueArc::new(2));
        assert!(!Arc::ptr_eq(&first, &second) && *second == 2);
        // The first one stays as long as it is used.
        for other in 3..100 {
            recent.share(UniqueArc::new(other));
            assert!(Arc::ptr_eq(&first, &recent.share(UniqueArc::new(1))));
        }
        assert!(!Arc::ptr_eq(&second, &recent.share(UniqueArc::new(2))));
        assert_eq!(recent.0.len(), 9);
    }
}
