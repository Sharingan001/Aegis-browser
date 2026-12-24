//! Bookmarks, and the file in which browsers exchange them.

use serde::{Deserialize, Serialize};
use url::Url;

const MAX_TITLE: usize = 300;
const MAX_BOOKMARKS: usize = 20_000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
    /// Seconds since 1970.
    pub time: u64,
}

/// Only addresses of websites. A `javascript:` bookmark would run in the page in front.
fn usable(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.into())
}

/// Adds a page, or gives a known one its new title. False when it cannot be kept.
pub fn add(list: &mut Vec<Bookmark>, url: &str, title: &str, time: u64) -> bool {
    let Some(url) = usable(url) else {
        return false;
    };
    let title: String = title.trim().chars().take(MAX_TITLE).collect();
    let title = if title.is_empty() { url.clone() } else { title };
    if let Some(known) = list.iter_mut().find(|b| b.url == url) {
        known.title = title;
    } else if list.len() < MAX_BOOKMARKS {
        list.push(Bookmark { url, title, time });
    } else {
        return false;
    }
    true
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&amp;", "&")
}

/// The format that Firefox, Chrome and Edge read.
pub fn to_html(list: &[Bookmark]) -> String {
    let mut text = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n<TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n",
    );
    for mark in list {
        let (url, title) = (escape(&mark.url), escape(&mark.title));
        text += &format!(
            "    <DT><A HREF=\"{url}\" ADD_DATE=\"{}\">{title}</A>\n",
            mark.time
        );
    }
    text + "</DL><p>\n"
}

/// Adds the bookmarks of such a file and returns how many were new.
pub fn from_html(list: &mut Vec<Bookmark>, text: &str, time: u64) -> usize {
    let before = list.len();
    // ASCII only, so that positions in both texts are the same.
    let lower = text.to_ascii_lowercase();
    let mut at = 0;
    while let Some(start) = lower[at..].find("<a ").map(|i| at + i) {
        let Some(open) = lower[start..].find('>').map(|i| start + i) else {
            break;
        };
        let Some(end) = lower[open..].find("</a").map(|i| open + i) else {
            break;
        };
        at = end;
        let address = lower[start..open].find("href=\"").and_then(|i| {
            let value = &text[start + i + 6..open];
            value.split_once('"').map(|(url, _)| unescape(url))
        });
        if let Some(url) = address.as_deref().and_then(usable)
            && list.iter().all(|b| b.url != url)
        {
            add(list, &url, &unescape(&text[open + 1..end]), time);
        }
    }
    list.len() - before
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_of_other_browsers_can_be_read_and_written() {
        let mut list = Vec::new();
        assert!(add(
            &mut list,
            "https://a.example/?x=1&y=2",
            "A <b> & \"c\"",
            5
        ));
        assert!(add(&mut list, "https://b.example", "", 6));
        let html = to_html(&list);
        assert!(!html.contains("<b>"));
        let mut read = Vec::new();
        assert_eq!(from_html(&mut read, &html, 9), 2);
        assert_eq!(read[0].title, list[0].title);
        assert_eq!(read[1].url, "https://b.example/");
        assert_eq!(read[1].title, "https://b.example/");
        // Nothing is doubled.
        assert_eq!(from_html(&mut read, &html, 9), 0);
    }

    #[test]
    fn only_websites_are_kept_and_damaged_files_do_no_harm() {
        let mut list = Vec::new();
        for bad in [
            "javascript:alert(1)",
            "file:///C:/a",
            "data:text/html,a",
            "a",
        ] {
            assert!(!add(&mut list, bad, "x", 0), "{bad}");
        }
        let text = "<A HREF=\"javascript:1\">x</A><a href=\"https://ä.example/\">ü</a><a nothing><a href=\"https://c.example/";
        assert_eq!(from_html(&mut list, text, 0), 1);
        assert_eq!(list[0].title, "ü");
        assert_eq!(from_html(&mut list, "<a >", 0), 0);
    }

    #[test]
    fn a_page_is_kept_once() {
        let mut list = Vec::new();
        add(&mut list, "https://a.example/", "One", 1);
        add(&mut list, "https://a.example", "Two", 2);
        assert_eq!((list.len(), list[0].title.as_str()), (1, "Two"));
    }
}
