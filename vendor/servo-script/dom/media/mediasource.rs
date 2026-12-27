/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 19: films that a page brings in pieces, as YouTube does (D-058).
//! <https://w3c.github.io/media-source/>

use std::cell::Cell;
use std::sync::Arc;

use aegis_pieces::{CAN_DECODE, Codec, Container, Film, Placing, SECOND, Seen, Time};
use dom_struct::dom_struct;
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::cell::DomRefCell;
use script_bindings::reflector::{reflect_dom_object, reflect_dom_object_with_proto};
use servo_media::streams::registry::MediaStreamId;
use servo_url::ServoUrl;
use stylo_atoms::Atom;

use crate::dom::bindings::buffer_source::get_buffer_source_copy;
use crate::dom::bindings::codegen::Bindings::MediaSourceBinding::{
    EndOfStreamError, MediaSourceMethods, ReadyState,
};
use crate::dom::bindings::codegen::Bindings::SourceBufferBinding::{
    AppendMode, SourceBufferMethods,
};
use crate::dom::bindings::codegen::Bindings::SourceBufferListBinding::SourceBufferListMethods;
use crate::dom::bindings::codegen::UnionTypes::ArrayBufferViewOrArrayBuffer;
use crate::dom::bindings::error::{Error, ErrorResult, Fallible};
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::refcounted::Trusted;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{Dom, DomRoot, MutNullableDom};
use crate::dom::bindings::str::DOMString;
use crate::dom::eventtarget::EventTarget;
use crate::dom::html::htmlmediaelement::HTMLMediaElement;
use crate::dom::timeranges::{TimeRanges, TimeRangesContainer};
use crate::dom::window::Window;

/// Pages have one buffer for the picture and one for the sound, and some a few more.
const MOST_BUFFERS: usize = 16;

fn seconds(time: Time) -> f64 {
    time as f64 / SECOND as f64
}

/// Endless becomes the last time there is.
fn time(seconds: f64) -> Time {
    (seconds * SECOND as f64).round() as Time
}

fn state(why: &str) -> Error {
    Error::InvalidState(Some(why.into()))
}

fn wrong(why: &'static std::ffi::CStr) -> Error {
    Error::Type(why.to_owned())
}

/// What a page may bring: a kind of film that Aegis reads and Windows decodes.
fn supported(kind: &str) -> Option<Container> {
    let (container, codecs) = aegis_pieces::understands(kind)?;
    let can = CAN_DECODE.get()?;
    let large = aegis_pieces::is_large(kind);
    codecs
        .into_iter()
        .all(|codec: Codec| can(codec, large))
        .then_some(container)
}

fn queue_event(target: &EventTarget, name: &'static str) {
    target
        .global()
        .task_manager()
        .media_element_task_source()
        .queue_simple_event(target, Atom::from(name));
}

/// <https://w3c.github.io/media-source/#mediasource>
#[dom_struct]
pub(crate) struct MediaSource {
    eventtarget: EventTarget,
    #[ignore_malloc_size_of = "aegis-pieces"]
    #[no_trace]
    film: Arc<Film>,
    /// The player finds the film by it. It is also in the address of this object.
    #[no_trace]
    id: MediaStreamId,
    ready_state: Cell<ReadyState>,
    duration: Cell<f64>,
    live: Cell<Option<(f64, f64)>>,
    buffers: Dom<SourceBufferList>,
    active: Dom<SourceBufferList>,
    element: MutNullableDom<HTMLMediaElement>,
}

impl MediaSource {
    fn new_with_proto(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
    ) -> DomRoot<Self> {
        let id = MediaStreamId::new();
        let buffers = SourceBufferList::new(cx, window);
        let active = SourceBufferList::new(cx, window);
        let source = Self {
            eventtarget: EventTarget::new_inherited(),
            film: Film::new(id.id().as_u128()),
            id,
            ready_state: Cell::new(ReadyState::Closed),
            duration: Cell::new(f64::NAN),
            live: Cell::new(None),
            buffers: Dom::from_ref(&buffers),
            active: Dom::from_ref(&active),
            element: Default::default(),
        };
        reflect_dom_object_with_proto(cx, Box::new(source), window, proto)
    }

    pub(crate) fn id(&self) -> MediaStreamId {
        self.id
    }

    pub(crate) fn is_at(&self, url: &ServoUrl) -> bool {
        url.scheme() == "blob" && url.path().ends_with(&format!("/{}", self.id.id()))
    }

