//! Runs the Servo engine under a preset's rules. The window (or a test) owns the
//! tabs and reacts to [`Event`]s; every rule is applied here, below the window.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use content_security_policy::Destination;
use http::{HeaderMap, HeaderValue, Method, StatusCode};
use servo::{
    AuthenticationRequest, CookieSource, CreateNewWebViewRequest, EmbedderControl,
    EmbedderControlId, EventLoopWaker, NavigationRequest, Opts, PermissionRequest, Preferences,
    RenderingContext, Servo, ServoBuilder, StorageType, WebResourceLoad, WebResourceResponse,
    WebView, WebViewBuilder, WebViewDelegate, is_reg_domain,
};
use url::Url;

use crate::downloads::{self, Fetch, Saved};
use crate::links;
use crate::preset::{Preset, Surface};
use crate::profile::{Profile, now, stale_sites};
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
}

/// What a worker thread sends back. Events can hold tabs, which must stay on the
/// main thread, so workers have a type of their own.
enum Finished {
    Download(usize, Result<Saved, String>),
    Xray(Url, Result<Vec<Finding>, String>),
}

pub struct Config {
    pub preset: &'static Preset,
    pub profile: Profile,
    pub waker: Box<dyn EventLoopWaker>,
    pub context: Rc<dyn RenderingContext>,
    /// Extra host names, in hosts-file format. Used by the tests.
    pub host_file: Option<PathBuf>,
}

/// State the engine's callbacks need.
struct Rules {
    preset: &'static Preset,
    profile: RefCell<Profile>,
    context: Rc<dyn RenderingContext>,
    events: RefCell<Vec<Event>>,
    wanted: RefCell<Vec<Wanted>>,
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
    sender: Sender<Finished>,
    receiver: Receiver<Finished>,
    downloads: usize,
}

fn preferences(preset: &Preset) -> Preferences {
    let mut prefs = Preferences {
        network_enforce_tls_enabled: preset.https_only(),
        ..Preferences::default()
    };
    // Servers on this computer rarely have certificates.
    prefs.network_enforce_tls_localhost = false;
    prefs.network_enforce_tls_onion = true;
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
        if host == "localhost" || host.starts_with("127.") || host == "[::1]" {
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

    fn request_navigation(&self, _: WebView, request: NavigationRequest) {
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
            self.push(Event::Notice(format!(
                "Blocked a link to a '{}:' address.",
                url.scheme()
            )));
        }
    }

    fn load_web_resource(&self, webview: WebView, load: WebResourceLoad) {
        let request = load.request();
        let url = request.url.as_url().clone();
        if request.is_for_main_frame {
            self.started(&webview, &url);
        }
        // Servo's certificate error page asks this address to accept the site. The
        // button does nothing in Servo 0.9.0; this keeps it so if Servo repairs it.
        if url.scheme() == "chrome" && url.path() == "allowcert" {
            load.intercept(WebResourceResponse::new(url)).cancel();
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
    pub fn new(config: Config) -> Self {
        // An error means a provider is already installed, which is just as good.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let prefs = preferences(config.preset);
        let user_agent = prefs.user_agent.clone();
        let servo = ServoBuilder::default()
            .opts(Opts {
                config_dir: Some(config.profile.dir.join("engine")),
                host_file: config.host_file,
                ..Opts::default()
            })
            .preferences(prefs)
            .event_loop_waker(config.waker.clone_box())
            .build();
        let events = config
            .profile
            .problems
            .iter()
            .cloned()
            .map(Event::Notice)
            .collect();
        let (sender, receiver) = channel();
        Self {
            servo,
            rules: Rc::new(Rules {
                preset: config.preset,
                profile: RefCell::new(config.profile),
                context: config.context,
                events: RefCell::new(events),
                wanted: RefCell::default(),
            }),
            waker: config.waker,
            user_agent,
            sender,
            receiver,
            downloads: 0,
        }
    }

    pub fn preset(&self) -> &'static Preset {
        self.rules.preset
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
        let mut events = self.rules.events.take();
        events.extend(self.receiver.try_iter().map(|finished| match finished {
            Finished::Download(id, result) => Event::Downloaded(id, result),
            Finished::Xray(url, result) => Event::Xray(url, result),
        }));
        events
    }

    fn fetch(&self, url: Url, cookies: Option<String>) -> Fetch {
        Fetch {
            url,
            https_only: self.rules.preset.https_only(),
            user_agent: self.user_agent.clone(),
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
    }

    /// Reads or changes this preset's settings and visit times.
    pub fn with_profile<T>(&self, change: impl FnOnce(&mut Profile) -> T) -> T {
        change(&mut self.rules.profile.borrow_mut())
    }

    /// Saves everything. Tabs must be dropped first, or the engine stays alive
    /// and does not write its cookies.
    pub fn close(self) -> std::io::Result<()> {
        self.rules.events.take();
        self.rules.wanted.take();
        self.rules.profile.borrow().save()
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
