/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Animations by scripts.
//!
//! Aegis patch 104 (D-102): Servo only had the constructor, so nothing ever moved. This follows the
//! procedures of <https://drafts.csswg.org/web-animations-1/> in their order. The
//! [`AnimationManager`](crate::dom::document::animation_manager::AnimationManager) of the document
//! calls [`Animation::tick`] for each picture, and what it looks like is worked out in
//! `style::scripted`. All times are in milliseconds.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU64, Ordering};

use dom_struct::dom_struct;
use js::context::JSContext;
use js::rust::HandleObject;
use layout_api::QueryMsg;
use script_bindings::cell::DomRefCell;
use script_bindings::codegen::GenericBindings::WindowBinding::WindowMethods;
use script_bindings::error::{Error, ErrorResult, Fallible};
use script_bindings::inheritance::Castable;
use script_bindings::num::Finite;
use script_bindings::reflector::{DomObject, reflect_dom_object_with_proto};
use script_bindings::root::{Dom, DomRoot};
use script_bindings::str::DOMString;
use style::animation::AnimationSetKey;
use style::properties::{Importance, PropertyDeclarationBlock};
use style::scripted::ScriptedAnimation;
use stylo_atoms::Atom;

use crate::dom::animationeffect::AnimationEffect;
use crate::dom::animations::keyframeeffect::KeyframeEffect;
use crate::dom::animations::timing::{Moment, Phase};
use crate::dom::bindings::codegen::Bindings::AnimationBinding::{
    AnimationMethods, AnimationPlayState, AnimationReplaceState,
};
use crate::dom::bindings::codegen::Bindings::CSSStyleDeclarationBinding::CSSStyleDeclarationMethods;
use crate::dom::bindings::codegen::Bindings::DocumentBinding::DocumentMethods;
use crate::dom::bindings::codegen::Bindings::HTMLElementBinding::HTMLElementMethods;
use crate::dom::bindings::codegen::Bindings::SVGElementBinding::SVGElementMethods;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::MutNullableDom;
use crate::dom::document::Document;
use crate::dom::element::Element;
use crate::dom::eventtarget::EventTarget;
use crate::dom::globalscope::GlobalScope;
use crate::dom::html::htmlelement::HTMLElement;
use crate::dom::node::{Node, NodeDamage, NodeFlags, NodeTraits};
use crate::dom::promise::{Promise, RootedPromise, TracedPromise};
use crate::dom::svg::svgelement::SVGElement;
use crate::dom::types::{
    AnimationPlaybackEvent, AnimationTimeline, DocumentTimeline, SVGSVGElement,
};
use crate::dom::window::Window;
use crate::realms::enter_auto_realm;
use crate::runtime::job_queue::MicrotaskRunnable;

/// Later animations go over earlier ones, so each gets a larger number.
static NEXT: AtomicU64 = AtomicU64::new(1);

/// What waits for the next picture.
#[derive(Clone, Copy, Debug, JSTraceable, MallocSizeOf, PartialEq)]
enum Waiting {
    Nothing,
    Play,
    Pause,
}

/// Where the style of an element has this animation.
#[derive(Clone, Debug, MallocSizeOf, PartialEq)]
struct Place {
    #[ignore_malloc_size_of = "Stylo"]
    key: AnimationSetKey,
    progress: Option<f64>,
}

/// <https://drafts.csswg.org/web-animations-1/#animation>
#[dom_struct]
pub(crate) struct Animation {
    event_target: EventTarget,

    /// <https://drafts.csswg.org/web-animations-1/#timeline>
    timeline: MutNullableDom<AnimationTimeline>,

    /// <https://drafts.csswg.org/web-animations-1/#animation-associated-effect>
    associated_effect: MutNullableDom<AnimationEffect>,

    /// Its place among all others.
    number: u64,
    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-id>
    id: DomRefCell<DOMString>,
    /// <https://drafts.csswg.org/web-animations-1/#animation-start-time>
    start_time: Cell<Option<f64>>,
    /// <https://drafts.csswg.org/web-animations-1/#animation-hold-time>
    hold_time: Cell<Option<f64>>,
    /// <https://drafts.csswg.org/web-animations-1/#previous-current-time>
    previous_current_time: Cell<Option<f64>>,
    /// <https://drafts.csswg.org/web-animations-1/#animation-playback-rate>
    playback_rate: Cell<f64>,
    /// <https://drafts.csswg.org/web-animations-1/#pending-playback-rate>
    pending_playback_rate: Cell<Option<f64>>,
    waiting: Cell<Waiting>,
    replace_state: Cell<AnimationReplaceState>,
    /// Whether the document keeps this animation alive.
    is_kept: Cell<bool>,
    /// Whether its element left the page, and keeps it alive instead (D-103).
    is_resting: Cell<bool>,

