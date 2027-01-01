//! Small pictures of the last sites, for the start page. The graphics card makes them from the
//! page that it is drawing anyway, and they stay in its memory: they are never written to a disk,
//! and closing the window ends them. Windows that keep no history make none ([`allowed`]).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::TextureId;
use egui_glow::Painter;
use egui_glow::glow::{self, HasContext};

use super::glass::target;
use crate::cell::Cell;
use crate::settings::Settings;

/// The size of a picture, in pixels: twice as large as it is shown on an ordinary screen.
const SIZE: (i32, i32) = (644, 300);
/// The page in front, and more sites than the start page shows.
const MOST: usize = 4;
/// A page in front gets a new picture this often while something in it changes. Whoever leaves it
/// soon would otherwise keep one that lacks what came last.
const EVERY: Duration = Duration::from_millis(500);

/// Whether a window may keep pictures of what the user visits. Only what stands in the history
/// anyway, and never in windows for a bank or for Tor.
pub(super) fn allowed(cell: &Cell, settings: &Settings) -> bool {
    cell.preset.keeps_pictures(cell.keeps_data(), settings)
}

struct Shot {
    host: String,
    at: Option<Instant>,
    target: (glow::Framebuffer, glow::Texture),
    id: TextureId,
}

/// Between the page and a picture, or the small one would be coarse. It is made for each picture, and
/// whoever has drawn it ends it: it would take 3 MB all the time.
type Large = Arc<Mutex<Option<(glow::Framebuffer, glow::Texture)>>>;

/// The pictures, the newest last.
#[derive(Default)]
pub(super) struct Shots {
    all: Vec<Shot>,
    large: Large,
    /// This graphics card or its driver cannot do it.
    failed: bool,
}

/// What draws one picture while the page is drawn.
#[derive(Clone)]
pub(super) struct Job {
    large: Large,
    small: glow::Framebuffer,
}

/// The upper part of a page with the shape of a picture: how wide and how high.
fn part((wide, high): (i32, i32)) -> (i32, i32) {
    let whole = (wide, wide * SIZE.1 / SIZE.0);
    if whole.1 <= high {
        whole
    } else {
        (high * SIZE.0 / SIZE.1, high)
    }
}

impl Shots {
    /// What to do in this frame, which shows a page of `host`. If it is too early, how long to
    /// wait: this frame may be the last one, and then the picture would lack what is new in it.
    pub fn due(&mut self, painter: &mut Painter, host: &str) -> Result<Job, Option<Duration>> {
        if self.failed || host.is_empty() {
            return Err(None);
        }
        let known = self.all.iter().position(|shot| shot.host == host);
        let early = known.and_then(|index| self.all[index].at);
        let early = early.and_then(|at| EVERY.checked_sub(at.elapsed()));
        if let Some(left) = early.filter(|left| !left.is_zero()) {
            return Err(Some(left));
        }
        let index = known.or_else(|| self.room(painter, host)).ok_or(None)?;
        let mut large = self.large.lock().unwrap();
        if large.is_none() {
            let twice = (2 * SIZE.0, 2 * SIZE.1);
            // SAFETY: the context is current while the window is drawn, and only new objects are made.
            match unsafe { target(painter.gl(), twice) } {
                Ok(made) => *large = Some(made),
                Err(e) => {
                    drop(large);
                    self.fails(&e);
                    return Err(None);
                }
            }
        }
        drop(large);
        let mut shot = self.all.remove(index);
        shot.at = Some(Instant::now());
        let small = shot.target.0;
        self.all.push(shot);
        Ok(Job {
            large: self.large.clone(),
            small,
        })
    }

    /// Makes a place for one more site, or takes that of the oldest.
    fn room(&mut self, painter: &mut Painter, host: &str) -> Option<usize> {
        if self.all.len() >= MOST {
            let oldest = &mut self.all[0];
            oldest.host = host.to_owned();
            return Some(0);
        }
        // SAFETY: as in `due`.
        let made = unsafe { target(painter.gl(), SIZE) };
        let target = match made {
            Ok(target) => target,
            Err(e) => {
                self.fails(&e);
                return None;
            }
        };
        self.all.push(Shot {
            host: host.to_owned(),
            at: None,
            target,
            id: painter.register_native_texture(target.1),
        });
        Some(self.all.len() - 1)
    }

