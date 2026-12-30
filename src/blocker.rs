//! Knows requests for ads and tracking, by the lists EasyList and EasyPrivacy (D-050).
//! It only answers; `engine.rs` asks it and stops the request.
//!
//! The files in `lists/` are as their authors publish them. To update them, replace them. If the
//! user wants, newer ones come from the authors and are used from the next start (D-056).

use std::borrow::Cow;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, OnceLock};
use std::thread;
use std::time::Duration;

use adblock::lists::ParseOptions;
use adblock::request::Request;
use adblock::url_parser::{ResolvesDomain, set_domain_resolver};
use adblock::{Engine, FilterSet};
use content_security_policy::Destination;
use serde_json::{Value, json};
use url::Url;

use crate::address::site_of;
use crate::downloads::{self, Fetch};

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

const BUILT_IN: [(&str, &str); 2] = [
    ("easylist.txt", include_str!("lists/easylist.txt")),
    ("easyprivacy.txt", include_str!("lists/easyprivacy.txt")),
];
/// Hides what pages show to people who block ads (D-078). By the same authors, but on another
/// server, so new ones come only with a new Aegis.
const WARNINGS: &str = include_str!("lists/antiadblockfilters.txt");
/// A script for pages of YouTube.
pub const NO_ADS_IN_FILMS: &str = include_str!("youtube.js");
/// Where the authors publish them.
pub const AUTHORS: &str = "https://easylist.to/easylist";
/// How long the authors want them to be used before asking again.
const LASTS: Duration = Duration::from_secs(4 * 86_400);
/// Newer lists are here. All windows use them, because they say nothing about anybody.
static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// The authors write the time as a number, such as 202612241818.
fn version(list: &str) -> Option<u64> {
    let find = |line: &str| line.strip_prefix("! Version: ")?.trim().parse().ok();
    list.lines().take(20).find_map(find)
}

/// Whether `new` is a whole list and newer than `known`. An error page or a part of a list is not.
fn replaces(new: &str, known: &str) -> bool {
    new.starts_with("[Adblock Plus") && version(new) > version(known) && new.len() > known.len() / 2
}

/// The newest list of this name that is on this computer.
fn newest(name: &str, built_in: &'static str) -> Cow<'static, str> {
    let own = FOLDER
        .get()
        .and_then(|folder| fs::read_to_string(folder.join(name)).ok());
    own.filter(|own| replaces(own, built_in))
        .map_or(Cow::Borrowed(built_in), Cow::Owned)
}

/// Whether it is time to ask the authors.
pub fn is_due(folder: &Path) -> bool {
    let asked = fs::metadata(folder.join("asked")).and_then(|about| about.modified());
    // A clock that was wrong then counts as due.
    !asked.is_ok_and(|at| at.elapsed().is_ok_and(|ago| ago < LASTS))
}

/// Asks `source` for the lists and keeps those that are newer. Says whether one was.
pub fn renew(source: &str, fetch: &Fetch, folder: &Path) -> Result<bool, String> {
    let failed = |e: std::io::Error| format!("The lists could not be saved: {e}");
    fs::create_dir_all(folder).map_err(failed)?;
    let mut any = false;
    for (name, built_in) in BUILT_IN {
        let list = downloads::get(fetch, &format!("{source}/{name}"), 32 << 20)?;
        let list = String::from_utf8(list).map_err(|_| "The answer is not a list.")?;
        let known = newest(name, built_in);
        if version(&list).is_some() && version(&list) == version(&known) {
            continue;
        }
        if !replaces(&list, &known) {
            return Err(format!(
                "{name} from the server is damaged or older. It was not used."
            ));
        }
        // In one step, or another window could read half of it.
        let part = folder.join(format!("{name}.{}", std::process::id()));
        fs::write(&part, list)
            .and_then(|()| fs::rename(&part, folder.join(name)))
            .map_err(failed)?;
        any = true;
    }
    fs::write(folder.join("asked"), "").map_err(failed)?;
    Ok(any)
}

struct Lists {
    engine: Engine,
    /// The day of the older one, as `2026-12-24`.
    day: String,
}

static LISTS: LazyLock<Lists> = LazyLock::new(|| {
    // Fails only if it was done before.
    let _ = set_domain_resolver(Box::new(Sites));
    let mut lists = FilterSet::new(false);
    let mut oldest = u64::MAX;
    for (name, built_in) in BUILT_IN {
        let list = newest(name, built_in);
        oldest = oldest.min(version(&list).unwrap_or(0));
        lists.add_filter_list(list.into_owned(), ParseOptions::default());
    }
    lists.add_filter_list(WARNINGS.into(), ParseOptions::default());
    let day = oldest / 10_000;
    Lists {
        engine: Engine::new_with_filter_set(lists),
        day: format!("{}-{:02}-{:02}", day / 10_000, day / 100 % 100, day % 100),
    }
});

/// How new the lists are that this window uses.
pub fn day() -> &'static str {
    &LISTS.day
}

