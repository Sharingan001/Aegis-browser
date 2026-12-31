//! History: the pages that were open, on this computer only. The file is locked to the
//! Windows account. Tor windows and disposable Cells have none.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::address::{site_of, without_password};
use crate::bookmarks::Bookmark;
use crate::system;

/// Enough for years, and small enough to search while the user types.
const MAX_VISITS: usize = 20_000;
const MAX_ADDRESS: usize = 4_096;
const MAX_TITLE: usize = 300;
const DAY: u64 = 86_400;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Visit {
    pub id: u64,
    pub url: String,
    pub title: String,
    /// Seconds since 1970.
    pub time: u64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    /// The oldest first.
    visits: Vec<Visit>,
    next: u64,
    /// Changed since it was saved.
    #[serde(skip)]
    pub unsaved: bool,
    /// Goes up with every change, so that a list on screen knows it is out of date.
    #[serde(skip)]
    pub version: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Span {
    #[default]
    All,
    Day,
    Week,
    Month,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Newest,
    Oldest,
    Title,
    MostVisited,
    /// All visits of a site together, the site of the newest visit first.
    Site,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    pub text: String,
    pub span: Span,
    pub sort: Sort,
}

/// One row of a list. Sorted by visits, it stands for all visits of a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub ids: Vec<u64>,
    pub url: String,
    pub title: String,
    pub time: u64,
}

impl History {
    /// Notes a page. Coming back to the newest one, such as by reloading it, is no new visit.
    pub fn add(&mut self, url: &Url, time: u64) {
        let url = without_password(url.clone());
        if !matches!(url.scheme(), "http" | "https") || url.as_str().len() > MAX_ADDRESS {
            return;
        }
        self.changed();
        let last = self.visits.last_mut();
        if let Some(last) = last.filter(|v| v.url == url.as_str() && time < v.time + 1_800) {
            last.time = time;
            return;
        }
        self.next += 1;
        self.visits.push(Visit {
            id: self.next,
            title: self
                .title_of(url.as_str())
                .map(str::to_owned)
                .unwrap_or_default(),
            url: url.into(),
            time,
        });
        let excess = self.visits.len().saturating_sub(MAX_VISITS);
        self.visits.drain(..excess);
    }

    /// Pages often name themselves only after they opened.
    pub fn name(&mut self, url: &Url, title: &str) {
        let title: String = title.trim().chars().take(MAX_TITLE).collect();
        let newest = self
            .visits
            .iter_mut()
            .rev()
            .take(100)
            .find(|v| v.url == url.as_str());
        if let Some(visit) = newest.filter(|v| v.title != title && !title.is_empty()) {
            visit.title = title;
            self.changed();
        }
    }

    fn title_of(&self, url: &str) -> Option<&str> {
        let known = self
            .visits
            .iter()
            .rev()
            .take(1_000)
            .find(|v| v.url == url)?;
        Some(&known.title)
    }

    fn changed(&mut self) {
        self.unsaved = true;
        self.version += 1;
    }

    pub fn len(&self) -> usize {
        self.visits.len()
    }

    pub fn is_empty(&self) -> bool {
        self.visits.is_empty()
    }

    pub fn remove(&mut self, ids: &[u64]) -> usize {
        self.keep(|v| !ids.contains(&v.id))
    }

    /// Removes visits at or after `time`.
    pub fn remove_since(&mut self, time: u64) -> usize {
        self.keep(|v| v.time < time)
    }

    /// Removes visits older than the user wants to keep.
    pub fn expire(&mut self, days: u32, now: u64) -> usize {
        let limit = now.saturating_sub(u64::from(days) * DAY);
        self.keep(|v| v.time >= limit)
    }

    fn keep(&mut self, keep: impl FnMut(&Visit) -> bool) -> usize {
        let before = self.visits.len();
        self.visits.retain(keep);
        let removed = before - self.visits.len();
        if removed > 0 {
            self.changed();
        }
        removed
    }