    /// <https://w3c.github.io/media-source/#mediasource-attach>
    /// False if another element has it already.
    pub(crate) fn attach(&self, element: &HTMLMediaElement) -> bool {
        if self.ready_state.get() != ReadyState::Closed {
            return false;
        }
        self.element.set(Some(element));
        self.film.set_ended(false);
        self.ready_state.set(ReadyState::Open);
        queue_event(self.upcast(), "sourceopen");
        true
    }

    /// <https://w3c.github.io/media-source/#mediasource-detach>
    pub(crate) fn detach(&self) {
        self.element.set(None);
        self.ready_state.set(ReadyState::Closed);
        self.duration.set(f64::NAN);
        self.live.set(None);
        self.active.take_all();
        for buffer in self.buffers.take_all() {
            buffer.leave(self);
        }
        queue_event(self.upcast(), "sourceclose");
    }

    /// What can be played now, in seconds.
    pub(crate) fn buffered(&self) -> TimeRangesContainer {
        ranges(self.film.playable())
    }

    pub(crate) fn can_play(&self, at: f64) -> bool {
        self.film.playable().iter().any(|part| part.contains(&time(at)))
    }

    /// Where the user may jump to.
    /// <https://w3c.github.io/media-source/#htmlmediaelement-extensions-seekable>
    pub(crate) fn seekable(&self) -> TimeRangesContainer {
        let mut seekable = TimeRangesContainer::default();
        let duration = self.duration.get();
        if duration.is_nan() {
            return seekable;
        }
        let end = self
            .film
            .playable()
            .last()
            .map_or(0.0, |last| seconds(last.end));
        let (start, end) = match (duration.is_infinite(), self.live.get()) {
            (false, _) => (0.0, duration),
            (true, Some((start, until))) => (start, end.max(until)),
            (true, None) => (0.0, end),
        };
        if end > start {
            let _ = seekable.add(start, end);
        }
        seekable
    }

    pub(crate) fn seen(&self) -> Seen {
        self.film.seen()
    }

    pub(crate) fn length(&self) -> f64 {
        self.duration.get()
    }

    /// <https://w3c.github.io/media-source/#duration-change-algorithm>
    fn change_duration(&self, duration: f64) {
        if self.duration.get() == duration {
            return;
        }
        self.duration.set(duration);
        if let Some(element) = self.element.get() {
            element.duration_of_pieces_changed(duration);
        }
    }

    /// New pieces after the end open the film again.
    fn open_again(&self) {
        if self.ready_state.get() == ReadyState::Ended {
            self.ready_state.set(ReadyState::Open);
            self.film.set_ended(false);
            queue_event(self.upcast(), "sourceopen");
        }
    }

    /// <https://w3c.github.io/media-source/#end-of-stream-algorithm>
    fn end(&self, cx: &mut JSContext, error: Option<EndOfStreamError>) {
        self.ready_state.set(ReadyState::Ended);
        queue_event(self.upcast(), "sourceended");
        match error {
            None => {
                self.film.set_ended(true);
                self.change_duration(seconds(self.film.end()));
            },
            Some(error) => {
                if let Some(element) = self.element.get() {
                    element.pieces_failed(cx, error == EndOfStreamError::Network);
                }
            },
        }
    }

    fn is_busy(&self) -> bool {
        let buffers = self.buffers.buffers.borrow();
        buffers.iter().any(|buffer| buffer.updating.get())
    }

    fn check_open(&self) -> ErrorResult {
        if self.ready_state.get() != ReadyState::Open {
            return Err(state("the MediaSource is not open"));
        }
        if self.is_busy() {
            return Err(state("a SourceBuffer is still working"));
        }
        Ok(())
    }
}

