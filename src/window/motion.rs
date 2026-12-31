//! How things move: every duration and curve of the window is here. All of them follow the
//! setting "Animations", because `theme::apply` sets the time they start from to zero.
//!
//! Four kinds are enough. What the pointer touches answers at once and fades ([`state`]).
//! What opens takes a little longer and slows down at the end ([`open`]). So does a page or a
//! list that takes the place of another ([`arrive`]). What has a place goes there from wherever
//! it is ([`glide`]), so it can change its mind on the way. Lists and hints of `egui` fade in
//! by themselves. Nothing bounces, and nothing waits for an animation to end.

use std::hash::Hash;

use egui::emath::easing;
use egui::{Context, Id, Ui};

/// Panels, menus and lists take this many times as long as a button.
const LONGER: f32 = 1.5;
/// How far below its place something begins that arrives.
const RISE: f32 = 10.0;
/// Nothing jumps further than this many seconds in one frame, however long that took.
const STEP: f32 = 1.0 / 30.0;

/// How far a small state has come, from 0 to 1: hovered, pressed, chosen.
pub(super) fn state(ctx: &Context, id: Id, on: bool) -> f32 {
    ctx.animate_bool_with_easing(id, on, easing::quadratic_out)
}

/// How far something that opens has come, from 0 to 1. It has to be asked while closed, too.
pub(super) fn open(ctx: &Context, name: &str, on: bool) -> f32 {
    let time = ctx.global_style().animation_time * LONGER;
    ctx.animate_bool_with_time_and_easing(Id::new(name), on, time, easing::cubic_out)
}

#[derive(Clone, Copy)]
struct Arrival {
    what: Id,
    frame: u64,
    way: f32,
}

/// How far something has come that took the place of something else, from 0 to 1. It begins
/// again when `what` changes, and after a frame that did not ask for it.
fn arrived(ctx: &Context, id: Id, what: Id) -> f32 {
    let time = ctx.global_style().animation_time * LONGER;
    let frame = ctx.cumulative_frame_nr();
    let new = Arrival {
        what,
        frame,
        way: 0.0,
    };
    let before = ctx.data(|d| d.get_temp::<Arrival>(id));
    let before = before.filter(|b| b.what == what && b.frame + 1 >= frame);
    let mut now = before.unwrap_or(new);
    if time <= 0.0 {
        now.way = 1.0;
    } else if now.frame != frame {
        now.way += ctx.input(|i| i.stable_dt).min(STEP) / time;
    }
    (now.way, now.frame) = (now.way.min(1.0), frame);
    if now.way < 1.0 {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, now));
    easing::cubic_out(now.way)
}

/// Lets everything that `ui` draws from here on fade in, and says how far it still is below its
/// place. For a page or a list with this name that shows `what`.
pub(super) fn arrive(ui: &mut Ui, name: &str, what: impl Hash) -> f32 {
    let shown = arrived(ui.ctx(), Id::new(name), Id::new(what));
    ui.multiply_opacity(shown.max(0.05));
    RISE * (1.0 - shown)
}

/// How far something has come since it appeared, from 0 to 1. Lists and hints of `egui` fade in
/// this fast, too. Ask only while it is there.
pub(super) fn appeared(ctx: &Context, id: Id) -> f32 {
    arrived(ctx, id, id)
}

/// Whether anything may move at all.
pub(super) fn is_on(ctx: &Context) -> bool {
    ctx.global_style().animation_time > 0.0
}