    /// Both promises are only made when a page asks for them. `waiting` and `is_finished` say
    /// whether they are kept already.
    ready: DomRefCell<Option<TracedPromise>>,
    finished: DomRefCell<Option<TracedPromise>>,
    is_finished: Cell<bool>,
    /// Whether a microtask will look whether the animation is still finished.
    will_finish: Cell<bool>,

    /// The element whose style has this animation now, its document at that time, and where.
    shown_on: MutNullableDom<Element>,
    shown_in: MutNullableDom<Document>,
    #[no_trace]
    place: RefCell<Option<Place>>,
    /// What an animation looked like that was removed because others cover it. `commitStyles` can
    /// still ask for it.
    #[no_trace]
    #[ignore_malloc_size_of = "Stylo"]
    removed: RefCell<Option<ScriptedAnimation>>,
}

/// <https://drafts.csswg.org/web-animations-1/#finish-notification-steps>
#[derive(JSTraceable, MallocSizeOf)]
#[cfg_attr(crown, crown::unrooted_must_root_lint::must_root)]
struct FinishMicrotask(Dom<Animation>);

impl MicrotaskRunnable for FinishMicrotask {
    fn handler(&self, cx: &mut JSContext) {
        let animation = DomRoot::from_ref(&*self.0);
        let mut realm = enter_auto_realm(cx, &*animation);
        if animation.will_finish.replace(false) {
            animation.notify_finished(&mut realm);
        }
    }
}

impl Animation {
    fn new_inherited() -> Self {
        Self {
            event_target: EventTarget::new_inherited(),
            timeline: Default::default(),
            associated_effect: Default::default(),
            number: NEXT.fetch_add(1, Ordering::Relaxed),
            id: Default::default(),
            start_time: Default::default(),
            hold_time: Default::default(),
            previous_current_time: Default::default(),
            playback_rate: Cell::new(1.),
            pending_playback_rate: Default::default(),
            waiting: Cell::new(Waiting::Nothing),
            replace_state: Cell::new(AnimationReplaceState::Active),
            is_kept: Default::default(),
            is_resting: Default::default(),
            ready: Default::default(),
            finished: Default::default(),
            is_finished: Default::default(),
            will_finish: Default::default(),
            shown_on: Default::default(),
            shown_in: Default::default(),
            place: Default::default(),
            removed: Default::default(),
        }
    }

    pub(crate) fn new(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
        effect: Option<&AnimationEffect>,
        timeline: Option<&AnimationTimeline>,
    ) -> DomRoot<Self> {
        let global: &GlobalScope = window.upcast();
        let animation =
            reflect_dom_object_with_proto(cx, Box::new(Self::new_inherited()), global, proto);
        animation.timeline.set(timeline);
        animation.SetEffect(cx, effect);
        animation
    }

    fn window(&self) -> DomRoot<Window> {
        DomRoot::from_ref(self.global().as_window())
    }

    pub(crate) fn number(&self) -> u64 {
        self.number
    }

    pub(crate) fn set_id(&self, id: DOMString) {
        *self.id.borrow_mut() = id;
    }

    /// The effect, if it changes an element.
    pub(crate) fn keyframe_effect(&self) -> Option<DomRoot<KeyframeEffect>> {
        self.associated_effect
            .get()
            .and_then(DomRoot::downcast::<KeyframeEffect>)
    }

    /// The element that it changes.
    pub(crate) fn target(&self) -> Option<DomRoot<Element>> {
        self.keyframe_effect()?.target()
    }

    fn effect_end(&self) -> f64 {
        self.associated_effect
            .get()
            .map_or(0., |effect| effect.timing().end_time())
    }

    fn timeline_time(&self) -> Option<f64> {
        let timeline = self.timeline.get()?;
        timeline.downcast::<DocumentTimeline>().map(|t| t.time())
    }

    /// Where it is without `hold_time`.
    fn unheld_time(&self) -> Option<f64> {
        Some((self.timeline_time()? - self.start_time.get()?) * self.playback_rate.get())
    }

    /// <https://drafts.csswg.org/web-animations-1/#calculating-the-current-time-of-an-animation>
    pub(crate) fn current_time(&self) -> Option<f64> {
        self.hold_time.get().or_else(|| self.unheld_time())
    }

    /// <https://drafts.csswg.org/web-animations-1/#effective-playback-rate>
    fn effective_rate(&self) -> f64 {
        self.pending_playback_rate
            .get()
            .unwrap_or(self.playback_rate.get())
    }

    pub(crate) fn plays_backwards(&self) -> bool {
        self.playback_rate.get() < 0.
    }

    /// <https://drafts.csswg.org/web-animations-1/#apply-any-pending-playback-rate>
    fn apply_pending_rate(&self) {
        if let Some(rate) = self.pending_playback_rate.take() {
            self.playback_rate.set(rate);
        }
    }

