/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 51: text in several columns, as in newspapers (D-070).
//! <https://drafts.csswg.org/css-multicol-1/>, <https://drafts.csswg.org/css-break-4/>
//!
//! The content is laid out once, as one long strip as wide as a column. Then the strip is cut, and
//! the parts are put beside each other. A box that lies across a cut is there in several pieces.
//! Everything else stays as the layout made it and is only moved, so that a later layout can use
//! it again.

use std::ops::{Range, RangeInclusive};
use std::sync::Arc;

use app_units::{Au, MAX_AU};
use servo_arc::Arc as ServoArc;
use style::Zero;
use style::logical_geometry::WritingMode;
use style::properties::ComputedValues;
use style::properties::longhands::column_fill::computed_value::T as ColumnFill;
use style::properties::longhands::column_span::computed_value::T as ColumnSpan;
use style::values::computed::BreakBetween;
use style::values::generics::column::GenericColumnCount;
use style::values::generics::length::{
    GenericLengthPercentageOrAuto, GenericLengthPercentageOrNormal,
};
use style::values::specified::box_::DisplayInside;

use super::{
    BlockContainer, BlockFormattingContext, BlockLevelBox, CollapsibleWithParentStartMargin,
    layout_block_level_children,
};
use crate::ArcRefCell;
use crate::containing_block::{ContainingBlock, ContainingBlockSize};
use crate::context::LayoutContext;
use crate::flow::float::{Clear, SequentialLayoutState};
use crate::formatting_contexts::Baselines;
use crate::fragment_tree::{
    BoxFragment, CollapsedBlockMargins, CollapsedMargin, ColumnStrip, Fragment, FragmentChildren,
    FragmentFlags, PhysicalBoxSides, PositioningFragment, SpecificLayoutInfo, WithLogicalRect,
};
use crate::geom::{
    LogicalRect, LogicalSides, LogicalSides1D, LogicalVec2, PhysicalRect, PhysicalSize, PhysicalVec,
};
use crate::layout_box_base::{IndependentFormattingContextLayoutResult, LayoutBoxBase};
use crate::positioned::{PositioningContext, relative_adjustement};
use crate::sizing::{InlineContentSizesResult, SizeConstraint};
use crate::style_ext::ComputedValuesExt;

/// So that a page cannot ask for a million columns that are one pixel high.
const MOST_COLUMNS: usize = 5000;

/// How many columns there are, and how wide.
/// <https://drafts.csswg.org/css-multicol-1/#pseudo-algorithm>
struct ColumnWidths {
    available: Au,
    gap: Au,
    count: usize,
}

fn gap(style: &ComputedValues, available: Au) -> Au {
    match &style.get_position().column_gap {
        GenericLengthPercentageOrNormal::LengthPercentage(gap) => gap.0.to_used_value(available),
        GenericLengthPercentageOrNormal::Normal => {
            style.get_font().font_size.computed_size().into()
        }
    }
}

fn wished_count(style: &ComputedValues) -> Option<usize> {
    match &style.get_column().column_count {
        GenericColumnCount::Integer(count) => Some((count.0 as usize).clamp(1, MOST_COLUMNS)),
        GenericColumnCount::Auto => None,
    }
}

fn wished_width(style: &ComputedValues) -> Option<Au> {
    match &style.get_column().column_width {
        GenericLengthPercentageOrAuto::LengthPercentage(width) => {
            Some(Au::from(width.0).max(Au::from_px(1)))
        }
        GenericLengthPercentageOrAuto::Auto => None,
    }
}

impl ColumnWidths {
    fn new(style: &ComputedValues, available: Au) -> Self {
        let gap = gap(style, available);
        let fitting = wished_width(style)
            .map(|width| ((available + gap).0 / (width + gap).0.max(1)).max(1) as usize);
        let count = match (wished_count(style), fitting) {
            (Some(count), Some(fitting)) => count.min(fitting),
            (Some(count), None) => count,
            (None, fitting) => fitting.unwrap_or(1),
        };
        Self {
            available,
            gap,
            count: count.min(MOST_COLUMNS),
        }
    }

    fn width(&self) -> Au {
        (self.start(1) - self.gap).max(Au::zero())
    }

    /// Where the column with this number starts. Counted from the whole width, so that the rest
    /// of a division does not add up.
    fn start(&self, index: usize) -> Au {
        let together = i64::from((self.available + self.gap).0.max(0));
        let start = together * index as i64 / self.count as i64;
        let least = i64::from(self.gap.0) * index as i64;
        Au(start.max(least).min(i64::from(MAX_AU.0)) as i32)
    }
}

/// How wide the content makes the box with the columns.
pub(super) fn inline_content_sizes(
    style: &ComputedValues,
    mut content: InlineContentSizesResult,
) -> InlineContentSizesResult {
    let count = wished_count(style).unwrap_or(1) as i32;
    let gaps = gap(style, Au::zero()) * (count - 1);
    let sizes = &mut content.sizes;
    match wished_width(style) {
        Some(width) => {
            sizes.min_content = sizes.min_content.min(width);
            sizes.max_content = sizes.max_content.max(width);
        }
        None => sizes.min_content = sizes.min_content * count + gaps,
    }
    sizes.max_content = sizes.max_content * count + gaps;
    content
}

