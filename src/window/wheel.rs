//! What a turn of the wheel or a movement of two fingers means for a page. Windows tells of both
//! with the same messages: a wheel turns by whole steps, a touchpad sends many small parts of one.

use std::cell::Cell;
use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};

use crate::system;

/// The beginning of a `MSG`. The time and the place of the mouse follow.
#[repr(C)]
struct Message {
    window: HWND,
    what: u32,
    wparam: WPARAM,
    lparam: LPARAM,
}

const WM_MOUSEWHEEL: u32 = 0x020a;

/// How far one of the lines goes that Windows counts for each step, in CSS pixels. Three are
/// usual, which makes 100 pixels, as in other browsers.
const LINE: f64 = 100.0 / 3.0;
/// Whoever chose whole pages in Windows gets this many lines, so that no text is left out.
const PAGE: u32 = 21;
/// Without another step for this long, the next one begins a new movement.
const REST: Duration = Duration::from_millis(250);
/// Seconds in which most of the way is covered. The steps of a touchpad are small, so gliding only
/// fills the pictures between them. More would make the page trail behind the fingers.
const WHEEL_TIME: f64 = 0.06;
const TOUCHPAD_TIME: f64 = 0.02;
/// How much larger the page gets with each step while two fingers move apart.
const PINCH: f64 = 0.9;

thread_local! {
    /// Windows says that Control belongs to the last turn. For two fingers that move apart it says
    /// so without anybody pressing a key.
    static WITH_CONTROL: Cell<bool> = const { Cell::new(false) };
}

/// Sees each message before the window does. What `winit` makes of it lacks the Control key.
pub(super) fn see_message(message: *const c_void) -> bool {
    const MK_CONTROL: usize = 0x0008;
    // SAFETY: `winit` hands over a pointer to a message that lives until this returns.
    let message = unsafe { &*message.cast::<Message>() };
    if message.what == WM_MOUSEWHEEL {
        WITH_CONTROL.set(message.wparam & MK_CONTROL != 0);
    }
    false
}

pub(super) fn with_control() -> bool {
    WITH_CONTROL.get()
}

/// How far a step goes that Windows counts as so many lines, in CSS pixels.
fn worth(lines: u32) -> f64 {
    f64::from(if lines == u32::MAX {
        PAGE
    } else {
        lines.min(100)
    }) * LINE
}

/// How far lists of the interface go with each step.
pub(super) fn points_each_step() -> f32 {
    worth(system::lines_each_step().1) as f32
}

/// A movement: steps that follow each other without a rest.
#[derive(Default)]
pub(super) struct Movement {
    last: Option<Instant>,
    /// It is made of parts of steps, so it is a touchpad or a very fine wheel.
    pub fine: bool,
    /// How far it went to the side and up or down.
    way: (f64, f64),
    /// What one step is worth, in CSS pixels, read when it began.
    worth: (f64, f64),
}

impl Movement {
    /// Takes the next step. Returns how far the page goes, in CSS pixels. A page can measure that,
    /// so with `usual` it does not depend on the settings of Windows.
    pub fn step(&mut self, now: Instant, x: f64, y: f64, usual: bool) -> (f64, f64) {
        if self.last.is_none_or(|last| now - last > REST) {
            let (across, down) = if usual {
                (3, 3)
            } else {
                system::lines_each_step()
            };
            *self = Self {
                worth: (worth(across), worth(down)),
                ..Self::default()
            };
        }
        self.last = Some(now);
        let is_part = |step: f64| (step - step.round()).abs() > 0.001;
        self.fine |= is_part(x) || is_part(y);
        self.way = (self.way.0 + x.abs(), self.way.1 + y.abs());
        let (mut x, mut y) = (x * self.worth.0, y * self.worth.1);
        // Fingers are never quite straight. A page must not slip aside while somebody reads down.
        if self.fine && self.way.1 > 2.0 * self.way.0 {
            x = 0.0;
        } else if self.fine && self.way.0 > 2.0 * self.way.1 {
            y = 0.0;
        }
        (x, y)
    }

