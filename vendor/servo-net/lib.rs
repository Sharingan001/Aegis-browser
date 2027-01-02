/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#![deny(unsafe_code)]

pub mod async_runtime;
pub mod connector;
pub mod cookie;
pub mod cookie_storage;
mod decoder;
mod devtools;
mod disk_cache;
mod drawing_fit;
pub mod embedder;
pub mod filemanager_thread;
mod hosts;
pub mod hsts;
mod cached_body;
pub mod http_cache;
pub mod http_loader;
pub mod image_cache;
pub mod local_directory_listing;
mod pictures;
pub mod protocols;
pub mod request_interceptor;
pub mod resource_thread;
pub mod subresource_integrity;
#[cfg(feature = "test-util")]
pub mod test_util;
mod turns;
mod websocket_loader;

/// Aegis patch 14: what became of a request, for the developer tools of the browser itself.
/// Upstream tells it only to a debugger that connects over the network, which Aegis leaves out.
pub struct Answer {
    pub tab: Option<servo_base::id::WebViewId>,
    /// All addresses on the way, the last one being the one that answered.
    pub urls: Vec<servo_url::ServoUrl>,
    pub method: http::Method,
    /// The number of the answer, or why there is none.
    pub status: Result<u16, String>,
    pub headers: http::HeaderMap,
    pub size: usize,
    pub cached: bool,
}

type Listener = Box<dyn Fn(Answer) + Send>;

/// Gets every answer. Nothing is collected while nobody listens.
pub static LISTENER: parking_lot::Mutex<Option<Listener>> = parking_lot::Mutex::new(None);

/// An implementation of the [Fetch specification](https://fetch.spec.whatwg.org/)
pub mod fetch {
    pub mod cors_cache;
    pub mod fetch_params;
    pub mod headers;
    pub mod methods;
}

/// A module for re-exports of items used in unit tests.
pub mod test {
    pub use crate::decoder::{BodyStreamError, DECODER_BUFFER_SIZE, map_decode_error};
    pub use crate::hosts::parse_hostsfile;
    pub use crate::http_loader::HttpState;
}