/// Parts of the strip, in order and apart from each other.
#[derive(Default)]
struct Parts(Vec<(Au, Au)>);

impl Parts {
    fn new(mut parts: Vec<(Au, Au)>) -> Self {
        parts.retain(|(start, end)| start < end);
        parts.sort_unstable();
        let mut merged: Vec<(Au, Au)> = Vec::with_capacity(parts.len());
        for (start, end) in parts {
            match merged.last_mut() {
                // Between two that only touch, the strip can be cut.
                Some(last) if start < last.1 => last.1 = last.1.max(end),
                _ => merged.push((start, end)),
            }
        }
        Self(merged)
    }

    /// The part that a cut at this place would go through.
    fn around(&self, place: Au) -> Option<(Au, Au)> {
        let index = self.0.partition_point(|(_, end)| *end <= place);
        self.0
            .get(index)
            .copied()
            .filter(|(start, _)| *start < place)
    }

    /// The first place from here on that is in one of the parts.
    fn next(&self, place: Au) -> Option<Au> {
        let index = self.0.partition_point(|(_, end)| *end <= place);
        self.0.get(index).map(|(start, _)| place.max(*start))
    }
}

/// What the strip says about where it can be cut.
#[derive(Default)]
struct Strip {
    /// Lines, pictures, and boxes that scroll: these cannot be cut.
    whole: Vec<(Au, Au)>,
    /// These should not be cut, if there is another way.
    kept: Vec<(Au, Au)>,
    /// Everything but the margins between boxes, which no column starts with.
    filled: Vec<(Au, Au)>,
    /// The end of a box, and the place where a new column has to start after it.
    forced: Vec<(Au, Au)>,
    /// The upper ends of all lines, block after block.
    lines: Vec<Au>,
    /// Which of the lines belong to one block, if it is long enough to be cut before the last but
    /// one, with the place of the last.
    blocks: Vec<(Au, Range<usize>)>,
}

/// What of a box matters for the boxes around it.
struct Unit {
    start: Au,
    end: Au,
    /// Where the first thing in it ends that cannot be cut, and where the last one starts.
    first_end: Au,
    last_start: Au,
    margin: Au,
    before: BreakBetween,
    after: BreakBetween,
    has_content: bool,
}

fn stronger(own: BreakBetween, inside: BreakBetween) -> BreakBetween {
    if own.starts_column() || (own.avoids_column() && !inside.starts_column()) {
        own
    } else {
        inside
    }
}

/// How the coordinates of the strip relate to those of the fragments.
#[derive(Clone, Copy)]
struct Axes(WritingMode);

impl Axes {
    fn logical(self, rect: PhysicalRect<Au>, parent: &PhysicalSize<Au>) -> LogicalRect<Au> {
        LogicalRect::from_physical(
            rect,
            self.0,
            LogicalVec2::from_physical_size(parent, self.0),
        )
    }

    fn physical(self, rect: LogicalRect<Au>, parent: LogicalVec2<Au>) -> PhysicalRect<Au> {
        rect.as_physical(self.0, parent)
    }

    /// How far `position: relative` moves a box away from its place in the strip.
    fn moved(self, fragment: &BoxFragment, parent: &Parent) -> Au {
        let style = fragment.style();
        if !matches!(
            style.get_box().position,
            style::computed_values::position::T::Relative
        ) {
            return Au::zero();
        }
        let size = LogicalVec2::from_physical_size(&parent.size, self.0);
        let containing_block = ContainingBlock {
            size: ContainingBlockSize::new(size.inline, SizeConstraint::default()),
            style: parent.style,
        };
        relative_adjustement(&style, &containing_block).block
    }

    /// Whether the box always goes into one column, also if it is too high for it.
    fn is_whole(self, fragment: &Arc<BoxFragment>) -> bool {
        let style = fragment.style();
        let flags = fragment.base.flags;
        let mode = style.writing_mode;
        flags.intersects(
            FragmentFlags::IS_REPLACED
                | FragmentFlags::IS_WIDGET
                | FragmentFlags::IS_BUTTON
                | FragmentFlags::IS_INPUT_ELEMENT
                | FragmentFlags::IS_COLLAPSED
                | FragmentFlags::IS_OUTSIDE_LIST_ITEM_MARKER,
        ) || style.is_atomic_inline_level(flags)
            || style.establishes_scroll_container(flags)
            || style.get_column().is_multicol()
            || style.get_box().container_type.is_size_container_type()
            || matches!(
                style.get_box().position,
                style::computed_values::position::T::Sticky
            )
            || fragment.with_style().has_collapsed_borders()
            || mode.is_vertical() != self.0.is_vertical()
            || mode.is_vertical_lr() != self.0.is_vertical_lr()
    }
}

/// The box whose children are looked at. Its content starts at this place of the strip.
struct Parent<'a> {
    style: &'a ComputedValues,
    size: PhysicalSize<Au>,
    content_start: Au,
}

fn is_out_of_flow(fragment: &BoxFragment) -> bool {
    fragment
        .style()
        .get_box()
        .position
        .is_absolutely_positioned()
}

