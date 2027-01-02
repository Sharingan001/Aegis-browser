//! Runs the Servo engine under the rules of a Cell's preset. The window (or a test) owns the
//! tabs and reacts to [`Event`]s; every rule is applied here, below the window.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::io;
use std::mem;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use arti_client::config::{CfgPath, TorClientConfigBuilder};
use content_security_policy::Destination;
use http::{HeaderMap, HeaderValue, Method, StatusCode};
use serde_json::{Value, json};
use servo::user_contents::UserStyleSheet;
use servo::{
    AuthenticationRequest, ClipboardDelegate, ConsoleLogLevel, CookieSource,
    CreateNewWebViewRequest, DeviceIntRect, DevicePoint, EmbedderControl, EmbedderControlId,
    EventLoopWaker, InputMethodType, JSValue, LoadStatus, NavigationRequest, Opts,
    PermissionRequest, PrefValue, Preferences, RenderingContext, ScreenGeometry, Servo,
    ServoBuilder, ServoDelegate, StorageType, StringRequest, Theme, UserContentManager, UserScript,
    WebResourceLoad, WebResourceRequest, WebResourceResponse, WebView, WebViewBuilder,
    WebViewDelegate, WebViewId,
};
use url::Url;

use crate::address::{site_of, sites_in};
use crate::blocker;
use crate::bookmarks;
use crate::camera::{self, Fault};
use crate::cell::{self, Cell as Compartment, Kind};
use crate::diagnostics::{self, CookieInfo, Diagnostics, Element, Elements, Inspection};
use crate::downloads::{self, Fetch, Progress, Record, Saved};
use crate::handoff::{self, Arrival, Outcome};
use crate::ledger::{Change, Finding as Sign, Ledger, Level};
use crate::linkguard;
use crate::links;
use crate::preset::{Preset, Surface};
use crate::profile::{Profile, stale_sites};
use crate::relay::{self, Exit, Place, Route};
use crate::settings::Settings;
use crate::system::{animations, now};
use crate::update::{self, Turn, Update};
use crate::xray::{self, Finding};

/// Something the window has to show or decide.
pub enum Event {
    /// A page has new content to draw.
    Redraw,
    /// A tab's title, address or loading state changed.
    Changed,
    /// A page opened a new tab.
    Opened(WebView),
    Closed(WebView),
    /// A page wants to save a file. Nothing is requested until the user agrees.
    OfferDownload(Url),
    Permission(WebView, PermissionRequest),
    Control(WebView, EmbedderControl),
    HideControl(EmbedderControlId),
    /// A site asks for a name and password (HTTP authentication).
    SignIn(WebView, AuthenticationRequest),
    /// A page wants the whole screen, or gives it back.
    FullScreen(WebView, bool),
    /// A tab has another icon.
    Icon(WebView),
    /// Which match is shown, and how many there are.
    Found(WebView, usize, usize),
    /// A page answered [`Engine::inspect`].
    Inspected(WebViewId, Box<Inspection>),
    /// A page answered [`Engine::elements`], [`Engine::element`] or [`Engine::source`].
    Elements(WebViewId, Box<Elements>),
    /// A page answered [`Engine::picture`].
    Picture(Result<image::RgbaImage, String>),
    Element(WebViewId, Option<Box<Element>>),
    Source(WebViewId, String),
    /// A page answered [`Engine::may_rest`]: it can load again without losing anything.
    Rests(WebViewId),
    Notice(String),
    Downloaded(usize, Result<Saved, String>),
    Xray(Url, Result<Vec<Finding>, String>),
    /// Another window hands over a page. Give it to [`Engine::receive`].
    Arrived(Arrival),
    /// How handing a page to another window ended.
    HandedOff(Compartment, Outcome),
    /// Link Guard stopped a page, or found more signs on one that is open.
    Warning(Warning),
    /// A site of the internet wanted to reach a host on this computer or in its network, and was
    /// stopped. Its name is in [`Settings::near_allowed`] once the user allows it.
    Near(WebView, String, String),
    /// A page of this site wants to see through the camera. Give the answer to
    /// [`Engine::answer_camera`]. The page waits, and the camera is off.
    Camera(WebView, String),
    /// A page wants to put a command on the clipboard. [`Engine::copy`] allows it.
    Command(WebView, String, Sign),
    /// Whether there is a newer release.
    UpdateChecked(Result<Option<Update>, String>),
    /// The same, but the user did not ask now.
    UpdateLooked(Result<Option<Update>, String>),
    /// The installer of a newer release was saved, and is the one that was signed.
    UpdateReady(Result<PathBuf, String>),
}

pub struct Warning {
    pub webview: WebView,
    pub url: Url,
    pub signs: Vec<Sign>,
    pub level: Level,
    /// The page is open already. Otherwise nothing was requested from its site.
    pub open: bool,
    /// A form was stopped, so going on means sending it again.
    pub form: bool,
}

/// What Link Guard knows about the page in a tab.
#[derive(Default)]
struct Watch {
    site: String,
    signs: Vec<Sign>,
    /// Signs of the page on its way, until it takes the place of this one.
    coming: Option<Vec<Sign>>,
    password: bool,
    /// The user was asked about the first password on this site.
    asked: bool,
    /// The last page asked for was stopped. Servo goes on calling it loading.
    halted: bool,
    /// The highest level the user was told about since the page opened.
    told: Level,
    /// Links whose text names another site.
    links: Vec<(Url, Sign)>,
    /// The sign of a link that Link Cleaner is just forwarding.
    forwarded: Option<(Url, Sign)>,
    /// The page on its way. Its first requests can come before the engine says it is there.
    next: Option<Url>,
    /// Hosts of ads and trackers, and a number for each address stopped there. The engine can
    /// ask for one twice, first in advance.
    blocked: BTreeMap<String, HashSet<u64>>,
    /// The page is the answer to a form that was sent. Asking for its address again would show
    /// something else.
    sent: bool,
}

impl Watch {
    fn all_signs(&self, url: &Url, ledger: &Ledger) -> Vec<Sign> {
        let mut signs = self.signs.clone();
        if self.password && linkguard::covers(url) {
            let known = ledger.passwords.contains(&linkguard::password_place(url));
            signs.extend(linkguard::check_password(url, &self.signs, known));
        }
        signs
    }
}

/// Returns the page's text, and the address and text of links that look like
/// addresses. The page can falsify it, so it may only add signs.
const LOOK: &str = r"JSON.stringify([
    (document.body?.innerText ?? '').slice(0, 100000),
    Array.from(document.links)
        .map((a) => [a.href, a.textContent.trim()])
        .filter(([, text]) => text.length < 300 && /^(https?:\/\/)?([\w-]+\.)+[a-z]{2,}([\/?#:]\S*)?$/i.test(text))
        .slice(0, 200),
])";

/// Selects the next match and scrolls to it. The engine has no search of its own, so this
/// goes through the texts of the page. Matches that cross from one text to another are not
/// found. shortcut: use the engine's search when Servo has one.
const FIND: &str = r"((words, back) => {
    const found = [];
    if (words && document.body) {
        const wanted = words.toLowerCase();
        const texts = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
        while (texts.nextNode() && found.length < 5000) {
            const node = texts.currentNode, parent = node.parentElement;
            if (!parent || /^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|TEXTAREA)$/.test(parent.tagName)) continue;
            const text = node.data.toLowerCase();
            if (text.length !== node.data.length || !text.includes(wanted)) continue;
            const area = parent.getBoundingClientRect();
            if (!area.width && !area.height) continue;
            for (let at = text.indexOf(wanted); at >= 0; at = text.indexOf(wanted, at + wanted.length))
                found.push([node, at]);
        }
    }
    const selection = getSelection();
    if (!found.length) { selection.removeAllRanges(); return [0, 0]; }
    let current = found.findIndex(([node, at]) => node === selection.anchorNode && at === selection.anchorOffset);
    if (back === null) current = Math.max(current, 0);
    else if (back) current = (current <= 0 ? found.length : current) - 1;
    else current = (current + 1) % found.length;
    const [node, at] = found[current];
    selection.setBaseAndExtent(node, at, node, at + words.length);
    const area = node.parentElement.getBoundingClientRect();
    if (area.top < 0 || area.bottom > innerHeight) node.parentElement.scrollIntoView({ block: 'center' });
    return [current + 1, found.length];
})";

/// Asks a page for the classes and ids it uses, if it has more or fewer elements than the last
/// time, and whether it threw the styles of [`HIDE`] away. Then hides what the rules describe by
/// its words, which CSS cannot. `blocker::steps` makes them. Where `looks` is false, it asks only
/// about the styles: YouTube has more than 10,000 elements.
const NAMES: &str = r"((known, rules, looks) => {
    const count = looks ? document.getElementsByTagName('*').length : known;
    const hides = document.adoptedStyleSheets.some((s) =>
        s.cssRules[0]?.selectorText === 'aegis-hidden');
    const classes = new Set(), ids = new Set();
    if (count !== known) {
        for (const e of document.querySelectorAll('[class], [id]')) {
            e.classList.forEach((name) => classes.add(name));
            const id = e.getAttribute('id');
            if (id) ids.add(id);
        }
        const steps = {
            find: (e, css) => e.querySelectorAll(css[0] === '>' ? ':scope ' + css : css),
            is: (e, css) => e.matches(css) ? [e] : [],
            text: (e, wanted) => {
                const pattern = /^\/(.*)\/([a-z]*)$/.exec(wanted);
                const text = e.textContent;
                return (pattern ? new RegExp(pattern[1], pattern[2]).test(text)
                    : text.includes(wanted)) ? [e] : [];
            },
            has: (e, inside) => follow(e, inside).length ? [e] : [],
        };
        const follow = (start, rule) => rule.reduce(
            (found, [step, what]) => found.flatMap((e) => [...steps[step](e, what)]), [start]);
        for (const rule of rules) {
            try {
                for (const e of follow(document, rule)) {
                    e.style.setProperty('display', 'none', 'important');
                }
            } catch {}
        }
    }
    return JSON.stringify(
        [count, hides, [...classes].slice(0, 20000), [...ids].slice(0, 20000)]);
})";

/// Hides elements. The rules of the page about its own styles do not apply to this one. Its
/// first rule is only a mark, to find it again.
const HIDE: &str = r"((css) => {
    const sheet = new CSSStyleSheet();
    sheet.replaceSync('aegis-hidden{display:none}' + css);
    const others = document.adoptedStyleSheets.filter((s) =>
        s.cssRules[0]?.selectorText !== 'aegis-hidden');
    document.adoptedStyleSheets = [...others, sheet];
})";

/// How long to wait before a page is asked again, from the moment it has a body. The last one
/// repeats: a long page gets new ads as long as it is read (D-078). A page at rest is not asked.
const ASK_AGAIN: [Duration; 5] = [
    Duration::from_millis(300),
    Duration::from_millis(700),
    Duration::from_secs(1),
    Duration::from_secs(1),
    Duration::from_secs(2),
];

/// A page on which the places of ads are hidden.
struct Hiding {
    webview: WebView,
    url: Url,
    /// When it is asked for its names.
    next: Instant,
    /// How often it was.
    round: usize,
    /// How many elements it had then.
    count: usize,
    /// Whether it drew something since the last question. A page at rest is not asked.
    moves: bool,
    hidden: HashSet<String>,
    /// All of `hidden` as CSS.
    css: String,
    /// Whether the page does not have `css` yet.
    waits: bool,
    /// Those of `hidden` that need more than CSS.
    rules: Vec<Value>,
    /// Whether the lists look at its names.
    names: bool,
}

impl Hiding {
    fn hide(&mut self, selectors: HashSet<String>) {
        for selector in selectors {
            if self.hidden.contains(&selector) {
                continue;
            }
            if blocker::needs_more(&selector) {
                self.rules.extend(blocker::steps(&selector));
            } else {
                self.css += &format!("{selector}{{display:none!important}}\n");
                self.waits = true;
            }
            self.hidden.insert(selector);
        }
    }
}

/// What a worker thread sends back. Events can hold tabs, which must stay on the
/// main thread, so workers have a type of their own.
enum Finished {
    Download(usize, Result<Saved, String>),
    Xray(Url, Result<Vec<Finding>, String>),
    Arrived(Arrival),
    HandedOff(Compartment, String, Outcome),
    Network(relay::News),
    /// Where the name of this host leads is known now, or cannot be found out (`false`).
    Looked(String, bool),
    /// Boxed, because it is much larger than the others.
    Answer(Box<net::Answer>),
    UpdateChecked(Result<Option<Update>, String>),
    UpdateLooked(Result<Option<Update>, String>),
    UpdateReady(Result<PathBuf, String>),
    /// Whether the user asked, and whether a list was new.
    Lists(bool, Result<bool, String>),
    Camera(camera::News),
}

const MAX_DOWNLOADS: usize = 1_000;
/// For each page, and for each of its hosts.
const MAX_BLOCKED_HOSTS: usize = 200;
const MAX_BLOCKED: usize = 5_000;

/// How many entries pages may cause in the audit log each minute, so that no
/// page can fill the disk or bury an entry the user looks for.
const PAGE_ENTRIES: u32 = 20;

