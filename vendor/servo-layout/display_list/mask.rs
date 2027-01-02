/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 28: `mask-image` (D-062). Servo kept it switched off and drew nothing with it, so
//! icons that sites make from a color and a mask were squares.
//!
//! All layers of a mask become one gray picture of the border box. WebRender cuts the finished
//! box with it, together with everything inside.

use paint_api::{CrossProcessPaintApi, SerializableImageData};
use pixels::{PixelFormat, RasterImage};
use servo_base::generic_channel::GenericSharedMemory;
use servo_url::ServoUrl;
use style::computed_values::mask_clip::single_value::T as Clip;
use style::computed_values::mask_origin::single_value::T as Origin;
use style::values::computed::image::Image;
use style::values::computed::{MaskComposite, MaskMode};
use webrender_api::units::{LayoutPoint, LayoutRect, LayoutSize};
use webrender_api::{
    self as wr, ClipChainId, ColorF, ExtendMode, ImageDescriptor, ImageDescriptorFlags,
    ImageFormat, ImageKey, SpatialId,
};

use super::background::{Tiles, get_cyclic, layout_tiles};
use super::gradient::{self, GradientShape};
use super::polygon::Polygon;
use super::{DisplayListBuilder, StackingContext, ToWebRender, rgba};
use crate::context::{ResolveImageError, ResolvedImage};
use crate::fragment_tree::BoxFragment;
use crate::replaced::NaturalSizes;
use crate::style_ext::ComputedValuesExt;

/// The most dots of a mask in one direction.
///
/// shortcut: larger boxes get a coarser mask, to be drawn in tiles if a site shows it.
pub(super) const MOST_DOTS: f32 = 2048.0;

/// So many display lists after its last use the picture of a mask is deleted.
const KEPT: u8 = 8;

/// The pictures of masks that WebRender has.
pub(crate) struct MaskStore {
    masks: Vec<StoredMask>,
    paint_api: CrossProcessPaintApi,
    /// The address of the page, without a fragment.
    page: ServoUrl,
}

struct StoredMask {
    layers: Vec<Layer>,
    dots: (i32, i32),
    key: ImageKey,
    unused: u8,
}

impl MaskStore {
    pub(crate) fn new(paint_api: CrossProcessPaintApi, page: &ServoUrl) -> Self {
        Self {
            masks: Vec::new(),
            paint_api,
            page: without_fragment(page.clone()),
        }
    }

    /// Deletes what the last display lists did not use. Call it after sending one.
    pub(crate) fn clean(&mut self) {
        self.masks.retain_mut(|mask| {
            mask.unused += 1;
            if mask.unused > KEPT {
                self.paint_api.delete_image(mask.key);
            }
            mask.unused <= KEPT
        });
    }
}

impl Drop for MaskStore {
    fn drop(&mut self) {
        for mask in &self.masks {
            self.paint_api.delete_image(mask.key);
        }
    }
}

fn without_fragment(mut url: ServoUrl) -> ServoUrl {
    url.set_fragment(None);
    url
}

/// One layer. Places count from the corner of the border box.
#[derive(Clone, PartialEq)]
pub(super) struct Layer {
    source: Source,
    composite: MaskComposite,
    painting_area: LayoutRect,
    tiles: Option<Tiles>,
}

/// What a layer lets through. Numbers go from 0, nothing, to 1.
#[derive(Clone, PartialEq)]
enum Source {
    Even(f32),
    Gradient {
        shape: GradientShape,
        /// Places and what they let through.
        stops: Vec<(f32, f32)>,
        repeats: bool,
    },
    /// WebRender gives each picture a key of its own.
    Picture { key: ImageKey, luminance: bool },
    /// Aegis patch 102. This one is always alone.
    Polygon(Polygon),
}