impl Strip {
    fn collect(&mut self, axes: Axes, parent: &Parent, children: &[Fragment]) -> Option<Unit> {
        let mut all: Option<Unit> = None;
        let mut last: Option<Unit> = None;
        let first_line = self.lines.len();
        let mut second_line_end = None;
        for child in children {
            let unit = match child {
                Fragment::Positioning(fragment) => {
                    let rect = axes.logical(fragment.base.rect(), &parent.size);
                    let start = parent.content_start + rect.start_corner.block;
                    let end = start + rect.size.block;
                    if fragment.line_end.is_some() {
                        self.whole.push((start, end));
                        self.filled.push((start, end));
                        self.lines.push(start);
                        if self.lines.len() == first_line + 2 {
                            second_line_end = Some(end);
                        }
                        Some(Unit {
                            start,
                            end,
                            first_end: end,
                            last_start: start,
                            margin: Au::zero(),
                            before: BreakBetween::Auto,
                            after: BreakBetween::Auto,
                            has_content: true,
                        })
                    } else {
                        let inner = Parent {
                            style: &fragment.style.borrow(),
                            size: fragment.base.rect().size,
                            content_start: start,
                        };
                        self.collect(axes, &inner, &fragment.children)
                    }
                }
                Fragment::Float(fragment) => {
                    if let Some(unit) = self.collect_box(axes, parent, fragment) {
                        // Its margin goes with it.
                        self.filled.push((unit.start - unit.margin, unit.start));
                        self.kept
                            .push((unit.start - unit.margin, unit.first_end.max(unit.start)));
                    }
                    None
                }
                Fragment::Box(fragment) if !is_out_of_flow(fragment) => {
                    self.collect_box(axes, parent, fragment)
                }
                _ => None,
            };
            let Some(unit) = unit else {
                continue;
            };
            if let Some(last) = &last
                && unit.start >= last.end
            {
                if last.after.starts_column() || unit.before.starts_column() {
                    let place = (unit.start - unit.margin).max(last.end);
                    self.forced.push((last.end, place));
                } else if last.after.avoids_column() || unit.before.avoids_column() {
                    let start = match last.has_content {
                        true => last.end - Au(1),
                        false => last.start,
                    };
                    // An empty box does not start with a piece that is one pixel high.
                    let end = match unit.has_content {
                        true => unit.first_end.max(unit.start + Au(1)),
                        false => unit.end,
                    };
                    self.kept.push((start, end));
                }
            }
            all = Some(match all {
                None => Unit { ..unit },
                Some(all) => Unit {
                    end: all.end.max(unit.end),
                    last_start: match unit.end >= all.end {
                        true => unit.last_start,
                        false => all.end,
                    },
                    after: unit.after,
                    has_content: true,
                    ..all
                },
            });
            last = Some(unit);
        }

        // Two lines of a block stay together, at its start and at its end. That is what `orphans`
        // and `widows` say if a page does not set them.
        // shortcut: pages cannot set them. Add the two properties if a site needs it.
        let lines = first_line..self.lines.len();
        if let Some(end) = second_line_end {
            self.kept.push((self.lines[first_line], end));
            if lines.len() >= 4 {
                self.blocks.push((self.lines[lines.end - 1], lines));
            }
        }
        all
    }

    fn collect_box(
        &mut self,
        axes: Axes,
        parent: &Parent,
        fragment: &Arc<BoxFragment>,
    ) -> Option<Unit> {
        let flags = fragment.base.flags;
        if flags
            .intersects(FragmentFlags::IS_OUTSIDE_LIST_ITEM_MARKER | FragmentFlags::IS_COLLAPSED)
        {
            return None;
        }
        let style = fragment.style();
        let rect = axes.logical(fragment.border_rect(), &parent.size);
        let start = parent.content_start + rect.start_corner.block - axes.moved(fragment, parent);
        let end = start + rect.size.block;
        let margin = match &fragment.block_level_layout_info {
            Some(info) => info.block_margins_collapsed_with_children.start.solve(),
            None => LogicalSides::from_physical(&fragment.margin(), axes.0).block_start,
        };
        let box_style = style.get_box();
        let mut unit = Unit {
            start,
            end,
            first_end: end,
            last_start: start,
            margin,
            before: box_style.break_before,
            after: box_style.break_after,
            has_content: false,
        };
        if axes.is_whole(fragment) {
            self.whole.push((start, end));
            self.filled.push((start, end));
            return Some(unit);
        }

        let around = LogicalSides::from_physical(&(fragment.padding() + fragment.border()), axes.0);
        let inner = Parent {
            style: &style,
            size: fragment.content_rect().size,
            content_start: start + around.block_start,
        };
        match self.collect(axes, &inner, &fragment.children) {
            None => {
                self.filled.push((start, end));
                unit.first_end = start;
                unit.last_start = end;
            }
            Some(content) => {
                self.filled.push((start, start + around.block_start));
                self.filled.push((content.end, end));
                if start < content.start {
                    // No column ends with only the upper edge of a box.
                    self.kept
                        .push((start, content.first_end.max(content.start + Au(1))));
                }
                let content_end = end - around.block_end;
                let is_full = content.end >= content_end;
                if around.block_end > Au::zero() {
                    let start = if is_full {
                        content.last_start
                    } else {
                        content_end
                    };
                    self.kept.push((start, end));
                }
                unit.first_end = content.first_end;
                unit.last_start = if is_full { content.last_start } else { end };
                unit.before = stronger(unit.before, content.before);
                unit.after = stronger(unit.after, content.after);
                unit.has_content = true;
            }
        }
        if box_style.break_inside.avoids_column()
            || box_style.display.inside() == DisplayInside::TableRow
        {
            self.kept.push((start, end));
            unit.first_end = end;
            unit.last_start = start;
        }
        Some(unit)
    }

