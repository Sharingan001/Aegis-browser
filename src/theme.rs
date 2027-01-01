//! How Aegis looks: colors, fonts and sizes, all in one place. How it moves is in
//! `window/motion.rs`. The dark colors are those of `branding/palette.json`; all others and
//! the accent are checked for contrast.
//!
//! Everything is black, and there is one light: the core of the mark ([`Colors::light`]). Its color
//! says what kind of window this is. It marks the tab in front, runs below the toolbar while a
//! page loads, and falls on the field of the start page ([`glow`], [`lit_edge`]). Depth comes from
//! brightness and thin edges. What floats above the page is glass ([`glass`], `window/glass.rs`).

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use egui::ecolor::Hsva;
use egui::epaint::text::VariationCoords;
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Mesh, Painter,
    Rect, RichText, Stroke, StrokeKind, TextStyle, Vec2, vec2,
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
    /// The light of this window. In the ordinary one it is the accent.
    pub light: Color32,
    /// Fills the one button that Aegis recommends, and switches that are on.
    pub primary: Color32,
    /// Text and marks on it.
    pub on_primary: Color32,
    /// Checkboxes and scroll bars, which have to stand out without text.
    pub solid: Color32,
    pub warning: Color32,
    pub error: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const DARK: Colors = Colors {
    base: rgb(0x050506),
    page: rgb(0x0c0c0e),
    surface: rgb(0x141417),
    raised: rgb(0x1b1b1e),
    overlay: rgb(0x2b2b30),
    edge: rgb(0x202024),
    text: rgb(0xf4f4f6),
    quiet: rgb(0xa3a3ac),
    accent: rgb(0xbee2f6),
    light: rgb(0xbee2f6),
    primary: rgb(0xf4f4f6),
    on_primary: rgb(0x050506),
    solid: rgb(0x6c6c76),
    warning: rgb(0xe0b252),
    error: rgb(0xea8a80),
};

const LIGHT: Colors = Colors {
    base: rgb(0xe9e9ec),
    page: rgb(0xf7f7f8),
    surface: rgb(0xfefefe),
    raised: rgb(0xffffff),
    overlay: rgb(0xdbdbe0),
    edge: rgb(0xdedee3),
    text: rgb(0x17171a),
    quiet: rgb(0x55555e),
    accent: rgb(0x24627f),
    light: rgb(0x24627f),
    primary: rgb(0x17171a),
    on_primary: rgb(0xffffff),
    solid: rgb(0x82828b),
    warning: rgb(0x85500b),
    error: rgb(0xaa2e25),
};

/// The right plate of the mark from its tip to its foot, outside and inside.
const OUTER: [(f32, f32); 4] = [(80.0, 12.0), (115.0, 44.0), (145.0, 88.0), (147.0, 144.0)];
const INNER: [(f32, f32); 4] = [(80.0, 69.0), (100.0, 86.0), (110.0, 114.0), (112.0, 144.0)];
/// The middle and the radius of the core.
const CORE: ((f32, f32), f32) = ((80.0, 123.0), 21.0);

/// Sizes that several parts of the window share.
pub mod size {
    /// Corners of buttons, fields and rows.
    pub const ROUND: f32 = 9.0;
    /// Corners of groups, menus and the large field.
    pub const ROUND_LARGE: f32 = 14.0;
    /// Corners of the card that holds the toolbar and the page.
    pub const CARD: f32 = 12.0;
    /// Corners of the address field.
    pub const FIELD: f32 = 9.0;
    /// The frame around the card.
    pub const FRAME: f32 = 8.0;
    /// The row of tabs above the card.
    pub const TITLE_BAR: f32 = 42.0;
    pub const TOOLBAR: f32 = 48.0;
    /// The column of tabs beside the card, with names and without.
    pub const COLUMN: f32 = 244.0;
    pub const COLUMN_SMALL: f32 = 60.0;
    /// With tabs above: the icons beside the card, and the list that opens next to them.
    pub const RAIL: f32 = 44.0;
    pub const SIDEBAR: f32 = 288.0;
    /// Icons in buttons, and beside a line of text.
    pub const ICON: f32 = 15.0;
    pub const ICON_SMALL: f32 = 12.0;
    /// The widest that text and settings get, and one of Aegis's own pages with what is beside them.
    pub const PAGE: f32 = 780.0;
    pub const PAGES: f32 = 1012.0;
}

