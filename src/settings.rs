//! What the user can choose for a window. Each Cell has its own settings.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::links::KeepMap;
use crate::preset::Preset;
use crate::relay::{self, DEFAULT_RESOLVER};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    System,
    #[default]
    Dark,
    Light,
}

/// The colors of the window, each in a dark and a light form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Palette {
    #[default]
    Aegis,
    Midnight,
    Dusk,
    Forest,
    Ember,
}

impl Palette {
    pub const ALL: [(Self, &'static str); 5] = [
        (Self::Aegis, "Aegis"),
        (Self::Midnight, "Midnight"),
        (Self::Dusk, "Dusk"),
        (Self::Forest, "Forest"),
        (Self::Ember, "Ember"),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    Comfortable,
    #[default]
    Standard,
    Compact,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Motion {
    /// As "Animation effects" in the settings of Windows says.
    #[default]
    System,
    On,
    Off,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Startup {
    #[default]
    StartPage,
    /// The tabs that were open when the window closed.
    LastTabs,
    Home,
}

/// Name and address of search engines. `%s` stands for the words.
pub const SEARCH: [(&str, &str); 4] = [
    ("DuckDuckGo", "https://duckduckgo.com/html/?q=%s"),
    ("Startpage", "https://www.startpage.com/do/search?q=%s"),
    ("Mojeek", "https://www.mojeek.com/search?q=%s"),
    ("Brave Search", "https://search.brave.com/search?q=%s"),
];

/// Name and address of encrypted DNS servers.
pub const RESOLVERS: [(&str, &str); 3] = [
    ("Quad9", DEFAULT_RESOLVER),
    ("Cloudflare", "https://1.1.1.1/dns-query"),
    ("Quad9, without blocking", "https://9.9.9.10/dns-query"),
];

pub const ACCENTS: [(&str, [u8; 3]); 6] = [
    ("Sky", [0x38, 0xbd, 0xf8]),
    ("Indigo", [0x81, 0x8c, 0xf8]),
    ("Emerald", [0x34, 0xd3, 0x99]),
    ("Amber", [0xfb, 0xbf, 0x24]),
    ("Rose", [0xfb, 0x71, 0x85]),
    ("Slate", [0x94, 0xa3, 0xb8]),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub link_cleaner: bool,
    pub link_cleaner_keep: KeepMap,
    pub sweep_after_days: u32,
    pub sweep_keep: Vec<String>,
    /// Sites on which other sites may use cookies and storage.
    pub cross_site_cookies: Vec<String>,
    /// Stops requests for ads and tracking.
    pub block_ads: bool,
    /// Sites on which they are not stopped.
    pub ads_allowed: Vec<String>,
    /// The encrypted DNS server. Its address must be a number.
    pub dns_resolver: String,
    /// Which of the window's colors marks this Cell.
    pub cell_color: usize,
    /// Off until the user turns it on, because it contacts a server.
    pub check_updates: bool,

    pub theme: Theme,
    pub palette: Palette,
    pub accent: [u8; 3],
    /// Percent.
    pub text_size: u32,
    pub density: Density,
    pub motion: Motion,
    /// Tells pages that the user prefers dark colors, which they can see.
    pub dark_pages: bool,
    /// Percent, for new tabs.
    pub page_zoom: u32,
    /// `2026-12-24 14:05` instead of what Windows is set to.
    pub iso_dates: bool,

    pub startup: Startup,
    /// An address, or empty.
    pub home: String,
    pub bookmarks_bar: bool,
    pub start_presets: bool,
    pub start_recent: bool,
    pub start_bookmarks: bool,
    /// An address with `%s`, or empty for no searches.
    pub search: String,
    /// Offers known pages while an address is typed. Nothing is sent for it.
    pub suggestions: bool,
    /// Without a choice, every preset but Banking keeps a history.
    pub keep_history: Option<bool>,
    pub history_days: u32,
    pub forget_on_close: bool,
    /// Refuses unencrypted pages in Standard, as the stricter presets always do.
    pub https_only: bool,
    /// Turns off script engine speed-ups and WebAssembly.
    pub plain_scripts: bool,
    /// Zero keeps a notice until it is closed.
    pub notice_seconds: u32,
    pub downloads_dir: Option<PathBuf>,
    pub developer: bool,
    /// Commands whose shortcut the user changed. An empty text means none.
    pub shortcuts: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            link_cleaner: true,
            link_cleaner_keep: KeepMap::new(),
            sweep_after_days: 14,
            sweep_keep: Vec::new(),
            cross_site_cookies: Vec::new(),
            block_ads: true,
            ads_allowed: Vec::new(),
            dns_resolver: DEFAULT_RESOLVER.into(),
            cell_color: 0,
            check_updates: false,
            theme: Theme::default(),
            palette: Palette::default(),
            accent: ACCENTS[0].1,
            text_size: 100,
            density: Density::default(),
            motion: Motion::default(),
            dark_pages: false,
            page_zoom: 100,
            iso_dates: false,
            startup: Startup::default(),
            home: String::new(),
            bookmarks_bar: false,
            start_presets: true,
            start_recent: true,
            start_bookmarks: true,
            search: SEARCH[0].1.into(),
            suggestions: true,
            keep_history: None,
            history_days: 90,
            forget_on_close: false,
            https_only: false,
            plain_scripts: false,
            notice_seconds: 10,
            downloads_dir: None,
            developer: false,
            shortcuts: BTreeMap::new(),
        }
    }
}

/// The address that searches for `words`. `None` when `template` cannot do that.
pub fn search_url(template: &str, words: &str) -> Option<Url> {
    let words: String = url::form_urlencoded::byte_serialize(words.as_bytes()).collect();
    let (before, after) = template.trim().split_once("%s")?;
    let url = Url::parse(&format!("{before}{words}{after}")).ok()?;
    // The words must not decide which site gets them.
    let fixed = Url::parse(&format!("{before}x{after}")).ok()?;
    (url.scheme() == "https" && url.host_str()? == fixed.host_str()?).then_some(url)
}

impl Settings {
    pub fn keeps_history(&self, preset: &Preset) -> bool {
        self.keep_history.unwrap_or(!preset.is_banking())
    }

    /// Settings a file may not hold are put back to what works.
    pub fn repaired(mut self) -> Self {
        let usual = Self::default();
        self.text_size = self.text_size.clamp(80, 150);
        self.page_zoom = self.page_zoom.clamp(30, 300);
        self.sweep_after_days = self.sweep_after_days.clamp(1, 365);
        self.history_days = self.history_days.clamp(1, 3650);
        self.notice_seconds = self.notice_seconds.min(60);
        if !self.search.is_empty() && search_url(&self.search, "a").is_none() {
            self.search = usual.search;
        }
        if crate::engine::parse_address(&self.home, None).is_none() {
            self.home.clear();
        }
        for sites in [&mut self.cross_site_cookies, &mut self.ads_allowed] {
            sites.retain(|site| crate::engine::sites_in(site) == Ok(vec![site.clone()]));
        }
        if self.startup == Startup::Home && self.home.is_empty() {
            self.startup = usual.startup;
        }
        self
    }

    /// Reads settings that were exported. A wrong DNS server would keep every page
    /// from opening, so it is refused instead of repaired.
    pub fn import(text: &[u8]) -> Result<Self, String> {
        let known = serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(text)
            .map_err(|_| "This is not a settings file of Aegis.")?;
        if !known.contains_key("dns_resolver") || !known.contains_key("link_cleaner") {
            return Err("This is not a settings file of Aegis.".into());
        }
        let settings: Self = serde_json::from_slice(text)
            .map_err(|e| format!("The settings could not be read: {e}"))?;
        relay::resolver(&settings.dns_resolver).map_err(|e| e.to_string())?;
        Ok(settings.repaired())
    }

    /// Changes from `old` that matter for protection, in words. They are recorded, and
    /// the user is asked about them before an import.
    pub fn protection_changes(&self, old: &Self) -> Vec<String> {
        let mut changes = Vec::new();
        let mut switch = |name: &str, new: bool, old: bool| {
            if new != old {
                changes.push(format!("{name} {}", if new { "on" } else { "off" }));
            }
        };
        switch("Link Cleaner", self.link_cleaner, old.link_cleaner);
        switch("Ad blocker", self.block_ads, old.block_ads);
        switch("HTTPS only", self.https_only, old.https_only);
        switch("Plain script engine", self.plain_scripts, old.plain_scripts);
        switch(
            "Forgetting on closing",
            self.forget_on_close,
            old.forget_on_close,
        );
        switch("Developer tools", self.developer, old.developer);
        switch("Update checks", self.check_updates, old.check_updates);
        if self.keep_history != old.keep_history {
            changes.push("History setting changed".into());
        }
        for (what, new, old) in [
            (
                "Cookies of other sites",
                &self.cross_site_cookies,
                &old.cross_site_cookies,
            ),
            ("Ads and trackers", &self.ads_allowed, &old.ads_allowed),
        ] {
            for (from, other, word) in [(new, old, "allowed"), (old, new, "blocked")] {
                for site in from.iter().filter(|site| !other.contains(site)) {
                    changes.push(format!("{what} {word} on {site}"));
                }
            }
        }
        if self.dns_resolver != old.dns_resolver {
            changes.push(format!("DNS server {}", self.dns_resolver));
        }
        changes
    }

    /// Whether a change from `old` waits for the next start of the window.
    pub fn needs_restart(&self, old: &Self) -> bool {
        self.dns_resolver != old.dns_resolver
            || self.https_only != old.https_only
            || self.plain_scripts != old.plain_scripts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_go_to_the_chosen_site_only() {
        for (_, template) in SEARCH {
            let url = search_url(template, "a b&c=d#e").unwrap();
            assert!(url.as_str().ends_with("=a+b%26c%3Dd%23e"), "{url}");
        }
        for bad in [
            "",
            "https://a.example/?q=",
            "http://a.example/?q=%s",
            "https://%s/",
            "https://a.example%s/",
            "https://%s.example/",
            "javascript:%s",
        ] {
            assert_eq!(search_url(bad, "evil.test"), None, "{bad}");
        }
    }

    #[test]
    fn imported_settings_are_checked() {
        let mut settings = Settings {
            text_size: 5000,
            home: "javascript:alert(1)".into(),
            cross_site_cookies: vec!["a.example".into(), "x y".into(), "www.b.example".into()],
            ads_allowed: vec!["https://a.example".into(), "b.example".into()],
            startup: Startup::Home,
            search: "http://a.example/%s".into(),
            ..Settings::default()
        };
        let text = |s: &Settings| serde_json::to_vec(s).unwrap();
        let read = Settings::import(&text(&settings)).unwrap();
        assert_eq!(read.text_size, 150);
        assert_eq!((read.home.as_str(), read.startup), ("", Startup::StartPage));
        assert_eq!(read.search, SEARCH[0].1);
        assert_eq!(read.cross_site_cookies, ["a.example"]);
        assert_eq!(read.ads_allowed, ["b.example"]);
        settings.dns_resolver = "https://dns.example/dns-query".into();
        assert!(Settings::import(&text(&settings)).is_err());
        assert!(Settings::import(b"{}").is_err());
        assert!(Settings::import(b"[1]").is_err());
        // Files of older versions lack most settings.
        let old = br#"{"link_cleaner": false, "dns_resolver": "https://9.9.9.9/dns-query"}"#;
        let old = Settings::import(old).unwrap();
        assert!(!old.link_cleaner && old.block_ads);
    }

    #[test]
    fn banking_keeps_no_history_unless_the_user_wants_it() {
        let banking = Preset::startable("banking").unwrap();
        let mut settings = Settings::default();
        assert!(!settings.keeps_history(banking));
        assert!(settings.keeps_history(Preset::startable("standard").unwrap()));
        settings.keep_history = Some(true);
        assert!(settings.keeps_history(banking));
    }

    #[test]
    fn changes_of_protection_are_named() {
        let old = Settings {
            cross_site_cookies: vec!["a.example".into()],
            ..Settings::default()
        };
        let new = Settings {
            https_only: true,
            cross_site_cookies: vec!["b.example".into()],
            text_size: 120,
            ..old.clone()
        };
        assert_eq!(
            new.protection_changes(&old),
            [
                "HTTPS only on",
                "Cookies of other sites allowed on b.example",
                "Cookies of other sites blocked on a.example"
            ]
        );
        assert!(new.needs_restart(&old) && !old.needs_restart(&old));
    }
}
