/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 39: draws the scroll bars of a page and of the boxes in it. What the mouse does
//! with them is in the script crate, in `dom/document/scroll_bar_mouse.rs`.
//!
//! A page can scroll without a new display list. So that the thumb moves too, it is in a scroll
//! frame of its own with the same name as that of the content, inside a frame that is as much
//! smaller as the thumb moves less, and that is upside down since the thumb goes the other way.
//! A third frame gives the thumb its size back.

use euclid::{SideOffsets2D, Transform3D};
use malloc_size_of_derive::MallocSizeOf;
use paint_api::display_list::{AxesScrollSensitivity, ScrollType, SpatialTreeNodeInfo};
use script::scroll_bar::{ScrollBar, WIDTH};
use servo_base::id::ScrollTreeNodeId;
use style::color::AbsoluteColor;
use style::properties::ComputedValues;
use style::values::computed::{ScrollbarColor, ScrollbarWidth};
use webrender_api::units::{LayoutPoint, LayoutRect, LayoutSize, LayoutTransform, LayoutVector2D};
use webrender_api::{
    self as wr, BorderRadius, ClipMode, ColorF, CommonItemProperties, ComplexClipRegion,
    PropertyBinding, ReferenceFrameKind, SpatialId, TransformStyle,
};

use super::{ClipId, DisplayListBuilder, rgba};

/// Seen on white and on black, where the page asks for no other color.
const COLOR: ColorF = ColorF { r: 0.5, g: 0.5, b: 0.5, a: 0.85 };

/// The scroll bars of a page or of a box.
#[derive(MallocSizeOf)]
pub(crate) struct ScrollBars {
    /// The box, without its borders.
    frame: LayoutRect,
    pub(super) scroll_node_id: ScrollTreeNodeId,
    clip_id: ClipId,
    external_id: wr::ExternalScrollId,
    /// Of the thumb and of what is behind it.
    colors: Option<(AbsoluteColor, AbsoluteColor)>,
    #[ignore_malloc_size_of = "has nothing on the heap"]
    down: Option<ScrollBar>,
    #[ignore_malloc_size_of = "has nothing on the heap"]
    right: Option<ScrollBar>,
}

impl ScrollBars {
    pub(super) fn new(
        style: &ComputedValues,
        frame: LayoutRect,
        content: LayoutRect,
        sensitivity: AxesScrollSensitivity,
        external_id: wr::ExternalScrollId,
        scroll_node_id: ScrollTreeNodeId,
        clip_id: ClipId,
    ) -> Option<Self> {
        if style.get_ui().scrollbar_width == ScrollbarWidth::None {
            return None;
        }
        let least = (content.min - frame.min).min(LayoutVector2D::zero());
        let most = (content.max - frame.max).max(LayoutVector2D::zero());
        // Not where only a script may scroll, as with `overflow: hidden`.
        let down = sensitivity.y.contains(ScrollType::InputEvents) && most.y - least.y >= 1.0;
        let right = sensitivity.x.contains(ScrollType::InputEvents) && most.x - least.x >= 1.0;
        let bars = Self {
            frame,
            scroll_node_id,
            clip_id,
            external_id,
            colors: match &style.get_inherited_ui().scrollbar_color {
                ScrollbarColor::Auto => None,
                ScrollbarColor::Colors { thumb, track } => {
                    Some((style.resolve_color(thumb), style.resolve_color(track)))
                },
            },
            down: down.then(|| ScrollBar::new(frame.height(), least.y, most.y, right)).flatten(),
            right: right.then(|| ScrollBar::new(frame.width(), least.x, most.x, down)).flatten(),
        };
        (bars.down.is_some() || bars.right.is_some()).then_some(bars)
    }

    /// A rectangle of a bar: from where, how long, how far from the page's edge, how wide.
    fn rect(&self, down: bool, start: f32, length: f32, edge: f32, width: f32) -> LayoutRect {
        let (origin, size) = if down {
            (
                LayoutPoint::new(self.frame.max.x - edge - width, self.frame.min.y + start),
                LayoutSize::new(width, length),
            )
        } else {
            (
                LayoutPoint::new(self.frame.min.x + start, self.frame.max.y - edge - width),
                LayoutSize::new(length, width),
            )
        };
        LayoutRect::from_origin_and_size(origin, size)
    }
}

