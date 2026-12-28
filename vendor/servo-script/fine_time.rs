/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 43: short timers of pages are on time.
//!
//! Windows rounds waits up to 15.6 ms, so a script that asked for 16 ms got 31, and what it moved
//! went at half the speed. A finer clock costs battery, so Windows is asked for it only while a
//! timer is due soon.
//!
//! shortcut: only for pages. Workers wait as before, until a site is found that minds.

use std::cell::Cell;
use std::time::{Duration, Instant};

#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(milliseconds: u32) -> u32;
    fn timeEndPeriod(milliseconds: u32) -> u32;
}

/// Two waits as Windows rounds them.
const SOON: Duration = Duration::from_millis(32);

thread_local!(static IS_FINE: Cell<bool> = const { Cell::new(false) });

/// Call it before waiting, with the time when the next timer is due.
pub(crate) fn before_waiting(until: Option<Instant>) {
    let soon = until.is_some_and(|until| until < Instant::now() + SOON);
    if IS_FINE.replace(soon) != soon {
        // SAFETY: both only take a number, and every beginning has its end.
        unsafe {
            if soon {
                timeBeginPeriod(1);
            } else {
                timeEndPeriod(1);
            }
        }
    }
}