    /// <https://drafts.csswg.org/web-animations-1/#play-state>
    pub(crate) fn play_state(&self) -> AnimationPlayState {
        let current = self.current_time();
        let waiting = self.waiting.get();
        if current.is_none() && self.start_time.get().is_none() && waiting == Waiting::Nothing {
            return AnimationPlayState::Idle;
        }
        if waiting == Waiting::Pause ||
            (self.start_time.get().is_none() && waiting != Waiting::Play)
        {
            return AnimationPlayState::Paused;
        }
        let rate = self.effective_rate();
        if let Some(current) = current &&
            (rate > 0. && current >= self.effect_end() || rate < 0. && current <= 0.)
        {
            return AnimationPlayState::Finished;
        }
        AnimationPlayState::Running
    }

    /// Whether the time of the animation has to be looked at with each picture: it goes on by
    /// itself, and nobody has seen it reach its end.
    pub(crate) fn needs_ticks(&self) -> bool {
        !self.is_resting.get() &&
            self.timeline.get().is_some() &&
            (self.waiting.get() != Waiting::Nothing ||
                self.start_time.get().is_some() && self.hold_time.get().is_none())
    }

    fn moment(&self) -> Option<Moment> {
        let timing = self.associated_effect.get()?.timing();
        Some(timing.at(self.current_time(), self.plays_backwards()))
    }

    /// <https://drafts.csswg.org/web-animations-1/#relevant-animations>
    fn is_relevant(&self, moment: &Moment) -> bool {
        if self.replace_state.get() == AnimationReplaceState::Removed {
            return false;
        }
        let rate = self.playback_rate.get();
        moment.progress.is_some() ||
            match moment.phase {
                Phase::Idle => false,
                Phase::Before => rate > 0.,
                Phase::Active => self.play_state() != AnimationPlayState::Finished,
                Phase::After => rate < 0.,
            }
    }

    /// Whether `getAnimations` names it.
    pub(crate) fn is_listed(&self) -> bool {
        self.moment().is_some_and(|m| self.is_relevant(&m))
    }

    // ---- What the style and the document know about it ----

    /// Tells the style of the element and the document where the animation is now. Whatever changes
    /// an animation ends with this.
    fn show(&self, cx: &mut JSContext) {
        let window = self.window();
        if self.is_resting.replace(false) {
            if let Some(element) = self.target() {
                element.forget_resting_animation(self);
            }
            window.Document().animation_manager().look_for_gone();
        }
        let moment = self.moment();
        let is_relevant = moment.as_ref().is_some_and(|m| self.is_relevant(m));
        let document = window.Document();
        let manager = document.animation_manager();
        let needs_ticks = self.needs_ticks();
        let is_kept = is_relevant || needs_ticks;
        if self.is_kept.replace(is_kept) != is_kept {
            manager.keep(self, is_kept);
        }
        if needs_ticks {
            manager.want_ticks(&window);
        }

        let effect = self.keyframe_effect().filter(|_| is_relevant);
        let element = effect.as_ref().and_then(|effect| effect.target());
        // A drawing is kept as a picture (patch 24), and each step would be a new one. So a part of
        // it only shows where the animation rests, as with CSS animations there (D-060).
        let is_in_drawing = element.as_ref().is_some_and(|element| {
            element.is::<SVGElement>() && !element.is::<SVGSVGElement>()
        });
        let new = effect.as_ref().and_then(|effect| {
            Some(Place {
                key: effect.style_key()?,
                progress: moment?
                    .progress
                    .filter(|_| !(is_in_drawing && needs_ticks)),
            })
        });
        let old = self.place.borrow().clone();
        // An element can move to another document, whose styles know nothing yet.
        let stays = element.as_ref().is_none_or(|element| {
            self.shown_in
                .get()
                .is_none_or(|document| document == element.owner_document())
        });
        if old == new && stays {
            return;
        }
        // Most often, only the number changes.
        if let (Some(old), Some(new), Some(element)) = (&old, &new, &element) &&
            old.key == new.key &&
            stays &&
            let Some(animation) = element
                .owner_document()
                .animation_manager()
                .sets()
                .sets
                .write()
                .get_mut(&new.key)
                .and_then(|set| set.scripted.get_mut(self.number))
        {
            animation.progress = new.progress;
            *self.place.borrow_mut() = Some(new.clone());
            element.upcast::<Node>().dirty(cx, NodeDamage::Style);
            return;
        }
        drop(self.take_from_style(cx));
        if let (Some(new), Some(effect), Some(element)) = (new, effect, element) {
            let animation =
                ScriptedAnimation::new(self.number, effect.scripted_keyframes(), new.progress);
            self.put_into_style(cx, &element, new, animation);
        }
    }