    /// The visits that `filter` asks for. Every word must be in the title or address.
    pub fn find(&self, filter: &Filter, now: u64) -> Vec<Found> {
        let text = filter.text.to_lowercase();
        let words: Vec<_> = text.split_whitespace().collect();
        let since = match filter.span {
            Span::All => 0,
            Span::Day => now.saturating_sub(DAY),
            Span::Week => now.saturating_sub(7 * DAY),
            Span::Month => now.saturating_sub(30 * DAY),
        };
        let mut found: Vec<Found> = Vec::new();
        let mut pages: HashMap<&str, usize> = HashMap::new();
        for visit in self.visits.iter().rev() {
            if visit.time < since || !matches(&words, &visit.title, &visit.url) {
                continue;
            }
            if filter.sort == Sort::MostVisited {
                if let Some(at) = pages.get(visit.url.as_str()) {
                    found[*at].ids.push(visit.id);
                    continue;
                }
                pages.insert(&visit.url, found.len());
            }
            found.push(Found {
                ids: vec![visit.id],
                url: visit.url.clone(),
                title: visit.title.clone(),
                time: visit.time,
            });
        }
        match filter.sort {
            Sort::Newest => {}
            Sort::Oldest => found.reverse(),
            Sort::Title => found.sort_by_cached_key(|f| f.name().to_lowercase()),
            Sort::MostVisited => found.sort_by_key(|f| std::cmp::Reverse(f.ids.len())),
            Sort::Site => {
                let mut places = HashMap::new();
                let mut place = |f: &Found| {
                    let next = places.len();
                    *places.entry(f.site()).or_insert(next)
                };
                found.sort_by_cached_key(&mut place);
            }
        }
        found
    }

    /// The pages of the last visits, each once.
    pub fn recent(&self, count: usize) -> Vec<Found> {
        let mut pages: Vec<Found> = Vec::new();
        for visit in self.visits.iter().rev() {
            if pages.len() == count {
                break;
            }
            if pages.iter().all(|p| p.url != visit.url) {
                pages.push(Found {
                    ids: vec![visit.id],
                    url: visit.url.clone(),
                    title: visit.title.clone(),
                    time: visit.time,
                });
            }
        }
        pages
    }

    /// The last page of each of the sites that were visited last.
    pub fn recent_sites(&self, count: usize) -> Vec<Found> {
        let mut sites: Vec<Found> = Vec::new();
        for page in self.visits.iter().rev() {
            if sites.len() == count {
                break;
            }
            let found = Found {
                ids: vec![page.id],
                url: page.url.clone(),
                title: page.title.clone(),
                time: page.time,
            };
            if sites.iter().all(|s| s.host() != found.host()) {
                sites.push(found);
            }
        }
        sites
    }

    /// For a spreadsheet.
    pub fn to_csv(&self, found: &[Found]) -> String {
        let mut text = String::from("time,title,address\r\n");
        for row in found {
            let time = system::Local::from(row.time).iso();
            let fields = [time.as_str(), &row.title, &row.url].map(csv_field);
            text += &fields.join(",");
            text += "\r\n";
        }
        text
    }
}

impl Found {
    pub fn name(&self) -> &str {
        if self.title.is_empty() {
            &self.url
        } else {
            &self.title
        }
    }

    /// The name of the site as people say it: `youtube.com`, but `mail.example.com`.
    pub fn host(&self) -> String {
        let host = Url::parse(&self.url).ok();
        let host = host.and_then(|url| url.host_str().map(str::to_owned));
        let host = host.unwrap_or_else(|| self.url.clone());
        host.strip_prefix("www.").unwrap_or(&host).to_owned()
    }

    pub fn site(&self) -> String {
        let site = Url::parse(&self.url).ok().and_then(|url| site_of(&url));
        site.unwrap_or_default()
    }
}

/// Spreadsheets run a field that starts with one of these signs as a formula, and pages
/// choose their own titles.
fn csv_field(text: &str) -> String {
    let sign = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        "'"
    } else {
        ""
    };
    format!("\"{sign}{}\"", text.replace('"', "\"\""))
}

