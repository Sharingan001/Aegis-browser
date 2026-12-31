/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use content_security_policy::Destination;
use embedder_traits::{GenericEmbedderProxy, WebResourceRequest, WebResourceResponseMsg};
use log::error;
use net_traits::http_status::HttpStatus;
use net_traits::request::{Origin, Request, RequestMode};
use net_traits::response::{Response, ResponseBody};
use net_traits::{NetworkError, ResourceFetchTimingContainer};
use servo_url::ServoUrl;

use crate::embedder::NetToEmbedderMsg;
use crate::http_loader::{is_redirect_status, location_url_for_response};

#[derive(Clone)]
pub struct RequestInterceptor {
    embedder_proxy: GenericEmbedderProxy<NetToEmbedderMsg>,
}

impl RequestInterceptor {
    pub fn new(embedder_proxy: GenericEmbedderProxy<NetToEmbedderMsg>) -> RequestInterceptor {
        RequestInterceptor { embedder_proxy }
    }

    pub(crate) async fn intercept_request(
        &self,
        request: &mut Request,
        response: &mut Option<Response>,
        timing_info: &ResourceFetchTimingContainer,
    ) {
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let is_for_main_frame = matches!(request.destination, Destination::Document);
        let web_resource_request = WebResourceRequest {
            method: request.method.clone(),
            // Aegis: `url()` is the first address, also after a redirect.
            url: request.current_url(),
            headers: request.headers.clone(),
            destination: request.destination,
            // Aegis patch 69: which page asks, so that the browser can judge by it. Upstream says
            // what the page lets others know, and its referrer policy can hide that. `None` for a
            // page without an origin.
            referrer_url: match &request.origin {
                Origin::Origin(origin) => ServoUrl::parse(&origin.ascii_serialization()).ok(),
                Origin::Client => None,
            },
            is_for_main_frame,
            is_redirect: request.redirect_count > 0,
        };

        self.embedder_proxy
            .send(NetToEmbedderMsg::WebResourceRequested(
                request.target_webview_id,
                web_resource_request,
                sender,
            ));

        // TODO: use done_chan and run in CoreResourceThreadPool.
        let mut accumulated_body = Vec::new();
        while let Some(message) = receiver.recv().await {
            match message {
                WebResourceResponseMsg::Start(webresource_response) => {
                    let timing = timing_info.inner().clone();
                    let mut response_override =
                        Response::new(webresource_response.url.into(), timing);
                    response_override.headers = webresource_response.headers;
                    response_override.status = HttpStatus::new(
                        webresource_response.status_code,
                        webresource_response.status_message,
                    );
                    // Aegis patch 6: the browser may redirect a page. Upstream follows `Location`
                    // only in answers from the network.
                    if request.mode == RequestMode::Navigate &&
                        is_redirect_status(webresource_response.status_code)
                    {
                        response_override.location_url = location_url_for_response(
                            &response_override,
                            request.current_url().fragment(),
                        );
                    }
                    *response = Some(response_override);
                },
                WebResourceResponseMsg::SendBodyData(data) => {
                    accumulated_body.push(data);
                },
                WebResourceResponseMsg::FinishLoad => {
                    if accumulated_body.is_empty() {
                        break;
                    }
                    let Some(response) = response.as_mut() else {
                        error!("Received unexpected FinishLoad message");
                        break;
                    };
                    // Aegis patch 84: a picture of the camera has a million bytes, thirty times a
                    // second. One piece needs no copy, let alone one byte after the other.
                    let body = if accumulated_body.len() == 1 {
                        accumulated_body.pop().unwrap_or_default()
                    } else {
                        accumulated_body.concat()
                    };
                    *response.body.lock() = ResponseBody::Done(body);
                    break;
                },
                WebResourceResponseMsg::CancelLoad => {
                    *response = Some(Response::network_error(NetworkError::LoadCancelled));
                    break;
                },
                WebResourceResponseMsg::DoNotIntercept => break,
            }
        }
    }
}
