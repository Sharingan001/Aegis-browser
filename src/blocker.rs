//! Knows requests for ads and tracking, by the lists EasyList and EasyPrivacy (D-050).
//! It only answers; `engine.rs` asks it and stops the request.
//!
//! The files in `lists/` are as their authors publish them. To update them, replace them.

use std::collections::HashSet;
use std::sync::LazyLock;
use std::thread;

use adblock::lists::ParseOptions;
use adblock::request::Request;
use adblock::url_parser::{ResolvesDomain, set_domain_resolver};
use adblock::{Engine, FilterSet};
use content_security_policy::Destination;
use url::Url;

use crate::engine::site_of;

/// Tells the lists which part of a host is its site.
struct Sites;

impl ResolvesDomain for Sites {
    fn get_host_domain(&self, host: &str) -> (usize, usize) {
        let site = Url::parse(&format!("http://{host}"))
            .ok()
            .and_then(|url| site_of(&url));
        let site = site.filter(|site| host.ends_with(site.as_str()));
        (
            host.len() - site.map_or(host.len(), |site| site.len()),
            host.len(),
        )
    }
}

static LISTS: LazyLock<Engine> = LazyLock::new(|| {
    // Fails only if it was done before.
    let _ = set_domain_resolver(Box::new(Sites));
    let mut lists = FilterSet::new(false);
    for list in [
        include_str!("lists/easylist.txt"),
        include_str!("lists/easyprivacy.txt"),
    ] {
        lists.add_filter_list(list.to_owned(), ParseOptions::default());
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

/// What the lists hide on the page at `url`, as CSS selectors, given the classes and ids that
/// the page uses. It says so itself, so they may only be looked up.
// shortcut: rules that need more than CSS are left out, add them when a gap disturbs.
pub fn hides(url: &Url, classes: &[String], ids: &[String]) -> HashSet<String> {
    let page = LISTS.url_cosmetic_resources(url.as_str());
    let mut selectors = page.hide_selectors;
    if !page.generichide {
        selectors.extend(LISTS.hidden_class_id_selectors(classes, ids, &page.exceptions));
    }
    selectors
}

#[cfg(test)]
mod tests {
    #[test]
    fn hides_what_the_lists_name() {
        let url = |text: &str| Url::parse(text).unwrap();
        let names = ["ad-slot".to_owned(), "article".to_owned()];
        let hidden = hides(&url("https://example.com/"), &names, &[]);
        assert!(hidden.contains(".ad-slot"));
        assert!(!hidden.contains(".article"));
        // The lists leave pages of this computer alone.
        assert!(!hides(&url("http://127.0.0.1:81/"), &names, &[]).contains(".ad-slot"));
        let none = hides(&url("https://example.com/"), &[], &[]);
        assert!(!none.contains(".ad-slot"));
        for (host, site) in [
            ("a.b.co.uk", "b.co.uk"),
            ("example.com", "example.com"),
            ("127.0.0.1", "127.0.0.1"),
            ("[::1]", "[::1]"),
            ("localhost", "localhost"),
        ] {
            let (start, end) = Sites.get_host_domain(host);
            assert_eq!(&host[start..end], site);
        }
    }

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
