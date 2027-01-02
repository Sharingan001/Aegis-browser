/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 97: a drawing (SVG) with a `viewBox` keeps its shape in a box of another shape. It
//! was stretched, so that round icons became ovals.
//!
//! The library that draws has placed the drawing in its natural size already, and does not tell
//! how. So this reads the two attributes again, and moves it from there to where it belongs.

use std::str::FromStr;

use resvg::tiny_skia::{Size, Transform};
use resvg::usvg::roxmltree::Document;
use svgtypes::{Align, AspectRatio, ViewBox};

#[derive(Clone, Copy, Debug)]
pub(crate) struct DrawingFit {
    width: f32,
    height: f32,
    aspect: AspectRatio,
}

/// How much larger the drawing is in both directions, and the free room before it.
struct Place {
    scale: (f32, f32),
    start: (f32, f32),
}

impl DrawingFit {
    /// Nothing for a drawing without a `viewBox`: that one is stretched, as in other browsers.
    pub(crate) fn of(document: &Document) -> Option<Self> {
        let root = document.root_element();
        let view_box = ViewBox::from_str(root.attribute("viewBox")?).ok()?;
        Some(Self {
            width: view_box.w as f32,
            height: view_box.h as f32,
            aspect: root
                .attribute("preserveAspectRatio")
                .and_then(|value| AspectRatio::from_str(value).ok())
                .unwrap_or_default(),
        })
    }

    /// <https://svgwg.org/svg2-draft/coords.html#ComputingAViewportsTransform>, without the
    /// origin of the `viewBox`, which is the same in all sizes.
    fn place(&self, size: Size) -> Place {
        let (x, y) = (size.width() / self.width, size.height() / self.height);
        let scale = match (self.aspect.align, self.aspect.slice) {
            (Align::None, _) => (x, y),
            (_, true) => (x.max(y), x.max(y)),
            (_, false) => (x.min(y), x.min(y)),
        };
        let free = (
            size.width() - self.width * scale.0,
            size.height() - self.height * scale.1,
        );
        let (x, y) = match self.aspect.align {
            Align::None | Align::XMinYMin => (0., 0.),
            Align::XMidYMin => (0.5, 0.),
            Align::XMaxYMin => (1., 0.),
            Align::XMinYMid => (0., 0.5),
            Align::XMidYMid => (0.5, 0.5),
            Align::XMaxYMid => (1., 0.5),
            Align::XMinYMax => (0., 1.),
            Align::XMidYMax => (0.5, 1.),
            Align::XMaxYMax => (1., 1.),
        };
        Place {
            scale,
            start: (free.0 * x, free.1 * y),
        }
    }

    /// From the drawing in its `natural` size to that in the `wanted` one.
    pub(crate) fn transform(&self, natural: Size, wanted: Size) -> Transform {
        let (from, mut to) = (self.place(natural), self.place(wanted));
        // Sizes are whole pixels here. What that rounding leaves free is filled, or the sides of
        // pictures would be blurred.
        let is_filled = |size: f32, drawing: f32| (size - drawing).abs() < 1.01;
        if is_filled(wanted.width(), self.width * to.scale.0) &&
            is_filled(wanted.height(), self.height * to.scale.1)
        {
            to = Place {
                scale: (
                    wanted.width() / self.width,
                    wanted.height() / self.height,
                ),
                start: (0., 0.),
            };
        }
        let (x, y) = (to.scale.0 / from.scale.0, to.scale.1 / from.scale.1);
        Transform::from_row(
            x,
            0.,
            0.,
            y,
            to.start.0 - x * from.start.0,
            to.start.1 - y * from.start.1,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the corners of the `viewBox` come to lie: left, top, right, bottom.
    fn corners(attributes: &str, natural: (f32, f32), wanted: (f32, f32)) -> Option<[f32; 4]> {
        let text = format!("<svg xmlns='http://www.w3.org/2000/svg' {attributes}/>");
        let fit = DrawingFit::of(&Document::parse(&text).unwrap())?;
        let size = |(width, height)| Size::from_wh(width, height).unwrap();
        let place = fit.place(size(natural));
        let transform = fit.transform(size(natural), size(wanted));
        let mut points = [
            (place.start.0, place.start.1).into(),
            (
                place.start.0 + fit.width * place.scale.0,
                place.start.1 + fit.height * place.scale.1,
            )
                .into(),
        ];
        transform.map_points(&mut points);
        Some([points[0].x, points[0].y, points[1].x, points[1].y].map(|value| value.round()))
    }

    #[test]
    fn a_drawing_keeps_its_shape() {
        let square = "viewBox='0 0 24 24'";
        let at = |align: &str| format!("{square} preserveAspectRatio='{align}'");
        for (attributes, natural, wanted, expected) in [
            // The sign beside the name of a channel on YouTube.
            (square.to_owned(), (24., 24.), (12., 24.), [0., 6., 12., 18.]),
            (square.to_owned(), (24., 24.), (48., 48.), [0., 0., 48., 48.]),
            (square.to_owned(), (24., 24.), (48., 24.), [12., 0., 36., 24.]),
            (at("none"), (24., 24.), (12., 24.), [0., 0., 12., 24.]),
            (at("xMinYMin"), (24., 24.), (12., 24.), [0., 0., 12., 12.]),
            (at("xMaxYMax meet"), (24., 24.), (12., 24.), [0., 12., 12., 24.]),
            (at("xMidYMid slice"), (24., 24.), (12., 24.), [-6., 0., 18., 24.]),
            // Its natural size has another shape already.
            (square.to_owned(), (48., 24.), (24., 48.), [0., 12., 24., 36.]),
            // Only the rounding to whole pixels differs.
            (square.to_owned(), (24., 24.), (100., 101.), [0., 0., 100., 101.]),
        ] {
            assert_eq!(
                corners(&attributes, natural, wanted),
                Some(expected),
                "{attributes} {natural:?} {wanted:?}"
            );
        }
        assert!(corners("width='24' height='24'", (24., 24.), (12., 24.)).is_none());
        assert!(corners("viewBox='0 0 0 24'", (24., 24.), (12., 24.)).is_none());
    }
}