pub struct Config {
    pub cell: Compartment,
    pub profile: Profile,
    pub waker: Box<dyn EventLoopWaker>,
    pub context: Rc<dyn RenderingContext>,
    /// Who may vouch for the encrypted DNS server.
    pub dns_roots: rustls::RootCertStore,
    /// How to reach Tor. The folders are filled in here.
    pub tor: TorClientConfigBuilder,
    /// Host names the engine resolves when it connects without the relay. Set by
    /// the tests only, to show that it never does.
    pub host_file: Option<PathBuf>,
    /// A file with the only certificates that count for pages. Set by the tests only.
    pub certificates: Option<PathBuf>,
    /// An address of this computer that counts as the internet. Set by the tests only.
    pub counts_as_internet: Option<IpAddr>,
    /// Those of this computer. The tests bring some of their own.
    pub cameras: Arc<dyn camera::Cameras>,
}

/// A request that waits, and the tab it is for.
type Held = (Option<WebView>, WebResourceLoad);

/// How many names may wait for the DNS server. A page can make up any number of them.
const MAX_WAITING: usize = 256;

/// State the engine's callbacks need.
struct Rules {
    exit: Exit,
    /// For answers that come from other threads.
    sender: Sender<Finished>,
    waker: Box<dyn EventLoopWaker>,
    /// Requests that wait until it is known where the name of their host leads.
    held: RefCell<HashMap<String, Vec<Held>>>,
    /// Sites the user was asked about because they wanted to reach the network. Once is enough.
    near_asked: RefCell<HashSet<String>>,
    camera: RefCell<camera::Gate<WebViewId, WebResourceLoad>>,
    /// Questions for the camera from pages that are not in the address bar yet.
    early: RefCell<Vec<(WebView, WebResourceLoad)>>,
    cell: Compartment,
    preset: &'static Preset,
    profile: RefCell<Profile>,
    context: Rc<dyn RenderingContext>,
    events: RefCell<Vec<Event>>,
    wanted: RefCell<Vec<Wanted>>,
    /// Tabs that were sent to an address. They still look empty until the page arrives.
    used: RefCell<HashSet<WebViewId>>,
    /// The current minute, and how many entries pages caused in it.
    page_entries: Cell<(u64, u32)>,
    watches: RefCell<HashMap<WebViewId, Watch>>,
    /// Tabs whose page has to be looked at.
    looks: RefCell<Vec<WebView>>,
    /// Tabs whose page has been asked and has not answered. A script that kept its
    /// own tab would keep the engine from closing.
    looking: RefCell<Vec<WebView>>,
    hiding: RefCell<Vec<Hiding>>,
    /// Tabs whose page has ended, and its address. The engine then loads a page of its own for
    /// the same address, without a request.
    crashed: RefCell<HashMap<WebViewId, Option<Url>>>,
    /// Sites the user went on to in this session, before or after they opened,
    /// and the level they accepted.
    accepted: RefCell<HashMap<(String, bool), Level>>,
    diagnostics: RefCell<Diagnostics>,
    /// What the user will get at the next start may differ, so this is what applies now.
    https_only: bool,
    /// Whether Windows is set to dark apps.
    system_dark: Cell<bool>,
}

/// An address the user asked for that the engine has not started on. Servo
/// ignores a new address while a tab is still loading another one, so it is
/// repeated each time that tab makes progress.
struct Wanted {
    webview: WebView,
    url: Url,
    retry: bool,
}

pub struct Engine {
    servo: Servo,
    rules: Rc<Rules>,
    /// Not in `Rules`: it holds the engine, which holds the rules, and could then never close.
    stand_ins: Rc<UserContentManager>,
    /// Keeps ads out of films, and whether it is among the `stand_ins` now.
    films: (Rc<UserScript>, Cell<bool>),
    waker: Box<dyn EventLoopWaker>,
    user_agent: String,
    sender: Sender<Finished>,
    receiver: Receiver<Finished>,
    downloads: HashMap<usize, Arc<Progress>>,
    /// The tests put their own server here.
    pub updates: update::Source,
    /// Whether the user still wants what waits in [`Engine::look_for_updates`].
    updates_wanted: Arc<AtomicBool>,
    /// What pages heard last about motion.
    less_motion: Cell<bool>,
    /// Where the newest block lists are. The tests put their own server here.
    pub lists: String,
}

/// Runs in every page before its own scripts, with the rights of the page. YouTube compares
/// values with `document.all`, which the engine does not have, and then takes a missing value for
/// a dangerous one and hides its search results (D-051).
// shortcut: always null, a real list needs an engine patch if a site reads its entries.
const STAND_INS: &str = "Object.defineProperty(Document.prototype, 'all', {configurable: true, enumerable: true, get() { return null }})";

/// The engine hides everything inside an `<svg>` from its styles, so icons did not know the colors
/// of the page. Patch 24 passes them on (D-060). Without movements: each step would be a new picture.
const DRAWINGS: &str = "svg > * { display: inline }
    svg :is(title, desc, metadata, style, script) { display: none }
    svg * { animation: none !important; transition: none !important }";

/// What pages are told about motion. The engine has no preference for it, and nothing uses this one
/// (patch 105).
const LESS_MOTION: &str = "dom_testbinding_preference_value_falsy";

/// Whether pages hear that the user wants less motion. In Research nothing may tell people apart
/// that they did not choose.
fn wants_less_motion(preset: &Preset, settings: &Settings) -> bool {
    !preset.uses_tor() && !settings.motion.is_on(animations())
}

fn preferences(preset: &Preset, settings: &Settings, proxy: &str) -> Preferences {
    let mut prefs = Preferences {
        network_enforce_tls_enabled: preset.https_only() || settings.https_only,
        ..Preferences::default()
    };
    // The relay is the only way out: it encrypts DNS, or uses Tor.
    prefs.network_http_proxy_uri = proxy.into();
    prefs.network_https_proxy_uri = proxy.into();
    prefs.network_http_no_proxy = String::new();
    // Windows' certificate check would look names up without encryption.
    prefs.network_use_webpki_roots = true;
    // Servers on this computer rarely have certificates.
    prefs.network_enforce_tls_localhost = false;
    prefs.network_enforce_tls_onion = !preset.uses_tor();
    prefs.network_local_directory_listing_enabled = false;
    // Features that reveal the device or its network, or that Aegis has no
    // interface for. Off in every preset.
    prefs.dom_webrtc_enabled = false;
    // Stands for the camera alone (patch 84). Pages may ask for it, and the user answers (D-092).
    prefs.dom_webrtc_transceiver_enabled = preset.may_ask_for_camera();
    prefs.dom_geolocation_enabled = false;
    prefs.dom_permissions_enabled = false;
    prefs.dom_storage_manager_api_enabled = false;
    prefs.dom_bluetooth_enabled = false;
    prefs.dom_gamepad_enabled = false;
    prefs.dom_notification_enabled = false;
    prefs.dom_webgpu_enabled = false;
    prefs.dom_webxr_enabled = false;
    prefs.dom_async_clipboard_enabled = false;
    prefs.dom_navigator_protocol_handlers_enabled = false;
    prefs.dom_testbinding_enabled = false;
    prefs.dom_servo_helpers_enabled = false;
    prefs.devtools_server_enabled = false;
    prefs.devtools_server_listen_address = settings.cross_site_cookies.join(" ");
    prefs.js_asmjs_enabled = false;
    // What scripts no longer use is given back sooner: a page of YouTube with a film in Full HD
    // needs 500 MB instead of 640 MB. Scripts that make a lot of it lose 5 to 13 % (D-075).
    prefs.js_mem_gc_high_frequency_heap_growth_max = 200;
    prefs.js_mem_gc_high_frequency_heap_growth_min = 130;
    prefs.js_mem_gc_low_frequency_heap_growth = 115;
    prefs.js_mem_gc_malloc_threshold_base_mb = 8;
    prefs.js_mem_gc_empty_chunk_count_min = 0;
    // Pages then get the time zone UTC as well (D-055).
    if preset.uses_tor() {
        prefs.intl_locale_override = "en-US".into();
    }
    // Off in the engine by default, but many sites stay empty or look wrong without them.
    // They are about layout only and give no access to anything (D-051).
    prefs.dom_intersection_observer_enabled = true;
    prefs.dom_adoptedstylesheet_enabled = true;
    prefs.layout_css_aspect_ratio_enabled = true;
    prefs.layout_css_font_variations_enabled = true;
    prefs.layout_css_webkit_text_fill_color_enabled = true;
    prefs.layout_css_writing_mode_enabled = true;
    prefs.layout_css_container_queries_enabled = true;
    prefs.layout_css_columns_enabled = true;
    // Patch 104 finishes it (D-102).
    prefs.dom_web_animations_enabled = true;
    prefs.set_value(
        LESS_MOTION,
        PrefValue::Bool(wants_less_motion(preset, settings)),
    );
    if preset.surface >= Surface::S3 || settings.plain_scripts {
        prefs.js_disable_jit = true;
        prefs.js_wasm_enabled = false;
    }
    prefs.fonts_default_size = settings.page_text.into();
    prefs.fonts_default_monospace_size = u64::from(settings.page_text) * 13 / 16;
    prefs.network_http_cache_disabled = !settings.cache;
    let wants_formulas = settings.experiments.iter().any(|e| e == "mathml");
    prefs.mathml_core_enabled = preset.may_experiment() && wants_formulas;
    prefs
}

/// Beside the folders of all Cells, given that of one.
fn lists_folder(profile: &Path) -> PathBuf {
    profile.with_file_name("lists")
}

impl Rules {
    fn push(&self, event: Event) {
        self.events.borrow_mut().push(event);
    }

    /// Writes to the audit log. When this fails, the user is told, and whatever
    /// had to be recorded must not happen.
    fn record(&self, event: &str, site: &str, detail: &str) -> bool {
        // Where nothing about a visit is kept, it is not kept here either.
        let site = if self.cell.keeps_data() { site } else { "" };
        let result = self.profile.borrow_mut().audit.append(event, site, detail);
        if let Err(e) = &result {
            self.push(Event::Notice(format!(
                "The audit log could not be written ({e}). Restart Aegis."
            )));
        }
        result.is_ok()
    }

    /// Records something a page caused, up to a limit.
    fn record_page(&self, event: &str, site: &str, detail: &str) {
        let minute = now() / 60;
        let (last, count) = self.page_entries.get();
        let count = if last == minute { count + 1 } else { 1 };
        self.page_entries.set((minute, count));
        if count <= PAGE_ENTRIES {
            self.record(event, site, detail);
        } else if count == PAGE_ENTRIES + 1 {
            self.record("entries-skipped", "", "a page caused too many this minute");
        }
    }

    /// The cleaned form of `url`, when Link Cleaner is on and has work to do.
    fn cleaned(&self, url: &Url) -> Option<Url> {
        let profile = self.profile.borrow();
        if !self.preset.has_modules() || !profile.settings.link_cleaner {
            return None;
        }
        links::clean(url, &profile.settings.link_cleaner_keep).map(|(url, _)| url)
    }

    /// Notes that `webview` started on `url`, which may have become HTTPS.
    fn started(&self, webview: &WebView, url: &Url) {
        self.wanted.borrow_mut().retain(|w| {
            w.webview != *webview
                || w.url[url::Position::BeforeHost..] != url[url::Position::BeforeHost..]
        });
    }

    fn progressed(&self, webview: &WebView) {
        for wanted in self.wanted.borrow_mut().iter_mut() {
            wanted.retry |= wanted.webview == *webview;
        }
        self.push(Event::Changed);
    }

    fn record_visit(&self, url: &Url) {
        if !self.cell.keeps_data() {
            return;
        }
        let Some(site) = site_of(url) else {
            return;
        };
        let mut profile = self.profile.borrow_mut();
        if url.scheme() == "https" {
            profile.ledger.encrypted.insert(site.clone());
        }
        let last = profile.visits.insert(site, now()).unwrap_or(0);
        // Saving hourly is enough for a rule that counts days.
        if now().saturating_sub(last) > 3600
            && let Err(e) = profile.save()
        {
            drop(profile);
            self.push(Event::Notice(format!("Could not save visit times: {e}")));
        }
    }

    /// Whether the pages that are opened go into the history.
    fn keeps_history(&self) -> bool {
        self.cell.keeps_data() && self.preset.keeps_history(&self.profile.borrow().settings)
    }

    /// Changes what the developer tools show, if the user turned them on.
    fn diagnose(&self, change: impl FnOnce(&mut Diagnostics)) {
        if self.profile.borrow().settings.developer && !self.preset.is_banking() {
            change(&mut self.diagnostics.borrow_mut());
        }
    }

    /// Asks a page for dark or light colors.
    fn show_theme(&self, webview: &WebView) {
        // Sites can see it, and in Research nothing may tell people apart that they did not choose.
        let system = self.system_dark.get() && !self.preset.uses_tor();
        let dark = self.profile.borrow().settings.page_theme.is_dark(system);
        webview.notify_theme_change(if dark { Theme::Dark } else { Theme::Light });
    }

    /// Gives a new tab the user's choices. Sites can see both.
    fn set_up(&self, webview: &WebView) {
        self.show_theme(webview);
        let profile = self.profile.borrow();
        let settings = &profile.settings;
        if settings.page_zoom != 100 {
            webview.set_page_zoom(settings.page_zoom as f32 / 100.0);
        }
    }
}

