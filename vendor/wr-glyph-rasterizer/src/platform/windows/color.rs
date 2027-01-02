/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at http://mozilla.org/MPL/2.0/. */

//! Aegis patch 98: letters with several colors, which are emojis. DirectWrite only gives their
//! outlines here. What draws them is the library that also draws `<canvas>`.
//!
//! Only fonts that are installed in Windows get here. One that a page brings could be made so that
//! drawing it takes for ever, and this is not the process of the page.

use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use api::units::DeviceIntRect;
use api::ColorU;
use memmap2::Mmap;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use vello_cpu::kurbo::Affine;
use vello_cpu::peniko::{Blob, Color, FontData};
use vello_cpu::{Glyph, Pixmap, RenderContext, RenderSettings, Resources};

/// No letter needs more: WebRender draws them in at most 320 pixels and makes them larger.
const LARGEST_SIDE: i32 = 2048;

/// A file of Windows with letters in several colors.
pub struct ColorFont(FontData);

/// A letter as WebRender wants it: BGRA with the transparency in the colors.
pub struct ColorGlyph {
    /// Where it lies from the start of the letter on the line, with y downward.
    pub area: DeviceIntRect,
    pub bytes: Vec<u8>,
}

impl ColorFont {
    pub fn open(path: &Path, index: u32) -> Option<ColorFont> {
        let file = File::open(path).ok()?;
        // The file of the emojis has 13 MB. This way it is in memory once for all programs.
        // Safety: Windows does not let anybody change a file that is mapped.
        let data: Arc<Mmap> = Arc::new(unsafe { Mmap::map(&file) }.ok()?);
        FontRef::from_index(&data, index).ok()?;
        Some(ColorFont(FontData::new(Blob::new(data), index)))
    }

    /// Nothing if this letter has only one color. `outline` is where it lies without colors, and
    /// `shape` how it is slanted or mirrored.
    pub fn draw(
        &self,
        glyph: u32,
        size: f32,
        outline: DeviceIntRect,
        shape: [f64; 6],
        color: ColorU,
    ) -> Option<ColorGlyph> {
        let font = FontRef::from_index(self.0.data.data(), self.0.index).ok()?;
        font.color_glyphs().get(GlyphId::new(glyph))?;

        // The colors may reach further than the outline, so there is room around it. What of that
        // stays empty is cut off below.
        let (side, room) = (size.ceil() as i32, (size / 4.0).ceil() as i32 + 1);
        let left = outline.min.x.min(0) - room;
        let top = outline.min.y.min(-side) - room;
        let width = outline.max.x.max(side) + room - left;
        let height = outline.max.y.max(0) + room - top;
        if width > LARGEST_SIDE || height > LARGEST_SIDE {
            return None;
        }

        let settings = RenderSettings { num_threads: 0, ..Default::default() };
        let mut resources = Resources::new();
        let mut picture = Pixmap::new(width as u16, height as u16);
        let mut context = RenderContext::new_with(width as u16, height as u16, settings);
        // For the parts of a letter that have the color of the text.
        context.set_paint(Color::from_rgba8(color.r, color.g, color.b, 255));
        context.set_transform(Affine::translate((-left as f64, -top as f64)) * Affine::new(shape));
        context
            .glyph_run(&mut resources, &self.0)
            .font_size(size)
            .hint(false)
            .fill_glyphs(std::iter::once(Glyph { id: glyph, x: 0.0, y: 0.0 }));
        context.flush();
        context.render(&mut picture, &mut resources);

        cut(picture.data_as_u8_slice(), width as usize, height as usize).map(|(area, bytes)| {
            ColorGlyph { area: area.translate(api::units::DeviceIntVector2D::new(left, top)), bytes }
        })
    }
}

/// The part of a picture that is not empty, and its pixels in the order of WebRender.
fn cut(pixels: &[u8], width: usize, height: usize) -> Option<(DeviceIntRect, Vec<u8>)> {
    let is_empty = |x: usize, y: usize| pixels[(y * width + x) * 4 + 3] == 0;
    let top = (0..height).find(|y| (0..width).any(|x| !is_empty(x, *y)))?;
    let bottom = (top..height).rev().find(|y| (0..width).any(|x| !is_empty(x, *y)))? + 1;
    let left = (0..width).find(|x| (top..bottom).any(|y| !is_empty(*x, y)))?;
    let right = (left..width).rev().find(|x| (top..bottom).any(|y| !is_empty(*x, y)))? + 1;
    let bytes = (top..bottom)
        .flat_map(|y| pixels[(y * width + left) * 4..(y * width + right) * 4].chunks_exact(4))
        .flat_map(|pixel| [pixel[2], pixel[1], pixel[0], pixel[3]])
        .collect();
    let area = DeviceIntRect::new(
        (left as i32, top as i32).into(),
        (right as i32, bottom as i32).into(),
    );
    Some((area, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emoji(text: char, size: f32) -> Option<ColorGlyph> {
        let windows = std::env::var("SystemRoot").unwrap();
        let path = Path::new(&windows).join("Fonts\\seguiemj.ttf");
        let font = ColorFont::open(&path, 0).unwrap();
        let glyph = FontRef::from_index(font.0.data.data(), 0).unwrap().charmap().map(text).unwrap();
        let shape = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        font.draw(glyph.to_u32(), size, DeviceIntRect::zero(), shape, ColorU::new(0, 0, 0, 255))
    }

    /// Every Windows since 8.1 has this font.
    #[test]
    fn emojis_have_colors() {
        let heart = emoji('\u{2764}', 40.0).unwrap();
        let (width, height) = (heart.area.width(), heart.area.height());
        assert!((20..60).contains(&width) && (20..60).contains(&height), "{:?}", heart.area);
        assert_eq!(heart.bytes.len(), (width * height * 4) as usize);
        // It stands on the line, and its middle is red.
        assert!(heart.area.min.y < -20 && heart.area.max.y < 20, "{:?}", heart.area);
        let middle = ((height / 2 * width + width / 2) * 4) as usize;
        let [blue, green, red, alpha] = heart.bytes[middle..middle + 4] else { unreachable!() };
        assert!(red > 180 && green < 120 && blue < 140 && alpha == 255, "{} {} {}", red, green, blue);
        // Nothing around it is empty.
        let row = |y: i32| (0..width).any(|x| heart.bytes[((y * width + x) * 4 + 3) as usize] > 0);
        assert!(row(0) && row(height - 1));
    }

    #[test]
    fn other_letters_are_drawn_as_before() {
        assert!(emoji('1', 40.0).is_none());
        assert!(emoji('\u{2764}', 40_000.0).is_none());
    }
}