/// Base, surface, raised, overlay, text, quiet and solid.
type Shades = [u32; 7];

/// The other palettes change only the shades, dark and then light. What warns looks the same
/// in all of them.
fn shades(palette: Palette) -> Option<(Shades, Shades)> {
    #[rustfmt::skip]
    let shades = match palette {
        Palette::Black => return None,
        Palette::Ash => (
            [0x1b1a18, 0x272623, 0x32302d, 0x46433e, 0xf5f3ef, 0xb5b1a8, 0x736f67],
            [0xecebe7, 0xfefefd, 0xffffff, 0xdddbd5, 0x1f1e1b, 0x5b5850, 0x898580],
        ),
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
            primary: rgb(if dark { 0x2f6d8c } else { 0x24627f }),
            on_primary: Color32::WHITE,
            ..usual
        };
    }
    if accent == ACCENTS[0].1 {
        return usual;
    }
    let [r, g, b] = accent;
    let accent = Color32::from_rgb(r, g, b);
    let behind = [usual.base, usual.surface, usual.raised];
    let light = readable(accent, &behind, !dark);
    Colors {
        accent: light,
        light,
        // Black has one light, so its buttons keep the color of the text.
        primary: if palette == Palette::Black {
            usual.primary
        } else {
            readable(accent, &[Color32::WHITE], true)
        },
        ..usual
    }
}

/// The light of a window that has a color of its own, about as bright as that of the others.
fn lit(color: Color32, c: Colors) -> Color32 {
    let mut shade = Hsva::from(color);
    shade.v = 0.82;
    shade.s *= 0.95;
    let behind = [c.base, c.page, c.surface, c.raised];
    readable(shade.into(), &behind, !is_dark(c))
}

/// The light of a window with this color, or of the ordinary one.
pub fn light_of(own: Option<Color32>) -> Color32 {
    let c = colors();
    own.map_or(c.accent, |own| lit(own, c))
}

/// Light that falls on a surface: brightest in the middle of `area`, and nothing at its edge.
pub fn glow(painter: &Painter, area: Rect, color: Color32, strength: f32) {
    const AROUND: u32 = 48;
    const RINGS: u32 = 10;
    // On a light window it would look like dirt.
    let strength = strength * if is_dark(colors()) { 1.0 } else { 0.4 };
    let mut mesh = Mesh::default();
    mesh.colored_vertex(area.center(), color.gamma_multiply(strength));
    for ring in 1..=RINGS {
        let far = ring as f32 / RINGS as f32;
        let fades = (1.0 - far * far).powi(3);
        for step in 0..AROUND {
            let turn = std::f32::consts::TAU * step as f32 / AROUND as f32;
            let at = area.center() + vec2(turn.cos(), turn.sin()) * area.size() * far / 2.0;
            mesh.colored_vertex(at, color.gamma_multiply(strength * fades));
            let (here, next) = (step + 1, (step + 1) % AROUND + 1);
            let outer = (ring - 1) * AROUND;
            if ring == 1 {
                mesh.add_triangle(0, here, next);
            } else {
                let inner = outer - AROUND;
                mesh.add_triangle(inner + here, outer + here, outer + next);
                mesh.add_triangle(inner + here, outer + next, inner + next);
            }
        }
    }
    painter.add(mesh);
}

/// A small light, as the sign of a kind of window.
pub fn lamp(painter: &Painter, middle: egui::Pos2, color: Color32) {
    let around = Rect::from_center_size(middle, vec2(26.0, 26.0));
    glow(painter, around, color, 0.5);
    painter.circle_filled(middle, 3.75, color);
}

/// A line of light that fades out at both ends.
pub fn lit_edge(painter: &Painter, area: Rect, strength: f32) {
    let light = colors().light.gamma_multiply(strength);
    let mut mesh = Mesh::default();
    for (step, color) in [Color32::TRANSPARENT, light, Color32::TRANSPARENT]
        .into_iter()
        .enumerate()
    {
        let x = egui::lerp(area.x_range(), step as f32 / 2.0);
        mesh.colored_vertex(egui::pos2(x, area.min.y), color);
        mesh.colored_vertex(egui::pos2(x, area.max.y), color);
    }
    for first in [0, 2] {
        mesh.add_triangle(first, first + 1, first + 2);
        mesh.add_triangle(first + 1, first + 2, first + 3);
    }
    painter.add(mesh);
}

