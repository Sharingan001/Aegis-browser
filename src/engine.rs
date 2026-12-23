//! Runs the Servo engine under the rules of a Cell's preset. The window (or a test) owns the
//! tabs and reacts to [`Event`]s; every rule is applied here, below the window.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use arti_client::config::{CfgPath, TorClientConfigBuilder};
use content_security_policy::Destination;
use http::{HeaderMap, HeaderValue, Method, StatusCode};
use servo::{
    AuthenticationRequest, CookieSource, CreateNewWebViewRequest, EmbedderControl,
    EmbedderControlId, EventLoopWaker, NavigationRequest, Opts, PermissionRequest, Preferences,
    RenderingContext, Servo, ServoBuilder, ServoDelegate, StorageType, WebResourceLoad,
    WebResourceResponse, WebView, WebViewBuilder, WebViewDelegate, is_reg_domain,
};
use url::Url;

use crate::cell::{self, Cell as Compartment, Kind};
use crate::downloads::{self, Fetch, Saved};
use crate::handoff::{self, Arrival, Outcome};
use crate::links;
use crate::preset::{Preset, Surface};
use crate::profile::{Profile, now, stale_sites};
use crate::relay::{self, Route};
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
    Notice(String),
    Downloaded(usize, Result<Saved, String>),
    Xray(Url, Result<Vec<Finding>, String>),
    /// Another window hands over a page. Give it to [`Engine::receive`].
    Arrived(Arrival),
    /// How handing a page to another window ended.
    HandedOff(Compartment, Outcome),
}

/// What a worker thread sends back. Events can hold tabs, which must stay on the
/// main thread, so workers have a type of their own.
enum Finished {
    Download(usize, Result<Saved, String>),
    Xray(Url, Result<Vec<Finding>, String>),
    Arrived(Arrival),
    HandedOff(Compartment, String, Outcome),
    Network(relay::News),
}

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
}

/// State the engine's callbacks need.
struct Rules {
    cell: Compartment,
    preset: &'static Preset,
    profile: RefCell<Profile>,
    context: Rc<dyn RenderingContext>,
    events: RefCell<Vec<Event>>,
    wanted: RefCell<Vec<Wanted>>,
    /// The current minute, and how many entries pages caused in it.
    page_entries: Cell<(u64, u32)>,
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
    waker: Box<dyn EventLoopWaker>,
    user_agent: String,
    proxy: String,
    sender: Sender<Finished>,
    receiver: Receiver<Finished>,
    downloads: usize,
}

fn preferences(preset: &Preset, proxy: &str) -> Preferences {
    let mut prefs = Preferences {
        network_enforce_tls_enabled: preset.https_only(),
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
    prefs.js_asmjs_enabled = false;
    if preset.surface >= Surface::S3 {
        prefs.js_disable_jit = true;
        prefs.js_wasm_enabled = false;
    }
    prefs
}

/// The site an address belongs to (`example.co.uk`), or its host for IP
/// addresses and single names.
pub fn site_of(url: &Url) -> Option<String> {
    let host = url.host_str()?;
    if let Some(url::Host::Domain(_)) = url.host() {
        let mut rest = host;
        while !is_reg_domain(rest) {
            match rest.split_once('.') {
                Some((_, parent)) => rest = parent,
                None => return Some(host.to_owned()),
            }
        }
        return Some(rest.to_owned());
    }
    Some(host.to_owned())
}

/// Turns typed text into an address. Words become a DuckDuckGo search only when
/// `search` is set; otherwise they are refused.
pub fn parse_address(text: &str, search: bool) -> Option<Url> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Ok(url) = Url::parse(text)
        && (matches!(url.scheme(), "http" | "https") || text == "about:blank")
    {
        return Some(url);
    }
    if !text.contains(char::is_whitespace)
        && !text.contains("://")
        && let Ok(mut url) = Url::parse(&format!("https://{text}"))
        && let Some(host) = url.host_str()
    {
        // Few onion services have certificates. Tor encrypts the way to them.
        let bare = host == "localhost" || host.starts_with("127.") || host == "[::1]";
        if bare || downloads::is_onion(&url) {
            url.set_scheme("http").ok()?;
            return Some(url);
        }
        if host.contains('.') {
            return Some(url);
        }
    }
    search.then(|| {
        Url::parse_with_params("https://duckduckgo.com/html/", [("q", text)])
            .expect("the search address is valid")
    })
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
        let Some(site) = site_of(url) else { return };
        let mut profile = self.profile.borrow_mut();
        let last = profile.visits.insert(site, now()).unwrap_or(0);
        // Saving hourly is enough for a rule that counts days.
        if now().saturating_sub(last) > 3600
            && let Err(e) = profile.save()
        {
            drop(profile);
            self.push(Event::Notice(format!("Could not save visit times: {e}")));
        }
    }
}

