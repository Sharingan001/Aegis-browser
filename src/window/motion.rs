//! How things move: every duration and curve of the window is here. All of them follow the
//! setting "Animations", because `theme::apply` sets the time they start from to zero.
//!
//! What goes from one state or place to another hangs on a spring that never swings over its
//! goal ([`state`], [`open`], [`slide`], [`glide`], [`follow`]). It begins and ends softly, and
//! keeps its speed when the goal changes on the way, so nothing jumps when the user changes
//! their mind. What takes the place of something else comes in ([`arrive`]), and what stands
//! below comes a little later ([`cascade`]). What is pressed gives way ([`press`]). Nothing
//! waits for an animation to end: everything can be clicked where it will be.

use std::f32::consts::TAU;
use std::hash::Hash;

use egui::emath::{TSTransform, easing};
use egui::epaint::TextShape;
use egui::epaint::shape_transform::adjust_colors;
use egui::layers::ShapeIdx;
use egui::{Align2, Color32, Context, Id, Rangef, Rect, Shape, Ui, Vec2};

/// How fast a spring is: it has gone 99 of 100 parts after two and a half times its duration.
const STIFF: f32 = 2.6;
/// The durations of what the pointer touches, of menus and panels, and of what goes a long way,
/// in parts of the duration that `theme::apply` sets.
const QUICK: f32 = 0.6;
const USUAL: f32 = 0.9;
const LONG: f32 = 1.25;
/// The same for what opens beside the page. Nobody should wait for it.
const ASIDE: f32 = 1.05;
/// How long one thing takes to arrive, in the same parts.
const ARRIVES: f32 = 2.0;
/// How much later than the first thing the last one begins to arrive, in parts of its way.
const LATER: f32 = 0.7;
/// Whatever is further below than this does not come even later.
const REACH: f32 = 520.0;
/// How far below its place something begins that arrives.
pub(super) const RISE: Vec2 = Vec2::new(0.0, 14.0);
/// The same for lists at the left edge.
pub(super) const FROM_LEFT: Vec2 = Vec2::new(-14.0, 0.0);
/// Nothing jumps further than this many seconds in one frame, however long that took.
const STEP: f32 = 1.0 / 30.0;

/// A number on its way.
#[derive(Clone, Copy, Default)]
struct Moving {
    at: f32,
    speed: f32,
    frame: u64,
}

/// Brings a number to `goal`, a part of the way in each frame. It begins at `start`, jumps
/// where animations are off, and rests once it is `near` its goal.
fn spring(ctx: &Context, id: Id, start: f32, goal: f32, near: f32, duration: f32) -> f32 {
    let time = ctx.global_style().animation_time * duration;
    let frame = ctx.cumulative_frame_nr();
    let before = ctx.data(|d| d.get_temp::<Moving>(id));
    let mut now = before.unwrap_or(Moving {
        at: start,
        speed: 0.0,
        frame: frame.wrapping_sub(1),
    });
    if time <= 0.0 {
        (now.at, now.speed) = (goal, 0.0);
    } else if now.frame != frame {
        // The exact way of a spring that is damped just enough not to swing.
        let passed = ctx.input(|i| i.stable_dt).min(STEP);
        let stiff = STIFF / time;
        let left = now.at - goal;
        let push = now.speed + stiff * left;
        let fades = (-stiff * passed).exp();
        now.at = goal + (left + push * passed) * fades;
        now.speed = (now.speed - stiff * push * passed) * fades;
        // Its own speed may carry it a little too far when the goal comes back to meet it.
        let over = left * (now.at - goal) < 0.0;
        if over || ((now.at - goal).abs() < near && now.speed.abs() * time < near * 8.0) {
            (now.at, now.speed) = (goal, 0.0);
        }
    }
    now.frame = frame;
    if now.at != goal {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, now));
    now.at
}

/// From 0 to 1 and back.
fn switch(ctx: &Context, id: Id, on: bool, duration: f32) -> f32 {
    let goal = f32::from(u8::from(on));
    spring(ctx, id, goal, goal, 0.004, duration).clamp(0.0, 1.0)
}