impl DisplayListBuilder<'_> {
    /// Adds the mask of a box to the clips of its stacking context.
    pub(super) fn add_mask(
        &mut self,
        clip_chain_id: Option<ClipChainId>,
        spatial_id: SpatialId,
        stacking_context: &StackingContext,
        fragment: &BoxFragment,
    ) -> Option<ClipChainId> {
        let clip_chain_id =
            self.add_polygon(clip_chain_id, spatial_id, stacking_context, fragment);
        let style = fragment.style();
        if !style.has_mask() {
            return clip_chain_id;
        }
        let border_box = fragment.border_rect();
        let bounds = border_box
            .translate(stacking_context.containing_block_origin.to_vector())
            .to_webrender();
        if bounds.is_empty() {
            let nothing = self.wr().define_clip_rect(spatial_id, bounds);
            return Some(self.wr().define_clip_chain(clip_chain_id, [nothing]));
        }

        let scale = self
            .device_pixel_ratio
            .get()
            .min(MOST_DOTS / bounds.width().max(bounds.height()));
        let dots = |length: f32| (length * scale).round().clamp(1.0, MOST_DOTS) as i32;
        let area = |rect: crate::geom::PhysicalRect<_>| {
            rect.translate(-border_box.origin.to_vector())
                .to_webrender()
        };
        let node = fragment.base.tag.map(|tag| tag.node);
        let svg = style.get_svg();
        let mut layers = Vec::with_capacity(svg.mask_image.0.len());
        let mut pictures = Vec::with_capacity(layers.capacity());
        for (index, image) in svg.mask_image.0.iter().enumerate() {
            // The `<mask>` of an SVG in the page itself is not supported. Without its mask the
            // box can at least be seen.
            if let Image::Url(url) = image &&
                let Some(url) = url.url() &&
                url.fragment().is_some() &&
                without_fragment((**url).clone().into()) == self.masks.page
            {
                return clip_chain_id;
            }
            let resolved = match self.image_resolver.resolve_image(node, image) {
                Err(ResolveImageError::NotImplementedYet) => return clip_chain_id,
                resolved => resolved.ok(),
            };
            let natural_sizes = match &resolved {
                Some(ResolvedImage::Image { size, .. }) => {
                    NaturalSizes::from_width_and_height(size.width, size.height)
                },
                _ => NaturalSizes::empty(),
            };
            let painting_area = area(match get_cyclic(&svg.mask_clip.0, index) {
                Clip::ContentBox => fragment.content_rect(),
                Clip::PaddingBox => fragment.padding_rect(),
                _ => border_box,
            });
            let positioning_area = area(match get_cyclic(&svg.mask_origin.0, index) {
                Origin::ContentBox => fragment.content_rect(),
                Origin::PaddingBox => fragment.padding_rect(),
                Origin::BorderBox => border_box,
            });
            let tiles = layout_tiles(
                painting_area,
                positioning_area,
                get_cyclic(&svg.mask_size.0, index),
                get_cyclic(&svg.mask_repeat.0, index),
                get_cyclic(&svg.mask_position_x.0, index),
                get_cyclic(&svg.mask_position_y.0, index),
                natural_sizes,
            );
            // Only `<mask>` elements use the luminance on their own.
            let luminance = *get_cyclic(&svg.mask_mode.0, index) == MaskMode::Luminance;

            let mut picture = None;
            // A picture that is not there yet, or never comes, lets nothing through.
            let source = match (resolved, &tiles) {
                (Some(ResolvedImage::Color(color)), _) => {
                    Source::Even(coverage(rgba(style.resolve_color(color)), luminance))
                },
                (Some(ResolvedImage::Gradient(gradient)), Some(tiles)) => {
                    let gradient = gradient::resolve(&style, gradient, tiles.tile_size);
                    Source::Gradient {
                        shape: gradient.shape,
                        stops: gradient
                            .stops
                            .iter()
                            .map(|stop| (stop.offset, coverage(stop.color, luminance)))
                            .collect(),
                        repeats: gradient.extend_mode == ExtendMode::Repeat,
                    }
                },
                (Some(ResolvedImage::Image { image, .. }), Some(tiles)) => {
                    picture = match image.as_raster_image() {
                        Some(image) => Some((*image).clone()),
                        None => self.vector_picture(
                            &image,
                            wr::units::DeviceIntSize::new(
                                dots(tiles.tile_size.width),
                                dots(tiles.tile_size.height),
                            ),
                            node,
                        ),
                    };
                    match picture.as_ref().and_then(|picture| picture.id) {
                        Some(key) => Source::Picture { key, luminance },
                        None => Source::Even(0.0),
                    }
                },
                _ => Source::Even(0.0),
            };
            pictures.push(picture);
            layers.push(Layer {
                source,
                composite: *get_cyclic(&svg.mask_composite.0, index),
                painting_area,
                tiles,
            });
        }

        let dots = (dots(bounds.width()), dots(bounds.height()));
        match self.clip_with(layers, &pictures, dots, bounds, spatial_id) {
            Some(mask) => Some(self.wr().define_clip_chain(clip_chain_id, [mask])),
            None => clip_chain_id,
        }
    }

    /// A clip that lets through what the layers let through, in `bounds`.
    pub(super) fn clip_with(
        &mut self,
        layers: Vec<Layer>,
        pictures: &[Option<RasterImage>],
        dots: (i32, i32),
        bounds: LayoutRect,
        spatial_id: SpatialId,
    ) -> Option<wr::ClipId> {
        let image = match self
            .masks
            .masks
            .iter_mut()
            .find(|mask| mask.dots == dots && mask.layers == layers)
        {
            Some(mask) => {
                mask.unused = 0;
                mask.key
            },
            None => {
                let key = self.image_resolver.image_cache.get_image_key()?;
                let mask = draw(&layers, pictures, dots, bounds.size());
                self.masks.paint_api.add_image(
                    key,
                    ImageDescriptor::new(
                        dots.0,
                        dots.1,
                        ImageFormat::R8,
                        ImageDescriptorFlags::empty(),
                    ),
                    SerializableImageData::Raw(GenericSharedMemory::from_vec(mask)),
                    false,
                );
                self.masks.masks.push(StoredMask {
                    layers,
                    dots,
                    key,
                    unused: 0,
                });
                key
            },
        };
        Some(self.wr().define_clip_image_mask(
            spatial_id,
            wr::ImageMask {
                image,
                rect: bounds,
            },
            &[],
            wr::FillRule::Nonzero,
        ))
    }

    /// A drawing in the size that it has on the screen, once the engine has made it.
    fn vector_picture(
        &self,
        image: &net_traits::image_cache::Image,
        size: wr::units::DeviceIntSize,
        node: Option<style::dom::OpaqueNode>,
    ) -> Option<RasterImage> {
        let net_traits::image_cache::Image::Vector(image) = image else {
            return None;
        };
        self.image_resolver
            .rasterize_vector_image(image.id, size, node?, image.svg_id)
    }
}

