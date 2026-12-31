//! Glass: menus, panels and messages show a blurred part of what lies below them.
//!
//! The picture of the page is on the graphics card already. Only the part behind something that
//! floats is made smaller there, blurred and drawn again, and only in frames that show such a
//! thing. How much comes through is limited ([`theme::glass`]), so that text above any page can
//! be read. The page never learns of it.

use std::cell::RefCell;
use std::sync::Arc;

use egui::layers::ShapeIdx;
use egui::{Context, LayerId, Order, PaintCallback, PaintCallbackInfo, Rect, Shape};
use egui_glow::glow::{self, HasContext};
use egui_glow::{CallbackFn, Painter};

use super::motion;
use crate::theme::{self, size};

/// Half, quarter and eighth of the size: small enough for a wide blur with few steps.
const STEPS: usize = 3;
/// How many pixels around a surface count for its blur.
const AROUND: i32 = 24;

const CORNERS: &str = "#version 300 es
void main() {
    vec2 at = vec2(gl_VertexID & 1, gl_VertexID >> 1);
    gl_Position = vec4(at * 2.0 - 1.0, 0.0, 1.0);
}";

const BLUR: &str = "#version 300 es
precision highp float;
uniform sampler2D page;
uniform vec4 place;  // left, bottom, right, top in pixels
uniform vec4 source; // the corner of the copy, and the size of a pixel in it
uniform vec2 most;   // where the copy ends
uniform vec2 limits; // the darkest and the lightest that comes through
uniform float round;
uniform float shown;
out vec4 color;
void main() {
    vec2 at = gl_FragCoord.xy;
    vec2 half_size = (place.zw - place.xy) * 0.5;
    vec2 away = abs(at - place.xy - half_size) - half_size + round;
    float edge = length(max(away, 0.0)) + min(max(away.x, away.y), 0.0) - round;
    float inside = clamp(0.5 - edge, 0.0, 1.0) * shown;
    vec2 middle = (at - source.xy) * source.zw;
    vec3 sum = vec3(0.0);
    float whole = 0.0;
    for (int x = -3; x <= 3; x++) {
        for (int y = -3; y <= 3; y++) {
            float part = exp(-float(x * x + y * y) / 6.0);
            sum += part * texture(page, clamp(middle + vec2(x, y) * 8.0 * source.zw, vec2(0.0), most)).rgb;
            whole += part;
        }
    }
    vec3 seen = mix(vec3(limits.x), vec3(limits.y), sum / whole);
    color = vec4(seen, 1.0) * inside;
}";

/// What lies on the graphics card.
struct Tools {
    program: glow::Program,
    /// OpenGL wants one, though the corners need no data.
    nothing: glow::VertexArray,
    copies: [(glow::Framebuffer, glow::Texture); STEPS],
    /// The size of the first copy.
    space: (i32, i32),
}

#[derive(Default)]
struct State {
    tools: Option<Tools>,
    /// This graphics card or its driver cannot do it.
    failed: bool,
    /// The part of the window that was copied last: left, bottom, right and top.
    copied: [i32; 4],
}

thread_local! {
    /// One window has one thread, and the callbacks run there, too.
    static STATE: RefCell<State> = RefCell::default();
}

/// Whether this computer can draw it. Known only after the first time.
pub(super) fn works() -> bool {
    STATE.with_borrow(|state| !state.failed)
}

/// A surface that floats, with room for what lies under it.
pub(super) struct Room {
    layer: LayerId,
    first: ShapeIdx,
}

/// How many surfaces are remembered after they closed.
const KNOWN: usize = 64;

