/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 62: a step of the wheel is in the picture that is drawn next. Upstream hands it to
//! WebRender after that picture, and the one after it is drawn without waiting. So each step came
//! one picture late, and every fifth one missed its picture.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};
use webrender::Transaction;
use webrender_api::{Checkpoint, NotificationHandler, NotificationRequest};

/// WebRender needs 0.4 ms, and 1.5 ms if the page brings something new at the same time. What takes
/// longer comes with the next picture, as before. This waits for WebRender only, never for a page.
const LONGEST: Duration = Duration::from_millis(3);
/// Where a page changes much all the time, each step takes longer than this. Waiting would only
/// make the pictures late, so nothing waits until the steps are quick again.
const SLOW: Duration = Duration::from_millis(2);
const QUICK: Duration = Duration::from_millis(1);

/// How many pictures with a new place of the page were drawn, for those who measure it.
pub static SCROLLED_PICTURES: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct Steps {
    /// The number of the last step that WebRender has finished.
    built: u64,
    /// How long it took for the last ones, about five of them.
    usually: Duration,
    slow: bool,
}

impl Steps {
    fn finished(&mut self, step: u64, took: Duration) {
        self.built = self.built.max(step);
        self.usually = (self.usually * 4 + took) / 5;
        self.slow = self.usually > if self.slow { QUICK } else { SLOW };
    }
}

#[derive(Default)]
pub(crate) struct ScrollSteps {
    steps: Arc<(Mutex<Steps>, Condvar)>,
    sent: u64,
    drawn: u64,
}

struct Built {
    steps: Arc<(Mutex<Steps>, Condvar)>,
    step: u64,
    sent: Instant,
}

impl NotificationHandler for Built {
    fn notify(&self, _: Checkpoint) {
        self.steps.0.lock().finished(self.step, self.sent.elapsed());
        self.steps.1.notify_one();
    }
}

impl ScrollSteps {
    pub(crate) fn sent_with(&mut self, transaction: &mut Transaction) {
        self.sent += 1;
        transaction.notify(NotificationRequest::new(
            Checkpoint::FrameBuilt,
            Box::new(Built {
                steps: self.steps.clone(),
                step: self.sent,
                sent: Instant::now(),
            }),
        ));
    }

    /// To be called right before a picture is drawn.
    pub(crate) fn wait(&mut self) {
        let mut steps = self.steps.0.lock();
        if !steps.slow {
            let sent = self.sent;
            self.steps
                .1
                .wait_while_for(&mut steps, |steps| steps.built < sent, LONGEST);
        }
        if steps.built > self.drawn {
            self.drawn = steps.built;
            SCROLLED_PICTURES.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_only_while_steps_are_quick() {
        let ms = Duration::from_micros;
        let mut steps = Steps::default();
        // One slow step does not count.
        steps.finished(1, ms(400));
        steps.finished(2, ms(8_000));
        assert!(!steps.slow);
        (3..20).for_each(|step| steps.finished(step, ms(5_000)));
        assert!(steps.slow);
        // Neither does a quick one, and it does not change its mind all the time.
        (20..30).for_each(|step| steps.finished(step, ms(1_500)));
        assert!(steps.slow);
        (30..45).for_each(|step| steps.finished(step, ms(400)));
        assert!(!steps.slow);
        // They can end in another order.
        steps.finished(12, ms(400));
        assert_eq!(steps.built, 44);
    }
}
