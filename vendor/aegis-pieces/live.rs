//! What a camera sees now (D-092). The page process gets one picture after the other from the
//! browser, puts it here, and the player shows it. Nobody keeps an old one.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, Weak};
use std::time::Duration;

/// Larger than any camera picture that the browser sends.
const LARGEST: u32 = 4096;

/// A picture in NV12: a light value for each point, then a color for each four.
pub struct Look {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl Look {
    /// Reads what the browser sent: width and height with four bytes each, then the points. It
    /// comes from Aegis, but whatever arrives in a page is checked.
    pub fn read(mut bytes: Vec<u8>) -> Option<Self> {
        let number = |at: usize| {
            let four = bytes.get(at..at + 4)?;
            Some(u32::from_le_bytes(four.try_into().ok()?))
        };
        let (width, height) = (number(0)?, number(4)?);
        let good = |side: u32| side > 0 && side <= LARGEST && side % 2 == 0;
        let points = width as usize * height as usize;
        if !good(width) || !good(height) || bytes.len() != 8 + points / 2 * 3 {
            return None;
        }
        Some(Self {
            width,
            height,
            data: bytes.split_off(8),
        })
    }
}

#[derive(Default)]
struct Now {
    look: Option<Arc<Look>>,
    /// Counts the pictures, so that nobody takes one twice.
    number: u64,
    ended: bool,
}

/// A camera, as the page process knows it.
pub struct Live {
    now: Mutex<Now>,
    changed: Condvar,
    /// The tracks of the page that lead here. The camera goes off with the last of them.
    tracks: AtomicUsize,
    /// The page turned it dark for a while.
    dark: AtomicBool,
}

/// What the player finds.
pub enum Seen {
    New(u64, Arc<Look>),
    Nothing,
    Ended,
}

/// The cameras of this process, by a number that nobody can guess.
static LIVE: LazyLock<Mutex<HashMap<u128, Weak<Live>>>> = LazyLock::new(Mutex::default);

pub fn find(id: u128) -> Option<Arc<Live>> {
    LIVE.lock().unwrap().get(&id)?.upgrade()
}

impl Live {
    pub fn new(id: u128) -> Arc<Self> {
        let live = Arc::new(Self {
            now: Mutex::default(),
            changed: Condvar::new(),
            tracks: AtomicUsize::new(1),
            dark: AtomicBool::new(false),
        });
        let mut all = LIVE.lock().unwrap();
        all.retain(|_, live| live.strong_count() > 0);
        all.insert(id, Arc::downgrade(&live));
        live
    }

    pub fn show(&self, look: Look) {
        let mut now = self.now.lock().unwrap();
        if !now.ended {
            now.number += 1;
            now.look = Some(Arc::new(look));
        }
        drop(now);
        self.changed.notify_all();
    }

    pub fn end(&self) {
        let mut now = self.now.lock().unwrap();
        now.ended = true;
        now.look = None;
        drop(now);
        self.changed.notify_all();
    }

    pub fn has_ended(&self) -> bool {
        self.now.lock().unwrap().ended
    }

    pub fn size(&self) -> Option<(u32, u32)> {
        let now = self.now.lock().unwrap();
        now.look.as_ref().map(|look| (look.width, look.height))
    }

    pub fn add_track(&self) {
        self.tracks.fetch_add(1, Ordering::Relaxed);
    }

    /// Returns whether it was the last one.
    pub fn drop_track(&self) -> bool {
        self.tracks.fetch_sub(1, Ordering::Relaxed) == 1
    }

    pub fn set_dark(&self, dark: bool) {
        self.dark.store(dark, Ordering::Relaxed);
    }

    pub fn is_dark(&self) -> bool {
        self.dark.load(Ordering::Relaxed)
    }

    /// Waits a while for a picture after this number.
    pub fn next(&self, after: u64, longest: Duration) -> Seen {
        let old = |now: &mut Now| !now.ended && now.number <= after;
        let now = self.now.lock().unwrap();
        let (now, _) = self.changed.wait_timeout_while(now, longest, old).unwrap();
        match &now.look {
            _ if now.ended => Seen::Ended,
            Some(look) if now.number > after => Seen::New(now.number, look.clone()),
            _ => Seen::Nothing,
        }
    }
}
