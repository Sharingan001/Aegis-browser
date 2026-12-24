//! How Aegis looks: colors, fonts, sizes and motion, all in one place. The dark colors are
//! those of `branding/palette.json`; all others and the accent are checked for contrast.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Arc;

use egui::ecolor::Hsva;
use egui::epaint::CubicBezierShape;
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Painter, Rect,
    RichText, Shape, Stroke, TextStyle, vec2,
};

use crate::settings::{ACCENTS, Density, Palette, Settings};

#[derive(Clone, Copy, Debug)]
pub struct Colors {
    /// The deepest layer: the title bar, text fields and Aegis's own pages.
    pub base: Color32,
    pub surface: Color32,
    pub raised: Color32,
    /// Edges, and what the pointer is on.
    pub overlay: Color32,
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
    base: rgb(0x0b0f19),
    surface: rgb(0x111827),
    raised: rgb(0x1f2937),
    overlay: rgb(0x374151),
    text: rgb(0xf9fafb),
    quiet: rgb(0x9ca3af),
    accent: rgb(0x38bdf8),
    primary: rgb(0x0369a1),
    solid: rgb(0x6b7280),
    warning: rgb(0xfbbf24),
    error: rgb(0xf87171),
};

const LIGHT: Colors = Colors {
    base: rgb(0xeef0f4),
    surface: rgb(0xf8f9fb),
    raised: rgb(0xffffff),
    overlay: rgb(0xd1d5db),
    text: rgb(0x111827),
    quiet: rgb(0x4b5563),
    accent: rgb(0x0369a1),
    primary: rgb(0x0369a1),
    solid: rgb(0x7c8594),
    warning: rgb(0x92400e),
    error: rgb(0xb91c1c),
};

/// Base, surface, raised, overlay, text, quiet and solid.
type Shades = [u32; 7];

/// The other palettes change only the shades, dark and then light. What warns looks the same
/// in all of them.
fn shades(palette: Palette) -> Option<(Shades, Shades)> {
    #[rustfmt::skip]
    let shades = match palette {
        Palette::Aegis => return None,
        Palette::Midnight => (
            [0x000000, 0x0b0b0c, 0x19191b, 0x2f2f33, 0xf5f5f6, 0xa1a1aa, 0x6b6b73],
            [0xeeeeef, 0xf8f8f8, 0xffffff, 0xd4d4d8, 0x18181b, 0x52525b, 0x83838d],
        ),
        Palette::Dusk => (
            [0x130f1e, 0x1b1629, 0x292139, 0x443a5b, 0xfaf8ff, 0xaca4be, 0x736889],
            [0xf0edf7, 0xf9f7fc, 0xffffff, 0xd8d1e6, 0x1f1630, 0x594f6e, 0x8b7fa4],
        ),
        Palette::Forest => (
            [0x0a1410, 0x101d17, 0x1b2c24, 0x32493d, 0xf5fbf8, 0x9cb1a6, 0x586d62],
            [0xeaf1ed, 0xf6faf8, 0xffffff, 0xcad8d0, 0x10241b, 0x43574c, 0x788d7f],
        ),
        Palette::Ember => (
            [0x17110d, 0x201812, 0x30251d, 0x4c3d32, 0xfdf9f5, 0xb8a99b, 0x7a6a5d],
            [0xf4efe7, 0xfbf8f3, 0xffffff, 0xddd3c5, 0x2a1f15, 0x5e5041, 0x968672],
        ),
    };
    Some(shades)
}

thread_local! {
    static COLORS: Cell<Colors> = const { Cell::new(DARK) };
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
            surface,
            raised,
            overlay,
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
}

/// An edge one point wide.
pub fn line(color: Color32) -> Stroke {
    Stroke::new(1.0_f32, color)
}

fn family(name: &str) -> FontFamily {
    FontFamily::Name(name.into())
}

pub fn icon(icon: char, size: f32) -> RichText {
    RichText::new(icon).font(FontId::new(size, family("icons")))
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let folder = std::env::var_os("SystemRoot").map(|root| PathBuf::from(root).join("Fonts"));
    let ordinary = fonts.families[&FontFamily::Proportional].clone();
    // The first file that exists is used. Without any, the built-in font takes over.
    for (family, files) in [
        (FontFamily::Proportional, &["segoeui.ttf"][..]),
        (family("strong"), &["seguisb.ttf", "segoeui.ttf"]),
        (family("icons"), &["SegoeIcons.ttf", "segmdl2.ttf"]),
    ] {
        let mut names = ordinary.clone();
        let found = files.iter().find_map(|file| {
            let data = std::fs::read(folder.as_ref()?.join(file)).ok()?;
            Some((*file, data))
        });
        if let Some((file, data)) = found {
            fonts
                .font_data
                .insert(file.into(), Arc::new(FontData::from_owned(data)));
            names.insert(0, file.into());
        }
        fonts.families.insert(family, names);
    }
    fonts
}