/// Link Guard. It decides here, below the window, whether a page may be requested.
impl Rules {
    fn check(&self, url: &Url) -> Vec<Sign> {
        let profile = self.profile.borrow();
        linkguard::check_address(url, &profile.visits, &profile.ledger)
    }

    /// The level of `signs` on `site`, or `None` when they need no question.
    fn question(&self, site: &str, signs: &[Sign], open: bool) -> Option<Level> {
        let profile = self.profile.borrow();
        let level = linkguard::level(signs, profile.ledger.is_raised(site));
        let accepted = self.accepted.borrow();
        // An earlier yes was not about typing a password.
        let accepted = accepted
            .get(&(site.to_owned(), open))
            .filter(|_| !is_first_password(signs))
            .copied();
        let quiet = profile.ledger.is_quiet(site).then_some(Level::Caution);
        (level >= Level::Caution && Some(level) > accepted.max(quiet)).then_some(level)
    }

    /// Judges a page before it is requested. A warning means it must not be.
    fn judge_address(&self, webview: &WebView, request: &WebResourceRequest) -> Option<Warning> {
        let url = request.url.as_url();
        let site = site_of(url).unwrap_or_default();
        let form = request.method != Method::GET;
        let mut signs = self.check(url);
        let mut watches = self.watches.borrow_mut();
        let watch = watches.entry(webview.id()).or_default();
        let link = watch.links.iter().find(|(to, _)| to == url);
        let forwarded = watch.forwarded.take().filter(|(to, _)| to == url);
        signs.extend(
            forwarded
                .as_ref()
                .or(link.filter(|_| !request.is_redirect))
                .map(|(_, sign)| sign.clone()),
        );
        if form && watch.password {
            signs.extend(linkguard::check_password_target(&watch.site, &site));
        }
        let Some(level) = self.question(&site, &signs, false) else {
            watch.coming = Some(signs);
            watch.halted = false;
            return None;
        };
        drop(watches);
        self.record_page("link-guard-stopped", &site, &summary(level, &signs));
        Some(Warning {
            webview: webview.clone(),
            url: url.clone(),
            signs,
            level,
            open: false,
            form,
        })
    }

    /// Notes that `webview` now shows `url`.
    fn arrived(&self, webview: &WebView, url: &Url) {
        let site = site_of(url).unwrap_or_default();
        let mut watches = self.watches.borrow_mut();
        let watch = watches.entry(webview.id()).or_default();
        // The engine says it again whenever a frame of the page has loaded, also while the next
        // page is on its way. What is known about that one must stay until it is there.
        let elsewhere = |next: &Url| next.host() != url.host();
        if watch.site == site && watch.next.as_ref().is_some_and(elsewhere) {
            return;
        }
        let coming = watch.coming.take();
        // Going back asks for nothing, so what is counted then belongs to the page before.
        let blocked = watch.next.take().map(|_| mem::take(&mut watch.blocked));
        // Otherwise only the part of the address that the page may change did.
        if coming.is_some() || watch.site != site {
            *watch = Watch {
                signs: coming.unwrap_or_else(|| self.check(url)),
                site,
                forwarded: watch.forwarded.take(),
                blocked: blocked.unwrap_or_default(),
                sent: watch.sent,
                ..Watch::default()
            };
        } else if let Some(blocked) = blocked {
            watch.blocked = blocked;
        }
    }

    /// Takes in the answer of [`LOOK`], which the page may have falsified.
    fn looked(&self, id: WebViewId, url: &Url, answer: &str) {
        let mut looking = self.looking.borrow_mut();
        let Some(index) = looking.iter().position(|w| w.id() == id) else {
            return; // the tab has closed
        };
        let webview = looking.swap_remove(index);
        drop(looking);
        let Ok((text, links)) = serde_json::from_str::<(String, Vec<(Url, String)>)>(answer) else {
            return;
        };
        let mut watches = self.watches.borrow_mut();
        let Some(watch) = watches.get_mut(&id) else {
            return;
        };
        if site_of(url).as_deref() != Some(&watch.site) {
            return; // another page has come since
        }
        let text: String = text.chars().take(100_000).collect();
        let wording = linkguard::check_text(&text);
        // What was once there still counts after the page removes it.
        if wording.is_some() {
            watch.signs.retain(|sign| sign.rule != "page.scam-wording");
            watch.signs.extend(wording);
        }
        watch.links = links
            .into_iter()
            .take(200)
            .filter(|(to, _)| site_of(to).as_deref() != Some(&watch.site))
            .filter_map(|(to, text)| linkguard::check_link_text(&text, &to).map(|sign| (to, sign)))
            .collect();
        drop(watches);
        self.judge_page(&webview);
    }

    /// Judges the page that is open, once it shows more than its address did.
    fn judge_page(&self, webview: &WebView) {
        let Some(url) = webview.url().filter(linkguard::covers) else {
            return;
        };
        let mut watches = self.watches.borrow_mut();
        let Some(watch) = watches.get_mut(&webview.id()) else {
            return;
        };
        let signs = watch.all_signs(&url, &self.profile.borrow().ledger);
        self.push(Event::Changed);
        let shown = |s: &Sign| s.rule.starts_with("page.") || s.rule.starts_with("password.");
        if !signs.iter().any(shown) {
            return; // the address was judged before the page opened
        }
        let site = watch.site.clone();
        let first = is_first_password(&signs);
        let Some(level) = self
            .question(&site, &signs, true)
            .filter(|l| *l > watch.told || (first && !watch.asked))
        else {
            return;
        };
        watch.told = level;
        watch.asked |= first;
        drop(watches);
        self.record_page("link-guard-warned", &site, &summary(level, &signs));
        self.raise(&site, &signs);
        self.push(Event::Warning(Warning {
            webview: webview.clone(),
            url,
            signs,
            level,
            open: true,
            form: false,
        }));
    }

    /// Raises `site` if the signs of fraud alone call for it.
    fn raise(&self, site: &str, signs: &[Sign]) {
        let mut signs = signs.to_vec();
        signs.retain(|sign| sign.rule != linkguard::FIRST_PASSWORD);
        let mut profile = self.profile.borrow_mut();
        let level = linkguard::level(&signs, profile.ledger.is_raised(site));
        if !profile.ledger.raise(site, level, &signs, now()) {
            return;
        }
        let saved = profile.save();
        drop(profile);
        self.record_page("site-raised", site, &summary(level, &signs));
        self.tell_unsaved(saved);
    }

    fn tell_unsaved(&self, saved: std::io::Result<()>) {
        if let Err(e) = saved {
            self.push(Event::Notice(format!(
                "Could not save the Trust Ledger: {e}"
            )));
        }
    }
}

fn is_first_password(signs: &[Sign]) -> bool {
    signs.iter().any(|s| s.rule == linkguard::FIRST_PASSWORD)
}

/// The rules behind a warning, for the audit log. It holds no address.
fn summary(level: Level, signs: &[Sign]) -> String {
    let rules: Vec<_> = signs.iter().map(|s| s.rule).collect();
    format!("{level:?}: {}", rules.join(", ")).to_lowercase()
}

impl Rules {
    /// Servo 0.9.0 connects WebSockets without the proxy. All of them would bypass
    /// Tor. Without Tor, those that need no name looked up are let through.
    fn is_leaking_websocket(&self, load: &WebResourceLoad) -> bool {
        let request = load.request();
        let name = request.url.as_url().domain();
        is_websocket(request) && (self.preset.uses_tor() || name.is_some_and(|n| n != "localhost"))
    }

    /// Returns `None` after refusing a request that no page may make.
    fn permitted(&self, load: WebResourceLoad) -> Option<WebResourceLoad> {
        let url = load.request().url.as_url().clone();
        let event = if self.is_leaking_websocket(&load) {
            "websocket-refused"
        } else if url.scheme() == "file" {
            // The sandbox does not cover this: the browser itself would open the file.
            "local-file-refused"
        } else {
            return Some(load);
        };
        self.record_page(event, &site_of(&url).unwrap_or_default(), "");
        self.diagnose(|d| d.note("Refused by Aegis"));
        load.intercept(WebResourceResponse::new(url)).cancel();
        None
    }
}

/// Ends what two fingers enlarged. The size that the user chose for the site stays.
pub fn not_magnified(webview: &WebView) {
    if webview.pinch_zoom() > 1.0 {
        // The engine keeps it at 1 or more.
        webview.adjust_pinch_zoom(0.0, DevicePoint::zero());
    }
}

/// Whether a request only takes the tab somewhere. A link may lead into the network, as in every
/// browser, but a form could give orders there.
fn is_visit(request: &WebResourceRequest) -> bool {
    request.is_for_main_frame && matches!(request.method, Method::GET | Method::HEAD)
}

fn give(loads: Vec<WebResourceLoad>, answer: camera::Reply) {
    for load in loads {
        reply(load, answer.clone());
    }
}

/// What a page hears that looks for the camera on its own, as in every other browser.
fn no_such_place(load: WebResourceLoad) {
    let url = load.request().url.as_url().clone();
    load.intercept(WebResourceResponse::new(url)).cancel();
}

/// What the engine makes of an answer is in `camera.rs` of `vendor/servo-script`.
fn reply(load: WebResourceLoad, reply: camera::Reply) {
    let (code, body) = match reply {
        camera::Reply::Picture(picture) => (StatusCode::OK, picture.into_bytes()),
        camera::Reply::Refused => (StatusCode::FORBIDDEN, Vec::new()),
        camera::Reply::Ended => (StatusCode::GONE, Vec::new()),
        camera::Reply::Failed(Fault::Missing) => (StatusCode::NOT_FOUND, Vec::new()),
        camera::Reply::Failed(_) => (StatusCode::SERVICE_UNAVAILABLE, Vec::new()),
    };
    let url = load.request().url.as_url().clone();
    let mut load = load.intercept(WebResourceResponse::new(url).status_code(code));
    if !body.is_empty() {
        load.send_body_data(body);
    }
    load.finish();
}

fn has_ended(status: LoadStatus) -> bool {
    matches!(status, LoadStatus::Complete | LoadStatus::Stopped)
}

/// Whether a request opens a WebSocket.
fn is_websocket(request: &WebResourceRequest) -> bool {
    let upgrade = request.headers.get("upgrade");
    upgrade.is_some_and(|u| u.as_bytes().eq_ignore_ascii_case(b"websocket"))
}

impl Rules {
    /// Whether ads are blocked on pages of the site of `page`.
    fn blocks_ads_on(&self, page: Option<&Url>) -> bool {
        let settings = &self.profile.borrow().settings;
        let site = page.and_then(site_of);
        settings.block_ads && !site.is_some_and(|s| settings.ads_allowed.contains(&s))
    }

    /// Asks a page for its names when it is time, and sends it what to hide.
    fn hide_places(self: &Rc<Self>) {
        let mut ask = Vec::new();
        let mut hiding = self.hiding.borrow_mut();
        hiding.retain_mut(|h| {
            let there = h.webview.url().is_some_and(|u| u.host() == h.url.host());
            if !there {
                return false;
            }
            // First, or the page says that it does not have it, and gets it twice.
            if mem::take(&mut h.waits) {
                let script = format!("{HIDE}({})", json!(h.css));
                ask.push((h.webview.clone(), script, false));
            }
            let now = Instant::now();
            if h.next <= now {
                h.next = now + ASK_AGAIN[h.round.min(ASK_AGAIN.len() - 1)];
                h.round += 1;
                h.moves = false;
                let looks = h.names || !h.rules.is_empty();
                let script = format!("{NAMES}({}, {}, {looks})", h.count, json!(h.rules));
                ask.push((h.webview.clone(), script, true));
            }
            true
        });
        drop(hiding);
        for (webview, script, answers) in ask {
            let (rules, id) = (Rc::downgrade(self), webview.id());
            webview.evaluate_javascript(script, move |answer| {
                if let (true, Some(rules), Ok(JSValue::String(names))) =
                    (answers, rules.upgrade(), answer)
                {
                    rules.named(id, &names);
                }
            });
        }
    }

    /// Takes in the answer of [`NAMES`], which the page may have falsified.
    fn named(&self, id: WebViewId, answer: &str) {
        let mut hiding = self.hiding.borrow_mut();
        let Some(h) = hiding.iter_mut().find(|h| h.webview.id() == id) else {
            return;
        };
        type Names = (usize, bool, Vec<String>, Vec<String>);
        let Ok((count, hides, classes, ids)) = serde_json::from_str::<Names>(answer) else {
            return;
        };
        if h.count != count {
            h.count = count;
            h.hide(blocker::hides(&h.url, &classes, &ids));
        }
        h.waits |= !hides && !h.css.is_empty();
        if h.waits {
            self.push(Event::Changed);
        }
    }

    /// The zoom that the user chose for the site of `url`, or the usual one.
    fn zoom_of(&self, url: &Url) -> f32 {
        let profile = self.profile.borrow();
        let own = site_of(url).and_then(|site| profile.kept.zoom.get(&site).copied());
        own.unwrap_or(profile.settings.page_zoom).clamp(30, 500) as f32 / 100.0
    }