    fn finish(mut self, end: Au) -> Cuts {
        self.kept.extend(&self.whole);
        self.forced.sort_unstable();
        self.blocks.sort_unstable_by_key(|(place, _)| *place);
        Cuts {
            whole: Parts::new(self.whole),
            kept: Parts::new(self.kept),
            filled: Parts::new(self.filled),
            forced: self.forced,
            lines: self.lines,
            blocks: self.blocks,
            end,
        }
    }
}

/// Finds the places where the strip is cut.
struct Cuts {
    whole: Parts,
    kept: Parts,
    filled: Parts,
    forced: Vec<(Au, Au)>,
    lines: Vec<Au>,
    blocks: Vec<(Au, Range<usize>)>,
    end: Au,
}

impl Cuts {
    /// Fills columns of this height one after the other. If it is `strict`, the answer is `None`
    /// if something is too high or would have to be torn apart.
    fn fill(&self, height: Au, strict: bool) -> Option<Vec<Range<Au>>> {
        let height = height.max(Au::from_px(1));
        let mut columns = Vec::new();
        let mut forced = self.forced.iter().copied().peekable();
        let mut start = Au::zero();
        loop {
            // A new column that has started there anyway.
            while forced.next_if(|(_, next)| *next <= start).is_some() {}
            let (stop, next) = forced.peek().copied().unwrap_or((self.end, MAX_AU));
            let limit = start + height;
            let is_last = limit >= stop
                || columns.len() + 1 >= MOST_COLUMNS
                || self.filled.next(limit).is_none_or(|place| place >= stop);
            if is_last {
                columns.push(start..stop.max(start));
                if forced.next().is_none() || columns.len() >= MOST_COLUMNS {
                    return Some(columns);
                }
                start = next;
                continue;
            }

            let mut end = self.kept.around(limit).map_or(limit, |part| part.0);
            if end > start {
                end = self.before_last_lines(start, end).unwrap_or(end);
            } else if strict {
                return None;
            } else {
                end = match self.whole.around(limit) {
                    Some((part_start, _)) if part_start > start => part_start,
                    Some((_, part_end)) => part_end.min(stop),
                    None => limit,
                };
            }
            columns.push(start..end);
            start = match self.filled.next(end) {
                Some(place) if place < stop => place,
                _ if forced.next().is_some() => next,
                _ => return Some(columns),
            };
        }
    }

    /// If a cut here leaves only the last line of a block for the next column, one line more goes
    /// there, if two stay.
    fn before_last_lines(&self, start: Au, end: Au) -> Option<Au> {
        let first = self.blocks.partition_point(|(place, _)| *place < end);
        self.blocks[first..]
            .iter()
            .take_while(|(place, _)| *place == end)
            .find_map(|(_, lines)| {
                let lines = &self.lines[lines.clone()];
                let earlier = lines[lines.len() - 2];
                let staying = lines
                    .iter()
                    .filter(|line| **line >= start && **line < earlier)
                    .count();
                (staying >= 2 && self.kept.around(earlier).is_none()).then_some(earlier)
            })
    }

    /// The smallest height at which everything has a place in so many columns.
    fn balance(&self, count: usize) -> Au {
        let count = count.max(self.forced.len() + 1);
        let fits = |height| {
            self.fill(Au(height), true)
                .is_some_and(|columns| columns.len() <= count)
        };
        let mut low = (self.end.0.max(0) as usize).div_ceil(count) as i32;
        let mut high = self.end.0.max(low);
        if fits(low) {
            return Au(low);
        }
        while high - low > 1 {
            let middle = low + (high - low) / 2;
            match fits(middle) {
                true => high = middle,
                false => low = middle,
            }
        }
        Au(high)
    }
}

/// The columns of one strip.
struct Columns {
    axes: Axes,
    /// What of the strip each of them has.
    parts: Vec<Range<Au>>,
    /// How far each of them lies from its place in the strip.
    moves: Vec<PhysicalVec<Au>>,
    height: Au,
}

impl Columns {
    fn at(&self, place: Au) -> usize {
        self.parts
            .partition_point(|part| part.start <= place)
            .saturating_sub(1)
    }

    fn of(&self, start: Au, end: Au) -> RangeInclusive<usize> {
        let first = self.at(start);
        let last = self.parts.partition_point(|part| part.start < end);
        first..=last.saturating_sub(1).max(first)
    }

    /// Where the piece of a box in this column starts and ends in the strip.
    fn piece(&self, column: usize, all: &RangeInclusive<usize>, start: Au, end: Au) -> (Au, Au) {
        let part = &self.parts[column];
        let start = if column == *all.start() {
            start
        } else {
            part.start
        };
        let end = match column == *all.end() {
            true => end,
            // It goes on in the next column, so it fills this one.
            false => part.end.max(part.start + self.height),
        };
        (start, end.max(start))
    }