    /// An animation that never ends would hold its element in the memory for ever, and ask for
    /// picture after picture, also after the element left the page. So from then on the element has
    /// it, and nobody else. One that ends by itself still has to say so. Returns whether to look
    /// again with the next picture.
    pub(crate) fn rest_if_gone(&self, cx: &mut JSContext) -> bool {
        let gone = self.target().filter(|element| !element.is_connected());
        let Some(element) = gone.filter(|_| self.is_kept.get()) else {
            return false;
        };
        let ends = self.plays_backwards() || self.effect_end().is_finite();
        if self.waiting.get() != Waiting::Nothing || (self.needs_ticks() && ends) {
            return true;
        }
        drop(self.take_from_style(cx));
        self.is_kept.set(false);
        self.window()
            .Document()
            .animation_manager()
            .keep(self, false);
        self.is_resting.set(true);
        element.keep_resting_animation(self);
        false
    }

    /// The element is in a page again. The time went on meanwhile.
    pub(crate) fn wake(&self, cx: &mut JSContext) {
        self.is_resting.set(false);
        self.update_finished_state(cx, false, false);
    }

    fn put_into_style(
        &self,
        cx: &mut JSContext,
        element: &Element,
        place: Place,
        animation: ScriptedAnimation,
    ) {
        let document = element.owner_document();
        document
            .animation_manager()
            .sets()
            .sets
            .write()
            .entry(place.key.clone())
            .or_default()
            .scripted
            .insert(animation);
        *self.place.borrow_mut() = Some(place);
        self.shown_on.set(Some(element));
        self.shown_in.set(Some(&document));
        let node = element.upcast::<Node>();
        node.set_flag(NodeFlags::HAS_EVER_ANIMATED, true);
        node.dirty(cx, NodeDamage::Style);
    }

    fn take_from_style(&self, cx: &mut JSContext) -> Option<ScriptedAnimation> {
        let place = self.place.take()?;
        let element = self.shown_on.take()?;
        let document = self.shown_in.take()?;
        element.upcast::<Node>().dirty(cx, NodeDamage::Style);
        let sets = document.animation_manager().sets();
        let mut sets = sets.sets.write();
        sets.get_mut(&place.key)?.scripted.remove(self.number)
    }

    /// The keyframes, the element or the times of the effect are others now.
    pub(crate) fn effect_changed(&self, cx: &mut JSContext) {
        self.update_finished_state(cx, false, false);
    }

    /// The same, if the style has to work it out again.
    pub(crate) fn look_changed(&self, cx: &mut JSContext) {
        drop(self.take_from_style(cx));
        self.effect_changed(cx);
    }

    /// Moves the animation on with the time of the document. What was asked for since the last
    /// picture begins now.
    pub(crate) fn tick(&self, cx: &mut JSContext) {
        if let Some(ready_time) = self.timeline_time() {
            match self.waiting.replace(Waiting::Nothing) {
                Waiting::Play => self.begin_to_play(ready_time),
                Waiting::Pause => {
                    if self.start_time.get().is_some() && self.hold_time.get().is_none() {
                        self.hold_time.set(self.unheld_time());
                    }
                    self.apply_pending_rate();
                    self.start_time.set(None);
                },
                Waiting::Nothing => return self.update_finished_state(cx, false, false),
            }
            self.keep_ready_promise(cx);
        }
        self.update_finished_state(cx, false, false);
    }

    /// <https://drafts.csswg.org/web-animations-1/#playing-an-animation-section>, its last steps.
    fn begin_to_play(&self, ready_time: f64) {
        let start_for = |time: f64, rate: f64| {
            if rate == 0. {
                ready_time
            } else {
                ready_time - time / rate
            }
        };
        if let Some(hold_time) = self.hold_time.get() {
            self.apply_pending_rate();
            let rate = self.playback_rate.get();
            self.start_time.set(Some(start_for(hold_time, rate)));
            if rate != 0. {
                self.hold_time.set(None);
            }
        } else if let Some(time) = self.unheld_time() &&
            self.pending_playback_rate.get().is_some()
        {
            self.apply_pending_rate();
            let rate = self.playback_rate.get();
            if rate == 0. {
                self.hold_time.set(Some(time));
            }
            self.start_time.set(Some(start_for(time, rate)));
        }
    }

    // ---- Promises and events ----

    fn keep_ready_promise(&self, cx: &mut JSContext) {
        let promise = self.ready.borrow().as_ref().map(|promise| promise.root(cx));
        if let Some(promise) = promise {
            promise.resolve_native(cx, self);
        }
    }