/// Lets what is cut off at one side of a row fade into the window. `color` lies at the edge.
pub fn fade(painter: &Painter, area: Rect, color: Color32, at_left: bool) {
    let (near, far) = (area.x_range(), area.y_range());
    let mut mesh = Mesh::default();
    for (x, left) in [(near.min, true), (near.max, false)] {
        let color = if left == at_left {
            color
        } else {
            Color32::TRANSPARENT
        };
        mesh.colored_vertex(egui::pos2(x, far.min), color);
        mesh.colored_vertex(egui::pos2(x, far.max), color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    painter.add(mesh);
}

/// The light around a window that has a color of its own, on the frame outside of the card.
pub fn halo(painter: &Painter, area: Rect) {
    let shadow = egui::Shadow {
        offset: [0, 0],
        blur: 34,
        spread: 0,
        color: colors().light.gamma_multiply(0.16),
    };
    painter.add(shadow.as_shape(area, size::CARD));
}

fn is_dark(c: Colors) -> bool {
    contrast(c.base, Color32::BLACK) < contrast(c.base, Color32::WHITE)
}

/// How much of the page comes through what floats above it. The rest is the color of menus.
const CLEAR: f32 = 0.34;

/// The shares of darkness and light that the blurred page keeps under a menu: a dark menu lets no
/// bright page dazzle through, and a light one no dark page. So text on it stays readable
/// whatever a page shows.
pub fn glass() -> [f32; 2] {
    if is_dark(colors()) {
        [0.0, 0.3]
    } else {
        [0.62, 1.0]
    }
}

/// The color of what floats above the page, with the glass below it or without.
fn floating(c: Colors, clear: bool) -> Color32 {
    if clear {
        c.raised.gamma_multiply(1.0 - CLEAR)
    } else {
        c.raised
    }
}

/// The shadow of what floats.
pub fn shadow() -> egui::Shadow {
    egui::Shadow {
        offset: [0, 8],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(if is_dark(colors()) { 150 } else { 34 }),
    }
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
    pub const CAMERA: char = '\u{e722}';
    pub const SHIELD: char = '\u{ea18}';
    pub const UP: char = '\u{e70e}';
    pub const DOWN: char = '\u{e70d}';
    pub const STAR: char = '\u{e734}';
    pub const STARRED: char = '\u{e735}';
    pub const SETTINGS: char = '\u{e713}';
    pub const HISTORY: char = '\u{e81c}';
    pub const DOWNLOAD: char = '\u{e896}';
    pub const FOLDER: char = '\u{e8b7}';
    pub const DELETE: char = '\u{e74d}';
    pub const WINDOWS: char = '\u{e737}';
    pub const INFO: char = '\u{e946}';
    pub const UNDO: char = '\u{e7a7}';
    pub const EDIT: char = '\u{e70f}';
    pub const HOME: char = '\u{e80f}';
    pub const LOCK: char = '\u{e72e}';
    pub const UNLOCKED: char = '\u{e785}';
    pub const CHECK: char = '\u{e73e}';
    pub const COMPUTER: char = '\u{e7f8}';
    pub const SIDEBAR: char = '\u{e90d}';
    pub const READ_LATER: char = '\u{e736}';
    pub const OPEN: char = '\u{e8a7}';
    pub const WARNING: char = '\u{e7ba}';
    pub const CHEVRON: char = '\u{e76c}';
    pub const PERMISSIONS: char = '\u{e8d7}';
}

/// An edge one point wide.
pub fn line(color: Color32) -> Stroke {
    Stroke::new(1.0_f32, color)
}

/// The font of the greeting and of the titles of Aegis's own pages, drawn for large letters.
pub fn headline(size: f32) -> FontId {
    FontId::new(size, family("headline"))
}

/// The font for names and small headings.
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

/// The font of Windows 11. One file has every weight, and letters for small and large text.
const VARIABLE: &str = "SegUIVar.ttf";

fn fonts(name: &str) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let folder = font_folder();
    let ordinary = fonts.families[&FontFamily::Proportional].clone();
    let known = FONTS.iter().find(|(known, ..)| *known == name);
    let (_, plain, bold) = known.unwrap_or(&FONTS[0]);
    // The first file that exists is used. Without any, the built-in font takes over. The numbers
    // are the weight and the size that the letters are drawn for.
    for (family, files, weight, large) in [
        (
            FontFamily::Proportional,
            &[*plain, "segoeui.ttf"][..],
            400.0,
            10.5,
        ),
        (
            family("strong"),
            &[*bold, "seguisb.ttf", "segoeui.ttf"],
            600.0,
            10.5,
        ),
        (
            family("headline"),
            &[*bold, "seguisb.ttf", "segoeui.ttf"],
            600.0,
            36.0,
        ),
        (FontFamily::Monospace, &["consola.ttf"], 400.0, 10.5),
        (
            family("icons"),
            &["SegoeIcons.ttf", "segmdl2.ttf"],
            400.0,
            10.5,
        ),
    ] {
        let mut names = ordinary.clone();
        let found = files.iter().find_map(|file| {
            let data = file_of_font(&folder.as_ref()?.join(file))?;
            Some((*file, data))
        });
        if let Some((file, data)) = found {
            let mut data = FontData::from_static(data);
            if file.starts_with("SegoeIcons") || file == "segmdl2.ttf" {
                // Letters lie a little lower in their line than icons do.
                data.tweak.y_offset_factor = 0.06;
            } else if family == FontFamily::Monospace {
                data.tweak.y_offset_factor = 0.14;
            } else if file == VARIABLE {
                data.tweak.coords = VariationCoords::new([("wght", weight), ("opsz", large)]);
            }
            // The same file can be there with another weight.
            let name = format!("{file} {weight} {large}");
            fonts.font_data.insert(name.clone(), Arc::new(data));
            names.insert(0, name);
        }
        fonts.families.insert(family, names);
    }
    fonts
}

/// The letters in this file. They stay in the memory until Aegis ends, each file once: three weights
/// can come from the same one, and the interface made a copy of what it did not get for good.
fn file_of_font(path: &std::path::Path) -> Option<&'static [u8]> {
    static READ: Mutex<BTreeMap<PathBuf, &[u8]>> = Mutex::new(BTreeMap::new());
    let mut read = READ.lock().unwrap();
    if let Some(known) = read.get(path) {
        return Some(known);
    }
    let data: &[u8] = std::fs::read(path).ok()?.leak();
    read.insert(path.to_owned(), data);
    Some(data)
}

