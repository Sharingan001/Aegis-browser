//! Whether anybody sees a page of this process (D-094). The engine knows it, and the browser then asks
//! Windows for less power. Also how a process that rests gives memory back.

use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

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

/// `PROCESS_MEMORY_COUNTERS_EX` of Windows.
#[repr(C)]
#[derive(Default)]
struct Counters {
    size: u32,
    faults: u32,
    others: [usize; 8],
    private: usize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn K32GetProcessMemoryInfo(process: *mut c_void, answer: *mut Counters, size: u32) -> i32;
    fn HeapSetInformation(heap: *mut c_void, what: i32, value: *const c_void, size: usize) -> i32;
}

/// So many bytes this process needs for itself (D-099). Zero if Windows does not tell.
pub fn memory() -> usize {
    let mut answer = Counters::default();
    let size = size_of::<Counters>() as u32;
    // SAFETY: the answer is passed with its size, and the handle of the own process needs no closing.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut answer, size) };
    answer.private
}

/// Windows takes back what lies empty between the pieces that this process uses (D-099).
pub fn give_back_memory() {
    const OPTIMIZE_RESOURCES: i32 = 3;
    // The version of this question, and no flags.
    let question = [1u32, 0];
    // SAFETY: no heap means all of this process, and the question is passed with its size.
    unsafe {
        HeapSetInformation(
            null_mut(),
            OPTIMIZE_RESOURCES,
            question.as_ptr().cast(),
            size_of_val(&question),
        )
    };
}

const MEGABYTE: usize = 1 << 20;
/// How long the user does nothing before a page is cleaned up, and how often it looks.
pub const REST: Duration = Duration::from_secs(5);
/// At most so often if the user only looks at the page. Films bring new pieces all the time.
const SELDOM: Duration = Duration::from_secs(60);

/// Whether it is worth it: for how long the user has done nothing, how long ago the last time was, and
/// how much the page has grown since.
pub fn is_cleanup_due(hidden: bool, rests: Duration, last: Option<Duration>, grown: usize) -> bool {
    if hidden {
        return grown >= 8 * MEGABYTE;
    }
    let is_early = last.is_some_and(|last| last < rests && last < SELDOM);
    rests >= REST && !is_early && grown >= 32 * MEGABYTE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_cleaned_up_when_nobody_waits() {
        let seconds = Duration::from_secs;
        assert!(is_cleanup_due(false, seconds(5), None, 40 * MEGABYTE));
        assert!(!is_cleanup_due(false, seconds(4), None, 40 * MEGABYTE));
        assert!(!is_cleanup_due(false, seconds(5), None, 20 * MEGABYTE));
        assert!(!is_cleanup_due(
            false,
            seconds(99),
            Some(seconds(30)),
            40 * MEGABYTE
        ));
        assert!(is_cleanup_due(
            false,
            seconds(99),
            Some(seconds(60)),
            40 * MEGABYTE
        ));
        // The user did something since.
        assert!(is_cleanup_due(
            false,
            seconds(6),
            Some(seconds(20)),
            40 * MEGABYTE
        ));
        assert!(is_cleanup_due(
            true,
            seconds(0),
            Some(seconds(1)),
            8 * MEGABYTE
        ));
        assert!(!is_cleanup_due(true, seconds(99), None, 7 * MEGABYTE));
    }

    #[test]
    fn empty_pieces_go_back_to_windows() {
        let before = memory();
        assert!(before > 0);
        // Small pieces, of which a few stay everywhere, so that what is empty lies between them.
        let mut pieces: Vec<Vec<u8>> = (0..600_000).map(|_| vec![1; 100]).collect();
        let full = memory();
        assert!(full > before + 50_000_000, "{before} {full}");
        let mut number = 0;
        pieces.retain(|_| {
            number += 1;
            number % 5000 == 0
        });
        give_back_memory();
        let after = memory();
        assert!(after < before + 45_000_000, "{before} {full} {after}");
    }
}