/// Loads the fonts. Call it once, before the first frame.
pub fn load(ctx: &Context) {
    ctx.set_fonts(fonts());
}

/// Puts the user's choices in place. `moving` is false where nothing may be animated.
pub fn apply(ctx: &Context, settings: &Settings, dark: bool, moving: bool) {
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
        Density::Comfortable => (vec2(10.0, 10.0), vec2(14.0, 8.0), 34.0),
        Density::Standard => (vec2(8.0, 6.0), vec2(12.0, 6.0), 30.0),
        Density::Compact => (vec2(6.0, 3.0), vec2(9.0, 3.0), 24.0),
    };
    ctx.style_mut_of(theme, |style| {
        for (name, size, font) in [
            (TextStyle::Small, 12.0, FontFamily::Proportional),
            (TextStyle::Body, 14.0, FontFamily::Proportional),
            (TextStyle::Button, 14.0, FontFamily::Proportional),
            (TextStyle::Heading, 20.0, family("strong")),
            (TextStyle::Monospace, 13.0, FontFamily::Monospace),
        ] {
            style.text_styles.insert(name, FontId::new(size, font));
        }
        style.animation_time = if moving { 0.12 } else { 0.0 };
        style.spacing.item_spacing = gap;
        style.spacing.button_padding = padding;
        style.spacing.interact_size.y = height;
        style.spacing.icon_width = 20.0;
        style.spacing.combo_width = 180.0;
        // Room of its own, so that the bar never covers a control.
        style.spacing.scroll.floating_allocated_width = 10.0;

        let visuals = &mut style.visuals;
        visuals.panel_fill = colors.surface;
        visuals.window_fill = colors.raised;
        visuals.window_stroke = line(colors.overlay);
        visuals.extreme_bg_color = if dark { colors.base } else { colors.raised };
        visuals.code_bg_color = colors.base;
        visuals.faint_bg_color = colors.raised;
        visuals.weak_text_color = Some(colors.quiet);
        visuals.hyperlink_color = colors.accent;
        visuals.warn_fg_color = colors.warning;
        visuals.error_fg_color = colors.error;
        visuals.selection.bg_fill = colors.primary;
        visuals.selection.stroke = line(Color32::WHITE);
        let widgets = &mut visuals.widgets;
        for (state, fill, edge) in [
            (&mut widgets.noninteractive, colors.surface, colors.raised),
            (&mut widgets.inactive, colors.raised, colors.overlay),
            (&mut widgets.hovered, colors.overlay, colors.overlay),
            (&mut widgets.active, colors.overlay, colors.accent),
            (&mut widgets.open, colors.overlay, colors.overlay),
        ] {
            state.bg_fill = colors.solid;
            state.weak_bg_fill = fill;
            state.bg_stroke = line(edge);
            state.fg_stroke = line(colors.text);
            state.corner_radius = CornerRadius::same(7);
            state.expansion = 0.0;
        }
        if !dark {
            widgets.noninteractive.bg_stroke = line(colors.overlay);
        }
    });
}

/// The shield of `branding/logo.svg`, whose drawing is 160 units wide.
pub fn logo(painter: &Painter, area: Rect) {
    // The same colors in every theme, like any logo.
    let (base, text, accent) = (DARK.base, DARK.text, DARK.accent);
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
                for back in [c.base, c.surface, c.raised] {
                    for text in [c.text, c.quiet, c.accent, c.warning, c.error] {
                        assert!(
                            contrast(text, back) >= 4.5,
                            "{palette:?} {accent:?}: {text:?} on {back:?}"
                        );
                    }
                }
                // Checkboxes and scroll bars lie on these two.
                for back in [c.base, c.surface] {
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
    fn the_usual_colors_are_those_of_the_brand() {
        let brand = include_str!("../branding/palette.json");
        let c = DARK;
        for c in [
            c.base, c.surface, c.raised, c.overlay, c.solid, c.text, c.quiet, c.accent,
        ] {
            let name = format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
            assert!(brand.contains(&name), "{name}");
        }
    }
}
