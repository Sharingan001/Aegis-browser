//! What the developer tools show: console messages, requests and a look into the page.
//! It is kept in memory only, and only while the user has the tools turned on. Values
//! that could be passwords, tokens or cookies are left out before anything is kept.

use std::collections::VecDeque;
use std::time::Instant;

use http::HeaderMap;
use serde::Deserialize;
use servo::{ConsoleLogLevel, JSValue, WebResourceRequest, WebViewId};
use url::Url;

use crate::address::without_password;
use crate::system::now;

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
    // Of answers
    "access-control-allow-origin", "age", "content-encoding", "date", "expires", "last-modified",
    "server", "strict-transport-security", "vary", "x-content-type-options", "x-frame-options",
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
    pub started: Instant,
    pub answer: Option<Answer>,
}

/// In the place of a status, for an address that led to another one.
pub const MOVED: &str = "Sent on to another address";

/// What came back for a request.
pub struct Answer {
    /// Such as 200, or why nothing came.
    pub status: Result<u16, String>,
    pub headers: Vec<(String, String)>,
    pub bytes: usize,
    pub cached: bool,
    pub millis: u64,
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
        // The engine makes a picture of its own from each icon in a page (patch 24). Hundreds of them
        // would push out the requests of the page.
        let url = request.url.as_url();
        if url.path().starts_with("image/svg+xml;base64,") && url.fragment().is_some() {
            return;
        }
        let entry = Request {
            time: now(),
            tab,
            method: request.method.to_string(),
            url: redacted_url(request.url.as_url()),
            kind: format!("{:?}", request.destination),
            headers: redacted_headers(&request.headers),
            redirect: request.is_redirect,
            note: "",
            started: Instant::now(),
            answer: None,
        };
        keep(&mut self.requests, entry);
    }

    /// Adds an answer to the request that it belongs to, the newest that still waits.
    pub fn answer(&mut self, came: net::Answer) {
        for (index, url) in came.urls.iter().enumerate() {
            let shown = redacted_url(url.as_url());
            let method = came.method.as_str();
            let waits = |r: &&mut Request| {
                r.answer.is_none() && r.tab == came.tab && r.url == shown && r.method == method
            };
            let Some(request) = self.requests.iter_mut().rev().find(waits) else {
                continue;
            };
            let last = index + 1 == came.urls.len();
            let status = match &came.status {
                Ok(status) if last => Ok(*status),
                Ok(_) => Err(MOVED.into()),
                Err(why) => Err(cut(why, 200)),
            };
            request.answer = Some(Answer {
                status,
                headers: if last {
                    redacted_headers(&came.headers)
                } else {
                    Vec::new()
                },
                bytes: if last { came.size } else { 0 },
                cached: came.cached,
                millis: request.started.elapsed().as_millis() as u64,
            });
        }
    }

    /// Says what became of the newest request.
    pub fn note(&mut self, note: &'static str) {
        if let Some(request) = self.requests.back_mut() {
            request.note = note;
        }
    }

    /// The same for the newest request for this address.
    pub fn note_on(&mut self, url: &Url, note: &'static str) {
        let shown = redacted_url(url);
        if let Some(request) = self.requests.iter_mut().rev().find(|r| r.url == shown) {
            request.note = note;
        }
    }
}

/// The address without passwords, and without values that could sign somebody in.
pub fn redacted_url(url: &Url) -> String {
    let mut shown = without_password(url.clone());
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
                "referer" | "location" => value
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

/// Answers "nothing" if a page can load again without losing anything: no text that was typed, no
/// box that was ticked, no film or sound that runs, and no wish of its own to be asked first. What
/// lies in frames of other sites cannot be seen, so a page stays while the keyboard is in one.
pub const LOSES: &str = r#"(() => {
    const some = (what, test) => [...document.querySelectorAll(what)].some(test);
    const still = /^(hidden|submit|button|reset|image|file|checkbox|radio)$/;
    return some('video, audio', m => !m.paused && !m.ended)
        || some('textarea', f => f.value !== f.defaultValue)
        || some('input', f => still.test(f.type)
            ? f.checked !== f.defaultChecked || (f.type === 'file' && f.files.length > 0)
            : f.value !== f.defaultValue)
        || some('[contenteditable]', e => e.isContentEditable && e.textContent.trim() !== '')
        || document.activeElement instanceof HTMLIFrameElement
        || typeof onbeforeunload === 'function'
        ? 'something' : 'nothing';
})()"#;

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

/// The elements of the page, in the order of the page. With a point, also which one is there.
pub const ELEMENTS: &str = r"((point) => {
    const found = document.getElementsByTagName('*');
    const all = Array.from(found).slice(0, 4000);
    const places = new Map(all.map((e, i) => [e, i]));
    const text = (e) => /^(script|style|textarea)$/.test(e.localName) ? '' : Array.from(e.childNodes)
        .filter((n) => n.nodeType === 3).map((n) => n.data.trim()).filter(Boolean).join(' ').slice(0, 80);
    const there = point && document.elementFromPoint(point[0], point[1]);
    return JSON.stringify({
        more: found.length > all.length,
        at: places.get(there) ?? null,
        rows: all.map((e) => [places.get(e.parentElement) ?? null, e.localName.slice(0, 60),
            String(e.id).slice(0, 80), String(e.getAttribute('class') ?? '').slice(0, 120), text(e)]),
    });
})";