/// How far a small state has come, from 0 to 1: hovered, pressed, chosen.
pub(super) fn state(ctx: &Context, id: Id, on: bool) -> f32 {
    // Another one may hang on the same widget, such as that of `egui` itself.
    switch(ctx, id.with("state"), on, QUICK)
}

/// How far something that opens has come, from 0 to 1. It has to be asked while closed, too.
pub(super) fn open(ctx: &Context, name: &str, on: bool) -> f32 {
    switch(ctx, Id::new(name).with("open"), on, USUAL)
}

/// The same for something large, such as the sidebar.
pub(super) fn slide(ctx: &Context, name: &str, on: bool) -> f32 {
    switch(ctx, Id::new(name).with("slide"), on, ASIDE)
}

/// Brings a place or a size to `goal`, which may change on the way. It begins at `start`.
pub(super) fn glide(ctx: &Context, id: Id, start: f32, goal: f32) -> f32 {
    spring(ctx, id, start, goal, 0.3, USUAL)
}

/// Where something that glides is now, if it ever did.
pub(super) fn place(ctx: &Context, id: Id) -> Option<f32> {
    ctx.data(|d| d.get_temp::<Moving>(id)).map(|m| m.at)
}

/// Puts something that glides where the pointer holds it.
pub(super) fn put(ctx: &Context, id: Id, at: f32) {
    let frame = ctx.cumulative_frame_nr();
    let held = Moving {
        at,
        speed: 0.0,
        frame,
    };
    ctx.data_mut(|d| d.insert_temp(id, held));
}

/// Brings both ends of a line to those of `goal`. The end in front goes faster, so the line
/// grows a little on its way and shows where it is going.
pub(super) fn follow(ctx: &Context, id: Id, goal: Rangef) -> Rangef {
    let (low, high) = (id.with("low"), id.with("high"));
    let back = place(ctx, low).is_some_and(|now| goal.min < now);
    let (first, last) = if back { (QUICK, LONG) } else { (LONG, QUICK) };
    Rangef::new(
        spring(ctx, low, goal.min, goal.min, 0.3, first),
        spring(ctx, high, goal.max, goal.max, 0.3, last),
    )
}

/// Keeps both ends of such a line where the pointer holds it.
pub(super) fn hold(ctx: &Context, id: Id, at: Rangef) {
    put(ctx, id.with("low"), at.min);
    put(ctx, id.with("high"), at.max);
}

/// Lets [`follow`] begin anew, right at its next goal.
pub(super) fn forget(ctx: &Context, id: Id) {
    ctx.data_mut(|d| {
        d.remove_temp::<Moving>(id.with("low"));
        d.remove_temp::<Moving>(id.with("high"));
    });
}

#[derive(Clone, Copy)]
struct Arrival {
    what: Id,
    frame: u64,
    way: f32,
}

/// The time since something took the place of something else, in parts of the time that one
/// thing takes to arrive, and not more than `end`. It begins again when `what` changes, and
/// after a frame that did not ask for it.
fn since(ctx: &Context, id: Id, what: Id, end: f32) -> f32 {
    let time = ctx.global_style().animation_time * ARRIVES;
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
        now.way = end;
    } else if now.frame != frame {
        now.way += ctx.input(|i| i.stable_dt).min(STEP) / time;
    }
    (now.way, now.frame) = (now.way.min(end), frame);
    if now.way < end {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, now));
    now.way
}

/// Lets everything that `ui` draws from here on fade in. For something small with this name
/// that shows `what`.
pub(super) fn arrive(ui: &mut Ui, name: &str, what: impl Hash) {
    let way = since(ui.ctx(), Id::new(name), Id::new(what), 1.0);
    ui.multiply_opacity(easing::cubic_out(way).max(0.05));
}

/// How far something has come since it appeared, from 0 to 1. Lists and hints of `egui` fade in
/// this fast, too. Ask only while it is there.
pub(super) fn appeared(ctx: &Context, id: Id) -> f32 {
    easing::cubic_out(since(ctx, id, id, 1.0))
}

/// How far something is that stands `below` the first thing, `way` after that began.
fn part(way: f32, below: f32) -> f32 {
    let late = LATER * (below / REACH).clamp(0.0, 1.0);
    easing::cubic_out((way - late).clamp(0.0, 1.0))
}