    /// Returns `None` after stopping a request for ads or tracking. Pages themselves are
    /// never asked about: the user chose them.
    fn wanted_part(
        &self,
        webview: Option<&WebView>,
        load: WebResourceLoad,
    ) -> Option<WebResourceLoad> {
        let request = load.request();
        let url = request.url.as_url().clone();
        let kind = blocker::kind(request.destination, is_websocket(request));
        // The pages it can belong to. It is stopped only if that is right for each.
        // Something the page before still asks for is not counted for the next one.
        let mut counts = true;
        let mut pages = match webview {
            Some(webview) => {
                let watches = self.watches.borrow();
                let next = watches.get(&webview.id()).and_then(|w| w.next.clone());
                let mut pages = vec![next, webview.url()];
                // Mostly the request says which one. A frame or a silent page does not.
                let from = request.referrer_url.as_ref().and_then(|r| r.host());
                let is_it =
                    |p: &Option<Url>| from.is_some() && p.as_ref().and_then(Url::host) == from;
                if pages.iter().any(is_it) {
                    counts = pages[0].is_none() || is_it(&pages[0]);
                    pages.retain(is_it);
                }
                pages
            }
            None => vec![request.referrer_url.as_ref().map(|r| r.as_url().clone())],
        };
        pages.retain(|page| page.as_ref().is_some_and(Url::has_host));
        if pages.is_empty() {
            pages.push(None);
        }
        if !pages.iter().all(|page| {
            self.blocks_ads_on(page.as_ref()) && blocker::blocks(&url, kind, page.as_ref())
        }) {
            return Some(load);
        }
        self.diagnose(|d| d.note("Blocked: ads or tracking"));
        if let Some(webview) = webview.filter(|_| counts) {
            let host = url.host_str().unwrap_or_default().to_owned();
            let mut watches = self.watches.borrow_mut();
            let blocked = &mut watches.entry(webview.id()).or_default().blocked;
            // A page can make up any number of names.
            if blocked.len() < MAX_BLOCKED_HOSTS || blocked.contains_key(&host) {
                let seen = blocked.entry(host).or_default();
                if seen.len() < MAX_BLOCKED {
                    seen.insert(BuildHasherDefault::<DefaultHasher>::default().hash_one(&url));
                }
            }
            self.push(Event::Changed);
        }
        let load = load.intercept(WebResourceResponse::new(url));
        if kind == "subdocument" {
            // An empty page. The engine would show an error in the place of the ad.
            load.finish();
        } else {
            load.cancel();
        }
        None
    }
}

/// Requests that belong to no tab, such as those of shared workers.
impl ServoDelegate for Rules {
    fn load_web_resource(&self, load: WebResourceLoad) {
        if load.request().url.host_str() == Some(camera::HOST) {
            return no_such_place(load);
        }
        self.diagnose(|d| d.request(None, load.request()));
        if let Some(load) = self.permitted(load)
            && let Some(load) = self.wanted_part(None, load)
        {
            self.let_go(None, load);
        }
    }
}

/// Commands are held back until the user has seen them.
impl ClipboardDelegate for Rules {
    fn clear(&self, webview: WebView) {
        self.set_text(webview, String::new());
    }

    fn get_text(&self, _: WebView, request: StringRequest) {
        match clipboard().get() {
            Some(text) => request.success(text),
            None => request.failure("there is no text on the clipboard".into()),
        }
    }

    fn set_text(&self, webview: WebView, text: String) {
        match linkguard::check_clipboard(&text) {
            None => clipboard().set_text(text),
            Some(sign) => {
                let site = webview.url().and_then(|u| site_of(&u)).unwrap_or_default();
                self.record_page("clipboard-command-held", &site, "");
                self.push(Event::Command(webview, text, sign));
            }
        }
    }
}

fn clipboard() -> egui_winit::clipboard::Clipboard {
    egui_winit::clipboard::Clipboard::new(None)
}

impl Rules {
    /// Applies the other rules to a request that Link Guard let through.
    fn load_checked(&self, webview: WebView, load: WebResourceLoad) {
        let request = load.request();
        let url = request.url.as_url().clone();
        // Servo's certificate error page asks this address to accept the site. The
        // button does nothing in Servo 0.9.0; this keeps it so if Servo repairs it.
        if url.scheme() == "chrome" && url.path() == "allowcert" {
            load.intercept(WebResourceResponse::new(url)).cancel();
            let site = webview.url().and_then(|u| site_of(&u));
            self.record_page(
                "certificate-override-refused",
                &site.unwrap_or_default(),
                "",
            );
            self.push(Event::Notice(
                "Aegis does not allow continuing past a certificate error.".into(),
            ));
            return;
        }
        let is_page = matches!(
            request.destination,
            Destination::Document | Destination::IFrame | Destination::Frame
        );
        if is_page
            && request.method == Method::GET
            && let Some(cleaned) = self.cleaned(&url)
        {
            self.diagnose(|d| d.note("Not sent: Link Cleaner forwarded it"));
            // The sign belongs to the cleaned link as well.
            if let Some(watch) = self.watches.borrow_mut().get_mut(&webview.id())
                && let Some((_, sign)) = watch.links.iter().find(|(to, _)| *to == url)
            {
                watch.forwarded = Some((cleaned.clone(), sign.clone()));
            }
            let mut headers = HeaderMap::new();
            headers.insert(
                "location",
                HeaderValue::from_str(cleaned.as_str()).expect("an address is ASCII"),
            );
            let response = WebResourceResponse::new(url)
                .headers(headers)
                .status_code(StatusCode::TEMPORARY_REDIRECT);
            load.intercept(response).finish();
            return;
        }
        self.let_go(Some(webview), load);
    }

    /// The last rule: sites of the internet do not reach this computer or its network. Routers,
    /// printers and programs trust whoever is that near. Until it is known where a name leads,
    /// the request waits. The connection then uses the same answer, so this costs no time.
    fn let_go(&self, webview: Option<WebView>, load: WebResourceLoad) {
        let url = load.request().url.as_url();
        let Some(host) = url.host_str().map(str::to_owned) else {
            return;
        };
        if !matches!(url.scheme(), "http" | "https" | "ws" | "wss") {
            return;
        }
        match self.exit.place(&host) {
            Some(Place::Internet) => {}
            Some(Place::Near) => self.judge_near(webview, load, &host),
            None => {
                let mut held = self.held.borrow_mut();
                let full = held.len() >= MAX_WAITING && !held.contains_key(&host);
                if full && !is_visit(load.request()) {
                    drop(held);
                    return self.refuse(load, "Refused by Aegis: too many names at once");
                }
                let waiting = held.entry(host.clone()).or_default();
                waiting.push((webview, load));
                if waiting.len() > 1 {
                    return;
                }
                let (sender, waker) = (self.sender.clone(), self.waker.clone_box());
                self.exit.look(&host.clone(), move |found| {
                    // Fails only while the browser is closing.
                    let _ = sender.send(Finished::Looked(host, found));
                    waker.wake();
                });
            }
        }
    }

    /// Goes on with the requests that waited for this name.
    fn looked_up(&self, host: &str, found: bool) {
        let waited = self.held.borrow_mut().remove(host).unwrap_or_default();
        let place = self.exit.place(host);
        for (webview, load) in waited {
            match place {
                Some(Place::Near) => self.judge_near(webview, load, host),
                // The next answer could lead into the network, and nobody would judge this
                // request again. A visit goes on, so that the user sees what is wrong.
                None if !found && !is_visit(load.request()) => {
                    self.refuse(load, "Refused by Aegis: nobody knows where this name leads");
                }
                // Also a name that is not noted because there are too many. The relay lets
                // none of those into the network.
                _ => {}
            }
        }
    }

    /// Ends a request as if the server did not answer.
    fn refuse(&self, load: WebResourceLoad, why: &'static str) {
        let url = load.request().url.as_url().clone();
        self.diagnose(|d| d.note_on(&url, why));
        load.intercept(WebResourceResponse::new(url)).cancel();
    }

    /// Refuses a request into the network, unless it comes from there, the user goes there, or
    /// the user allowed it.
    fn judge_near(&self, webview: Option<WebView>, load: WebResourceLoad, host: &str) {
        let request = load.request();
        let page = request.referrer_url.as_ref().map(|r| r.as_url().clone());
        let front = webview.as_ref().and_then(WebView::url);
        let is_near = match page.as_ref().and_then(Url::host_str) {
            Some(from) => self.exit.place(from) == Some(Place::Near),
            // Nobody knows who asks. It can be a page that was left, so it gets no more than what
            // the engine's page about an error needs: the icon of the site.
            None => {
                request.destination == Destination::Image
                    && request.method == Method::GET
                    && front.as_ref().and_then(Url::host_str) == Some(host)
            }
        };
        if is_near || is_visit(request) {
            return;
        }
        // Empty without an origin. Then nothing is allowed, and there is nobody to ask about.
        let site = page.as_ref().and_then(site_of).unwrap_or_default();
        let allowed = self.profile.borrow().settings.near_allowed.contains(&site);
        if allowed && !self.preset.uses_tor() {
            return;
        }
        self.record_page("network-refused", &site, host);
        let why = "Refused by Aegis: it leads into your network";
        let is_page = request.is_for_main_frame;
        if is_page {
            let url = request.url.as_url().clone();
            self.diagnose(|d| d.note_on(&url, why));
            // The engine then stays on the page it shows.
            let answer = WebResourceResponse::new(url).status_code(StatusCode::NO_CONTENT);
            load.intercept(answer).finish();
        } else {
            self.refuse(load, why);
        }
        let Some(webview) = webview else { return };
        if is_page {
            let mut watches = self.watches.borrow_mut();
            watches.entry(webview.id()).or_default().halted = true;
        }
        // Only names that the settings accept. Tor leads into no network, so nothing can be allowed.
        if !self.preset.uses_tor()
            && sites_in(&site) == Ok(vec![site.clone()])
            && self.near_asked.borrow_mut().insert(site.clone())
        {
            self.push(Event::Near(webview, site, host.to_owned()));
        }
    }
}

/// The camera (D-092).
impl Rules {
    /// Changes who sees something, and tells the window if the camera went on or off.
    fn with_camera<T>(
        &self,
        change: impl FnOnce(&mut camera::Gate<WebViewId, WebResourceLoad>) -> T,
    ) -> T {
        let mut gate = self.camera.borrow_mut();
        let before = gate.on();
        let result = change(&mut gate);
        if gate.on() != before {
            self.push(Event::Changed);
        }
        result
    }

    /// Takes out the questions for the camera. None of them ever goes to the network, also not one
    /// that a page made up.
    fn camera_asked(&self, webview: &WebView, load: WebResourceLoad) -> Option<WebResourceLoad> {
        let request = load.request();
        let url = request.url.as_url().clone();
        if url.host_str() != Some(camera::HOST) {
            return Some(load);
        }
        let mark = request.headers.get(camera::MARK);
        let Some(number) = mark.and_then(|m| m.to_str().ok()).map(str::to_owned) else {
            no_such_place(load);
            return None;
        };
        let id = webview.id();
        let page = webview.url();
        let asks = request.referrer_url.as_ref().map(|u| u.as_url().origin());
        if page.as_ref().map(Url::origin) != asks {
            // The question of a page can arrive before the message that the page is there.
            let watches = self.watches.borrow();
            let next = watches.get(&id).and_then(|w| w.next.as_ref());
            let comes = next.is_some_and(|next| Some(next.origin()) == asks);
            let mut early = self.early.borrow_mut();
            let count = early.iter().filter(|(view, _)| view == webview).count();
            if (comes || !has_ended(webview.load_status())) && count < camera::MOST {
                early.push((webview.clone(), load));
            } else {
                // A page inside another one would ask in the name of a site that the user does not
                // see.
                reply(load, camera::Reply::Refused);
            }
            return None;
        }
        let is_private =
            |page: &Url| page.scheme() == "https" || downloads::may_connect(page, true);
        let site = page.as_ref().filter(|p| is_private(p)).and_then(site_of);
        let (Some(page), Some(site)) = (page, site) else {
            reply(load, camera::Reply::Refused);
            return None;
        };
        if url.path() == "/stop" {
            self.with_camera(|gate| gate.pause(id));
            reply(load, camera::Reply::Ended);
            return None;
        }
        let (asked, always) = {
            let settings = &self.profile.borrow().settings;
            let always = settings.camera_allowed.contains(&site);
            (
                settings.camera_asks,
                always && self.preset.keeps_yes_for_camera(),
            )
        };
        if !self.preset.may_ask_for_camera() || !(asked || always) {
            reply(load, camera::Reply::Refused);
            return None;
        }
        let mut numbers = url.query().unwrap_or("").split(',').map(|n| n.parse().ok());
        let wish = (numbers.next().flatten(), numbers.next().flatten());
        let wish = camera::sensible(wish);
        let origin = page.origin().ascii_serialization();
        let page = camera::Page { origin, number };
        let (refused, question) = self.with_camera(|gate| gate.ask(id, page, load, wish, always));
        give(refused, camera::Reply::Refused);
        if question {
            self.push(Event::Camera(webview.clone(), site));
        }
        None
    }

    /// Looks again at the questions that came too early.
    fn camera_arrived(&self, webview: &WebView) {
        let all = self.early.take();
        let (mine, others) = all.into_iter().partition(|(view, _)| view == webview);
        self.early.replace(others);
        let mine: Vec<(WebView, WebResourceLoad)> = mine;
        for (view, load) in mine {
            self.camera_asked(&view, load);
        }
    }

