//! What the developer tools show: console messages, requests and a look into the page.
//! It is kept in memory only, and only while the user has the tools turned on. Values
//! that could be passwords, tokens or cookies are left out before anything is kept.

use std::collections::VecDeque;

use http::HeaderMap;
use serde::Deserialize;
use servo::{ConsoleLogLevel, JSValue, WebResourceRequest, WebViewId};
use url::Url;

use crate::profile::now;

const MAX_ENTRIES: usize = 500;
const MAX_TEXT: usize = 4_000;
pub const HIDDEN: &str = "[hidden]";

/// Parts of names whose values are left out. Rather one too many than one too few.
#[rustfmt::skip]
const SENSITIVE: &[&str] = &[
    "auth", "code", "cred", "csrf", "jwt", "key", "nonce", "otp", "pass", "pin", "pwd",
    "secret", "session", "sid", "sig", "state", "ticket", "token",
];

/// Headers whose values say nothing about the user's sign-ins.
#[rustfmt::skip]
const SHOWN: &[&str] = &[
    "accept", "accept-encoding", "accept-language", "cache-control", "connection", "content-length",
    "content-type", "host", "if-modified-since", "origin", "pragma", "range", "sec-fetch-dest",
    "sec-fetch-mode", "sec-fetch-site", "sec-fetch-user", "upgrade", "upgrade-insecure-requests",
    "user-agent",
];

pub struct Message {
    pub time: u64,
    pub tab: WebViewId,
    pub level: ConsoleLogLevel,
    pub text: String,
    /// Typed by the user, or the answer to it.
    pub own: bool,
}

pub struct Request {
    pub time: u64,
    pub tab: Option<WebViewId>,
    pub method: String,
    pub url: String,
    pub kind: String,
    pub headers: Vec<(String, String)>,
    pub redirect: bool,
    /// What Aegis did with it, unless it was sent as it is.
    pub note: &'static str,
}

#[derive(Default)]
pub struct Diagnostics {
    pub messages: VecDeque<Message>,
    pub requests: VecDeque<Request>,
}

fn cut(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn keep<T>(list: &mut VecDeque<T>, entry: T) {
    if list.len() == MAX_ENTRIES {
        list.pop_front();
    }
    list.push_back(entry);
}

impl Diagnostics {
    pub fn message(&mut self, tab: WebViewId, level: ConsoleLogLevel, text: &str, own: bool) {
        let message = Message {
            time: now(),
            tab,
            level,
            text: cut(text, MAX_TEXT),
            own,
        };
        keep(&mut self.messages, message);
    }

    pub fn request(&mut self, tab: Option<WebViewId>, request: &WebResourceRequest) {
        let entry = Request {
            time: now(),
            tab,
            method: request.method.to_string(),
            url: redacted_url(request.url.as_url()),
            kind: format!("{:?}", request.destination),
            headers: redacted_headers(&request.headers),
            redirect: request.is_redirect,
            note: "",
        };
        keep(&mut self.requests, entry);
    }

    /// Says what became of the newest request.
    pub fn note(&mut self, note: &'static str) {
        if let Some(request) = self.requests.back_mut() {
            request.note = note;
        }
    }
}

/// The address without passwords, and without values that could sign somebody in.
pub fn redacted_url(url: &Url) -> String {
    let mut shown = url.clone();
    let _ = shown.set_username("");
    let _ = shown.set_password(None);
    if matches!(url.scheme(), "data" | "blob") {
        return format!("{}: ({} characters)", url.scheme(), url.as_str().len());
    }
    if url.query().is_some() {
        let query: Vec<_> = url
            .query_pairs()
            .map(|(name, value)| {
                let lower = name.to_lowercase();
                let hide = value.len() > 32 || SENSITIVE.iter().any(|s| lower.contains(s));
                let value = if hide && !value.is_empty() {
                    HIDDEN.into()
                } else {
                    value
                };
                format!("{name}={value}")
            })
            .collect();
        shown.set_query(None);
        shown.set_fragment(None);
        let text = format!("{shown}?{}", query.join("&"));
        return cut(&text, MAX_TEXT);
    }
    // Some sign-ins hand over their token here.
    if url.fragment().is_some_and(|f| f.contains('=')) {
        shown.set_fragment(Some("hidden"));
    }
    cut(shown.as_str(), MAX_TEXT)
}

fn redacted_headers(headers: &HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(name, value)| {
            let value = match name.as_str() {
                "referer" => value
                    .to_str()
                    .ok()
                    .and_then(|v| Url::parse(v).ok())
                    .map_or(HIDDEN.into(), |url| redacted_url(&url)),
                known if SHOWN.contains(&known) => {
                    cut(&String::from_utf8_lossy(value.as_bytes()), 400)
                }
                _ => HIDDEN.into(),
            };
            (name.to_string(), value)
        })
        .collect()
}

