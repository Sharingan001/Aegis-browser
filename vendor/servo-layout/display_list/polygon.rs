/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 102: `clip-path: polygon()` (D-100). Servo drew the whole box, so arrows that sites cut
//! out of a square were squares. The shape becomes a gray picture, as a mask does (`mask.rs`).

use style::values::computed::Length;
use style::values::computed::basic_shape::{BasicShape, ClipPath};
use style::values::generics::basic_shape::{FillRule, ShapeBox, ShapeGeometryBox};
use webrender_api::units::{LayoutPoint, LayoutRect, LayoutSize};
use webrender_api::{ClipChainId, SpatialId};

use super::mask::{Layer, MOST_DOTS};
use super::{DisplayListBuilder, StackingContext, ToWebRender};
use crate::fragment_tree::BoxFragment;

/// Into so many lines each row of dots is cut, so that slanted edges are smooth.
const LINES: usize = 4;

/// A shape with corners. They count from the corner of the picture that it is drawn in.
#[derive(Clone, PartialEq)]
pub(super) struct Polygon {
    corners: Vec<LayoutPoint>,
    even_odd: bool,
}

impl DisplayListBuilder<'_> {
    /// Adds the polygon that cuts a box to the clips of its stacking context.
    pub(super) fn add_polygon(
        &mut self,
        clip_chain_id: Option<ClipChainId>,
        spatial_id: SpatialId,
        stacking_context: &StackingContext,
        fragment: &BoxFragment,
    ) -> Option<ClipChainId> {
        let style = fragment.style();
        let ClipPath::Shape(shape, shape_box) = &style.get_svg().clip_path else {
            return clip_chain_id;
        };
        let BasicShape::Polygon(polygon) = &**shape else {
            return clip_chain_id;
        };
        let to_page = |rect: crate::geom::PhysicalRect<_>| {
            rect.translate(stacking_context.containing_block_origin.to_vector())
                .to_webrender()
        };
        let around = match shape_box {
            ShapeGeometryBox::ShapeBox(ShapeBox::ContentBox) => to_page(fragment.content_rect()),
            ShapeGeometryBox::ShapeBox(ShapeBox::PaddingBox) => to_page(fragment.padding_rect()),
            ShapeGeometryBox::ShapeBox(ShapeBox::MarginBox) => to_page(fragment.margin_rect()),
            _ => to_page(fragment.border_rect()),
        };
        let (width, height) = (Length::new(around.width()), Length::new(around.height()));
        let corners: Vec<_> = polygon
            .coordinates
            .iter()
            .map(|corner| {
                LayoutPoint::new(
                    around.min.x + corner.0.resolve(width).px(),
                    around.min.y + corner.1.resolve(height).px(),
                )
            })
            .collect();
        // What lies inside the box can reach out of it, but not endlessly.
        let bounds = LayoutRect::from_points(&corners)
            .intersection_unchecked(&around.inflate(around.width(), around.height()));
        // What is left of a box without a size, or of a shape beside it, is nothing.
        if bounds.is_empty() {
            let nothing = LayoutRect::from_origin_and_size(around.min, LayoutSize::zero());
            let nothing = self.wr().define_clip_rect(spatial_id, nothing);
            return Some(self.wr().define_clip_chain(clip_chain_id, [nothing]));
        }
        let scale = self
            .device_pixel_ratio
            .get()
            .min(MOST_DOTS / bounds.width().max(bounds.height()));
        let dots = |length: f32| (length * scale).round().clamp(1.0, MOST_DOTS) as i32;
        let dots = (dots(bounds.width()), dots(bounds.height()));
        let polygon = Polygon {
            corners: corners
                .into_iter()
                .map(|corner| corner - bounds.min.to_vector())
                .collect(),
            even_odd: polygon.fill == FillRule::Evenodd,
        };
        let layers = vec![Layer::polygon(polygon, bounds.size())];
        match self.clip_with(layers, &[None], dots, bounds, spatial_id) {
            Some(clip) => Some(self.wr().define_clip_chain(clip_chain_id, [clip])),
            None => clip_chain_id,
        }
    }
}