impl Rules {
    /// Servo 0.9.0 connects WebSockets without the proxy. All of them would bypass
    /// Tor. Without Tor, those that need no name looked up are let through.
    fn is_leaking_websocket(&self, load: &WebResourceLoad) -> bool {
        let request = load.request();
        let upgrade = request.headers.get("upgrade");
        let name = request.url.as_url().domain();
        upgrade.is_some_and(|u| u.as_bytes().eq_ignore_ascii_case(b"websocket"))
            && (self.preset.uses_tor() || name.is_some_and(|n| n != "localhost"))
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
        load.intercept(WebResourceResponse::new(url)).cancel();
        None
    }
}

/// Requests that belong to no tab, such as those of shared workers.
impl ServoDelegate for Rules {
    fn load_web_resource(&self, load: WebResourceLoad) {
        self.permitted(load);
    }
}

impl WebViewDelegate for Rules {
    fn notify_new_frame_ready(&self, _: WebView) {
        self.push(Event::Redraw);
    }

    fn notify_url_changed(&self, webview: WebView, url: Url) {
        self.record_visit(&url);
        self.started(&webview, &url);
        self.progressed(&webview);
    }

    fn notify_page_title_changed(&self, _: WebView, _: Option<String>) {
        self.push(Event::Changed);
    }

    fn notify_load_status_changed(&self, webview: WebView, _: servo::LoadStatus) {
        self.progressed(&webview);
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

    fn notify_crashed(&self, _: WebView, reason: String, _: Option<String>) {
        self.push(Event::Notice(format!("This page crashed: {reason}")));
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
        let Some(load) = self.permitted(load) else {
            return;
        };
        let request = load.request();
        let url = request.url.as_url().clone();
        if request.is_for_main_frame {
            self.started(&webview, &url);
        }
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
            let mut headers = HeaderMap::new();
            headers.insert(
                "content-type",
                HeaderValue::from_static("text/html; charset=utf-8"),
            );
            headers.insert("cache-control", HeaderValue::from_static("no-store"));
            // Otherwise the next request would name the uncleaned address.
            headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
            let response = WebResourceResponse::new(url)
                .headers(headers)
                .status_code(StatusCode::OK);
            let mut answer = load.intercept(response);
            answer.send_body_data(links::forwarding_page(&cleaned).into_bytes());
            answer.finish();
        }
    }

    fn request_create_new(&self, parent: WebView, request: CreateNewWebViewRequest) {
        let webview = request
            .builder(self.context.clone())
            .delegate(parent.delegate())
            .hidpi_scale_factor(parent.hidpi_scale_factor())
            .build();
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

    fn request_authentication(&self, _: WebView, request: AuthenticationRequest) {
        let host = request.url().host_str().unwrap_or("This site").to_owned();
        self.push(Event::Notice(format!(
            "{host} asks for a browser sign-in (HTTP authentication), which Aegis does not support yet."
        )));
    }

    fn show_embedder_control(&self, webview: WebView, control: EmbedderControl) {
        self.push(Event::Control(webview, control));
    }

    fn hide_embedder_control(&self, _: WebView, id: EmbedderControlId) {
        self.push(Event::HideControl(id));
    }
}

impl Engine {
    /// Fails when the preset's only way to the network cannot be set up.
    pub fn new(config: Config) -> std::io::Result<Self> {
        // An error means a provider is already installed, which is just as good.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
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
            Route::EncryptedDns(resolver, config.dns_roots)
        };
        let proxy = relay::start(route, move |news| {
            let (waker, sender) = &told;
            if sender.send(Finished::Network(news)).is_ok()
                && let Ok(waker) = waker.lock()
            {
                waker.wake();
            }
        })?;
        let prefs = preferences(preset, &proxy);
        let user_agent = prefs.user_agent.clone();
        let servo = ServoBuilder::default()
            .opts(Opts {
                // Without a folder, the engine keeps site data in memory.
                config_dir: config
                    .cell
                    .keeps_data()
                    .then(|| config.profile.dir.join("engine")),
                host_file: config.host_file,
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
        let id = config.cell.id();
        let rules = Rules {
            cell: config.cell,
            preset,
            profile: RefCell::new(config.profile),
            context: config.context,
            events: RefCell::new(events),
            wanted: RefCell::default(),
            page_entries: Cell::default(),
        };
        rules.record("window-opened", "", &id);
        let rules = Rc::new(rules);
        servo.set_delegate(rules.clone());
        Ok(Self {
            servo,
            rules,
            proxy,
            waker: config.waker,
            user_agent,
            sender,
            receiver,
            downloads: 0,
        })
    }

    pub fn preset(&self) -> &'static Preset {
        self.rules.preset
    }

    pub fn cell(&self) -> &Compartment {
        &self.rules.cell
    }

