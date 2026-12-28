//! Prints how long each picture of the window took, for `tests/smooth.ps1` (D-067).

use std::time::{Instant, SystemTime};

/// Only there if `AEGIS_TIMES` is set. It says nothing about the page.
pub struct Times {
    /// The engine has a new picture of the page since the last one was shown.
    pub moved: bool,
}

impl Times {
    pub fn new() -> Option<Self> {
        std::env::var_os("AEGIS_TIMES").map(|_| Self { moved: false })
    }

    /// The picture was drawn from `began` to `drawn` and is on the screen now.
    pub fn shown(&mut self, began: Instant, drawn: Instant) {
        let now = SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default();
        eprintln!(
            "PICTURE {:.2} {:.2} {:.2} {}",
            now.as_secs_f64() * 1000.0,
            (drawn - began).as_secs_f64() * 1000.0,
            drawn.elapsed().as_secs_f64() * 1000.0,
            u8::from(std::mem::take(&mut self.moved)),
        );
    }
}
