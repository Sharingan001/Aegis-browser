//! How Aegis looks: colors, fonts and sizes, all in one place. How it moves is in
//! `window/motion.rs`. The dark colors are those of `branding/palette.json`; all others and
//! the accent are checked for contrast.
//!
//! The window is one calm frame, and the page lies in it as a card. Depth comes from brightness
//! and thin edges. Only the start page has light of its own ([`glow`]), and only behind text
//! that stays readable on it.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::Arc;

use egui::ecolor::Hsva;
use egui::epaint::CubicBezierShape;
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Mesh, Painter,
    Rect, RichText, Shape, Stroke, StrokeKind, TextStyle, vec2,
};

use crate::settings::{ACCENTS, Density, FONTS, Palette, Settings};

#[derive(Clone, Copy, Debug)]
pub struct Colors {
    /// The frame around the page: tabs, toolbar and sidebar.
    pub base: Color32,
    /// Aegis's own pages, between the frame and what lies on them.
    pub page: Color32,
    /// The address field and groups of settings.
    pub surface: Color32,
    /// Fields, buttons and menus.
    pub raised: Color32,
    /// What the pointer is on.
    pub overlay: Color32,
    /// Thin lines between surfaces.
    pub edge: Color32,
    pub text: Color32,
    pub quiet: Color32,
    pub accent: Color32,
    /// Fills the one button that Aegis recommends. White text stays readable on it.
    pub primary: Color32,
    /// Checkboxes and scroll bars, which have to stand out without text.
    pub solid: Color32,
    pub warning: Color32,
    pub error: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const DARK: Colors = Colors {
    base: rgb(0x0b0d14),
    page: rgb(0x11141c),
    surface: rgb(0x181b25),
    raised: rgb(0x222634),
    overlay: rgb(0x343a4d),
    edge: rgb(0x2a2f3f),
    text: rgb(0xeef0f7),
    quiet: rgb(0xa4a9bb),
    accent: rgb(0xa0b0ff),
    primary: rgb(0x4858c8),
    solid: rgb(0x646a7f),
    warning: rgb(0xe0b252),
    error: rgb(0xea8a80),
};

const LIGHT: Colors = Colors {
    base: rgb(0xe6e8f1),
    page: rgb(0xf2f3f9),
    surface: rgb(0xfbfbfe),
    raised: rgb(0xffffff),
    overlay: rgb(0xd6d9e6),
    edge: rgb(0xd2d5e2),
    text: rgb(0x181b26),
    quiet: rgb(0x50566a),
    accent: rgb(0x4253c4),
    primary: rgb(0x4253c4),
    solid: rgb(0x7d8398),
    warning: rgb(0x85500b),
    error: rgb(0xaa2e25),
};

/// The colors of the mark, which are the same in every theme. The same as in `logo.svg`.
const MARK: [Color32; 3] = [rgb(0x0b0f19), rgb(0x38bdf8), rgb(0xf9fafb)];

/// Sizes that several parts of the window share.
pub mod size {
    /// Corners of buttons, fields and rows.
    pub const ROUND: f32 = 8.0;
    /// Corners of groups and menus, and of the page in its frame.
    pub const ROUND_LARGE: f32 = 12.0;
    /// More than half the height of the address field, so that its ends are round.
    pub const PILL: f32 = 18.0;
    /// The frame beside and below the page.
    pub const FRAME: f32 = 6.0;
    pub const TITLE_BAR: f32 = 42.0;
    /// The icons beside the page, and the part that opens next to them.
    pub const RAIL: f32 = 44.0;
    pub const SIDEBAR: f32 = 288.0;
    /// Icons in buttons, and beside a line of text.
    pub const ICON: f32 = 15.0;
    pub const ICON_SMALL: f32 = 12.0;
    /// The widest that a page of text and settings gets.
    pub const PAGE: f32 = 780.0;
}

/// Base, surface, raised, overlay, text, quiet and solid.
type Shades = [u32; 7];

/// The other palettes change only the shades, dark and then light. What warns looks the same
/// in all of them.
fn shades(palette: Palette) -> Option<(Shades, Shades)> {
    #[rustfmt::skip]
    let shades = match palette {
        Palette::Night => return None,
        Palette::Graphite => (
            [0x121314, 0x1a1b1d, 0x242528, 0x35373b, 0xececed, 0xa3a5aa, 0x676a6f],
            [0xe9e9ea, 0xf5f5f6, 0xffffff, 0xd9dadc, 0x1b1c1e, 0x54565b, 0x82858b],
        ),
        Palette::Carbon => (
            [0x000000, 0x0c0c0d, 0x19191b, 0x2c2d30, 0xf0f0f1, 0xa1a1a6, 0x68686e],
            [0xefefef, 0xf9f9f9, 0xffffff, 0xdcdcde, 0x141415, 0x505054, 0x808085],
        ),
        Palette::Gunmetal => (
            [0x111417, 0x191d21, 0x24292e, 0x363d44, 0xe9ecef, 0x9fa7ae, 0x626b74],
            [0xe5e8eb, 0xf2f4f6, 0xffffff, 0xd3d8dd, 0x181c20, 0x4f575f, 0x7c858e],
        ),
        Palette::Moss => (
            [0x111412, 0x191d1a, 0x252a26, 0x373e39, 0xeaeeeb, 0xa1aaa3, 0x646d66],
            [0xe7eae7, 0xf3f5f3, 0xffffff, 0xd5dad6, 0x191d1a, 0x515953, 0x7d867f],
        ),
        Palette::Stone => (
            [0x151312, 0x1e1b19, 0x2a2623, 0x3e3935, 0xefecea, 0xaca5a0, 0x706964],
            [0xebe8e5, 0xf6f4f2, 0xffffff, 0xdbd6d1, 0x1e1b19, 0x5a544f, 0x89837d],
        ),
    };
    Some(shades)
}

thread_local! {
    static COLORS: Cell<Colors> = const { Cell::new(DARK) };
    /// The font that the window of this thread has loaded.
    static FONT: RefCell<String> = const { RefCell::new(String::new()) };
}

/// The colors in use.
pub fn colors() -> Colors {
    COLORS.get()
}

/// How far two colors are apart, as WCAG 2 measures it.
fn contrast(a: Color32, b: Color32) -> f32 {
    let light = |c: Color32| {
        let c = egui::Rgba::from(c);
        0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b() + 0.05
    };
    light(a).max(light(b)) / light(a).min(light(b))
}

/// Makes a color darker or lighter until it can be read on, or behind, all of `others`.
fn readable(color: Color32, others: &[Color32], darker: bool) -> Color32 {
    let mut shade = Hsva::from(color);
    for _ in 0..100 {
        let now = Color32::from(shade);
        if others.iter().all(|other| contrast(now, *other) >= 4.6) {
            return now;
        }
        if darker {
            shade.v *= 0.97;
        } else {
            shade.v = (shade.v * 1.03).min(1.0);
            shade.s *= 0.95;
        }
    }
    if darker {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

/// The colors for these choices.
pub fn chosen(palette: Palette, dark: bool, accent: [u8; 3]) -> Colors {
    let mut usual = if dark { DARK } else { LIGHT };
    if let Some(shades) = shades(palette) {
        let shades = if dark { shades.0 } else { shades.1 };
        let [base, surface, raised, overlay, text, quiet, solid] = shades.map(rgb);
        usual = Colors {
            base,
            page: base.lerp_to_gamma(surface, 0.5),
            surface,
            raised,
            overlay,
            edge: raised.lerp_to_gamma(overlay, if dark { 0.5 } else { 1.0 }),
            text,
            quiet,
            solid,
            ..usual
        };
    }
    if accent == ACCENTS[0].1 {
        return usual;
    }
    let [r, g, b] = accent;
    let accent = Color32::from_rgb(r, g, b);
    let behind = [usual.base, usual.surface, usual.raised];
    Colors {
        accent: readable(accent, &behind, !dark),
        primary: readable(accent, &[Color32::WHITE], true),
        ..usual
    }
}

fn is_dark(c: Colors) -> bool {
    contrast(c.base, Color32::BLACK) < contrast(c.base, Color32::WHITE)
}

/// The brightest color of the light on the start page: as much of the accent as leaves small
/// text readable.
fn light(c: Colors) -> Color32 {
    let mixed = |percent: u8| c.page.lerp_to_gamma(c.accent, f32::from(percent) / 100.0);
    let fits = |color: &Color32| contrast(c.quiet, *color) >= 4.6;
    let found = (1..=20).rev().map(mixed).find(fits);
    found.unwrap_or(c.page)
}

/// Light that falls on the page from its upper edge, in the accent color.
pub fn glow(painter: &Painter, area: Rect) {
    const RINGS: u32 = 20;
    const PARTS: u32 = 72;
    let c = colors();
    let middle = area.center_top();
    let reach = vec2(area.width() * 0.62, area.height() * 0.85);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(middle, light(c));
    for ring in 1..=RINGS {
        let far = ring as f32 / RINGS as f32;
        // Falls slowly at both ends, so that nobody sees where it stops.
        let left = 1.0 - far * far * (3.0 - 2.0 * far);
        let color = c.page.lerp_to_gamma(light(c), left);
        for part in 0..=PARTS {
            let way = std::f32::consts::PI * part as f32 / PARTS as f32;
            let place = middle + vec2(way.cos() * reach.x, way.sin() * reach.y) * far;
            mesh.colored_vertex(place, color);
        }
    }
    let at = |ring: u32, part: u32| 1 + (ring - 1) * (PARTS + 1) + part;
    for part in 0..PARTS {
        mesh.add_triangle(0, at(1, part), at(1, part + 1));
        for ring in 1..RINGS {
            let (a, b) = (at(ring, part), at(ring, part + 1));
            mesh.add_triangle(a, b, at(ring + 1, part));
            mesh.add_triangle(b, at(ring + 1, part), at(ring + 1, part + 1));
        }
    }
    painter.with_clip_rect(area).add(mesh);
}

/// Makes the page look like a card: takes away its corners and draws its edge around it. It
/// comes after the page, which knows nothing of it. `round` says how round each corner is.
pub fn card(painter: &Painter, area: Rect, round: CornerRadius, edge: Stroke) {
    const PARTS: u32 = 10;
    let mut mesh = Mesh::default();
    for (corner, radius, inwards) in [
        (area.left_top(), round.nw, vec2(1.0, 1.0)),
        (area.right_top(), round.ne, vec2(-1.0, 1.0)),
        (area.left_bottom(), round.sw, vec2(1.0, -1.0)),
        (area.right_bottom(), round.se, vec2(-1.0, -1.0)),
    ] {
        if radius == 0 {
            continue;
        }
        let first = mesh.vertices.len() as u32;
        mesh.colored_vertex(corner, colors().base);
        let radius = f32::from(radius);
        for part in 0..=PARTS {
            let way = std::f32::consts::FRAC_PI_2 * part as f32 / PARTS as f32;
            let from = vec2(1.0 - way.cos(), 1.0 - way.sin()) * radius;
            mesh.colored_vertex(corner + from * inwards, colors().base);
            if part > 0 {
                mesh.add_triangle(first, first + part, first + part + 1);
            }
        }
    }
    painter.add(mesh);
    painter.rect_stroke(area, round, edge, StrokeKind::Outside);
}

/// A surface and a letter on it in a color that always belongs to `name`, so that places are
/// found again quickly. The color says nothing about a site.
pub fn tint(name: &str) -> (Color32, Color32) {
    let c = colors();
    let dark = is_dark(c);
    let number = name.bytes().fold(7_u32, |n, byte| {
        n.wrapping_mul(31).wrapping_add(u32::from(byte))
    });
    let hue = Color32::from(Hsva::new((number % 24) as f32 / 24.0, 0.6, 0.85, 1.0));
    let surface = c.raised.lerp_to_gamma(hue, 0.16);
    (surface, readable(hue, &[surface], !dark))
}

/// Characters of the icon font of Windows 10 and 11.
pub mod icon {
    pub const BACK: char = '\u{e72b}';
    pub const FORWARD: char = '\u{e72a}';
    pub const RELOAD: char = '\u{e72c}';
    pub const ADD: char = '\u{e710}';
    pub const CLOSE: char = '\u{e711}';
    pub const MORE: char = '\u{e712}';
    pub const SEARCH: char = '\u{e721}';
    pub const MINIMIZE: char = '\u{e921}';
    pub const MAXIMIZE: char = '\u{e922}';
    pub const RESTORE: char = '\u{e923}';
    pub const GLOBE: char = '\u{e774}';
    pub const SHIELD: char = '\u{ea18}';
    pub const BANK: char = '\u{e825}';
    pub const ROUTE: char = '\u{e968}';
    pub const UP: char = '\u{e70e}';
    pub const DOWN: char = '\u{e70d}';
    pub const STAR: char = '\u{e734}';
    pub const STARRED: char = '\u{e735}';
    pub const SETTINGS: char = '\u{e713}';
    pub const HISTORY: char = '\u{e81c}';
    pub const DOWNLOAD: char = '\u{e896}';
    pub const CODE: char = '\u{e943}';
    pub const LOOK: char = '\u{e790}';
    pub const KEYBOARD: char = '\u{e765}';
    pub const FOLDER: char = '\u{e8b7}';
    pub const DELETE: char = '\u{e74d}';
    pub const COOKIES: char = '\u{e8f1}';
    pub const WINDOWS: char = '\u{e737}';
    pub const INFO: char = '\u{e946}';
    pub const UNDO: char = '\u{e7a7}';
    pub const BELL: char = '\u{ea8f}';
    pub const EDIT: char = '\u{e70f}';
    pub const HOME: char = '\u{e80f}';
    pub const LOCK: char = '\u{e72e}';
    pub const UNLOCKED: char = '\u{e785}';
    pub const COPY: char = '\u{e8c8}';
    pub const CHECK: char = '\u{e73e}';
    pub const COMPUTER: char = '\u{e7f8}';
    pub const SIDEBAR: char = '\u{e90d}';
    pub const READ_LATER: char = '\u{e736}';
    pub const OPEN: char = '\u{e8a7}';
    pub const WARNING: char = '\u{e7ba}';
    pub const PEOPLE: char = '\u{e716}';
    pub const TOOLS: char = '\u{ec7a}';
    pub const CHEVRON: char = '\u{e76c}';
    pub const PERMISSIONS: char = '\u{e8d7}';
    pub const BLOCKED: char = '\u{e733}';
}

/// An edge one point wide.
pub fn line(color: Color32) -> Stroke {
    Stroke::new(1.0_f32, color)
}

/// The font for headings and names.
pub fn strong(size: f32) -> FontId {
    FontId::new(size, family("strong"))
}

fn family(name: &str) -> FontFamily {
    FontFamily::Name(name.into())
}

/// The font of the icons.
pub fn icons(size: f32) -> FontId {
    FontId::new(size, family("icons"))
}

pub fn icon(icon: char, size: f32) -> RichText {
    RichText::new(icon).font(icons(size))
}

fn font_folder() -> Option<PathBuf> {
    std::env::var_os("SystemRoot").map(|root| PathBuf::from(root).join("Fonts"))
}

/// The fonts of `FONTS` that this computer has.
pub fn fonts_here() -> Vec<&'static str> {
    let folder = font_folder().unwrap_or_default();
    let here = |file: &str| folder.join(file).exists();
    let known = FONTS.iter().filter(|(_, file, _)| here(file));
    known.map(|(name, ..)| *name).collect()
}

fn fonts(name: &str) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let folder = font_folder();
    let ordinary = fonts.families[&FontFamily::Proportional].clone();
    let known = FONTS.iter().find(|(known, ..)| *known == name);
    let (_, plain, bold) = known.unwrap_or(&FONTS[0]);
    // The first file that exists is used. Without any, the built-in font takes over.
    for (family, files) in [
        (FontFamily::Proportional, &[*plain, "segoeui.ttf"][..]),
        (family("strong"), &[*bold, "seguisb.ttf", "segoeui.ttf"]),
        (FontFamily::Monospace, &["consola.ttf"]),
        (family("icons"), &["SegoeIcons.ttf", "segmdl2.ttf"]),
    ] {
        let mut names = ordinary.clone();
        let found = files.iter().find_map(|file| {
            let data = std::fs::read(folder.as_ref()?.join(file)).ok()?;
            Some((*file, data))
        });
        if let Some((file, data)) = found {
            let mut data = FontData::from_owned(data);
            if file.starts_with("Segoe") || file == "segmdl2.ttf" {
                // Letters lie a little lower in their line than icons do.
                data.tweak.y_offset_factor = 0.06;
            } else if family == FontFamily::Monospace {
                data.tweak.y_offset_factor = 0.14;
            }
            fonts.font_data.insert(file.into(), Arc::new(data));
            names.insert(0, file.into());
        }
        fonts.families.insert(family, names);
    }
    fonts
}

/// Puts the user's choices in place, also before the first frame. `moving` is false where
/// nothing may be animated.
pub fn apply(ctx: &Context, settings: &Settings, dark: bool, moving: bool) {
    // Reading the files takes a moment, and most changes are about something else.
    if FONT.replace(settings.font.clone()) != settings.font {
        ctx.set_fonts(fonts(&settings.font));
    }
    let colors = chosen(settings.palette, dark, settings.accent);
    COLORS.set(colors);
    ctx.set_zoom_factor(settings.text_size as f32 / 100.0);
    let theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(theme);
    let (gap, padding, height) = match settings.density {
        Density::Comfortable => (vec2(10.0, 8.0), vec2(14.0, 7.0), 34.0),
        Density::Standard => (vec2(8.0, 6.0), vec2(12.0, 5.0), 30.0),
        Density::Compact => (vec2(6.0, 3.0), vec2(9.0, 3.0), 25.0),
    };
    ctx.style_mut_of(theme, |style| {
        for (name, size, font) in [
            (TextStyle::Small, 12.0, FontFamily::Proportional),
            (TextStyle::Body, 13.5, FontFamily::Proportional),
            (TextStyle::Button, 13.5, FontFamily::Proportional),
            (TextStyle::Heading, 20.0, family("strong")),
            (TextStyle::Monospace, 12.5, FontFamily::Monospace),
        ] {
            style.text_styles.insert(name, FontId::new(size, font));
        }
        style.animation_time = if moving { 0.12 } else { 0.0 };
        style.spacing.item_spacing = gap;
        style.spacing.button_padding = padding;
        style.spacing.interact_size.y = height;
        style.spacing.icon_width = 20.0;
        style.spacing.combo_width = 180.0;
        style.spacing.menu_margin = egui::Margin::same(6);
        // Room of its own, so that the bar never covers a control.
        style.spacing.scroll.floating_allocated_width = 10.0;

        let visuals = &mut style.visuals;
        visuals.panel_fill = colors.base;
        visuals.window_fill = colors.raised;
        visuals.window_stroke = line(colors.overlay);
        visuals.window_corner_radius = CornerRadius::same(size::ROUND_LARGE as u8);
        visuals.menu_corner_radius = CornerRadius::same(size::ROUND_LARGE as u8);
        // Just enough to part a menu from a page of the same brightness.
        visuals.popup_shadow = egui::Shadow {
            offset: [0, 8],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(if dark { 120 } else { 36 }),
        };
        visuals.window_shadow = visuals.popup_shadow;
        visuals.extreme_bg_color = if dark { colors.base } else { colors.raised };
        visuals.code_bg_color = colors.base;
        visuals.faint_bg_color = colors.raised;
        visuals.weak_text_color = Some(colors.quiet);
        visuals.hyperlink_color = colors.accent;
        visuals.warn_fg_color = colors.warning;
        visuals.error_fg_color = colors.error;
        visuals.selection.bg_fill = colors.primary;
        visuals.selection.stroke = line(colors.accent);
        let widgets = &mut visuals.widgets;
        for (state, fill, edge) in [
            (&mut widgets.noninteractive, colors.surface, colors.edge),
            (&mut widgets.inactive, colors.raised, colors.edge),
            (&mut widgets.hovered, colors.overlay, colors.overlay),
            (&mut widgets.active, colors.overlay, colors.accent),
            (&mut widgets.open, colors.overlay, colors.overlay),
        ] {
            state.bg_fill = colors.solid;
            state.weak_bg_fill = fill;
            state.bg_stroke = line(edge);
            state.fg_stroke = line(colors.text);
            state.corner_radius = CornerRadius::same(size::ROUND as u8);
            state.expansion = 0.0;
        }
    });
}

/// The shield of `branding/logo.svg`, whose drawing is 160 units wide.
pub fn logo(painter: &Painter, area: Rect) {
    let [base, accent, text] = MARK;
    let at = |x: f32, y: f32| area.min + vec2(x, y) * (area.width() / 160.0);
    let curve = |points| {
        CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, Stroke::NONE)
            .flatten(Some(0.1))
    };
    let mut shield = vec![at(80.0, 10.0), at(140.0, 35.0)];
    shield.extend(curve([
        at(140.0, 35.0),
        at(140.0, 100.0),
        at(115.0, 140.0),
        at(80.0, 155.0),
    ]));
    shield.extend(curve([
        at(80.0, 155.0),
        at(45.0, 140.0),
        at(20.0, 100.0),
        at(20.0, 35.0),
    ]));
    shield.dedup_by(|a, b| a.distance(*b) < 0.01);
    let edge = Stroke::new(area.width() / 22.0, accent);
    painter.add(Shape::convex_polygon(shield, base, edge));
    let core = [(80.0, 40.0), (115.0, 55.0), (80.0, 125.0), (45.0, 55.0)];
    let gem = [(80.0, 55.0), (95.0, 75.0), (80.0, 95.0), (65.0, 75.0)];
    for (points, fill) in [(core, accent), (gem, text)] {
        let points = points.map(|(x, y)| at(x, y)).to_vec();
        painter.add(Shape::convex_polygon(points, fill, Stroke::NONE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_readable_in_every_palette_with_every_accent() {
        let mut accents: Vec<_> = ACCENTS.iter().map(|(_, color)| *color).collect();
        // The user can choose any other color as well.
        accents.extend([[0; 3], [255; 3], [255, 255, 0], [0, 0, 255], [128, 0, 0]]);
        for (palette, accent, dark) in Palette::ALL.iter().flat_map(|(palette, _)| {
            let accents = accents.iter();
            accents.flat_map(|a| [true, false].map(|dark| (*palette, *a, dark)))
        }) {
            {
                let c = chosen(palette, dark, accent);
                for back in [c.base, c.page, c.surface, c.raised] {
                    for text in [c.text, c.quiet, c.accent, c.warning, c.error] {
                        assert!(
                            contrast(text, back) >= 4.5,
                            "{palette:?} {accent:?}: {text:?} on {back:?}"
                        );
                    }
                }
                for text in [c.text, c.quiet] {
                    let found = contrast(text, light(c));
                    assert!(
                        found >= 4.5,
                        "{palette:?} {accent:?} {dark}: {found} in the light"
                    );
                }
                // Checkboxes and scroll bars lie on these.
                for back in [c.base, c.page, c.surface] {
                    assert!(
                        contrast(c.solid, back) >= 3.0,
                        "{palette:?} {dark} {back:?}"
                    );
                }
                assert!(contrast(Color32::WHITE, c.primary) >= 4.5, "{accent:?}");
                for back in [c.overlay, c.solid] {
                    let found = contrast(c.text, back);
                    assert!(found >= 4.5, "{palette:?} {dark} {back:?}: {found}");
                }
            }
        }
    }

    #[test]
    fn letters_of_places_are_readable() {
        for (palette, dark) in Palette::ALL
            .iter()
            .flat_map(|(palette, _)| [(*palette, true), (*palette, false)])
        {
            COLORS.set(chosen(palette, dark, ACCENTS[0].1));
            for name in ('a'..='z').map(|letter| format!("{letter}.example")) {
                let (surface, letter) = tint(&name);
                assert!(
                    contrast(surface, letter) >= 4.5,
                    "{palette:?} {dark} {name}"
                );
                assert_eq!(tint(&name), (surface, letter));
            }
        }
        COLORS.set(DARK);
    }

    #[test]
    fn the_usual_colors_are_those_of_the_brand() {
        let brand = include_str!("../branding/palette.json");
        let c = DARK;
        for c in [
            c.base, c.page, c.surface, c.raised, c.overlay, c.edge, c.solid, c.text, c.quiet,
            c.accent, c.primary,
        ] {
            let name = format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
            assert!(brand.contains(&name), "{name}");
        }
    }
}