/// Reads the lists in the background. A request that comes sooner waits for them.
pub fn prepare(folder: PathBuf) {
    // There is one window in a process, so nothing sets it twice.
    let _ = FOLDER.set(folder);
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
    LISTS.engine.check_network_request(&request).should_block()
}

/// What the lists hide on the page at `url`, as CSS selectors, given the classes and ids that
/// the page uses. It says so itself, so they may only be looked up. Some are more than CSS, see
/// [`needs_more`].
pub fn hides(url: &Url, classes: &[String], ids: &[String]) -> HashSet<String> {
    let page = LISTS.engine.url_cosmetic_resources(url.as_str());
    let mut selectors = page.hide_selectors;
    if !page.generichide {
        selectors.extend(
            LISTS
                .engine
                .hidden_class_id_selectors(classes, ids, &page.exceptions),
        );
    }
    selectors
}

/// Whether the lists look at the names on the page at `url`. For YouTube they say no, and give
/// rules for that site only.
pub fn names_matter(url: &Url) -> bool {
    !LISTS
        .engine
        .url_cosmetic_resources(url.as_str())
        .generichide
}

/// What a rule can ask for that CSS cannot, by the names that the lists use.
const WORDS: [&str; 3] = [":has-text(", ":-abp-contains(", ":contains("];
const OTHERS: [&str; 8] = [
    ":-abp-has(",
    ":-abp-properties(",
    ":matches-attr(",
    ":matches-css",
    ":matches-path(",
    ":min-text-length(",
    ":upward(",
    ":xpath(",
];

/// Whether this selector is more than CSS.
pub fn needs_more(selector: &str) -> bool {
    let mut special = WORDS.iter().chain(&OTHERS);
    special.any(|name| selector.contains(name))
}

/// Splits such a selector into steps for the script in `engine.rs`: elements to find, what they
/// have to be, a word in them, and steps that have to lead to something inside of them. `None`
/// for the few that ask for more.
pub fn steps(selector: &str) -> Option<Value> {
    let mut steps = Vec::new();
    let selector = selector.replace(":-abp-has(", ":has(");
    let mut rest = selector.as_str();
    while !rest.is_empty() {
        let at = |name: &&str| rest.find(*name).map(|at| (at, name.len()));
        let word = WORDS.iter().filter_map(at).min();
        // Plain CSS can look inside, too, unless there is a word to look for.
        let inside = at(&":has(").filter(|(at, length)| {
            closing(&rest[at + length..]).is_some_and(|end| needs_more(&rest[at + length..][..end]))
        });
        let next = word.into_iter().chain(inside).min();
        let css = &rest[..next.map_or(rest.len(), |(at, _)| at)];
        if needs_more(css) || css.contains(',') {
            return None;
        }
        match css.trim_start().bytes().next() {
            None if steps.is_empty() => return None,
            None => {}
            Some(b'+' | b'~') => return None,
            Some(first) => {
                let finds = steps.is_empty() || first == b'>' || css.starts_with(' ');
                steps.push(json!([if finds { "find" } else { "is" }, css.trim()]));
            }
        }
        let Some((at, length)) = next else {
            break;
        };
        let argument = &rest[at + length..];
        let end = closing(argument)?;
        steps.push(if Some((at, length)) == word {
            json!(["text", &argument[..end]])
        } else {
            json!(["has", self::steps(&argument[..end])?])
        });
        rest = &argument[end + 1..];
    }
    Some(steps.into())
}

