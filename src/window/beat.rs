//! Tells the engine when the screen begins its next picture, so that pages move in step with it
//! (D-067). The engine's own clock asks Windows for 8 ms and gets up to 16.

use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use servo::RefreshDriver;
use windows_sys::Win32::Graphics::Dwm::DwmFlush;

type Begins = Box<dyn Fn() + Send>;

/// The time between two pictures where a page must not learn how fast the screen is.
const EVEN: Duration = Duration::from_micros(16_667);

/// Waits only while something on a page moves.
pub struct Beat(Sender<Begins>);

impl Beat {
    /// With `even`, pages see 60 pictures a second on every screen.
    pub fn new(even: bool) -> Self {
        let (sender, asked) = channel::<Begins>();
        thread::spawn(move || {
            let mut last = Instant::now();
            while let Ok(begins) = asked.recv() {
                // SAFETY: this waits for Windows to show a picture and touches nothing of ours.
                let waited = !even && unsafe { DwmFlush() } >= 0;
                // Without a screen it does not wait, and pages would keep a core busy.
                if !waited || last.elapsed() < Duration::from_millis(1) {
                    thread::sleep(EVEN.saturating_sub(last.elapsed()));
                }
                last = Instant::now();
                begins();
                asked.try_iter().for_each(|begins| begins());
            }
        });
        Self(sender)
    }
}

impl RefreshDriver for Beat {
    fn observe_next_frame(&self, begins: Begins) {
        let _ = self.0.send(begins);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beats_come_when_asked_for_and_hide_the_screen() {
        for even in [true, false] {
            let beat = Beat::new(even);
            let (sender, came) = channel();
            let began = Instant::now();
            for _ in 0..20 {
                let sender = sender.clone();
                beat.observe_next_frame(Box::new(move || {
                    let _ = sender.send(());
                }));
                came.recv_timeout(Duration::from_secs(1)).unwrap();
            }
            // The first one may come at once, and Windows may wake a thread a little early.
            let took = began.elapsed();
            assert!(!even || took >= EVEN * 18, "{took:?}");
            // Nobody asked for more.
            assert!(came.recv_timeout(Duration::from_millis(60)).is_err());
        }
    }
}