/// Lets what `add` draws come in from a little further away, the upper things first. For a page
/// or a list with this name that shows `what`. Only the picture moves. Everything has its place
/// from the first frame on, for the pointer and for screen readers.
pub(super) fn cascade<T>(
    ui: &mut Ui,
    name: &str,
    what: impl Hash,
    from: Vec2,
    add: impl FnOnce(&mut Ui) -> T,
) -> T {
    let ctx = ui.ctx().clone();
    let end = 1.0 + LATER;
    let way = since(&ctx, Id::new(name), Id::new(what), end);
    if way >= end {
        return add(ui);
    }
    let (top, first) = (ui.cursor().min.y, next(ui));
    let result = add(ui);
    change(ui, first, |shape| {
        let place = shape.visual_bounding_rect();
        if place.is_finite() {
            let shown = part(way, place.min.y - top);
            shape.translate(from * (1.0 - shown));
            fade(shape, shown);
        }
    });
    result
}

fn fade(shape: &mut Shape, shown: f32) {
    if let Shape::Text(text) = shape {
        text.opacity_factor *= shown;
    } else {
        adjust_colors(shape, move |color| {
            if *color != Color32::PLACEHOLDER {
                *color = color.gamma_multiply(shown);
            }
        });
    }
}

/// The place of the next thing that `ui` draws, for what changes it afterwards.
pub(super) fn next(ui: &Ui) -> ShapeIdx {
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|g| g.entry(layer).next_idx())
}

/// Changes everything that `ui` drew since `first`.
fn change(ui: &Ui, first: ShapeIdx, change: impl Fn(&mut Shape)) {
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        for index in first.0..list.next_idx().0 {
            list.mutate_shape(ShapeIdx(index), |s| change(&mut s.shape));
        }
    });
}

/// Makes what was drawn in `area` since `first` a little smaller while it is `held`, from 0 to
/// 1. It gives way by the same few points, whether it is a small icon or a long row.
pub(super) fn press(ui: &Ui, first: ShapeIdx, area: Rect, held: f32) {
    if held <= 0.0 || !is_on(ui.ctx()) || !area.is_positive() {
        return;
    }
    let part = 1.0 - held * (2.5 / area.width().max(area.height())).min(0.1);
    let middle = area.center().to_vec2();
    let smaller = TSTransform::new(middle * (1.0 - part), part);
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        list.transform_range(first, list.next_idx(), smaller);
    });
}

/// Turns the icon that was drawn since `first` around its middle. 1 is once around.
pub(super) fn turn(ui: &Ui, first: ShapeIdx, turns: f32) {
    if turns == 0.0 || !is_on(ui.ctx()) {
        return;
    }
    change(ui, first, |shape| {
        if let Shape::Text(text) = shape {
            let turned = TextShape::clone(text);
            *shape = turned
                .with_angle_and_anchor(TAU * turns, Align2::CENTER_CENTER)
                .into();
        }
    });
}

