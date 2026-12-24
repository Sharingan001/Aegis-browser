//! Knows requests for ads and tracking, by the lists EasyList and EasyPrivacy (D-050).
//! It only answers; `engine.rs` asks it and stops the request.
//!
//! The files in `lists/` are as their authors publish them. To update them, replace them.

use std::sync::LazyLock;
use std::thread;

use adblock::lists::{ParseOptions, RuleTypes};
use adblock::request::Request;
use adblock::{Engine, FilterSet};
use content_security_policy::Destination;
use url::Url;

use crate::engine::site_of;

/// shortcut: leaves out the rules that hide the empty places of ads, add them when the
/// gaps disturb.
static LISTS: LazyLock<Engine> = LazyLock::new(|| {
    let mut lists = FilterSet::new(false);
    for list in [
        include_str!("lists/easylist.txt"),
        include_str!("lists/easyprivacy.txt"),
    ] {
        let requests_only = ParseOptions {
            rule_types: RuleTypes::NetworkOnly,
            ..ParseOptions::default()
        };
        lists.add_filter_list(list.to_owned(), requests_only);
    }
    Engine::new_with_filter_set(lists)
});

/// Reads the lists in the background. A request that comes sooner waits for them.
pub fn prepare() {
    thread::spawn(|| LazyLock::force(&LISTS));
}

/// The word the lists have for what a page wants to do with the answer.
pub fn kind(destination: Destination, websocket: bool) -> &'static str {
    use Destination::*;
    match destination {
        _ if websocket => "websocket",
        None => "xmlhttprequest",
        Document => "document",
        Frame | IFrame => "subdocument",
        Image => "image",
        Style => "stylesheet",
        Font => "font",
        Audio | Video | Track => "media",
        Embed | Object => "object",
        Report => "csp_report",
        Script | Worker | SharedWorker | ServiceWorker | AudioWorklet | PaintWorklet => "script",
        Json | Manifest | Text | WebIdentity | Xslt => "other",
    }
}

/// Whether the lists name this request of a page at `page`.
pub fn blocks(url: &Url, kind: &str, page: Option<&Url>) -> bool {
    let host = |url: &Url| url.host_str().unwrap_or_default().to_owned();
    let request = Request::new_preparsed(
        url.as_str(),
        &host(url),
        &page.map(host).unwrap_or_default(),
        kind,
        page.and_then(site_of) != site_of(url),
        "",
    );
    LISTS.check_network_request(&request).should_block()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asks(page: &str, url: &str, kind: &str) -> bool {
        let page = Url::parse(page).unwrap();
        blocks(&Url::parse(url).unwrap(), kind, Some(&page))
    }

    #[test]
    fn the_lists_know_ads_and_trackers() {
        let news = "https://news.example/story";
        for (url, kind) in [
            ("https://static.hotjar.com/c/hotjar-1.js", "script"),
            ("https://www.googletagmanager.com/gtm.js?id=1", "script"),
            ("https://www.google-analytics.com/analytics.js", "script"),
            (
                "https://securepubads.g.doubleclick.net/tag/js/gpt.js",
                "script",
            ),
            (
                "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
                "script",
            ),
            ("https://bat.bing.com/action/0?ti=1", "image"),
            ("https://ib.adnxs.com/ut/v3/prebid", "xmlhttprequest"),
        ] {
            assert!(asks(news, url, kind), "{url}");
            assert!(blocks(&Url::parse(url).unwrap(), kind, None), "{url}");
        }
        for (url, kind) in [
            ("https://news.example/app.js", "script"),
            ("https://cdn.jsdelivr.net/npm/vue@3", "script"),
            ("https://fonts.gstatic.com/s/roboto.woff2", "font"),
            ("https://js.stripe.com/v3/", "script"),
            ("https://hotjar.com.news.example/a.js", "script"),
            ("https://example.org/?next=static.hotjar.com", "subdocument"),
        ] {
            assert!(!asks(news, url, kind), "{url}");
        }
    }

    #[test]
    fn rules_for_other_sites_and_exceptions_hold() {
        // Its own pages may use it.
        let own = "https://insights.hotjar.com/login";
        assert!(!asks(own, "https://static.hotjar.com/app.js", "script"));
        let tag = "https://www.clarity.ms/tag/abc";
        assert!(asks("https://news.example/", tag, "script"));
        // The lists let this file through, because sites break without it.
        let needed = "https://cdn.segment.com/analytics-next/bundles/a.js";
        assert!(!asks("https://news.example/", needed, "script"));
        assert!(asks(
            "https://news.example/",
            "https://api.segment.com/v1/t",
            "xmlhttprequest"
        ));
    }
}
