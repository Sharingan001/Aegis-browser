//! The Aegis window: tabs, address bar, panels and Aegis's own pages. Questions and
//! warnings appear in a bar above the page, never inside it, so a page cannot imitate them.

use std::collections::VecDeque;
use std::error::Error;
use std::fmt::Debug;
use std::mem;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui_glow::EguiGlow;
use egui_winit::accesskit_winit;
use euclid::{Point2D, Rect, Size2D};
use servo::{
    AuthenticationRequest, ColorPicker, ContextMenu, ContextMenuAction, Cursor, DevicePoint,
    EmbedderControl, EmbedderControlId, InputMethodControl, OffscreenRenderingContext,
    PermissionRequest, RenderingContext, SelectElement, SimpleDialog, WebView, WebViewId,
    WindowRenderingContext,
};
use url::Url;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::platform::windows::{
    CornerPreference, EventLoopBuilderExtWindows, IconExtWindows, WindowAttributesExtWindows,
};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{CursorIcon, Icon, ResizeDirection, UserAttentionType, Window, WindowId};

use crate::address::{parse_address, site_of, without_password};
use crate::audit::Entry;
use crate::bookmarks::Bookmark;
use crate::cell::Cell;
use crate::downloads::{CANCELLED, State};
use crate::engine::{Config, Engine, Event, Warning};
use crate::handoff::Outcome;
use crate::history::{Found, Suggestion, suggest};
use crate::ledger::{Change, Finding as Sign, Level, Site};
use crate::linkguard::level;
use crate::palette::{Action, Scope};
use crate::profile::{Kept, LastTab, Profile};
use crate::settings::{Background, Motion, Settings, Startup};
use crate::system::{animations, now, transparency};
use crate::theme::{self, icon};
use crate::update::{self, Turn, Update};
use crate::xray::Finding;

mod act;
mod bar;
mod beat;
mod column;
mod controls;
mod dock;
mod glass;
mod input;
mod motion;
mod pages;
mod panels;
mod prefs;
mod shots;
mod side;
mod start;
mod tabs;
mod times;
mod view;
mod wheel;
mod widgets;

use act::{blank, start};
use bar::Field;
pub use controls::{Report, check_controls};
use pages::{Pages, Typed};
use shots::Shots;
use view::View;
pub(crate) use view::own_color;

const MAX_TABS: usize = 50;
/// Closed tabs that can be opened again, and notices that can be read again.
const MAX_KEPT: usize = 50;
/// How often history and open tabs are written while the window is open.
const SAVE_EVERY: Duration = Duration::from_secs(30);
/// A minimized window is not drawn more often than this.
const SELDOM: Duration = Duration::from_secs(1);
/// How long the window says how to leave the full screen.
const FULL_SCREEN_HINT: Duration = Duration::from_secs(5);

#[derive(Debug)]
enum Wake {
    /// The engine has something to do.
    Engine,
    /// A screen reader, or another program that reads windows, wants something.
    Reader(accesskit_winit::WindowEvent),
}

impl From<accesskit_winit::Event> for Wake {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Reader(event.window_event)
    }
}

#[derive(Clone)]
struct Waker(EventLoopProxy<Wake>);

impl servo::EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn servo::EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        // Fails only once the window has closed.
        let _ = self.0.send_event(Wake::Engine);
    }
}

/// Aegis's own pages. They are part of the interface, so no site can open or read them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Start,
    Settings,
    History,
    Bookmarks,
    Downloads,
}

impl Page {
    const NAMED: [(Self, &'static str); 4] = [
        (Self::Settings, "Settings"),
        (Self::History, "History"),
        (Self::Bookmarks, "Bookmarks"),
        (Self::Downloads, "Downloads"),
    ];

    fn named(name: &str) -> Option<Self> {
        let name = name.trim_end_matches('/');
        let mut pages = Self::NAMED.iter();
        let found = pages.find(|(_, title)| title.eq_ignore_ascii_case(name));
        found.map(|(page, _)| *page)
    }

    /// Nothing for the start page.
    fn title(self) -> Option<&'static str> {
        let mut pages = Self::NAMED.iter();
        pages
            .find(|(page, _)| *page == self)
            .map(|(_, title)| *title)
    }

    fn icon(self) -> char {
        match self {
            Self::Start => icon::ADD,
            Self::Settings => icon::SETTINGS,
            Self::History => icon::HISTORY,
            Self::Bookmarks => icon::STAR,
            Self::Downloads => icon::DOWNLOAD,
        }
    }

    fn is_for(self, cell: &Cell) -> bool {
        cell.keeps_data() || !matches!(self, Self::History | Self::Bookmarks)
    }
}

struct Tab {
    /// Stays the same when a tab that rested gets a new view.
    id: u64,
    view: WebView,
    /// What the user opened in place of a site. It shows only while the tab is empty. A tab
    /// that a page opened never has one, because pages may write in it.
    own: Option<Page>,
    /// A tab of the last time, which loads when the user looks at it.
    sleeping: Option<LastTab>,
    icon: Option<egui::TextureHandle>,
    /// Pinned tabs come before all others.
    pinned: bool,
    /// Since when it is not in front, or when it was last asked whether it can rest.
    left: Option<Instant>,
}

impl Tab {
    fn new(view: WebView, own: Option<Page>) -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Self {
            id: LAST.fetch_add(1, Ordering::Relaxed),
            view,
            own,
            sleeping: None,
            icon: None,
            pinned: false,
            left: None,
        }
    }

    /// The page of Aegis that is on screen in this tab, if any.
    fn page(&self) -> Option<Page> {
        let empty = self
            .view
            .url()
            .is_none_or(|url| url.as_str() == "about:blank");
        self.own.filter(|_| empty && self.sleeping.is_none())
    }

    fn title(&self) -> Option<String> {
        if let Some(page) = self.page() {
            return page.title().map(str::to_owned);
        }
        let title = match &self.sleeping {
            Some(last) => Some(last.title.clone()),
            None => self.view.page_title(),
        };
        title
            .filter(|t| !t.trim().is_empty())
            .or_else(|| self.address())
    }

    /// What the engine says it shows.
    fn url(&self) -> Option<Url> {
        self.view.url().map(without_password)
    }

    /// The address of the site, if there is one.
    fn address(&self) -> Option<String> {
        if let Some(last) = &self.sleeping {
            return Some(last.url.clone());
        }
        let url = self.url()?;
        matches!(url.scheme(), "http" | "https").then(|| url.into())
    }
}

/// The search in a page.
#[derive(Default)]
struct Find {
    words: String,
    focus: bool,
    current: usize,
    count: usize,
}

/// The menu of a right click on a page.
struct Menu {
    control: ContextMenu,
    at: egui::Pos2,
}

/// Draws the page on the window at a place in pixels, and the size of the page.
type Picture = (
    Box<dyn Fn(&egui_glow::glow::Context, euclid::default::Rect<i32>) + Send + Sync>,
    euclid::default::Size2D<i32>,
);

/// Known pages for what is being typed.
struct Suggestions {
    found: Vec<Suggestion>,
    picked: Option<usize>,
    /// What they belong to, and where it is.
    field: Field,
    below: egui::Rect,
}

impl Suggestions {
    fn look(&mut self, text: &str, open: &[(String, String)], engine: &Engine, on: bool) {
        self.picked = None;
        self.found = if on {
            engine.with_profile(|p| suggest(text, open, &p.history, &p.bookmarks, 6))
        } else {
            Vec::new()
        };
    }
}

/// Whether this window opens again after it was closed, with its tabs.
#[derive(Clone, Copy, PartialEq)]
enum Again {
    No,
    /// The window opens itself again.
    Itself,
    /// An installer closes it and opens it again.
    Updated,
}

enum Full {
    User,
    /// This page asked for the whole screen.
    Page(WebView),
}

/// What the user wants to clear.
#[derive(Clone, Debug)]
struct Clear {
    /// How far back. Without a number, everything.
    hours: Option<u64>,
    history: bool,
    downloads: bool,
    tabs: bool,
    sites: bool,
    cache: bool,
}

impl Default for Clear {
    fn default() -> Self {
        Self {
            hours: Some(1),
            history: true,
            downloads: true,
            tabs: true,
            sites: false,
            cache: true,
        }
    }
}

