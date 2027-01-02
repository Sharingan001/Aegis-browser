/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 99: a page that rests gives back the memory that it no longer uses. Scripts are
//! cleaned up only when they make more, so what they threw away last stayed for as long as the page
//! was open, and Windows keeps empty pieces between the others.
//!
//! It takes about 0.2 s for a page as large as YouTube, in which scripts wait. So it happens when the
//! user does nothing, and only if the page has grown.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use aegis_pieces::quiet::{self, REST};
use js::context::JSContext;
use js::jsapi::{GCOptions, GCReason};
use js::rust::wrappers2::{NonIncrementalGC, PrepareForFullGC};
use timers::TimerEventRequest;

pub(crate) struct Tidy {
    used: Cell<Instant>,
    /// When it was cleaned up last, and how much memory was left then.
    last: Cell<Option<(Instant, usize)>>,
    timer_is_set: Cell<bool>,
    timer_has_ended: Arc<AtomicBool>,
}

impl Default for Tidy {
    fn default() -> Self {
        Self {
            used: Cell::new(Instant::now()),
            last: Default::default(),
            timer_is_set: Default::default(),
            timer_has_ended: Default::default(),
        }
    }
}

impl Tidy {
    /// The user does something in the page.
    pub(crate) fn page_is_used(&self) {
        self.used.set(Instant::now());
    }

    /// Is called after each round of the page's work. What it returns has to be set as a timer.
    pub(crate) fn after_work(&self, cx: &mut JSContext) -> Option<TimerEventRequest> {
        if self.timer_has_ended.swap(false, Ordering::Relaxed) {
            self.timer_is_set.set(false);
            self.look(cx);
            // Without other work nothing grows, and nobody has to look again. But the user may have
            // done something a moment ago.
            if self.used.get().elapsed() >= REST {
                return None;
            }
        }
        if self.timer_is_set.replace(true) {
            return None;
        }
        let has_ended = self.timer_has_ended.clone();
        Some(TimerEventRequest {
            callback: Box::new(move || has_ended.store(true, Ordering::Relaxed)),
            duration: REST,
        })
    }

    #[expect(unsafe_code)]
    fn look(&self, cx: &mut JSContext) {
        let last = self.last.get();
        let grown = quiet::memory().saturating_sub(last.map_or(0, |(_, memory)| memory));
        if !quiet::is_cleanup_due(
            quiet::is_hidden(),
            self.used.get().elapsed(),
            last.map(|(time, _)| time.elapsed()),
            grown,
        ) {
            return;
        }
        // Safety: as `JS_GC`, which only does not give back what is empty then.
        unsafe {
            PrepareForFullGC(cx);
            NonIncrementalGC(cx, GCOptions::Shrink, GCReason::API);
        }
        quiet::give_back_memory();
        self.last.set(Some((Instant::now(), quiet::memory())));
    }
}