/// One element: its attributes, its place on the screen and its style.
pub const ELEMENT: &str = r"((at, name) => {
    const e = document.getElementsByTagName('*')[at];
    if (!e || e.localName !== name) return 'null';
    const box = e.getBoundingClientRect(), style = getComputedStyle(e);
    const names = ['display', 'position', 'width', 'height', 'margin-top', 'margin-right', 'margin-bottom',
        'margin-left', 'padding-top', 'padding-right', 'padding-bottom', 'padding-left', 'color',
        'background-color', 'font-family', 'font-size', 'font-weight', 'line-height', 'text-align',
        'z-index', 'overflow-x', 'overflow-y', 'opacity', 'visibility'];
    return JSON.stringify({
        at,
        name,
        area: [box.x, box.y, box.width, box.height],
        attributes: Array.from(e.attributes).slice(0, 60).map((a) => [a.name.slice(0, 80), a.value.slice(0, 2000)]),
        style: names.map((n) => [n, String(style.getPropertyValue(n)).slice(0, 200)]).filter(([, v]) => v),
    });
})";

/// The page as HTML, without what fields and marks against forged requests hold.
pub const SOURCE: &str = r#"(() => {
    const kind = document.doctype ? '<!DOCTYPE ' + document.doctype.name + '>\n' : '';
    const secret = /auth|csrf|xsrf|nonce|token|key|session|secret/i;
    return (kind + (document.documentElement?.outerHTML ?? ''))
        .replace(/<(input|meta)\b[^>]*>/gi, (tag) => /^<input/i.test(tag) || secret.test(tag)
            ? tag.replace(/\b(value|content)=("[^"]*"|'[^']*'|[^\s>]+)/gi, '$1="[hidden]"') : tag)
        .replace(/\bnonce="[^"]*"/gi, 'nonce="[hidden]"')
        .slice(0, 2000000);
})()"#;

/// An element in the list: the place of its parent, name, id, class and own text.
type ElementRow = (Option<usize>, String, String, String, String);

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Elements {
    pub rows: Vec<ElementRow>,
    /// The element at the point that was asked about.
    pub at: Option<usize>,
    /// The page has more than the list shows.
    pub more: bool,
}

impl Elements {
    pub fn read(text: &str) -> Option<Self> {
        let mut found: Self = serde_json::from_str(text).ok()?;
        found.rows.truncate(4_000);
        // A parent always comes first, so a page cannot build a circle.
        for (index, row) in found.rows.iter_mut().enumerate() {
            row.0 = row.0.filter(|parent| *parent < index);
            for text in [&mut row.1, &mut row.2, &mut row.3, &mut row.4] {
                *text = cut(text, 120);
            }
        }
        found.at = found.at.filter(|at| *at < found.rows.len());
        Some(found)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Element {
    pub at: usize,
    pub name: String,
    /// Left, top, width and height in CSS pixels, from the corner of the page's view.
    pub area: [f32; 4],
    pub attributes: Vec<(String, String)>,
    pub style: Vec<(String, String)>,
}

impl Element {
    pub fn read(text: &str) -> Option<Self> {
        let mut found: Self = serde_json::from_str::<Option<Self>>(text).ok()??;
        let secret = |text: &str| {
            let text = text.to_lowercase();
            SENSITIVE.iter().any(|s| text.contains(s))
        };
        // Such as <meta name="csrf-token" content="...">.
        let marked = found
            .attributes
            .iter()
            .any(|(name, value)| matches!(name.as_str(), "name" | "id") && secret(value));
        for (name, value) in &mut found.attributes {
            let holds = name == "value" || (marked && name == "content");
            if holds || (secret(name) && !matches!(name.as_str(), "inputmode" | "autocomplete")) {
                *value = HIDDEN.into();
            } else if let Ok(url) = Url::parse(value) {
                *value = redacted_url(&url);
            }
            *value = cut(value, 400);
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

    #[test]
    fn elements_show_no_secrets_and_cannot_lead_in_circles() {
        let list = r#"{"rows":[[0,"html","","",""],[0,"body","","a","x"],[9,"p","","",""]],"at":7,"more":false}"#;
        let list = Elements::read(list).unwrap();
        assert_eq!(
            list.rows.iter().map(|r| r.0).collect::<Vec<_>>(),
            [None, Some(0), None]
        );
        assert_eq!(list.at, None);

        let element = |attributes: &str| {
            let text = format!(
                r#"{{"at":1,"name":"a","area":[0,0,1,1],"style":[],"attributes":{attributes}}}"#
            );
            format!("{:?}", Element::read(&text).unwrap().attributes)
        };
        for secret in [
            r#"[["value","SECRET"]]"#,
            r#"[["name","csrf-token"],["content","SECRET"]]"#,
            r#"[["data-token","SECRET"]]"#,
            r#"[["href","https://a.example/?token=SECRET"]]"#,
        ] {
            assert!(!element(secret).contains("SECRET"), "{secret}");
        }
        assert!(element(r#"[["content","Shown"],["class","b"]]"#).contains("Shown"));
        assert!(Element::read("null").is_none());
    }
}
