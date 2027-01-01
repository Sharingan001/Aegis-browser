/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 85: a box that only gets another opacity needs no new display list. Each translucent
//! box has a key in the list, and the painter gets the key with the new number. YouTube changes
//! the opacity of one canvas with every picture of the screen, and each time the list of the whole
//! page was made, sent and read again.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use rustc_hash::{FxHashMap, FxHashSet};
use style::dom::OpaqueNode;
use webrender_api::{PipelineId, PropertyBinding, PropertyBindingKey};

use crate::fragment_tree::{BoxFragment, Tag};

/// Pages in one process share the first half of their keys, so this counts for all of them.
static NEXT_KEY: AtomicU32 = AtomicU32::new(0);

struct Translucent {
    key: u64,
    tag: Option<Tag>,
    fragment: Arc<BoxFragment>,
}

#[derive(Default)]
pub(crate) struct Opacities {
    /// The translucent boxes in the last display list.
    listed: RefCell<FxHashMap<OpaqueNode, Vec<Translucent>>>,
    /// Those of the list before, while a new one is made. A box keeps its key, so that WebRender
    /// knows what it has painted already.
    before: RefCell<FxHashMap<OpaqueNode, Vec<Translucent>>>,
    /// What the painter does not know yet.
    changed: RefCell<FxHashMap<u64, f32>>,
    has_changed: Cell<bool>,
    /// Elements that are too far away to be in the list (patch 89).
    left_out: RefCell<FxHashSet<OpaqueNode>>,
}

impl Opacities {
    /// A new display list begins. It brings all numbers itself.
    pub(crate) fn begin(&self) {
        *self.before.borrow_mut() = std::mem::take(&mut *self.listed.borrow_mut());
        self.changed.borrow_mut().clear();
        self.left_out.borrow_mut().clear();
        self.has_changed.set(false);
    }

    pub(crate) fn end(&self) {
        self.before.borrow_mut().clear();
    }

    /// Puts a box into the list. Returns its key for WebRender.
    pub(crate) fn add(
        &self,
        fragment: &Arc<BoxFragment>,
        opacity: f32,
        pipeline: PipelineId,
        all: &mut Vec<(u64, f32)>,
    ) -> PropertyBinding<f32> {
        let tag = fragment.base.tag;
        let Some(node) = tag.map(|tag| tag.node) else {
            return opacity.into();
        };
        let mut listed = self.listed.borrow_mut();
        let boxes = listed.entry(node).or_default();
        // A box can lie in several pieces, and they come in the same order each time.
        let number = boxes.iter().filter(|other| other.tag == tag).count();
        let key = self.before.borrow().get(&node).and_then(|old| {
            let mut own = old.iter().filter(|other| other.tag == tag);
            own.nth(number).map(|old| old.key)
        });
        let key = key.unwrap_or_else(|| {
            u64::from(pipeline.0) << 32 | u64::from(NEXT_KEY.fetch_add(1, Ordering::Relaxed))
        });
        boxes.push(Translucent {
            key,
            tag,
            fragment: fragment.clone(),
        });
        all.push((key, opacity));
        PropertyBinding::Binding(PropertyBindingKey::new(key), opacity)
    }

    pub(crate) fn left_out(&self, fragment: &BoxFragment) {
        if let Some(tag) = fragment.base.tag {
            self.left_out.borrow_mut().insert(tag.node);
        }
    }

    /// The boxes of these elements have another opacity, and nothing else has changed. Returns false
    /// if only a new display list can show it.
    pub(crate) fn change(&self, nodes: &[OpaqueNode]) -> bool {
        let listed = self.listed.borrow();
        let mut changed = self.changed.borrow_mut();
        for node in nodes {
            let Some(boxes) = listed.get(node) else {
                // It is drawn as it is then when the user comes near.
                if self.left_out.borrow().contains(node) {
                    continue;
                }
                return false;
            };
            for one in boxes {
                let opacity = one.fragment.style().get_effects().opacity;
                changed.insert(one.key, opacity);
            }
        }
        self.has_changed.set(!changed.is_empty());
        true
    }

    pub(crate) fn has_changed(&self) -> bool {
        self.has_changed.get()
    }

    pub(crate) fn take_changed(&self) -> Vec<(u64, f32)> {
        self.has_changed.set(false);
        self.changed.borrow_mut().drain().collect()
    }
}
