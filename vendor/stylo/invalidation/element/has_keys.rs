/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 34: which changes of a page can change the answer of a `:has()`.
//!
//! Servo can match `:has()`, but had it switched off: a change deep inside an element can change
//! the answer for the element, and nothing said so. This list says what the `:has()` of the
//! style sheets ask for. The page's changes are compared with it, and only when one is on it, the
//! elements that asked get their styles again.
//!
//! shortcut: one list for all pages of a process, and it only grows. That can cause work that is
//! not needed, never a wrong style. Keep one for each document if that shows in measurements.

use crate::selector_parser::{NonTSPseudoClass, SelectorImpl};
use crate::{Atom, LocalName};
use dom::ElementState;
use rustc_hash::FxHashSet;
use selectors::parser::{
    Combinator, Component, RelativeSelector, RelativeSelectorMatchHint, Selector, SelectorIter,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, RwLock, RwLockReadGuard};

static USED: AtomicBool = AtomicBool::new(false);
static KEYS: LazyLock<RwLock<HasKeys>> = LazyLock::new(|| {
    RwLock::new(HasKeys {
        classes: Default::default(),
        ids: Default::default(),
        attributes: Default::default(),
        types: Default::default(),
        states: ElementState::empty(),
        any_child: false,
        any_sibling: false,
        looks_at_siblings: false,
        is_for_siblings: false,
    })
});

/// What the `:has()` of the style sheets ask for.
pub struct HasKeys {
    /// Class names in small letters, because old pages ignore the case.
    classes: FxHashSet<Atom>,
    ids: FxHashSet<Atom>,
    /// Names of attributes.
    pub attributes: FxHashSet<LocalName>,
    /// Names of elements, where a `:has()` asks for nothing better.
    pub types: FxHashSet<LocalName>,
    /// States such as `:checked`.
    pub states: ElementState,
    /// Any added or removed child can matter, as for `:has(> *)`, `:empty` or `:first-child`.
    pub any_child: bool,
    /// Any added or removed sibling can matter for the elements beside it, as for `:has(+ .a)`.
    pub any_sibling: bool,
    /// Some `:has()` look at the elements after the one that asks.
    pub looks_at_siblings: bool,
    /// Some rules are for elements after the one that asks, as `.a:has(.b) + .c`.
    pub is_for_siblings: bool,
}

/// The list, if a style sheet of this process has a `:has()`.
pub fn has_keys() -> Option<RwLockReadGuard<'static, HasKeys>> {
    USED.load(Ordering::Relaxed)
        .then(|| KEYS.read().unwrap_or_else(|e| e.into_inner()))
}

/// Adds the content of one `:has()`, which is in `selector` or in one of `outer`.
pub(super) fn add<'a>(
    list: &[RelativeSelector<SelectorImpl>],
    mut outer: impl Iterator<Item = &'a Selector<SelectorImpl>>,
) {
    let mut keys = KEYS.write().unwrap_or_else(|e| e.into_inner());
    keys.is_for_siblings |= outer.any(|selector| {
        selector
            .iter_raw_match_order()
            .any(|part| part.as_combinator().is_some_and(|c| c.is_sibling()))
    });
    for relative in list {
        match relative.match_hint {
            RelativeSelectorMatchHint::InNextSibling
            | RelativeSelectorMatchHint::InNextSiblingSubtree => {
                keys.any_sibling = true;
                keys.looks_at_siblings = true;
            },
            RelativeSelectorMatchHint::InSibling | RelativeSelectorMatchHint::InSiblingSubtree => {
                keys.looks_at_siblings = true;
            },
            RelativeSelectorMatchHint::InChild | RelativeSelectorMatchHint::InSubtree => {},
        }
        keys.add_selector(relative.selector.iter_skip_relative_selector_anchor(), true);
    }
    USED.store(true, Ordering::Relaxed);
}

impl HasKeys {
    /// Whether this is on the list, in small or capital letters.
    pub fn has_class(&self, class: &Atom) -> bool {
        self.classes.contains(&class.to_ascii_lowercase())
    }

    /// Whether this is on the list, in small or capital letters.
    pub fn has_id(&self, id: &Atom) -> bool {
        self.ids.contains(&id.to_ascii_lowercase())
    }

    fn add_name(names: &mut FxHashSet<LocalName>, name: &LocalName, lower: &LocalName) {
        names.insert(name.clone());
        names.insert(lower.clone());
    }

    /// `is_wanted` is false in a `:not()`. An added element does not have what is in there, so it
    /// must be found by something else.
    fn add_selector(&mut self, mut iter: SelectorIter<SelectorImpl>, is_wanted: bool) {
        loop {
            let mut is_found = false;
            let mut name = None;
            for part in &mut iter {
                match part {
                    Component::Class(class) => {
                        self.classes.insert(class.0.to_ascii_lowercase());
                        is_found = true;
                    },
                    Component::ID(id) => {
                        self.ids.insert(id.0.to_ascii_lowercase());
                        is_found = true;
                    },
                    Component::AttributeInNoNamespaceExists {
                        local_name,
                        local_name_lower,
                    } => {
                        Self::add_name(&mut self.attributes, local_name, local_name_lower);
                        is_found = true;
                    },
                    Component::AttributeInNoNamespace { local_name, .. } => {
                        self.attributes.insert(local_name.clone());
                        is_found = true;
                    },
                    Component::AttributeOther(other) => {
                        Self::add_name(
                            &mut self.attributes,
                            &other.local_name,
                            &other.local_name_lower,
                        );
                        is_found = true;
                    },
                    Component::NonTSPseudoClass(class) => {
                        if matches!(class, NonTSPseudoClass::Lang(..)) {
                            self.attributes.insert(local_name!("lang"));
                        }
                        self.states |= class.state_flag();
                        is_found |= !class.state_flag().is_empty();
                    },
                    Component::Is(list) | Component::Where(list) => {
                        for selector in list.slice() {
                            self.add_selector(selector.iter(), is_wanted);
                        }
                        is_found = true;
                    },
                    Component::Negation(list) => {
                        for selector in list.slice() {
                            self.add_selector(selector.iter(), false);
                        }
                    },
                    Component::NthOf(nth) => {
                        for selector in nth.selectors() {
                            self.add_selector(selector.iter(), false);
                        }
                        self.any_child = true;
                    },
                    Component::Empty | Component::Nth(..) => self.any_child = true,
                    Component::LocalName(local_name) => name = Some(local_name),
                    _ => {},
                }
            }
            if is_wanted && !is_found {
                match name {
                    Some(name) => Self::add_name(&mut self.types, &name.name, &name.lower_name),
                    None => self.any_child = true,
                }
            }
            match iter.next_sequence() {
                // Something else between two elements separates them.
                Some(Combinator::NextSibling) => self.any_child = true,
                Some(_) => {},
                None => return,
            }
        }
    }
}