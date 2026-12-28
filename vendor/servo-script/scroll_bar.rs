/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 39: where the parts of a scroll bar are. The layout draws the bar and the mouse
//! moves it, so both take the numbers from here.
//!
//! The bars lie over the edge of what they scroll and take no room from it, so pages keep the
//! layout they have without them.

/// How wide a bar is.
pub const WIDTH: f32 = 12.0;
/// How long the button at each end is.
pub const BUTTON: f32 = 14.0;
/// How far one press of a button goes.
pub const STEP: f32 = 100.0;
const SHORTEST_THUMB: f32 = 24.0;

/// A scroll bar, measured along its own direction from where it begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollBar {
    pub length: f32,
    /// How long each of the two buttons is. A small box has none.
    pub button: f32,
    pub thumb: f32,
    /// How far the thumb moves when the content moves by one pixel.
    pub ratio: f32,
    /// The smallest offset. It is below zero where a page begins on the right.
    pub least: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    ButtonBack,
    PageBack,
    Thumb,
    PageOn,
    ButtonOn,
}

impl ScrollBar {
    /// The bar for a box of the length `view`, if there is anything to scroll. If it is
    /// `crossed` by a bar in the other direction, it leaves the corner free.
    pub fn new(view: f32, least: f32, most: f32, crossed: bool) -> Option<Self> {
        let scrolled = most - least;
        let length = if crossed { view - WIDTH } else { view };
        if scrolled < 1.0 || length < 2.0 * SHORTEST_THUMB {
            return None;
        }
        let button = if length < 2.0 * (BUTTON + SHORTEST_THUMB) {
            0.0
        } else {
            BUTTON
        };
        let track = length - 2.0 * button;
        let thumb = (track * view / (view + scrolled)).max(SHORTEST_THUMB);
        Some(Self {
            length,
            button,
            thumb,
            ratio: (track - thumb) / scrolled,
            least,
        })
    }

    /// Where the thumb begins at a scroll offset.
    pub fn thumb_at(&self, offset: f32) -> f32 {
        self.button + (offset - self.least) * self.ratio
    }

    pub fn part_at(&self, place: f32, offset: f32) -> Part {
        let thumb = self.thumb_at(offset);
        if place < self.button {
            Part::ButtonBack
        } else if place >= self.length - self.button {
            Part::ButtonOn
        } else if place < thumb {
            Part::PageBack
        } else if place < thumb + self.thumb {
            Part::Thumb
        } else {
            Part::PageOn
        }
    }
}