/// Puts the user's choices in place, also before the first frame. `moving` is false where
/// nothing may be animated, and `clear` where what floats is glass. `own` is the color of a window
/// with other rules or cookies than the ordinary one.
pub fn apply(
    ctx: &Context,
    settings: &Settings,
    dark: bool,
    moving: bool,
    clear: bool,
    own: Option<Color32>,
) {
    // Reading the files takes a moment, and most changes are about something else.
    if FONT.replace(settings.font.clone()) != settings.font {
        ctx.set_fonts(fonts(&settings.font));
    }
    let mut colors = chosen(settings.palette, dark, settings.accent);
    if let Some(own) = own {
        colors.light = lit(own, colors);
    }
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
            (TextStyle::Heading, 18.0, family("strong")),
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
        // It would paint over the glass.
        style.spacing.scroll.fade.strength = 0.0;
        // Room of its own, so that the bar never covers a control.
        style.spacing.scroll.floating_allocated_width = 10.0;

        let visuals = &mut style.visuals;
        visuals.panel_fill = colors.base;
        visuals.window_fill = floating(colors, clear);
        visuals.window_stroke = line(colors.overlay);
        visuals.window_corner_radius = CornerRadius::same(size::ROUND_LARGE as u8);
        visuals.menu_corner_radius = CornerRadius::same(size::ROUND_LARGE as u8);
        // The glass draws the shadow around itself, or it would lie under it as dirt.
        visuals.popup_shadow = if clear { egui::Shadow::NONE } else { shadow() };
        visuals.window_shadow = visuals.popup_shadow;
        visuals.extreme_bg_color = if dark { colors.base } else { colors.raised };
        visuals.code_bg_color = colors.base;
        visuals.faint_bg_color = colors.raised;
        visuals.weak_text_color = Some(colors.quiet);
        visuals.hyperlink_color = colors.accent;
        visuals.warn_fg_color = colors.warning;
        visuals.error_fg_color = colors.error;
        visuals.selection.bg_fill = marked(colors);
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

/// A point of a curve between four points, and the way it goes there.
fn along([a, b, c, d]: [(f32, f32); 4], way: f32) -> (Vec2, Vec2) {
    let [a, b, c, d] = [a, b, c, d].map(|(x, y)| vec2(x, y));
    let rest = 1.0 - way;
    let point = a * rest.powi(3)
        + b * (3.0 * rest * rest * way)
        + c * (3.0 * rest * way * way)
        + d * way.powi(3);
    let to = (b - a) * (rest * rest) + (c - b) * (2.0 * rest * way) + (d - c) * (way * way);
    (point, to.normalized())
}

/// What lies behind text that is marked.
fn marked(c: Colors) -> Color32 {
    c.surface.lerp_to_gamma(c.accent, 0.3)
}

/// The left and the right plate of the mark, and its core. They are the colors of the text and
/// the accent, so the mark fits the window in every palette. The light falls from the left.
fn mark(c: Colors) -> [Color32; 3] {
    if is_dark(c) {
        [c.text, c.quiet, c.light]
    } else {
        [c.quiet, c.text, c.light]
    }
}

/// The mark of `branding/logo.svg`: an A of two plates, which is a shield, too, and what they
/// protect. The drawing is 160 units wide.
pub fn logo(painter: &Painter, area: Rect) {
    const PARTS: u32 = 24;
    let [left, right, core] = mark(colors());
    let scale = area.width() / 160.0;
    // The edges fade over one pixel, as those of all other shapes do.
    let soft = 0.5 / painter.pixels_per_point() / scale;
    let mut mesh = Mesh::default();
    for (side, color) in [(-1.0, left), (1.0, right)] {
        let first = mesh.vertices.len() as u32;
        let mut dot = |at: Vec2, color| {
            let at = vec2(80.0 + side * (at.x - 80.0), at.y);
            mesh.colored_vertex(area.min + at * scale, color);
        };
        for part in 0..=PARTS {
            let way = part as f32 / PARTS as f32;
            let ((outer, to), (inner, back)) = (along(OUTER, way), along(INNER, way));
            let (mut out, mut into) = (vec2(to.y, -to.x) * soft, vec2(-back.y, back.x) * soft);
            if part == 0 {
                // Here the plates touch, without a gap.
                (out.x, into.x) = (0.0, 0.0);
            }
            dot(outer + out, Color32::TRANSPARENT);
            dot(outer - out, color);
            dot(inner - into, color);
            dot(inner + into, Color32::TRANSPARENT);
        }
        for corner in (0..PARTS).flat_map(|part| (0..3).map(move |step| part * 4 + step)) {
            let at = first + corner;
            mesh.add_triangle(at, at + 1, at + 4);
            mesh.add_triangle(at + 1, at + 4, at + 5);
        }
    }
    painter.add(mesh);
    let ((x, y), radius) = CORE;
    painter.circle_filled(area.min + vec2(x, y) * scale, radius * scale, core);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_window_has_a_light_of_its_own() {
        use crate::cell::Cell;
        use crate::window::own_color;
        let settings = Settings::default();
        for dark in [true, false] {
            let c = chosen(Palette::Black, dark, ACCENTS[0].1);
            let mut seen = vec![c.light];
            for id in [
                "guarded",
                "banking",
                "research_tor",
                "standard~",
                "standard+Work",
            ] {
                let cell = Cell::parse(id).unwrap();
                let light = lit(own_color(&cell, &settings).expect(id), c);
                for back in [c.base, c.page, c.surface, c.raised] {
                    assert!(contrast(light, back) >= 4.5, "{id}: {light:?} on {back:?}");
                }
                for other in &seen {
                    let far = |a: u8, b: u8| u32::from(a.abs_diff(b));
                    let far = far(light.r(), other.r())
                        + far(light.g(), other.g())
                        + far(light.b(), other.b());
                    assert!(far >= 48, "{id}: {light:?} and {other:?} look the same");
                }
                seen.push(light);
            }
        }
        // The ordinary window has none, so nobody takes it for one of the others.
        assert_eq!(
            own_color(&Cell::parse("standard").unwrap(), &settings),
            None
        );
    }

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
                // Checkboxes and scroll bars lie on these.
                for back in [c.base, c.page, c.surface] {
                    assert!(
                        contrast(c.solid, back) >= 3.0,
                        "{palette:?} {dark} {back:?}"
                    );
                }
                assert!(contrast(c.on_primary, c.primary) >= 4.5, "{accent:?}");
                for back in [c.overlay, c.solid, marked(c)] {
                    let found = contrast(c.text, back);
                    assert!(found >= 4.5, "{palette:?} {dark} {back:?}: {found}");
                }
            }
        }
    }

    #[test]
    fn text_on_glass_is_readable_above_any_page() {
        for (palette, dark) in Palette::ALL
            .iter()
            .flat_map(|(palette, _)| [(*palette, true), (*palette, false)])
        {
            let c = chosen(palette, dark, ACCENTS[0].1);
            COLORS.set(c);
            let [low, high] = glass();
            // Black, white and every pure color between them.
            for page in 0..8_u8 {
                let part = |bit: u8, menu: u8| {
                    let page = f32::from(page >> bit & 1);
                    let below = low + (high - low) * page;
                    let menu = f32::from(menu) / 255.0;
                    ((menu * (1.0 - CLEAR) + below * CLEAR) * 255.0).round() as u8
                };
                let menu = c.raised;
                let seen =
                    Color32::from_rgb(part(0, menu.r()), part(1, menu.g()), part(2, menu.b()));
                for text in [c.text, c.quiet, c.warning, c.error] {
                    let found = contrast(text, seen);
                    assert!(
                        found >= 4.5,
                        "{palette:?} {dark} {page:03b} {text:?}: {found}"
                    );
                }
            }
        }
        COLORS.set(DARK);
    }

    #[test]
    fn every_drawing_shows_the_same_mark() {
        let light = include_str!("../branding/logo.svg");
        let dark = include_str!("../branding/logo-dark.svg");
        let icon = include_str!("../branding/icon.svg");
        let pictures = include_str!("../branding/icons.ps1");
        let setup = include_str!("../setup/src/window.rs");
        let hex = |c: Color32| format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
        for (drawing, colors) in [(light, LIGHT), (dark, DARK), (icon, DARK)] {
            for color in mark(colors).map(hex) {
                assert!(drawing.contains(&color), "{color}");
            }
        }
        let point = |(x, y): (f32, f32)| format!("{x} {y}");
        let [o, i] = [OUTER, INNER].map(|line| line.map(point));
        let (foot, start) = (INNER[3].0, format!("M{}C{} {} {}", o[0], o[1], o[2], o[3]));
        let plate = format!("{start}H{foot}C{} {} {}Z", i[2], i[1], i[0]);
        let ((x, y), radius) = CORE;
        let core = format!(r#"<circle cx="{x}" cy="{y}" r="{radius}""#);
        for drawing in [light, dark, icon] {
            assert!(drawing.contains(&plate), "{plate}");
            assert!(drawing.contains(&core), "{core}");
        }
        for line in [OUTER, INNER] {
            let pairs = line.map(|(x, y)| format!("({x}, {y})")).join(", ");
            assert!(pictures.contains(&pairs), "{pairs}");
            assert!(setup.contains(&format!("[{pairs}]")), "{pairs}");
        }
    }

    #[test]
    fn the_core_never_touches_the_plates() {
        for part in 0..=20 {
            let way = part as f32 / 20.0;
            let ((outer, _), (inner, _)) = (along(OUTER, way), along(INNER, way));
            assert!(outer.x <= 150.0 && outer.y >= 10.0 && outer.y <= 150.0);
            let ((x, y), radius) = CORE;
            assert!((inner - vec2(x, y)).length() > radius + 6.0, "{way}");
        }
    }

    #[test]
    fn the_usual_colors_are_those_of_the_brand() {
        let brand = include_str!("../branding/palette.json");
        let c = DARK;
        for c in [
            c.base,
            c.page,
            c.surface,
            c.raised,
            c.overlay,
            c.edge,
            c.solid,
            c.text,
            c.quiet,
            c.accent,
            c.on_primary,
        ] {
            let name = format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
            assert!(brand.contains(&name), "{name}");
        }
    }
}