impl MediaSourceMethods<crate::DomTypeHolder> for MediaSource {
    /// <https://w3c.github.io/media-source/#dom-mediasource-constructor>
    fn Constructor(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
    ) -> DomRoot<Self> {
        Self::new_with_proto(cx, window, proto)
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-sourcebuffers>
    fn SourceBuffers(&self) -> DomRoot<SourceBufferList> {
        DomRoot::from_ref(&self.buffers)
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-activesourcebuffers>
    fn ActiveSourceBuffers(&self) -> DomRoot<SourceBufferList> {
        DomRoot::from_ref(&self.active)
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-readystate>
    fn ReadyState(&self) -> ReadyState {
        self.ready_state.get()
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-duration>
    fn Duration(&self) -> f64 {
        self.duration.get()
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-duration>
    fn SetDuration(&self, duration: f64) -> ErrorResult {
        if duration.is_nan() || duration < 0.0 {
            return Err(wrong(c"a duration cannot be negative"));
        }
        self.check_open()?;
        // Pieces that are there already are only cut by `remove`.
        self.change_duration(duration.max(seconds(self.film.end())));
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-addsourcebuffer>
    fn AddSourceBuffer(
        &self,
        cx: &mut JSContext,
        kind: DOMString,
    ) -> Fallible<DomRoot<SourceBuffer>> {
        if kind.is_empty() {
            return Err(wrong(c"the type is empty"));
        }
        let Some(container) = supported(&kind.str()) else {
            return Err(Error::NotSupported(Some(
                "this type cannot be played".into(),
            )));
        };
        if self.ready_state.get() != ReadyState::Open {
            return Err(state("the MediaSource is not open"));
        }
        if self.buffers.buffers.borrow().len() >= MOST_BUFFERS {
            return Err(Error::QuotaExceeded {
                quota: None,
                requested: None,
            });
        }
        let buffer = SourceBuffer::new(cx, self.global().as_window(), self, container);
        self.buffers.add(&buffer);
        Ok(buffer)
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-removesourcebuffer>
    fn RemoveSourceBuffer(&self, buffer: &SourceBuffer) -> ErrorResult {
        if !self.buffers.remove(buffer) {
            return Err(Error::NotFound(None));
        }
        self.active.remove(buffer);
        buffer.leave(self);
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-endofstream>
    fn EndOfStream(&self, cx: &mut JSContext, error: Option<EndOfStreamError>) -> ErrorResult {
        self.check_open()?;
        self.end(cx, error);
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-setliveseekablerange>
    fn SetLiveSeekableRange(&self, start: Finite<f64>, end: Finite<f64>) -> ErrorResult {
        if self.ready_state.get() != ReadyState::Open {
            return Err(state("the MediaSource is not open"));
        }
        if *start < 0.0 || *start > *end {
            return Err(wrong(c"this is not a range"));
        }
        self.live.set(Some((*start, *end)));
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-clearliveseekablerange>
    fn ClearLiveSeekableRange(&self) -> ErrorResult {
        if self.ready_state.get() != ReadyState::Open {
            return Err(state("the MediaSource is not open"));
        }
        self.live.set(None);
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-istypesupported>
    fn IsTypeSupported(_: &Window, kind: DOMString) -> bool {
        supported(&kind.str()).is_some()
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-canconstructindedicatedworker>
    fn CanConstructInDedicatedWorker(_: &Window) -> bool {
        false
    }

    event_handler!(sourceopen, GetOnsourceopen, SetOnsourceopen);
    event_handler!(sourceended, GetOnsourceended, SetOnsourceended);
    event_handler!(sourceclose, GetOnsourceclose, SetOnsourceclose);
}

fn ranges(parts: Vec<std::ops::Range<Time>>) -> TimeRangesContainer {
    let mut ranges = TimeRangesContainer::default();
    for part in parts {
        let _ = ranges.add(seconds(part.start).max(0.0), seconds(part.end).max(0.0));
    }
    ranges
}

/// <https://w3c.github.io/media-source/#sourcebufferlist>
#[dom_struct]
pub(crate) struct SourceBufferList {
    eventtarget: EventTarget,
    buffers: DomRefCell<Vec<Dom<SourceBuffer>>>,
}

impl SourceBufferList {
    fn new(cx: &mut JSContext, window: &Window) -> DomRoot<Self> {
        let list = Self {
            eventtarget: EventTarget::new_inherited(),
            buffers: Default::default(),
        };
        reflect_dom_object(cx, Box::new(list), window)
    }

    fn add(&self, buffer: &SourceBuffer) {
        self.buffers.borrow_mut().push(Dom::from_ref(buffer));
        queue_event(self.upcast(), "addsourcebuffer");
    }

    fn remove(&self, buffer: &SourceBuffer) -> bool {
        let mut buffers = self.buffers.borrow_mut();
        let Some(n) = buffers.iter().position(|other| &**other == buffer) else {
            return false;
        };
        buffers.remove(n);
        queue_event(self.upcast(), "removesourcebuffer");
        true
    }

    fn take_all(&self) -> Vec<DomRoot<SourceBuffer>> {
        let mut buffers = self.buffers.borrow_mut();
        let all: Vec<_> = buffers.iter().map(|b| DomRoot::from_ref(&**b)).collect();
        buffers.clear();
        if !all.is_empty() {
            queue_event(self.upcast(), "removesourcebuffer");
        }
        all
    }
}

impl SourceBufferListMethods<crate::DomTypeHolder> for SourceBufferList {
    /// <https://w3c.github.io/media-source/#dom-sourcebufferlist-length>
    fn Length(&self) -> u32 {
        self.buffers.borrow().len() as u32
    }

    /// <https://w3c.github.io/media-source/#dfn-sourcebufferlist-getter>
    fn IndexedGetter(&self, index: u32) -> Option<DomRoot<SourceBuffer>> {
        let buffers = self.buffers.borrow();
        buffers.get(index as usize).map(|b| DomRoot::from_ref(&**b))
    }

    event_handler!(addsourcebuffer, GetOnaddsourcebuffer, SetOnaddsourcebuffer);
    event_handler!(
        removesourcebuffer,
        GetOnremovesourcebuffer,
        SetOnremovesourcebuffer
    );
}

/// <https://w3c.github.io/media-source/#sourcebuffer>
#[dom_struct]
pub(crate) struct SourceBuffer {
    eventtarget: EventTarget,
    /// Nothing after it was removed. All methods refuse then.
    source: MutNullableDom<MediaSource>,
    #[ignore_malloc_size_of = "aegis-pieces"]
    #[no_trace]
    film: Arc<Film>,
    number: usize,
    updating: Cell<bool>,
    /// Counts the work, so that work that was stopped does nothing any more.
    work: Cell<u32>,
    #[ignore_malloc_size_of = "aegis-pieces"]
    #[no_trace]
    placing: DomRefCell<Placing>,
}

impl SourceBuffer {
    fn new(
        cx: &mut JSContext,
        window: &Window,
        source: &MediaSource,
        container: Container,
    ) -> DomRoot<Self> {
        let buffer = Self {
            eventtarget: EventTarget::new_inherited(),
            source: MutNullableDom::new(Some(source)),
            film: source.film.clone(),
            number: source.film.add_buffer(container),
            updating: Cell::new(false),
            work: Cell::new(0),
            placing: DomRefCell::new(Placing {
                offset: 0,
                window: 0..Time::MAX,
                in_a_row: false,
            }),
        };
        reflect_dom_object(cx, Box::new(buffer), window)
    }

    /// The film goes on without this buffer.
    fn leave(&self, source: &MediaSource) {
        self.stop();
        self.source.set(None);
        source.film.remove_buffer(self.number);
    }

    /// <https://w3c.github.io/media-source/#sourcebuffer-abort>
    fn stop(&self) {
        if self.updating.replace(false) {
            self.work.set(self.work.get() + 1);
            queue_event(self.upcast(), "abort");
            queue_event(self.upcast(), "updateend");
        }
    }

    /// What every method checks first.
    fn ready(&self) -> Fallible<DomRoot<MediaSource>> {
        let source = self
            .source
            .get()
            .ok_or_else(|| state("this SourceBuffer was removed"))?;
        if self.updating.get() {
            return Err(state("this SourceBuffer is still working"));
        }
        Ok(source)
    }

    /// Does the work in a task of its own, with the events around it.
    fn update(&self, work: impl FnOnce(&Self) -> Result<(), &'static str> + Send + 'static) {
        self.updating.set(true);
        self.work.set(self.work.get() + 1);
        queue_event(self.upcast(), "updatestart");
        let (this, number) = (Trusted::new(self), self.work.get());
        self.global()
            .task_manager()
            .media_element_task_source()
            .queue(task!(update_source_buffer: move |cx| {
                let this = this.root();
                if number != this.work.get() || !this.updating.get() {
                    return;
                }
                let result = work(&this);
                this.updating.set(false);
                let events = this.upcast::<EventTarget>();
                let name = if result.is_ok() { "update" } else { "error" };
                events.fire_event(cx, Atom::from(name));
                events.fire_event(cx, Atom::from("updateend"));
                if let Err(why) = result {
                    error!("A piece of a film was refused: {why}");
                    let source = this.source.get();
                    if let Some(source) = source
                        && source.ready_state.get() == ReadyState::Open
                    {
                        source.end(cx, Some(EndOfStreamError::Decode));
                    }
                }
            }));
    }

    /// <https://w3c.github.io/media-source/#sourcebuffer-segment-parser-loop>
    fn take(&self, data: &[u8]) -> Result<(), &'static str> {
        let Some(source) = self.source.get() else {
            return Ok(());
        };
        let placing = &mut *self.placing.borrow_mut();
        let result = self.film.add(self.number, data, placing);
        if result.is_err() {
            self.film.reset(self.number);
        }
        if let Some((_, length)) = result?.start {
            if source.duration.get().is_nan() {
                source.change_duration(length.map_or(f64::INFINITY, seconds));
            }
            let active = &source.active;
            if !active.buffers.borrow().iter().any(|b| &**b == self) {
                active.add(self);
            }
        }
        let end = seconds(self.film.end());
        if end > source.duration.get() {
            source.change_duration(end);
        }
        Ok(())
    }
}

impl SourceBufferMethods<crate::DomTypeHolder> for SourceBuffer {
    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-mode>
    fn Mode(&self) -> AppendMode {
        if self.placing.borrow().in_a_row {
            AppendMode::Sequence
        } else {
            AppendMode::Segments
        }
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-mode>
    fn SetMode(&self, mode: AppendMode) -> ErrorResult {
        self.ready()?.open_again();
        self.placing.borrow_mut().in_a_row = mode == AppendMode::Sequence;
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-updating>
    fn Updating(&self) -> bool {
        self.updating.get()
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-buffered>
    fn GetBuffered(&self, cx: &mut JSContext) -> Fallible<DomRoot<TimeRanges>> {
        if self.source.get().is_none() {
            return Err(state("this SourceBuffer was removed"));
        }
        let parts = ranges(self.film.buffered(self.number));
        Ok(TimeRanges::new(cx, self.global().as_window(), parts))
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-timestampoffset>
    fn TimestampOffset(&self) -> Finite<f64> {
        Finite::wrap(seconds(self.placing.borrow().offset))
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-timestampoffset>
    fn SetTimestampOffset(&self, offset: Finite<f64>) -> ErrorResult {
        self.ready()?.open_again();
        self.placing.borrow_mut().offset = time(*offset);
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-appendwindowstart>
    fn AppendWindowStart(&self) -> Finite<f64> {
        Finite::wrap(seconds(self.placing.borrow().window.start))
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-appendwindowstart>
    fn SetAppendWindowStart(&self, start: Finite<f64>) -> ErrorResult {
        self.ready()?;
        let window = &mut self.placing.borrow_mut().window;
        if *start < 0.0 || time(*start) >= window.end {
            return Err(wrong(c"the start is not before the end"));
        }
        window.start = time(*start);
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-appendwindowend>
    fn AppendWindowEnd(&self) -> f64 {
        match self.placing.borrow().window.end {
            Time::MAX => f64::INFINITY,
            end => seconds(end),
        }
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-appendwindowend>
    fn SetAppendWindowEnd(&self, end: f64) -> ErrorResult {
        self.ready()?;
        let window = &mut self.placing.borrow_mut().window;
        if end.is_nan() || time(end) <= window.start {
            return Err(wrong(c"the end is not after the start"));
        }
        window.end = time(end);
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-appendbuffer>
    fn AppendBuffer(&self, data: ArrayBufferViewOrArrayBuffer) -> ErrorResult {
        let source = self.ready()?;
        let element = source.element.get();
        if element.as_ref().is_some_and(|e| e.in_error_state()) {
            return Err(state("the video has failed"));
        }
        source.open_again();
        let data = get_buffer_source_copy((&data).into());
        let now = element.map_or(0.0, |element| element.position());
        if !self.film.make_room(self.number, data.len(), time(now)) {
            return Err(Error::QuotaExceeded {
                quota: None,
                requested: None,
            });
        }
        self.update(move |this| this.take(&data));
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-abort>
    fn Abort(&self) -> ErrorResult {
        let source = self
            .source
            .get()
            .ok_or_else(|| state("this SourceBuffer was removed"))?;
        if source.ready_state.get() != ReadyState::Open {
            return Err(state("the MediaSource is not open"));
        }
        self.stop();
        self.film.reset(self.number);
        self.placing.borrow_mut().window = 0..Time::MAX;
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-changetype>
    fn ChangeType(&self, kind: DOMString) -> ErrorResult {
        if kind.is_empty() {
            return Err(wrong(c"the type is empty"));
        }
        let source = self.ready()?;
        let Some(container) = supported(&kind.str()) else {
            return Err(Error::NotSupported(Some(
                "this type cannot be played".into(),
            )));
        };
        source.open_again();
        self.film.change_container(self.number, container);
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-remove>
    fn Remove(&self, start: Finite<f64>, end: f64) -> ErrorResult {
        let source = self.ready()?;
        let duration = source.duration.get();
        // This also refuses if there is no duration yet.
        if !(0.0..=duration).contains(&*start) || end.is_nan() || end <= *start {
            return Err(wrong(c"this is not a part of the film"));
        }
        source.open_again();
        let part = time(*start)..time(end);
        self.update(move |this| {
            this.film.remove(this.number, part);
            Ok(())
        });
        Ok(())
    }

    event_handler!(updatestart, GetOnupdatestart, SetOnupdatestart);
    event_handler!(update, GetOnupdate, SetOnupdate);
    event_handler!(updateend, GetOnupdateend, SetOnupdateend);
    event_handler!(error, GetOnerror, SetOnerror);
    event_handler!(abort, GetOnabort, SetOnabort);
}