    /// The tab shows this page now. Ends what belongs to one of another site.
    fn camera_shows(&self, id: WebViewId, page: &Url) {
        let origin = page.origin().ascii_serialization();
        give(
            self.with_camera(|gate| gate.shows(id, &origin)),
            camera::Reply::Ended,
        );
    }

    /// The page in this tab is gone, and with it what the user allowed it.
    fn left_by_camera(&self, id: WebViewId) {
        give(
            self.with_camera(|gate| gate.leave(id)),
            camera::Reply::Ended,
        );
    }

    fn camera_saw(&self, news: camera::News) {
        let answers = self.with_camera(|gate| gate.hear(news));
        for (load, answer) in answers {
            let fault = match &answer {
                camera::Reply::Failed(Fault::Missing) => {
                    Some("Aegis found no camera on this computer.".to_owned())
                }
                camera::Reply::Failed(Fault::Forbidden) => Some(
                    "Windows does not let programs use the camera. You can change that in Windows settings, Privacy and security, Camera.".to_owned(),
                ),
                camera::Reply::Failed(Fault::Broken(why)) => {
                    Some(format!("The camera could not be used: {why}"))
                }
                _ => None,
            };
            if let Some(text) = fault {
                self.push(Event::Notice(text));
            }
            reply(load, answer);
        }
    }
}

impl WebViewDelegate for Rules {
    /// The page's own size instead of the screen's, which would tell computers apart. Without an
    /// answer the engine says 0, and sites then take the window for a closed one.
    fn screen_geometry(&self, webview: WebView) -> Option<ScreenGeometry> {
        let size = webview.size().to_i32();
        Some(ScreenGeometry {
            size,
            available_size: size,
            window_rect: DeviceIntRect::from_size(size),
        })
    }

    fn notify_new_frame_ready(&self, webview: WebView) {
        let mut hiding = self.hiding.borrow_mut();
        if let Some(h) = hiding.iter_mut().find(|h| h.webview == webview) {
            h.moves = true;
        }
        drop(hiding);
        self.push(Event::Redraw);
    }

    fn notify_url_changed(&self, webview: WebView, url: Url) {
        self.camera_shows(webview.id(), &url);
        self.camera_arrived(&webview);
        self.record_visit(&url);
        if self.keeps_history() {
            self.profile.borrow_mut().history.add(&url, now());
        }
        self.arrived(&webview, &url);
        let zoom = self.zoom_of(&url);
        if (webview.page_zoom() - zoom).abs() > 0.001 {
            webview.set_page_zoom(zoom);
        }
        self.started(&webview, &url);
        self.progressed(&webview);
    }

    fn notify_page_title_changed(&self, webview: WebView, title: Option<String>) {
        if let (Some(url), Some(title), true) = (webview.url(), title, self.keeps_history()) {
            self.profile.borrow_mut().history.name(&url, &title);
        }
        self.push(Event::Changed);
    }

    fn notify_status_text_changed(&self, _: WebView, _: Option<String>) {
        self.push(Event::Changed);
    }

    fn notify_favicon_changed(&self, webview: WebView) {
        self.push(Event::Icon(webview));
    }

    fn notify_fullscreen_state_changed(&self, webview: WebView, on: bool) {
        self.push(Event::FullScreen(webview, on));
    }

    fn show_console_message(&self, webview: WebView, level: ConsoleLogLevel, text: String) {
        self.diagnose(|d| d.message(webview.id(), level, &text, false));
    }

    fn notify_load_status_changed(&self, webview: WebView, status: LoadStatus) {
        self.progressed(&webview);
        if status == LoadStatus::Started {
            not_magnified(&webview);
            let ended = self.with_camera(|gate| gate.begins(webview.id()));
            give(ended, camera::Reply::Ended);
        }
        if has_ended(status) {
            self.camera_arrived(&webview);
        }
        if status == LoadStatus::HeadParsed {
            let mut hiding = self.hiding.borrow_mut();
            hiding.retain(|h| h.webview != webview);
            let url = webview.url().filter(Url::has_host);
            if let Some(url) = url.filter(|url| self.blocks_ads_on(Some(url))) {
                let mut new = Hiding {
                    webview: webview.clone(),
                    next: Instant::now(),
                    round: 0,
                    count: 0,
                    moves: false,
                    hidden: HashSet::new(),
                    css: String::new(),
                    waits: false,
                    rules: Vec::new(),
                    names: blocker::names_matter(&url),
                    url,
                };
                // What the lists name for this site needs no question.
                new.hide(blocker::hides(&new.url, &[], &[]));
                hiding.push(new);
            }
        }
        if status == LoadStatus::Complete {
            let mut hiding = self.hiding.borrow_mut();
            if let Some(h) = hiding.iter_mut().find(|h| h.webview == webview) {
                h.next = Instant::now();
            }
            drop(hiding);
            self.looks.borrow_mut().push(webview);
        }
    }

    fn notify_history_changed(&self, _: WebView, _: Vec<Url>, _: usize) {
        self.push(Event::Changed);
    }

    fn notify_cursor_changed(&self, _: WebView, _: servo::Cursor) {
        self.push(Event::Changed);
    }

    fn notify_closed(&self, webview: WebView) {
        self.push(Event::Closed(webview));
    }

    fn notify_crashed(&self, webview: WebView, reason: String, _: Option<String>) {
        let id = webview.id();
        self.crashed.borrow_mut().insert(id, webview.url());
        self.left_by_camera(id);
        let text = format!("The page stopped working: {reason}");
        self.diagnose(|d| d.message(id, ConsoleLogLevel::Error, &text, false));
        self.push(Event::Changed);
    }

    fn request_navigation(&self, webview: WebView, request: NavigationRequest) {
        let url = request.url.clone();
        if downloads::is_download(&url) {
            request.deny();
            self.push(Event::OfferDownload(url));
        } else if matches!(
            url.scheme(),
            "http" | "https" | "about" | "data" | "blob" | "javascript"
        ) {
            request.allow();
        } else {
            request.deny();
            let page = webview.url().and_then(|u| site_of(&u)).unwrap_or_default();
            let scheme: String = url.scheme().chars().take(32).collect();
            self.record_page("link-blocked", &page, &scheme);
            self.push(Event::Notice(format!(
                "Blocked a link to a '{}:' address.",
                url.scheme()
            )));
        }
    }

    fn load_web_resource(&self, webview: WebView, load: WebResourceLoad) {
        let Some(load) = self.camera_asked(&webview, load) else {
            return;
        };
        self.diagnose(|d| d.request(Some(webview.id()), load.request()));
        let Some(load) = self.permitted(load) else {
            return;
        };
        let request = load.request();
        let url = request.url.as_url().clone();
        if request.is_for_main_frame {
            self.started(&webview, &url);
            self.crashed.borrow_mut().remove(&webview.id());
            let warning = if url.scheme() == "data" {
                // Its site has no name, so there is nothing the user could recognise.
                let site = webview.url().and_then(|u| site_of(&u)).unwrap_or_default();
                self.record_page("link-blocked", &site, "data");
                Event::Notice("Blocked a page that was written into the link itself.".into())
            } else if let Some(warning) = self.judge_address(&webview, request) {
                Event::Warning(warning)
            } else {
                let mut watches = self.watches.borrow_mut();
                let watch = watches.entry(webview.id()).or_default();
                watch.next = Some(url);
                watch.sent = !is_visit(load.request());
                watch.blocked.clear();
                drop(watches);
                return self.load_checked(webview, load);
            };
            let mut watches = self.watches.borrow_mut();
            watches.entry(webview.id()).or_default().halted = true;
            drop(watches);
            self.diagnose(|d| d.note("Stopped by Link Guard"));
            // The engine then stays on the page it shows.
            let answer = WebResourceResponse::new(url).status_code(StatusCode::NO_CONTENT);
            load.intercept(answer).finish();
            self.push(warning);
            return;
        }
        if let Some(load) = self.wanted_part(Some(&webview), load) {
            self.load_checked(webview, load);
        }
    }

    fn request_create_new(&self, parent: WebView, request: CreateNewWebViewRequest) {
        let mut builder = request
            .builder(self.context.clone())
            .delegate(parent.delegate())
            .clipboard_delegate(parent.clipboard_delegate())
            .hidpi_scale_factor(parent.hidpi_scale_factor());
        if let Some(stand_ins) = parent.user_content_manager() {
            builder = builder.user_content_manager(stand_ins);
        }
        let webview = builder.build();
        self.set_up(&webview);
        self.push(Event::Opened(webview));
    }

    /// No page can ask while `preferences` keeps those features off. This decides
    /// if a later Servo adds one.
    fn request_permission(&self, webview: WebView, request: PermissionRequest) {
        if self.preset.is_banking() {
            request.deny();
            let site = webview.url().and_then(|u| site_of(&u));
            self.record_page("permission-refused", &site.unwrap_or_default(), "");
        } else {
            self.push(Event::Permission(webview, request));
        }
    }

    fn request_authentication(&self, webview: WebView, request: AuthenticationRequest) {
        // The only proxy is Aegis itself, which has given its password already.
        if !request.for_proxy() {
            self.push(Event::SignIn(webview, request));
        }
    }

    fn show_embedder_control(&self, webview: WebView, control: EmbedderControl) {
        // Comes from the engine when a field gets the keyboard, so no page can hide it.
        if let EmbedderControl::InputMethod(field) = &control
            && field.input_method_type() == InputMethodType::Password
        {
            if let Some(watch) = self.watches.borrow_mut().get_mut(&webview.id()) {
                watch.password = true;
            }
            self.judge_page(&webview);
            self.looks.borrow_mut().push(webview.clone());
        }
        self.push(Event::Control(webview, control));
    }

    fn hide_embedder_control(&self, _: WebView, id: EmbedderControlId) {
        self.push(Event::HideControl(id));
    }
}

impl Engine {
    /// Fails when the preset's only way to the network cannot be set up.
    pub fn new(mut config: Config) -> std::io::Result<Self> {
        config.profile.forgets = !config.cell.keeps_data();
        // An error means a provider is already installed, which is just as good.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        blocker::prepare(lists_folder(&config.profile.dir));
        let (sender, receiver) = channel();
        let told = (Mutex::new(config.waker.clone_box()), sender.clone());
        let preset = config.cell.preset;
        let route = if preset.uses_tor() {
            let folder = |name| CfgPath::new_literal(config.profile.dir.join("tor").join(name));
            let mut tor = config.tor;
            tor.storage()
                .state_dir(folder("state"))
                .cache_dir(folder("cache"));
            Route::Tor(tor.build().map_err(std::io::Error::other)?)
        } else {
            let resolver = config.profile.settings.dns_resolver.clone();
            Route::EncryptedDns(resolver, config.dns_roots, config.counts_as_internet)
        };
        let exit = relay::start(route, move |news| {
            let (waker, sender) = &told;
            if sender.send(Finished::Network(news)).is_ok()
                && let Ok(waker) = waker.lock()
            {
                waker.wake();
            }
        })?;
        let settings = &config.profile.settings;
        let https_only = preset.https_only() || settings.https_only;
        let less_motion = wants_less_motion(preset, settings);
        let mut prefs = preferences(preset, settings, &exit.pages);
        // Makes the pictures that pages read from a canvas differ in each window (D-055).
        prefs.dom_webgpu_wgpu_backend = cell::random_number().map_err(std::io::Error::other)?;
        let user_agent = prefs.user_agent.clone();
        let servo = ServoBuilder::default()
            .opts(Opts {
                // Without a folder, the engine keeps site data in memory.
                config_dir: config
                    .cell
                    .keeps_data()
                    .then(|| config.profile.dir.join("engine")),
                host_file: config.host_file,
                certificate_path: config
                    .certificates
                    .map(|file| file.to_string_lossy().into_owned()),
                multiprocess: true,
                // Otherwise one failing page ends the whole browser.
                hard_fail: false,
                ..Opts::default()
            })
            .preferences(prefs)
            .event_loop_waker(config.waker.clone_box())
            .build();
        let mut events: Vec<_> = config
            .profile
            .problems
            .iter()
            .cloned()
            .map(Event::Notice)
            .collect();
        // These do not listen at all, so nothing can reach them.
        if preset.takes_pages() {
            let arrived = (Mutex::new(config.waker.clone_box()), sender.clone());
            let own = config.cell.clone();
            let listening = handoff::listen(&config.profile.dir, own, move |arrival| {
                let (waker, sender) = &arrived;
                // Fails while closing. The arrival is then dropped and refused.
                if sender.send(Finished::Arrived(arrival)).is_ok()
                    && let Ok(waker) = waker.lock()
                {
                    waker.wake();
                }
            });
            if let Err(e) = listening {
                events.push(Event::Notice(format!(
                    "This window cannot take pages from other windows: {e}"
                )));
            }
        }
        let sees = {
            let told = (Mutex::new(config.waker.clone_box()), sender.clone());
            Arc::new(move |news| {
                let (waker, sender) = &told;
                if sender.send(Finished::Camera(news)).is_ok()
                    && let Ok(waker) = waker.lock()
                {
                    waker.wake();
                }
            })
        };
        let id = config.cell.id();
        let stand_ins = Rc::new(UserContentManager::new(&servo));
        stand_ins.add_script(Rc::new(UserScript::new(STAND_INS.into(), None)));
        stand_ins.add_stylesheet(Rc::new(UserStyleSheet::new(
            DRAWINGS.into(),
            Url::parse("about:aegis").expect("a constant"),
        )));
        let rules = Rules {
            exit,
            sender: sender.clone(),
            waker: config.waker.clone_box(),
            held: RefCell::default(),
            near_asked: RefCell::default(),
            early: RefCell::default(),
            camera: RefCell::new(camera::Gate::new(config.cameras, sees)),
            cell: config.cell,
            preset,
            profile: RefCell::new(config.profile),
            context: config.context,
            events: RefCell::new(events),
            wanted: RefCell::default(),
            used: RefCell::default(),
            page_entries: Cell::default(),
            watches: RefCell::default(),
            looks: RefCell::default(),
            looking: RefCell::default(),
            hiding: RefCell::default(),
            crashed: RefCell::default(),
            accepted: RefCell::default(),
            diagnostics: RefCell::default(),
            https_only,
            system_dark: Cell::new(false),
        };
        rules.record("window-opened", "", &id);
        let rules = Rc::new(rules);
        servo.set_delegate(rules.clone());
        let engine = Self {
            servo,
            rules,
            stand_ins,
            films: (
                Rc::new(UserScript::new(blocker::NO_ADS_IN_FILMS.into(), None)),
                Cell::new(false),
            ),
            waker: config.waker,
            user_agent,
            sender,
            receiver,
            downloads: HashMap::new(),
            updates: update::Source::default(),
            updates_wanted: Arc::default(),
            less_motion: Cell::new(less_motion),
            lists: blocker::AUTHORS.into(),
        };
        engine.listen_for_answers();
        engine.save_cookies();
        engine.watch_films();
        Ok(engine)
    }

