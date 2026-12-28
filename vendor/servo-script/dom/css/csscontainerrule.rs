/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 44: how scripts see `@container`. Reading one stopped the page before.

use std::cell::RefCell;

use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::reflector::reflect_dom_object;
use servo_arc::Arc;
use style::shared_lock::{SharedRwLockReadGuard, ToCssWithGuard};
use style::stylesheets::CssRuleType;
use style::stylesheets::container_rule::{ContainerCondition, ContainerRule};
use style_traits::ToCss;

use super::cssconditionrule::CSSConditionRule;
use super::cssrule::SpecificCSSRule;
use super::cssstylesheet::CSSStyleSheet;
use crate::dom::bindings::codegen::Bindings::CSSContainerRuleBinding::CSSContainerRuleMethods;
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::css::cssgroupingrule::CSSGroupingRule;
use crate::dom::window::Window;

#[dom_struct]
pub(crate) struct CSSContainerRule {
    css_condition_rule: CSSConditionRule,
    #[ignore_malloc_size_of = "Stylo"]
    #[no_trace]
    container_rule: RefCell<Arc<ContainerRule>>,
}

impl CSSContainerRule {
    fn new_inherited(
        parent_rule: Option<&CSSGroupingRule>,
        parent_stylesheet: &CSSStyleSheet,
        containerrule: Arc<ContainerRule>,
    ) -> CSSContainerRule {
        let list = containerrule.rules.clone();
        CSSContainerRule {
            css_condition_rule: CSSConditionRule::new_inherited(
                parent_rule,
                parent_stylesheet,
                list,
            ),
            container_rule: RefCell::new(containerrule),
        }
    }

    pub(crate) fn new(
        cx: &mut JSContext,
        window: &Window,
        parent_rule: Option<&CSSGroupingRule>,
        parent_stylesheet: &CSSStyleSheet,
        containerrule: Arc<ContainerRule>,
    ) -> DomRoot<CSSContainerRule> {
        reflect_dom_object(
            cx,
            Box::new(CSSContainerRule::new_inherited(
                parent_rule,
                parent_stylesheet,
                containerrule,
            )),
            window,
        )
    }

    pub(crate) fn get_condition_text(&self) -> DOMString {
        self.container_rule
            .borrow()
            .conditions
            .to_css_string()
            .into()
    }

    /// The answer of the condition, if there is only one.
    fn with_condition(&self, ask: impl FnOnce(&ContainerCondition) -> String) -> DOMString {
        match &self.container_rule.borrow().conditions.0[..] {
            [condition] => ask(condition).into(),
            _ => DOMString::new(),
        }
    }

    pub(crate) fn update_rule(
        &self,
        containerrule: Arc<ContainerRule>,
        guard: &SharedRwLockReadGuard,
    ) {
        self.css_condition_rule
            .update_rules(containerrule.rules.clone(), guard);
        *self.container_rule.borrow_mut() = containerrule;
    }
}

impl SpecificCSSRule for CSSContainerRule {
    fn ty(&self) -> CssRuleType {
        CssRuleType::Container
    }

    fn get_css(&self) -> DOMString {
        let guard = self.css_condition_rule.shared_lock().read();
        self.container_rule.borrow().to_css_string(&guard).into()
    }
}

impl CSSContainerRuleMethods<crate::DomTypeHolder> for CSSContainerRule {
    /// <https://drafts.csswg.org/css-conditional-5/#dom-csscontainerrule-containername>
    fn ContainerName(&self) -> DOMString {
        self.with_condition(|condition| match condition.name() {
            name if name.is_none() => String::new(),
            name => name.to_css_string(),
        })
    }

    /// <https://drafts.csswg.org/css-conditional-5/#dom-csscontainerrule-containerquery>
    fn ContainerQuery(&self) -> DOMString {
        self.with_condition(|condition| {
            condition
                .query_condition()
                .map(ToCss::to_css_string)
                .unwrap_or_default()
        })
    }
}
