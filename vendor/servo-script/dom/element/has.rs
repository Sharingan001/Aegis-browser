/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 34: gives elements their styles again when a change can change the answer of their
//! `:has()`. What the style sheets ask for is in `has_keys.rs` of the style library.
//!
//! shortcut: a `:has()` in a shadow tree is not told of texts directly in that tree, nor any of
//! custom states (`:state()`). Add them when a site needs it.

use js::context::NoGC;
use script_bindings::inheritance::Castable;
use selectors::matching::ElementSelectorFlags;
use style::LocalName;
use style::invalidation::element::has_keys::{HasKeys, has_keys};
use style::invalidation::element::restyle_hints::RestyleHint;
use stylo_dom::ElementState;
use web_atoms::local_name;

use crate::dom::bindings::codegen::Bindings::NodeBinding::NodeMethods;
use crate::dom::element::attributes::storage::AttrRef;
use crate::dom::element::{AttributeMutation, Element};
use crate::dom::iterators::ShadowIncluding;
use crate::dom::node::{Node, NodeTraits};

impl Element {
    /// After a change of a state such as `:checked`.
    pub(crate) fn state_changed_for_has(&self, no_gc: &NoGC, changed: ElementState) {
        if let Some(keys) = has_keys() &&
            keys.states.intersects(changed)
        {
            self.restyle_elements_with_has(no_gc, &keys);
        }
    }

    /// After a change of an attribute.
    pub(crate) fn attribute_changed_for_has(
        &self,
        no_gc: &NoGC,
        attr: AttrRef<'_>,
        mutation: &AttributeMutation,
    ) {
        let Some(keys) = has_keys() else {
            return;
        };
        let name = attr.local_name();
        let value = attr.value();
        let (old, new) = match mutation {
            AttributeMutation::Set(old) => (*old, Some(&*value)),
            AttributeMutation::Removed => (Some(&*value), None),
        };
        let is_asked_for = keys.attributes.contains(LocalName::cast(name)) ||
            if name == &local_name!("class") {
                let old = old.map_or(&[][..], |value| value.as_tokens());
                let new = new.map_or(&[][..], |value| value.as_tokens());
                let changed = |from: &[_], to: &[_]| {
                    from.iter()
                        .any(|class| !to.contains(class) && keys.has_class(class))
                };
                changed(old, new) || changed(new, old)
            } else if name == &local_name!("id") {
                let is_key = |value: &style::attr::AttrValue| keys.has_id(value.as_atom());
                old.is_some_and(is_key) || new.is_some_and(is_key)
            } else {
                false
            };
        if is_asked_for {
            self.restyle_elements_with_has(no_gc, &keys);
        }
    }

    /// After this element came into the page or left it, alone or in another one. `parent` is
    /// that of the one that moved.
    pub(crate) fn moved_for_has(&self, no_gc: &NoGC, parent: &Node) {
        let Some(keys) = has_keys() else {
            return;
        };
        if keys.any_child || self.is_asked_for(&keys) {
            restyle_elements_with_has(no_gc, parent, &keys, false);
        } else if keys.any_sibling {
            restyle_elements_with_has(no_gc, parent, &keys, true);
        }
    }

    /// After a change of the children, which can also be texts.
    pub(crate) fn children_changed_for_has(&self, no_gc: &NoGC) {
        if let Some(keys) = has_keys() &&
            keys.any_child
        {
            restyle_elements_with_has(no_gc, self.upcast(), &keys, false);
        }
    }

    fn is_asked_for(&self, keys: &HasKeys) -> bool {
        keys.types.contains(LocalName::cast(self.local_name())) ||
            keys.states.intersects(self.state()) ||
            self.attrs().borrow().iter().any(|attr| {
                let name = attr.local_name();
                keys.attributes.contains(LocalName::cast(name)) ||
                    (name == &local_name!("class") &&
                        attr.value()
                            .as_tokens()
                            .iter()
                            .any(|class| keys.has_class(class))) ||
                    (name == &local_name!("id") && keys.has_id(attr.value().as_atom()))
            })
    }

    fn restyle_elements_with_has(&self, no_gc: &NoGC, keys: &HasKeys) {
        if let Some(parent) = self
            .upcast::<Node>()
            .inclusive_ancestors_unrooted(no_gc, ShadowIncluding::Yes)
            .nth(1)
        {
            restyle_elements_with_has(no_gc, &parent, keys, false);
        }
    }
}

/// Restyles the elements that asked something with `:has()` and are `parent`, around it, or
/// beside one of these, or only the children of `parent`.
fn restyle_elements_with_has(no_gc: &NoGC, parent: &Node, keys: &HasKeys, only_children: bool) {
    if !parent.is_connected() {
        return;
    }
    let restyle = |node: &Node| {
        let Some(element) = node.downcast::<Element>() else {
            return;
        };
        let flags = element.get_selector_flags();
        let mut hint = RestyleHint::empty();
        if flags.contains(ElementSelectorFlags::ANCHORS_RELATIVE_SELECTOR) {
            hint |= RestyleHint::RESTYLE_SELF;
        }
        let mut target = None;
        if flags.contains(ElementSelectorFlags::ANCHORS_RELATIVE_SELECTOR_NON_SUBJECT) {
            hint |= RestyleHint::restyle_subtree();
            if keys.is_for_siblings {
                target = node.GetParentElement();
            }
        }
        if !hint.is_empty() {
            let target = target.as_deref().unwrap_or(element);
            target
                .owner_document_unrooted(no_gc)
                .ensure_pending_restyle(target)
                .hint
                .insert(hint);
        }
    };
    for around in parent.inclusive_ancestors_unrooted(no_gc, ShadowIncluding::Yes) {
        if keys.looks_at_siblings {
            around.children_unrooted(no_gc).for_each(|child| restyle(&child));
        }
        if only_children {
            return;
        }
        restyle(&around);
    }
}