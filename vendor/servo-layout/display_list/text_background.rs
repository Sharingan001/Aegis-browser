/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 37: `background-clip: text`, a background that only shows in the letters. Servo
//! kept it switched off, so such texts were a colored bar.
//!
//! WebRender has no such clip, but it has the filters of SVG. The background and, some way below
//! it, the letters are painted into one picture. The filter moves the letters onto the background
//! and keeps of it what is under them.
//!
//! shortcut: lines under such texts, their shadows and pictures between them do not count as
//! letters. Paint them too if a site needs it.

use app_units::Au;
use style::Zero;
use style::properties::longhands::visibility::computed_value::T as Visibility;
use webrender_api::units::LayoutVector2D;
use webrender_api::{
    ColorF, CommonItemProperties, FilterOp, FilterOpGraphNode, FilterOpGraphPictureBufferId,
    FilterOpGraphPictureReference, MixBlendMode, PrimitiveFlags, RasterSpace, StackingContextFlags,
    TransformStyle,
};

use super::background::BackgroundPainter;
use super::paint_traversal::TraversalState;
use super::turned_text::in_turned_frame;
use super::{BuilderForBoxFragment, ClipId, DisplayListBuilder, ToWebRender, collect_glyphs};
use crate::fragment_tree::Fragment;
use crate::geom::PhysicalPoint;

impl BuilderForBoxFragment<'_> {
    /// Paints the layers of a background that only show in the letters of the box.
    pub(super) fn build_background_in_text(
        &mut self,
        builder: &mut DisplayListBuilder,
        state: &TraversalState,
        painter: &BackgroundPainter,
    ) {
        if self.border_rect.is_empty() {
            return;
        }
        // Whole pixels, or the letters would get soft edges.
        let scale = builder.device_pixel_ratio.get();
        let area = self
            .border_rect
            .scale(scale, scale)
            .round_out()
            .scale(1.0 / scale, 1.0 / scale);
        let below = LayoutVector2D::new(0.0, area.height() * 2.0);

        let from = |index| FilterOpGraphPictureReference {
            buffer_id: FilterOpGraphPictureBufferId::BufferId(index),
        };
        let node = |input, input2, subregion| FilterOpGraphNode {
            linear: false,
            input,
            input2,
            subregion,
        };
        let filters = [
            FilterOp::SVGFESourceGraphic {
                node: node(
                    Default::default(),
                    Default::default(),
                    area.union(&area.translate(below)),
                ),
            },
            FilterOp::SVGFEOffset {
                node: node(from(0), Default::default(), area),
                offset_x: 0.0,
                offset_y: -below.y,
            },
            FilterOp::SVGFECompositeIn {
                node: node(from(0), from(1), area),
            },
        ];

        let spatial_id = builder.spatial_id(state.spatial_id);
        let clip_chain_id = match state.clip_id {
            ClipId::INVALID => None,
            clip_id => Some(builder.clip_chain_id(clip_id)),
        };
        builder.wr().push_stacking_context(
            spatial_id,
            PrimitiveFlags::default(),
            clip_chain_id,
            TransformStyle::Flat,
            MixBlendMode::Normal,
            &filters,
            &[],
            RasterSpace::Screen,
            StackingContextFlags::empty(),
            None,
        );
        // The clips of the page are for the finished picture. The letters are not in their place.
        let state = TraversalState {
            clip_id: ClipId::INVALID,
            ..state.clone()
        };
        self.build_background_for_painter(builder, &state, painter);
        let common =
            builder.common_properties(&state, area.translate(below), self.fragment.style());
        paint_letters(
            builder,
            &common,
            below,
            &self.fragment.children,
            state.origin + self.fragment.content_rect().origin.to_vector(),
        );
        builder.wr().pop_stacking_context();
    }
}

fn paint_letters(
    builder: &mut DisplayListBuilder,
    common: &CommonItemProperties,
    below: LayoutVector2D,
    fragments: &[Fragment],
    origin: PhysicalPoint<Au>,
) {
    for fragment in fragments {
        match fragment {
            Fragment::Box(fragment) | Fragment::Float(fragment) => {
                let origin = origin + fragment.content_rect().origin.to_vector();
                paint_letters(builder, common, below, &fragment.children, origin);
            },
            Fragment::Positioning(fragment) => {
                let origin = origin + fragment.base.rect().origin.to_vector();
                paint_letters(builder, common, below, &fragment.children, origin);
            },
            Fragment::Text(fragment) => {
                if fragment.style().get_inherited_box().visibility != Visibility::Visible {
                    continue;
                }
                let text = fragment.base.rect().translate(origin.to_vector());
                let mode = fragment.style().writing_mode;
                let mut common = *common;
                let (mut rect, mut moved) = (text, below);
                if mode.is_vertical() && !fragment.is_upright {
                    common.spatial_id =
                        builder.push_turned_frame(common.spatial_id, &text, mode, below);
                    (rect, moved) = (in_turned_frame(&text, &text, mode), LayoutVector2D::zero());
                }
                let mut baseline_origin = rect.origin;
                baseline_origin.y += fragment.font_metrics.ascent;
                let (largest_advance, _) = collect_glyphs(
                    &mut builder.glyph_buffer,
                    &fragment.glyphs,
                    baseline_origin,
                    fragment.justification_adjustment,
                );
                if builder.glyph_buffer.is_empty() {
                    continue;
                }
                if mode.is_vertical() && fragment.is_upright {
                    builder.collect_upright_glyphs(fragment, &text);
                }
                for glyph in &mut builder.glyph_buffer {
                    glyph.point += moved;
                }
                let bounds = rect
                    .inflate(largest_advance * 2, Au::zero())
                    .to_webrender()
                    .translate(moved);
                common.clip_rect = bounds;
                builder.webrender_display_list_builder.push_text(
                    &common,
                    bounds,
                    &builder.glyph_buffer,
                    fragment.font_key,
                    ColorF::BLACK,
                    None,
                );
            },
            _ => {},
        }
    }
}