    pub fn open(&self, url: Url, scale: f32) -> WebView {
        WebViewBuilder::new(&self.servo, self.rules.context.clone())
            .delegate(self.rules.clone())
            .hidpi_scale_factor(euclid::Scale::new(scale))
            .url(url)
            .build()
    }

    /// Goes to an address the user gave. Files are offered, not opened.
    pub fn navigate(&self, webview: &WebView, url: Url) {
        if downloads::is_download(&url) {
            self.rules.push(Event::OfferDownload(url));
        } else {
            self.forget(webview);
            webview.load(url.clone());
            let webview = webview.clone();
            self.rules.wanted.borrow_mut().push(Wanted {
                webview,
                url,
                retry: false,
            });
        }
    }

    /// Drops what the user last asked of this tab. Call it when closing one.
    pub fn forget(&self, webview: &WebView) {
        self.rules
            .wanted
            .borrow_mut()
            .retain(|w| w.webview != *webview);
    }
    /// Lets the engine work, then returns what happened.
    pub fn pump(&self) -> Vec<Event> {
        self.servo.spin_event_loop();
        for wanted in self.rules.wanted.borrow_mut().iter_mut() {
            if std::mem::take(&mut wanted.retry) {
                wanted.webview.load(wanted.url.clone());
            }
        }
        for finished in self.receiver.try_iter() {
            let event = match finished {
                Finished::Download(id, result) => {
                    if let Ok(saved) = &result
                        && saved.quarantined
                    {
                        let why = saved.report.flags.join("; ");
                        self.rules.record("download-held", "", &why);
                    }
                    Event::Downloaded(id, result)
                }
                Finished::Xray(url, result) => Event::Xray(url, result),
                Finished::Arrived(arrival) => Event::Arrived(arrival),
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
        let from = arrival.from.id();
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
            https_only: self.rules.preset.https_only(),
            user_agent: self.user_agent.clone(),
            proxy: self.proxy.clone(),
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
        self.downloads += 1;
        let id = self.downloads;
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
        self.spawn(move || Finished::Download(id, downloads::download(fetch, &dir)));
        id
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
        let mut profile = self.rules.profile.borrow_mut();
        profile.visits.retain(|site, _| !sites.contains(site));
        drop(profile);
        let count = format!("{} site(s)", sites.len());
        self.rules.record("site-data-cleared", "", &count);
    }

    /// Reads or changes this Cell's settings and visit times.
    pub fn with_profile<T>(&self, change: impl FnOnce(&mut Profile) -> T) -> T {
        change(&mut self.rules.profile.borrow_mut())
    }

    /// Saves everything, or deletes everything in a disposable Cell. Tabs must be
    /// dropped first, or the engine stays alive and does not write its cookies.
    pub fn close(self) -> std::io::Result<()> {
        self.rules.events.take();
        self.rules.wanted.take();
        let result = self.rules.profile.borrow().save();
        let unwanted = matches!(self.cell().kind, Kind::Disposable(_))
            .then(|| self.rules.profile.borrow().dir.clone());
        // Servo waits forever for a page whose process has died or does not answer.
        // shortcut: this session's cookies are then lost; remove when Servo gives up itself.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_text_becomes_an_address_or_a_search() {
        let go = |text: &str| parse_address(text, true).map(String::from);
        assert_eq!(go("example.com").unwrap(), "https://example.com/");
        assert_eq!(
            go(" http://example.com/a ").unwrap(),
            "http://example.com/a"
        );
        assert_eq!(go("localhost:8080/x").unwrap(), "http://localhost:8080/x");
        assert_eq!(go("127.0.0.1:1").unwrap(), "http://127.0.0.1:1/");
        assert_eq!(go("abc.onion").unwrap(), "http://abc.onion/");
        assert_eq!(
            go("rust & servo").unwrap(),
            "https://duckduckgo.com/html/?q=rust+%26+servo"
        );
        assert_eq!(go("about:blank").unwrap(), "about:blank");
        assert_eq!(go(""), None);
        // Never opened directly: these reach the disk or run code.
        assert!(
            go("file:///C:/secret.txt")
                .unwrap()
                .starts_with("https://duckduckgo.com/")
        );
        assert_eq!(parse_address("javascript:alert(1)", false), None);
        assert_eq!(parse_address("two words", false), None);
    }

    #[test]
    fn sites_follow_the_public_suffix_list() {
        let site = |url: &str| site_of(&Url::parse(url).unwrap()).unwrap();
        assert_eq!(site("https://a.b.example.co.uk/"), "example.co.uk");
        assert_eq!(site("https://example.com/"), "example.com");
        assert_eq!(site("http://127.0.0.1:80/"), "127.0.0.1");
        assert_eq!(site("http://localhost/"), "localhost");
        assert_eq!(site_of(&Url::parse("about:blank").unwrap()), None);
    }
}
