//! Bookmarks, and the file in which browsers exchange them.

use serde::{Deserialize, Serialize};
use url::Url;

const MAX_TITLE: usize = 300;
const MAX_BOOKMARKS: usize = 20_000;
const MAX_FOLDER: usize = 80;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
    /// Seconds since 1970.
    pub time: u64,
    /// The name of its folder, or empty.
    // shortcut: folders have no folders inside, add a path if somebody needs them.
    #[serde(default)]
    pub folder: String,
}

/// A folder's name as it is kept.
pub fn folder_name(name: &str) -> String {
    name.trim().chars().take(MAX_FOLDER).collect()
}

/// All folders: those the user made, which may be empty, and those that bookmarks are in.
pub fn folders(made: &[String], list: &[Bookmark]) -> Vec<String> {
    let used = list.iter().map(|b| &b.folder).filter(|f| !f.is_empty());
    let mut all: Vec<String> = made.iter().chain(used).cloned().collect();
    all.sort_by_cached_key(|name| name.to_lowercase());
    all.dedup();
    all
}

/// Gives a folder a new name, for all of its bookmarks. Without an old name it makes a folder,
/// and without a new one it removes the folder, but not what is in it.
pub fn rename_folder(made: &mut Vec<String>, list: &mut [Bookmark], old: &str, new: &str) {
    let new = folder_name(new);
    if !old.is_empty() {
        made.retain(|folder| folder != old);
        for mark in list.iter_mut().filter(|b| b.folder == old) {
            mark.folder.clone_from(&new);
        }
    }
    if !new.is_empty() && !made.contains(&new) {
        made.push(new);
    }
}

/// Adds a bookmark from a backup with its folder. One that is there already stays as it is.
pub fn restore(list: &mut Vec<Bookmark>, mark: &Bookmark) {
    let known = Url::parse(&mark.url).is_ok_and(|url| list.iter().any(|b| b.url == url.as_str()));
    if !known
        && add(list, &mark.url, &mark.title, mark.time)
        && let Some(new) = list.last_mut()
    {
        new.folder = folder_name(&mark.folder);
    }
}

/// Puts the bookmark at `from` in the place of the one at `to`.
pub fn shift<T>(list: &mut Vec<T>, from: usize, to: usize) {
    if from < list.len() && to < list.len() {
        let item = list.remove(from);
        list.insert(to, item);
    }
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
        let folder = String::new();
        list.push(Bookmark {
            url,
            title,
            time,
            folder,
        });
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
    let line = |mark: &Bookmark| {
        let (url, title) = (escape(&mark.url), escape(&mark.title));
        let time = mark.time;
        format!("    <DT><A HREF=\"{url}\" ADD_DATE=\"{time}\">{title}</A>\n")
    };
    for folder in folders(&[], list) {
        text += &format!("    <DT><H3>{}</H3>\n    <DL><p>\n", escape(&folder));
        text.extend(list.iter().filter(|b| b.folder == folder).map(line));
        text += "    </DL><p>\n";
    }
    text.extend(list.iter().filter(|b| b.folder.is_empty()).map(line));
    text + "</DL><p>\n"
}

/// Adds the bookmarks of such a file and returns how many were new. A folder inside another
/// one keeps only its own name.
pub fn from_html(list: &mut Vec<Bookmark>, text: &str, time: u64) -> usize {
    let before = list.len();
    // ASCII only, so that positions in both texts are the same.
    let lower = text.to_ascii_lowercase();
    let mut at = 0;
    // The folders around this place. A heading names the list that comes next.
    let (mut around, mut heading): (Vec<String>, _) = (Vec::new(), String::new());
    while let Some(start) = lower[at..].find('<').map(|i| at + i) {
        let tag = &lower[start..];
        if tag.starts_with("<dl") {
            around.push(std::mem::take(&mut heading));
        } else if tag.starts_with("</dl") {
            around.pop();
        }
        let closing = match () {
            _ if tag.starts_with("<h3") => "</h3",
            _ if tag.starts_with("<a ") => "</a",
            _ => {
                at = start + 1;
                continue;
            }
        };
        let Some(open) = lower[start..].find('>').map(|i| start + i) else {
            break;
        };
        let Some(end) = lower[open..].find(closing).map(|i| open + i) else {
            break;
        };
        at = end;
        if closing == "</h3" {
            heading = folder_name(&unescape(&text[open + 1..end]));
            continue;
        }
        let address = lower[start..open].find("href=\"").and_then(|i| {
            let value = &text[start + i + 6..open];
            value.split_once('"').map(|(url, _)| unescape(url))
        });
        if let Some(url) = address.as_deref().and_then(usable)
            && list.iter().all(|b| b.url != url)
            && add(list, &url, &unescape(&text[open + 1..end]), time)
            && let (Some(new), Some(folder)) = (list.last_mut(), around.last())
        {
            new.folder.clone_from(folder);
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
    fn folders_are_written_and_read() {
        let mut list = Vec::new();
        for (url, folder) in [("https://a.example/", ""), ("https://b.example/", "R&D")] {
            add(&mut list, url, url, 1);
            list.last_mut().unwrap().folder = folder.into();
        }
        let mut read = Vec::new();
        assert_eq!(from_html(&mut read, &to_html(&list), 1), 2);
        let place = |list: &[Bookmark], url: &str| {
            let mark = list.iter().find(|b| b.url == url).unwrap();
            mark.folder.clone()
        };
        assert_eq!(place(&read, "https://a.example/"), "");
        assert_eq!(place(&read, "https://b.example/"), "R&D");
        // As other browsers write them, with folders in folders.
        let other = "<DL><p><DT><H3 ADD_DATE=\"1\">Bar</H3><DL><p><DT><H3>In</H3><DL><p>
            <DT><A HREF=\"https://c.example/\">C</A></DL><p>
            <DT><A HREF=\"https://d.example/\">D</A></DL><p>
            <DT><A HREF=\"https://e.example/\">E</A></DL></DL></DL>";
        assert_eq!(from_html(&mut read, other, 1), 3);
        assert_eq!(place(&read, "https://c.example/"), "In");
        assert_eq!(place(&read, "https://d.example/"), "Bar");
        assert_eq!(place(&read, "https://e.example/"), "");
        assert_eq!(folders(&["z".into()], &read), ["Bar", "In", "R&D", "z"]);
        shift(&mut read, 0, 4);
        assert_eq!(read[4].url, "https://b.example/");
        shift(&mut read, 9, 0);

        let mut made = vec!["z".to_owned()];
        rename_folder(&mut made, &mut read, "In", "  Out ");
        assert_eq!(place(&read, "https://c.example/"), "Out");
        rename_folder(&mut made, &mut read, "Out", "");
        assert_eq!(place(&read, "https://c.example/"), "");
        rename_folder(&mut made, &mut read, "", "New");
        rename_folder(&mut made, &mut read, "", "New");
        assert_eq!(made, ["z", "New"]);

        let mut again = Vec::new();
        for mark in read.iter().chain(&read) {
            restore(&mut again, mark);
        }
        assert_eq!(again, read);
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
