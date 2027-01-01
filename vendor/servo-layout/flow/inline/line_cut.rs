/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 26: `text-overflow`. Aegis patch 27: `-webkit-line-clamp`. (D-061)
//!
//! Both only change what is painted: a clip hides the end of the line, and a sign follows the last
//! whole letter. The texts keep their places and sizes, because pages measure them to find out
//! whether something is missing.

use std::sync::Arc;

use app_units::Au;
use fonts::{ShapedTextSlicer, TrailingWhiteSpace};
use icu_locale_core::subtags::Language;
use malloc_size_of_derive::MallocSizeOf;
use servo_base::text::Utf32CodeUnits;
use style::Zero;
use style::properties::ComputedValues;
use style::values::computed::Overflow;
use style::values::specified::box_::DisplayInside as StyloDisplayInside;
use style::values::specified::text::TextOverflowSide;
use webrender_api::units::LayoutRect;

use super::SharedInlineStyles;
use super::text_run::{FontAndScriptInfo, SharedTextRunData, get_font_for_first_font_for_style};
use crate::ArcRefCell;
use crate::context::LayoutContext;
use crate::display_list::ClipId;
use crate::fragment_tree::{
    BaseFragment, BaseFragmentInfo, Fragment, FragmentChildren, PositioningFragment, TextFragment,
};
use crate::geom::{PhysicalPoint, PhysicalRect, PhysicalSize};
use crate::style_ext::{ComputedValuesExt, Display, DisplayGeneratingBox, DisplayInside};

const DOTS: &str = "\u{2026}";

/// What the sign at the end of a line needs to know about it.
#[derive(MallocSizeOf)]
pub(crate) struct LineEnd {
    pub baseline: Au,
    pub styles: SharedInlineStyles,
}

/// The place where the rest of a line is hidden.
#[derive(MallocSizeOf)]
pub(crate) struct LineCut {
    at: Au,
    right_to_left: bool,
    /// Whether `-webkit-line-clamp` asked for it, which can change while the line stays.
    by_clamp: bool,
    #[conditional_malloc_size_of]
    pub sign: Arc<TextFragment>,
    /// Set when the stacking context tree is made.
    pub clip_id: ClipId,
}

impl LineCut {
    /// What of the line in this rectangle stays visible. Only one side has a limit.
    pub(crate) fn visible(&self, line: &PhysicalRect<Au>) -> LayoutRect {
        const FAR: f32 = 100_000.;
        let at = (line.origin.x + self.at).to_f32_px();
        let top = line.origin.y.to_f32_px();
        let (left, right) = if self.right_to_left {
            (at, at + FAR)
        } else {
            (at - FAR, at)
        };
        LayoutRect::new((left, top - FAR).into(), (right, top + FAR).into())
    }
}

/// The sign that `text-overflow` asks for in the lines of this block.
pub(crate) fn sign_of_overflow(style: &ComputedValues) -> Option<String> {
    // shortcut: blocks that can be scrolled keep their whole text, until the sign follows scrolling.
    if !matches!(
        style.get_box().overflow_x,
        Overflow::Hidden | Overflow::Clip
    ) {
        return None;
    }
    let sides = &style.get_text().text_overflow;
    let end = if sides.sides_are_logical || style.writing_mode.is_bidi_ltr() {
        &sides.second
    } else {
        &sides.first
    };
    match end {
        TextOverflowSide::Clip => None,
        TextOverflowSide::Ellipsis => Some(DOTS.into()),
        TextOverflowSide::String(sign) => Some(sign.to_string()),
    }
}

/// Hides what does not fit into the line beside the sign.
pub(crate) fn cut_line(
    layout_context: &LayoutContext,
    line: &PositioningFragment,
    sign: &str,
    by_clamp: bool,
) {
    let Some(end) = &line.line_end else {
        return;
    };
    let style = end.styles.style.borrow().clone();
    let Some(font) = sign
        .chars()
        .next()
        .and_then(|first| {
            layout_context
                .font_context
                .font_group(style.clone_font())
                .find_by_codepoint(
                    &layout_context.font_context,
                    first,
                    None,
                    Language::UNKNOWN,
                )
        })
        .or_else(|| get_font_for_first_font_for_style(&style, &layout_context.font_context))
    else {
        return;
    };
    let options = (&FontAndScriptInfo::simple_for_font(font.clone())).into();
    let glyphs = ShapedTextSlicer::new(font.shape_text(sign, &options))
        .slice_until_character_offset(
            Utf32CodeUnits(sign.chars().count() as u32),
            TrailingWhiteSpace {
                hangable: Utf32CodeUnits(0),
                removable: Utf32CodeUnits(0),
            },
            false,
        );
    let sign_width = glyphs
        .as_ref()
        .map_or(Au::zero(), |glyphs| glyphs.total_advance());

    // Counted from the side where the line begins.
    let width = line.base.rect().size.width;
    let right_to_left = !style.writing_mode.is_bidi_ltr();
    let mut pieces = Vec::new();
    for child in &line.children {
        collect_pieces(child, Au::zero(), &mut pieces);
    }
    if right_to_left {
        for (start, end) in &mut pieces {
            (*start, *end) = (width - *end, width - *start);
        }
    }
    pieces.sort_unstable();
    let mut at = None;
    for (_, end) in pieces {
        // The first letter stays, even if nothing fits.
        if at.is_some() && end > width - sign_width {
            break;
        }
        at = at.max(Some(end));
    }
    let at = at.unwrap_or_default();

    let metrics = font.metrics();
    let (at, sign_start) = if right_to_left {
        (width - at, width - at - sign_width)
    } else {
        (at, at)
    };
    let rect = PhysicalRect::new(
        PhysicalPoint::new(sign_start, end.baseline - metrics.ascent),
        PhysicalSize::new(sign_width, metrics.line_gap),
    );
    *line.cut.borrow_mut() = Some(Box::new(LineCut {
        at,
        right_to_left,
        by_clamp,
        sign: Arc::new(TextFragment {
            base: BaseFragment::new(BaseFragmentInfo::anonymous(), rect),
            run_data: Arc::new(SharedTextRunData {
                text_content: Default::default(),
                inline_styles: end.styles.clone(),
                character_range_in_ifc_text: Utf32CodeUnits(0)..Utf32CodeUnits(0),
                original_offset: Utf32CodeUnits(0),
                selection: Default::default(),
                paints_caret: Default::default(),
                needs_caret_placeholder: false,
                offset_map: ArcRefCell::new(Default::default()),
            }),
            font_metrics: metrics.clone(),
            font_key: font.key(layout_context.painter_id, &layout_context.font_context),
            glyphs: glyphs.into_iter().collect(),
            justification_adjustment: Au::zero(),
            character_range_in_dom_node: Utf32CodeUnits(0)..Utf32CodeUnits(0),
            is_empty_for_text_cursor: false,
            is_upright: false,
        }),
        clip_id: ClipId::INVALID,
    }));
}