/// Keeps a place below everything that floats, or did before and may come back in this frame. A
/// new one has no place yet, but `egui` hides its first frame. Call it before drawing.
pub(super) fn reserve(ctx: &Context) -> Vec<Room> {
    let id = egui::Id::new("floated before");
    let mut layers: Vec<LayerId> = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    let now = ctx.memory(|m| m.areas().visible_layer_ids());
    let floats = |l: &LayerId| matches!(l.order, Order::Foreground | Order::Tooltip);
    layers.retain(|l| !now.contains(l));
    layers.extend(now.into_iter().filter(floats));
    layers.drain(..layers.len().saturating_sub(KNOWN));
    ctx.data_mut(|d| d.insert_temp(id, layers.clone()));
    let room = |layer| {
        let painter = ctx.layer_painter(layer);
        let first = painter.add(Shape::Noop);
        painter.add(Shape::Noop);
        painter.add(Shape::Noop);
        Room { layer, first }
    };
    layers.into_iter().map(room).collect()
}

/// Where to say that something which floats is a part of what lies below it.
pub(super) fn grows_out(floats: egui::Id) -> egui::Id {
    floats.with("grows out")
}

/// Puts the glass below what is there. Call it when everything is drawn.
pub(super) fn fill(ctx: &Context, rooms: Vec<Room>) {
    for Room { layer, first } in rooms {
        let next = ctx.graphics(|g| g.get(layer).map_or(0, |list| list.next_idx().0));
        let area = ctx.memory(|m| m.area_rect(layer.id));
        // What is a part of something else has no glass and no shadow of its own.
        if ctx.data(|d| d.get_temp(grows_out(layer.id))) == Some(true) {
            continue;
        }
        // It may have closed in this frame.
        let Some(area) = area.filter(|a| next > first.0 + 3 && a.is_positive()) else {
            continue;
        };
        let shown = motion::appeared(ctx, layer.id.with("glass"));
        let painter = ctx.layer_painter(layer);
        let at = |step: usize| ShapeIdx(first.0 + step);
        // The page is copied before the shadow falls on it.
        painter.set(at(0), callback(area, |info, painter| copy(&info, painter)));
        let mut shadow = theme::shadow();
        shadow.color = shadow.color.gamma_multiply(shown);
        painter.set(at(1), shadow.as_shape(area, size::ROUND_LARGE));
        let limits = theme::glass();
        let draw = move |info: PaintCallbackInfo, painter: &Painter| {
            draw(&info, painter, limits, shown);
        };
        painter.set(at(2), callback(area, draw));
    }
}

fn callback(
    rect: Rect,
    does: impl Fn(PaintCallbackInfo, &Painter) + Send + Sync + 'static,
) -> Shape {
    let callback = Arc::new(CallbackFn::new(does));
    Shape::Callback(PaintCallback { rect, callback })
}

/// Copies the part of the window behind a surface, and makes it smaller three times.
fn copy(info: &PaintCallbackInfo, painter: &Painter) {
    let gl = painter.gl();
    let [wide, high] = info.screen_size_px.map(|n| n as i32);
    let place = info.viewport_in_pixels();
    // Whole blocks of the smallest copy, so that nothing trembles when a menu glides.
    let block = 1 << STEPS;
    let left = (place.left_px - AROUND).max(0) / block * block;
    let bottom = (place.from_bottom_px - AROUND).max(0) / block * block;
    let right = (place.left_px + place.width_px + AROUND).min(wide);
    let top = (place.from_bottom_px + place.height_px + AROUND).min(high);
    if right <= left || top <= bottom {
        return;
    }
    STATE.with_borrow_mut(|state| {
        let space = ((wide + 1) / 2, (high + 1) / 2);
        if state.failed || !ready(state, gl, space) {
            return;
        }
        let Some(tools) = &state.tools else { return };
        state.copied = [left, bottom, right, top];
        // SAFETY: `ready` made every object here with this context, which is current while the
        // interface is drawn. What egui needs afterwards is put back.
        unsafe {
            let window = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            gl.disable(glow::SCISSOR_TEST);
            let mut from = (window, [left, bottom, right, top]);
            for (step, (target, _)) in tools.copies.iter().enumerate() {
                let part = 2 << step;
                let to = [
                    0,
                    0,
                    ((right - left) / part).max(1),
                    ((top - bottom) / part).max(1),
                ];
                gl.bind_framebuffer(glow::READ_FRAMEBUFFER, from.0);
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(*target));
                let [x0, y0, x1, y1] = from.1;
                gl.blit_framebuffer(
                    x0,
                    y0,
                    x1,
                    y1,
                    to[0],
                    to[1],
                    to[2],
                    to[3],
                    glow::COLOR_BUFFER_BIT,
                    glow::LINEAR,
                );
                from = (Some(*target), to);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, window);
            gl.enable(glow::SCISSOR_TEST);
        }
    });
}