    /// Gives each of these columns its children of this box.
    fn share(
        &self,
        parent: &Parent,
        children: &[Fragment],
        columns: &RangeInclusive<usize>,
    ) -> Vec<Vec<Fragment>> {
        let first = *columns.start();
        let mut shares = vec![Vec::new(); columns.end() - first + 1];
        let mut current = 0;
        for child in children {
            let own_place = |rect: PhysicalRect<Au>| {
                let rect = self.axes.logical(rect, &parent.size);
                let start = parent.content_start + rect.start_corner.block;
                (start, start + rect.size.block)
            };
            let share = |column: usize| column.clamp(first, *columns.end()) - first;
            match child {
                Fragment::Positioning(fragment) => {
                    let (start, end) = own_place(fragment.base.rect());
                    let own = self.of(start, end);
                    current = share(*own.end());
                    if own.start() == own.end()
                        || fragment.line_end.is_some()
                        || fragment.children.is_empty()
                    {
                        shares[share(*own.start())].push(child.clone());
                        continue;
                    }
                    for (column, piece) in self.cut_positioning(parent, fragment, start, end, &own)
                    {
                        shares[share(column)].push(Fragment::Positioning(piece));
                    }
                }
                Fragment::Box(fragment) | Fragment::Float(fragment)
                    if !is_out_of_flow(fragment) =>
                {
                    let (start, end) = own_place(fragment.border_rect());
                    let moved = self.axes.moved(fragment, parent);
                    let (start, end) = (start - moved, end - moved);
                    let own = self.of(start, end);
                    fragment.set_pieces(Vec::new());
                    if own.start() == own.end() || self.axes.is_whole(fragment) {
                        current = share(*own.start());
                        shares[current].push(child.clone());
                        continue;
                    }
                    current = share(*own.end());
                    let pieces = self.cut_box(parent, fragment, start, end, moved, &own);
                    fragment.set_pieces(pieces.iter().map(|(_, p)| Arc::downgrade(p)).collect());
                    for (column, piece) in pieces {
                        shares[share(column)].push(match child {
                            Fragment::Float(_) => Fragment::Float(piece),
                            _ => Fragment::Box(piece),
                        });
                    }
                }
                Fragment::Box(..) | Fragment::Float(..) | Fragment::LayoutRoot(..) => {
                    let Some(fragment) = child.retrieve_box_fragment() else {
                        continue;
                    };
                    let column = share(self.at(own_place(fragment.border_rect()).0));
                    fragment.set_column_offset(self.moves[first + column]);
                    shares[column].push(child.clone());
                }
                Fragment::AbsoluteOrFixedPositionedPlaceholder(..)
                | Fragment::Text(..)
                | Fragment::Image(..)
                | Fragment::IFrame(..) => shares[current].push(child.clone()),
            }
        }
        shares
    }

    fn cut_positioning(
        &self,
        parent: &Parent,
        fragment: &PositioningFragment,
        start: Au,
        end: Au,
        own: &RangeInclusive<usize>,
    ) -> Vec<(usize, Arc<PositioningFragment>)> {
        let style = fragment.style.borrow();
        let size = fragment.base.rect().size;
        let inner = Parent {
            style: &style,
            size,
            content_start: start,
        };
        let rect = self.axes.logical(fragment.base.rect(), &parent.size);
        let parent_size = LogicalVec2::from_physical_size(&parent.size, self.axes.0);
        self.share(&inner, &fragment.children, own)
            .into_iter()
            .zip(own.clone())
            .map(|(children, column)| {
                let (piece_start, piece_end) = self.piece(column, own, start, end);
                let mut rect = rect;
                rect.start_corner.block = piece_start - parent.content_start;
                rect.size.block = piece_end - piece_start;
                let moved = self.moved(
                    &style,
                    start - piece_start,
                    &size,
                    &rect.size,
                    children,
                    None,
                );
                let piece = PositioningFragment::new_for_columns(
                    style.clone(),
                    self.axes.physical(rect, parent_size),
                    vec![moved],
                    fragment.is_line_box(),
                    None,
                );
                (column, piece)
            })
            .collect()
    }

