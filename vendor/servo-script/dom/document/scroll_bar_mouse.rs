/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 39: what the mouse does with a scroll bar. The page does not hear of it.

use std::time::Instant;

use embedder_traits::{MouseButton, MouseButtonAction, MouseButtonEvent};
use euclid::Point2D;
use js::context::JSContext;
use layout_api::{HitTestFlags, ScrollContainerQueryFlags};
use script_bindings::codegen::GenericBindings::DocumentBinding::DocumentMethods;
use script_bindings::codegen::GenericBindings::WindowBinding::{ScrollBehavior, WindowMethods};
use script_bindings::inheritance::Castable;
use script_bindings::root::{Dom, DomRoot};
use script_traits::ConstellationInputEvent;
use style::values::computed::ScrollbarWidth;
use style_traits::CSSPixel;

use crate::dom::document::document_event_handler::DocumentEventHandler;
use crate::dom::iterators::ShadowIncluding;
use crate::dom::node::Node;
use crate::dom::bindings::str::DOMString;
use crate::dom::types::{Element, GlobalScope, Window};
use crate::dom::window::scrolling_box::{ScrollingBox, ScrollingBoxSource};
use crate::scroll_bar::{Part, STEP, ScrollBar, WIDTH};

/// From the press on a scroll bar until the button is up again.
#[derive(JSTraceable, MallocSizeOf)]
#[cfg_attr(crown, crown::unrooted_must_root_lint::must_root)]
pub(crate) struct ScrollBarPress {
    /// What scrolls. Without one it is the page.
    element: Option<Dom<Element>>,
    down: bool,
    /// Where the mouse and the content were when it began.
    mouse: f32,
    offset: f32,
    /// How far the content moves for one pixel of the mouse. Zero if it does not hold the thumb.
    pull: f32,
    /// What is held, where on the bar, and since when.
    #[no_trace]
    #[ignore_malloc_size_of = "Nothing on the heap"]
    part: Part,
    place: f32,
    since: Instant,
}

/// Milliseconds until a button that is held down goes on, and then between two steps.
const HOLD: i64 = 400;
const REPEAT: i64 = 50;

/// The scroll bar under the mouse.
struct Found {
    scrolls: ScrollingBox,
    down: bool,
    bar: ScrollBar,
    /// Where on the bar.
    place: f32,
}

impl DocumentEventHandler {
    /// Takes a press or release of the mouse if it is on a scroll bar.
    pub(super) fn scroll_bar_takes_button(
        &self,
        cx: &mut JSContext,
        event: &MouseButtonEvent,
        input_event: &ConstellationInputEvent,
    ) -> bool {
        if event.button != MouseButton::Primary {
            return false;
        }
        if event.action == MouseButtonAction::Up {
            return self.scroll_bar_press.borrow_mut().take().is_some();
        }
        let Some(point) = point_of(input_event) else {
            return false;
        };
        let Some(node) = self
            .window
            .hit_test_from_input_event(cx, HitTestFlags::empty(), input_event)
            .map(|hit| hit.node)
        else {
            return false;
        };
        let Some(Found { scrolls, down, bar, place }) = self.scroll_bar_at(cx, &node, point) else {
            return false;
        };

        let offset = scrolls.scroll_position(cx);
        let offset = if down { offset.y } else { offset.x };
        let part = bar.part_at(place, offset);
        let since = Instant::now();
        *self.scroll_bar_press.borrow_mut() = Some(ScrollBarPress {
            element: match scrolls.target() {
                ScrollingBoxSource::Element(element) => Some(Dom::from_ref(element)),
                ScrollingBoxSource::Viewport(_) => None,
            },
            down,
            mouse: if down { point.y } else { point.x },
            offset,
            pull: if part == Part::Thumb && bar.ratio > 0.0 {
                1.0 / bar.ratio
            } else {
                0.0
            },
            part,
            place,
            since,
        });
        self.scroll_while_held(cx, since, HOLD);
        true
    }

    /// Moves the content for a button, or the place beside the thumb, until it is let go or the
    /// thumb has come to the mouse.
    fn scroll_while_held(&self, cx: &mut JSContext, since: Instant, wait: i64) {
        let (element, down, part, place) = {
            let press = self.scroll_bar_press.borrow();
            let Some(press) = press.as_ref().filter(|press| press.since == since) else {
                return;
            };
            let element = press.element.as_ref().map(|element| element.as_rooted());
            (element, press.down, press.part, press.place)
        };
        let Some(scrolls) = self.box_of_press(cx, element) else {
            return;
        };
        let (offset, size) = (scrolls.scroll_position(cx), scrolls.size(cx));
        let (offset, page) = if down {
            (offset.y, size.height)
        } else {
            (offset.x, size.width)
        };
        let by = match part {
            Part::Thumb => return,
            Part::ButtonBack => -STEP,
            Part::ButtonOn => STEP,
            Part::PageBack => -0.9 * page,
            Part::PageOn => 0.9 * page,
        };
        if scrolls
            .scroll_bar(cx, down)
            .is_none_or(|bar| bar.part_at(place, offset) != part)
        {
            return;
        }
        scroll_along(cx, &scrolls, down, offset + by);
        self.window
            .upcast::<GlobalScope>()
            .run_steps_after_a_timeout(
                // The steps of one name run in the order of their waits, so a long and a short
                // one need two names.
                DOMString::from_static(if wait == HOLD {
                    "scroll bar held"
                } else {
                    "scroll bar goes on"
                }),
                wait,
                move |cx, global| {
                    if let Some(window) = global.downcast::<Window>() {
                        let document = window.Document();
                        document
                            .event_handler()
                            .scroll_while_held(cx, since, REPEAT);
                    }
                },
            );
    }

