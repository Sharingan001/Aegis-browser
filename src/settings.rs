//! What the user can choose for a window. Each Cell has its own settings.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::address::search_url;
use crate::links::KeepMap;
use crate::relay::{self, DEFAULT_RESOLVER};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
}

impl Theme {
    /// Whether this means dark. `system` tells whether Windows is dark.
    pub fn is_dark(self, system: bool) -> bool {
        match self {
            Self::System => system,
            Self::Dark => true,
            Self::Light => false,
        }
    }
}

/// The colors of the window, each in a dark and a light form. Files keep the names that
/// they had before 0.9.0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Palette {
    #[default]
    Black,
    Ash,
    #[serde(rename = "aegis")]
    Graphite,
    #[serde(rename = "midnight")]
    Carbon,
    #[serde(rename = "dusk")]
    Gunmetal,
    #[serde(rename = "forest")]
    Moss,
    #[serde(rename = "ember")]
    Stone,
}

impl Palette {
    pub const ALL: [(Self, &'static str); 7] = [
        (Self::Black, "Black"),
        (Self::Ash, "Ash"),
        (Self::Graphite, "Graphite"),
        (Self::Carbon, "Carbon"),
        (Self::Gunmetal, "Gunmetal"),
        (Self::Moss, "Moss"),
        (Self::Stone, "Stone"),
    ];
}

/// How wide a tab may get.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabWidth {
    Narrow,
    #[default]
    Standard,
    Wide,
}

/// What lies behind the start page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Background {
    #[default]
    Plain,
    Lines,
    /// A copy of the user's picture, in the folder of the window.
    Picture,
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
    /// As "Animation effects" or "Transparency effects" in the settings of Windows says.
    #[default]
    System,
    On,
    Off,
}

impl Motion {
    /// `windows` is what Windows says.
    pub fn is_on(self, windows: bool) -> bool {
        match self {
            Self::System => windows,
            Self::On => true,
            Self::Off => false,
        }
    }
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

pub const ACCENTS: [(&str, [u8; 3]); 8] = [
    ("Ice", [0xbe, 0xe2, 0xf6]),
    ("Shield", SHIELD),
    ("Steel", STEEL),
    ("Sage", [0x8f, 0xbf, 0x9f]),
    ("Sand", [0xd6, 0xb3, 0x74]),
    ("Clay", [0xd9, 0x92, 0x82]),
    ("Sky", BEFORE),
    ("Silver", [0xb6, 0xb9, 0xbf]),
];
/// The usual accent before 0.25.0.
const SHIELD: [u8; 3] = [0x86, 0xbc, 0xd6];
/// The usual accent before 0.23.0.
const STEEL: [u8; 3] = [0x8c, 0xb1, 0xd2];
/// The usual accent before 0.9.0.
const BEFORE: [u8; 3] = [0x38, 0xbd, 0xf8];

/// Fonts for the window, with their ordinary and their strong file.
pub const FONTS: [(&str, &str, &str); 6] = [
    // Windows 10 lacks it and shows the next one.
    ("Segoe UI Variable", "SegUIVar.ttf", "SegUIVar.ttf"),
    (SEGOE, "segoeui.ttf", "seguisb.ttf"),
    ("Calibri", "calibri.ttf", "calibrib.ttf"),
    ("Verdana", "verdana.ttf", "verdanab.ttf"),
    ("Tahoma", "tahoma.ttf", "tahomabd.ttf"),
    ("Arial", "arial.ttf", "arialbd.ttf"),
];

/// The usual font before 0.25.0.
const SEGOE: &str = "Segoe UI";

/// Parts of the engine that Servo has not finished. Name, title, and what to expect.
pub const EXPERIMENTS: [(&str, &str, &str); 1] = [(
    "mathml",
    "Formulas",
    "Shows MathML formulas. Only simple ones look right.",
)];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Counts changes of the usual look. Files before 0.9.0 lack it, those before 0.15.0 have 1,
    /// those before 0.23.0 have 2, those before 0.24.0 have 3, and those before 0.25.0 have 4.
    #[serde(default)]
    pub look: u32,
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
    /// Sites that may reach this computer and its network.
    pub near_allowed: Vec<String>,
    /// Pages may ask for the camera. Otherwise they are refused without a question.
    pub camera_asks: bool,
    /// Sites that see through the camera without a question.
    pub camera_allowed: Vec<String>,
    /// The encrypted DNS server. Its address must be a number.
    pub dns_resolver: String,
    /// Which of the window's colors marks this Cell.
    pub cell_color: usize,
    /// It contacts a server, so the user is told the first time (`update::turn`).
    pub check_updates: bool,
    /// For newer block lists. Off until the user turns it on.
    pub renew_lists: bool,