    /// Breaks a promise that somebody asked for. Nobody has to listen to that.
    fn break_promise(
        &self,
        cx: &mut JSContext,
        promise: &DomRefCell<Option<TracedPromise>>,
    ) {
        let old = promise.borrow_mut().take().map(|promise| promise.root(cx));
        if let Some(old) = old {
            old.set_promise_is_handled(cx);
            old.reject_error(cx, Error::Abort(Some("The animation was canceled".into())));
        }
    }

    fn queue_event(&self, cx: &mut JSContext, name: &str, current_time: Option<f64>) {
        let window = self.window();
        let time = self.timeline_time();
        let event = AnimationPlaybackEvent::new(cx, &window, Atom::from(name), current_time, time);
        window
            .Document()
            .animation_manager()
            .queue_playback_event(&window, self, &event);
    }

    /// <https://drafts.csswg.org/web-animations-1/#finish-notification-steps>
    fn notify_finished(&self, cx: &mut JSContext) {
        if self.play_state() != AnimationPlayState::Finished {
            return;
        }
        self.is_finished.set(true);
        let promise = self
            .finished
            .borrow()
            .as_ref()
            .map(|promise| promise.root(cx));
        if let Some(promise) = promise {
            promise.resolve_native(cx, self);
        }
        self.queue_event(cx, "finish", self.current_time());
        self.window().Document().animation_manager().look_for_covered();
    }

    /// <https://drafts.csswg.org/web-animations-1/#update-an-animations-finished-state>
    fn update_finished_state(&self, cx: &mut JSContext, did_seek: bool, sync: bool) {
        let unconstrained = if did_seek {
            self.current_time()
        } else {
            self.unheld_time()
        };
        if let (Some(time), Some(_)) = (unconstrained, self.start_time.get()) &&
            self.waiting.get() == Waiting::Nothing
        {
            let rate = self.playback_rate.get();
            let end = self.effect_end();
            let previous = self.previous_current_time.get();
            if rate > 0. && time >= end {
                self.hold_time.set(Some(if did_seek {
                    time
                } else {
                    previous.map_or(end, |previous| previous.max(end))
                }));
            } else if rate < 0. && time <= 0. {
                self.hold_time.set(Some(if did_seek {
                    time
                } else {
                    previous.map_or(0., |previous| previous.min(0.))
                }));
            } else if rate != 0. {
                if did_seek &&
                    let (Some(hold), Some(now)) = (self.hold_time.get(), self.timeline_time())
                {
                    self.start_time.set(Some(now - hold / rate));
                }
                self.hold_time.set(None);
            }
        }
        self.previous_current_time.set(self.current_time());

        let is_finished = self.play_state() == AnimationPlayState::Finished;
        if is_finished && !self.is_finished.get() {
            if sync {
                self.will_finish.set(false);
                self.notify_finished(cx);
            } else if !self.will_finish.replace(true) {
                self.global()
                    .enqueue_microtask(cx, Box::new(FinishMicrotask(Dom::from_ref(self))));
            }
        } else if !is_finished && self.is_finished.replace(false) {
            // Whoever asks from now on waits for the next end.
            self.finished.borrow_mut().take();
        }
        self.show(cx);
    }

    // ---- Playback ----

    /// Something new waits for the next picture. What waited before never comes, but those who
    /// wait for it do not notice.
    fn wait_for(&self, what: Waiting) {
        if self.waiting.replace(what) == Waiting::Nothing {
            self.ready.borrow_mut().take();
        }
    }

    /// What waited for the next picture came at once.
    fn stop_waiting(&self, cx: &mut JSContext) {
        if self.waiting.replace(Waiting::Nothing) != Waiting::Nothing {
            self.keep_ready_promise(cx);
        }
    }

    /// <https://drafts.csswg.org/web-animations-1/#play-an-animation>
    pub(crate) fn play(&self, cx: &mut JSContext, auto_rewind: bool) -> ErrorResult {
        let aborted_pause = self.waiting.get() == Waiting::Pause;
        let rate = self.effective_rate();
        let end = self.effect_end();
        let current = self.current_time();
        let mut seek = None;
        if auto_rewind {
            if rate >= 0. && current.is_none_or(|time| time < 0. || time >= end) {
                seek = Some(0.);
            } else if rate < 0. && current.is_none_or(|time| time <= 0. || time > end) {
                if end.is_infinite() {
                    return Err(no_end());
                }
                seek = Some(end);
            }
        }
        if seek.is_none() && self.start_time.get().is_none() && current.is_none() {
            seek = Some(0.);
        }
        if seek.is_some() {
            self.hold_time.set(seek);
        }
        if self.hold_time.get().is_some() {
            self.start_time.set(None);
        } else if !aborted_pause && self.pending_playback_rate.get().is_none() {
            // It plays already.
            return Ok(());
        }
        self.wait_for(Waiting::Play);
        self.update_finished_state(cx, false, false);
        Ok(())
    }