    /// Takes the ads out of YouTube's films from the next page on, unless the user allows them.
    fn watch_films(&self) {
        let youtube = Url::parse("https://www.youtube.com/").expect("a constant");
        let wanted = self.rules.blocks_ads_on(Some(&youtube));
        let (script, on) = &self.films;
        match (wanted, on.replace(wanted)) {
            (true, false) => self.stand_ins.add_script(script.clone()),
            (false, true) => self.stand_ins.remove_script(script.clone()),
            _ => {}
        }
    }

    /// Has the engine write cookies while it runs, so that people stay signed in after a crash. Not
    /// if they are to be gone at the end: a crash would leave them on the disk.
    fn save_cookies(&self) {
        let keep = !self.with_profile(|p| p.settings.forget_on_close);
        net::resource_thread::SAVES_COOKIES.store(keep, Ordering::Relaxed);
    }

    /// Has the engine report what sites answer, but only while the developer tools are on.
    fn listen_for_answers(&self) {
        let on = self.with_profile(|p| p.settings.developer) && !self.preset().is_banking();
        let (sender, waker) = (self.sender.clone(), self.waker.clone_box());
        *net::LISTENER.lock() = on.then(|| {
            Box::new(move |answer| {
                // Fails only while the browser is closing.
                let _ = sender.send(Finished::Answer(Box::new(answer)));
                waker.wake();
            }) as Box<dyn Fn(net::Answer) + Send>
        });
    }

