//! How Aegis looks: the colors of `branding/palette.json`, and the fonts of Windows.

use std::path::PathBuf;
use std::sync::Arc;

use egui::epaint::CubicBezierShape;
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Painter, Rect,
    RichText, Shape, Stroke, TextStyle, Theme, vec2,
};

pub const BASE: Color32 = Color32::from_rgb(0x0b, 0x0f, 0x19);
pub const SURFACE: Color32 = Color32::from_rgb(0x11, 0x18, 0x27);
pub const RAISED: Color32 = Color32::from_rgb(0x1f, 0x29, 0x37);
pub const OVERLAY: Color32 = Color32::from_rgb(0x37, 0x41, 0x51);
pub const TEXT: Color32 = Color32::from_rgb(0xf9, 0xfa, 0xfb);
pub const QUIET: Color32 = Color32::from_rgb(0x9c, 0xa3, 0xaf);
pub const ACCENT: Color32 = Color32::from_rgb(0x38, 0xbd, 0xf8);
/// Fills the one button that Aegis recommends. White text stays readable on it.
pub const PRIMARY: Color32 = Color32::from_rgb(0x03, 0x69, 0xa1);
/// Checkboxes and scroll bars, which have to stand out without text.
const BOX: Color32 = Color32::from_rgb(0x6b, 0x72, 0x80);
const WARNING: Color32 = Color32::from_rgb(0xfb, 0xbf, 0x24);
const ERROR: Color32 = Color32::from_rgb(0xf8, 0x71, 0x71);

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

/// `moving` is false when the user switched off animations in Windows.
pub fn apply(ctx: &Context, moving: bool) {
    ctx.set_fonts(fonts());
    ctx.set_theme(Theme::Dark);
    ctx.style_mut_of(Theme::Dark, |style| {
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
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(12.0, 6.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.icon_width = 20.0;

        let visuals = &mut style.visuals;
        visuals.panel_fill = SURFACE;
        visuals.window_fill = RAISED;
        visuals.window_stroke = line(OVERLAY);
        visuals.extreme_bg_color = BASE;
        visuals.code_bg_color = BASE;
        visuals.faint_bg_color = RAISED;
        visuals.weak_text_color = Some(QUIET);
        visuals.hyperlink_color = ACCENT;
        visuals.warn_fg_color = WARNING;
        visuals.error_fg_color = ERROR;
        visuals.selection.bg_fill = PRIMARY;
        visuals.selection.stroke = line(TEXT);
        let widgets = &mut visuals.widgets;
        for (state, fill, edge, text) in [
            (&mut widgets.noninteractive, SURFACE, RAISED, TEXT),
            (&mut widgets.inactive, RAISED, OVERLAY, TEXT),
            (&mut widgets.hovered, OVERLAY, OVERLAY, TEXT),
            (&mut widgets.active, OVERLAY, ACCENT, TEXT),
            (&mut widgets.open, OVERLAY, OVERLAY, TEXT),
        ] {
            state.bg_fill = BOX;
            state.weak_bg_fill = fill;
            state.bg_stroke = line(edge);
            state.fg_stroke = line(text);
            state.corner_radius = CornerRadius::same(7);
            state.expansion = 0.0;
        }
    });
}

/// The shield of `branding/logo.svg`, whose drawing is 160 units wide.
pub fn logo(painter: &Painter, area: Rect) {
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
    let edge = Stroke::new(area.width() / 22.0, ACCENT);
    painter.add(Shape::convex_polygon(shield, BASE, edge));
    let core = [(80.0, 40.0), (115.0, 55.0), (80.0, 125.0), (45.0, 55.0)];
    let gem = [(80.0, 55.0), (95.0, 75.0), (80.0, 95.0), (65.0, 75.0)];
    for (points, fill) in [(core, ACCENT), (gem, TEXT)] {
        let points = points.map(|(x, y)| at(x, y)).to_vec();
        painter.add(Shape::convex_polygon(points, fill, Stroke::NONE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG 2 asks for 4.5 between text and what is behind it.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |c: Color32| {
            let c = egui::Rgba::from(c);
            0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b() + 0.05
        };
        light(a).max(light(b)) / light(a).min(light(b))
    }

    #[test]
    fn colors_are_readable_and_those_of_the_brand() {
        for back in [BASE, SURFACE, RAISED] {
            for text in [TEXT, QUIET, ACCENT, WARNING, ERROR] {
                assert!(contrast(text, back) >= 4.5, "{text:?} on {back:?}");
            }
        }
        assert!(contrast(TEXT, PRIMARY) >= 4.5 && contrast(TEXT, OVERLAY) >= 4.5);
        assert!(contrast(BOX, SURFACE) >= 3.0 && contrast(TEXT, BOX) >= 4.5);
        let brand = include_str!("../branding/palette.json");
        for c in [BASE, SURFACE, RAISED, OVERLAY, BOX, TEXT, QUIET, ACCENT] {
            let name = format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
            assert!(brand.contains(&name), "{name}");
        }
    }
}