/// How much a color lets through.
fn coverage(color: ColorF, luminance: bool) -> f32 {
    let light = if luminance {
        0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b
    } else {
        1.0
    };
    (light * color.a).clamp(0.0, 1.0)
}

/// The mask, a byte for each dot.
fn draw(
    layers: &[Layer],
    pictures: &[Option<RasterImage>],
    (width, height): (i32, i32),
    size: LayoutSize,
) -> Vec<u8> {
    if let [
        Layer {
            source: Source::Polygon(polygon),
            ..
        },
    ] = layers
    {
        return polygon.draw((width, height), size);
    }
    let dot = LayoutSize::new(size.width / width as f32, size.height / height as f32);
    let mut mask = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            let place = LayoutPoint::new(
                (x as f32 + 0.5) * dot.width,
                (y as f32 + 0.5) * dot.height,
            );
            // The first layer is the upper one. The lowest has nothing to be combined with.
            let mut below = None;
            for (layer, picture) in layers.iter().zip(pictures).rev() {
                let this = layer.at(place, dot, picture.as_ref());
                below = Some(match below {
                    None => this,
                    Some(below) => match layer.composite {
                        MaskComposite::Add => this + below * (1.0 - this),
                        MaskComposite::Subtract => this * (1.0 - below),
                        MaskComposite::Intersect => this * below,
                        MaskComposite::Exclude => this * (1.0 - below) + below * (1.0 - this),
                    },
                });
            }
            mask.push((below.unwrap_or(0.0) * 255.0).round() as u8);
        }
    }
    mask
}

impl Layer {
    /// Aegis patch 102.
    pub(super) fn polygon(polygon: Polygon, size: LayoutSize) -> Self {
        Self {
            source: Source::Polygon(polygon),
            composite: MaskComposite::Add,
            painting_area: LayoutRect::from_size(size),
            tiles: None,
        }
    }

