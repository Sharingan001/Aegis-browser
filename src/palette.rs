//! Command Palette: the list of commands and how a search ranks them.

use crate::preset::Preset;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewTab,
    CloseTab,
    ReopenTab,
    DuplicateTab,
    PinTab,
    NextTab,
    PreviousTab,
    Address,
    Reload,
    Stop,
    Back,
    Forward,
    Home,
    CopyAddress,
    Picture,
    Find,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    FullScreen,
    Bookmark,
    ReadLater,
    Sidebar,
    TabList,
    Bookmarks,
    History,
    Downloads,
    Settings,
    ClearData,
    Developer,
    Elements,
    Source,
    Commands,
    CleanUrl,
    SiteXray,
    SweepSites,
    Posture,
    DownloadAddress,
    HandOver,
    OpenCell,
    SiteInfo,
    Trust,
    AuditLog,
    Updates,
    BlockLists,
    About,
    Quit,
}

pub struct Command {
    pub action: Action,
    /// Names the command in the settings file, so it must not change.
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// The usual shortcut, or an empty text.
    pub keys: &'static str,
    keywords: &'static [&'static str],
    pub category: &'static str,
    needs: Needs,
}

/// The window whose commands are asked for.
#[derive(Clone, Copy)]
pub struct Scope {
    pub preset: &'static Preset,
    pub keeps_data: bool,
    pub developer: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Needs {
    Nothing,
    /// Belongs to a module that Banking switches off.
    Modules,
    /// Pages may leave this preset for another window.
    Pages,
    /// The window remembers something about visits.
    Memory,
    /// The user turned the developer tools on.
    Developer,
}

impl Needs {
    fn met(self, scope: Scope) -> bool {
        match self {
            Self::Nothing => true,
            Self::Modules => scope.preset.has_modules(),
            Self::Pages => scope.preset.takes_pages(),
            Self::Memory => scope.keeps_data,
            Self::Developer => scope.developer && !scope.preset.is_banking(),
        }
    }
}

impl Command {
    pub fn is_available(&self, scope: Scope) -> bool {
        self.needs.met(scope)
    }
}

#[rustfmt::skip]
pub const COMMANDS: &[Command] = &[
    Command { action: Action::NewTab, id: "new-tab", title: "New Tab", description: "Open an empty tab", keys: "Ctrl+T",
        keywords: &["open"], category: "Tabs", needs: Needs::Nothing },
    Command { action: Action::CloseTab, id: "close-tab", title: "Close Tab", description: "Close the tab in front", keys: "Ctrl+W",
        keywords: &[], category: "Tabs", needs: Needs::Nothing },
    Command { action: Action::ReopenTab, id: "reopen-tab", title: "Reopen Closed Tab", description: "Open the tab you closed last", keys: "Ctrl+Shift+T",
        keywords: &["undo", "restore"], category: "Tabs", needs: Needs::Nothing },
    Command { action: Action::DuplicateTab, id: "duplicate-tab", title: "Duplicate Tab", description: "Open this page once more", keys: "",
        keywords: &["copy"], category: "Tabs", needs: Needs::Nothing },
    Command { action: Action::PinTab, id: "pin-tab", title: "Pin or Unpin Tab", description: "Keep this tab small, on the left, and open after a restart", keys: "",
        keywords: &["keep", "fix"], category: "Tabs", needs: Needs::Nothing },
    Command { action: Action::NextTab, id: "next-tab", title: "Next Tab", description: "Show the tab to the right", keys: "Ctrl+Tab",
        keywords: &["switch"], category: "Tabs", needs: Needs::Nothing },
    Command { action: Action::PreviousTab, id: "previous-tab", title: "Previous Tab", description: "Show the tab to the left", keys: "Ctrl+Shift+Tab",
        keywords: &["switch"], category: "Tabs", needs: Needs::Nothing },
    Command { action: Action::TabList, id: "tab-list", title: "List All Tabs", description: "Search your open tabs, and those you closed lately", keys: "Ctrl+Shift+A",
        keywords: &["search", "overview", "closed"], category: "Tabs", needs: Needs::Nothing },
    Command { action: Action::Address, id: "address", title: "Go to the Address Bar", description: "Type an address or a search", keys: "Ctrl+L",
        keywords: &["url", "search"], category: "Page", needs: Needs::Nothing },
    Command { action: Action::Reload, id: "reload", title: "Reload Page", description: "Request this page again", keys: "Ctrl+R",
        keywords: &["refresh"], category: "Page", needs: Needs::Nothing },
    Command { action: Action::Stop, id: "stop", title: "Stop Loading", description: "Keep what is there of this page", keys: "",
        keywords: &["cancel"], category: "Page", needs: Needs::Nothing },
    Command { action: Action::Back, id: "back", title: "Back", description: "Go to the page before", keys: "Alt+Left",
        keywords: &[], category: "Page", needs: Needs::Nothing },
    Command { action: Action::Forward, id: "forward", title: "Forward", description: "Go to the page after", keys: "Alt+Right",
        keywords: &[], category: "Page", needs: Needs::Nothing },
    Command { action: Action::Home, id: "home", title: "Home", description: "Go to your home page, or to the start page", keys: "Alt+Home",
        keywords: &["start"], category: "Page", needs: Needs::Nothing },
    Command { action: Action::CopyAddress, id: "copy-address", title: "Copy Address", description: "Copy the address of this page", keys: "Ctrl+Shift+C",
        keywords: &["url", "link", "share"], category: "Page", needs: Needs::Nothing },
    Command { action: Action::Picture, id: "picture", title: "Save a Picture of the Page", description: "Save the part of this page that you see", keys: "Ctrl+Shift+S",
        keywords: &["screenshot", "capture", "image", "png"], category: "Page", needs: Needs::Nothing },
    Command { action: Action::Find, id: "find", title: "Find in Page", description: "Look for words on this page", keys: "Ctrl+F",
        keywords: &["search", "text"], category: "Page", needs: Needs::Nothing },
    Command { action: Action::ZoomIn, id: "zoom-in", title: "Zoom In", description: "Make this page larger", keys: "Ctrl+Plus",
        keywords: &["bigger"], category: "Page", needs: Needs::Nothing },
    Command { action: Action::ZoomOut, id: "zoom-out", title: "Zoom Out", description: "Make this page smaller", keys: "Ctrl+Minus",
        keywords: &[], category: "Page", needs: Needs::Nothing },
    Command { action: Action::ZoomReset, id: "zoom-reset", title: "Reset Zoom", description: "Show this page in its usual size", keys: "Ctrl+0",
        keywords: &[], category: "Page", needs: Needs::Nothing },
    Command { action: Action::FullScreen, id: "full-screen", title: "Full Screen", description: "Use the whole screen, or leave it", keys: "F11",
        keywords: &[], category: "Window", needs: Needs::Nothing },
    Command { action: Action::Bookmark, id: "bookmark", title: "Bookmark This Page", description: "Keep this page in your bookmarks, or remove it", keys: "Ctrl+D",
        keywords: &["star", "favorite"], category: "Library", needs: Needs::Memory },
    Command { action: Action::ReadLater, id: "read-later", title: "Read This Page Later", description: "Keep this page in your reading list, or remove it", keys: "Ctrl+Shift+D",
        keywords: &["reading", "list", "save"], category: "Library", needs: Needs::Memory },
    Command { action: Action::Bookmarks, id: "bookmarks", title: "Bookmarks", description: "See, change, import and export your bookmarks", keys: "Ctrl+Shift+O",
        keywords: &["favorites"], category: "Library", needs: Needs::Memory },
    Command { action: Action::History, id: "history", title: "History", description: "See, search and delete the pages you visited", keys: "Ctrl+H",
        keywords: &["visited", "recent"], category: "Library", needs: Needs::Memory },
    Command { action: Action::Downloads, id: "downloads", title: "Downloads", description: "See the files you downloaded", keys: "Ctrl+J",
        keywords: &["files"], category: "Library", needs: Needs::Nothing },
    Command { action: Action::Settings, id: "settings", title: "Settings", description: "Change how Aegis looks and works", keys: "Ctrl+,",
        keywords: &["options", "preferences", "theme", "shortcuts", "search"], category: "Aegis", needs: Needs::Nothing },
    Command { action: Action::ClearData, id: "clear-data", title: "Clear Browsing Data", description: "Delete history, cookies and other traces", keys: "Ctrl+Shift+Delete",
        keywords: &["delete", "cookies", "cache", "history"], category: "Privacy", needs: Needs::Nothing },
    Command { action: Action::Developer, id: "developer-tools", title: "Developer Tools", description: "Console, requests, storage and timing of the page", keys: "F12",
        keywords: &["console", "debug", "inspect", "network"], category: "Aegis", needs: Needs::Developer },
    Command { action: Action::Elements, id: "elements", title: "Inspect Elements", description: "Show the elements of this page, their size and their style", keys: "Ctrl+Shift+E",
        keywords: &["inspect", "dom", "css", "html"], category: "Aegis", needs: Needs::Developer },
    Command { action: Action::Source, id: "source", title: "Page Source", description: "Show the HTML of this page as it is now", keys: "Ctrl+U",
        keywords: &["html", "code", "view"], category: "Aegis", needs: Needs::Developer },
    Command { action: Action::Sidebar, id: "sidebar", title: "Show or Hide the Sidebar", description: "Bookmarks, history, downloads and more beside the page", keys: "Ctrl+B",
        keywords: &["panel"], category: "Window", needs: Needs::Nothing },
    Command { action: Action::Commands, id: "commands", title: "All Commands", description: "Show this list", keys: "Ctrl+Alt+P",
        keywords: &["palette"], category: "Aegis", needs: Needs::Nothing },
    Command { action: Action::CleanUrl, id: "clean-url", title: "Clean Current URL", description: "Reload this page without tracking parameters (utm_*, fbclid, etc.)", keys: "",
        keywords: &["url", "clean", "tracking", "sanitize", "strip"], category: "Privacy", needs: Needs::Modules },
    Command { action: Action::SiteXray, id: "site-xray", title: "Inspect Site Security Posture", description: "Request this page once more, without your cookies, and review its headers", keys: "",
        keywords: &["xray", "headers", "security", "hsts", "csp", "audit"], category: "Security", needs: Needs::Modules },
    Command { action: Action::SweepSites, id: "sweep-sites", title: "Purge Expired Site Data", description: "Preview and clear cookies and storage of sites you no longer visit", keys: "",
        keywords: &["sweep", "session", "cookies", "cache", "purge", "clear"], category: "Privacy", needs: Needs::Modules },
    Command { action: Action::Posture, id: "posture", title: "View Active Tier Posture", description: "Show what this preset protects and what it does not", keys: "",
        keywords: &["tier", "surface", "identity", "network", "preset"], category: "Security", needs: Needs::Nothing },
    Command { action: Action::DownloadAddress, id: "download-address", title: "Download Current Address", description: "Save the current page's address as a file, after checking it", keys: "Ctrl+S",
        keywords: &["save", "file"], category: "Page", needs: Needs::Nothing },
    Command { action: Action::HandOver, id: "hand-over", title: "Open This Page in Another Cell", description: "Hand the address to another Cell or a stricter preset, without your sign-in", keys: "",
        keywords: &["hand", "handoff", "guarded", "send", "move", "disposable"], category: "Security", needs: Needs::Pages },
    Command { action: Action::OpenCell, id: "open-cell", title: "Open or Create a Cell", description: "Open a separate window with its own cookies, such as Work, Banking or a disposable one", keys: "Ctrl+Shift+N",
        keywords: &["banking", "guarded", "standard", "window", "switch", "preset", "new", "private"], category: "Window", needs: Needs::Nothing },
    Command { action: Action::SiteInfo, id: "site-info", title: "About This Site", description: "Show the connection, the cookies of other sites, and what this site stores", keys: "",
        keywords: &["cookies", "connection", "encrypted", "storage", "permissions"], category: "Privacy", needs: Needs::Nothing },
    Command { action: Action::Trust, id: "trust", title: "View Warning Signs and Trust Ledger", description: "Show the signs on this page, and the sites whose protection was raised", keys: "",
        keywords: &["link", "guard", "phishing", "warnings", "lower", "raised", "site"], category: "Security", needs: Needs::Nothing },
    Command { action: Action::AuditLog, id: "audit-log", title: "View Audit Log", description: "Show what Aegis blocked, handed over or changed in this preset", keys: "",
        keywords: &["events", "record", "flight", "recorder"], category: "Security", needs: Needs::Nothing },
    Command { action: Action::BlockLists, id: "block-lists", title: "Get New Block Lists", description: "Ask easylist.to for newer lists of ads and trackers. Like any website, it sees your IP address", keys: "",
        keywords: &["easylist", "ads", "trackers", "filter"], category: "Privacy", needs: Needs::Memory },
    Command { action: Action::Updates, id: "updates", title: "Check for Updates", description: "Ask GitHub for a newer Aegis. Like any website, it sees your IP address", keys: "",
        keywords: &["version", "upgrade", "release"], category: "Aegis", needs: Needs::Nothing },
    Command { action: Action::About, id: "about", title: "About Aegis", description: "Show the version and who makes Aegis", keys: "",
        keywords: &["version", "kavryn", "author", "license"], category: "Aegis", needs: Needs::Nothing },
    Command { action: Action::Quit, id: "quit", title: "Close Window", description: "Close this window and all its tabs", keys: "Ctrl+Shift+W",
        keywords: &["exit", "quit"], category: "Window", needs: Needs::Nothing },
];
fn score(command: &Command, query: &str) -> u32 {
    let title = command.title.to_lowercase();
    let description = command.description.to_lowercase();
    let category = command.category.to_lowercase();
    let mut score = if title == query {
        100
    } else if title.starts_with(query) {
        50
    } else if title.contains(query) {
        30
    } else {
        0
    };
    if category == query {
        score += 40;
    }
    for token in query.split_whitespace() {
        let points = [
            (title.contains(token), 15),
            (category.contains(token), 12),
            (command.keywords.iter().any(|k| k.contains(token)), 8),
            (description.contains(token), 5),
        ]
        .iter()
        .filter_map(|(hit, points)| hit.then_some(points))
        .sum::<u32>();
        if points == 0 {
            return 0; // every word must match something
        }
        score += points;
    }
    score
}

/// Commands matching `query`, best first. An empty query lists them all.
pub fn search(query: &str, scope: Scope) -> Vec<&'static Command> {
    let query = query.trim().to_lowercase();
    let available = COMMANDS.iter().filter(|c| c.needs.met(scope));
    if query.is_empty() {
        return available.collect();
    }
    let mut ranked: Vec<_> = available
        .map(|c| (score(c, &query), c))
        .filter(|(score, _)| *score > 0)
        .collect();
    ranked.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    ranked.into_iter().map(|(_, c)| c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(preset: &str) -> Scope {
        let preset = Preset::startable(preset).unwrap();
        Scope {
            preset,
            keeps_data: !preset.uses_tor(),
            developer: true,
        }
    }

    fn found(query: &str, preset: &str) -> Vec<Action> {
        search(query, scope(preset))
            .iter()
            .map(|c| c.action)
            .collect()
    }

    #[test]
    fn ranks_by_relevance_and_needs_every_word() {
        assert_eq!(found("clean", "standard")[0], Action::CleanUrl);
        assert_eq!(found("  HSTS ", "standard")[0], Action::SiteXray);
        assert_eq!(found("purge cookies", "standard")[0], Action::SweepSites);
        assert_eq!(found("guarded", "standard")[0], Action::HandOver);
        assert_eq!(found("create cell", "standard")[0], Action::OpenCell);
        assert_eq!(found("audit log", "standard")[0], Action::AuditLog);
        assert_eq!(found("history", "standard")[0], Action::History);
        assert!(found("purge banana", "standard").is_empty());
        assert_eq!(found("", "standard").len(), COMMANDS.len());
    }

    #[test]
    fn commands_have_names_of_their_own() {
        for (index, command) in COMMANDS.iter().enumerate() {
            let rest = &COMMANDS[index + 1..];
            assert!(rest.iter().all(|c| c.id != command.id), "{}", command.id);
        }
    }

    #[test]
    fn windows_offer_only_what_they_can_do() {
        let banking = found("", "banking");
        for absent in [
            Action::CleanUrl,
            Action::SiteXray,
            Action::SweepSites,
            Action::HandOver,
            Action::Developer,
            Action::Source,
        ] {
            assert!(!banking.contains(&absent), "{absent:?}");
        }
        assert!(found("hsts", "banking").is_empty());
        let tor = found("", "research_tor");
        for absent in [Action::HandOver, Action::History, Action::Bookmark] {
            assert!(!tor.contains(&absent), "{absent:?}");
        }
        let off = Scope {
            developer: false,
            ..scope("standard")
        };
        assert!(
            search("", off)
                .iter()
                .all(|c| c.action != Action::Developer)
        );
    }
}
