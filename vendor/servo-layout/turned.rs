/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 38: boxes whose lines run in the other direction than those of the box around
//! them, as with `writing-mode: vertical-rl` on an ordinary page. Servo gave them the width as
//! their height.
//!
//! The box around knows sizes in its own axes, here called outer ones. Everything inside counts
//! in the axes of the box itself. This is the only place where the two are exchanged. Flexbox
//! does it on its own and asks for the own axes.
//!
//! shortcut: pictures with a writing mode of their own keep the wrong one of two sides if only
//! the other is given. Turn their ratio too if a site needs it.

use app_units::Au;
use style::Zero;
use style::logical_geometry::WritingMode;

use crate::containing_block::{
    ConstraintSpace, ContainingBlock, ContainingBlockSize, IndefiniteContainingBlock,
};
use crate::context::LayoutContext;
use crate::formatting_contexts::{Baselines, IndependentFormattingContext};
use crate::layout_box_base::IndependentFormattingContextLayoutResult;
use crate::positioned::PositioningContext;
use crate::sizing::{InlineContentSizesResult, LazySize, SizeConstraint};
use crate::style_ext::{Clamp, ContentBoxSizesAndPBM, PaddingBorderMargin};

/// Whether a box with one writing mode cannot be part of the flow of a box with the other.
/// <https://drafts.csswg.org/css-writing-modes/#block-flow>
pub(crate) fn flows_differently(one: WritingMode, other: WritingMode) -> bool {
    one.is_vertical() != other.is_vertical() || one.is_vertical_lr() != other.is_vertical_lr()
}

impl IndependentFormattingContext {
    /// Whether the lines of this box run across those of the box around it.
    #[inline]
    pub(crate) fn is_turned(&self, outer: WritingMode) -> bool {
        self.style().writing_mode.is_vertical() != outer.is_vertical()
    }

    /// How wide the contents are, in the outer inline axis. The size in the constraint space is
    /// the one in the outer block axis.
    pub(crate) fn inline_content_sizes(
        &self,
        layout_context: &LayoutContext,
        constraint_space: &ConstraintSpace,
        outer: &IndefiniteContainingBlock,
    ) -> InlineContentSizesResult {
        if !self.is_turned(outer.style.writing_mode) {
            return self.own_inline_content_sizes(layout_context, constraint_space);
        }
        let layout = self.layout_turned(
            layout_context,
            &mut PositioningContext::default(),
            constraint_space.maybe_quirky_block_size,
            None,
            outer,
        );
        InlineContentSizesResult {
            sizes: layout.content_inline_size.into(),
            depends_on_block_constraints: true,
        }
    }

    /// Lays out the contents. The sizes are given, and answered, in the outer axes.
    pub(crate) fn layout_turned(
        &self,
        layout_context: &LayoutContext,
        positioning_context: &mut PositioningContext,
        outer_block_size: SizeConstraint,
        outer_inline_size: Option<Au>,
        outer: &IndefiniteContainingBlock,
    ) -> TurnedLayout {
        let style = self.style();
        let own_block_size =
            outer_inline_size.map_or_else(SizeConstraint::default, SizeConstraint::Definite);
        let own_inline_size = match outer_block_size {
            SizeConstraint::Definite(size) => size,
            // Lines that nothing limits are as long as the box around, or as the window.
            // <https://drafts.csswg.org/css-writing-modes/#orthogonal-auto>
            SizeConstraint::MinMax(min_size, max_size) => {
                let ContentBoxSizesAndPBM {
                    pbm:
                        PaddingBorderMargin {
                            padding_border_sums,
                            margin,
                            ..
                        },
                    ..
                } = self
                    .layout_style()
                    .content_box_sizes_and_padding_border_margin(outer);
                let around = padding_border_sums.block + margin.auto_is(Au::zero).block_sum();
                let window = layout_context
                    .style_context
                    .stylist
                    .device()
                    .au_viewport_size();
                let available = outer.block_size().unwrap_or(
                    if style.writing_mode.is_vertical() {
                        window.height
                    } else {
                        window.width
                    },
                );
                self.own_inline_content_sizes(
                    layout_context,
                    &ConstraintSpace::new(own_block_size, style, None),
                )
                .sizes
                .shrink_to_fit(available - around)
                .clamp_between_extremums(min_size, max_size)
            },
        };
        let containing_block_for_children = ContainingBlock {
            size: ContainingBlockSize::new(own_inline_size, own_block_size),
            style,
        };
        let result = self
            .layout_in_own_axes(
                layout_context,
                positioning_context,
                &containing_block_for_children,
                &containing_block_for_children,
                None,
                &outer_inline_size.map_or_else(LazySize::intrinsic, LazySize::from),
            )
            .0;
        // The height that a table chose is a width out there, and the other way round.
        let content_inline_size = result.content_block_size;
        let is_table = result.content_inline_size_for_table.is_some();
        TurnedLayout {
            content_inline_size,
            result: IndependentFormattingContextLayoutResult {
                content_block_size: result
                    .content_inline_size_for_table
                    .unwrap_or(own_inline_size),
                content_inline_size_for_table: is_table.then_some(content_inline_size),
                // Its lines cannot stand on the lines around it.
                baselines: Baselines::default(),
                depends_on_block_constraints: true,
                ..result
            },
        }
    }
}

pub(crate) struct TurnedLayout {
    pub result: IndependentFormattingContextLayoutResult,
    /// How wide the contents are, in the outer axis.
    pub content_inline_size: Au,
}