    pub fn preset(&self) -> &'static Preset {
        self.rules.preset
    }

    pub fn cell(&self) -> &Compartment {
        &self.rules.cell
    }

    pub fn open(&self, url: Url, scale: f32) -> WebView {
        // A tab whose first page is stopped has no page at all, and Servo then
        // ignores every later address. So each tab starts with an empty one.
        let webview = WebViewBuilder::new(&self.servo, self.rules.context.clone())
            .delegate(self.rules.clone())
            .clipboard_delegate(self.rules.clone())
            .hidpi_scale_factor(euclid::Scale::new(scale))
            .url(Url::parse("about:blank").expect("about:blank is valid"))
            .user_content_manager(self.stand_ins.clone())
            .build();
        self.rules.set_up(&webview);
        if url.as_str() != "about:blank" {
            self.navigate(&webview, url);
        }
        webview
    }

    /// Goes to an address the user gave. Files are offered, not opened.
    pub fn navigate(&self, webview: &WebView, url: Url) {
        if downloads::is_download(&url) {
            self.rules.push(Event::OfferDownload(url));
        } else {
            self.forget(webview);
            self.rules.used.borrow_mut().insert(webview.id());
            webview.load(url.clone());
            let webview = webview.clone();
            self.rules.wanted.borrow_mut().push(Wanted {
                webview,
                url,
                retry: false,
            });
        }
    }

    /// Drops what the user last asked of this tab.
    fn forget(&self, webview: &WebView) {
        self.rules
            .wanted
            .borrow_mut()
            .retain(|w| w.webview != *webview);
    }

    /// Call it when closing a tab.
    pub fn closed(&self, webview: &WebView) {
        self.forget(webview);
        self.rules.looks.borrow_mut().retain(|w| w != webview);
        self.rules.looking.borrow_mut().retain(|w| w != webview);
        let mut hiding = self.rules.hiding.borrow_mut();
        hiding.retain(|h| h.webview != *webview);
        self.rules.crashed.borrow_mut().remove(&webview.id());
        self.rules.watches.borrow_mut().remove(&webview.id());
        self.rules.used.borrow_mut().remove(&webview.id());
        self.rules.left_by_camera(webview.id());
        self.rules
            .early
            .borrow_mut()
            .retain(|(view, _)| view != webview);
    }

    /// The user's answer to [`Event::Camera`]. It counts for the page that is open now, or with
    /// `always` for its site. Too late if another page has come since.
    pub fn answer_camera(&self, webview: &WebView, site: &str, yes: bool) {
        let now = webview.url().and_then(|url| site_of(&url));
        if now.as_deref() != Some(site) || !self.waits_for_camera(webview) {
            return;
        }
        let event = if yes {
            "camera-allowed"
        } else {
            "camera-refused"
        };
        // Without a trace of it, nobody gets to see anything.
        let yes = self.rules.record(event, site, "") && yes;
        let refused = self
            .rules
            .with_camera(|gate| gate.answer(webview.id(), yes));
        give(refused, camera::Reply::Refused);
    }

    /// Whether the page in this tab waits for that answer.
    pub fn waits_for_camera(&self, webview: &WebView) -> bool {
        self.rules.camera.borrow().waits_for_user(webview.id())
    }

    /// Which tab the user sees, together with the sign that the camera is on. No other tab sees
    /// anything.
    pub fn camera_is_seen_by(&self, tab: Option<WebViewId>) {
        self.rules.with_camera(|gate| gate.show(tab));
    }

    /// The tab whose page sees through the camera now.
    pub fn camera_is_on(&self) -> Option<WebViewId> {
        self.rules.camera.borrow().on()
    }

    /// The user turns it off. The page cannot turn it on again until it is loaded anew.
    pub fn stop_camera(&self, webview: &WebView) {
        let site = webview.url().and_then(|url| site_of(&url));
        self.rules
            .record("camera-stopped", &site.unwrap_or_default(), "");
        let ended = self.rules.with_camera(|gate| gate.stop(webview.id()));
        give(ended, camera::Reply::Ended);
    }

    /// Whether the page in this tab has ended because of a mistake in the engine.
    // shortcut: a page process that is killed from outside is not reported by Servo 0.9.0, add
    // that when it is.
    pub fn has_crashed(&self, webview: &WebView) -> bool {
        let crashed = self.rules.crashed.borrow();
        crashed
            .get(&webview.id())
            .is_some_and(|url| *url == webview.url())
    }

    /// When `pump` has to be called next, even if nothing happens.
    pub fn next_work(&self) -> Option<Instant> {
        let hiding = self.rules.hiding.borrow();
        let due = |h: &Hiding| (h.round < ASK_AGAIN.len() || h.moves).then_some(h.next);
        let rests = self.rules.camera.borrow().rests_at();
        hiding.iter().filter_map(due).chain(rests).min()
    }

    /// Whether nothing was ever opened in this tab.
    pub fn is_unused(&self, webview: &WebView) -> bool {
        !self.rules.used.borrow().contains(&webview.id())
    }

    pub fn is_loading(&self, webview: &WebView) -> bool {
        let watches = self.rules.watches.borrow();
        !has_ended(webview.load_status()) && !watches.get(&webview.id()).is_some_and(|w| w.halted)
    }

    /// Warning signs of an address, before anything is requested.
    pub fn check(&self, url: &Url) -> Vec<Sign> {
        self.rules.check(url)
    }

    /// Hosts of ads and trackers that the page in a tab did not reach, and how many
    /// addresses there were blocked.
    pub fn blocked(&self, webview: &WebView) -> BTreeMap<String, usize> {
        let watches = self.rules.watches.borrow();
        let Some(watch) = watches.get(&webview.id()) else {
            return BTreeMap::new();
        };
        let counted = watch.blocked.iter();
        counted
            .map(|(host, seen)| (host.clone(), seen.len()))
            .collect()
    }

    /// Warning signs of the page in a tab.
    pub fn signs(&self, webview: &WebView) -> Vec<Sign> {
        let watches = self.rules.watches.borrow();
        match (watches.get(&webview.id()), webview.url()) {
            (Some(watch), Some(url)) => watch.all_signs(&url, &self.rules.profile.borrow().ledger),
            _ => Vec::new(),
        }
    }

    /// The user goes on in spite of a warning. It counts for this site until the
    /// window closes, up to the same level. Nothing happens unless it is on record.
    pub fn proceed(&self, warning: &Warning) -> bool {
        let site = site_of(&warning.url).unwrap_or_default();
        let detail = summary(warning.level, &warning.signs);
        if !self.rules.record("link-guard-continued", &site, &detail) {
            return false;
        }
        if warning.level == Level::Block {
            self.rules.raise(&site, &warning.signs);
        }
        if is_first_password(&warning.signs) {
            let mut profile = self.rules.profile.borrow_mut();
            let place = linkguard::password_place(&warning.url);
            profile.ledger.passwords.insert(place);
            let saved = profile.save();
            drop(profile);
            self.rules.tell_unsaved(saved);
        }
        let key = (site, warning.open);
        self.rules.accepted.borrow_mut().insert(key, warning.level);
        if !warning.open && !warning.form {
            self.navigate(&warning.webview, warning.url.clone());
        }
        true
    }

    /// Changes what the Trust Ledger holds about a site, as the user chose.
    pub fn change_trust(&self, site: &str, change: Change) -> std::io::Result<()> {
        let event = match change {
            Change::Lower => "site-lowered",
            Change::Quiet => "site-warnings-off",
            Change::WarnAgain => "site-warnings-on",
        };
        if !self.rules.record(event, site, "") {
            return Err(std::io::Error::other("it could not be recorded"));
        }
        let mut profile = self.rules.profile.borrow_mut();
        profile.ledger.change(site, change);
        profile.save()
    }

    /// Copies a command that was held back, after the user saw it.
    pub fn copy(&self, text: String) {
        if self.rules.record("clipboard-command-copied", "", "") {
            clipboard().set_text(text);
        }
    }

    /// Lets the engine work, then returns what happened.
    pub fn pump(&self) -> Vec<Event> {
        self.servo.spin_event_loop();
        for wanted in self.rules.wanted.borrow_mut().iter_mut() {
            if std::mem::take(&mut wanted.retry) {
                wanted.webview.load(wanted.url.clone());
            }
        }
        for webview in self.rules.looks.take() {
            let Some(url) = webview.url().filter(linkguard::covers) else {
                continue;
            };
            let (rules, id) = (self.rules.clone(), webview.id());
            self.rules.looking.borrow_mut().push(webview.clone());
            webview.evaluate_javascript(LOOK, move |answer| {
                let answer = match answer {
                    Ok(JSValue::String(answer)) => answer,
                    _ => String::new(),
                };
                rules.looked(id, &url, &answer);
            });
        }
        self.rules.hide_places();
        self.rules.with_camera(|gate| gate.rest(Instant::now()));
        for finished in self.receiver.try_iter() {
            let event = match finished {
                Finished::Download(id, result) => {
                    if let Ok(saved) = &result
                        && saved.quarantined
                    {
                        let why = saved.report.flags.join("; ");
                        self.rules.record("download-held", "", &why);
                    }
                    let mut profile = self.rules.profile.borrow_mut();
                    if let Some(record) = profile.downloads.iter_mut().find(|r| r.id == id) {
                        record.finish(&result);
                    }
                    drop(profile);
                    self.save_lists();
                    Event::Downloaded(id, result)
                }
                Finished::Xray(url, result) => Event::Xray(url, result),
                Finished::UpdateChecked(result) => Event::UpdateChecked(result),
                Finished::UpdateLooked(result) => Event::UpdateLooked(result),
                Finished::UpdateReady(result) => Event::UpdateReady(result),
                Finished::Lists(_, Ok(true)) => {
                    Event::Notice("New block lists are here. They work from the next start.".into())
                }
                Finished::Lists(true, Ok(false)) => {
                    Event::Notice("The block lists are the newest.".into())
                }
                Finished::Lists(false, Ok(false)) => continue,
                Finished::Camera(news) => {
                    self.rules.camera_saw(news);
                    continue;
                }
                Finished::Lists(_, Err(e)) => {
                    Event::Notice(format!("The block lists are the same as before. {e}"))
                }
                Finished::Arrived(arrival) => Event::Arrived(arrival),
                Finished::Answer(answer) => {
                    self.rules.diagnose(|d| d.answer(*answer));
                    Event::Changed
                }
                Finished::Looked(host, found) => {
                    self.rules.looked_up(&host, found);
                    continue;
                }
                Finished::Network(Ok(text)) => Event::Notice(text.into()),
                Finished::Network(Err(text)) => {
                    self.rules.record_page("network-failed", "", "");
                    Event::Notice(text)
                }
                Finished::HandedOff(to, site, outcome) => {
                    self.record_outcome(&to, &site, &outcome);
                    Event::HandedOff(to, outcome)
                }
            };
            self.rules.push(event);
        }
        self.rules.events.take()
    }

    /// Asks the window of `to` to open `url`, and starts that window with
    /// `program` if needed. Ends in [`Event::HandedOff`]. The attempt is on
    /// record before the address leaves this process, or it does not leave.
    pub fn hand_off(&self, to: Compartment, url: Url, program: Option<PathBuf>) {
        let from = self.cell().clone();
        let site = site_of(&url).unwrap_or_default();
        let early = if let Err(refusal) = handoff::check(&from, &to, &url) {
            Some(Outcome::Refused(refusal))
        } else if !self.rules.record("handoff-started", &site, &to.id()) {
            Some(Outcome::NotSent("it could not be recorded".into()))
        } else {
            None
        };
        if let Some(outcome) = early {
            self.record_outcome(&to, &site, &outcome);
            self.rules.push(Event::HandedOff(to, outcome));
            return;
        }
        let dir = self.base().join(to.id());
        self.spawn(move || {
            let outcome = handoff::send(&dir, &from, &to, &url, program.as_deref());
            Finished::HandedOff(to, site, outcome)
        });
    }

    /// The folder that holds the folders of all presets and Cells.
    pub fn base(&self) -> PathBuf {
        let profile = self.rules.profile.borrow();
        profile.dir.parent().unwrap_or(Path::new("")).to_owned()
    }

    fn record_outcome(&self, to: &Compartment, site: &str, outcome: &Outcome) {
        let (event, detail) = match outcome {
            Outcome::Accepted => ("handoff-accepted", String::new()),
            Outcome::Refused(why) => ("handoff-refused", format!(": {}", why.code())),
            Outcome::NotSent(_) => ("handoff-not-sent", String::new()),
            Outcome::Unknown(_) => ("handoff-unknown", String::new()),
        };
        self.rules
            .record(event, site, &format!("{}{detail}", to.id()));
    }

    /// Opens a page another window handed over, in a new tab. Nothing opens
    /// unless it is on record and the sender still waits for the answer.
    pub fn receive(&self, arrival: Arrival, scale: f32) -> Option<WebView> {
        let site = site_of(&arrival.url).unwrap_or_default();
        let from = arrival.from.as_ref().map_or("link".into(), Compartment::id);
        if !self.rules.record("handoff-received", &site, &from) {
            return None;
        }
        if !arrival.accept() {
            self.rules.record("handoff-expired", &site, &from);
            return None;
        }
        if downloads::is_download(&arrival.url) {
            self.rules.push(Event::OfferDownload(arrival.url));
            return None;
        }
        Some(self.open(arrival.url, scale))
    }

    /// Notes a decision the user made in the window.
    pub fn record(&self, event: &str, detail: &str) -> bool {
        self.rules.record(event, "", detail)
    }

    fn fetch(&self, url: Url, cookies: Option<String>) -> Fetch {
        Fetch {
            url,
            https_only: self.rules.https_only,
            user_agent: self.user_agent.clone(),
            exit: self.rules.exit.clone(),
            cookies,
        }
    }

    fn spawn(&self, work: impl FnOnce() -> Finished + Send + 'static) {
        let sender = self.sender.clone();
        let waker = self.waker.clone_box();
        thread::spawn(move || {
            // The receiver is gone only when the browser is closing.
            let _ = sender.send(work());
            waker.wake();
        });
    }

    /// Starts a download the user agreed to. Ends in [`Event::Downloaded`] with
    /// the returned number.
    pub fn download(&mut self, url: Url, dir: PathBuf) -> usize {
        let mut profile = self.rules.profile.borrow_mut();
        let id = 1 + profile.downloads.iter().map(|r| r.id).max().unwrap_or(0);
        // Old lines go first, but never one that is still at work.
        while profile.downloads.len() >= MAX_DOWNLOADS
            && let Some(old) = profile
                .downloads
                .iter()
                .position(|r| r.state != downloads::State::Running)
        {
            profile.downloads.remove(old);
        }
        profile.downloads.push(Record::new(id, &url, now()));
        drop(profile);
        self.save_lists();
        let progress = Arc::new(Progress::default());
        self.downloads.retain(|_, p| Arc::strong_count(p) > 1);
        self.downloads.insert(id, progress.clone());
        let cookies: Vec<_> = self
            .servo
            .site_data_manager()
            .cookies_for_url(url.clone(), CookieSource::HTTP)
            .iter()
            // The link may have come from another site, and Strict forbids that.
            .filter(|c| !c.same_site().is_some_and(|s| s.is_strict()))
            .map(|c| format!("{}={}", c.name(), c.value()))
            .collect();
        let fetch = self.fetch(url, (!cookies.is_empty()).then(|| cookies.join("; ")));
        self.spawn(move || {
            let result = downloads::download(fetch, &dir, &progress);
            Finished::Download(id, result)
        });
        id
    }

    /// How far a download has come, while it is at work.
    pub fn progress(&self, id: usize) -> Option<&Progress> {
        self.downloads
            .get(&id)
            .filter(|p| Arc::strong_count(p) > 1)
            .map(Arc::as_ref)
    }

    pub fn is_downloading(&self) -> bool {
        self.downloads.values().any(|p| Arc::strong_count(p) > 1)
    }

    /// Gives a file that was held back its real name, once that is on record.
    pub fn keep_download(&self, id: usize) -> std::io::Result<()> {
        if !self.record("download-kept-anyway", "") {
            return Err(std::io::Error::other("it could not be recorded"));
        }
        let mut profile = self.rules.profile.borrow_mut();
        if let Some(record) = profile.downloads.iter_mut().find(|r| r.id == id)
            && record.state == downloads::State::Held
        {
            record.path = downloads::release(&record.path)?;
            if let Some(name) = record.path.file_name() {
                record.name = name.to_string_lossy().into_owned();
            }
            record.state = downloads::State::Saved;
        }
        profile.save_lists()
    }

    /// Asks the project's page whether there is a newer release. Like all requests of
    /// Aegis, it takes the preset's way to the network, so in Tor mode it goes through Tor.
    pub fn check_updates(&self) {
        let (source, fetch) = (self.updates.clone(), self.fetch_updates());
        self.spawn(move || Finished::UpdateChecked(update::check(&source, &fetch)));
    }

    /// Does the same by itself after a window has opened, if the user wants it and it is time.
    /// Never in Tor and disposable windows: they do nothing that nobody asked for. The first
    /// time it waits longer: the user is told meanwhile, and can still turn it off.
    pub fn look_for_updates(&self) -> io::Result<Turn> {
        let on = self.with_profile(|p| p.settings.check_updates);
        if !on || !self.cell().keeps_data() {
            return Ok(Turn::Nothing);
        }
        let base = self.base();
        let turn = update::turn(&base, now())?;
        let calm = match turn {
            Turn::First => self.updates.calm * 4,
            Turn::Ask => self.updates.calm,
            Turn::Nothing => return Ok(turn),
        };
        let (source, fetch) = (self.updates.clone(), self.fetch_updates());
        let wanted = self.updates_wanted.clone();
        wanted.store(true, Ordering::Relaxed);
        self.spawn(move || {
            thread::sleep(calm);
            Finished::UpdateLooked(if wanted.load(Ordering::Relaxed) {
                update::look(&source, &fetch, &base, now())
            } else {
                Ok(None)
            })
        });
        Ok(turn)
    }

    /// Asks the authors of the block lists for newer ones, now or when it is time.
    pub fn renew_lists(&self, asked: bool) {
        let folder = lists_folder(&self.with_profile(|p| p.dir.clone()));
        if asked || blocker::is_due(&folder) {
            let (source, fetch) = (self.lists.clone(), self.fetch_updates());
            self.spawn(move || Finished::Lists(asked, blocker::renew(&source, &fetch, &folder)));
        }
    }

    /// Downloads the installer of `update`. Ends in [`Event::UpdateReady`].
    pub fn get_update(&self, update: Update) {
        let (source, fetch) = (self.updates.clone(), self.fetch_updates());
        let dir = update::folder(&self.base());
        self.spawn(move || Finished::UpdateReady(update::download(&source, &fetch, &update, &dir)));
    }

    fn fetch_updates(&self) -> Fetch {
        let blank = Url::parse("about:blank").expect("about:blank is valid");
        Fetch {
            https_only: true,
            ..self.fetch(blank, None)
        }
    }

    /// Requests `url` once more, without cookies, and reviews the answer.
    pub fn xray(&self, url: Url) {
        let fetch = self.fetch(url.clone(), None);
        self.spawn(move || {
            let findings = fetch
                .send()
                .map(|(url, response)| xray::review(response.headers(), url.scheme() == "https"));
            Finished::Xray(url, findings)
        });
    }

    /// Sites whose data Session Sweeper would clear. Changes nothing, except that
    /// sites seen for the first time start counting from now.
    pub fn sweep_preview(&self) -> Vec<String> {
        // Its data goes when the window closes, and visits are not kept.
        if !self.cell().keeps_data() {
            return Vec::new();
        }
        let stored: Vec<_> = self
            .servo
            .site_data_manager()
            .site_data(StorageType::all())
            .iter()
            .map(|site| site.name())
            .collect();
        let mut profile = self.rules.profile.borrow_mut();
        for site in &stored {
            profile.visits.entry(site.clone()).or_insert_with(now);
        }
        stale_sites(&stored, &profile.visits, &profile.settings, now())
    }

    pub fn sweep(&self, sites: &[String]) {
        let names: Vec<_> = sites.iter().map(String::as_str).collect();
        self.servo
            .site_data_manager()
            .clear_site_data(&names, StorageType::all());
        // The engine only marks cookies as expired, and would still write them to the
        // disk. Asking for the list makes it drop them.
        self.servo
            .site_data_manager()
            .site_data(StorageType::Cookies);
        let mut profile = self.rules.profile.borrow_mut();
        profile.visits.retain(|site, _| !sites.contains(site));
        profile
            .ledger
            .encrypted
            .retain(|site| !sites.contains(site));
        drop(profile);
        let count = format!("{} site(s)", sites.len());
        self.rules.record("site-data-cleared", "", &count);
    }

    /// Sites with data in this window: name, kinds of data, and the last visit.
    pub fn sites(&self) -> Vec<(String, String, Option<u64>)> {
        let profile = self.rules.profile.borrow();
        self.servo
            .site_data_manager()
            .site_data(StorageType::all())
            .iter()
            .map(|site| {
                let kinds = [
                    (StorageType::Cookies, "cookies"),
                    (StorageType::Local, "storage"),
                    (StorageType::Session, "tab storage"),
                ];
                let kinds: Vec<_> = kinds
                    .iter()
                    .filter(|(kind, _)| site.storage_types().contains(*kind))
                    .map(|(_, name)| *name)
                    .collect();
                let last = profile.visits.get(&site.name()).copied();
                (site.name(), kinds.join(", "), last)
            })
            .collect()
    }

    /// Clears cookies and storage of every site, and when it was visited.
    pub fn clear_sites(&self) {
        let sites: Vec<_> = self.sites().into_iter().map(|(name, ..)| name).collect();
        self.sweep(&sites);
        // Names without a dot, such as `localhost`, are in no list.
        self.servo.site_data_manager().clear_cookies(None);
        let mut profile = self.rules.profile.borrow_mut();
        profile.visits.clear();
        profile.ledger.encrypted.clear();
        profile.ledger.passwords.clear();
        let saved = profile.save();
        drop(profile);
        self.tell(saved);
    }

    pub fn clear_cache(&self) {
        self.servo.network_manager().clear_cache();
    }

    /// Takes over what the user chose. What matters for protection is on record first,
    /// or it does not change.
    pub fn set_settings(&self, new: Settings) -> Result<(), String> {
        let changes = self.with_profile(|p| new.protection_changes(&p.settings));
        for change in changes {
            if !self.record("setting-changed", &change) {
                return Err("The audit log could not be written, so nothing was changed.".into());
            }
        }
        if !new.developer {
            self.rules.diagnostics.take();
        }
        // The changed libraries read this one, here and in the page processes (D-046).
        self.servo.set_preference(
            "devtools_server_listen_address",
            PrefValue::Str(new.cross_site_cookies.join(" ")),
        );
        let no_cache = PrefValue::Bool(!new.cache);
        self.servo
            .set_preference("network_http_cache_disabled", no_cache);
        if !new.cache {
            self.clear_cache();
        }
        let wanted = new.check_updates;
        self.updates_wanted.store(wanted, Ordering::Relaxed);
        let saved = self.with_profile(|p| {
            p.history.expire(new.history_days, now());
            p.settings = new;
            p.save()
        });
        self.listen_for_answers();
        self.save_cookies();
        self.watch_films();
        self.show_motion();
        saved.map_err(|e| format!("Could not save the settings: {e}"))
    }

    /// Writes what is kept about visits.
    pub fn save_history(&self) {
        let saved = self.with_profile(Profile::save_history);
        self.tell(saved);
    }

    /// The same without waiting for the disk.
    pub fn save_history_soon(&self) {
        let saved = self.with_profile(Profile::save_history_soon);
        self.tell(saved);
    }

    pub fn save_lists(&self) {
        let saved = self.with_profile(|p| p.save_lists());
        self.tell(saved);
    }

    fn tell(&self, saved: std::io::Result<()>) {
        if let Err(e) = saved {
            self.rules
                .push(Event::Notice(format!("Could not save to the disk: {e}")));
        }
    }

    /// Adds a page to the bookmarks, or removes it. Returns whether it is there now.
    pub fn toggle_bookmark(&self, url: &Url, title: &str) -> bool {
        let there = self.with_profile(|p| {
            let before = p.bookmarks.len();
            p.bookmarks.retain(|b| b.url != url.as_str());
            before == p.bookmarks.len()
                && bookmarks::add(&mut p.bookmarks, url.as_str(), title, now())
        });
        self.save_lists();
        there
    }

    /// Adds a page to the reading list, or removes it. Returns whether it is there now.
    pub fn toggle_reading(&self, url: &Url, title: &str) -> bool {
        let there = self.with_profile(|p| {
            let list = &mut p.kept.reading;
            let before = list.len();
            list.retain(|b| b.url != url.as_str());
            before == list.len() && bookmarks::add(list, url.as_str(), title, now())
        });
        self.save_lists();
        there
    }

    /// Stops loading. What has arrived of the page stays.
    pub fn stop(&self, webview: &WebView) {
        self.forget(webview);
        webview.evaluate_javascript("window.stop()", |_| {});
    }

    /// Looks for words in a page: `Some(true)` goes back, `None` stays at the first match.
    /// Ends in [`Event::Found`].
    pub fn find(&self, webview: &WebView, words: &str, back: Option<bool>) {
        let words = serde_json::to_string(words).expect("a string always serializes");
        let back = back.map_or("null".into(), |b| b.to_string());
        let rules = Rc::downgrade(&self.rules);
        let id = webview.id();
        self.rules.looking.borrow_mut().push(webview.clone());
        webview.evaluate_javascript(format!("{FIND}({words}, {back})"), move |answer| {
            let Some(rules) = rules.upgrade() else { return };
            let mut looking = rules.looking.borrow_mut();
            let Some(at) = looking.iter().position(|w| w.id() == id) else {
                return;
            };
            let webview = looking.swap_remove(at);
            drop(looking);
            let numbers = match answer {
                Ok(JSValue::Array(numbers)) => numbers,
                _ => Vec::new(),
            };
            let number = |at: usize| match numbers.get(at) {
                Some(JSValue::Number(n)) => *n as usize,
                _ => 0,
            };
            rules.push(Event::Found(webview, number(0), number(1)));
        });
    }

    /// Runs a script of the user in a page. The answer goes to the console.
    pub fn run_script(&self, webview: &WebView, script: &str) {
        let id = webview.id();
        self.rules
            .diagnose(|d| d.message(id, ConsoleLogLevel::Log, &format!("> {script}"), true));
        let rules = Rc::downgrade(&self.rules);
        webview.evaluate_javascript(script, move |answer| {
            let Some(rules) = rules.upgrade() else { return };
            let (level, text) = match answer {
                Ok(value) => (ConsoleLogLevel::Log, diagnostics::value_text(&value)),
                Err(servo::JavaScriptEvaluationError::EvaluationFailure(Some(error))) => {
                    (ConsoleLogLevel::Error, error.message)
                }
                Err(e) => (ConsoleLogLevel::Error, format!("{e:?}")),
            };
            rules.diagnose(|d| d.message(id, level, &text, true));
            rules.push(Event::Changed);
        });
    }

    /// Has a page run `script`, and makes an event of the text that comes back.
    fn question(
        &self,
        webview: &WebView,
        script: String,
        read: impl Fn(WebViewId, String) -> Option<Event> + 'static,
    ) {
        let (rules, id) = (Rc::downgrade(&self.rules), webview.id());
        webview.evaluate_javascript(script, move |answer| {
            if let (Some(rules), Ok(JSValue::String(text))) = (rules.upgrade(), answer) {
                rules.events.borrow_mut().extend(read(id, text));
                rules.push(Event::Changed);
            }
        });
    }

    /// Draws the part of a page that is in view. Ends in [`Event::Picture`].
    pub fn picture(&self, webview: &WebView) {
        let rules = Rc::downgrade(&self.rules);
        webview.take_screenshot(None, move |picture| {
            if let Some(rules) = rules.upgrade() {
                rules.push(Event::Picture(picture.map_err(|e| format!("{e:?}"))));
            }
        });
    }

    /// Remembers the zoom of the page in front for its site, or forgets it if it is the usual one.
    pub fn keep_zoom(&self, webview: &WebView) {
        let Some(site) = webview.url().and_then(|u| site_of(&u)) else {
            return;
        };
        let percent = (webview.page_zoom() * 100.0).round() as u32;
        self.with_profile(|p| {
            if percent == p.settings.page_zoom {
                p.kept.zoom.remove(&site);
            } else if p.kept.zoom.len() < 1_000 || p.kept.zoom.contains_key(&site) {
                p.kept.zoom.insert(site, percent);
            }
        });
        self.save_lists();
    }

    /// Asks a page whether it can give its memory back and load again later. Ends in
    /// [`Event::Rests`], or in nothing if the user would lose something.
    pub fn may_rest(&self, webview: &WebView) {
        let sent = |watch: &Watch| watch.sent;
        let watches = self.rules.watches.borrow();
        let sent = watches.get(&webview.id()).is_some_and(sent);
        drop(watches);
        if !sent && !self.is_loading(webview) {
            self.question(webview, diagnostics::LOSES.into(), |id, answer| {
                (answer == "nothing").then_some(Event::Rests(id))
            });
        }
    }

    /// Asks a page for its timing and storage. Ends in [`Event::Inspected`].
    pub fn inspect(&self, webview: &WebView) {
        self.question(webview, diagnostics::INSPECT.into(), |id, text| {
            Inspection::read(&text).map(|found| Event::Inspected(id, Box::new(found)))
        });
    }

    /// Asks a page for its elements, and which of them is at `point`, in CSS pixels from the
    /// corner of its view. Ends in [`Event::Elements`].
    pub fn elements(&self, webview: &WebView, point: Option<(f32, f32)>) {
        let point = point.map_or("null".into(), |(x, y)| format!("[{x}, {y}]"));
        let script = format!("{}({point})", diagnostics::ELEMENTS);
        self.question(webview, script, |id, text| {
            Elements::read(&text).map(|found| Event::Elements(id, Box::new(found)))
        });
    }

    /// Asks a page about one element of that list. Ends in [`Event::Element`], without one
    /// if the page has changed since.
    pub fn element(&self, webview: &WebView, at: usize, name: &str) {
        let name = serde_json::to_string(name).expect("a string always serializes");
        let script = format!("{}({at}, {name})", diagnostics::ELEMENT);
        self.question(webview, script, |id, text| {
            Some(Event::Element(id, Element::read(&text).map(Box::new)))
        });
    }

    /// Asks a page for its HTML as it is now. Ends in [`Event::Source`].
    pub fn source(&self, webview: &WebView) {
        self.question(webview, diagnostics::SOURCE.into(), |id, text| {
            Some(Event::Source(id, text))
        });
    }

    /// Names and rules of the cookies that `url` would get. Their values are left out.
    pub fn cookies(&self, url: Url) -> Vec<CookieInfo> {
        let manager = self.servo.site_data_manager();
        let cookies = manager.cookies_for_url(url, CookieSource::HTTP);
        cookies
            .iter()
            .map(|c| {
                let mut rules = Vec::new();
                if c.secure() == Some(true) {
                    rules.push("HTTPS only".to_owned());
                }
                if c.http_only() == Some(true) {
                    rules.push("hidden from scripts".into());
                }
                if let Some(same) = c.same_site() {
                    rules.push(format!("SameSite {same}"));
                }
                let kept = c.max_age().is_some() || c.expires_datetime().is_some();
                rules.push(if kept { "kept" } else { "until closing" }.into());
                CookieInfo {
                    name: c.name().chars().take(200).collect(),
                    length: c.value().len(),
                    domain: c.domain().unwrap_or("this host").into(),
                    path: c.path().unwrap_or("/").into(),
                    rules: rules.join(", "),
                }
            })
            .collect()
    }

    /// What fills the memory of the engine, largest first, as text. For `examples/site.rs`.
    pub fn report_memory(&self, tell: impl Fn(String) + Send + 'static) {
        let told = servo_base::generic_channel::GenericCallback::new(move |report| {
            let report: servo::profile_traits::mem::MemoryReportResult = match report {
                Ok(report) => report,
                Err(e) => return tell(format!("no report: {e:?}")),
            };
            for process in report.results {
                let mut sizes = std::collections::BTreeMap::<String, usize>::new();
                for part in process.reports {
                    // Without the address, which would be a page that the user visits.
                    let path = part.path.iter().filter(|p| !p.contains("url("));
                    let path = path.map(String::as_str).collect::<Vec<_>>().join("/");
                    *sizes.entry(format!("{:?} {path}", part.kind)).or_default() += part.size;
                }
                let mut sizes: Vec<_> = sizes
                    .into_iter()
                    .filter(|(_, size)| *size > 1 << 20)
                    .collect();
                sizes.sort_by_key(|(_, size)| std::cmp::Reverse(*size));
                for (path, size) in sizes {
                    tell(format!("{} {:>6} MB {path}", process.pid, size >> 20));
                }
            }
        });
        if let Ok(told) = told {
            self.servo.create_memory_report(told);
        }
    }

    /// Reads or clears what the developer tools collected.
    pub fn with_diagnostics<T>(&self, change: impl FnOnce(&mut Diagnostics) -> T) -> T {
        change(&mut self.rules.diagnostics.borrow_mut())
    }

    /// Takes over whether Windows is dark, for tabs that open later too.
    pub fn set_system_dark(&self, dark: bool) {
        self.rules.system_dark.set(dark);
    }

    /// Tells all pages whether the user wants less motion now.
    pub fn show_motion(&self) {
        let less = self.with_profile(|p| wants_less_motion(self.rules.preset, &p.settings));
        if self.less_motion.replace(less) != less {
            self.servo
                .set_preference(LESS_MOTION, PrefValue::Bool(less));
        }
    }

    /// Tells an open page which colors the user wants now.
    pub fn show_theme(&self, webview: &WebView) {
        self.rules.show_theme(webview);
    }

    /// Reads or changes this Cell's settings and visit times.
    pub fn with_profile<T>(&self, change: impl FnOnce(&mut Profile) -> T) -> T {
        change(&mut self.rules.profile.borrow_mut())
    }

    /// Saves everything, or deletes everything in a disposable Cell. Tabs must be
    /// dropped first, or the engine stays alive and does not write its cookies.
    pub fn close(self) -> std::io::Result<()> {
        *net::LISTENER.lock() = None;
        self.rules.events.take();
        self.rules.wanted.take();
        self.rules.looks.take();
        self.rules.looking.take();
        self.rules.hiding.take();
        for (_, load) in self.rules.held.take().into_values().flatten() {
            self.rules.refuse(load, "Aegis closes");
        }
        for progress in self.downloads.values() {
            progress.cancel();
        }
        let forgets = self.with_profile(|p| p.settings.forget_on_close) && self.cell().keeps_data();
        if forgets {
            self.with_profile(|p| {
                p.history = Default::default();
                p.history.unsaved = true;
                p.downloads.clear();
                p.last_tabs = Default::default();
                p.kept.zoom.clear();
            });
            self.clear_sites();
            self.rules.events.take();
        }
        let result = self.with_profile(|p| {
            p.save()?;
            p.save_history()?;
            p.save_lists()
        });
        let dir = self.with_profile(|p| p.dir.clone());
        let unwanted = match self.cell().kind {
            Kind::Disposable(_) => Some(dir),
            // An answer that was still on its way may have brought another cookie, and
            // the engine writes its files last.
            _ => forgets.then(|| dir.join("engine")),
        };
        // Servo waits forever for a page whose process has died or does not answer.
        // Cookies are safe by then (patch 78). shortcut: remove when Servo gives up itself.
        let (done, waiting) = channel::<()>();
        std::thread::spawn(move || {
            if waiting.recv_timeout(Duration::from_secs(10)) == Err(RecvTimeoutError::Timeout) {
                std::process::exit(1);
            }
        });
        drop(self);
        drop(done);
        result.and(unwanted.map_or(Ok(()), |dir| cell::remove(&dir)))
    }
}
