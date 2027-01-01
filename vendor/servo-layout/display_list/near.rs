/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 89: what lies far above or below the window is not in the display list. Pages that
//! never end grew slower with each screen that somebody scrolled: every change made the list of the
//! whole page again, sent it, and had it read and built into a scene.

use paint_api::display_list::{PaintDisplayListInfo, ScrollTree, SpatialTreeNodeInfo};
use servo_base::id::ScrollTreeNodeId;
use webrender_api::ExternalScrollId;
use webrender_api::units::{LayoutRect, LayoutSize};

/// So many windows around the one that is seen are in the list. Pictures that are more than four
/// windows away are given up (patch 57), and they come back before they are seen, so this is more.
const KEPT: f32 = 8.0;
/// A new list is made when there are only so many left. The page then has the time of five windows,
/// also if its scripts are busy.
const LEFT: f32 = 5.0;
/// A page in a page is laid out once before it knows its size. With a window of no height, all of it
/// would be far away, and it would be there without its letters for a moment.
const SMALLEST: LayoutSize = LayoutSize::new(600.0, 600.0);

/// Where a page in the page is, and in which of the places that scroll.
pub(crate) type Frame = (ScrollTreeNodeId, LayoutRect);

/// The part of the page that is in the display list.
pub(crate) struct Near {
    /// The place where the whole page scrolls.
    node: ScrollTreeNodeId,
    area: LayoutRect,
    /// Pages in the page. They have to stay in the list, or nobody would hear that they are ready.
    frames: Vec<Frame>,
    /// Of each place that scrolls or is turned, whether it lies in a box that is far away and cuts
    /// off what is outside of it. Otherwise it stays in the list: nobody simply knows where it is.
    far_nodes: Vec<bool>,
}

fn around(paint_info: &PaintDisplayListInfo, windows: f32) -> LayoutRect {
    let window = paint_info.viewport_details.layout_size();
    let root = ExternalScrollId(0, paint_info.pipeline_id);
    let offset = paint_info.scroll_tree.scroll_offset(root);
    let seen = LayoutRect::from_size(window).translate(offset.unwrap_or_default());
    let more = window.max(SMALLEST) * windows;
    seen.inflate(more.width, more.height)
}

impl Near {
    pub(crate) fn new(paint_info: &PaintDisplayListInfo, frames: &[Frame]) -> Self {
        let mut near = Self {
            node: paint_info.root_scroll_node_id,
            area: around(paint_info, KEPT),
            frames: frames.to_vec(),
            far_nodes: Vec::new(),
        };
        near.far_nodes = near.find_far_nodes(&paint_info.scroll_tree);
        near
    }

    fn find_far_nodes(&self, tree: &ScrollTree) -> Vec<bool> {
        let mut needed = vec![false; tree.nodes.len()];
        for (node, _) in &self.frames {
            let mut next = Some(*node);
            while let Some(node) = next.filter(|node| !needed[node.index]) {
                needed[node.index] = true;
                next = tree.nodes[node.index].parent;
            }
        }
        let mut far: Vec<bool> = Vec::with_capacity(needed.len());
        // Each one comes after the one that it is in.
        for (node, needed) in tree.nodes.iter().zip(needed) {
            let is_far = node.parent.is_some_and(|parent| match &node.info {
                _ if far[parent.index] => true,
                SpatialTreeNodeInfo::Scroll(info) => self.is_far(parent, &info.clip_rect),
                _ => false,
            });
            far.push(is_far && !needed);
        }
        far
    }

    pub(crate) fn is_far(&self, node: ScrollTreeNodeId, area: &LayoutRect) -> bool {
        if node != self.node {
            return self.far_nodes.get(node.index).is_some_and(|far| *far);
        }
        !self.area.intersects(area) &&
            !self.frames.iter().any(|(_, frame)| frame.intersects(area))
    }

    /// Whether the user comes near to what is not in the list.
    pub(crate) fn is_over(&self, paint_info: &PaintDisplayListInfo) -> bool {
        let page = LayoutRect::from_size(paint_info.content_size);
        let wanted = around(paint_info, LEFT).intersection(&page);
        wanted.is_some_and(|wanted| !self.area.contains_box(&wanted))
    }
}

#[cfg(test)]
mod tests {
    use embedder_traits::ViewportDetails;
    use paint_api::display_list::AxesScrollSensitivity;
    use paint_api::display_list::ScrollType;
    use webrender_api::units::LayoutPoint;
    use webrender_api::PipelineId;

    use super::*;

    #[test]
    fn nothing_is_far_while_the_size_is_not_known() {
        let scrolls = AxesScrollSensitivity {
            x: ScrollType::Script,
            y: ScrollType::Script,
        };
        let info = PaintDisplayListInfo::new(
            ViewportDetails::default(),
            LayoutRect::from_size(LayoutSize::new(0.0, 90_000.0)),
            PipelineId(1, 1),
            Default::default(),
            scrolls,
            true,
        );
        let near = Near::new(&info, &[]);
        let at = |y: f32| {
            let origin = LayoutPoint::new(0.0, y);
            LayoutRect::from_origin_and_size(origin, LayoutSize::new(100.0, 100.0))
        };
        let node = info.root_scroll_node_id;
        assert!(!near.is_far(node, &at(0.0)) && !near.is_far(node, &at(4000.0)));
        assert!(near.is_far(node, &at(9000.0)));
    }
}