    /// What the layer lets through at a dot of the mask.
    fn at(&self, place: LayoutPoint, dot: LayoutSize, picture: Option<&RasterImage>) -> f32 {
        let Some(tiles) = &self.tiles else {
            return 0.0;
        };
        if !self.painting_area.contains(place) || !tiles.bounds.contains(place) {
            return 0.0;
        }
        let size = tiles.tile_size;
        let inside = place - tiles.bounds.min;
        let x = inside.x % (size.width + tiles.tile_spacing.width);
        let y = inside.y % (size.height + tiles.tile_spacing.height);
        if x >= size.width || y >= size.height {
            return 0.0;
        }
        match &self.source {
            Source::Even(coverage) => *coverage,
            Source::Gradient {
                shape,
                stops,
                repeats,
            } => gradient_at(shape, stops, *repeats, x, y),
            Source::Polygon(_) => 0.0,
            Source::Picture { luminance, .. } => picture.map_or(0.0, |picture| {
                picture_at(
                    picture,
                    *luminance,
                    (x / size.width, y / size.height),
                    (dot.width / size.width, dot.height / size.height),
                )
            }),
        }
    }
}

fn gradient_at(shape: &GradientShape, stops: &[(f32, f32)], repeats: bool, x: f32, y: f32) -> f32 {
    let place = LayoutPoint::new(x, y);
    let mut along = match shape {
        GradientShape::Linear { start, end } => {
            let line = *end - *start;
            (place - *start).dot(line) / line.square_length()
        },
        GradientShape::Radial { center, radii } => {
            let from = place - *center;
            (from.x / radii.width).hypot(from.y / radii.height)
        },
        GradientShape::Conic { center, angle } => {
            let from = place - *center;
            ((from.x.atan2(-from.y) - angle) / std::f32::consts::TAU).rem_euclid(1.0)
        },
    };
    let (Some(first), Some(last)) = (stops.first(), stops.last()) else {
        return 0.0;
    };
    if repeats && last.0 > first.0 {
        along = first.0 + (along - first.0).rem_euclid(last.0 - first.0);
    }
    // Also where a shape without a size makes this no number.
    let next = stops.partition_point(|stop| stop.0 <= along);
    if next == stops.len() || along.is_nan() {
        return last.1;
    }
    if next == 0 {
        return first.1;
    }
    let (before, after) = (stops[next - 1], stops[next]);
    before.1 + (after.1 - before.1) * (along - before.0) / (after.0 - before.0)
}

/// What a picture lets through around a place, as much of it as `dot` covers. All of them count
/// from 0 to 1 over the picture.
fn picture_at(picture: &RasterImage, luminance: bool, place: (f32, f32), dot: (f32, f32)) -> f32 {
    let frame = picture.first_frame();
    let (width, height) = (frame.width as f32, frame.height as f32);
    let pixel = |x: f32, y: f32| {
        let x = x.clamp(0.0, width - 1.0) as usize;
        let y = y.clamp(0.0, height - 1.0) as usize;
        let at = (y * frame.width as usize + x) * 4;
        let Some(&[a, b, c, alpha]) = frame.bytes.get(at..at + 4) else {
            return 0.0;
        };
        // The colors are already multiplied by the alpha.
        let light = if luminance {
            let (red, blue) = match picture.format {
                PixelFormat::BGRA8 => (c, a),
                _ => (a, c),
            };
            0.2126 * red as f32 + 0.7152 * b as f32 + 0.0722 * blue as f32
        } else {
            alpha as f32
        };
        light / 255.0
    };
    // One look is enough unless the mask is coarser than the picture.
    let looks = |pixels: f32| (pixels - 0.1).ceil().clamp(1.0, 16.0);
    let (columns, rows) = (looks(dot.0 * width), looks(dot.1 * height));
    let mut sum = 0.0;
    for row in 0..rows as i32 {
        for column in 0..columns as i32 {
            let x = (place.0 + dot.0 * ((column as f32 + 0.5) / columns - 0.5)) * width - 0.5;
            let y = (place.1 + dot.1 * ((row as f32 + 0.5) / rows - 0.5)) * height - 0.5;
            let (left, top) = (x.floor(), y.floor());
            let (right_part, lower_part) = (x - left, y - top);
            sum += (pixel(left, top) * (1.0 - right_part) + pixel(left + 1.0, top) * right_part) *
                (1.0 - lower_part) +
                (pixel(left, top + 1.0) * (1.0 - right_part) +
                    pixel(left + 1.0, top + 1.0) * right_part) *
                    lower_part;
        }
    }
    sum / (columns * rows)
}