    fn cut_box(
        &self,
        parent: &Parent,
        fragment: &BoxFragment,
        start: Au,
        end: Au,
        moved: Au,
        own: &RangeInclusive<usize>,
    ) -> Vec<(usize, Arc<BoxFragment>)> {
        let mode = self.axes.0;
        let style = fragment.style().clone();
        let size = fragment.content_rect().size;
        let padding = LogicalSides::from_physical(&fragment.padding(), mode);
        let border = LogicalSides::from_physical(&fragment.border(), mode);
        let margin = LogicalSides::from_physical(&fragment.margin(), mode);
        let content_start = start + padding.block_start + border.block_start;
        let inner = Parent {
            style: &style,
            size,
            content_start,
        };
        let rect = self.axes.logical(fragment.content_rect(), &parent.size);
        let parent_size = LogicalVec2::from_physical_size(&parent.size, mode);
        let flags = fragment.base.flags;
        let is_for_absolute = style.establishes_containing_block_for_absolute_descendants(flags);
        let is_for_fixed = style.establishes_containing_block_for_all_descendants(flags);
        self.share(&inner, &fragment.children, own)
            .into_iter()
            .zip(own.clone())
            .map(|(children, column)| {
                let (piece_start, piece_end) = self.piece(column, own, start, end);
                let (is_first, is_last) = (column == *own.start(), column == *own.end());
                let of_piece = |mut sides: LogicalSides<Au>| {
                    if !is_first {
                        sides.block_start = Au::zero();
                    }
                    if !is_last {
                        sides.block_end = Au::zero();
                    }
                    sides
                };
                let mut padding = of_piece(padding);
                let border = of_piece(border);
                // A cut can go through a padding that is higher than a column.
                let left = piece_end - piece_start - border.block_sum();
                padding.block_start = padding.block_start.min(left).max(Au::zero());
                padding.block_end = padding
                    .block_end
                    .min(left - padding.block_start)
                    .max(Au::zero());
                let piece_content_start = piece_start + padding.block_start + border.block_start;
                let mut rect = rect;
                rect.start_corner.block = piece_content_start - parent.content_start + moved;
                rect.size.block = (left - padding.block_sum()).max(Au::zero());

                // In a piece, `position: absolute` still counts from the whole box.
                let strip = is_for_absolute.then(|| ColumnStrip {
                    offset: -self.moves[column],
                    is_for_fixed,
                });
                let distance = content_start - piece_content_start;
                let children = match children.is_empty() {
                    true => children,
                    false => {
                        vec![self.moved(&style, distance, &size, &rect.size, children, strip)]
                    }
                };
                let cut = LogicalSides {
                    inline_start: false,
                    inline_end: false,
                    block_start: !is_first,
                    block_end: !is_last,
                };
                let piece = fragment.piece(
                    children,
                    self.axes.physical(rect, parent_size),
                    PhysicalBoxSides::from_logical(padding, border, of_piece(margin), mode),
                    cut.to_physical(mode),
                );
                (column, Arc::new(piece))
            })
            .collect()
    }

    /// The children keep their places in the box as it was before the cut. This moves them into
    /// the piece.
    fn moved(
        &self,
        style: &ServoArc<ComputedValues>,
        distance: Au,
        size: &PhysicalSize<Au>,
        piece: &LogicalVec2<Au>,
        children: Vec<Fragment>,
        strip: Option<ColumnStrip>,
    ) -> Fragment {
        let rect = LogicalRect {
            start_corner: LogicalVec2 {
                inline: Au::zero(),
                block: distance,
            },
            size: LogicalVec2::from_physical_size(size, self.axes.0),
        };
        Fragment::Positioning(PositioningFragment::new_for_columns(
            style.clone(),
            self.axes.physical(rect, *piece),
            children,
            false, /* is_line_box */
            strip,
        ))
    }
}

/// Whether the box lies across all columns. What is before it is balanced, and what comes after it
/// starts with new columns below it.
// shortcut: only for children of the box with the columns, not deeper. Add it if a site needs it.
fn is_across(child: &ArcRefCell<BlockLevelBox>) -> bool {
    match &*child.borrow() {
        BlockLevelBox::Independent(context) => {
            context.base.style.get_column().column_span == ColumnSpan::All
        }
        _ => false,
    }
}

impl BlockFormattingContext {
    pub(super) fn has_columns(&self, base: Option<&LayoutBoxBase>) -> bool {
        self.textarea_size.is_none()
            && base.is_some_and(|base| base.style.get_column().is_multicol())
    }

    pub(super) fn layout_in_columns(
        &self,
        layout_context: &LayoutContext,
        positioning_context: &mut PositioningContext,
        containing_block: &ContainingBlock,
        base: &LayoutBoxBase,
    ) -> IndependentFormattingContextLayoutResult {
        let mut layout = ColumnLayout {
            context: self,
            layout_context,
            containing_block,
            style: &base.style,
            widths: ColumnWidths::new(&base.style, containing_block.inline_size()),
            height: match containing_block.size.maybe_quirky_block_size {
                SizeConstraint::Definite(_) => containing_block.block_size(),
                SizeConstraint::MinMax(_, most) => most,
            },
            top: Au::zero(),
            fragments: Vec::new(),
            rules: Vec::new(),
            baselines: Baselines::default(),
        };
        match &self.contents {
            BlockContainer::BlockLevelBoxes(children) => {
                let mut groups = children
                    .chunk_by(|a, b| is_across(a) == is_across(b))
                    .peekable();
                while let Some(group) = groups.next() {
                    if is_across(&group[0]) {
                        layout.add_across(positioning_context, group);
                    } else {
                        let is_last = groups.peek().is_none();
                        layout.add_columns(positioning_context, Some(group), is_last);
                    }
                }
            }
            BlockContainer::InlineFormattingContext(_) => {
                layout.add_columns(positioning_context, None, true)
            }
        }

        let column_style = base.style.get_column();
        let has_rules =
            !column_style.column_rule_style.none_or_hidden() && !layout.rules.is_empty();
        IndependentFormattingContextLayoutResult {
            fragments: FragmentChildren::Logical(layout.fragments),
            content_block_size: layout.top,
            collapsible_margins_in_children: CollapsedBlockMargins::zero(),
            content_inline_size_for_table: None,
            baselines: layout.baselines,
            depends_on_block_constraints: true,
            specific_layout_info: has_rules
                .then(|| SpecificLayoutInfo::Columns(layout.rules.into_boxed_slice())),
        }
    }
}