fn matches(words: &[&str], title: &str, url: &str) -> bool {
    if words.is_empty() {
        return true;
    }
    let (title, url) = (title.to_lowercase(), url.to_lowercase());
    words
        .iter()
        .all(|word| title.contains(word) || url.contains(word))
}

/// A page to offer while an address is typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub url: String,
    pub title: String,
    pub bookmark: bool,
    /// It is open in another tab.
    pub open: bool,
}

/// Known pages for what was typed, the likeliest first. `open` has the address and title of
/// the other tabs.
pub fn suggest(
    text: &str,
    open: &[(String, String)],
    history: &History,
    bookmarks: &[Bookmark],
    count: usize,
) -> Vec<Suggestion> {
    let text = text.trim().to_lowercase();
    let words: Vec<_> = text.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut points: HashMap<&str, (u64, Suggestion)> = HashMap::new();
    let begins = |url: &str| {
        let bare = url.split_once("://").map_or(url, |(_, rest)| rest);
        let bare = bare.strip_prefix("www.").unwrap_or(bare);
        u64::from(bare.starts_with(&text)) * 1_000
    };
    for (index, visit) in history.visits.iter().enumerate() {
        if matches(&words, &visit.title, &visit.url) {
            let entry = points.entry(&visit.url).or_insert_with(|| {
                let known = Suggestion {
                    url: visit.url.clone(),
                    title: String::new(),
                    bookmark: false,
                    open: false,
                };
                (begins(&visit.url), known)
            });
            // Each visit counts, and newer ones count more.
            entry.0 += 10 + 40 * index as u64 / history.visits.len() as u64;
            entry.1.title.clone_from(&visit.title);
        }
    }
    for mark in bookmarks {
        if matches(&words, &mark.title, &mark.url) {
            let known = Suggestion {
                url: mark.url.clone(),
                title: mark.title.clone(),
                bookmark: true,
                open: false,
            };
            let entry = points
                .entry(&mark.url)
                .or_insert_with(|| (begins(&mark.url), known.clone()));
            entry.0 += 300;
            entry.1 = known;
        }
    }
    for (url, title) in open {
        if matches(&words, title, url) {
            let entry = points.entry(url).or_insert_with(|| {
                let known = Suggestion {
                    url: url.clone(),
                    title: title.clone(),
                    bookmark: false,
                    open: true,
                };
                (begins(url), known)
            });
            entry.0 += 300;
            entry.1.open = true;
        }
    }
    let mut ranked: Vec<_> = points.into_values().collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.url.cmp(&b.1.url)));
    ranked.truncate(count);
    ranked.into_iter().map(|(_, known)| known).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 100 * DAY;

    fn visited(pages: &[(&str, &str, u64)]) -> History {
        let mut history = History::default();
        for (url, title, time) in pages {
            let url = Url::parse(url).unwrap();
            history.add(&url, *time);
            history.name(&url, title);
        }
        history
    }

    fn sample() -> History {
        visited(&[
            ("https://old.example/", "Old news", NOW - 40 * DAY),
            ("https://b.example/x", "Beta page", NOW - 5 * DAY),
            ("https://a.example/", "Alpha", NOW - 2 * 3_600),
            ("https://b.example/x", "Beta page", NOW - 3_600),
        ])
    }

    fn urls(found: &[Found]) -> Vec<&str> {
        found.iter().map(|f| f.url.as_str()).collect()
    }

    /// The window ends the small pictures of sites by this (`Browser::sort_shots`).
    #[test]
    fn what_is_cleared_is_no_last_site_any_more() {
        let hosts = |history: &History| -> Vec<String> {
            history.recent_sites(3).iter().map(Found::host).collect()
        };
        let mut history = sample();
        assert_eq!(hosts(&history), ["b.example", "a.example", "old.example"]);
        let mut before = history.version;
        let mut clear = |history: &mut History, since| {
            history.remove_since(since);
            assert!(history.version > before, "nobody would notice");
            before = history.version;
        };
        clear(&mut history, NOW - 3 * 3_600);
        assert_eq!(hosts(&history), ["b.example", "old.example"]);
        clear(&mut history, 0);
        assert!(hosts(&history).is_empty());
    }

    #[test]
    fn finds_by_words_time_and_order() {
        let history = sample();
        let find = |text: &str, span, sort| {
            let text = text.into();
            history.find(&Filter { text, span, sort }, NOW)
        };
        let all = find("", Span::All, Sort::Newest);
        assert_eq!(all.len(), 4);
        assert_eq!(all[0].url, "https://b.example/x");
        assert_eq!(find("BETA example", Span::All, Sort::Newest).len(), 2);
        assert!(find("beta alpha", Span::All, Sort::Newest).is_empty());
        assert_eq!(find("", Span::Day, Sort::Newest).len(), 2);
        assert_eq!(find("", Span::Week, Sort::Newest).len(), 3);
        assert_eq!(find("", Span::Month, Sort::Oldest)[0].title, "Beta page");
        assert_eq!(find("", Span::All, Sort::Title)[0].title, "Alpha");
        let most = find("", Span::All, Sort::MostVisited);
        assert_eq!((most.len(), most[0].ids.len()), (3, 2));
        let by_site = find("", Span::All, Sort::Site);
        assert_eq!(
            urls(&by_site),
            [
                "https://b.example/x",
                "https://b.example/x",
                "https://a.example/",
                "https://old.example/"
            ]
        );
    }

    #[test]
    fn removes_what_the_user_asks_for_and_what_is_old() {
        let mut history = sample();
        let ids = history.find(&Filter::default(), NOW)[0].ids.clone();
        assert_eq!(history.remove(&ids), 1);
        assert_eq!(history.expire(30, NOW), 1);
        assert_eq!(history.remove_since(NOW - DAY), 1);
        let left = history.find(&Filter::default(), NOW);
        assert_eq!(urls(&left), ["https://b.example/x"]);
        assert_eq!(history.remove_since(0), 1);
        assert!(history.is_empty() && history.unsaved);
    }

    #[test]
    fn keeps_no_passwords_and_no_other_addresses() {
        let mut history = visited(&[("https://user:secret@a.example/", "", 5)]);
        assert_eq!(history.recent(9)[0].url, "https://a.example/");
        for other in [
            "about:blank",
            "data:text/html,a",
            "blob:https://a.example/1",
        ] {
            history.add(&Url::parse(other).unwrap(), 6);
        }
        let long = format!("https://a.example/{}", "a".repeat(MAX_ADDRESS));
        history.add(&Url::parse(&long).unwrap(), 7);
        // Reloading is no new visit, but coming back later is.
        let same = Url::parse("https://a.example/").unwrap();
        history.add(&same, 60);
        assert_eq!(history.len(), 1);
        history.add(&same, 9_000);
        assert_eq!(history.len(), 2);
    }

    #[test]
    fn a_title_cannot_become_a_formula() {
        let history = visited(&[("https://a.example/?a=\"b\"", "=HYPERLINK(1)", 0)]);
        let csv = history.to_csv(&history.recent(1));
        assert!(csv.contains("\"'=HYPERLINK(1)\""), "{csv}");
        assert_eq!(csv.lines().count(), 2);
    }

    #[test]
    fn suggests_likely_pages_first() {
        let history = sample();
        let marks = [Bookmark {
            url: "https://beta.example/".into(),
            title: "Kept".into(),
            ..Bookmark::default()
        }];
        let tabs = [("https://z.example/".into(), "Zeta tab".into())];
        let offer = |text: &str| suggest(text, &tabs, &history, &marks, 5);
        let tab = &offer("zeta")[0];
        assert!(tab.open && tab.url == "https://z.example/");
        assert_eq!(offer("b.ex")[0].url, "https://b.example/x");
        assert_eq!(offer("beta")[0].url, "https://beta.example/");
        assert!(offer("beta")[0].bookmark && offer("beta").len() == 2);
        assert!(offer("  ").is_empty() && offer("nothing").is_empty());
    }
}