/// Draws the copy, blurred, with the round corners of the surface.
fn draw(info: &PaintCallbackInfo, painter: &Painter, limits: [f32; 2], shown: f32) {
    let gl = painter.gl();
    let place = info.viewport_in_pixels();
    let round = size::ROUND_LARGE * info.pixels_per_point;
    STATE.with_borrow(|state| {
        let Some(tools) = &state.tools else { return };
        let [left, bottom, right, top] = state.copied;
        let (wide, high) = tools.space;
        // SAFETY: as in `copy`.
        unsafe {
            gl.use_program(Some(tools.program));
            gl.bind_vertex_array(Some(tools.nothing));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(tools.copies[STEPS - 1].1));
            let name = |name| gl.get_uniform_location(tools.program, name);
            let edges = [
                place.left_px,
                place.from_bottom_px,
                place.left_px + place.width_px,
                place.from_bottom_px + place.height_px,
            ];
            let [x0, y0, x1, y1] = edges.map(|n| n as f32);
            gl.uniform_4_f32(name("place").as_ref(), x0, y0, x1, y1);
            // How much of the smallest copy a pixel of the window takes.
            let last = STEPS - 1;
            let pixel = |all: i32| 1.0 / ((all >> last).max(1) << STEPS) as f32;
            let (across, up) = (pixel(wide), pixel(high));
            let source = name("source");
            gl.uniform_4_f32(source.as_ref(), left as f32, bottom as f32, across, up);
            // Half a pixel of the copy less, or what was there before would mix in.
            let half = (1 << last) as f32;
            gl.uniform_2_f32(
                name("most").as_ref(),
                ((right - left) as f32 - half) * across,
                ((top - bottom) as f32 - half) * up,
            );
            gl.uniform_2_f32(name("limits").as_ref(), limits[0], limits[1]);
            gl.uniform_1_f32(name("round").as_ref(), round);
            gl.uniform_1_f32(name("shown").as_ref(), shown);
            gl.uniform_1_i32(name("page").as_ref(), 0);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            gl.bind_vertex_array(None);
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
    });
}

/// Makes the tools the first time, and new copies when the window has another size.
fn ready(state: &mut State, gl: &glow::Context, space: (i32, i32)) -> bool {
    if state.tools.as_ref().is_some_and(|t| t.space == space) {
        return true;
    }
    // SAFETY: the context is current. Objects of the size before are deleted only here, and
    // nothing refers to them any more.
    unsafe {
        let (program, nothing) = match state.tools.take() {
            Some(old) => {
                for (target, texture) in old.copies {
                    gl.delete_framebuffer(target);
                    gl.delete_texture(texture);
                }
                (Ok(old.program), Ok(old.nothing))
            }
            None => (program(gl), gl.create_vertex_array()),
        };
        let copies = copies(gl, space);
        match (program, nothing, copies) {
            (Ok(program), Ok(nothing), Ok(copies)) => {
                state.tools = Some(Tools {
                    program,
                    nothing,
                    copies,
                    space,
                });
            }
            (program, nothing, copies) => {
                let why = [program.err(), nothing.err(), copies.err()];
                eprintln!("aegis: no glass: {:?}", why.into_iter().flatten());
                state.failed = true;
            }
        }
    }
    !state.failed
}