/// Where the bracket ends that is open at the start.
fn closing(text: &str) -> Option<usize> {
    let mut open = 1;
    let mut bytes = text.bytes().enumerate();
    while let Some((at, byte)) = bytes.next() {
        match byte {
            b'\\' => drop(bytes.next()),
            b'(' => open += 1,
            b')' => open -= 1,
            _ => {}
        }
        if open == 0 {
            return Some(at);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_whole_and_newer_lists_replace_one() {
        let list = |version: u64, rules: usize| {
            let rules = "||a.example^\n".repeat(rules);
            format!("[Adblock Plus 2.0]\n! Version: {version}\n{rules}")
        };
        let known = list(202612241818, 10);
        assert!(replaces(&list(202612250000, 9), &known));
        for bad in [
            known.clone(),
            list(202612230000, 20),
            list(202612250000, 2),
            "<html>Sign in to the network</html>".into(),
            list(202612250000, 10).replace("Version", "Title"),
        ] {
            assert!(!replaces(&bad, &known), "{bad}");
        }
        for (name, built_in) in BUILT_IN {
            assert!(version(built_in) > Some(202612000000), "{name}");
        }
    }

    #[test]
    fn rules_with_words_become_steps() {
        for (rule, expected) in [
            (
                ".side:has-text(/^Ad(vert)?/i)",
                r#"[["find",".side"],["text","/^Ad(vert)?/i"]]"#,
            ),
            (
                "article.a:has(> b:-abp-contains(Sponsored (by us)))",
                r#"[["find","article.a"],["has",[["find","> b"],["text","Sponsored (by us)"]]]]"#,
            ),
            (
                "p:has-text(Ad).big:has(img) > i",
                r#"[["find","p"],["text","Ad"],["is",".big:has(img) > i"]]"#,
            ),
            (
                "p:-abp-contains(Ad) > i",
                r#"[["find","p"],["text","Ad"],["find","> i"]]"#,
            ),
        ] {
            assert!(needs_more(rule));
            assert_eq!(steps(rule).unwrap().to_string(), expected, "{rule}");
        }
        for unknown in [
            "a:has-text(b",
            "a:-abp-properties(min-height)",
            "a:has-text(b) + i",
            "a:has-text(b), i",
            ":has-text(b)",
        ] {
            assert_eq!(steps(unknown), None, "{unknown}");
        }
        assert!(!needs_more("p:has(> img), .ad"));
        // Nearly all rules of the lists of this kind are understood.
        let rules = BUILT_IN[0]
            .1
            .lines()
            .filter_map(|line| line.split_once("#?#"));
        let known: Vec<bool> = rules
            .filter(|(_, rule)| needs_more(rule))
            .map(|(_, rule)| steps(rule).is_some())
            .collect();
        let good = known.iter().filter(|known| **known).count();
        assert!(
            good > 250 && good * 100 >= known.len() * 95,
            "{good} of {}",
            known.len()
        );
    }

    #[test]
    fn hides_what_the_lists_name() {
        let url = |text: &str| Url::parse(text).unwrap();
        let names = ["ad-slot".to_owned(), "article".to_owned()];
        let hidden = hides(&url("https://example.com/"), &names, &[]);
        assert!(hidden.contains(".ad-slot"));
        assert!(!hidden.contains(".article"));
        // The lists leave pages of this computer alone.
        assert!(!hides(&url("http://127.0.0.1:81/"), &names, &[]).contains(".ad-slot"));
        assert!(names_matter(&url("https://example.com/")));
        let film = url("https://www.youtube.com/watch?v=a");
        assert!(!names_matter(&film) && !hides(&film, &[], &[]).is_empty());
        assert_eq!(hides(&film, &names, &[]), hides(&film, &[], &[]));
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