/// The answer of a script, as text.
pub fn value_text(value: &JSValue) -> String {
    match value {
        JSValue::Undefined => "undefined".into(),
        JSValue::Null => "null".into(),
        JSValue::Boolean(b) => b.to_string(),
        JSValue::Number(n) => n.to_string(),
        JSValue::String(text) => format!("{text:?}"),
        JSValue::Element(_) => "[element]".into(),
        JSValue::ShadowRoot(_) => "[shadow root]".into(),
        JSValue::Frame(_) => "[frame]".into(),
        JSValue::Window(_) => "[window]".into(),
        JSValue::Array(items) => {
            let items: Vec<_> = items.iter().take(100).map(value_text).collect();
            format!("[{}]", items.join(", "))
        }
        JSValue::Object(fields) => {
            let mut fields: Vec<_> = fields
                .iter()
                .take(100)
                .map(|(name, value)| format!("{name}: {}", value_text(value)))
                .collect();
            fields.sort();
            format!("{{{}}}", fields.join(", "))
        }
    }
}

/// Asks the page about itself. The page can falsify the answer, so nothing relies on it.
pub const INSPECT: &str = r"(() => {
    const names = (kind) => {
        try {
            const store = window[kind];
            return Array.from({ length: Math.min(store.length, 200) }, (_, i) => {
                const name = String(store.key(i));
                return [name.slice(0, 200), String(store.getItem(name)).length];
            });
        } catch { return []; }
    };
    const page = performance.getEntriesByType('navigation')[0];
    const at = (name) => Math.max(0, page?.[name] || 0);
    return JSON.stringify({
        elements: document.getElementsByTagName('*').length,
        interactive: at('domInteractive'),
        ready: at('domContentLoadedEventEnd'),
        loaded: at('loadEventEnd'),
        parts: performance.getEntriesByType('resource').slice(0, 300).map((r) =>
            [String(r.name).slice(0, 2000), String(r.initiatorType), r.duration || 0, r.encodedBodySize || 0]),
        local: names('localStorage'),
        session: names('sessionStorage'),
    });
})()";

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Inspection {
    pub elements: u64,
    /// Milliseconds after the page was asked for.
    pub interactive: f64,
    pub ready: f64,
    pub loaded: f64,
    /// Address, kind, milliseconds and bytes.
    pub parts: Vec<(String, String, f64, f64)>,
    /// Name and length. The values stay in the page.
    pub local: Vec<(String, u64)>,
    pub session: Vec<(String, u64)>,
}

impl Inspection {
    pub fn read(text: &str) -> Option<Self> {
        let mut found: Self = serde_json::from_str(text).ok()?;
        found.parts.truncate(300);
        for (address, kind, ..) in &mut found.parts {
            *address = Url::parse(address).map_or(HIDDEN.into(), |url| redacted_url(&url));
            *kind = cut(kind, 40);
        }
        for list in [&mut found.local, &mut found.session] {
            list.truncate(200);
            list.iter_mut().for_each(|(name, _)| *name = cut(name, 200));
        }
        Some(found)
    }
}

/// A cookie, without its value.
pub struct CookieInfo {
    pub name: String,
    pub length: usize,
    pub domain: String,
    pub path: String,
    pub rules: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_that_signs_somebody_in_is_shown() {
        let shown = |url: &str| redacted_url(&Url::parse(url).unwrap());
        assert_eq!(shown("https://a.example/x?q=1"), "https://a.example/x?q=1");
        let long = "x".repeat(33);
        for url in [
            "https://me:SECRET@a.example/".into(),
            "https://a.example/?access_token=SECRET&q=1".into(),
            "https://a.example/?PHPSESSID=SECRET".into(),
            "https://a.example/?code=SECRET#access_token=SECRET".into(),
            "https://a.example/#id_token=SECRET".into(),
            "data:text/plain,SECRET".into(),
            format!("https://a.example/?other=SECRET{long}"),
        ] {
            assert!(!shown(&url).contains("SECRET"), "{}", shown(&url));
        }

        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("cookie", "SECRET"),
            ("authorization", "SECRET"),
            ("x-api-thing", "SECRET"),
            ("referer", "https://a.example/?token=SECRET"),
            ("accept", "text/html"),
        ] {
            headers.insert(name, value.parse().unwrap());
        }
        let text = format!("{:?}", redacted_headers(&headers));
        assert!(
            !text.contains("SECRET") && text.contains("text/html"),
            "{text}"
        );
    }

    #[test]
    fn answers_of_scripts_are_readable() {
        let list = JSValue::Array(vec![JSValue::Number(1.0), JSValue::String("a".into())]);
        assert_eq!(value_text(&list), "[1, \"a\"]");
        assert!(Inspection::read("{}").is_none());
    }
}
