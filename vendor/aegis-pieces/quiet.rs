//! Whether anybody sees a page of this process (D-094). The engine knows it, and the browser then asks
//! Windows for less power.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

static HIDDEN: AtomicBool = AtomicBool::new(false);
/// Is called after each change.
pub static WATCH: OnceLock<fn()> = OnceLock::new();

pub fn set_hidden(hidden: bool) {
    if HIDDEN.swap(hidden, Ordering::Relaxed) != hidden
        && let Some(watch) = WATCH.get()
    {
        watch();
    }
}

pub fn is_hidden() -> bool {
    HIDDEN.load(Ordering::Relaxed)
}