    /// Which part of the way that is left belongs into a picture so many seconds after the last.
    pub fn part(&self, passed: f64) -> f64 {
        let time = if self.fine { TOUCHPAD_TIME } else { WHEEL_TIME };
        1.0 - (-passed / time).exp()
    }
}

/// How much larger the page gets.
pub(super) fn magnified(steps: f64) -> f32 {
    (steps * PINCH).exp() as f32
}

/// Turning the wheel the other way stops the page first, instead of only slowing it.
pub(super) fn add_turn(left: f64, turn: f64) -> f64 {
    if left * turn < 0.0 { turn } else { left + turn }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A movement of these steps, 8 ms after each other. Returns the way and whether it was fine.
    fn moved(steps: &[(f64, f64)]) -> ((f64, f64), bool) {
        let mut movement = Movement::default();
        let mut now = Instant::now();
        let mut way = (0.0, 0.0);
        for (x, y) in steps {
            let (dx, dy) = movement.step(now, *x, *y, true);
            way = (way.0 + dx, way.1 + dy);
            now += Duration::from_millis(8);
        }
        (way, movement.fine)
    }

    #[test]
    fn the_choice_in_windows_counts() {
        assert_eq!(worth(3).round(), 100.0);
        assert_eq!(worth(6).round(), 200.0);
        assert_eq!(worth(0), 0.0);
        // A whole page, but never one of nonsense.
        assert!((600.0..800.0).contains(&worth(u32::MAX)));
        assert!(worth(1_000_000) < 4000.0);
    }

    #[test]
    fn a_touchpad_is_told_from_a_wheel() {
        let near = |a: f64, b: f64| (a - b).abs() < 0.01;
        let (way, fine) = moved(&[(0.0, -1.0), (0.0, -2.0)]);
        assert!(near(way.1, -300.0) && !fine, "{way:?}");
        // Many small steps go as far as the wheel does with the same sum.
        let (way, fine) = moved(&[(0.0, -0.05); 60]);
        assert!(near(way.1, -300.0) && fine, "{way:?}");
        // A strong push can look like a step of a wheel, and still belongs to the fingers.
        assert!(moved(&[(0.0, -0.3), (0.0, -1.0)]).1);
        let mut movement = Movement::default();
        let now = Instant::now();
        movement.step(now, 0.0, -0.3, true);
        movement.step(now + REST * 2, 0.0, -1.0, true);
        assert!(!movement.fine, "a wheel after a touchpad");
        assert!(movement.part(0.006) < 0.12);
        movement.fine = true;
        assert!(movement.part(0.006) > 0.25, "the page trails behind");
    }

    #[test]
    fn slanted_fingers_move_a_page_straight() {
        let (way, _) = moved(&[(0.02, -0.2); 10]);
        assert!(way.0 == 0.0 && way.1 < -150.0, "{way:?}");
        let (way, _) = moved(&[(0.2, 0.02); 10]);
        assert!(way.0 > 150.0 && way.1 == 0.0, "{way:?}");
        // Whoever moves aslant on purpose gets both.
        let (way, _) = moved(&[(0.1, 0.1); 10]);
        assert!(way.0 > 50.0 && way.1 > 50.0, "{way:?}");
        // A wheel that tilts has no fingers.
        assert!(moved(&[(1.0, 0.0), (0.0, -3.0)]).0.0 > 50.0);
    }

    #[test]
    fn two_fingers_enlarge_a_page_evenly() {
        let small = magnified(0.05);
        assert!(small > 1.0 && small < 1.06, "{small}");
        // Many small steps are as much as a large one, and back is back.
        assert!((small.powi(20) - magnified(1.0)).abs() < 0.01);
        assert!((magnified(0.4) * magnified(-0.4) - 1.0).abs() < 0.001);
    }

    #[test]
    fn turning_the_wheel_back_stops_the_page_first() {
        assert_eq!(add_turn(100.0, 76.0), 176.0);
        assert_eq!(add_turn(100.0, -76.0), -76.0);
        assert_eq!(add_turn(0.0, 76.0), 76.0);
    }
}