    fn box_of_press(
        &self,
        cx: &mut JSContext,
        element: Option<DomRoot<Element>>,
    ) -> Option<ScrollingBox> {
        let flags = ScrollContainerQueryFlags::Inclusive;
        match element {
            Some(element) => element.scrolling_box(cx, flags),
            None => self.window.Document().viewport_scrolling_box(cx, flags).into(),
        }
    }

    /// Takes a movement of the mouse while it holds a scroll bar.
    pub(super) fn scroll_bar_takes_move(
        &self,
        cx: &mut JSContext,
        input_event: &ConstellationInputEvent,
    ) -> bool {
        // The button can go up outside of this frame.
        if !input_event.primary_button_is_pressed() {
            self.scroll_bar_press.borrow_mut().take();
            return false;
        }
        let (element, down, to) = {
            let press = self.scroll_bar_press.borrow();
            let (Some(press), Some(point)) = (press.as_ref(), point_of(input_event)) else {
                return press.is_some();
            };
            if press.pull == 0.0 {
                return true;
            }
            let mouse = if press.down { point.y } else { point.x };
            (
                press.element.as_ref().map(|element| element.as_rooted()),
                press.down,
                press.offset + (mouse - press.mouse) * press.pull,
            )
        };
        if let Some(scrolls) = self.box_of_press(cx, element) {
            scroll_along(cx, &scrolls, down, to);
        }
        true
    }

    /// Whether there is a scroll bar over the page here.
    pub(super) fn is_over_scroll_bar(
        &self,
        cx: &mut JSContext,
        node: &Node,
        input_event: &ConstellationInputEvent,
    ) -> bool {
        point_of(input_event).is_some_and(|point| self.scroll_bar_at(cx, node, point).is_some())
    }

    fn scroll_bar_at(
        &self,
        cx: &mut JSContext,
        node: &Node,
        point: Point2D<f32, CSSPixel>,
    ) -> Option<Found> {
        // The bars of the page are above everything.
        let page = self
            .window
            .Document()
            .viewport_scrolling_box(cx, ScrollContainerQueryFlags::Inclusive);
        if let Some(found) = scroll_bar_of(cx, page, point) {
            return Some(found);
        }
        let mut next = node
            .inclusive_ancestors(ShadowIncluding::Yes)
            .find_map(DomRoot::downcast::<Element>)?
            .scrolling_box(cx, ScrollContainerQueryFlags::Inclusive);
        while let Some(scrolls) = next.filter(|scrolls| !scrolls.is_viewport()) {
            next = scrolls.parent(cx);
            if let Some(found) = scroll_bar_of(cx, scrolls, point) {
                return Some(found);
            }
        }
        None
    }
}

fn point_of(input_event: &ConstellationInputEvent) -> Option<Point2D<f32, CSSPixel>> {
    Some(input_event.hit_test_result.as_ref()?.point_in_viewport)
}

fn scroll_bar_of(
    cx: &mut JSContext,
    scrolls: ScrollingBox,
    point: Point2D<f32, CSSPixel>,
) -> Option<Found> {
    let (left, top) = match scrolls.target() {
        ScrollingBoxSource::Element(element) => {
            let corner = element.upcast::<Node>().padding_box(cx)?.origin;
            (corner.x.to_f32_px(), corner.y.to_f32_px())
        },
        ScrollingBoxSource::Viewport(_) => (0.0, 0.0),
    };
    let size = scrolls.size(cx);
    let (x, y) = (point.x - left, point.y - top);
    let down = x >= size.width - WIDTH;
    if x < 0.0 || y < 0.0 || x >= size.width || y >= size.height {
        return None;
    }
    if !down && y < size.height - WIDTH {
        return None;
    }
    let bar = scrolls.scroll_bar(cx, down)?;
    let place = if down { y } else { x };
    if place >= bar.length {
        return None;
    }
    let element = match scrolls.target() {
        ScrollingBoxSource::Element(element) => Some(element.clone()),
        ScrollingBoxSource::Viewport(document) => document.GetDocumentElement(),
    };
    let hidden = element
        .and_then(|element| element.style(cx))
        .is_none_or(|style| style.get_ui().scrollbar_width == ScrollbarWidth::None);
    (!hidden).then_some(Found { scrolls, down, bar, place })
}

fn scroll_along(cx: &mut JSContext, scrolls: &ScrollingBox, down: bool, to: f32) {
    let mut position = scrolls.scroll_position(cx);
    if down {
        position.y = to;
    } else {
        position.x = to;
    }
    scrolls.scroll_to(cx, position, ScrollBehavior::Auto);
}