/// The bar above the page. One question at a time; others wait their turn.
enum Panel {
    Palette {
        query: String,
    },
    Posture,
    /// What Aegis knows about the site in front.
    Site {
        url: Url,
    },
    Xray {
        url: Url,
        result: Option<Result<Vec<Finding>, String>>,
    },
    Sweep {
        sites: Vec<String>,
    },
    Offer {
        url: Url,
        signs: Vec<Sign>,
    },
    Guard {
        warning: Warning,
        /// The extra step before going on to a blocked page.
        sure: bool,
    },
    Command {
        origin: String,
        text: String,
        sign: Sign,
    },
    Trust {
        site: String,
        signs: Vec<Sign>,
        sites: Vec<(String, Site)>,
    },
    HandOff {
        url: Url,
        targets: Vec<Cell>,
    },
    Cells {
        named: Vec<Cell>,
        name: String,
    },
    Audit {
        check: Result<(), String>,
        newest: Vec<Entry>,
        total: usize,
    },
    Updates {
        result: Option<Result<Option<Update>, String>>,
        /// The user agreed, and the installer is being downloaded.
        loading: bool,
    },
    About,
    Clear(Clear),
    Restore {
        settings: Box<Settings>,
        bookmarks: Vec<Bookmark>,
        kept: Kept,
        /// What the backup changes about protection.
        changes: Vec<String>,
    },
    /// Changes a bookmark, a folder or a shortcut.
    Edit {
        what: Edited,
        title: String,
        url: String,
        folder: String,
    },
    /// Asks before something that cannot be undone.
    Confirm {
        title: String,
        text: String,
        yes: &'static str,
        does: Option<Box<Do>>,
    },
    Dialog {
        origin: String,
        dialog: SimpleDialog,
    },
    Select {
        select: SelectElement,
    },
    Color {
        origin: String,
        picker: ColorPicker,
        color: [u8; 3],
    },
    Permission {
        origin: String,
        request: PermissionRequest,
    },
    /// A site of the internet wants to reach this computer or its network.
    Near {
        site: String,
        host: String,
        view: WebView,
    },
    /// A page wants to see through the camera, which is off until the user answers.
    Camera {
        site: String,
        view: WebView,
        /// When the user first saw it.
        since: Option<Instant>,
    },
    SignIn {
        request: AuthenticationRequest,
        user: String,
        password: String,
        signs: Vec<Sign>,
    },
}

/// What an edit panel is about.
enum Edited {
    /// A shortcut on the start page, or a new one.
    Tile(Option<usize>),
    /// The bookmark of this address.
    Bookmark(String),
    /// The folder with this name, or a new one.
    Folder(String),
}

