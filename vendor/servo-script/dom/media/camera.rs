/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 84: the camera (D-092). This process never opens one. It asks the browser for each
//! single picture with a request that never leaves the computer, and the browser asks the user.
//! <https://w3c.github.io/mediacapture-main/>

use std::sync::Arc;

use aegis_pieces::live::{Live, Look};
use bytes::Bytes;
use http::header::{HeaderMap, HeaderName, HeaderValue};
use js::context::JSContext;
use net_traits::blob_url_store::UrlWithBlobClaim;
use net_traits::request::{
    CacheMode, CredentialsMode, Destination, InternalRequest, Referrer, RequestBuilder, RequestId,
    RequestMode,
};
use net_traits::{FetchMetadata, NetworkError, ResourceFetchTiming};
use servo_media::streams::MediaStreamType;
use servo_media::streams::capture::{Constrain, MediaTrackConstraintSet};
use servo_media::streams::registry::MediaStreamId;
use servo_url::ServoUrl;

use crate::dom::bindings::error::Error;
use crate::dom::bindings::refcounted::{Trusted, TrustedPromise};
use crate::dom::bindings::root::DomRoot;
use crate::dom::csp::Violation;
use crate::dom::globalscope::GlobalScope;
use crate::dom::media::mediastream::MediaStream;
use crate::dom::media::mediastreamtrack::MediaStreamTrack;
use crate::dom::promise::RootedPromise;
use crate::fetch::fetch::RequestWithGlobalScope;
use crate::fetch::network_listener::FetchResponseListener;

/// Both are known to `camera.rs` in Aegis. Pages cannot send a name that begins with "sec-".
const PLACE: &str = "https://camera.invalid/";
const MARK: &str = "sec-aegis-camera";

/// Asks for one picture. The first one becomes a stream for `promise`.
struct Question {
    promise: Option<TrustedPromise>,
    /// Where the pictures go, once there is one.
    track: Option<(Trusted<MediaStreamTrack>, Arc<Live>)>,
    address: ServoUrl,
    status: u16,
    body: Vec<u8>,
}

/// The size that a page wishes for. What it demands is only a wish here, too.
fn wished(value: &Option<Constrain<u32>>) -> Option<u32> {
    match value.as_ref()? {
        Constrain::Value(value) => Some(*value),
        Constrain::Range(range) => range.ideal.or(range.min).or(range.max),
    }
}

pub(crate) fn ask(global: &GlobalScope, promise: &RootedPromise, wish: &MediaTrackConstraintSet) {
    let number = |value: Option<u32>| value.map_or(String::new(), |value| value.to_string());
    let (width, height) = (number(wished(&wish.width)), number(wished(&wish.height)));
    let address = format!("{PLACE}look?{width},{height}");
    send(
        global,
        Question {
            promise: Some(TrustedPromise::new(promise)),
            track: None,
            address: ServoUrl::parse(&address).expect("made above"),
            status: 0,
            body: Vec::new(),
        },
    );
}

/// The last track was stopped by the page.
pub(crate) fn turn_off(global: &GlobalScope) {
    send(
        global,
        Question {
            promise: None,
            track: None,
            address: ServoUrl::parse(&format!("{PLACE}stop")).expect("a constant"),
            status: 0,
            body: Vec::new(),
        },
    );
}

fn send(global: &GlobalScope, question: Question) {
    let mut headers = HeaderMap::new();
    // Which page asks. What the user says counts for this one only, not for the next.
    let page = HeaderValue::from_str(&global.pipeline_id().to_string());
    headers.insert(
        HeaderName::from_static(MARK),
        page.expect("made of numbers"),
    );
    let request = RequestBuilder::new(
        global.webview_id(),
        UrlWithBlobClaim::from_url_without_having_claimed_blob(question.address.clone()),
        Referrer::NoReferrer,
    )
    .headers(headers)
    .mode(RequestMode::NoCors)
    .destination(Destination::None)
    .credentials_mode(CredentialsMode::Omit)
    .cache_mode(CacheMode::NoStore)
    // The rules of the page are about what it loads itself.
    .is_internal_request(InternalRequest::Yes)
    .with_global_scope(global);
    let source = global.task_manager().networking_task_source().into();
    global.fetch(request, question, source);
}

impl Question {
    /// There is a picture. Gives it to the page, and asks for the next one.
    fn show(mut self, cx: &mut JSContext, global: &GlobalScope, look: Look) {
        if let Some(promise) = self.promise.take() {
            let id = MediaStreamId::new();
            let live = Live::new(id.id().as_u128());
            live.show(look);
            let kind = MediaStreamType::Video;
            let track = MediaStreamTrack::new_live(cx, global, id, kind, Some(live.clone()));
            let stream: DomRoot<MediaStream> = MediaStream::new(cx, global);
            stream.add_track(&track);
            self.track = Some((Trusted::new(&*track), live));
            promise.root(cx).resolve_native(cx, &stream);
        } else if let Some((_, live)) = &self.track {
            live.show(look);
        }
        let goes_on = |live: &Live| !live.has_ended();
        if self.track.as_ref().is_some_and(|(_, live)| goes_on(live)) {
            self.body = Vec::new();
            send(global, self);
        }
    }

    /// There will be none any more.
    fn end(mut self, cx: &mut JSContext) {
        if let Some(promise) = self.promise.take() {
            let error = match self.status {
                404 => Error::NotFound(Some("There is no camera.".into())),
                503 => Error::NotReadable(Some("The camera could not be started.".into())),
                _ => Error::NotAllowed(Some("The camera was not allowed.".into())),
            };
            promise.root(cx).reject_error(cx, error);
        }
        if let Some((track, live)) = self.track.take() {
            live.end();
            track.root().ended_elsewhere(cx);
        }
    }
}

impl FetchResponseListener for Question {
    fn process_request_body(&mut self, _: &GlobalScope, _: RequestId) {}

    fn process_response(
        &mut self,
        _: &mut JSContext,
        _: &GlobalScope,
        _: RequestId,
        metadata: Result<FetchMetadata, NetworkError>,
    ) {
        let metadata = match metadata {
            Ok(FetchMetadata::Unfiltered(metadata)) => metadata,
            Ok(FetchMetadata::Filtered { unsafe_, .. }) => unsafe_,
            Err(_) => return,
        };
        self.status = metadata.status.raw_code();
    }

    fn process_response_chunk(
        &mut self,
        _: &mut JSContext,
        _: &GlobalScope,
        _: RequestId,
        chunk: Bytes,
    ) {
        self.body.extend_from_slice(&chunk);
    }

    fn process_response_eof(
        mut self,
        cx: &mut JSContext,
        global: &GlobalScope,
        _: RequestId,
        response: Result<(), NetworkError>,
        _: ResourceFetchTiming,
    ) {
        let look = Look::read(std::mem::take(&mut self.body));
        match look.filter(|_| response.is_ok() && self.status == 200) {
            Some(look) => self.show(cx, global, look),
            None => self.end(cx),
        }
    }

    fn process_csp_violations(
        &mut self,
        _: &mut JSContext,
        _: &GlobalScope,
        _: RequestId,
        _: Vec<Violation>,
    ) {
    }
}