    /// <https://drafts.csswg.org/web-animations-1/#silently-set-the-current-time>
    fn silently_set_current_time(&self, time: f64) {
        let rate = self.playback_rate.get();
        match self.timeline_time() {
            Some(now)
                if self.hold_time.get().is_none() &&
                    self.start_time.get().is_some() &&
                    rate != 0. =>
            {
                self.start_time.set(Some(now - time / rate));
            },
            now => {
                self.hold_time.set(Some(time));
                if now.is_none() {
                    self.start_time.set(None);
                }
            },
        }
        self.previous_current_time.set(None);
    }

    /// <https://drafts.csswg.org/web-animations-1/#setting-the-current-time-of-an-animation>
    fn seek(&self, cx: &mut JSContext, time: f64) {
        self.silently_set_current_time(time);
        if self.waiting.get() == Waiting::Pause {
            self.hold_time.set(Some(time));
            self.apply_pending_rate();
            self.start_time.set(None);
            self.stop_waiting(cx);
        }
        self.update_finished_state(cx, true, false);
    }

    // ---- Animations that others cover ----

    /// The element and the pseudo-element that it changes, if it is done and could go.
    /// <https://drafts.csswg.org/web-animations-1/#replaceable-animation>
    pub(crate) fn replaceable_effect(&self) -> Option<DomRoot<KeyframeEffect>> {
        let could_go = self.replace_state.get() == AnimationReplaceState::Active &&
            self.place.borrow().as_ref()?.progress.is_some() &&
            self.timeline.get().is_some() &&
            self.is_finished.get() &&
            self.play_state() == AnimationPlayState::Finished;
        self.keyframe_effect().filter(|_| could_go)
    }

    /// <https://drafts.csswg.org/web-animations-1/#remove-replaced-animations>
    pub(crate) fn remove_as_covered(&self, cx: &mut JSContext) {
        self.replace_state.set(AnimationReplaceState::Removed);
        self.queue_event(cx, "remove", self.current_time());
        let look = self.take_from_style(cx);
        *self.removed.borrow_mut() = look;
        self.show(cx);
    }

    /// What `commitStyles` writes: each property and its value.
    fn committed_values(&self, place: &Place, document: &Document) -> PropertyDeclarationBlock {
        let mut block = PropertyDeclarationBlock::new();
        let now = document.current_animation_timeline_value();
        let sets = document.animation_manager().sets();
        let mut sets = sets.sets.write();
        let Some(set) = sets.get_mut(&place.key) else {
            return block;
        };
        let below = set.values_below(self.number, now);
        if let Some(animation) = set.scripted.get_mut(self.number) {
            for value in animation.values(below) {
                block.push(value.uncompute(), Importance::Normal);
            }
        }
        block
    }
}

fn no_end() -> Error {
    Error::InvalidState(Some("The animation has no end".into()))
}

