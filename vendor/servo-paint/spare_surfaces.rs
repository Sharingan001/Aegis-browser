/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 95: surfaces for shadows, blurs and groups go when nobody needs them any more.
//! WebRender keeps up to 64 MB of them for the next picture, for as long as the window is open. Each
//! place of a page that is scrolled needs others, so they were soon that many.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use embedder_traits::EventLoopWaker;

use crate::refresh_driver::TimerRefreshDriver;

/// So long after the last picture. The next one then makes the surfaces that it needs, which takes
/// about a millisecond.
const QUIET: Duration = Duration::from_secs(2);
/// Where pictures never stop, as with a film.
const LONGEST: Duration = Duration::from_secs(10);

/// How often they were given up, for tests.
pub static SURFACES_GIVEN_UP: AtomicU64 = AtomicU64::new(0);

pub(crate) struct SpareSurfaces {
    event_loop_waker: Box<dyn EventLoopWaker>,
    timers: Rc<TimerRefreshDriver>,
    timer_is_set: Cell<bool>,
    timer_has_ended: Arc<AtomicBool>,
    /// The first and the last picture since surfaces were given up.
    drawn: Cell<Option<(Instant, Instant)>>,
    /// The graphics card frees them with the next picture that is brought to the screen.
    needs_picture: Cell<bool>,
}

/// How long to wait yet. Nothing if it is time.
fn left(since_first: Duration, since_last: Duration) -> Option<Duration> {
    let left = QUIET
        .saturating_sub(since_last)
        .min(LONGEST.saturating_sub(since_first));
    (!left.is_zero()).then_some(left)
}

impl SpareSurfaces {
    pub(crate) fn new(
        event_loop_waker: Box<dyn EventLoopWaker>,
        timers: Rc<TimerRefreshDriver>,
    ) -> Self {
        Self {
            event_loop_waker,
            timers,
            timer_is_set: Default::default(),
            timer_has_ended: Default::default(),
            drawn: Default::default(),
            needs_picture: Default::default(),
        }
    }

    /// WebRender makes a picture, and may make surfaces for it.
    pub(crate) fn picture_is_made(&self) {
        let now = Instant::now();
        let first = self.drawn.get().map_or(now, |(first, _)| first);
        self.drawn.set(Some((first, now)));
        self.set_timer(QUIET);
    }

    fn set_timer(&self, after: Duration) {
        if self.timer_is_set.replace(true) {
            return;
        }
        let has_ended = self.timer_has_ended.clone();
        let waker = self.event_loop_waker.clone();
        self.timers.queue_timer(
            after,
            Box::new(move || {
                has_ended.store(true, Ordering::Relaxed);
                waker.wake();
            }),
        );
    }

    /// Whether they should go now.
    pub(crate) fn are_due(&self) -> bool {
        if !self.timer_has_ended.swap(false, Ordering::Relaxed) {
            return false;
        }
        self.timer_is_set.set(false);
        let Some((first, last)) = self.drawn.get() else {
            return false;
        };
        if let Some(left) = left(first.elapsed(), last.elapsed()) {
            self.set_timer(left);
            return false;
        }
        true
    }

    pub(crate) fn are_given_up(&self) {
        self.drawn.set(None);
        self.needs_picture.set(true);
        SURFACES_GIVEN_UP.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn take_needs_picture(&self) -> bool {
        self.needs_picture.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surfaces_go_when_it_is_quiet_or_after_a_while() {
        let seconds = Duration::from_secs;
        assert_eq!(left(seconds(0), seconds(0)), Some(seconds(2)));
        assert_eq!(left(seconds(5), seconds(1)), Some(seconds(1)));
        assert_eq!(left(seconds(9), seconds(0)), Some(seconds(1)));
        assert_eq!(left(seconds(2), seconds(2)), None);
        assert_eq!(left(seconds(10), seconds(0)), None);
        assert_eq!(left(seconds(90), seconds(70)), None);
    }
}