/// Where the letters and other things in a line begin and end, that can only be hidden as a whole.
fn collect_pieces(fragment: &Fragment, left: Au, pieces: &mut Vec<(Au, Au)>) {
    match fragment {
        Fragment::Text(text) => {
            let mut at = left + text.base.rect().origin.x;
            for slice in &text.glyphs {
                let mut glyphs: Vec<_> = slice
                    .glyphs()
                    .map(|glyph| {
                        let start = at;
                        at += glyph.advance();
                        if glyph.char_is_word_separator() {
                            at += text.justification_adjustment;
                        }
                        (start, at, glyph.character_count().0 == 0)
                    })
                    .collect();
                if slice.is_rtl() {
                    glyphs.reverse();
                }
                for (start, end, continues) in glyphs {
                    match pieces.last_mut() {
                        // Some letters, as in Hindi, are made of several glyphs.
                        Some(last) if continues => {
                            *last = (last.0.min(start), last.1.max(end));
                        },
                        _ => pieces.push((start, end)),
                    }
                }
            }
        },
        Fragment::Box(fragment) if fragment.style().is_inline_box(fragment.base.flags) => {
            let left = left + fragment.content_rect().origin.x;
            for child in &fragment.children {
                collect_pieces(child, left, pieces);
            }
        },
        Fragment::Box(fragment) => {
            let rect = fragment.border_rect();
            pieces.push((left + rect.min_x(), left + rect.max_x()));
        },
        _ => {},
    }
}

/// If the block with this style has more lines than `-webkit-line-clamp` allows, puts the sign after
/// the last of them and returns the height up to there. As in other browsers, the lines below stay
/// where they are, and the page hides them with `overflow`.
pub(crate) fn clamp_lines(
    layout_context: &LayoutContext,
    style: &ComputedValues,
    children: &FragmentChildren,
) -> Option<Au> {
    let clamp = &style.get_box().line_clamp;
    if !clamp.webkit_legacy || style.get_box().display.inside() != StyloDisplayInside::WebkitBox {
        return None;
    }
    let allowed = clamp.max_lines.lines_value()?.0 as usize;

    let mut lines = Vec::new();
    let FragmentChildren::Logical(children) = children;
    for child in children {
        let top = child.logical_rect.start_corner.block;
        collect_lines(&child.fragment, top, &mut lines);
    }
    for (line, _) in &lines {
        // Lines of paragraphs inside can be older than this layout.
        let mut cut = line.cut.borrow_mut();
        if cut.as_ref().is_some_and(|cut| cut.by_clamp) {
            *cut = None;
        }
    }
    if lines.len() <= allowed {
        return None;
    }
    let (line, bottom) = &lines[allowed.checked_sub(1)?];
    cut_line(layout_context, line, DOTS, true);
    Some(*bottom)
}

/// Collects the lines of this block with the place of their lower ends. Blocks that arrange their
/// contents on their own do not count.
fn collect_lines(fragment: &Fragment, top: Au, lines: &mut Vec<(Arc<PositioningFragment>, Au)>) {
    let children = match fragment {
        Fragment::Positioning(line) if line.line_end.is_some() => {
            lines.push((line.clone(), top + line.base.rect().size.height));
            return;
        },
        Fragment::Positioning(fragment) => &fragment.children,
        Fragment::Box(fragment)
            if matches!(
                Display::from(fragment.style().get_box().display),
                Display::GeneratingBox(DisplayGeneratingBox::OutsideInside {
                    inside: DisplayInside::Flow { .. },
                    ..
                })
            ) && !fragment
                .style()
                .establishes_block_formatting_context(fragment.base.flags) =>
        {
            &fragment.children
        },
        _ => return,
    };
    for child in children {
        if let Some(rect) = child.base().map(|base| base.rect()) {
            collect_lines(child, top + rect.origin.y, lines);
        }
    }
}