struct ColumnLayout<'a> {
    context: &'a BlockFormattingContext,
    layout_context: &'a LayoutContext<'a>,
    containing_block: &'a ContainingBlock<'a>,
    style: &'a ServoArc<ComputedValues>,
    widths: ColumnWidths,
    /// The height of the box, or the greatest that it can have.
    height: Option<Au>,
    top: Au,
    fragments: Vec<WithLogicalRect<Fragment>>,
    /// The middle of the gaps that have a column on both sides.
    rules: Vec<LogicalRect<Au>>,
    baselines: Baselines,
}

impl ColumnLayout<'_> {
    fn floats(&self, width: Au) -> Option<SequentialLayoutState> {
        (self.context.contains_floats || !self.layout_context.allow_parallel_layout)
            .then(|| SequentialLayoutState::new(width))
    }

    fn add_across(
        &mut self,
        positioning_context: &mut PositioningContext,
        children: &[ArcRefCell<BlockLevelBox>],
    ) {
        let length = positioning_context.len();
        let layout = layout_block_level_children(
            self.layout_context,
            positioning_context,
            children,
            self.containing_block,
            self.floats(self.containing_block.inline_size()).as_mut(),
            CollapsibleWithParentStartMargin(false),
            LogicalSides1D::new(false, false),
        );
        let height = layout.content_block_size + layout.collapsible_margins_in_children.end.solve();
        let rect = LogicalRect {
            start_corner: LogicalVec2 {
                inline: Au::zero(),
                block: self.top,
            },
            size: LogicalVec2 {
                inline: self.containing_block.inline_size(),
                block: height,
            },
        };
        let mode = self.style.writing_mode;
        positioning_context.adjust_static_position_of_hoisted_fragments(&rect, mode, length);
        let FragmentChildren::Logical(fragments) = layout.fragments;
        self.fragments
            .extend(fragments.into_iter().map(|mut fragment| {
                fragment.logical_rect.start_corner.block += self.top;
                fragment
            }));
        let top = self.top;
        self.baselines.first = self
            .baselines
            .first
            .or(layout.baselines.first.map(|baseline| baseline + top));
        self.baselines.last = layout
            .baselines
            .last
            .map(|baseline| baseline + top)
            .or(self.baselines.last);
        self.top += height;
    }

    /// Lays out these children, or else the lines of the box.
    fn add_columns(
        &mut self,
        positioning_context: &mut PositioningContext,
        children: Option<&[ArcRefCell<BlockLevelBox>]>,
        is_last: bool,
    ) {
        let axes = Axes(self.style.writing_mode);
        let width = self.widths.width();
        let mut size = self.containing_block.size.clone();
        size.inline_size = width;
        let containing_block = ContainingBlock {
            size,
            style: self.containing_block.style,
        };
        let length = positioning_context.len();
        let mut floats = self.floats(width);
        let margin_collapses = CollapsibleWithParentStartMargin(false);
        let ignore_margins = LogicalSides1D::new(false, false);
        let layout = match (children, &self.context.contents) {
            (Some(children), _) => layout_block_level_children(
                self.layout_context,
                positioning_context,
                children,
                &containing_block,
                floats.as_mut(),
                margin_collapses,
                ignore_margins,
            ),
            (None, contents) => contents.layout(
                self.layout_context,
                positioning_context,
                &containing_block,
                floats.as_mut(),
                margin_collapses,
                ignore_margins,
            ),
        };
        let below_floats = floats
            .and_then(|floats| floats.calculate_clearance(Clear::Both, &CollapsedMargin::zero()));
        let strip_size = LogicalVec2 {
            inline: width,
            block: layout.content_block_size
                + layout.collapsible_margins_in_children.end.solve()
                + below_floats.unwrap_or_default(),
        };

        // This gives the children their places in the strip.
        let strip = PositioningFragment::new_anonymous(
            self.style.clone(),
            axes.physical(
                LogicalRect {
                    start_corner: LogicalVec2::zero(),
                    size: strip_size,
                },
                strip_size,
            ),
            layout.fragments,
            false, /* is_line_box */
        );
        let parent = Parent {
            style: self.style,
            size: strip.base.rect().size,
            content_start: Au::zero(),
        };
        let mut cuts = Strip::default();
        cuts.collect(axes, &parent, &strip.children);
        let cuts = cuts.finish(strip_size.block);

        let room = self.height.map(|height| (height - self.top).max(Au(1)));
        let is_auto = is_last && self.style.get_column().column_fill == ColumnFill::Auto;
        let wished = match is_auto {
            true => strip_size.block,
            false => cuts.balance(self.widths.count),
        };
        let height = match (room, is_auto, self.containing_block.block_size()) {
            // The columns are as high as the box, also if there is not so much in them.
            (Some(room), true, Some(_)) => room,
            (Some(room), ..) => wished.min(room),
            (None, ..) => wished,
        };
        let parts = cuts
            .fill(height, false)
            .expect("Only a strict one can fail");

        let widths = &self.widths;
        let rect_of = |column: usize| LogicalRect {
            start_corner: LogicalVec2 {
                inline: widths.start(column),
                block: self.top,
            },
            size: LogicalVec2 {
                inline: width,
                block: height,
            },
        };
        let strip_in = |column: usize| LogicalRect {
            start_corner: LogicalVec2 {
                inline: Au::zero(),
                block: -parts[column].start,
            },
            size: strip_size,
        };
        // Only their differences count, so any height of the box will do.
        let box_size = LogicalVec2 {
            inline: self.containing_block.inline_size(),
            block: Au::zero(),
        };
        let moves = (0..parts.len())
            .map(|column| {
                let outer = rect_of(column);
                axes.physical(outer, box_size).origin.to_vector()
                    + axes
                        .physical(strip_in(column), outer.size)
                        .origin
                        .to_vector()
            })
            .collect();
        let columns = Columns {
            axes,
            parts: parts.clone(),
            moves,
            height,
        };
        positioning_context.move_static_positions(length, self.style.writing_mode, |place| {
            let column = columns.at(place);
            LogicalVec2 {
                inline: widths.start(column),
                block: self.top - parts[column].start,
            }
        });
        let in_column = |baseline: Au| self.top + baseline - parts[columns.at(baseline)].start;
        let baselines = (
            self.baselines
                .first
                .or(layout.baselines.first.map(in_column)),
            layout.baselines.last.map(in_column).or(self.baselines.last),
        );

        let shares = columns.share(&parent, &strip.children, &(0..=parts.len() - 1));
        for (column, children) in shares.into_iter().enumerate() {
            let outer = rect_of(column);
            let inner = columns.moved(
                self.style,
                -parts[column].start,
                &parent.size,
                &outer.size,
                children,
                None,
            );
            let fragment = PositioningFragment::new_column(
                self.style.clone(),
                axes.physical(outer, box_size),
                inner,
            );
            self.fragments
                .push(WithLogicalRect::new(Fragment::Positioning(fragment), outer));
        }
        let gap = self.widths.gap;
        self.rules
            .extend((1..parts.len()).map(|column| LogicalRect {
                start_corner: LogicalVec2 {
                    inline: self.widths.start(column) - gap / 2,
                    block: self.top,
                },
                size: LogicalVec2 {
                    inline: Au::zero(),
                    block: height,
                },
            }));
        (self.baselines.first, self.baselines.last) = baselines;
        self.top += height;
    }
}

