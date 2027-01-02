/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 104: the events of animations by scripts (D-102).

use dom_struct::dom_struct;
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::num::Finite;
use script_bindings::reflector::reflect_dom_object_with_proto;
use stylo_atoms::Atom;

use crate::dom::bindings::codegen::Bindings::AnimationPlaybackEventBinding::{
    AnimationPlaybackEventInit, AnimationPlaybackEventMethods,
};
use crate::dom::bindings::codegen::Bindings::EventBinding::EventMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::event::Event;
use crate::dom::window::Window;

/// <https://drafts.csswg.org/web-animations-1/#the-animationplaybackevent-interface>
#[dom_struct]
pub(crate) struct AnimationPlaybackEvent {
    event: Event,
    current_time: Option<Finite<f64>>,
    timeline_time: Option<Finite<f64>>,
}

impl AnimationPlaybackEvent {
    pub(crate) fn new(
        cx: &mut JSContext,
        window: &Window,
        type_: Atom,
        current_time: Option<f64>,
        timeline_time: Option<f64>,
    ) -> DomRoot<Self> {
        let times = (
            current_time.and_then(Finite::new),
            timeline_time.and_then(Finite::new),
        );
        Self::new_with_proto(cx, window, None, type_, (false, false), times)
    }

    fn new_with_proto(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
        type_: Atom,
        (bubbles, cancelable): (bool, bool),
        (current_time, timeline_time): (Option<Finite<f64>>, Option<Finite<f64>>),
    ) -> DomRoot<Self> {
        let event = Self {
            event: Event::new_inherited(),
            current_time,
            timeline_time,
        };
        let event = reflect_dom_object_with_proto(cx, Box::new(event), window, proto);
        event
            .upcast::<Event>()
            .init_event(type_, bubbles, cancelable);
        event
    }
}

impl AnimationPlaybackEventMethods<crate::DomTypeHolder> for AnimationPlaybackEvent {
    /// <https://drafts.csswg.org/web-animations-1/#dom-animationplaybackevent-animationplaybackevent>
    fn Constructor(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
        type_: DOMString,
        init: &AnimationPlaybackEventInit,
    ) -> DomRoot<Self> {
        let flags = (init.parent.bubbles, init.parent.cancelable);
        let times = (init.currentTime, init.timelineTime);
        Self::new_with_proto(cx, window, proto, Atom::from(type_), flags, times)
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animationplaybackevent-currenttime>
    fn GetCurrentTime(&self) -> Option<Finite<f64>> {
        self.current_time
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animationplaybackevent-timelinetime>
    fn GetTimelineTime(&self) -> Option<Finite<f64>> {
        self.timeline_time
    }

    /// <https://dom.spec.whatwg.org/#dom-event-istrusted>
    fn IsTrusted(&self) -> bool {
        self.upcast::<Event>().IsTrusted()
    }
}
