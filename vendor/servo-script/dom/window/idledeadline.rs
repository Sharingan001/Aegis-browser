/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 68: `requestIdleCallback`, for work that a page can do later (D-075). Every other
//! large browser has it, and sites that take Aegis for Firefox stop without it.

use std::cell::Cell;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::callback::{RootedCallback, TracedCallback};
use script_bindings::cell::DomRefCell;
use script_bindings::reflector::{Reflector, reflect_dom_object};

use crate::dom::bindings::callback::ExceptionHandling;
use crate::dom::bindings::codegen::Bindings::IdleDeadlineBinding::{
    IdleDeadlineMethods, IdleRequestCallback, IdleRequestOptions,
};
use crate::dom::bindings::codegen::Bindings::PerformanceBinding::{
    DOMHighResTimeStamp, PerformanceMethods,
};
use crate::dom::bindings::codegen::Bindings::WindowBinding::WindowMethods;
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::DomRoot;
use crate::dom::window::Window;
use crate::event_loop::timers::OneshotTimerCallback;

/// The longest time that the standard allows, so that nobody notices when they do something.
const ROOM: Duration = Duration::from_millis(50);
/// While the page draws, the next picture is due much sooner.
const ROOM_BETWEEN_PICTURES: Duration = Duration::from_millis(8);
/// What the page and the user want now goes first.
const LATER: Duration = Duration::from_millis(4);

/// <https://w3c.github.io/requestidlecallback/#the-idledeadline-interface>
#[dom_struct]
pub(crate) struct IdleDeadline {
    reflector_: Reflector,
    end: DOMHighResTimeStamp,
    did_timeout: bool,
}

impl IdleDeadlineMethods<crate::DomTypeHolder> for IdleDeadline {
    /// <https://w3c.github.io/requestidlecallback/#the-timeremaining-method>
    fn TimeRemaining(&self, cx: &mut JSContext) -> DOMHighResTimeStamp {
        // The clock of the page, which may be less exact on purpose.
        let now = self.global().performance(cx).Now();
        Finite::wrap((*self.end - *now).max(0.0))
    }

    /// <https://w3c.github.io/requestidlecallback/#dom-idledeadline-didtimeout>
    fn DidTimeout(&self) -> bool {
        self.did_timeout
    }
}

#[derive(JSTraceable, MallocSizeOf)]
struct Request {
    handle: u32,
    callback: TracedCallback<IdleRequestCallback>,
    /// From here on it runs also when there is no time left.
    latest: Option<Instant>,
}

impl js::gc::Rootable for Request {}

/// What a window was asked to do later.
#[derive(Default, JSTraceable, MallocSizeOf)]
pub(crate) struct IdleRequests {
    last: Cell<u32>,
    waiting: DomRefCell<VecDeque<Request>>,
    is_planned: Cell<bool>,
}

impl IdleRequests {
    /// <https://w3c.github.io/requestidlecallback/#the-requestidlecallback-method>
    pub(crate) fn add(
        &self,
        window: &Window,
        callback: RootedCallback<IdleRequestCallback>,
        options: &IdleRequestOptions,
    ) -> u32 {
        let handle = self.last.get().wrapping_add(1).max(1);
        self.last.set(handle);
        let timeout = options.timeout.filter(|timeout| *timeout > 0);
        let latest = timeout.map(|t| Instant::now() + Duration::from_millis(t.into()));
        self.waiting.borrow_mut().push_back(Request {
            handle,
            callback: callback.to_traced(),
            latest,
        });
        self.plan(window);
        handle
    }

    /// <https://w3c.github.io/requestidlecallback/#the-cancelidlecallback-method>
    pub(crate) fn cancel(&self, handle: u32) {
        self.waiting.borrow_mut().retain(|r| r.handle != handle);
    }

    fn plan(&self, window: &Window) {
        if !self.is_planned.replace(true) {
            window
                .as_global_scope()
                .schedule_callback(OneshotTimerCallback::IdlePeriod, LATER);
        }
    }

    /// <https://w3c.github.io/requestidlecallback/#start-an-idle-period-algorithm>
    pub(crate) fn run(&self, cx: &mut JSContext, window: &Window) {
        self.is_planned.set(false);
        let room = if window
            .Document()
            .has_active_request_animation_frame_callbacks()
        {
            ROOM_BETWEEN_PICTURES
        } else {
            ROOM
        };
        let start = window.Performance(cx).Now();
        let end = Finite::wrap(*start + room.as_secs_f64() * 1000.0);
        // What these ask for waits for the next time.
        let count = self.waiting.borrow().len();
        for _ in 0..count {
            let now = Instant::now();
            // By the clock of the page, or it would be asked although it sees that none is left.
            let has_room = *window.Performance(cx).Now() < *end;
            let mut waiting = self.waiting.borrow_mut();
            let next = waiting
                .iter()
                .position(|r| has_room || r.latest.is_some_and(|latest| now >= latest));
            rooted!(&in(cx) let request = next.and_then(|next| waiting.remove(next)));
            drop(waiting);
            let Some(ref request) = *request else {
                break;
            };
            let deadline = IdleDeadline {
                reflector_: Reflector::new(),
                end,
                did_timeout: request.latest.is_some_and(|latest| now >= latest),
            };
            let deadline: DomRoot<IdleDeadline> =
                reflect_dom_object(cx, Box::new(deadline), window);
            let _ = request
                .callback
                .Call__(cx, &deadline, ExceptionHandling::Report);
        }
        if !self.waiting.borrow().is_empty() {
            self.plan(window);
        }
    }
}