/// A short message above the page, and what can be done about it.
struct Notice {
    since: Instant,
    text: String,
    does: Option<(&'static str, Box<Do>)>,
}

impl Panel {
    /// Whether it waits for an answer. Aegis's own panels do not push it away.
    fn is_question(&self) -> bool {
        !matches!(
            self,
            Self::Palette { .. }
                | Self::Posture
                | Self::Site { .. }
                | Self::Xray { .. }
                | Self::Sweep { .. }
                | Self::Trust { .. }
                | Self::HandOff { .. }
                | Self::Cells { .. }
                | Self::Audit { .. }
                | Self::Updates { loading: false, .. }
                | Self::About
                | Self::Clear(_)
                | Self::Edit { .. }
        )
    }
}

/// What the user did in the interface, carried out after it is drawn.
enum Do {
    /// Lets the page that asks see something, now or always.
    AllowCamera(bool),
    StopCamera,
    Run(Action),
    /// Goes to what was typed, in the tab in front.
    Go(String),
    /// Opens an address in a new tab, which may stay behind.
    Open(String, bool),
    Show(usize),
    Close(usize),
    /// Closes all tabs from the second number on, but not the first.
    CloseOthers(usize, usize),
    CloseThem(Vec<WebViewId>),
    Reload(usize),
    /// Opens a closed tab again, or forgets all of them.
    Reopen(usize),
    ForgetClosed,
    Duplicate(usize),
    MoveTab(usize, usize),
    /// Pins a tab, or no longer.
    Pin(usize),
    /// Shows the other tab with this address, or opens it here.
    Switch(String),
    /// Asks whether to download.
    Offer(Url),
    Download(Url),
    Cancel(usize),
    Retry(usize),
    Keep(usize),
    /// Takes a download out of the bar, and out of the list.
    PutAway(usize),
    Forget(usize),
    ForgetDownloads,
    ShowFile(PathBuf),
    OpenFile(PathBuf),
    PickDownloads,
    /// Shows where Windows lets the user choose a browser.
    DefaultBrowser,
    Sweep(Vec<String>),
    Clear(Clear),
    Set(Box<Settings>),
    DeleteVisits(Vec<u64>),
    ExportHistory(Vec<Found>),
    /// Gives the bookmark of this address a new title, address and folder, or removes it.
    EditBookmark(String, Option<(String, String, String)>),
    /// Puts a bookmark in the place of another one, or in a folder.
    ShiftBookmark(usize, usize),
    FileBookmark(usize, String),
    /// Renames a folder. Without an old name it makes one, without a new one it removes it.
    Folder(String, String),
    /// Takes a page out of the reading list.
    ReadDone(String),
    MoveTile(usize, usize),
    /// Changes, adds or removes a shortcut on the start page.
    EditTile(Option<usize>, Option<(String, String)>),
    ExportBookmarks,
    ImportBookmarks,
    BackUp,
    PickBackup,
    Restore(Box<Settings>, Vec<Bookmark>, Kept),
    Update(Update),
    HandOff(Cell, Url),
    /// Opens the window with this id.
    OpenCell(String),
    DeleteCell(Cell),
    /// Goes on in spite of a warning, and may turn off cautions for the site.
    Proceed(bool),
    Trust(String, Change),
    WipeLog,
    Ask(Box<Panel>),
    Accept,
    Dismiss,
    ClearNotice,
    ClearNotices,
    NoticeButton,
    /// Looks for the words in the find box: backwards, forwards, or anew.
    Find(Option<bool>),
    CloseFind,
    Menu(ContextMenuAction),
    /// Runs a script of the user in the page in front.
    Script(String),
    /// Asks the page in front for what the developer tools show.
    Inspect,
    /// Lists the elements of the page, and finds the one at this point of it.
    Elements(Option<(f32, f32)>),
    Element(usize, String),
    Profiler,
    Copy(String),
    /// Puts the text of the clipboard in this field, and may go there.
    Paste(Field, bool),
    ClearCache,
    /// Opens this part of the sidebar, or closes it.
    Side(String),
    /// Shows only icons in the column of tabs, or names, too.
    Fold(bool),
    /// Opens the settings at this place.
    Section(pages::Section),
    /// Chooses the picture of the start page, or removes it.
    Picture(bool),
    Restart,
    Quit,
    /// Moves the window with the pointer.
    Move,
    Minimize,
    Maximize,
}

struct Browser {
    egui: EguiGlow,
    // Tabs must go before the engine, and both before the window.
    tabs: Vec<Tab>,
    full: Option<Full>,
    /// Before it filled the whole screen.
    was_maximized: bool,
    full_at: Instant,
    engine: Option<Engine>,
    page_context: Rc<OffscreenRenderingContext>,
    window_context: Rc<WindowRenderingContext>,
    times: Option<times::Times>,
    minimized: bool,
    active: usize,
    /// Closed tabs of this session, the newest last.
    closed: Vec<LastTab>,
    address: String,
    editing: bool,
    focus_address: bool,
    page_has_keys: bool,
    suggestions: Suggestions,
    panel: Option<Panel>,
    waiting: VecDeque<Panel>,
    pages: Pages,
    /// The developer tools are open.
    dock: bool,
    find: Option<Find>,
    menu: Option<Menu>,
    tooltip: Option<(EmbedderControlId, String)>,
    /// The field of the page that an input method may write in.
    ime: Option<InputMethodControl>,
    composing: bool,
    notice: Option<Notice>,
    /// Notices of this session with their times, the newest first.
    notices: VecDeque<(u64, String)>,
    shown_downloads: Vec<usize>,
    downloads_dir: PathBuf,
    /// The settings that the running engine was started with.
    applied: Settings,
    /// Small pictures of the last sites. Only those may have one, as of this version of the
    /// history.
    shots: Shots,
    last_sites: (Option<u64>, Vec<String>),
    /// Whether menus and panels let the page shine through.
    glass: bool,
    /// Whether anything may be animated.
    moving: bool,
    saved_at: Instant,
    /// Open the window again after closing it.
    again: Again,
    /// Where the sidebar lies above the page, in points.
    side: egui::Rect,
    /// Where the page is, in physical pixels.
    page: Rect<f32, servo::DevicePixel>,
    /// How wide it is laid out. That is less while it slides away from what opens beside it.
    page_width: u32,
    mouse: DevicePoint,
    /// The pointer is on the border that resizes the window.
    border: Option<ResizeDirection>,
    /// What is left of the last turns of the wheel, and when some of it was sent.
    wheel: (f64, f64),
    wheel_at: Instant,
    movement: wheel::Movement,
    /// When the interface has to be drawn again without an event, such as for a tooltip.
    draw_at: Arc<Mutex<Option<Instant>>>,
    drawn: Instant,
    modifiers: ModifiersState,
    window: Window,
}

struct App {
    cell: Cell,
    profile: Option<Profile>,
    first: Url,
    downloads_dir: PathBuf,
    proxy: EventLoopProxy<Wake>,
    browser: Option<Browser>,
    failure: Option<String>,
}

fn no_graphics(e: impl Debug) -> String {
    format!(
        "Aegis cannot draw on this computer ({e:?}). A newer driver of the graphics card may help. \
         Look for it in Windows Update, under Advanced options > Optional updates, or on the website of \
         the computer's maker."
    )
}

/// Opens the browser and returns when its window closes.
pub fn run(
    cell: Cell,
    profile: Profile,
    first: Url,
    downloads_dir: PathBuf,
) -> Result<(), Box<dyn Error>> {
    let event_loop = EventLoop::with_user_event()
        .with_msg_hook(wheel::see_message)
        .build()?;
    let mut app = App {
        cell,
        profile: Some(profile),
        first,
        downloads_dir,
        proxy: event_loop.create_proxy(),
        browser: None,
        failure: None,
    };
    event_loop.run_app(&mut app)?;
    app.failure.map_or(Ok(()), |failure| Err(failure.into()))
}

impl App {
    fn start(&mut self, event_loop: &ActiveEventLoop) -> Result<Browser, Box<dyn Error>> {
        // The installer puts it beside the program. Without it, Windows shows its own.
        let icon = std::env::current_exe()
            .ok()
            .and_then(|p| Icon::from_path(p.with_file_name("aegis.ico"), None).ok());
        let window = event_loop.create_window(
            Window::default_attributes()
                .with_title(format!("Aegis {}", self.cell.label()))
                .with_window_icon(icon)
                .with_inner_size(LogicalSize::new(1200.0, 800.0))
                .with_min_inner_size(LogicalSize::new(480.0, 360.0))
                // Aegis draws its own title bar, which holds the tabs.
                .with_decorations(false)
                .with_undecorated_shadow(true)
                // Screen readers must be told of it before it is there.
                .with_visible(false)
                .with_corner_preference(CornerPreference::Round),
        )?;
        let size = window.inner_size();
        let window_context = Rc::new(
            WindowRenderingContext::new_with_refresh_driver(
                event_loop.display_handle()?,
                window.window_handle()?,
                size,
                Rc::new(beat::Beat::new(self.cell.preset.uses_tor())),
            )
            .map_err(no_graphics)?,
        );
        window_context.make_current().map_err(no_graphics)?;
        let page_context = Rc::new(window_context.offscreen_context(size));
        let mut egui = EguiGlow::new(event_loop, page_context.glow_gl_api(), None, None, false);
        let reader = self.proxy.clone();
        egui.egui_winit.init_accesskit(event_loop, &window, reader);
        window.set_visible(true);
        egui.egui_ctx
            .options_mut(|options| options.zoom_with_keyboard = false);
        let draw_at = Arc::new(Mutex::new(None));
        let next = draw_at.clone();
        // The only way to ask for a redraw. `has_requested_repaint` is also true for one that is
        // due much later, such as for the blinking cursor, and acting on it keeps a core busy.
        egui.egui_ctx.set_request_repaint_callback(move |info| {
            let at = Instant::now().checked_add(info.delay);
            if let (Some(at), Ok(mut next)) = (at, next.lock()) {
                *next = Some(next.map_or(at, |n: Instant| n.min(at)));
            }
        });
        let engine = Engine::new(Config {
            cell: self.cell.clone(),
            profile: self
                .profile
                .take()
                .ok_or("the window was already started")?,
            waker: Box::new(Waker(self.proxy.clone())),
            context: page_context.clone(),
            dns_roots: crate::relay::public_roots(),
            tor: Default::default(),
            host_file: None,
            certificates: None,
            counts_as_internet: None,
            cameras: Arc::new(crate::camera::Windows),
        })?;
        let (settings, last) =
            engine.with_profile(|p| (p.settings.clone(), mem::take(&mut p.last_tabs)));
        let updates = engine.look_for_updates();
        if settings.renew_lists && engine.cell().keeps_data() {
            engine.renew_lists(false);
        }
        let mut browser = Browser {
            egui,
            tabs: Vec::new(),
            full: None,
            was_maximized: false,
            full_at: Instant::now(),
            engine: Some(engine),
            page_context,
            window_context,
            times: times::Times::new(),
            minimized: false,
            active: 0,
            closed: Vec::new(),
            address: String::new(),
            editing: false,
            focus_address: false,
            page_has_keys: true,
            suggestions: Suggestions {
                found: Vec::new(),
                picked: None,
                field: Field::default(),
                below: egui::Rect::NOTHING,
            },
            panel: None,
            waiting: VecDeque::new(),
            pages: Pages::default(),
            dock: false,
            find: None,
            menu: None,
            tooltip: None,
            ime: None,
            composing: false,
            notice: None,
            notices: VecDeque::new(),
            shown_downloads: Vec::new(),
            downloads_dir: self.downloads_dir.clone(),
            applied: settings.clone(),
            moving: false,
            shots: Shots::default(),
            last_sites: (None, Vec::new()),
            glass: false,
            saved_at: Instant::now(),
            again: Again::No,
            side: egui::Rect::NOTHING,
            page: Rect::zero(),
            page_width: 0,
            mouse: DevicePoint::zero(),
            border: None,
            wheel: (0.0, 0.0),
            wheel_at: Instant::now(),
            movement: wheel::Movement::default(),
            draw_at,
            drawn: Instant::now(),
            modifiers: ModifiersState::empty(),
            window,
        };
        browser.apply_look();
        if settings.start_background == Background::Picture {
            browser.load_picture();
        }
        let asked = self.first.as_str() != "about:blank";
        let restore = last.restarting || settings.startup == Startup::LastTabs;
        if !asked && restore && !last.tabs.is_empty() {
            browser.restore_tabs(last.tabs);
            browser.show_tab(last.active);
        } else {
            let pinned = last.tabs.into_iter().filter(|t| t.pinned);
            browser.restore_tabs(pinned.collect());
            let at_home = !asked && settings.startup == Startup::Home;
            let home = parse_address(&settings.home, None).filter(|_| at_home);
            let first = home.unwrap_or(self.first.clone());
            let empty = first.as_str() == "about:blank";
            let scale = browser.window.scale_factor() as f32;
            let view = browser.engine().open(first, scale);
            browser.add_tab(Tab::new(view, Some(Page::Start)), false);
            browser.pages.start.focus = empty;
        }
        match updates {
            // The settings say who learns what by it.
            Ok(Turn::First) => {
                let text = "Aegis is checking for updates.";
                browser.tell_with(text, Some(("Settings", Do::Section(pages::Section::About))));
            }
            Ok(Turn::Ask | Turn::Nothing) => {}
            Err(e) => browser.tell(format!("Could not check for updates: {e}")),
        }
        Ok(browser)
    }
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.browser.is_none() {
            match self.start(event_loop) {
                Ok(browser) => self.browser = Some(browser),
                Err(e) => {
                    self.failure = Some(e.to_string());
                    event_loop.exit();
                }
            }
        }
    }

    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        if let (StartCause::ResumeTimeReached { .. }, Some(browser)) = (cause, &self.browser) {
            browser.window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let mut at = None;
        if let Some(browser) = &mut self.browser {
            at = browser.draw_at.lock().ok().and_then(|at| *at);
            if let Some(work_at) = browser.engine().next_work() {
                if work_at <= Instant::now() {
                    browser.pump();
                }
                let next = browser.engine().next_work();
                at = at.into_iter().chain(next).min();
            }
            at = at.into_iter().chain(browser.rest_tabs()).min();
            if browser.engine().with_profile(|p| p.history.unsaved) {
                let save_at = browser.saved_at + SAVE_EVERY;
                if save_at <= Instant::now() {
                    browser.save_session();
                } else {
                    at = Some(at.map_or(save_at, |at: Instant| at.min(save_at)));
                }
            }
        }
        event_loop.set_control_flow(at.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, wake: Wake) {
        if let Some(browser) = &mut self.browser {
            if let Wake::Reader(event) = wake {
                browser.on_reader(event);
            }
            browser.pump();
            if browser.tabs.is_empty() {
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(browser) = &mut self.browser else {
            return;
        };
        if event == WindowEvent::CloseRequested {
            browser.quit();
        } else {
            browser.on_event(event);
        }
        browser.pump();
        if browser.tabs.is_empty() {
            event_loop.exit();
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        let Some(mut browser) = self.browser.take() else {
            return;
        };
        // Saving takes a moment that nobody should have to watch.
        browser.window.set_visible(false);
        let again = browser.again;
        let base = browser.engine().base();
        let saved = browser.shut_down();
        drop(browser);
        if let Err(e) = saved {
            self.failure = Some(format!("Could not save the profile: {e}"));
        } else if again == Again::Itself {
            self.failure = start(&self.cell).err();
        } else if again == Again::Updated && self.cell.keeps_data() {
            // Otherwise the update opens the usual window. The tabs are kept in any case.
            let _ = update::open_again(&base, &self.cell);
        }
    }
}

/// `https://host` for messages that must name who is asking.
fn origin_of(webview: &WebView) -> String {
    webview
        .url()
        .map_or("This page".into(), |url| match url.host_str() {
            Some(_) => url.origin().ascii_serialization(),
            None => "This page".into(),
        })
}

fn file_name(url: &Url) -> String {
    url.path_segments()
        .and_then(|mut s| s.next_back())
        .filter(|s| !s.is_empty())
        .unwrap_or("file")
        .into()
}

/// Makes a site's icon as large as a tab shows it, by averaging what falls on each point.
/// `bytes` is the size of one pixel in `data`, and `read` its color.
fn small_icon(
    (width, height): (usize, usize),
    data: &[u8],
    bytes: usize,
    read: impl Fn(&[u8]) -> [u8; 4],
) -> Option<egui::ColorImage> {
    const SIDE: usize = 32;
    if width == 0 || height == 0 || data.len() < width.checked_mul(height)?.checked_mul(bytes)? {
        return None;
    }
    let part = |i: usize, whole: usize| {
        let from = i * whole / SIDE;
        from..((i + 1) * whole / SIDE).max(from + 1)
    };
    let mut pixels = Vec::with_capacity(SIDE * SIDE);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (mut sum, mut count) = ([0u64; 4], 0u64);
            for row in part(y, height) {
                for column in part(x, width) {
                    let at = (row * width + column) * bytes;
                    let [r, g, b, a] = read(&data[at..at + bytes]).map(u64::from);
                    // Hidden pixels must not color their neighbors.
                    for (sum, value) in sum.iter_mut().zip([r * a, g * a, b * a, a]) {
                        *sum += value;
                    }
                    count += 1;
                }
            }
            let [r, g, b, a] = sum;
            let color = |c: u64| c.checked_div(a).unwrap_or(0) as u8;
            pixels.push(egui::Color32::from_rgba_unmultiplied(
                color(r),
                color(g),
                color(b),
                (a / count) as u8,
            ));
        }
    }
    Some(egui::ColorImage::new([SIDE, SIDE], pixels))
}

impl Browser {
    fn engine(&self) -> &Engine {
        self.engine
            .as_ref()
            .expect("the engine runs until shut_down")
    }

    fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    fn position(&self, view: &WebView) -> Option<usize> {
        self.tabs.iter().position(|t| t.view == *view)
    }

    fn scope(&self, settings: &Settings) -> Scope {
        let cell = self.engine().cell();
        Scope {
            preset: cell.preset,
            keeps_data: cell.keeps_data(),
            developer: settings.developer,
        }
    }

    /// Says something in the bar above the page.
    fn tell(&mut self, text: impl Into<String>) {
        self.tell_with(text, None);
    }

    /// Says something, with a button for what can be done about it.
    fn tell_with(&mut self, text: impl Into<String>, does: Option<(&'static str, Do)>) {
        let text = text.into();
        self.notices.push_front((now(), text.clone()));
        self.notices.truncate(MAX_KEPT);
        self.notice = Some(Notice {
            since: Instant::now(),
            text,
            does: does.map(|(name, does)| (name, Box::new(does))),
        });
        self.window.request_redraw();
    }

    /// Puts theme, sizes and motion in place.
    fn apply_look(&mut self) {
        let settings = self.engine().with_profile(|p| p.settings.clone());
        let system = self.window.theme() == Some(winit::window::Theme::Dark);
        let dark = settings.theme.is_dark(system);
        self.engine().set_system_dark(system);
        for tab in &self.tabs {
            self.engine().show_theme(&tab.view);
        }
        // Nobody sees what moves in a minimized window, and it would cost power.
        self.moving = !self.minimized
            && match settings.motion {
                Motion::System => animations(),
                Motion::On => true,
                Motion::Off => false,
            };
        self.glass = glass::works()
            && match settings.glass {
                Motion::System => transparency(),
                Motion::On => true,
                Motion::Off => false,
            };
        // Aegis's own pages and lists go as far as those of sites.
        let step = wheel::points_each_step();
        let ctx = &self.egui.egui_ctx;
        ctx.options_mut(|o| o.input_options.line_scroll_speed = step);
        theme::apply(
            ctx,
            &settings,
            dark,
            self.moving,
            self.glass,
            own_color(self.engine().cell(), &settings),
        );
        self.window.request_redraw();
    }

    /// Whether the tabs lie above the page now.
    fn tabs_above(&self) -> bool {
        let wanted = self.engine().with_profile(|p| p.settings.tabs_above);
        wanted || self.egui.egui_ctx.content_rect().width() < view::ROOM
    }

    /// Ends pictures of sites that are not among the last ones any more, such as after the
    /// history was cleared. Returns the site in front, if it may have a picture.
    fn sort_shots(&mut self, settings: &Settings) -> Option<String> {
        let engine = self.engine();
        let may = shots::allowed(engine.cell(), settings);
        let version = engine.with_profile(|p| p.history.version);
        let host = self.tab().filter(|t| t.page().is_none());
        let host = host.and_then(Tab::url);
        let host = host.and_then(|url| url.host_str().map(str::to_owned));
        let host = host.map(|h| h.strip_prefix("www.").unwrap_or(&h).to_owned());
        let version = may.then_some(version);
        if version.is_none() || version != self.last_sites.0 {
            let last = if may {
                self.engine().with_profile(|p| p.history.recent_sites(3))
            } else {
                Vec::new()
            };
            let last: Vec<_> = last.iter().map(Found::host).collect();
            self.shots.keep(&mut self.egui.painter, &last);
            self.last_sites = (version, last);
        }
        host.filter(|host| self.last_sites.1.contains(host))
    }

    fn shut_down(&mut self) -> std::io::Result<()> {
        let _ = self.window_context.make_current();
        self.panel = None;
        self.waiting.clear();
        self.menu = None;
        self.ime = None;
        self.full = None;
        self.tabs.clear();
        let result = self.engine.take().map_or(Ok(()), Engine::close);
        self.egui.destroy();
        result
    }

    /// Adds a tab, at the end or beside the one in front. One that stays `behind` does not come to the front.
    fn add_tab(&mut self, tab: Tab, behind: bool) {
        let mut at = self.tabs.len();
        if self.engine().with_profile(|p| p.settings.tabs_beside) {
            // Pinned tabs stay before the others.
            let pins = self.tabs.iter().filter(|t| t.pinned).count();
            at = at.min((self.active + 1).max(pins));
        }
        let empty = tab.page() == Some(Page::Start);
        let mut tab = tab;
        if behind {
            tab.left = Some(Instant::now());
            tab.view.hide();
        }
        self.tabs.insert(at, tab);
        if !behind {
            self.show_tab(at);
            self.pages.start.focus = empty;
        }
    }

    /// Adds the tabs of the last time. Each loads when it is shown.
    fn restore_tabs(&mut self, tabs: Vec<LastTab>) {
        for last in tabs.into_iter().take(MAX_TABS) {
            let view = self
                .engine()
                .open(blank(), self.window.scale_factor() as f32);
            let mut tab = Tab::new(view, Some(Page::Start));
            tab.pinned = last.pinned;
            tab.sleeping = Some(last);
            tab.view.hide();
            self.tabs.push(tab);
        }
    }

    /// Asks tabs that nobody looked at for long whether they can give their memory back. Returns
    /// when the next one is due.
    fn rest_tabs(&mut self) -> Option<Instant> {
        let minutes = self.engine().with_profile(|p| p.settings.rest_tabs);
        let after = Duration::from_secs(60 * u64::from(minutes));
        if after.is_zero() {
            return None;
        }
        let now = Instant::now();
        let mut due = Vec::new();
        let mut next = None;
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            let rests = tab.sleeping.is_some() || tab.page().is_some() || tab.pinned;
            let Some(left) = tab.left.filter(|_| !rests) else {
                continue;
            };
            let mut at = left + after;
            if at <= now {
                due.push(index);
                // What it holds now can be sent or stopped later.
                tab.left = Some(now);
                at = now + after;
            }
            next = Some(next.map_or(at, |next: Instant| next.min(at)));
        }
        for index in due {
            let view = &self.tabs[index].view;
            // A question about this page may wait for the user.
            if self.panel.is_none() && self.waiting.is_empty() && !self.engine().has_crashed(view) {
                self.engine().may_rest(view);
            }
        }
        next
    }

    /// Ends the page of a tab in the back. Its name and picture stay, and it loads when the user
    /// opens it.
    fn rest_tab(&mut self, view: WebViewId) {
        let scale = self.window.scale_factor() as f32;
        let tab = self.tabs.iter().position(|t| t.view.id() == view);
        let Some(index) = tab.filter(|i| *i != self.active) else {
            return;
        };
        let tab = &self.tabs[index];
        let Some(url) = tab
            .address()
            .filter(|_| !tab.pinned && tab.sleeping.is_none())
        else {
            return;
        };
        let title = tab.title().unwrap_or_default();
        let empty = self.engine().open(blank(), scale);
        empty.hide();
        let tab = &mut self.tabs[index];
        let old = mem::replace(&mut tab.view, empty);
        tab.own = Some(Page::Start);
        tab.sleeping = Some(LastTab {
            url,
            title,
            pinned: false,
        });
        self.engine().closed(&old);
        self.drop_warning(&old);
        self.window.request_redraw();
    }

    /// Adds a page from another window. It takes the place of an unused tab.
    fn add_arrived(&mut self, view: WebView) {
        let unused = self.tabs.len() == 1
            && (!self.editing || self.address.is_empty())
            && self.pages.start.text.is_empty()
            && self
                .tab()
                .is_some_and(|t| t.page() == Some(Page::Start) && self.engine().is_unused(&t.view));
        self.add_tab(Tab::new(view, Some(Page::Start)), false);
        self.pages.start.focus = false;
        if unused {
            self.close_tab(0);
        }
    }

    fn show_tab(&mut self, index: usize) {
        self.active = index.min(self.tabs.len().saturating_sub(1));
        self.waiting.retain(|p| !matches!(p, Panel::Select { .. }));
        if matches!(self.panel, Some(Panel::Select { .. })) {
            self.panel = None;
            self.next_question();
        }
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            if i == self.active {
                tab.left = None;
                tab.view.show();
                tab.view.set_focused(true);
            } else {
                tab.left.get_or_insert_with(Instant::now);
                tab.view.set_focused(false);
                tab.view.hide();
            }
        }
        self.editing = false;
        self.pages.start = Typed::default();
        self.wheel = (0.0, 0.0);
        self.menu = None;
        self.find = None;
        self.tooltip = None;
        self.ime = None;
        self.pages.capturing = None;
        if self.full.is_some() {
            self.leave_full_screen();
        }
        if let Some(tab) = self.tabs.get_mut(self.active)
            && let Some(last) = tab.sleeping.take()
        {
            let view = tab.view.clone();
            match parse_address(&last.url, None) {
                Some(url) => self.engine().navigate(&view, url),
                None => self.tell("A tab of the last time could not be opened."),
            }
        }
        self.page_has_keys = !self.is_warned() && self.tab().is_some_and(|t| t.page().is_none());
        self.fit_page();
        self.update_title();
        self.look_after_camera();
        let asks = self.tab().map(|t| t.view.clone());
        if let Some(view) = asks.filter(|view| self.engine().waits_for_camera(view))
            && let Some(site) = view.url().and_then(|url| site_of(&url))
        {
            self.ask_for_camera(view, site);
        }
        self.window.request_redraw();
    }

    fn close_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            let tab = self.tabs.remove(index);
            if let Some(url) = tab.address() {
                let title = tab.title().unwrap_or_default();
                self.closed.push(LastTab {
                    url,
                    title,
                    pinned: false,
                });
                if self.closed.len() > MAX_KEPT {
                    self.closed.remove(0);
                }
            }
            self.engine().closed(&tab.view);
            self.drop_warning(&tab.view);
            if index < self.active {
                self.active -= 1;
            } else if index == self.active {
                self.show_tab(index);
            }
            self.window.request_redraw();
        }
    }

    fn new_tab(&mut self) {
        if self.has_room() {
            let view = self
                .engine()
                .open(blank(), self.window.scale_factor() as f32);
            self.add_tab(Tab::new(view, Some(Page::Start)), false);
        }
    }

    /// Gives the page its place. The engine does nothing if that is as before.
    fn fit_page(&self) {
        let size = self.page.size;
        if size.width >= 1.0
            && size.height >= 1.0
            && let Some(tab) = self.tab()
        {
            paint::lay_out_for(Some(self.page_width));
            tab.view
                .resize(PhysicalSize::new(size.width as u32, size.height as u32));
        }
    }

    /// Shows a page's question now, or after the one already on screen. Pages
    /// that ask endlessly are cut off; a dropped question counts as refused.
    fn ask(&mut self, panel: Panel) {
        if self.waiting.len() < 5 {
            self.waiting.push_back(panel);
        }
        self.next_question();
    }

    /// Describes the window to a screen reader only while there is one, and does what it asks for.
    fn on_reader(&mut self, event: accesskit_winit::WindowEvent) {
        use accesskit_winit::WindowEvent::*;
        match event {
            InitialTreeRequested => self.egui.egui_ctx.enable_accesskit(),
            ActionRequested(action) => self.egui.egui_winit.on_accesskit_action_request(action),
            AccessibilityDeactivated => self.egui.egui_ctx.disable_accesskit(),
        }
        self.window.request_redraw();
    }

    /// Whether a warning about the page in front is on screen. Until it is
    /// answered, nothing typed reaches the page.
    fn is_warned(&self) -> bool {
        let front = self.tab().map(|t| &t.view);
        matches!(&self.panel, Some(Panel::Guard { warning, .. }) if front == Some(&warning.webview))
    }

    /// Shows a warning before any other question. One that is there already stays,
    /// unless the new one is stronger, so no page can swap it under the pointer.
    fn warn(&mut self, warning: Warning) {
        let same = |p: &Panel| matches!(p, Panel::Guard { warning: w, .. } if w.webview == warning.webview);
        let weaker =
            |p: &Panel| matches!(p, Panel::Guard { warning: w, .. } if w.level < warning.level);
        if let Some(there) = self.panel.iter().chain(&self.waiting).find(|p| same(p)) {
            if !weaker(there) {
                return;
            }
            let tab = warning.webview.clone();
            self.drop_warning(&tab);
        }
        let panel = Panel::Guard {
            warning,
            sure: false,
        };
        match &self.panel {
            Some(Panel::Guard { .. }) => self.waiting.push_front(panel),
            _ => self.waiting.extend(self.panel.replace(panel)),
        }
        if self.is_warned() {
            self.page_has_keys = false;
        }
        self.window.request_redraw();
    }

    /// Forgets a warning about `tab`, because the user went elsewhere.
    fn drop_warning(&mut self, tab: &WebView) {
        let about =
            |p: &Panel| matches!(p, Panel::Guard { warning, .. } if warning.webview == *tab);
        self.waiting.retain(|p| !about(p));
        if self.panel.as_ref().is_some_and(about) {
            self.panel = None;
            self.next_question();
        }
    }

    fn drop_own_warning(&mut self) {
        if let Some(view) = self.tab().map(|t| t.view.clone()) {
            self.drop_warning(&view);
        }
    }

    fn next_question(&mut self) {
        if self.panel.is_none() {
            self.panel = self.waiting.pop_front();
        }
        self.window.request_redraw();
    }

    fn pump(&mut self) {
        for event in self.engine().pump() {
            match event {
                Event::Redraw => {}
                Event::Changed => self.update_title(),
                Event::Opened(view) if self.tabs.len() < MAX_TABS => {
                    self.add_tab(Tab::new(view, None), false);
                }
                Event::Opened(_) => self.tell("Blocked a page from opening more tabs."),
                Event::Closed(view) => {
                    if let Some(index) = self.position(&view) {
                        self.close_tab(index);
                    }
                }
                Event::OfferDownload(url) => {
                    let signs = self.engine().check(&url);
                    self.ask(Panel::Offer { url, signs });
                }
                Event::Warning(warning) => self.warn(warning),
                Event::Command(webview, text, sign) => self.ask(Panel::Command {
                    origin: origin_of(&webview),
                    text,
                    sign,
                }),
                Event::Permission(webview, request) => {
                    self.ask(Panel::Permission {
                        origin: origin_of(&webview),
                        request,
                    });
                }
                Event::Near(view, site, host) => self.ask(Panel::Near { site, host, view }),
                Event::Camera(view, site) => self.ask_for_camera(view, site),
                Event::SignIn(_, request) => {
                    let signs = self.engine().check(request.url());
                    self.page_has_keys = false;
                    self.ask(Panel::SignIn {
                        request,
                        user: String::new(),
                        password: String::new(),
                        signs,
                    });
                }
                Event::Control(webview, control) => self.on_control(&webview, control),
                Event::HideControl(id) => self.hide_control(id),
                Event::FullScreen(webview, on) => self.page_full_screen(webview, on),
                Event::Icon(webview) => self.take_icon(&webview),
                Event::Found(webview, current, count) => {
                    let front = self.tab().is_some_and(|t| t.view == webview);
                    if let Some(find) = self.find.as_mut().filter(|_| front) {
                        (find.current, find.count) = (current, count);
                    }
                }
                Event::Inspected(id, found) => {
                    if self.is_front(id) {
                        self.pages.dock.inspected = Some(*found);
                    }
                }
                Event::Elements(id, found) if self.is_front(id) => {
                    let at = found.at;
                    self.pages.dock.elements = Some(*found);
                    if at.is_some() {
                        self.pages.dock.selected = at;
                        self.pages.dock.look_there = true;
                        if let Some((at, name)) = self.pages.dock.chosen() {
                            self.act(Do::Element(at, name));
                        }
                    }
                }
                Event::Element(id, found) if self.is_front(id) => {
                    // Without one, the page has changed since its elements were listed.
                    if found.is_none() {
                        self.pages.dock.selected = None;
                    }
                    self.pages.dock.element = found.map(|found| *found);
                }
                Event::Source(id, text) if self.is_front(id) => {
                    self.pages.dock.set_source(text);
                }
                Event::Picture(picture) => self.save_picture(picture),
                Event::Elements(..) | Event::Element(..) | Event::Source(..) => {}
                Event::Rests(view) => self.rest_tab(view),
                Event::Notice(text) => self.tell(text),
                Event::Downloaded(id, _) => self.say_downloaded(id),
                Event::Arrived(arrival) => {
                    // Dropping it tells the other window that nothing opened.
                    if self.tabs.len() < MAX_TABS {
                        let from = arrival.from.as_ref().map(Cell::label);
                        let scale = self.window.scale_factor() as f32;
                        if let Some(webview) = self.engine().receive(arrival, scale) {
                            self.add_arrived(webview);
                            if let Some(from) = from {
                                self.tell(format!("Opened a page from your {from} window."));
                            }
                        }
                        self.window.set_minimized(false);
                        self.window.focus_window();
                    }
                }
                Event::HandedOff(to, outcome) => {
                    let to = to.label();
                    self.tell(match outcome {
                        Outcome::Accepted => format!("The page is open in your {to} window."),
                        Outcome::Refused(why) => format!("Not opened in {to}. {}", why.message()),
                        Outcome::NotSent(why) => {
                            format!("Not opened in {to}. The address was not sent: {why}.")
                        }
                        Outcome::Unknown(why) => format!(
                            "It is not known whether {to} opened the page ({why}). Look at that window."
                        ),
                    });
                }
                Event::UpdateChecked(found) => {
                    if let Some(Panel::Updates { result, .. }) = &mut self.panel {
                        *result = Some(found);
                    }
                }
                // Nobody waits for this one, so it does not stand in the way.
                Event::UpdateLooked(found) => match found {
                    Ok(None) => {}
                    Ok(Some(update)) => {
                        let text = format!("Aegis {} is available.", update.version);
                        self.tell_with(text, Some(("Update", Do::Run(Action::Updates))));
                    }
                    Err(e) => self.tell(format!("Could not check for updates: {e}")),
                },
                Event::UpdateReady(installer) => self.start_update(installer),
                Event::Xray(url, findings) => {
                    if let Some(Panel::Xray { url: shown, result }) = &mut self.panel
                        && *shown == url
                    {
                        *result = Some(findings);
                    }
                }
            }
            self.window.request_redraw();
        }
    }

    fn is_front(&self, id: WebViewId) -> bool {
        self.tab().is_some_and(|t| t.view.id() == id)
    }

    /// Says that a download has ended, if the user wants to hear it.
    fn say_downloaded(&mut self, id: usize) {
        let record = self.engine().with_profile(|p| {
            let on = p.settings.tell_downloads;
            p.downloads.iter().find(|r| on && r.id == id).cloned()
        });
        let Some(record) = record else { return };
        let name = shorten(&record.name, 60);
        match record.state {
            State::Saved => {
                let show = ("Show in folder", Do::ShowFile(record.path));
                self.tell_with(format!("Saved {name}."), Some(show));
            }
            State::Held => {
                let look = ("Look at it", Do::Run(Action::Downloads));
                let text = format!("Held back {name}, because something about it is suspicious.");
                self.tell_with(text, Some(look));
            }
            // The user knows about a download that they cancelled.
            State::Failed(why) if why != CANCELLED => self.tell(format!("{name}: {why}")),
            _ => return,
        }
        if !self.window.has_focus() {
            self.window
                .request_user_attention(Some(UserAttentionType::Informational));
        }
    }

    fn page_full_screen(&mut self, webview: WebView, on: bool) {
        if !on {
            if matches!(&self.full, Some(Full::Page(view)) if *view == webview) {
                self.full = None;
                self.leave_full_screen();
            }
            return;
        }
        let front = self.tab().is_some_and(|t| t.view == webview);
        // Without the address bar, a page could look like another one. That is no place to bank.
        if front && !self.engine().preset().is_banking() {
            self.enter_full_screen(Full::Page(webview));
        } else {
            webview.exit_fullscreen();
        }
    }

    fn take_icon(&mut self, webview: &WebView) {
        use servo::PixelFormat::*;
        let Some(index) = self.position(webview) else {
            return;
        };
        let image = webview.favicon().and_then(|icon| {
            let size = (icon.width as usize, icon.height as usize);
            let data = icon.data();
            match icon.format {
                K8 => small_icon(size, data, 1, |p| [p[0], p[0], p[0], 255]),
                KA8 => small_icon(size, data, 2, |p| [p[0], p[0], p[0], p[1]]),
                RGB8 => small_icon(size, data, 3, |p| [p[0], p[1], p[2], 255]),
                RGBA8 => small_icon(size, data, 4, |p| [p[0], p[1], p[2], p[3]]),
                BGRA8 => small_icon(size, data, 4, |p| [p[2], p[1], p[0], p[3]]),
            }
        });
        self.tabs[index].icon = image.map(|image| {
            self.egui
                .egui_ctx
                .load_texture("icon", image, egui::TextureOptions::LINEAR)
        });
    }

    fn hide_control(&mut self, id: EmbedderControlId) {
        if self.tooltip.as_ref().is_some_and(|(shown, _)| *shown == id) {
            self.tooltip = None;
        }
        if self.ime.as_ref().is_some_and(|shown| shown.id() == id) {
            self.ime = None;
        }
        if self.menu.as_ref().is_some_and(|m| m.control.id() == id) {
            self.menu = None;
        }
        let gone = |p: &Panel| match p {
            Panel::Select { select } => select.id() == id,
            Panel::Color { picker, .. } => picker.id() == id,
            _ => false,
        };
        self.waiting.retain(|p| !gone(p));
        if self.panel.as_ref().is_some_and(gone) {
            self.panel = None;
            self.next_question();
        }
    }

    fn on_control(&mut self, webview: &WebView, control: EmbedderControl) {
        let front = self.tab().is_some_and(|t| t.view == *webview);
        match control {
            EmbedderControl::SimpleDialog(dialog) => {
                self.ask(Panel::Dialog {
                    origin: origin_of(webview),
                    dialog,
                });
            }
            // Its list hangs from a field of the page in front.
            EmbedderControl::SelectElement(select) if front => self.ask(Panel::Select { select }),
            EmbedderControl::ColorPicker(picker) => {
                let color = picker
                    .current_color()
                    .map_or([0; 3], |c| [c.red, c.green, c.blue]);
                self.ask(Panel::Color {
                    origin: origin_of(webview),
                    picker,
                    color,
                });
            }
            EmbedderControl::FilePicker(mut picker) => {
                let dialog = rfd::FileDialog::new().set_parent(&self.window);
                let chosen = if picker.select_directory() {
                    dialog.pick_folder().map(|f| vec![f])
                } else if picker.allow_select_multiple() {
                    dialog.pick_files()
                } else {
                    dialog.pick_file().map(|f| vec![f])
                };
                match chosen {
                    Some(files) => {
                        picker.select(&files);
                        picker.submit();
                    }
                    None => picker.dismiss(),
                }
            }
            // A tab in the back has no place for the rest, and dropping them is an answer.
            EmbedderControl::ContextMenu(control) if front => {
                let scale = self.egui.egui_ctx.pixels_per_point();
                let at = self.mouse;
                self.menu = Some(Menu {
                    control,
                    at: egui::pos2(at.x / scale, at.y / scale),
                });
            }
            EmbedderControl::InputMethod(field) if front => self.ime = Some(field),
            EmbedderControl::Tooltip(tip) if front => self.tooltip = Some((tip.id, tip.text)),
            EmbedderControl::SelectElement(_)
            | EmbedderControl::ContextMenu(_)
            | EmbedderControl::InputMethod(_)
            | EmbedderControl::Tooltip(_) => {}
        }
    }

    /// Asks the user, if the page is the one on screen. Nobody can answer for a page that they do
    /// not see, so the others wait until their tab is opened.
    fn ask_for_camera(&mut self, view: WebView, site: String) {
        let there = |p: &Panel| matches!(p, Panel::Camera { view: other, .. } if *other == view);
        let known = self.panel.as_ref().is_some_and(there) || self.waiting.iter().any(there);
        if !known && self.tab().is_some_and(|t| t.view == view) {
            let since = None;
            self.ask(Panel::Camera { site, view, since });
        }
    }

    /// The page in front sees something only together with the sign in the toolbar that the camera
    /// is on. A minimized window has none, and neither has a page that fills the screen.
    fn look_after_camera(&mut self) {
        let seen = !self.minimized && self.full.is_none();
        let front = self.tab().filter(|_| seen).map(|t| t.view.id());
        self.engine().camera_is_seen_by(front);
        // The page that asked may be gone, or the user went to another tab. Coming back asks again.
        let stays = |view| self.tab().map(|t| &t.view) == Some(view);
        if let Some(Panel::Camera { view, .. }) = &self.panel
            && !(stays(view) && self.engine().waits_for_camera(view))
        {
            self.panel = None;
            self.next_question();
        }
    }

    fn update_title(&mut self) {
        let Some(tab) = self.tab() else { return };
        let label = self.engine().cell().label();
        let title = match tab.title() {
            Some(title) => format!("{title} - Aegis {label}"),
            None => format!("Aegis {label}"),
        };
        self.window.set_title(&title);
    }

    /// What the address bar shows while nobody types in it.
    fn shown_address(&self) -> String {
        let Some(tab) = self.tab() else {
            return String::new();
        };
        if let Some(page) = tab.page() {
            return page.title().unwrap_or_default().to_owned();
        }
        let whole = whole_address(tab);
        // In a small window the rest would push the site out of sight.
        let small = self.egui.egui_ctx.content_rect().width() < 600.0;
        let full = self.engine().with_profile(|p| p.settings.full_address);
        if whole.is_empty() || (full && !small) {
            return bar::shown(&whole).to_owned();
        }
        let host = tab.url().and_then(|u| u.host_str().map(str::to_owned));
        host.unwrap_or(whole)
    }

    /// Lets an input method write in the page, where the page has a field for it.
    fn set_up_ime(&mut self) {
        if !self.page_has_keys {
            return;
        }
        let state = &mut self.egui.egui_winit;
        if state.allow_ime() != self.ime.is_some() {
            state.set_allow_ime(self.ime.is_some());
            self.window.set_ime_allowed(self.ime.is_some());
        }
        if let Some(field) = &self.ime {
            let area = field.position().to_f32();
            let at = area.min + self.page.origin.to_vector();
            self.window.set_ime_cursor_area(
                PhysicalPosition::new(at.x, at.y),
                PhysicalSize::new(area.width(), area.height()),
            );
        }
    }

    fn draw(&mut self) {
        let began = Instant::now();
        // Nobody sees a minimized window. What changes in it, such as the title of a page, can wait.
        // The engine cannot: it asks again and again until its page was drawn.
        let again = self.drawn + SELDOM;
        if self.minimized && began < again {
            if let Ok(mut at) = self.draw_at.lock() {
                *at = Some(again);
            }
            if let Some(tab) = self.tab() {
                tab.view.paint();
            }
            return;
        }
        self.drawn = began;
        if let Err(e) = self.window_context.make_current() {
            // The next redraw tries again; there is nowhere to show this.
            eprintln!("aegis: could not draw: {e:?}");
            return;
        }
        if let Ok(mut at) = self.draw_at.lock() {
            *at = None;
        }
        let ctx = self.egui.egui_ctx.clone();
        let cell = self.engine().cell().clone();
        let settings = self.engine().with_profile(|p| p.settings.clone());
        let own = self.tab().and_then(Tab::page);
        // Nobody can see what they type into a page behind one of Aegis's own.
        self.page_has_keys &= own.is_none();
        self.pages.start.editing &= own == Some(Page::Start);
        self.look_after_camera();
        self.glide();
        if !self.editing {
            self.address = self.shown_address();
        }
        if let (Some(notice), 1..) = (&self.notice, settings.notice_seconds) {
            let stays = Duration::from_secs(settings.notice_seconds.into());
            match stays.checked_sub(notice.since.elapsed()) {
                Some(left) => ctx.request_repaint_after(left),
                None => self.notice = None,
            }
        }
        let hint = matches!(self.full, Some(Full::Page(_)))
            .then(|| FULL_SCREEN_HINT.checked_sub(self.full_at.elapsed()))
            .flatten();
        if let Some(left) = hint {
            ctx.request_repaint_after(left);
        }
        if self.dock && self.pages.dock.part == dock::Part::Elements {
            let state = &self.pages.dock;
            let due = state
                .measured
                .is_none_or(|at| at.elapsed() >= dock::MEASURE_EVERY);
            if state.element.is_some() {
                if let Some((at, name)) = state.chosen().filter(|_| due) {
                    self.act(Do::Element(at, name));
                }
                ctx.request_repaint_after(dock::MEASURE_EVERY);
            }
        }
        // A picture of the page for the start page, once it is there and stands still.
        let front = self.sort_shots(&settings);
        // A minimized window rests, and so does this.
        let ready = !self.minimized
            && self.pages.side.shown.fract() == 0.0
            && self
                .tab()
                .is_some_and(|t| !self.is_loading(t) && !self.engine().has_crashed(&t.view));
        let shot = match front.filter(|_| ready) {
            Some(host) => self.shots.due(&mut self.egui.painter, &host),
            None => Err(None),
        };
        if let Err(Some(left)) = shot {
            ctx.request_repaint_after(left);
        }
        let shot = shot.ok();
        let shots = self.shots.list();
        let mut actions = Vec::new();
        let mut page = egui::Rect::NOTHING;
        let mut page_width = 0.0;
        let mut side = egui::Rect::NOTHING;
        // The page may get another size below, and with it another picture. So what is drawn is
        // known only once that has happened. The old picture is gone then.
        let picture: Arc<Mutex<Option<Picture>>> = Arc::default();
        let shows = own.is_none().then(|| picture.clone());
        let signs = self
            .tab()
            .map_or(Vec::new(), |t| self.engine().signs(&t.view));
        let site = self
            .tab()
            .and_then(|t| t.view.url())
            .and_then(|u| site_of(&u));
        // `run` borrows the interface, so the rest of the browser is lent apart.
        let mut view = View {
            has_signs: level(&signs, false) >= Level::Notice,
            loading: self.tab().is_some_and(|t| self.is_loading(t)),
            crashed: self
                .tab()
                .is_some_and(|t| self.engine().has_crashed(&t.view)),
            camera: self.tab().map(|t| t.view.id()) == self.engine().camera_is_on()
                && self.engine().camera_is_on().is_some(),
            raised: site.is_some_and(|s| self.engine().with_profile(|p| p.ledger.is_raised(&s))),
            preset: cell.preset,
            cell,
            engine: self
                .engine
                .as_ref()
                .expect("the engine runs until shut_down"),
            settings,
            applied: &self.applied,
            tabs: &self.tabs,
            active: self.active,
            maximized: self.window.is_maximized(),
            full: self.full.is_some(),
            dock: self.dock,
            address: &mut self.address,
            editing: &mut self.editing,
            focus_address: mem::take(&mut self.focus_address),
            page_has_keys: &mut self.page_has_keys,
            panel: &mut self.panel,
            pages: &mut self.pages,
            find: &mut self.find,
            menu: &self.menu,
            tooltip: self.tooltip.as_ref().map(|(_, text)| text.as_str()),
            suggestions: &mut self.suggestions,
            notice: self
                .notice
                .as_ref()
                .map(|n| (n.text.as_str(), n.does.as_ref().map(|(name, _)| *name))),
            notices: &self.notices,
            shown_downloads: &self.shown_downloads,
            downloads_dir: &self.downloads_dir,
            closed: &self.closed,
            shots: &shots,
            actions: &mut actions,
        };
        let clear = self.glass;
        self.egui.run(&self.window, |ui| {
            let ctx = ui.ctx().clone();
            let rooms = clear.then(|| glass::reserve(&ctx));
            side = view.show(ui);
            let seen;
            (seen, page, page_width) = view.page_room();
            let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt("page").max_rect(seen));
            match own {
                Some(Page::Start) => view.start_page(ui),
                Some(own) => view.own_page(ui, own),
                None => {}
            }
            if let Some(picture) = shows.clone() {
                let shot = shot.clone();
                ui.painter().add(egui::PaintCallback {
                    rect: page,
                    callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                        let Ok(picture) = picture.lock() else { return };
                        let Some((blit, size)) = &*picture else {
                            return;
                        };
                        // Never larger or smaller than it is, or its text would not be sharp.
                        let at = info.viewport_in_pixels();
                        let below = info.screen_size_px[1] as i32 - at.top_px - size.height;
                        blit(
                            painter.gl(),
                            Rect::new(Point2D::new(at.left_px, below), *size),
                        );
                        if let Some(shot) = &shot {
                            let top = below + size.height;
                            let size = (size.width, size.height);
                            shot.run(painter.gl(), at.left_px, top, size);
                        }
                    })),
                });
                view.trim(ui, seen, page);
            }
            view.page_edge(ui, seen);
            view.sidebar(ui, side);
            view.show_above(ui, seen, own.is_none());
            if hint.is_some() {
                view.full_screen_hint(ui, seen);
            }
            if let Some(rooms) = rooms {
                glass::fill(&ctx, rooms);
            }
        });

        self.side = side;
        let scale = ctx.pixels_per_point();
        self.page = Rect::new(
            Point2D::new(page.left() * scale, page.top() * scale).round(),
            Size2D::new(page.width() * scale, page.height() * scale).round(),
        );
        self.page_width = (page_width * scale).round() as u32;
        self.fit_page();
        self.set_up_ime();
        if let Some(tab) = self.tab() {
            tab.view.paint();
        }
        if let (Some(blit), Ok(mut picture)) = (
            self.page_context.render_to_parent_callback(),
            picture.lock(),
        ) {
            let size = self.page_context.size();
            *picture = Some((blit, Size2D::new(size.width as i32, size.height as i32)));
        }
        let _ = self.window_context.make_current();
        self.window_context.prepare_for_rendering();
        self.egui.paint(&self.window);
        if self.glass && !glass::works() {
            // Menus are solid from the next frame on, which this asks for.
            self.apply_look();
        }
        let drawn = Instant::now();
        // Nobody sees a minimized window, and NVIDIA's driver lets it wait. Films would lose pictures.
        if self.window.is_minimized() != Some(true) {
            self.window_context.present();
        }
        if let Some(times) = &mut self.times {
            times.shown(began, drawn);
        }

        if self.over_page()
            && let Some(tab) = self.tab()
        {
            self.window.set_cursor(match tab.view.cursor() {
                Cursor::Pointer => CursorIcon::Pointer,
                Cursor::Text => CursorIcon::Text,
                Cursor::Wait => CursorIcon::Wait,
                Cursor::Progress => CursorIcon::Progress,
                Cursor::NotAllowed => CursorIcon::NotAllowed,
                Cursor::Grab => CursorIcon::Grab,
                Cursor::Grabbing => CursorIcon::Grabbing,
                _ => CursorIcon::Default,
            });
        }
        for action in actions {
            self.act(action);
        }
    }
}