/// # Safety
/// The context has to be current.
unsafe fn program(gl: &glow::Context) -> Result<glow::Program, String> {
    // SAFETY: only new objects are used.
    unsafe {
        let program = gl.create_program()?;
        for (kind, text) in [
            (glow::VERTEX_SHADER, CORNERS),
            (glow::FRAGMENT_SHADER, BLUR),
        ] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, text);
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                return Err(gl.get_shader_info_log(shader));
            }
            gl.attach_shader(program, shader);
            gl.delete_shader(shader);
        }
        gl.link_program(program);
        if gl.get_program_link_status(program) {
            Ok(program)
        } else {
            Err(gl.get_program_info_log(program))
        }
    }
}

/// # Safety
/// The context has to be current.
unsafe fn copies(
    gl: &glow::Context,
    (wide, high): (i32, i32),
) -> Result<[(glow::Framebuffer, glow::Texture); STEPS], String> {
    let mut all = Vec::new();
    for step in 0..STEPS {
        let size = ((wide >> step).max(1), (high >> step).max(1));
        // SAFETY: as above.
        all.push(unsafe { target(gl, size) }?);
    }
    all.try_into().map_err(|_| String::new())
}

/// A picture of this size to draw in.
///
/// # Safety
/// The context has to be current.
pub(super) unsafe fn target(
    gl: &glow::Context,
    (wide, high): (i32, i32),
) -> Result<(glow::Framebuffer, glow::Texture), String> {
    // SAFETY: only new objects are used, and the binding of the window is put back.
    unsafe {
        let window = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
        let texture = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.tex_storage_2d(glow::TEXTURE_2D, 1, glow::RGBA8, wide, high);
        for (what, how) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, what, how as i32);
        }
        let target = gl.create_framebuffer()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target));
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::TEXTURE_2D,
            Some(texture),
            0,
        );
        let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
        gl.bind_framebuffer(glow::FRAMEBUFFER, window);
        gl.bind_texture(glow::TEXTURE_2D, None);
        if status != glow::FRAMEBUFFER_COMPLETE {
            return Err(format!("a picture is not complete: {status:#x}"));
        }
        Ok((target, texture))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kinds of the first shapes of a menu after this many frames.
    fn shapes(frames: usize) -> Vec<&'static str> {
        let ctx = Context::default();
        let layer = LayerId::new(Order::Foreground, egui::Id::new("a menu"));
        let mut found = Vec::new();
        for _ in 0..frames {
            let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                let rooms = reserve(ui.ctx());
                egui::Area::new(layer.id)
                    .order(layer.order)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::menu(ui.style()).show(ui, |ui| ui.label("Copy"));
                    });
                fill(ui.ctx(), rooms);
                let list = ui.ctx().graphics(|g| g.get(layer).cloned()).unwrap();
                found = list
                    .all_entries()
                    .map(|entry| match entry.shape {
                        Shape::Callback(_) => "glass",
                        Shape::Noop => "nothing",
                        _ => "menu",
                    })
                    .collect();
            });
        }
        found
    }

    #[test]
    fn the_glass_lies_below_the_whole_menu() {
        let found = shapes(3);
        // The copy, the shadow, the blurred copy, and only then the menu.
        assert_eq!(found[..3], ["glass", "menu", "glass"], "{found:?}");
        assert!(found.len() > 4 && found[3..].iter().all(|s| *s == "menu"));
    }

    #[test]
    fn a_closed_menu_leaves_nothing_behind() {
        let ctx = Context::default();
        for frame in 0..4 {
            let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                let rooms = reserve(ui.ctx());
                if frame < 2 {
                    egui::Area::new(egui::Id::new("a menu"))
                        .order(Order::Foreground)
                        .show(ui.ctx(), |ui| ui.label("Copy"));
                }
                let known = rooms.len();
                fill(ui.ctx(), rooms);
                let layer = LayerId::new(Order::Foreground, egui::Id::new("a menu"));
                let glass = ui.ctx().graphics(|g| {
                    let list = g.get(layer);
                    list.is_some_and(|l| {
                        l.all_entries()
                            .any(|e| matches!(e.shape, Shape::Callback(_)))
                    })
                });
                assert_eq!(glass, frame == 1, "frame {frame}, {known} known");
            });
        }
    }
}
