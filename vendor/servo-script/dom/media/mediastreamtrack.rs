/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::Cell;
use std::sync::Arc;

use aegis_pieces::live::Live;
use dom_struct::dom_struct;
use js::context::JSContext;
use js::realm::CurrentRealm;
use script_bindings::reflector::reflect_dom_object;
use servo_media::streams::MediaStreamType;
use servo_media::streams::registry::MediaStreamId;
use stylo_atoms::Atom;

use crate::dom::bindings::codegen::Bindings::MediaDevicesBinding::{
    MediaTrackConstraints, ULongRange,
};
use crate::dom::bindings::codegen::Bindings::MediaStreamTrackBinding::{
    MediaStreamTrackMethods, MediaStreamTrackState, MediaTrackCapabilities, MediaTrackSettings,
};
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::DomRoot;
use crate::dom::bindings::str::DOMString;
use crate::dom::eventtarget::EventTarget;
use crate::dom::globalscope::GlobalScope;
use crate::dom::media::camera;
use crate::dom::promise::{Promise, RootedPromise};

#[dom_struct]
pub(crate) struct MediaStreamTrack {
    eventtarget: EventTarget,
    #[no_trace]
    id: MediaStreamId,
    #[no_trace]
    ty: MediaStreamType,
    /// Aegis patch 84: the camera that this one shows, if it does.
    #[no_trace]
    #[ignore_malloc_size_of = "belongs to the player, too"]
    live: Option<Arc<Live>>,
    /// The page wants no more of it.
    stopped: Cell<bool>,
    enabled: Cell<bool>,
}

impl MediaStreamTrack {
    fn new_inherited(
        id: MediaStreamId,
        ty: MediaStreamType,
        live: Option<Arc<Live>>,
    ) -> MediaStreamTrack {
        MediaStreamTrack {
            eventtarget: EventTarget::new_inherited(),
            id,
            ty,
            live,
            stopped: Cell::new(false),
            enabled: Cell::new(true),
        }
    }

    pub(crate) fn new(
        cx: &mut js::context::JSContext,
        global: &GlobalScope,
        id: MediaStreamId,
        ty: MediaStreamType,
    ) -> DomRoot<MediaStreamTrack> {
        Self::new_live(cx, global, id, ty, None)
    }

    pub(crate) fn new_live(
        cx: &mut js::context::JSContext,
        global: &GlobalScope,
        id: MediaStreamId,
        ty: MediaStreamType,
        live: Option<Arc<Live>>,
    ) -> DomRoot<MediaStreamTrack> {
        let track = MediaStreamTrack::new_inherited(id, ty, live);
        reflect_dom_object(cx, Box::new(track), global)
    }

    pub(crate) fn id(&self) -> MediaStreamId {
        self.id
    }

    pub(crate) fn ty(&self) -> MediaStreamType {
        self.ty
    }

    /// Whether anything can still come.
    pub(crate) fn is_live(&self) -> bool {
        !self.stopped.get() && self.live.as_ref().is_none_or(|live| !live.has_ended())
    }

    /// The camera was ended by somebody else than the page.
    pub(crate) fn ended_elsewhere(&self, cx: &mut JSContext) {
        if !self.stopped.replace(true) {
            self.upcast::<EventTarget>()
                .fire_event(cx, Atom::from("ended"));
        }
    }
}

impl MediaStreamTrackMethods<crate::DomTypeHolder> for MediaStreamTrack {
    /// <https://w3c.github.io/mediacapture-main/#dom-mediastreamtrack-kind>
    fn Kind(&self) -> DOMString {
        match self.ty {
            MediaStreamType::Video => DOMString::from_static("video"),
            MediaStreamType::Audio => DOMString::from_static("audio"),
        }
    }

    /// <https://w3c.github.io/mediacapture-main/#dom-mediastreamtrack-id>
    fn Id(&self) -> DOMString {
        self.id.id().to_string().into()
    }

    /// The same on every computer: the real name would tell one from another.
    /// <https://w3c.github.io/mediacapture-main/#dom-mediastreamtrack-label>
    fn Label(&self) -> DOMString {
        match self.live {
            Some(_) => DOMString::from_static("Camera"),
            None => DOMString::new(),
        }
    }

    /// <https://w3c.github.io/mediacapture-main/#dom-mediastreamtrack-enabled>
    fn Enabled(&self) -> bool {
        self.enabled.get()
    }

    /// shortcut: clones of a track share it, because they share one player.
    /// <https://w3c.github.io/mediacapture-main/#dom-mediastreamtrack-enabled>
    fn SetEnabled(&self, enabled: bool) {
        self.enabled.set(enabled);
        if let Some(live) = &self.live {
            live.set_dark(!enabled);
        }
    }

    /// <https://w3c.github.io/mediacapture-main/#dom-mediastreamtrack-muted>
    fn Muted(&self) -> bool {
        false
    }

    /// <https://w3c.github.io/mediacapture-main/#dom-mediastreamtrack-readystate>
    fn ReadyState(&self) -> MediaStreamTrackState {
        if self.is_live() {
            MediaStreamTrackState::Live
        } else {
            MediaStreamTrackState::Ended
        }
    }

    // <https://w3c.github.io/mediacapture-main/#dom-mediastreamtrack-onended>
    event_handler!(ended, GetOnended, SetOnended);

    /// <https://w3c.github.io/mediacapture-main/#dom-mediastreamtrack-clone>
    fn Clone(&self, cx: &mut js::context::JSContext) -> DomRoot<MediaStreamTrack> {
        let live = self.live.clone().filter(|_| self.is_live());
        if let Some(live) = &live {
            live.add_track();
        }
        let ended = !self.is_live();
        let clone = MediaStreamTrack::new_live(cx, &self.global(), self.id, self.ty, live);
        clone.stopped.set(ended);
        clone.enabled.set(self.enabled.get());
        clone
    }

    /// <https://w3c.github.io/mediacapture-main/#dom-mediastreamtrack-stop>
    fn Stop(&self, _: &mut JSContext) {
        if self.stopped.replace(true) {
            return;
        }
        if let Some(live) = &self.live &&
            live.drop_track()
        {
            live.end();
            camera::turn_off(&self.global());
        }
    }

    /// <https://w3c.github.io/mediacapture-main/#dom-mediastreamtrack-getcapabilities>
    fn GetCapabilities(&self) -> MediaTrackCapabilities {
        let range = |largest| {
            let mut range = ULongRange::empty();
            (range.min, range.max) = (Some(1), Some(largest));
            range
        };
        let mut can = MediaTrackCapabilities::empty();
        if self.live.is_some() {
            can.width = Some(range(1920));
            can.height = Some(range(1080));
        }
        can
    }

    /// <https://w3c.github.io/mediacapture-main/#dom-mediastreamtrack-getsettings>
    fn GetSettings(&self) -> MediaTrackSettings {
        let mut settings = MediaTrackSettings::empty();
        if let Some((width, height)) = self.live.as_ref().and_then(|live| live.size()) {
            (settings.width, settings.height) = (Some(width), Some(height));
        }
        settings
    }

    /// Nothing can be changed later. A wish that is not met is no error, only a requirement is, and
    /// pages ask what they got.
    /// <https://w3c.github.io/mediacapture-main/#dom-mediastreamtrack-applyconstraints>
    fn ApplyConstraints(&self, cx: &mut CurrentRealm, _: &MediaTrackConstraints) -> RootedPromise {
        let promise = Promise::new_in_realm(cx);
        promise.resolve_native(cx, &());
        promise
    }
}
