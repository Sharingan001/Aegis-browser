/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 46: container queries. Styles can ask how big a box around them is, and that is
//! only known after the layout. So the layout gives the sizes back to the elements, and what is
//! inside a container with another size gets new styles and a new layout.
//! <https://drafts.csswg.org/css-conditional-5/#container-queries>

use app_units::Au;
use euclid::default::Size2D;
use layout_api::LayoutElement;
use rustc_hash::FxHashSet;
use script::layout_dom::ServoLayoutElement;
use style::dom::{OpaqueNode, TElement};
use style::invalidation::element::restyle_hints::RestyleHint;
use style::traversal_flags::TraversalFlags;
use style::values::computed::ContainerType;

use crate::context::LayoutContext;
use crate::dom::NodeExt;
use crate::layout_box_base::LayoutBoxBase;

/// The size that styles may know: only what cannot depend on the content.
fn size_for_styles(base: &LayoutBoxBase) -> Option<Size2D<Option<Au>>> {
    let container_type = base.style.get_box().container_type;
    if !container_type.is_size_container_type() {
        return None;
    }
    let size = base
        .fragments()
        .first()?
        .retrieve_box_fragment()?
        .content_rect()
        .size;
    let both = container_type.intersects(ContainerType::SIZE);
    let is_vertical = base.style.writing_mode.is_vertical();
    Some(Size2D::new(
        (both || !is_vertical).then_some(size.width),
        (both || is_vertical).then_some(size.height),
    ))
}

/// Notes the containers that got another size, and marks their content for new styles. Answers
/// with the flags for the next round, or `None` if everything fits.
///
/// Each container takes part once in a layout (`done`). So this ends, also on a page on which two
/// containers change the size of each other forever.
pub(crate) fn note_sizes(
    layout_context: &LayoutContext,
    done: &mut FxHashSet<OpaqueNode>,
) -> Option<TraversalFlags> {
    let containers = layout_context.containers.lock();
    let mut changed: Vec<_> = containers
        .iter()
        .filter(|node| !done.contains(node))
        .filter_map(|node| {
            // SAFETY: Scripts do not run during a layout, so all its nodes are still there.
            #[expect(unsafe_code)]
            let element = unsafe { ServoLayoutElement::from_opaque(*node) }?;
            // An earlier round may have hidden it.
            element.style_data()?;
            let size = element.as_node().with_layout_box_base(size_for_styles)??;
            (element.container_size() != Some(size)).then_some((*node, element, size))
        })
        .collect();

    // What was styled without knowing any size does not move to its first real place.
    let is_first_size = |element: &ServoLayoutElement| element.container_size().is_none();
    let flags = if changed.iter().any(|(_, element, _)| is_first_size(element)) {
        changed.retain(|(_, element, _)| is_first_size(element));
        TraversalFlags::WithoutTransitions
    } else {
        TraversalFlags::empty()
    };

    let nodes: FxHashSet<_> = changed.iter().map(|(node, ..)| *node).collect();
    let mut found_any = false;
    for (node, element, size) in changed {
        // SAFETY: The threads of the layout are done, and this is the only one that goes on.
        #[expect(unsafe_code)]
        let ancestors = || unsafe {
            std::iter::successors(
                element.dangerous_style_element().traversal_parent(),
                |parent| parent.traversal_parent(),
            )
        };
        // A container around this one may change its size once more, so that comes first.
        if ancestors()
            .any(|ancestor| nodes.contains(&style::dom::TNode::opaque(&ancestor.as_node())))
        {
            continue;
        }
        #[expect(unsafe_code)]
        unsafe {
            element.set_container_size(size);
            for ancestor in ancestors() {
                ancestor.set_dirty_descendants();
            }
        }
        // Itself too, for its `::before` and `::after`.
        element
            .element_data_mut()
            .hint
            .insert(RestyleHint::restyle_subtree());
        done.insert(node);
        found_any = true;
    }
    found_any.then_some(flags)
}