    pub theme: Theme,
    pub palette: Palette,
    pub accent: [u8; 3],
    /// Percent.
    pub text_size: u32,
    /// One of `FONTS`.
    pub font: String,
    pub density: Density,
    pub motion: Motion,
    /// Whether menus and panels let the page shine through.
    pub glass: Motion,
    pub tab_width: TabWidth,
    /// Tabs lie above the page. Otherwise they stand beside it, but in small windows they never do.
    pub tabs_above: bool,
    /// The column of tabs beside the page shows only icons.
    pub small_column: bool,
    pub home_button: bool,
    /// Shows the icons of the sidebar also while it is closed.
    pub side_rail: bool,
    /// The part of the sidebar that is open, or empty.
    pub sidebar: String,
    /// Which colors pages are asked for. They can see the choice.
    pub page_theme: Theme,
    /// Only read, from files before 0.15.0.
    #[serde(skip_serializing)]
    pub dark_pages: bool,
    /// Percent, for new tabs.
    pub page_zoom: u32,
    /// Default text size of pages, in CSS pixels.
    pub page_text: u32,
    /// `2026-12-24 14:05` instead of what Windows is set to.
    pub iso_dates: bool,

    pub startup: Startup,
    /// An address, or empty.
    pub home: String,
    pub bookmarks_bar: bool,
    pub start_tiles: bool,
    pub start_presets: bool,
    pub start_recent: bool,
    pub start_bookmarks: bool,
    pub start_clock: bool,
    pub start_background: Background,
    /// New tabs open beside the one in front, not at the end.
    pub tabs_beside: bool,
    /// Links that open a new tab bring it to the front.
    pub links_front: bool,
    /// A tab that nobody looked at for so many minutes gives its memory back. Zero for never.
    pub rest_tabs: u32,
    /// Asks before several tabs close at once.
    pub ask_close: bool,
    /// The window closes with its last tab.
    pub last_tab_closes: bool,
    /// An address with `%s`, or empty for no searches.
    pub search: String,
    /// Offers known pages while an address is typed. Nothing is sent for it.
    pub suggestions: bool,
    /// Off, the address bar shows only the site until the user clicks it.
    pub full_address: bool,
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
    pub ask_folder: bool,
    /// Opens the list when a download starts.
    pub show_downloads: bool,
    /// Says when a download has ended.
    pub tell_downloads: bool,
    /// Keeps parts of pages in memory, to show them again faster.
    pub cache: bool,
    /// Names from `EXPERIMENTS` that are on.
    pub experiments: Vec<String>,
    pub developer: bool,
    /// Commands whose shortcut the user changed. An empty text means none.
    pub shortcuts: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            look: 5,
            link_cleaner: true,
            link_cleaner_keep: KeepMap::new(),
            sweep_after_days: 14,
            sweep_keep: Vec::new(),
            cross_site_cookies: Vec::new(),
            block_ads: true,
            ads_allowed: Vec::new(),
            near_allowed: Vec::new(),
            camera_asks: true,
            camera_allowed: Vec::new(),
            dns_resolver: DEFAULT_RESOLVER.into(),
            cell_color: 0,
            check_updates: true,
            renew_lists: false,
            theme: Theme::Dark,
            palette: Palette::default(),
            accent: ACCENTS[0].1,
            text_size: 100,
            font: FONTS[0].0.into(),
            density: Density::default(),
            motion: Motion::default(),
            glass: Motion::On,
            tab_width: TabWidth::default(),
            tabs_above: true,
            small_column: false,
            home_button: false,
            side_rail: true,
            sidebar: String::new(),
            page_theme: Theme::default(),
            dark_pages: false,
            page_zoom: 100,
            page_text: 16,
            iso_dates: false,
            startup: Startup::default(),
            home: String::new(),
            bookmarks_bar: false,
            start_tiles: true,
            start_presets: true,
            start_recent: true,
            start_bookmarks: false,
            start_clock: false,
            start_background: Background::default(),
            tabs_beside: false,
            links_front: false,
            rest_tabs: 60,
            ask_close: false,
            last_tab_closes: true,
            search: SEARCH[0].1.into(),
            suggestions: true,
            full_address: true,
            keep_history: None,
            history_days: 90,
            forget_on_close: false,
            https_only: false,
            plain_scripts: false,
            notice_seconds: 10,
            downloads_dir: None,
            ask_folder: false,
            show_downloads: true,
            tell_downloads: true,
            cache: true,
            experiments: Vec::new(),
            developer: false,
            shortcuts: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// Settings a file may not hold are put back to what works.
    pub fn repaired(mut self) -> Self {
        let usual = Self::default();
        if self.look == 0 && self.accent == BEFORE {
            self.accent = usual.accent;
        }
        if self.look < 2 {
            // Every window was dark until the user chose, so the file does not tell a choice.
            if self.theme == Theme::Dark {
                self.theme = Theme::System;
            }
            if std::mem::take(&mut self.dark_pages) {
                self.page_theme = Theme::Dark;
            }
        }
        if self.look < 3 {
            // What was usual then is in every file, so it does not tell a choice either.
            if self.palette == Palette::Graphite {
                self.palette = usual.palette;
            }
            if self.accent == STEEL {
                self.accent = usual.accent;
            }
        }
        if self.look < 4 {
            // Bookmarks were usual on the start page, and no checks, so these tell no choice.
            self.start_bookmarks = usual.start_bookmarks;
            self.check_updates = usual.check_updates;
        }
        if self.look < 5 {
            // The window was gray and followed Windows until the user chose.
            if self.palette == Palette::Ash {
                self.palette = usual.palette;
            }
            if self.accent == SHIELD {
                self.accent = usual.accent;
            }
            if self.theme == Theme::System {
                self.theme = usual.theme;
            }
            if self.font == SEGOE {
                self.font = usual.font.clone();
            }
            self.home_button = usual.home_button;
        }
        self.look = usual.look;
        if FONTS.iter().all(|(name, ..)| *name != self.font) {
            self.font = usual.font;
        }
        self.experiments
            .retain(|on| EXPERIMENTS.iter().any(|(name, ..)| name == on));
        self.text_size = self.text_size.clamp(80, 150);
        self.page_zoom = self.page_zoom.clamp(30, 300);
        self.page_text = self.page_text.clamp(9, 32);
        self.sweep_after_days = self.sweep_after_days.clamp(1, 365);
        self.history_days = self.history_days.clamp(1, 3650);
        self.notice_seconds = self.notice_seconds.min(60);
        self.rest_tabs = self.rest_tabs.min(1440);
        if !self.search.is_empty() && search_url(&self.search, "a").is_none() {
            self.search = usual.search;
        }
        if crate::address::parse_address(&self.home, None).is_none() {
            self.home.clear();
        }
        for sites in [
            &mut self.cross_site_cookies,
            &mut self.ads_allowed,
            &mut self.near_allowed,
            &mut self.camera_allowed,
        ] {
            sites.retain(|site| crate::address::sites_in(site) == Ok(vec![site.clone()]));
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
        switch("New block lists", self.renew_lists, old.renew_lists);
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
            ("Your network", &self.near_allowed, &old.near_allowed),
        ] {
            for (from, other, word) in [(new, old, "allowed"), (old, new, "blocked")] {
                for site in from.iter().filter(|site| !other.contains(site)) {
                    changes.push(format!("{what} {word} on {site}"));
                }
            }
        }
        for (name, title, _) in EXPERIMENTS {
            let has = |s: &Self| s.experiments.iter().any(|on| on == name);
            if has(self) != has(old) {
                let word = if has(self) { "on" } else { "off" };
                changes.push(format!("Experiment \"{title}\" {word}"));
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
            || self.page_text != old.page_text
            || self.experiments != old.experiments
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preset::Preset;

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
    fn older_files_get_the_new_look_unless_the_user_chose_one() {
        let read = |text: &str| serde_json::from_str::<Settings>(text).unwrap().repaired();
        let old = read(r#"{"accent": [56, 189, 248], "palette": "aegis"}"#);
        assert_eq!((old.accent, old.palette), (ACCENTS[0].1, Palette::Black));
        let old = read(r#"{"look": 2, "palette": "aegis", "accent": [140, 177, 210]}"#);
        assert_eq!((old.accent, old.palette), (ACCENTS[0].1, Palette::Black));
        let old = r#"{"look": 4, "palette": "Ash", "accent": [134, 188, 214], "theme": "system", "font": "Segoe UI"}"#;
        let old = read(old);
        assert_eq!((old.accent, old.palette), (ACCENTS[0].1, Palette::Black));
        assert_eq!((old.theme, old.font.as_str()), (Theme::Dark, FONTS[0].0));
        // Chosen again since then, all of it stays.
        let again = r#"{"look": 5, "palette": "Ash", "accent": [134, 188, 214], "theme": "system", "font": "Segoe UI"}"#;
        let again = read(again);
        assert_eq!((again.accent, again.palette), (SHIELD, Palette::Ash));
        assert_eq!((again.theme, again.font.as_str()), (Theme::System, SEGOE));
        let chosen = read(r#"{"look": 3, "palette": "aegis", "accent": [140, 177, 210]}"#);
        assert_eq!((chosen.accent, chosen.palette), (STEEL, Palette::Graphite));
        assert_eq!(
            read(r#"{"look": 2, "palette": "dusk"}"#).palette,
            Palette::Gunmetal
        );
        assert_eq!(read(r#"{"accent": [1, 2, 3]}"#).accent, [1, 2, 3]);
        // Chosen again since then, it stays.
        assert_eq!(
            read(r#"{"accent": [56, 189, 248], "look": 1}"#).accent,
            BEFORE
        );
        assert_eq!(read(r#"{"palette": "ember"}"#).palette, Palette::Stone);
        for (file, on) in [
            (r#"{"look": 3, "start_bookmarks": true}"#, false),
            (r#"{"look": 4, "start_bookmarks": true}"#, true),
        ] {
            assert_eq!(read(file).start_bookmarks, on, "{file}");
        }
        // The window is dark and pages follow Windows, unless the user chose something else.
        for (file, window, pages) in [
            (
                r#"{"look": 1, "theme": "dark", "dark_pages": false}"#,
                Theme::Dark,
                Theme::System,
            ),
            (
                r#"{"look": 1, "theme": "light", "dark_pages": true}"#,
                Theme::Light,
                Theme::Dark,
            ),
            (
                r#"{"look": 2, "theme": "dark", "page_theme": "light"}"#,
                Theme::Dark,
                Theme::Light,
            ),
        ] {
            let read = read(file);
            assert_eq!((read.theme, read.page_theme), (window, pages), "{file}");
            // Saving and reading again changes nothing.
            let again = serde_json::from_slice::<Settings>(&serde_json::to_vec(&read).unwrap());
            assert_eq!(again.unwrap().repaired(), read);
        }
        let odd =
            read(r#"{"font": "../x", "experiments": ["mathml", "animations"], "page_text": 900}"#);
        assert_eq!(odd.font, FONTS[0].0);
        assert_eq!(odd.experiments, ["mathml"]);
        assert_eq!(odd.page_text, 32);
    }

    #[test]
    fn banking_keeps_no_history_unless_the_user_wants_it() {
        let banking = Preset::startable("banking").unwrap();
        let mut settings = Settings::default();
        assert!(!banking.keeps_history(&settings));
        assert!(
            Preset::startable("standard")
                .unwrap()
                .keeps_history(&settings)
        );
        settings.keep_history = Some(true);
        assert!(banking.keeps_history(&settings));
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