    fn fails(&mut self, why: &str) {
        eprintln!("aegis: no pictures of pages: {why}");
        self.failed = true;
    }

    /// The pictures that are there.
    pub fn list(&self) -> Vec<(String, TextureId)> {
        let there = self.all.iter().filter(|shot| shot.at.is_some());
        there.map(|shot| (shot.host.clone(), shot.id)).collect()
    }

    /// Ends the pictures of all sites but these.
    pub fn keep(&mut self, painter: &mut Painter, hosts: &[String]) {
        let (stay, go) = std::mem::take(&mut self.all)
            .into_iter()
            .partition(|shot| hosts.contains(&shot.host));
        self.all = stay;
        let gone: Vec<Shot> = go;
        for shot in gone {
            // SAFETY: as in `room`. Nothing draws with it any more, because it is not in the list.
            unsafe { painter.gl().delete_framebuffer(shot.target.0) };
            // The interface owns the picture itself, and ends it.
            painter.free_texture(shot.id);
        }
    }
}

impl Job {
    /// Copies the upper part of a page. It begins at `left` and ends below `top`, in pixels from
    /// the lower left corner of the window. Call it right after the page was drawn there, before
    /// anything lies above it.
    pub fn run(&self, gl: &glow::Context, left: i32, top: i32, page: (i32, i32)) {
        let (wide, high) = part(page);
        if wide < 8 || high < 8 {
            return;
        }
        let Some((large, texture)) = self.large.lock().unwrap().take() else {
            return;
        };
        // SAFETY: `due` and `room` made the objects with this context, which is current while the
        // interface is drawn. What egui needs afterwards is put back.
        unsafe {
            let window = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            gl.disable(glow::SCISSOR_TEST);
            let twice = (2 * SIZE.0, 2 * SIZE.1);
            let page = [left, top - high, left + wide, top];
            for (from, [x0, y0, x1, y1], to, (width, height)) in [
                (window, page, large, twice),
                (Some(large), [0, 0, twice.0, twice.1], self.small, SIZE),
            ] {
                gl.bind_framebuffer(glow::READ_FRAMEBUFFER, from);
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(to));
                gl.blit_framebuffer(
                    x0,
                    y0,
                    x1,
                    y1,
                    0,
                    0,
                    width,
                    height,
                    glow::COLOR_BUFFER_BIT,
                    glow::LINEAR,
                );
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, window);
            gl.enable(glow::SCISSOR_TEST);
            gl.delete_framebuffer(large);
            gl.delete_texture(texture);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ordinary_windows_with_a_history_keep_pictures() {
        let usual = Settings::default();
        for (id, may) in [
            ("standard", true),
            ("guarded", true),
            ("standard+Work", true),
            ("standard~", false),
            ("banking", false),
            ("banking+Mine", false),
            ("research_tor", false),
        ] {
            let cell = Cell::parse(id).unwrap();
            assert_eq!(allowed(&cell, &usual), may, "{id}");
            for off in [
                Settings {
                    keep_history: Some(false),
                    ..usual.clone()
                },
                Settings {
                    start_recent: false,
                    ..usual.clone()
                },
            ] {
                assert!(!allowed(&cell, &off), "{id}");
            }
        }
        // Not even with a history that the user wanted.
        let wanted = Settings {
            keep_history: Some(true),
            ..usual
        };
        assert!(!allowed(&Cell::parse("banking").unwrap(), &wanted));
    }

    #[test]
    fn a_picture_shows_the_upper_part_without_stretching() {
        for page in [(1288, 900), (1920, 1000), (900, 300), (400, 1400)] {
            let (wide, high) = part(page);
            assert!(wide <= page.0 && high <= page.1, "{page:?}");
            assert!(wide == page.0 || high == page.1, "{page:?}");
            let shape = wide as f32 / high as f32 - SIZE.0 as f32 / SIZE.1 as f32;
            assert!(shape.abs() < 0.02, "{page:?}: {wide} x {high}");
        }
    }
}