#[cfg(test)]
mod test {
    use super::*;

    const fn px(px: i32) -> Au {
        Au(px * 60)
    }

    fn lines(count: i32) -> Strip {
        let mut strip = Strip::default();
        for line in 0..count {
            strip.whole.push((px(line * 20), px(line * 20 + 20)));
            strip.lines.push(px(line * 20));
        }
        strip.filled = strip.whole.clone();
        strip.kept.push((px(0), px(40)));
        strip.blocks.push((px(count * 20 - 20), 0..count as usize));
        strip
    }

    fn ends(parts: Vec<Range<Au>>) -> Vec<i32> {
        parts.into_iter().map(|part| part.end.0 / 60).collect()
    }

    #[test]
    fn lines_are_balanced_and_not_cut() {
        let cuts = lines(8).finish(px(160));
        assert_eq!(cuts.balance(3), px(60));
        assert_eq!(ends(cuts.fill(px(60), true).unwrap()), [60, 120, 160]);
    }

    #[test]
    fn a_block_does_not_end_with_one_line_in_a_column() {
        let cuts = lines(7).finish(px(140));
        assert_eq!(ends(cuts.fill(px(60), true).unwrap()), [60, 100, 140]);
        // There is no better way for five lines in columns of two.
        let cuts = lines(5).finish(px(100));
        assert_eq!(ends(cuts.fill(px(40), true).unwrap()), [40, 80, 100]);
    }

    #[test]
    fn what_can_be_cut_anywhere_is_shared_evenly() {
        let strip = Strip {
            filled: vec![(px(0), px(210))],
            ..Default::default()
        };
        let cuts = strip.finish(px(210));
        assert_eq!(cuts.balance(3), px(70));
    }

    #[test]
    fn a_margin_at_a_cut_is_left_out() {
        let strip = Strip {
            filled: vec![(px(0), px(45)), (px(65), px(85))],
            ..Default::default()
        };
        let parts = strip.finish(px(105)).fill(px(50), false).unwrap();
        assert_eq!(parts, [px(0)..px(50), px(65)..px(105)]);
    }

    #[test]
    fn a_forced_break_starts_one_column_and_not_two() {
        let strip = Strip {
            filled: vec![(px(0), px(60))],
            forced: vec![(px(20), px(20)), (px(40), px(40))],
            ..Default::default()
        };
        let cuts = strip.finish(px(60));
        // More columns than wished, because the page asks for them.
        assert_eq!(cuts.balance(2), px(20));
        assert_eq!(ends(cuts.fill(px(20), false).unwrap()), [20, 40, 60]);
    }

    #[test]
    fn what_is_too_high_does_not_stop_the_rest() {
        let strip = Strip {
            whole: vec![(px(20), px(110))],
            filled: vec![(px(0), px(130))],
            ..Default::default()
        };
        let cuts = strip.finish(px(130));
        assert!(cuts.fill(px(60), true).is_none());
        assert_eq!(ends(cuts.fill(px(60), false).unwrap()), [20, 110, 130]);
    }

    #[test]
    fn a_page_cannot_ask_for_a_million_columns() {
        let strip = Strip {
            filled: vec![(px(0), px(1_000_000))],
            ..Default::default()
        };
        let parts = strip.finish(px(1_000_000)).fill(Au(0), false).unwrap();
        assert_eq!(parts.len(), MOST_COLUMNS);
        assert_eq!(parts.last().unwrap().end, px(1_000_000));
    }
}