/// Brings a number to `goal`, a part of the way in each frame, so that the goal may change on
/// the way. It begins at `start`, and jumps where animations are off.
pub(super) fn glide(ctx: &Context, id: Id, start: f32, goal: f32) -> f32 {
    let time = ctx.global_style().animation_time;
    let before = ctx.data(|d| d.get_temp(id)).unwrap_or(start);
    let mut now = goal;
    if time > 0.0 {
        let passed = ctx.input(|i| i.stable_dt).min(0.1);
        now += (before - goal) * (-2.0 * passed / time).exp();
        if (now - goal).abs() < 0.5 {
            now = goal;
        } else {
            ctx.request_repaint();
        }
    }
    ctx.data_mut(|d| d.insert_temp(id, now));
    now
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs one frame of 1/60 second. Returns the number, and whether another frame is due.
    fn frame(
        ctx: &Context,
        time: &mut f64,
        moving: bool,
        ask: impl Fn(&Context) -> f32,
    ) -> (f32, bool) {
        ctx.all_styles_mut(|s| s.animation_time = if moving { 0.12 } else { 0.0 });
        *time += 1.0 / 60.0;
        let input = egui::RawInput {
            time: Some(*time),
            ..Default::default()
        };
        let mut now = 0.0;
        let output = ctx.run_ui(input, |ui| now = ask(ui.ctx()));
        let next = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        (now, next.is_zero())
    }

    #[test]
    fn things_glide_to_their_place_and_then_rest() {
        let (ctx, mut time) = (Context::default(), 0.0);
        let mut frame = |moving, goal| {
            frame(&ctx, &mut time, moving, |ctx| {
                glide(ctx, Id::new("a"), 0.0, goal)
            })
        };
        // A new style or a first frame asks for one more frame by itself.
        for _ in 0..5 {
            assert_eq!(frame(true, 0.0).0, 0.0);
        }
        let mut before = 0.0;
        let mut frames = 0;
        while before < 100.0 {
            let (now, again) = frame(true, 100.0);
            assert!(now > before && now <= 100.0, "{before} to {now}");
            assert!(again || now == 100.0, "stopped at {now}");
            (before, frames) = (now, frames + 1);
        }
        assert!((10..=30).contains(&frames), "{frames} frames");
        // The goal may change on the way.
        let half = (0..4).map(|_| frame(true, 0.0).0).last().unwrap();
        assert!(half > 5.0 && half < 95.0 && frame(true, 100.0).0 > half);
        assert_eq!(frame(false, 40.0).0, 40.0);
        for _ in 0..30 {
            frame(true, 40.0);
        }
        assert!(!frame(true, 40.0).1, "it must not draw while nothing moves");
    }

    #[test]
    fn what_arrives_begins_again_when_it_changes_or_was_away() {
        let (ctx, mut time) = (Context::default(), 0.0);
        let mut frame = |moving, what: Option<&str>| {
            frame(&ctx, &mut time, moving, |ctx| {
                what.map_or(-1.0, |what| arrived(ctx, Id::new("a"), Id::new(what)))
            })
        };
        let way = |frame: &mut dyn FnMut() -> (f32, bool)| -> Vec<_> {
            let way: Vec<_> = (0..14).map(|_| frame()).collect();
            assert!(way[0].0 < 0.1 && way[0].1, "{way:?}");
            assert!(way.windows(2).all(|w| w[1].0 >= w[0].0), "{way:?}");
            assert_eq!(
                way[13],
                (1.0, false),
                "it must not draw while nothing moves"
            );
            way
        };
        way(&mut || frame(true, Some("settings")));
        way(&mut || frame(true, Some("history")));
        frame(true, None);
        way(&mut || frame(true, Some("history")));
        assert_eq!(frame(false, Some("settings")).0, 1.0);
    }

    #[test]
    fn what_opens_slows_down_and_is_there_at_once_without_animations() {
        let (ctx, mut time) = (Context::default(), 0.0);
        let mut frame = |moving, on| frame(&ctx, &mut time, moving, |ctx| open(ctx, "panel", on)).0;
        for _ in 0..5 {
            assert_eq!(frame(true, false), 0.0);
        }
        let way: Vec<_> = (0..14).map(|_| frame(true, true)).collect();
        assert!(way.windows(2).all(|w| w[1] >= w[0]), "{way:?}");
        assert!(way[5] > 0.6 && way[13] == 1.0, "{way:?}");
        assert_eq!(frame(false, false), 0.0);
        assert_eq!(frame(false, true), 1.0);
    }
}