impl Polygon {
    /// How much of each dot lies inside, from 0 to 255.
    pub(super) fn draw(&self, (width, height): (i32, i32), size: LayoutSize) -> Vec<u8> {
        let (width, height) = (width as usize, height as usize);
        let (across, down) = (size.width / width as f32, size.height / height as f32);
        let mut picture = Vec::with_capacity(width * height);
        let mut crossings: Vec<(f32, i32)> = Vec::new();
        for row in 0..height {
            let mut inside = vec![0.0_f32; width];
            for line in 0..LINES {
                let y = (row as f32 + (line as f32 + 0.5) / LINES as f32) * down;
                crossings.clear();
                let next = self.corners.iter().cycle().skip(1);
                for (from, to) in self.corners.iter().zip(next) {
                    if (from.y <= y) != (to.y <= y) {
                        let x = from.x + (y - from.y) / (to.y - from.y) * (to.x - from.x);
                        crossings.push((x / across, if to.y > from.y { 1 } else { -1 }));
                    }
                }
                crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut turns = 0;
                for pair in crossings.windows(2) {
                    turns += if self.even_odd { 1 } else { pair[0].1 };
                    let is_inside = if self.even_odd { turns % 2 == 1 } else { turns != 0 };
                    let limits = 0.0..=width as f32;
                    let begin = pair[0].0.clamp(*limits.start(), *limits.end());
                    let end = pair[1].0.clamp(*limits.start(), *limits.end());
                    if is_inside && end > begin {
                        let last = (end.ceil() as usize).min(width);
                        for dot in begin as usize..last {
                            let part = end.min(dot as f32 + 1.0) - begin.max(dot as f32);
                            inside[dot] += part / LINES as f32;
                        }
                    }
                }
            }
            picture.extend(inside.iter().map(|part| (part.min(1.0) * 255.0).round() as u8));
        }
        picture
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(corners: &[(f32, f32)], even_odd: bool) -> Vec<Vec<u8>> {
        let corners = corners.iter().map(|(x, y)| LayoutPoint::new(*x, *y)).collect();
        let picture = Polygon { corners, even_odd }.draw((8, 8), LayoutSize::new(8.0, 8.0));
        picture.chunks(8).map(<[u8]>::to_vec).collect()
    }

    #[test]
    fn a_shape_is_cut_out() {
        // The arrow of IMDb: the lower middle of a square.
        let arrow = drawn(&[(0.0, 8.0), (4.0, 4.0), (8.0, 8.0)], false);
        assert!(arrow[..4].iter().flatten().all(|part| *part == 0));
        assert_eq!(arrow[7], [128, 255, 255, 255, 255, 255, 255, 128]);
        assert_eq!(arrow[4], [0, 0, 0, 128, 128, 0, 0, 0]);
        // The whole box, and half of a dot.
        let whole = drawn(&[(0.0, 0.0), (8.0, 0.0), (8.0, 8.0), (0.0, 8.0)], false);
        assert!(whole.iter().flatten().all(|part| *part == 255));
        let half = drawn(&[(0.5, 0.0), (8.0, 0.0), (8.0, 8.0), (0.5, 8.0)], false);
        assert_eq!(half[3][..3], [128, 255, 255]);
        // What reaches out of the picture is cut off.
        let large = drawn(&[(-99.0, -99.0), (99.0, -99.0), (99.0, 4.0), (-99.0, 4.0)], false);
        assert!(large[3] == [255; 8] && large[4] == [0; 8]);
    }

    #[test]
    fn two_rules_say_what_is_inside() {
        // A square with another one in it, both in the same direction.
        let squares = [
            (0.0, 0.0),
            (8.0, 0.0),
            (8.0, 8.0),
            (0.0, 8.0),
            (0.0, 0.0),
            (2.0, 2.0),
            (6.0, 2.0),
            (6.0, 6.0),
            (2.0, 6.0),
            (2.0, 2.0),
        ];
        assert_eq!(drawn(&squares, false)[4][4], 255);
        assert_eq!(drawn(&squares, true)[4][4], 0);
        assert_eq!(drawn(&squares, true)[4][0], 255);
        assert!(drawn(&[], false).iter().flatten().all(|part| *part == 0));
    }
}