impl AnimationMethods<crate::DomTypeHolder> for Animation {
    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-animation>
    fn Constructor(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
        effect: Option<&AnimationEffect>,
        timeline: Option<Option<&AnimationTimeline>>,
    ) -> DomRoot<Self> {
        // Step 2. ... or, if the timeline argument is missing, passing the default document
        // timeline of the Document associated with the Window that is the current global object.
        match timeline {
            Some(timeline) => Self::new(cx, window, proto, effect, timeline),
            None => {
                let timeline = window.Document().Timeline();
                Self::new(cx, window, proto, effect, Some(timeline.upcast()))
            },
        }
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-id>
    fn Id(&self) -> DOMString {
        self.id.borrow().clone()
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-id>
    fn SetId(&self, id: DOMString) {
        self.set_id(id);
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-effect>
    fn GetEffect(&self) -> Option<DomRoot<AnimationEffect>> {
        self.associated_effect.get()
    }

    /// <https://drafts.csswg.org/web-animations-1/#setting-the-associated-effect>
    fn SetEffect(&self, cx: &mut JSContext, effect: Option<&AnimationEffect>) {
        let old = self.associated_effect.get();
        if old.as_deref() == effect {
            return;
        }
        if let Some(old) = old {
            old.set_animation(None);
        }
        if let Some(effect) = effect {
            // An effect belongs to one animation only.
            if let Some(other) = effect.animation() {
                other.SetEffect(cx, None);
            }
            effect.set_animation(Some(self));
        }
        self.associated_effect.set(effect);
        self.look_changed(cx);
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-timeline>
    fn GetTimeline(&self) -> Option<DomRoot<AnimationTimeline>> {
        self.timeline.get()
    }

    /// <https://drafts.csswg.org/web-animations-1/#setting-the-timeline>
    fn SetTimeline(&self, cx: &mut JSContext, timeline: Option<&AnimationTimeline>) {
        if self.timeline.get().as_deref() == timeline {
            return;
        }
        self.timeline.set(timeline);
        if self.start_time.get().is_some() {
            self.hold_time.set(None);
        }
        self.update_finished_state(cx, false, false);
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-starttime>
    fn GetStartTime(&self) -> Option<Finite<f64>> {
        self.start_time.get().and_then(Finite::new)
    }

    /// <https://drafts.csswg.org/web-animations-1/#setting-the-start-time-of-an-animation>
    fn SetStartTime(&self, cx: &mut JSContext, start_time: Option<Finite<f64>>) {
        if self.timeline_time().is_none() && start_time.is_some() {
            self.hold_time.set(None);
        }
        let previous = self.current_time();
        self.apply_pending_rate();
        self.start_time.set(start_time.map(|time| *time));
        if start_time.is_none() {
            self.hold_time.set(previous);
        } else if self.playback_rate.get() != 0. {
            self.hold_time.set(None);
        }
        self.stop_waiting(cx);
        self.update_finished_state(cx, true, false);
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-currenttime>
    fn GetCurrentTime(&self) -> Option<Finite<f64>> {
        self.current_time().and_then(Finite::new)
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-currenttime>
    fn SetCurrentTime(&self, cx: &mut JSContext, time: Option<Finite<f64>>) -> ErrorResult {
        match time {
            Some(time) => self.seek(cx, *time),
            None if self.current_time().is_some() => {
                return Err(Error::Type(
                    c"The time of an animation cannot be taken away".to_owned(),
                ));
            },
            None => {},
        }
        Ok(())
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-playbackrate>
    fn PlaybackRate(&self) -> Finite<f64> {
        Finite::wrap(self.playback_rate.get())
    }

    /// <https://drafts.csswg.org/web-animations-1/#set-the-playback-rate>
    fn SetPlaybackRate(&self, cx: &mut JSContext, rate: Finite<f64>) {
        self.pending_playback_rate.set(None);
        let previous = self.current_time();
        self.playback_rate.set(*rate);
        match previous {
            Some(time) => self.seek(cx, time),
            None => self.show(cx),
        }
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-playstate>
    fn PlayState(&self) -> AnimationPlayState {
        self.play_state()
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-replacestate>
    fn ReplaceState(&self) -> AnimationReplaceState {
        self.replace_state.get()
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-pending>
    fn Pending(&self) -> bool {
        self.waiting.get() != Waiting::Nothing
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-ready>
    fn Ready(&self, cx: &mut JSContext) -> RootedPromise {
        let promise = self.ready.borrow().as_ref().map(|promise| promise.root(cx));
        promise.unwrap_or_else(|| {
            let promise = Promise::new(cx, &self.global());
            *self.ready.borrow_mut() = Some(promise.to_traced());
            if self.waiting.get() == Waiting::Nothing {
                promise.resolve_native(cx, self);
            }
            promise
        })
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-finished>
    fn Finished(&self, cx: &mut JSContext) -> RootedPromise {
        let promise = self
            .finished
            .borrow()
            .as_ref()
            .map(|promise| promise.root(cx));
        promise.unwrap_or_else(|| {
            let promise = Promise::new(cx, &self.global());
            *self.finished.borrow_mut() = Some(promise.to_traced());
            if self.is_finished.get() {
                promise.resolve_native(cx, self);
            }
            promise
        })
    }

    event_handler!(finish, GetOnfinish, SetOnfinish);
    event_handler!(cancel, GetOncancel, SetOncancel);
    event_handler!(remove, GetOnremove, SetOnremove);

    /// <https://drafts.csswg.org/web-animations-1/#cancel-an-animation>
    fn Cancel(&self, cx: &mut JSContext) {
        if self.play_state() != AnimationPlayState::Idle {
            if self.waiting.replace(Waiting::Nothing) != Waiting::Nothing {
                self.apply_pending_rate();
                self.break_promise(cx, &self.ready);
            }
            self.break_promise(cx, &self.finished);
            self.is_finished.set(false);
            self.will_finish.set(false);
            self.queue_event(cx, "cancel", None);
        }
        self.hold_time.set(None);
        self.start_time.set(None);
        self.previous_current_time.set(None);
        self.show(cx);
    }

    /// <https://drafts.csswg.org/web-animations-1/#finish-an-animation>
    fn Finish(&self, cx: &mut JSContext) -> ErrorResult {
        let rate = self.effective_rate();
        if rate == 0. || rate > 0. && self.effect_end().is_infinite() {
            return Err(no_end());
        }
        self.apply_pending_rate();
        let limit = if rate > 0. { self.effect_end() } else { 0. };
        self.silently_set_current_time(limit);
        if self.start_time.get().is_none() {
            self.start_time
                .set(self.timeline_time().map(|now| now - limit / rate));
        }
        if self.start_time.get().is_some() {
            if self.waiting.get() == Waiting::Pause {
                self.hold_time.set(None);
            }
            self.stop_waiting(cx);
        }
        self.update_finished_state(cx, true, true);
        Ok(())
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-play>
    fn Play(&self, cx: &mut JSContext) -> ErrorResult {
        self.play(cx, true)
    }

    /// <https://drafts.csswg.org/web-animations-1/#pause-an-animation>
    fn Pause(&self, cx: &mut JSContext) -> ErrorResult {
        if self.waiting.get() == Waiting::Pause || self.play_state() == AnimationPlayState::Paused {
            return Ok(());
        }
        if self.current_time().is_none() {
            let time = if self.effective_rate() >= 0. {
                0.
            } else {
                self.effect_end()
            };
            if time.is_infinite() {
                return Err(no_end());
            }
            self.hold_time.set(Some(time));
        }
        self.wait_for(Waiting::Pause);
        self.update_finished_state(cx, false, false);
        Ok(())
    }

    /// <https://drafts.csswg.org/web-animations-1/#seamlessly-update-the-playback-rate>
    fn UpdatePlaybackRate(&self, cx: &mut JSContext, rate: Finite<f64>) -> ErrorResult {
        let state = self.play_state();
        self.pending_playback_rate.set(Some(*rate));
        if self.waiting.get() != Waiting::Nothing {
            return Ok(());
        }
        match state {
            AnimationPlayState::Idle | AnimationPlayState::Paused => {
                self.apply_pending_rate();
                self.show(cx);
            },
            AnimationPlayState::Finished => {
                let time = self.unheld_time();
                self.start_time
                    .set(time.zip(self.timeline_time()).map(|(time, now)| {
                        if *rate == 0. { now } else { now - time / *rate }
                    }));
                self.apply_pending_rate();
                self.update_finished_state(cx, false, false);
            },
            AnimationPlayState::Running => self.play(cx, false)?,
        }
        Ok(())
    }

    /// <https://drafts.csswg.org/web-animations-1/#reverse-an-animation>
    fn Reverse(&self, cx: &mut JSContext) -> ErrorResult {
        if self.timeline_time().is_none() {
            return Err(Error::InvalidState(Some(
                "The animation has no timeline".into(),
            )));
        }
        let original = self.pending_playback_rate.get();
        self.pending_playback_rate.set(Some(-self.effective_rate()));
        self.play(cx, true)
            .inspect_err(|_| self.pending_playback_rate.set(original))
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-persist>
    fn Persist(&self, cx: &mut JSContext) {
        self.replace_state.set(AnimationReplaceState::Persisted);
        self.removed.take();
        self.show(cx);
    }

    /// <https://drafts.csswg.org/web-animations-1/#commit-computed-styles>
    fn CommitStyles(&self, cx: &mut JSContext) -> Fallible<()> {
        let effect = self.keyframe_effect();
        let Some((effect, element)) = effect.and_then(|e| e.target().map(|target| (e, target)))
        else {
            return Err(Error::InvalidState(Some(
                "The animation changes no element".into(),
            )));
        };
        let style = match (
            effect.has_pseudo_element(),
            element.downcast::<HTMLElement>(),
            element.downcast::<SVGElement>(),
        ) {
            (false, Some(element), _) => element.Style(cx),
            (false, _, Some(element)) => element.Style(cx),
            _ => {
                return Err(Error::NoModificationAllowed(Some(
                    "The animation changes something without a style attribute".into(),
                )));
            },
        };

        // One that others cover is put back for a moment, below them.
        let was_removed = self.removed.take();
        let is_removed = was_removed.is_some();
        if let (Some(animation), Some(key)) = (was_removed, effect.style_key()) {
            let place = Place {
                key,
                progress: animation.progress,
            };
            self.put_into_style(cx, &element, place, animation);
        }
        let window = element.owner_window();
        window.layout_reflow(cx, QueryMsg::StyleQuery);
        let is_rendered = element.upcast::<Node>().is_being_rendered(None);
        let document = element.owner_document();
        let place = self.place.borrow().clone();
        let values = place.map(|place| self.committed_values(&place, &document));
        if is_removed {
            let look = self.take_from_style(cx);
            *self.removed.borrow_mut() = look;
        }
        if !is_rendered {
            return Err(Error::InvalidState(Some("The element is not shown".into())));
        }
        for declaration in values.iter().flat_map(|block| block.declarations()) {
            let mut value = String::new();
            if declaration.to_css(&mut value).is_ok() {
                let name = DOMString::from(&*declaration.id().name());
                style.SetProperty(cx, name, value.into(), DOMString::new())?;
            }
        }
        Ok(())
    }
}
