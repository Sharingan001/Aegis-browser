/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 16. Text and curves come out a little different on each computer, so a page can
//! draw some, read the picture back and use it as a number for the computer. Here the lowest
//! bit of each color is replaced where the picture is not flat. What replaces it depends on the
//! window and the site in the address bar only, so that reading again brings no news, and two
//! sites get two pictures.

use std::hash::{DefaultHasher, Hash, Hasher};

use euclid::default::Point2D;
use pixels::{Snapshot, SnapshotAlphaMode, SnapshotPixelFormat};
use servo_config::pref;

use crate::dom::globalscope::GlobalScope;

/// Changes what a page reads from a canvas. `origin` is where `snapshot` begins in it.
pub(crate) fn hide_device(global: &GlobalScope, snapshot: &mut Snapshot, origin: Point2D<u32>) {
    let mut hasher = DefaultHasher::new();
    // A random text for each window. Aegis has no WebGPU, so nothing else reads this preference,
    // and it is one that every page process gets.
    pref!(dom_webgpu_wgpu_backend).hash(&mut hasher);
    format!("{:?}", global.top_level_site()).hash(&mut hasher);
    let key = hasher.finish();

    let sees_through = matches!(snapshot.alpha_mode(), SnapshotAlphaMode::Transparent { .. });
    snapshot.transform(
        SnapshotAlphaMode::Transparent {
            premultiplied: false,
        },
        SnapshotPixelFormat::RGBA,
    );
    let width = snapshot.size().width as usize;
    let before = snapshot.as_raw_bytes().to_vec();
    for (at, pixel) in snapshot.as_raw_bytes_mut().chunks_exact_mut(4).enumerate() {
        let (x, y) = (at % width, at / width);
        let same = |other: usize| before[other * 4..][..4] == *pixel;
        let flat = (x == 0 || same(at - 1)) && (y == 0 || same(at - width));
        if flat || (sees_through && pixel[3] == 0) {
            continue;
        }
        let place = u64::from(origin.x + x as u32) << 32 | u64::from(origin.y + y as u32);
        let mut mixed = key ^ place;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^= mixed >> 31;
        for (channel, value) in pixel[..3].iter_mut().enumerate() {
            *value = *value & !1 | (mixed >> channel) as u8 & 1;
        }
    }
}
