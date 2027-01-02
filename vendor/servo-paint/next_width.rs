/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 100: a page can be laid out for the width that it will have, while its surface is
//! still wider. When something beside the page opens, the page slides away below it. Laid out only
//! after that, its right side jumped at the end.

use std::cell::Cell;

thread_local! {
    static NEXT: Cell<Option<u32>> = const { Cell::new(None) };
}

/// The next call of `WebView::resize` on this thread lays the page out as wide as this, in pixels of
/// the screen, if that is less than the surface. Each call needs it again: without it, the page is
/// laid out as wide as the surface.
pub fn lay_out_for(width: Option<u32>) {
    NEXT.set(width);
}

pub(crate) fn take() -> Option<u32> {
    NEXT.take()
}
