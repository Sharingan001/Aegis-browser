//! Aegis patch 83: the color of the page also where the page has not painted yet.
//!
//! When the window or the page gets larger, its scripts and its layout need a moment. Until
//! then Servo showed the color of the browser, white, beside a dark page.

use std::collections::VecDeque;

use webrender_api::units::LayoutRect;
use webrender_api::{
    BuiltDisplayList, ClipChainId, ColorF, DisplayItem, Epoch, PropertyBinding, SpatialId,
};

/// The colors that a page has had. A new one counts from the picture that shows it.
#[derive(Default)]
pub(crate) struct PageColors {
    shown: Option<ColorF>,
    coming: VecDeque<(Epoch, Option<ColorF>)>,
}

impl PageColors {
    pub(crate) fn add(&mut self, epoch: Epoch, color: Option<ColorF>) {
        let last = self.coming.back().map_or(self.shown, |(_, color)| *color);
        if color != last {
            self.coming.push_back((epoch, color));
        }
    }

    /// The color while the picture shows this epoch of the page.
    pub(crate) fn at(&mut self, shown: Epoch) -> Option<ColorF> {
        while let Some((_, color)) = self.coming.pop_front_if(|(epoch, _)| *epoch <= shown) {
            self.shown = color;
        }
        self.shown
    }
}

/// The color that is behind all of a page, if there is one. It must be the first that the page
/// paints, cover all of it, and let nothing through: then a finished page never shows it twice.
pub(crate) fn page_color(
    list: &BuiltDisplayList,
    whole: LayoutRect,
    frame: SpatialId,
) -> Option<ColorF> {
    let mut found = None;
    let mut items = list.iter();
    while let Some(item) = items.next() {
        match item.item() {
            DisplayItem::Rectangle(item) => match item.color {
                PropertyBinding::Value(color)
                    if color.a >= 1.0 &&
                        item.common.spatial_id == frame &&
                        item.common.clip_chain_id == ClipChainId::INVALID &&
                        item.common.clip_rect.contains_box(&whole) &&
                        item.bounds.contains_box(&whole) =>
                {
                    found = Some(color);
                },
                _ => break,
            },
            // These paint nothing.
            DisplayItem::HitTest(..) |
            DisplayItem::RectClip(..) |
            DisplayItem::RoundedRectClip(..) |
            DisplayItem::ImageMaskClip(..) |
            DisplayItem::ClipChain(..) |
            DisplayItem::PushReferenceFrame(..) |
            DisplayItem::PopReferenceFrame => {},
            _ => break,
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use webrender_api::units::{LayoutPoint, LayoutSize};
    use webrender_api::{
        CommonItemProperties, DisplayListBuilder, PipelineId, PrimitiveFlags, SpaceAndClipInfo,
    };

    use super::*;

    const GREEN: ColorF = ColorF { r: 0.1, g: 0.4, b: 0.3, a: 1.0 };
    const DARK: ColorF = ColorF { r: 0.1, g: 0.1, b: 0.1, a: 1.0 };
    const GLASS: ColorF = ColorF { r: 0.1, g: 0.4, b: 0.3, a: 0.5 };

    fn sized(width: f32, height: f32) -> LayoutRect {
        LayoutRect::from_origin_and_size(LayoutPoint::zero(), LayoutSize::new(width, height))
    }

    fn color_of(rects: &[(LayoutRect, ColorF, bool)]) -> Option<ColorF> {
        let pipeline = PipelineId(1, 1);
        let frame = SpatialId::root_scroll_node(pipeline);
        let mut builder = DisplayListBuilder::new(pipeline);
        builder.begin();
        let clip = builder.define_clip_rect(frame, sized(10.0, 10.0));
        let clip = builder.define_clip_chain(None, [clip]);
        builder.push_hit_test(
            sized(800.0, 600.0),
            ClipChainId::INVALID,
            SpatialId::root_reference_frame(pipeline),
            PrimitiveFlags::default(),
            (0, 0),
        );
        for (rect, color, clipped) in rects {
            let place = SpaceAndClipInfo {
                spatial_id: frame,
                clip_chain_id: if *clipped { clip } else { ClipChainId::INVALID },
            };
            builder.push_rect(&CommonItemProperties::new(*rect, place), *rect, *color);
        }
        page_color(&builder.end().1, sized(800.0, 2000.0), frame)
    }

    #[test]
    fn only_a_color_behind_the_whole_page_counts() {
        let whole = sized(800.0, 2000.0);
        let part = sized(800.0, 600.0);
        assert_eq!(color_of(&[]), None);
        assert_eq!(color_of(&[(whole, GREEN, false)]), Some(GREEN));
        assert_eq!(color_of(&[(part, GREEN, false)]), None);
        assert_eq!(color_of(&[(whole, GLASS, false)]), None);
        assert_eq!(color_of(&[(whole, GREEN, true)]), None);
        // The page's own color lies on the dark one that Aegis puts behind dark pages.
        let own = [(whole, DARK, false), (whole, GREEN, false), (part, DARK, false)];
        assert_eq!(color_of(&own), Some(GREEN));
        // What comes after something else is not behind it.
        assert_eq!(color_of(&[(part, DARK, false), (whole, GREEN, false)]), None);
    }

    #[test]
    fn a_color_counts_from_the_picture_that_shows_it() {
        let mut colors = PageColors::default();
        colors.add(Epoch(1), None);
        colors.add(Epoch(2), Some(GREEN));
        colors.add(Epoch(3), Some(GREEN));
        colors.add(Epoch(5), Some(DARK));
        assert_eq!(colors.at(Epoch(1)), None);
        assert_eq!(colors.at(Epoch(2)), Some(GREEN));
        assert_eq!(colors.at(Epoch(4)), Some(GREEN));
        assert_eq!(colors.at(Epoch(5)), Some(DARK));
        colors.add(Epoch(6), None);
        assert_eq!(colors.at(Epoch(5)), Some(DARK));
        assert_eq!(colors.at(Epoch(9)), None);
        assert!(colors.coming.is_empty());
    }
}