fn whole_address(tab: &Tab) -> String {
    let url = tab.url().map(String::from);
    url.filter(|u| u != "about:blank").unwrap_or_default()
}

fn ago(seconds: u64) -> String {
    match seconds {
        0..60 => "just now".into(),
        60..3_600 => format!("{} min ago", seconds / 60),
        3_600..86_400 => format!("{} h ago", seconds / 3_600),
        _ => format!("{} days ago", seconds / 86_400),
    }
}

fn shorten(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_pages_have_names() {
        assert_eq!(Page::named("settings"), Some(Page::Settings));
        assert_eq!(Page::named("History/"), Some(Page::History));
        assert_eq!(Page::named("start"), None);
        assert_eq!(Page::Start.title(), None);
    }

    #[test]
    fn icons_of_any_size_fit_a_tab() {
        let red = |p: &[u8]| [p[0], p[1], p[2], 255];
        for (width, height) in [(1, 1), (16, 16), (300, 40), (33, 7)] {
            let data = [200, 10, 0].repeat(width * height);
            let icon = small_icon((width, height), &data, 3, red).unwrap();
            assert_eq!(icon.size, [32, 32]);
            assert!(
                icon.pixels
                    .iter()
                    .all(|p| p.to_array() == [200, 10, 0, 255])
            );
        }
        assert!(small_icon((16, 16), &[0; 10], 3, red).is_none());
        assert!(small_icon((0, 5), &[], 3, red).is_none());
        assert!(small_icon((usize::MAX, 2), &[0; 9], 3, red).is_none());
    }
}