/// Whether anything may move at all.
pub(super) fn is_on(ctx: &Context) -> bool {
    ctx.global_style().animation_time > 0.0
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
        assert!(half > 5.0 && half < 95.0, "{half}");
        assert_eq!(frame(false, 40.0).0, 40.0);
        for _ in 0..30 {
            frame(true, 40.0);
        }
        assert!(!frame(true, 40.0).1, "it must not draw while nothing moves");
    }

    #[test]
    fn nothing_jumps_when_the_goal_changes_on_the_way() {
        // The user opens and closes something again and again, at any moment.
        for turn in 1..20 {
            let (ctx, mut time) = (Context::default(), 0.0);
            let mut frame = |on| frame(&ctx, &mut time, true, |ctx| slide(ctx, "sidebar", on)).0;
            for _ in 0..5 {
                frame(false);
            }
            let way: Vec<_> = (0..80).map(|n| frame(n / turn % 2 == 0)).collect();
            assert!(way.iter().all(|at| (0.0..=1.0).contains(at)), "{way:?}");
            let steps: Vec<_> = way.windows(2).map(|w| w[1] - w[0]).collect();
            assert!(steps.iter().all(|s| s.abs() < 0.13), "{turn}: {way:?}");
            // Its speed changes softly, too, or it would look as if it hit something.
            let soft = steps.windows(2).all(|s| (s[1] - s[0]).abs() < 0.1);
            assert!(soft, "{turn}: {way:?}");
        }
    }

    #[test]
    fn what_arrives_begins_again_when_it_changes_or_was_away() {
        let (ctx, mut time) = (Context::default(), 0.0);
        let mut frame = |moving, what: Option<&str>| {
            frame(&ctx, &mut time, moving, |ctx| {
                what.map_or(-1.0, |what| {
                    since(ctx, Id::new("a"), Id::new(what), 1.0 + LATER)
                })
            })
        };
        let end = 1.0 + LATER;
        let way = |frame: &mut dyn FnMut() -> (f32, bool)| {
            let way: Vec<_> = (0..28).map(|_| frame()).collect();
            assert!(way[0].0 < 0.1 && way[0].1, "{way:?}");
            assert!(way.windows(2).all(|w| w[1].0 >= w[0].0), "{way:?}");
            assert_eq!(
                way[27],
                (end, false),
                "it must not draw while nothing moves"
            );
        };
        way(&mut || frame(true, Some("settings")));
        way(&mut || frame(true, Some("history")));
        frame(true, None);
        way(&mut || frame(true, Some("history")));
        assert_eq!(frame(false, Some("settings")).0, end);
    }

    #[test]
    fn upper_things_arrive_first_and_all_of_them_arrive() {
        for way in 0..=17 {
            let way = way as f32 / 10.0;
            let all = [0.0, 100.0, 300.0, REACH, 9_000.0].map(|below| part(way, below));
            assert!(all.windows(2).all(|w| w[0] >= w[1]), "{way}: {all:?}");
        }
        assert_eq!(
            [0.0, REACH, 9_000.0].map(|b| part(1.0 + LATER, b)),
            [1.0; 3]
        );
    }

    #[test]
    fn what_opens_slows_down_and_is_there_at_once_without_animations() {
        let (ctx, mut time) = (Context::default(), 0.0);
        let mut frame = |moving, on| frame(&ctx, &mut time, moving, |ctx| open(ctx, "panel", on)).0;
        for _ in 0..5 {
            assert_eq!(frame(true, false), 0.0);
        }
        let way: Vec<_> = (0..26).map(|_| frame(true, true)).collect();
        assert!(way.windows(2).all(|w| w[1] >= w[0]), "{way:?}");
        assert!(way[8] > 0.7 && way[25] == 1.0, "{way:?}");
        assert_eq!(frame(false, false), 0.0);
        assert_eq!(frame(false, true), 1.0);
    }

    #[test]
    fn what_comes_in_has_its_place_from_the_first_frame() {
        let ctx = Context::default();
        let mut places = Vec::new();
        let mut drawn = Vec::new();
        for frame in 0..40 {
            let input = egui::RawInput {
                time: Some(f64::from(frame) / 60.0),
                ..Default::default()
            };
            let output = ctx.run_ui(input, |ui| {
                cascade(ui, "list", 1, FROM_LEFT, |ui| {
                    let (area, _) = ui.allocate_exact_size(Vec2::splat(20.0), egui::Sense::click());
                    ui.painter()
                        .rect_filled(area, 0.0, Color32::from_rgb(1, 2, 3));
                    places.push(area);
                });
            });
            let shapes = output.shapes.iter().map(|s| s.shape.visual_bounding_rect());
            drawn.push(
                shapes
                    .filter(|r| (r.width() - 20.0).abs() < 0.1)
                    .map(|r| r.min.x)
                    .next_back(),
            );
        }
        // Nothing is drawn of it while it cannot be seen.
        let drawn: Vec<_> = drawn.into_iter().flatten().collect();
        assert!(places.windows(2).all(|w| w[0] == w[1]), "{places:?}");
        assert!(drawn.len() > 35, "{drawn:?}");
        assert!(drawn[0] < places[0].min.x - 5.0, "{drawn:?}");
        assert_eq!(drawn.last(), Some(&places[0].min.x));
    }
}
