//! Prints how long each picture of the window took, for `tests/smooth.ps1` (D-067).

use std::sync::atomic::Ordering;
use std::time::{Instant, SystemTime};

use paint::SCROLLED_PICTURES;

/// Only there if `AEGIS_TIMES` is set. It says nothing about the page.
pub struct Times {
    /// How many pictures had a new place of the page when the last one was shown.
    scrolled: u64,
}

impl Times {
    pub fn new() -> Option<Self> {
        std::env::var_os("AEGIS_TIMES").map(|_| Self { scrolled: 0 })
    }

    /// The picture was drawn from `began` to `drawn` and is on the screen now.
    pub fn shown(&mut self, began: Instant, drawn: Instant) {
        let now = SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default();
        let before = std::mem::replace(
            &mut self.scrolled,
            SCROLLED_PICTURES.load(Ordering::Relaxed),
        );
        eprintln!(
            "PICTURE {:.2} {:.2} {:.2} {}",
            now.as_secs_f64() * 1000.0,
            (drawn - began).as_secs_f64() * 1000.0,
            drawn.elapsed().as_secs_f64() * 1000.0,
            u8::from(self.scrolled != before),
        );
    }
}
