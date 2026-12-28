/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 38: draws the letters of vertical text. The sizes of its boxes are in
//! `turned.rs`.
//!
//! Words lie on their side: they are drawn as always, in a frame that is turned by a quarter.
//! Chinese, Japanese and Korean letters stand upright, one below the other.
//!
//! shortcut: `text-orientation` and `text-combine-upright` are not there, and pages are told so.

use app_units::Au;
use euclid::Transform3D;
use style::logical_geometry::WritingMode;
use webrender_api::units::{LayoutPoint, LayoutTransform, LayoutVector2D};
use webrender_api::{
    GlyphInstance, PropertyBinding, ReferenceFrameKind, SpatialId, TransformStyle,
};

use super::DisplayListBuilder;
use crate::fragment_tree::TextFragment;
use crate::geom::{PhysicalPoint, PhysicalRect, PhysicalSize};

/// A text that is being drawn in a turned frame.
#[derive(Clone, Copy)]
pub(super) struct TurnedText {
    pub frame: SpatialId,
    /// Where the text is on the page.
    pub text: PhysicalRect<Au>,
}

/// Whether the lines of a vertical text run up and not down.
fn runs_up(mode: WritingMode) -> bool {
    mode.is_vertical_lr() && mode.is_sideways()
}

/// Whether a letter stands in vertical text, and does not lie on its side.
/// <https://www.unicode.org/reports/tr50/>, without its small exceptions.
pub(crate) fn stands_upright(character: char) -> bool {
    matches!(character as u32,
        0x1100..=0x11FF | 0x2E80..=0xA4CF | 0xA960..=0xA97F | 0xAC00..=0xD7FF |
        0xF900..=0xFAFF | 0xFE10..=0xFE1F | 0xFE30..=0xFE6F | 0xFF01..=0xFF60 |
        0xFFE0..=0xFFE7 | 0x1F000..=0x1FAFF | 0x20000..=0x3FFFF)
}

/// A rectangle beside a text, as it is in the turned frame of the text.
pub(super) fn in_turned_frame(
    rect: &PhysicalRect<Au>,
    text: &PhysicalRect<Au>,
    mode: WritingMode,
) -> PhysicalRect<Au> {
    let origin = if runs_up(mode) {
        PhysicalPoint::new(text.max_y() - rect.max_y(), rect.min_x() - text.min_x())
    } else {
        PhysicalPoint::new(rect.min_y() - text.min_y(), text.max_x() - rect.max_x())
    };
    PhysicalRect::new(
        origin,
        PhysicalSize::new(rect.size.height, rect.size.width),
    )
}

/// The same for a shadow.
pub(super) fn shadow_in_turned_frame(offset: LayoutVector2D, mode: WritingMode) -> LayoutVector2D {
    if runs_up(mode) {
        LayoutVector2D::new(-offset.y, offset.x)
    } else {
        LayoutVector2D::new(offset.y, -offset.x)
    }
}

impl DisplayListBuilder<'_> {
    /// Makes the turned frame of a text. Its corner is where the first line begins.
    pub(super) fn push_turned_frame(
        &mut self,
        parent: SpatialId,
        text: &PhysicalRect<Au>,
        mode: WritingMode,
        moved: LayoutVector2D,
    ) -> SpatialId {
        let (a, b, x, y) = if runs_up(mode) {
            (-1.0, 1.0, text.min_x(), text.max_y())
        } else {
            (1.0, -1.0, text.max_x(), text.min_y())
        };
        let transform: LayoutTransform = Transform3D::new_2d(
            0.0,
            a,
            b,
            0.0,
            x.to_f32_px() + moved.x,
            y.to_f32_px() + moved.y,
        );
        let frame = self.wr().push_reference_frame(
            LayoutPoint::zero(),
            parent,
            TransformStyle::Flat,
            PropertyBinding::Value(transform),
            ReferenceFrameKind::Transform {
                is_2d_scale_translation: false,
                should_snap: false,
                paired_with_perspective: false,
            },
        );
        self.wr().pop_reference_frame();
        frame
    }

    /// Collects the letters of a text that stands upright, where they are on the page.
    pub(super) fn collect_upright_glyphs(
        &mut self,
        fragment: &TextFragment,
        text: &PhysicalRect<Au>,
    ) {
        self.glyph_buffer.clear();
        let metrics = &fragment.font_metrics;
        let middle = text.min_x().to_f32_px() + text.size.width.to_f32_px() / 2.0;
        let mut top = text.min_y();
        for glyph in fragment.glyphs.iter().flat_map(|slice| slice.glyphs()) {
            // Without the space between letters.
            let size = glyph.advance().min(metrics.em_size);
            let baseline =
                top + (size - metrics.ascent - metrics.descent).scale_by(0.5) + metrics.ascent;
            let offset = glyph.offset().unwrap_or_default();
            self.glyph_buffer.push(GlyphInstance {
                index: glyph.id(),
                point: LayoutPoint::new(
                    middle - size.to_f32_px() / 2.0 + offset.x.to_f32_px(),
                    baseline.to_f32_px() + offset.y.to_f32_px(),
                ),
            });
            top += glyph.advance();
            if glyph.char_is_word_separator() {
                top += fragment.justification_adjustment;
            }
        }
    }
}

impl TextFragment {
    /// A place in this text, counted along its line and across it.
    pub(crate) fn along_the_line(&self, point: PhysicalPoint<Au>) -> PhysicalPoint<Au> {
        let mode = self.style().writing_mode;
        let size = self.base.rect().size;
        if mode.is_horizontal() {
            point
        } else if runs_up(mode) {
            PhysicalPoint::new(size.height - point.y, point.x)
        } else {
            PhysicalPoint::new(point.y, size.width - point.x)
        }
    }
}