impl DisplayListBuilder<'_> {
    pub(super) fn build_scroll_bars(&mut self, bars: &ScrollBars) {
        for (down, bar) in [(true, bars.down), (false, bars.right)] {
            if let Some(bar) = bar {
                self.build_scroll_bar(bars, down, bar);
            }
        }
    }

    fn build_scroll_bar(&mut self, bars: &ScrollBars, down: bool, bar: ScrollBar) {
        let spatial_id = self.spatial_id(bars.scroll_node_id);
        let clip_chain_id = self.clip_chain_id(bars.clip_id);
        let common = |rect, spatial_id| CommonItemProperties {
            clip_rect: rect,
            clip_chain_id,
            spatial_id,
            flags: wr::PrimitiveFlags::empty(),
        };
        let color = match bars.colors {
            Some((thumb, behind)) => {
                let rect = bars.rect(down, 0.0, bar.length, 0.0, WIDTH);
                self.wr().push_rect(&common(rect, spatial_id), rect, rgba(behind));
                rgba(thumb)
            },
            None => COLOR,
        };

        if bar.button > 0.0 {
            for back in [true, false] {
                let start = if back { 5.0 } else { bar.length - 9.0 };
                let rect = bars.rect(down, start, 4.0, 2.0, 8.0);
                self.build_scroll_arrow(&common(rect, spatial_id), rect, down, back, color);
            }
        }

        let frame = self.push_thumb_frame(bars, down, bar, spatial_id);
        let rect = bars.rect(down, 0.0, bar.thumb, 3.0, 6.0);
        let clip = self.wr().define_clip_rounded_rect(
            frame,
            ComplexClipRegion {
                rect,
                radii: BorderRadius::uniform(3.0),
                mode: ClipMode::Clip,
            },
        );
        let parent = (clip_chain_id != wr::ClipChainId::INVALID).then_some(clip_chain_id);
        let clip_chain_id = self.wr().define_clip_chain(parent, [clip]);
        let common = CommonItemProperties {
            clip_chain_id,
            ..common(rect, frame)
        };
        self.wr().push_rect(&common, rect, color);
    }

    /// The frame that moves with the thumb. In it, the thumb is at the beginning of the bar.
    fn push_thumb_frame(
        &mut self,
        bars: &ScrollBars,
        down: bool,
        bar: ScrollBar,
        parent: SpatialId,
    ) -> SpatialId {
        let along = |value: f32| {
            if down {
                LayoutVector2D::new(0.0, value)
            } else {
                LayoutVector2D::new(value, 0.0)
            }
        };
        // Along the bar this is how much smaller the frame is; across it the content does not
        // move the thumb at all.
        let ratio = bar.ratio.max(0.0001);
        let (x, y) = if down { (0.0001, -ratio) } else { (-ratio, 0.0001) };
        let begin = bars.frame.min.to_vector() + along(bar.thumb_at(0.0));
        let smaller = Transform3D::scale(x, y, 1.0).then_translate(begin.to_3d());
        // WebRender paints a layer in the space of its outermost scroll frame. That must not be
        // the one below, so without another one around this has to end the search for it.
        let is_simple = self.is_in_scroll_frame(bars.scroll_node_id);
        let smaller = self.push_scale_frame(parent, smaller, is_simple);
        let view = LayoutSize::new(1.0, 1.0);
        let moving = self.wr().define_scroll_frame(
            smaller,
            bars.external_id,
            LayoutRect::from_size(view * 2.0),
            LayoutRect::from_size(view),
            LayoutVector2D::zero(), /* external_scroll_offset */
            0,                      /* scroll_offset_generation */
            wr::HasScrollLinkedEffect::No,
        );
        let larger = Transform3D::translation(-bars.frame.min.x, -bars.frame.min.y, 0.0)
            .then_scale(1.0 / x, 1.0 / y, 1.0);
        self.push_scale_frame(moving, larger, true)
    }

    fn is_in_scroll_frame(&self, id: ScrollTreeNodeId) -> bool {
        let nodes = &self.paint_info.scroll_tree;
        let next = |id: &ScrollTreeNodeId| nodes.get_node(*id).parent;
        std::iter::successors(Some(id), next)
            .any(|id| matches!(nodes.get_node(id).info, SpatialTreeNodeInfo::Scroll(_)))
    }

    fn push_scale_frame(
        &mut self,
        parent: SpatialId,
        transform: LayoutTransform,
        is_2d_scale_translation: bool,
    ) -> SpatialId {
        let frame = self.wr().push_reference_frame(
            LayoutPoint::zero(),
            parent,
            TransformStyle::Flat,
            PropertyBinding::Value(transform),
            ReferenceFrameKind::Transform {
                is_2d_scale_translation,
                should_snap: false,
                paired_with_perspective: false,
            },
        );
        self.wr().pop_reference_frame();
        frame
    }

    /// The sign on a button: a triangle, made of the borders of an empty box.
    fn build_scroll_arrow(
        &mut self,
        common: &CommonItemProperties,
        rect: LayoutRect,
        down: bool,
        back: bool,
        color: ColorF,
    ) {
        let side = |color| wr::BorderSide { color, style: wr::BorderStyle::Solid };
        let (none, full) = (side(ColorF::TRANSPARENT), side(color));
        let (mut widths, mut sides) = (SideOffsets2D::new_all_same(4.0), [none; 4]);
        // The empty side is at the tip, the full one opposite to it.
        match (down, back) {
            (true, true) => (widths.top, sides[2]) = (0.0, full),
            (true, false) => (widths.bottom, sides[0]) = (0.0, full),
            (false, true) => (widths.left, sides[1]) = (0.0, full),
            (false, false) => (widths.right, sides[3]) = (0.0, full),
        }
        let [top, right, bottom, left] = sides;
        let border = wr::NormalBorder {
            top,
            right,
            bottom,
            left,
            radius: BorderRadius::zero(),
            do_aa: true,
        };
        self.wr()
            .push_border(common, rect, widths, wr::BorderDetails::Normal(border));
    }
}