//! The Aegis window: tabs, address bar and panels. Questions and warnings appear
//! in a bar above the page, never inside it, so a page cannot imitate them.

use std::collections::VecDeque;
use std::error::Error;
use std::mem;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Align, Color32, Key as EguiKey, Layout, RichText, Sense, TextEdit, Ui, vec2};
use egui_glow::EguiGlow;
use euclid::{Point2D, Rect, Size2D};
use servo::{
    Code, Cursor, DevicePoint, EmbedderControl, InputEvent, Key, KeyState, KeyboardEvent, Location,
    Modifiers, MouseButton as PageButton, MouseButtonAction, MouseButtonEvent,
    MouseLeftViewportEvent, MouseMoveEvent, NamedKey, OffscreenRenderingContext, PermissionRequest,
    RenderingContext, SelectElement, SelectElementOptionOrOptgroup, SimpleDialog, WebView,
    WheelDelta, WheelEvent, WheelMode, WindowRenderingContext,
};
use url::Url;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{
    ElementState, KeyEvent, MouseButton, MouseScrollDelta, StartCause, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{
    Key as WinitKey, KeyCode, KeyLocation, ModifiersState, NamedKey as WinitNamedKey, PhysicalKey,
};
use winit::platform::windows::{CornerPreference, IconExtWindows, WindowAttributesExtWindows};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{CursorIcon, Icon, ResizeDirection, Window, WindowId};

use crate::audit::Entry;
use crate::cell::{self, Cell, Kind};
use crate::downloads::{self, Saved};
use crate::engine::{Config, Engine, Event, Warning, parse_address, site_of};
use crate::handoff::{self, Outcome};
use crate::ledger::{Change, Site};
use crate::linkguard::{FIRST_PASSWORD, Finding as Sign, Level, level};
use crate::palette::{self, Action};
use crate::preset::{PRESETS, Preset};
use crate::profile::{Profile, now};
use crate::theme;
use crate::update::{self, Update};
use crate::xray::{Finding, Severity};

const MAX_TABS: usize = 50;
const LINE_HEIGHT: f64 = 76.0;
/// Seconds in which a turn of the wheel covers most of its way.
const WHEEL_TIME: f64 = 0.06;

// Declared here because the feature of `windows-sys` that has it would rebuild the engine.
#[link(name = "user32")]
unsafe extern "system" {
    fn SystemParametersInfoW(action: u32, number: u32, answer: *mut i32, save: u32) -> i32;
}

/// Whether the user left "Animation effects" on in the settings of Windows.
fn animations() -> bool {
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    let mut on = 1;
    // SAFETY: this question writes one BOOL. If it fails, `on` stays as it is.
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on, 0) };
    on != 0
}

#[derive(Debug)]
struct Wake;

#[derive(Clone)]
struct Waker(EventLoopProxy<Wake>);

impl servo::EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn servo::EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        // Fails only once the window has closed.
        let _ = self.0.send_event(Wake);
    }
}

/// The bar above the page. One question at a time; others wait their turn.
enum Panel {
    Palette {
        query: String,
    },
    Posture,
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
    Dialog {
        origin: String,
        dialog: SimpleDialog,
    },
    Select {
        select: SelectElement,
    },
    Permission {
        origin: String,
        request: PermissionRequest,
    },
}

/// What the user did in the interface, carried out after it is drawn.
enum Do {
    Go(String),
    Back,
    Forward,
    Reload,
    Show(usize),
    Close(usize),
    Run(Action),
    Download(Url),
    Sweep(Vec<String>),
    Keep(usize),
    Forget(usize),
    SetCleaner(bool),
    SetSweepDays(u32),
    SetUpdateCheck(bool),
    Update(Update),
    HandOff(Cell, Url),
    /// Opens the window with this id.
    OpenCell(String),
    SetColor(usize),
    /// Goes on in spite of a warning, and may turn off cautions for the site.
    Proceed(bool),
    Trust(String, Change),
    WipeLog,
    Accept,
    Dismiss,
    ClearNotice,
    FocusAddress,
    /// Moves the window with the pointer.
    Move,
    Minimize,
    Maximize,
    Quit,
}

struct Download {
    id: usize,
    name: String,
    result: Option<Result<Saved, String>>,
}

struct Browser {
    egui: EguiGlow,
    // Tabs must go before the engine, and both before the window.
    tabs: Vec<WebView>,
    /// Tabs the user opened empty. They show the start page until they show a site.
    /// A tab that a page opened never does, because pages may write in it.
    opened_empty: Vec<WebView>,
    /// The tab in front shows the start page.
    start: bool,
    engine: Option<Engine>,
    page_context: Rc<OffscreenRenderingContext>,
    window_context: Rc<WindowRenderingContext>,
    active: usize,
    address: String,
    editing: bool,
    focus_address: bool,
    page_has_keys: bool,
    /// The last click on the page, until it has been repeated for a dropdown.
    last_press: Option<(Instant, DevicePoint)>,
    panel: Option<Panel>,
    waiting: VecDeque<Panel>,
    notice: Option<String>,
    downloads: Vec<Download>,
    downloads_dir: PathBuf,
    /// Where the page is, in physical pixels.
    page: Rect<f32, servo::DevicePixel>,
    mouse: DevicePoint,
    /// The pointer is on the border that resizes the window.
    border: Option<ResizeDirection>,
    /// What is left of the last turns of the wheel, and when some of it was sent.
    wheel: (f64, f64),
    wheel_at: Instant,
    /// When the interface has to be drawn again without an event, such as for a tooltip.
    draw_at: Arc<Mutex<Option<Instant>>>,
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

/// Opens the browser and returns when its window closes.
pub fn run(
    cell: Cell,
    profile: Profile,
    first: Url,
    downloads_dir: PathBuf,
) -> Result<(), Box<dyn Error>> {
    let event_loop = EventLoop::with_user_event().build()?;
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
                .with_corner_preference(CornerPreference::Round),
        )?;
        let size = window.inner_size();
        let window_context = Rc::new(
            WindowRenderingContext::new(
                event_loop.display_handle()?,
                window.window_handle()?,
                size,
            )
            .map_err(|e| format!("Could not start graphics: {e:?}"))?,
        );
        window_context
            .make_current()
            .map_err(|e| format!("Could not start graphics: {e:?}"))?;
        let page_context = Rc::new(window_context.offscreen_context(size));
        let egui = EguiGlow::new(event_loop, page_context.glow_gl_api(), None, None, false);
        egui.egui_ctx
            .options_mut(|options| options.zoom_with_keyboard = false);
        theme::apply(&egui.egui_ctx, animations());
        let draw_at = Arc::new(Mutex::new(None));
        let next = draw_at.clone();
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
        })?;
        if engine.with_profile(|p| p.settings.check_updates) {
            engine.check_updates();
        }
        let first = engine.open(self.first.clone(), window.scale_factor() as f32);
        let blank = self.first.as_str() == "about:blank";
        let mut browser = Browser {
            egui,
            tabs: Vec::new(),
            opened_empty: if blank {
                vec![first.clone()]
            } else {
                Vec::new()
            },
            start: blank,
            engine: Some(engine),
            page_context,
            window_context,
            active: 0,
            address: String::new(),
            editing: false,
            focus_address: false,
            page_has_keys: true,
            last_press: None,
            panel: None,
            waiting: VecDeque::new(),
            notice: None,
            downloads: Vec::new(),
            downloads_dir: self.downloads_dir.clone(),
            page: Rect::zero(),
            mouse: DevicePoint::zero(),
            border: None,
            wheel: (0.0, 0.0),
            wheel_at: Instant::now(),
            draw_at,
            modifiers: ModifiersState::empty(),
            window,
        };
        browser.add_tab(first, blank);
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
        let at = self.browser.as_ref().and_then(|b| *b.draw_at.lock().ok()?);
        event_loop.set_control_flow(at.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, _: Wake) {
        if let Some(browser) = &mut self.browser {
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
            event_loop.exit();
            return;
        }
        browser.on_event(event);
        browser.pump();
        if browser.tabs.is_empty() {
            event_loop.exit();
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(mut browser) = self.browser.take()
            && let Err(e) = browser.shut_down()
        {
            self.failure = Some(format!("Could not save the profile: {e}"));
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

impl Browser {
    fn engine(&self) -> &Engine {
        self.engine
            .as_ref()
            .expect("the engine runs until shut_down")
    }

    fn tab(&self) -> Option<&WebView> {
        self.tabs.get(self.active)
    }

    fn shut_down(&mut self) -> std::io::Result<()> {
        let _ = self.window_context.make_current();
        self.panel = None;
        self.waiting.clear();
        self.opened_empty.clear();
        self.tabs.clear();
        let result = self.engine.take().map_or(Ok(()), Engine::close);
        self.egui.destroy();
        result
    }

    fn add_tab(&mut self, webview: WebView, focus_address: bool) {
        self.tabs.push(webview);
        self.show_tab(self.tabs.len() - 1);
        self.focus_address = focus_address;
    }

    /// Adds a page from another window. It takes the place of an unused tab.
    fn add_arrived(&mut self, webview: WebView) {
        let unused = self.tabs.len() == 1
            && (!self.editing || self.address.is_empty())
            && self
                .tab()
                .is_some_and(|t| t.url().is_none_or(|u| u.as_str() == "about:blank"));
        self.add_tab(webview, false);
        if unused {
            self.close_tab(0);
        }
    }

    fn show_tab(&mut self, index: usize) {
        self.active = index.min(self.tabs.len().saturating_sub(1));
        for (i, tab) in self.tabs.iter().enumerate() {
            if i == self.active {
                tab.show();
                tab.set_focused(true);
            } else {
                tab.set_focused(false);
                tab.hide();
            }
        }
        self.editing = false;
        self.wheel = (0.0, 0.0);
        self.page_has_keys = !self.is_warned();
        self.fit_page();
        self.window.request_redraw();
    }

    fn close_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            let tab = self.tabs.remove(index);
            self.engine().closed(&tab);
            self.opened_empty.retain(|t| *t != tab);
            self.drop_warning(&tab);
            let next = if index < self.active {
                self.active - 1
            } else {
                self.active
            };
            self.show_tab(next);
        }
    }

    fn new_tab(&mut self) {
        if self.tabs.len() >= MAX_TABS {
            self.notice = Some(format!("Aegis opens at most {MAX_TABS} tabs."));
            return;
        }
        let blank = Url::parse("about:blank").expect("about:blank is valid");
        let webview = self.engine().open(blank, self.window.scale_factor() as f32);
        self.opened_empty.push(webview.clone());
        self.add_tab(webview, true);
    }

    fn fit_page(&self) {
        let size = self.page.size;
        if size.width >= 1.0
            && size.height >= 1.0
            && let Some(tab) = self.tab()
            && tab.size() != size
        {
            tab.resize(PhysicalSize::new(size.width as u32, size.height as u32));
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

    /// Whether a warning about the page in front is on screen. Until it is
    /// answered, nothing typed reaches the page.
    fn is_warned(&self) -> bool {
        matches!(&self.panel, Some(Panel::Guard { warning, .. }) if self.tab() == Some(&warning.webview))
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
        if let Some(tab) = self.tab().cloned() {
            self.drop_warning(&tab);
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
                Event::Opened(webview) if self.tabs.len() < MAX_TABS => {
                    self.add_tab(webview, false)
                }
                Event::Opened(_) => {
                    self.notice = Some("Blocked a page from opening more tabs.".into())
                }
                Event::Closed(webview) => {
                    if let Some(index) = self.tabs.iter().position(|t| *t == webview) {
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
                Event::Control(webview, control) => self.on_control(&webview, control),
                Event::HideControl(id) => {
                    let gone =
                        |p: &Panel| matches!(p, Panel::Select { select } if select.id() == id);
                    let shown = self.panel.as_ref().is_some_and(gone);
                    let known = shown || self.waiting.iter().any(gone);
                    self.waiting.retain(|p| !gone(p));
                    if shown {
                        self.panel = None;
                        self.next_question();
                    }
                    if known {
                        self.reopen_dropdown();
                    }
                }
                Event::Notice(text) => self.notice = Some(text),
                Event::Downloaded(id, result) => {
                    if let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) {
                        d.result = Some(result);
                    }
                }
                Event::Arrived(arrival) => {
                    // Dropping it tells the other window that nothing opened.
                    if self.tabs.len() < MAX_TABS {
                        let from = arrival.from.label();
                        let scale = self.window.scale_factor() as f32;
                        if let Some(webview) = self.engine().receive(arrival, scale) {
                            self.add_arrived(webview);
                            self.notice = Some(format!("Opened a page from your {from} window."));
                        }
                        self.window.focus_window();
                    }
                }
                Event::HandedOff(to, outcome) => {
                    let to = to.label();
                    self.notice = Some(match outcome {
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
                Event::UpdateChecked(found) => match &mut self.panel {
                    Some(Panel::Updates { result, .. }) => *result = Some(found),
                    // The check when the window opens speaks up only if there is something to say.
                    _ => match found {
                        Ok(None) => {}
                        Ok(update) => self.ask(Panel::Updates {
                            result: Some(Ok(update)),
                            loading: false,
                        }),
                        Err(e) => self.notice = Some(format!("Could not check for updates: {e}")),
                    },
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

    /// Servo 0.9.0 closes a dropdown when it gains focus, and the click that
    /// opens it is what focuses it. Repeating that click once opens it to stay.
    fn reopen_dropdown(&mut self) {
        let Some((when, at)) = self.last_press.take() else {
            return;
        };
        if when.elapsed() < Duration::from_millis(500) {
            for action in [MouseButtonAction::Down, MouseButtonAction::Up] {
                self.send(InputEvent::MouseButton(MouseButtonEvent::new(
                    action,
                    PageButton::Primary,
                    at.into(),
                )));
            }
        }
    }

    fn on_control(&mut self, webview: &WebView, control: EmbedderControl) {
        match control {
            EmbedderControl::SimpleDialog(dialog) => {
                self.ask(Panel::Dialog {
                    origin: origin_of(webview),
                    dialog,
                });
            }
            EmbedderControl::SelectElement(select) => self.ask(Panel::Select { select }),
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
            // Dropping these answers "nothing chosen". They have no interface yet.
            EmbedderControl::ColorPicker(_)
            | EmbedderControl::ContextMenu(_)
            | EmbedderControl::InputMethod(_)
            | EmbedderControl::Tooltip(_) => {}
        }
    }

    fn update_title(&mut self) {
        let Some(tab) = self.tab() else { return };
        let label = self.engine().cell().label();
        let title = match tab_label(tab) {
            Some(title) => format!("{title} - Aegis {label}"),
            None => format!("Aegis {label}"),
        };
        self.window.set_title(&title);
    }

    fn over_page(&self) -> bool {
        !self.start && self.border.is_none() && self.page.contains(self.mouse)
    }

    /// Windows does this for windows with a title bar of its own.
    fn border_under(&self, mouse: DevicePoint) -> Option<ResizeDirection> {
        let size = self.window.inner_size();
        if self.window.is_maximized() {
            return None;
        }
        let scale = self.window.scale_factor() as f32;
        border(
            (mouse.x, mouse.y),
            (size.width as f32, size.height as f32),
            scale,
        )
    }

    /// Sends the page a part of the way that the wheel still has to go, so that it glides.
    fn glide(&mut self) {
        let (x, y) = self.wheel;
        if (x, y) == (0.0, 0.0) {
            return;
        }
        let passed = self.wheel_at.elapsed().as_secs_f64();
        self.wheel_at = Instant::now();
        let part = if animations() {
            1.0 - (-passed / WHEEL_TIME).exp()
        } else {
            1.0
        };
        let step = |left: f64| if left.abs() < 1.0 { left } else { left * part };
        let (dx, dy) = (step(x), step(y));
        self.wheel = (x - dx, y - dy);
        self.send_wheel(dx, dy);
        self.window.request_redraw();
    }

    fn send_wheel(&self, x: f64, y: f64) {
        let delta = WheelDelta {
            x,
            y,
            z: 0.0,
            mode: WheelMode::DeltaPixel,
        };
        let at = self.point_in_page();
        self.send(InputEvent::Wheel(WheelEvent::new(
            delta,
            at.into(),
            page_modifiers(self.modifiers),
        )));
    }

    fn point_in_page(&self) -> DevicePoint {
        self.mouse - self.page.origin.to_vector()
    }

    fn send(&self, event: InputEvent) {
        if let Some(tab) = self.tab() {
            tab.notify_input_event(event);
        }
    }

    fn on_event(&mut self, event: WindowEvent) {
        match &event {
            WindowEvent::RedrawRequested => return self.draw(),
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => {
                self.window_context.resize(*size);
                self.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                for tab in &self.tabs {
                    tab.set_hidpi_scale_factor(euclid::Scale::new(*scale_factor as f32));
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::KeyboardInput { event: key, .. } => {
                if self.shortcut(key) {
                    return;
                }
                if self.page_has_keys {
                    self.send(InputEvent::Keyboard(page_key(key, self.modifiers)));
                    return;
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let was_over = self.over_page();
                self.mouse = point(*position);
                let border = self.border_under(self.mouse);
                if border != self.border {
                    self.border = border;
                    self.window
                        .set_cursor(border.map_or(CursorIcon::Default, CursorIcon::from));
                }
                if self.over_page() {
                    let at = self.point_in_page();
                    self.send(InputEvent::MouseMove(MouseMoveEvent::new(at.into())));
                } else if was_over {
                    self.wheel = (0.0, 0.0);
                    self.send(InputEvent::MouseLeftViewport(
                        MouseLeftViewportEvent::default(),
                    ));
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = *state == ElementState::Pressed;
                if let (true, MouseButton::Left, Some(border)) = (pressed, button, self.border) {
                    // Fails only where a window cannot be resized this way.
                    let _ = self.window.drag_resize_window(border);
                    return;
                }
                match button {
                    MouseButton::Back if pressed => self.act(Do::Back),
                    MouseButton::Forward if pressed => self.act(Do::Forward),
                    _ => {}
                }
                if pressed {
                    self.page_has_keys = self.over_page() && !self.is_warned();
                }
                if self.over_page() {
                    let button = match button {
                        MouseButton::Left => PageButton::Primary,
                        MouseButton::Right => PageButton::Secondary,
                        MouseButton::Middle => PageButton::Auxiliary,
                        _ => return,
                    };
                    let action = if pressed {
                        MouseButtonAction::Down
                    } else {
                        MouseButtonAction::Up
                    };
                    let at = self.point_in_page();
                    if pressed {
                        self.last_press =
                            (button == PageButton::Primary).then(|| (Instant::now(), at));
                    }
                    self.send(InputEvent::MouseButton(MouseButtonEvent::new(
                        action,
                        button,
                        at.into(),
                    )));
                }
            }
            WindowEvent::MouseWheel { delta, .. } if self.over_page() => {
                match delta {
                    MouseScrollDelta::LineDelta(x, y) => {
                        if self.wheel == (0.0, 0.0) {
                            self.wheel_at = Instant::now();
                        }
                        self.wheel.0 = add_turn(self.wheel.0, f64::from(*x) * LINE_HEIGHT);
                        self.wheel.1 = add_turn(self.wheel.1, f64::from(*y) * LINE_HEIGHT);
                        self.window.request_redraw();
                    }
                    MouseScrollDelta::PixelDelta(p) => self.send_wheel(p.x, p.y),
                }
                return;
            }
            _ => {}
        }
        if self.egui.on_window_event(&self.window, &event).repaint {
            self.window.request_redraw();
        }
    }

    /// Aegis's own keys, which pages never see. Returns whether it was one.
    fn shortcut(&mut self, key: &KeyEvent) -> bool {
        if key.state != ElementState::Pressed {
            return false;
        }
        let PhysicalKey::Code(code) = key.physical_key else {
            return false;
        };
        let (ctrl, alt, shift) = (
            self.modifiers.control_key(),
            self.modifiers.alt_key(),
            self.modifiers.shift_key(),
        );
        let count = self.tabs.len();
        match (ctrl, alt, code) {
            (true, true, KeyCode::KeyP) => {
                self.panel = match self.panel.take() {
                    Some(Panel::Palette { .. }) => None,
                    None => Some(Panel::Palette {
                        query: String::new(),
                    }),
                    question => question,
                };
                self.page_has_keys = self.panel.is_none();
            }
            (true, false, KeyCode::KeyT) => self.new_tab(),
            (true, false, KeyCode::KeyW) => self.close_tab(self.active),
            (true, false, KeyCode::KeyL) => self.focus_address = true,
            (true, false, KeyCode::KeyR) | (false, false, KeyCode::F5) => self.act(Do::Reload),
            (true, false, KeyCode::Tab) if count > 0 => {
                let step = if shift { count - 1 } else { 1 };
                self.show_tab((self.active + step) % count);
            }
            (true, false, KeyCode::Equal | KeyCode::NumpadAdd) => self.zoom(1.1),
            (true, false, KeyCode::Minus | KeyCode::NumpadSubtract) => self.zoom(1.0 / 1.1),
            (true, false, KeyCode::Digit0) => self.zoom(0.0),
            (false, true, KeyCode::ArrowLeft) => self.act(Do::Back),
            (false, true, KeyCode::ArrowRight) => self.act(Do::Forward),
            (false, false, KeyCode::Escape) if self.panel.is_some() => self.act(Do::Dismiss),
            _ => return false,
        }
        self.window.request_redraw();
        true
    }

    /// Multiplies the page zoom; zero resets it.
    fn zoom(&self, factor: f32) {
        if let Some(tab) = self.tab() {
            let zoom = if factor == 0.0 {
                1.0
            } else {
                tab.page_zoom() * factor
            };
            tab.set_page_zoom(zoom.clamp(0.3, 5.0));
        }
    }

    fn act(&mut self, action: Do) {
        self.window.request_redraw();
        match action {
            Do::Go(text) => {
                let banking = self.engine().preset().is_banking();
                match (parse_address(&text, !banking), self.tab()) {
                    (Some(url), Some(tab)) => {
                        let tab = tab.clone();
                        self.drop_warning(&tab);
                        self.engine().navigate(&tab, url);
                        self.editing = false;
                        self.page_has_keys = true;
                    }
                    _ => self.notice = Some("Enter a web address, such as example.com.".into()),
                }
            }
            Do::Back => {
                self.drop_own_warning();
                if let Some(tab) = self.tab().filter(|t| t.can_go_back()) {
                    tab.go_back(1);
                }
            }
            Do::Forward => {
                self.drop_own_warning();
                if let Some(tab) = self.tab().filter(|t| t.can_go_forward()) {
                    tab.go_forward(1);
                }
            }
            Do::Reload => {
                self.drop_own_warning();
                if let Some(tab) = self.tab() {
                    tab.reload();
                }
            }
            Do::Show(index) => self.show_tab(index),
            Do::Close(index) => self.close_tab(index),
            Do::Run(action) => self.run_command(action),
            Do::Download(url) => {
                self.panel = None;
                let name = file_name(&url);
                let dir = self.downloads_dir.clone();
                let engine = self
                    .engine
                    .as_mut()
                    .expect("the engine runs until shut_down");
                let id = engine.download(url, dir);
                self.downloads.push(Download {
                    id,
                    name,
                    result: None,
                });
                self.next_question();
            }
            Do::Sweep(sites) => {
                self.engine().sweep(&sites);
                self.notice = Some(format!(
                    "Cleared cookies and storage of {} site(s).",
                    sites.len()
                ));
                self.panel = None;
                self.next_question();
            }
            Do::Keep(id) => {
                if let Some(Download {
                    result: Some(Ok(saved)),
                    ..
                }) = self.downloads.iter_mut().find(|d| d.id == id)
                    && self
                        .engine
                        .as_ref()
                        .is_some_and(|e| e.record("download-kept-anyway", ""))
                {
                    match downloads::release(&saved.path) {
                        Ok(path) => {
                            saved.path = path;
                            saved.quarantined = false;
                        }
                        Err(e) => self.notice = Some(format!("Could not keep the file: {e}")),
                    }
                }
            }
            Do::Forget(id) => self.downloads.retain(|d| d.id != id),
            Do::SetCleaner(on) => {
                let detail = if on {
                    "Link Cleaner on"
                } else {
                    "Link Cleaner off"
                };
                if self.engine().record("setting-changed", detail) {
                    self.change_settings(|p| p.settings.link_cleaner = on);
                }
            }
            Do::HandOff(to, url) => {
                self.panel = None;
                self.notice = Some(format!("Opening the page in {}...", to.label()));
                let program = std::env::current_exe().ok();
                self.engine().hand_off(to, url, program);
                self.next_question();
            }
            Do::OpenCell(id) => {
                let started = Cell::parse(&id).and_then(|cell| {
                    std::env::current_exe()
                        .and_then(|program| handoff::start(&program, &cell))
                        .map_err(|e| format!("Could not open {}: {e}", cell.label()))
                });
                self.notice = started.err();
                // A refused name stays, so that it can be corrected.
                if self.notice.is_none() {
                    self.panel = None;
                    self.next_question();
                }
            }
            Do::SetColor(color) => self.change_settings(|p| p.settings.cell_color = color),
            Do::Proceed(quiet) => {
                if let Some(Panel::Guard { warning, .. }) = self.panel.take() {
                    let site = site_of(&warning.url).unwrap_or_default();
                    if self.engine().proceed(&warning) {
                        if quiet {
                            self.change_trust(&site, Change::Quiet);
                        }
                        if warning.form {
                            self.notice =
                                Some("Nothing was sent. Send the form again to go on.".into());
                        }
                    }
                }
                self.page_has_keys = true;
                self.next_question();
            }
            Do::Trust(site, change) => {
                self.change_trust(&site, change);
                self.panel = Some(self.trust_panel());
            }
            Do::WipeLog => {
                if let Err(e) = self.engine().with_profile(|p| p.audit.wipe()) {
                    self.notice = Some(format!("Could not clear the whole audit log: {e}"));
                }
                self.panel = Some(self.audit_panel());
            }
            Do::SetSweepDays(days) => self.change_settings(|p| p.settings.sweep_after_days = days),
            Do::SetUpdateCheck(on) => self.change_settings(|p| p.settings.check_updates = on),
            Do::Update(update) => {
                if let Some(Panel::Updates { loading, .. }) = &mut self.panel {
                    *loading = true;
                    self.engine().get_update(update);
                }
            }
            Do::Accept | Do::Dismiss => {
                let accept = matches!(action, Do::Accept);
                match self.panel.take() {
                    // Closing the warning leaves the page. Before it opened, there is nothing to leave.
                    Some(Panel::Guard { warning, .. }) if warning.open => {
                        let blank = Url::parse("about:blank").expect("about:blank is valid");
                        self.engine().navigate(&warning.webview, blank);
                    }
                    Some(Panel::Command { text, .. }) if accept => self.engine().copy(text),
                    Some(Panel::Dialog { dialog, .. }) if accept => dialog.confirm(),
                    Some(Panel::Dialog { dialog, .. }) => dialog.dismiss(),
                    Some(Panel::Permission { request, .. }) if accept => request.allow(),
                    Some(Panel::Permission { request, .. }) => request.deny(),
                    Some(Panel::Select { select }) => select.submit(),
                    _ => {}
                }
                self.page_has_keys = true;
                self.next_question();
            }
            Do::ClearNotice => self.notice = None,
            Do::FocusAddress => self.focus_address = true,
            Do::Move => {
                // Fails only where a window cannot be moved this way.
                let _ = self.window.drag_window();
            }
            Do::Minimize => self.window.set_minimized(true),
            Do::Maximize => self.window.set_maximized(!self.window.is_maximized()),
            // Without a tab, the window closes and saves the profile.
            Do::Quit => self.tabs.clear(),
        }
    }

    fn change_settings(&mut self, change: impl FnOnce(&mut Profile)) {
        let saved = self.engine().with_profile(|p| {
            change(p);
            p.save()
        });
        if let Err(e) = saved {
            self.notice = Some(format!("Could not save settings: {e}"));
        }
    }

    /// Starts the installer, unless the user closed the question in the meantime.
    fn start_update(&mut self, installer: Result<PathBuf, String>) {
        let Some(Panel::Updates {
            result: Some(Ok(Some(update))),
            loading: true,
        }) = &self.panel
        else {
            return;
        };
        let version = update.version.clone();
        let started = installer.and_then(|path| {
            if !self.engine().record("update-started", &version) {
                return Err("The audit log could not be written.".into());
            }
            std::process::Command::new(path)
                .arg("update")
                .spawn()
                .map_err(|e| format!("The installer did not start: {e}"))
        });
        match started {
            Ok(_) => {
                self.panel = None;
                self.notice = Some("Close all Aegis windows to finish the update.".into());
                self.next_question();
            }
            Err(e) => {
                self.panel = Some(Panel::Updates {
                    result: Some(Err(e)),
                    loading: false,
                })
            }
        }
    }

    fn change_trust(&mut self, site: &str, change: Change) {
        if let Err(e) = self.engine().change_trust(site, change) {
            self.notice = Some(format!("Could not save the Trust Ledger: {e}"));
        }
    }

    fn trust_panel(&self) -> Panel {
        let tab = self.tab();
        Panel::Trust {
            site: tab
                .and_then(WebView::url)
                .and_then(|u| site_of(&u))
                .unwrap_or_default(),
            signs: tab.map_or(Vec::new(), |t| self.engine().signs(t)),
            sites: self.engine().with_profile(|p| {
                let sites = p.ledger.sites.iter();
                sites
                    .map(|(name, site)| (name.clone(), site.clone()))
                    .collect()
            }),
        }
    }

    fn audit_panel(&self) -> Panel {
        self.engine().with_profile(|p| Panel::Audit {
            check: p.audit.verify(),
            newest: p.audit.entries().iter().rev().take(200).cloned().collect(),
            total: p.audit.entries().len(),
        })
    }

    fn run_command(&mut self, action: Action) {
        let url = self
            .tab()
            .and_then(WebView::url)
            .filter(|u| matches!(u.scheme(), "http" | "https"));
        self.panel = match (action, url) {
            (Action::NewTab, _) => {
                self.new_tab();
                None
            }
            (Action::Posture, _) => Some(Panel::Posture),
            (Action::About, _) => Some(Panel::About),
            (Action::OpenCell, _) => Some(Panel::Cells {
                named: cell::named(&self.engine().base()),
                name: String::new(),
            }),
            (Action::Trust, _) => Some(self.trust_panel()),
            (Action::AuditLog, _) => Some(self.audit_panel()),
            (Action::Updates, _) => {
                self.engine().check_updates();
                Some(Panel::Updates {
                    result: None,
                    loading: false,
                })
            }
            (Action::SweepSites, _) => Some(Panel::Sweep {
                sites: self.engine().sweep_preview(),
            }),
            (_, None) => {
                self.notice = Some("Open a web page first.".into());
                None
            }
            (Action::CleanUrl, Some(url)) => {
                let keep = self
                    .engine()
                    .with_profile(|p| p.settings.link_cleaner_keep.clone());
                match crate::links::clean(&url, &keep) {
                    Some((cleaned, removed)) => {
                        self.notice = Some(format!("Removed: {}", removed.join(", ")));
                        if let Some(tab) = self.tab() {
                            self.engine().navigate(tab, cleaned);
                        }
                    }
                    None => {
                        self.notice = Some("This address has no known tracking parameters.".into())
                    }
                }
                None
            }
            (Action::SiteXray, Some(url)) => {
                self.engine().xray(url.clone());
                Some(Panel::Xray { url, result: None })
            }
            (Action::DownloadAddress, Some(url)) => Some(Panel::Offer {
                signs: self.engine().check(&url),
                url,
            }),
            (Action::HandOver, Some(url)) => Some(Panel::HandOff {
                url,
                targets: self.engine().cell().targets(&self.engine().base()),
            }),
        };
        self.next_question();
    }

    fn draw(&mut self) {
        if let Err(e) = self.window_context.make_current() {
            // The next redraw tries again; there is nowhere to show this.
            eprintln!("aegis: could not draw: {e:?}");
            return;
        }
        if let Ok(mut at) = self.draw_at.lock() {
            *at = None;
        }
        self.start = self.tab().is_some_and(|tab| {
            self.opened_empty.contains(tab)
                && tab.url().is_none_or(|url| url.as_str() == "about:blank")
        });
        // Nobody can see what they type into a page behind the start page.
        self.page_has_keys &= !self.start;
        self.glide();
        if !self.editing {
            self.address = self
                .tab()
                .and_then(WebView::url)
                .map(String::from)
                .filter(|url| url != "about:blank")
                .unwrap_or_default();
        }
        let mut actions = Vec::new();
        let mut page = egui::Rect::NOTHING;
        let start = self.start;
        let blit = self
            .page_context
            .render_to_parent_callback()
            .filter(|_| !start)
            .map(Arc::new);
        // `run` borrows the interface, so the rest of the browser is lent apart.
        let cell = self.engine().cell().clone();
        let signs = self.tab().map_or(Vec::new(), |t| self.engine().signs(t));
        let site = self.tab().and_then(WebView::url).and_then(|u| site_of(&u));
        let mut view = View {
            has_signs: level(&signs, false) >= Level::Notice,
            loading: self.tab().is_some_and(|t| self.engine().is_loading(t)),
            raised: site.is_some_and(|s| self.engine().with_profile(|p| p.ledger.is_raised(&s))),
            preset: cell.preset,
            cell,
            settings: self.engine().with_profile(|p| p.settings.clone()),
            tabs: &self.tabs,
            active: self.active,
            maximized: self.window.is_maximized(),
            address: &mut self.address,
            editing: &mut self.editing,
            focus_address: mem::take(&mut self.focus_address),
            page_has_keys: &mut self.page_has_keys,
            panel: &mut self.panel,
            notice: self.notice.as_deref(),
            downloads: &self.downloads,
            actions: &mut actions,
        };
        self.egui.run(&self.window, |ui| {
            view.show(ui);
            page = ui.available_rect_before_wrap();
            if start {
                view.start_page(ui);
            }
            if let Some(blit) = blit.clone() {
                ui.painter().add(egui::PaintCallback {
                    rect: page,
                    callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                        let clip = info.viewport_in_pixels();
                        blit(
                            painter.gl(),
                            Rect::new(
                                Point2D::new(clip.left_px, clip.from_bottom_px),
                                Size2D::new(clip.width_px, clip.height_px),
                            ),
                        );
                    })),
                });
            }
        });

        let scale = self.egui.egui_ctx.pixels_per_point();
        self.page = Rect::new(
            Point2D::new(page.left() * scale, page.top() * scale).round(),
            Size2D::new(
                (page.width() * scale).floor(),
                (page.height() * scale).floor(),
            ),
        );
        self.fit_page();
        if let Some(tab) = self.tab() {
            tab.paint();
        }
        let _ = self.window_context.make_current();
        self.window_context.prepare_for_rendering();
        self.egui.paint(&self.window);
        self.window_context.present();

        if self.over_page()
            && let Some(tab) = self.tab()
        {
            self.window.set_cursor(match tab.cursor() {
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
        if self.egui.egui_ctx.has_requested_repaint() {
            self.window.request_redraw();
        }
        for action in actions {
            self.act(action);
        }
    }
}

fn tab_label(tab: &WebView) -> Option<String> {
    tab.page_title()
        .filter(|t| !t.trim().is_empty())
        .or_else(|| {
            tab.url()
                .filter(|u| u.as_str() != "about:blank")
                .map(String::from)
        })
}

/// The edge of a window at `(x, y)`, if any. Corners reach further, to be easy to hit.
fn border((x, y): (f32, f32), size: (f32, f32), scale: f32) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    let near = |reach: f32| {
        let reach = reach * scale;
        (
            x < reach,
            x >= size.0 - reach,
            y < reach,
            y >= size.1 - reach,
        )
    };
    let (left, right, top, bottom) = near(5.0);
    if !(left || right || top || bottom) {
        return None;
    }
    Some(match near(12.0) {
        (true, _, true, _) => NorthWest,
        (true, _, _, true) => SouthWest,
        (_, true, true, _) => NorthEast,
        (_, true, _, true) => SouthEast,
        _ if left => West,
        _ if right => East,
        _ if top => North,
        _ => South,
    })
}

/// Turning the wheel the other way stops the page first, instead of only slowing it.
fn add_turn(left: f64, turn: f64) -> f64 {
    if left * turn < 0.0 { turn } else { left + turn }
}

fn hint(preset: &Preset) -> &'static str {
    if preset.is_banking() {
        "Enter your bank's address"
    } else {
        "Enter an address, or words to search DuckDuckGo"
    }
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

/// Everything the interface shows, borrowed for one frame.
struct View<'a> {
    preset: &'static Preset,
    cell: Cell,
    settings: crate::profile::Settings,
    has_signs: bool,
    raised: bool,
    loading: bool,
    tabs: &'a [WebView],
    active: usize,
    maximized: bool,
    address: &'a mut String,
    editing: &'a mut bool,
    focus_address: bool,
    page_has_keys: &'a mut bool,
    panel: &'a mut Option<Panel>,
    notice: Option<&'a str>,
    downloads: &'a [Download],
    actions: &'a mut Vec<Do>,
}

/// Dark enough for white text, and unlike the colors of the presets.
const CELL_COLORS: [(&str, Color32); 6] = [
    ("Blue", Color32::from_rgb(0x1d, 0x4e, 0xd8)),
    ("Pink", Color32::from_rgb(0xbe, 0x18, 0x5d)),
    ("Olive", Color32::from_rgb(0x4d, 0x6b, 0x0f)),
    ("Red", Color32::from_rgb(0xb9, 0x1c, 0x1c)),
    ("Black", Color32::from_rgb(0x1f, 0x29, 0x37)),
    ("Brown", Color32::from_rgb(0x85, 0x4d, 0x0e)),
];

fn white(text: &str) -> RichText {
    RichText::new(text).strong().color(Color32::WHITE)
}

/// A button that is only an icon. Its name appears when the pointer rests on it.
fn icon_button(ui: &mut Ui, on: bool, icon: char, name: &str) -> egui::Response {
    let button = egui::Button::new(theme::icon(icon, 14.0))
        .fill(Color32::TRANSPARENT)
        .stroke(egui::Stroke::NONE)
        .min_size(vec2(34.0, 30.0));
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = vec2(8.0, 4.0);
        ui.add_enabled(on, button)
    })
    .inner
    .on_hover_text(name)
}

/// Draws text in `area` without moving what comes next.
fn write_in(ui: &mut Ui, area: egui::Rect, layout: Layout, text: RichText) {
    ui.new_child(egui::UiBuilder::new().max_rect(area).layout(layout))
        .add(egui::Label::new(text).truncate().selectable(false));
}

/// Minimize, maximize or close: as large as Windows draws them, and square.
fn window_button(ui: &mut Ui, icon: char, name: &str) -> egui::Response {
    let (area, button) = ui.allocate_exact_size(vec2(46.0, ui.available_height()), Sense::click());
    let over = ui.ctx().animate_bool(button.id, button.hovered());
    let color = if icon == theme::icon::CLOSE {
        Color32::from_rgb(0xc4, 0x2b, 0x1c)
    } else {
        theme::OVERLAY
    };
    let painter = ui.painter();
    painter.rect_filled(area, 0.0, color.gamma_multiply(over));
    if button.has_focus() {
        let edge = theme::line(theme::ACCENT);
        painter.rect_stroke(area, 0.0, edge, egui::StrokeKind::Inside);
    }
    let middle = Layout::centered_and_justified(egui::Direction::TopDown);
    write_in(ui, area, middle, theme::icon(icon, 10.0));
    button.on_hover_text(name)
}

/// The button that Aegis recommends. There is at most one in a panel.
fn primary(text: &str) -> egui::Button<'_> {
    egui::Button::new(white(text)).fill(theme::PRIMARY)
}

impl View<'_> {
    fn accent(&self) -> Color32 {
        match (&self.cell.kind, self.preset.name) {
            (Kind::Named(_), _) => CELL_COLORS[self.settings.cell_color % CELL_COLORS.len()].1,
            (Kind::Disposable(_), _) => Color32::from_rgb(0xc2, 0x41, 0x0c),
            (_, "banking") => Color32::from_rgb(0x1b, 0x7f, 0x4b),
            (_, "guarded") => Color32::from_rgb(0x1f, 0x6f, 0x9f),
            (_, "research_tor") => Color32::from_rgb(0x7d, 0x46, 0x98),
            _ => Color32::from_rgb(0x5b, 0x60, 0x70),
        }
    }

    fn show(&mut self, ui: &mut Ui) {
        let bar = |fill| egui::Frame::NONE.fill(fill);
        egui::Panel::top("tabs")
            .frame(bar(theme::BASE))
            .show_separator_line(false)
            .exact_size(40.0)
            .show_inside(ui, |ui| self.tabs(ui));
        let toolbar = egui::Panel::top("toolbar")
            .frame(bar(theme::RAISED).inner_margin(6.0))
            .show_separator_line(false)
            .show_inside(ui, |ui| self.toolbar(ui));
        self.progress(ui, toolbar.response.rect);
        let row = bar(theme::SURFACE).inner_margin(egui::Margin::symmetric(12, 6));
        if let Some(notice) = self.notice {
            egui::Panel::top("notice").frame(row).show_inside(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, true, theme::icon::CLOSE, "Close").clicked() {
                        self.actions.push(Do::ClearNotice);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.label(notice));
                });
            });
        }
        if !self.downloads.is_empty() {
            egui::Panel::top("downloads")
                .frame(row)
                .show_inside(ui, |ui| self.downloads(ui));
        }
        // The text fades in. The page below moves only once, because it would be laid out anew.
        let shown = ui
            .ctx()
            .animate_bool(egui::Id::new("panel shown"), self.panel.is_some());
        if self.panel.is_some() {
            // Its buttons must stay in reach in a small window.
            let highest = ui.available_height() * 0.8;
            egui::Panel::top("panel")
                .frame(row.inner_margin(egui::Margin::symmetric(20, 14)))
                .show_inside(ui, |ui| {
                    ui.multiply_opacity(shown.max(0.05));
                    egui::ScrollArea::vertical()
                        .max_height(highest)
                        // Or it keeps the height of its first frame, without the buttons.
                        .min_scrolled_height(highest)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_max_width(ui.available_width().min(860.0));
                            self.panel(ui);
                        });
                });
        }
    }

    /// The color of the window's preset or Cell, under the toolbar. It moves while a page loads.
    fn progress(&self, ui: &Ui, toolbar: egui::Rect) {
        let mut line = toolbar;
        line.min.y = line.max.y - 2.0;
        let painter = ui.ctx().layer_painter(ui.layer_id());
        painter.rect_filled(line, 0.0, self.accent());
        if !self.loading {
            return;
        }
        if ui.style().animation_time > 0.0 {
            let part = line.width() * 0.3;
            let way = (ui.input(|i| i.time) / 1.2).fract() as f32;
            line.min.x += (line.width() + part) * way - part;
            line.max.x = line.min.x + part;
            ui.ctx().request_repaint();
        }
        painter.rect_filled(line.intersect(toolbar), 0.0, theme::ACCENT);
    }

    /// The tabs, in the place of a title bar. Its empty part moves the window.
    fn tabs(&mut self, ui: &mut Ui) {
        let empty = ui.interact(
            ui.max_rect(),
            egui::Id::new("title bar"),
            Sense::click_and_drag(),
        );
        if empty.double_clicked() {
            self.actions.push(Do::Maximize);
        } else if empty.drag_started_by(egui::PointerButton::Primary) {
            self.actions.push(Do::Move);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if window_button(ui, theme::icon::CLOSE, "Close (Alt+F4)").clicked() {
                self.actions.push(Do::Quit);
            }
            let (icon, name) = if self.maximized {
                (theme::icon::RESTORE, "Restore")
            } else {
                (theme::icon::MAXIMIZE, "Maximize")
            };
            if window_button(ui, icon, name).clicked() {
                self.actions.push(Do::Maximize);
            }
            if window_button(ui, theme::icon::MINIMIZE, "Minimize").clicked() {
                self.actions.push(Do::Minimize);
            }
            // Always leaves a place to take hold of the window.
            ui.add_space(24.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add_space(12.0);
                let (area, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                theme::logo(ui.painter(), area);
                ui.add_space(10.0);
                // Pages cannot see this name, so they cannot imitate it.
                if let Some(name) = self.cell.name() {
                    let mark = white(name).background_color(self.accent());
                    ui.add(egui::Label::new(mark).selectable(false))
                        .on_hover_text("All tabs here belong to this Cell");
                    ui.add_space(10.0);
                }
                let space = (ui.available_width() - 40.0).max(0.0);
                let width = (space / self.tabs.len().max(1) as f32).clamp(88.0, 220.0);
                egui::ScrollArea::horizontal()
                    .max_width(space)
                    .scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        for index in 0..self.tabs.len() {
                            self.one_tab(ui, index, width);
                        }
                    });
                if icon_button(ui, true, theme::icon::ADD, "New tab (Ctrl+T)").clicked() {
                    self.actions.push(Do::Run(Action::NewTab));
                }
            });
        });
    }

    fn one_tab(&mut self, ui: &mut Ui, index: usize, width: f32) {
        let tab = &self.tabs[index];
        let active = index == self.active;
        let label = tab_label(tab).unwrap_or_else(|| "New tab".into());
        let (place, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
        let mut area = place;
        area.min.y += 6.0;
        area.max.x -= 2.0;
        let id = egui::Id::new(("tab", tab.id()));
        let button = ui.interact(area, id, Sense::click());
        let front = ui.ctx().animate_bool(id.with("front"), active);
        let over = ui
            .ctx()
            .animate_bool(id.with("over"), button.contains_pointer());
        let fill = theme::BASE
            .lerp_to_gamma(theme::RAISED, 0.55 * over)
            .lerp_to_gamma(theme::RAISED, front);
        let round = egui::CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        };
        ui.painter().rect_filled(area, round, fill);
        if button.has_focus() {
            let edge = theme::line(theme::ACCENT);
            ui.painter()
                .rect_stroke(area, round, edge, egui::StrokeKind::Inside);
        }
        let mut inside = area.shrink2(vec2(12.0, 0.0));
        inside.max.x -= 18.0;
        let color = if active { theme::TEXT } else { theme::QUIET };
        let text = RichText::new(shorten(&label, 80)).size(13.0).color(color);
        write_in(ui, inside, Layout::left_to_right(Align::Center), text);
        let end = egui::pos2(area.max.x - 16.0, area.center().y);
        let close = ui.interact(
            egui::Rect::from_center_size(end, vec2(20.0, 20.0)),
            id.with("close"),
            Sense::click(),
        );
        if close.hovered() || close.has_focus() {
            ui.painter().rect_filled(close.rect, 5.0, theme::OVERLAY);
        }
        let middle = Layout::centered_and_justified(egui::Direction::TopDown);
        let cross = theme::icon(theme::icon::CLOSE, 9.0).color(color);
        write_in(ui, close.rect, middle, cross);
        // Only when it comes to the front, so that the user can still scroll away from it.
        if active && front < 1.0 {
            button.scroll_to_me(None);
        }
        if close.on_hover_text("Close tab (Ctrl+W)").clicked() || button.middle_clicked() {
            self.actions.push(Do::Close(index));
        } else if button.on_hover_text(label).clicked() {
            self.actions.push(Do::Show(index));
        }
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        // The row is as high as the address field, so that everything has one middle.
        ui.spacing_mut().interact_size.y = 36.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let tab = self.tabs.get(self.active);
            let back = tab.is_some_and(WebView::can_go_back);
            let forward = tab.is_some_and(WebView::can_go_forward);
            if icon_button(ui, back, theme::icon::BACK, "Back (Alt+Left)").clicked() {
                self.actions.push(Do::Back);
            }
            let name = "Forward (Alt+Right)";
            if icon_button(ui, forward, theme::icon::FORWARD, name).clicked() {
                self.actions.push(Do::Forward);
            }
            if icon_button(ui, true, theme::icon::RELOAD, "Reload (Ctrl+R)").clicked() {
                self.actions.push(Do::Reload);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, true, theme::icon::MORE, "Commands (Ctrl+Alt+P)").clicked() {
                    *self.page_has_keys = false;
                    if self.panel.is_none() {
                        *self.panel = Some(Panel::Palette {
                            query: String::new(),
                        });
                    }
                }
                let typing = ui
                    .ctx()
                    .animate_bool(egui::Id::new("typing"), *self.editing);
                let edge = theme::OVERLAY.lerp_to_gamma(theme::ACCENT, typing);
                egui::Frame::NONE
                    .fill(theme::BASE)
                    .stroke(theme::line(edge))
                    .corner_radius(9.0)
                    .inner_margin(3.0)
                    .show(ui, |ui| {
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| self.address(ui));
                    });
            });
        });
    }

    fn address(&mut self, ui: &mut Ui) {
        let tab = self.tabs.get(self.active);
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.spacing_mut().interact_size.y = 26.0;
        ui.spacing_mut().button_padding = vec2(10.0, 3.0);
        let badge = white(&match self.cell.name() {
            Some(name) => format!("{name}: {}", self.preset.label),
            None => self.preset.label.into(),
        });
        let badge = ui
            .add(
                egui::Button::new(badge.size(13.0))
                    .fill(self.accent())
                    .stroke(egui::Stroke::NONE)
                    .corner_radius(6.0),
            )
            .on_hover_text("What this preset protects, and its settings");
        if badge.clicked() {
            self.actions.push(Do::Run(Action::Posture));
        }
        // States how the page travelled, not whether to trust it.
        let transport = tab
            .and_then(WebView::url)
            .and_then(|url| match url.scheme() {
                "https" => Some(format!(
                    "Encrypted to {}",
                    site_of(&url).unwrap_or_default()
                )),
                "http" if downloads::is_onion(&url) => Some("Encrypted by Tor".into()),
                "http" if downloads::may_connect(&url, true) => Some("This computer".into()),
                "http" => Some("Not encrypted".into()),
                _ => None,
            });
        if let Some(transport) = transport {
            let color = if transport == "Not encrypted" {
                ui.visuals().warn_fg_color
            } else {
                theme::QUIET
            };
            ui.label(RichText::new(transport).small().color(color));
        }
        let mark = match (self.has_signs, self.raised) {
            (true, _) => "Warning signs",
            (false, true) => "Protection raised",
            _ => "",
        };
        if !mark.is_empty() {
            let text = RichText::new(mark).color(ui.visuals().warn_fg_color);
            if ui.button(text).on_hover_text("See why").clicked() {
                self.actions.push(Do::Run(Action::Trust));
            }
        }
        let field = ui.add_sized(
            ui.available_size(),
            TextEdit::singleline(self.address)
                .frame(egui::Frame::NONE)
                .vertical_align(Align::Center)
                .hint_text(hint(self.preset)),
        );
        if self.focus_address {
            field.request_focus();
            *self.page_has_keys = false;
        }
        if field.gained_focus() || self.focus_address {
            *self.editing = true;
            if let Some(mut state) = TextEdit::load_state(ui.ctx(), field.id) {
                let end = egui::text::CCursor::new(self.address.chars().count());
                let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), end);
                state.cursor.set_char_range(Some(all));
                state.store(ui.ctx(), field.id);
            }
        }
        if field.lost_focus() {
            *self.editing = false;
            if ui.input(|i| i.key_pressed(EguiKey::Enter)) {
                self.actions.push(Do::Go(self.address.clone()));
            }
        }
        if *self.page_has_keys && field.has_focus() {
            field.surrender_focus();
        }
    }

    /// Shown in place of an empty tab that the user opened. It is not a page, and no
    /// page can put anything here.
    fn start_page(&mut self, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 0.0, theme::BASE);
        let ready: Vec<_> = PRESETS.iter().filter(|p| p.blocked.is_none()).collect();
        let wide = (area.width() - 48.0).min(760.0);
        let columns = if wide >= 640.0 { ready.len() } else { 2 };
        let tile = vec2((wide - 12.0 * (columns - 1) as f32) / columns as f32, 104.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
            ui.vertical_centered(|ui| {
                ui.add_space((area.height() * 0.5 - 280.0).max(16.0));
                let (mark, _) = ui.allocate_exact_size(vec2(88.0, 88.0), Sense::hover());
                theme::logo(ui.painter(), mark);
                ui.label(RichText::new("Aegis").heading().size(30.0));
                ui.add_space(8.0);
                // The address bar is the one place to type in, so this only leads there.
                let search = egui::Button::new((
                    theme::icon(theme::icon::SEARCH, 14.0).color(theme::QUIET),
                    RichText::new(hint(self.preset)).color(theme::QUIET),
                ))
                .fill(theme::SURFACE)
                .corner_radius(12.0)
                .right_text("")
                .min_size(vec2(wide.min(560.0), 46.0));
                if ui.add(search).clicked() {
                    self.actions.push(Do::FocusAddress);
                }
                ui.add_space(16.0);
                let height = (tile.y + 12.0) * ready.len().div_ceil(columns) as f32;
                ui.allocate_ui(vec2(wide, height), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for preset in ready {
                            self.preset_tile(ui, preset, tile);
                        }
                    });
                });
                ui.add_space(8.0);
                let maker = format!(
                    "Aegis {} preview by Kavryn. Created by Ishan Munday.",
                    update::VERSION
                );
                ui.weak(RichText::new(maker).small());
            });
        });
    }

    fn preset_tile(&mut self, ui: &mut Ui, preset: &'static Preset, size: egui::Vec2) {
        let here = self.cell == Cell::main(preset);
        let (icon, about) = match preset.name {
            "guarded" => (theme::icon::SHIELD, "Refuses unencrypted pages"),
            "banking" => (theme::icon::BANK, "Kept apart, without modules"),
            "research_tor" => (theme::icon::ROUTE, "Hides your IP address"),
            _ => (theme::icon::GLOBE, "For everyday pages"),
        };
        let (area, button) = ui.allocate_exact_size(size, Sense::click());
        let over = ui
            .ctx()
            .animate_bool(button.id, button.hovered() || button.has_focus());
        let edge = theme::RAISED.lerp_to_gamma(theme::ACCENT, over);
        ui.painter().rect(
            area,
            12.0,
            theme::SURFACE.lerp_to_gamma(theme::RAISED, over),
            theme::line(edge),
            egui::StrokeKind::Inside,
        );
        let about = if here { "This window" } else { about };
        let mut line = area.shrink(14.0);
        for (text, height) in [
            (theme::icon(icon, 20.0).color(theme::ACCENT), 30.0),
            (RichText::new(preset.label).strong(), 24.0),
            (RichText::new(about).small().color(theme::QUIET), 20.0),
        ] {
            write_in(ui, line, Layout::top_down(Align::Min), text);
            line.min.y += height;
        }
        let text = if here {
            "What this preset protects, and its settings"
        } else {
            "Opens a separate window, with its own cookies"
        };
        if button.on_hover_text(text).clicked() {
            self.actions.push(if here {
                Do::Run(Action::Posture)
            } else {
                Do::OpenCell(Cell::main(preset).id())
            });
        }
    }

    fn downloads(&mut self, ui: &mut Ui) {
        for download in self.downloads {
            ui.horizontal_wrapped(|ui| {
                match &download.result {
                    None => {
                        ui.spinner();
                        ui.label(format!("Downloading {}", download.name));
                    }
                    Some(Err(e)) => {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            format!("{}: {e}", download.name),
                        );
                    }
                    Some(Ok(saved)) => {
                        let name = saved.path.file_name().unwrap_or_default().to_string_lossy();
                        if saved.quarantined {
                            ui.colored_label(
                                ui.visuals().warn_fg_color,
                                format!("Held back: {name}"),
                            );
                        } else {
                            ui.label(format!("Saved {name}"));
                        }
                        for flag in &saved.report.flags {
                            ui.label(format!("- {flag}."));
                        }
                        ui.weak(format!(
                            "{} bytes, SHA-256 {}",
                            saved.report.size,
                            shorten(&saved.report.sha256, 16)
                        ))
                        .on_hover_text(&saved.report.sha256);
                        if saved.quarantined && ui.button("Keep anyway").clicked() {
                            self.actions.push(Do::Keep(download.id));
                        }
                    }
                }
                if download.result.is_some() && ui.button("Close").clicked() {
                    self.actions.push(Do::Forget(download.id));
                }
            });
        }
    }

    fn panel(&mut self, ui: &mut Ui) {
        let actions = &mut *self.actions;
        match self.panel.as_mut().expect("called only with a panel") {
            Panel::Palette { query } => {
                let field = ui.add(
                    TextEdit::singleline(query)
                        .margin(egui::Margin::symmetric(12, 7))
                        .hint_text("Type a command")
                        .desired_width(f32::INFINITY),
                );
                let entered = field.lost_focus() && ui.input(|i| i.key_pressed(EguiKey::Enter));
                if !field.has_focus() {
                    field.request_focus();
                }
                let found = palette::search(query, self.preset);
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.spacing_mut().interact_size.y = 28.0;
                ui.spacing_mut().button_padding.y = 3.0;
                ui.add_space(6.0);
                for (index, command) in found.iter().enumerate() {
                    let color = if index == 0 {
                        theme::TEXT
                    } else {
                        theme::QUIET
                    };
                    let about = RichText::new(command.description).small().color(color);
                    let row = egui::Button::selectable(index == 0, command.title)
                        .right_text(about)
                        .truncate()
                        .min_size(vec2(ui.available_width(), 0.0));
                    if ui.add(row).on_hover_text(command.description).clicked()
                        || (index == 0 && entered)
                    {
                        actions.push(Do::Run(command.action));
                    }
                }
                if found.is_empty() {
                    ui.weak("No matching command.");
                }
            }
            Panel::Posture => {
                ui.heading(match self.cell.name() {
                    Some(name) => format!("{name}: {} preset", self.preset.label),
                    None => format!("{} preset", self.preset.label),
                });
                for (on, text) in self.preset.posture(self.cell.keeps_data()) {
                    ui.spacing_mut().interact_size.y = 20.0;
                    ui.horizontal(|ui| {
                        let (word, color) = if on {
                            ("On", theme::ACCENT)
                        } else {
                            ("Off", theme::QUIET)
                        };
                        let (place, _) = ui.allocate_exact_size(vec2(28.0, 20.0), Sense::hover());
                        let word = RichText::new(word).color(color);
                        write_in(ui, place, Layout::left_to_right(Align::Center), word);
                        // Inside `vertical`, a long line wraps.
                        ui.vertical(|ui| ui.label(text));
                    });
                }
                ui.reset_style();
                if matches!(self.cell.kind, Kind::Named(_)) {
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label("Color of this Cell:");
                        for (index, (name, color)) in CELL_COLORS.iter().enumerate() {
                            if ui
                                .add(egui::Button::new(white(name)).fill(*color))
                                .clicked()
                            {
                                actions.push(Do::SetColor(index));
                            }
                        }
                    });
                }
                if self.preset.has_modules() {
                    ui.separator();
                    let mut cleaner = self.settings.link_cleaner;
                    if ui
                        .checkbox(
                            &mut cleaner,
                            "Link Cleaner: remove tracking from links before opening them",
                        )
                        .changed()
                    {
                        actions.push(Do::SetCleaner(cleaner));
                    }
                    ui.horizontal(|ui| {
                        ui.label("Session Sweeper: a site is old after");
                        let mut days = self.settings.sweep_after_days;
                        if ui
                            .add(
                                egui::DragValue::new(&mut days)
                                    .range(1..=365)
                                    .suffix(" days"),
                            )
                            .changed()
                        {
                            actions.push(Do::SetSweepDays(days));
                        }
                    });
                }
                buttons(ui, actions, None, "Close");
            }
            Panel::About => {
                ui.horizontal(|ui| {
                    let (mark, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
                    theme::logo(ui.painter(), mark);
                    ui.vertical(|ui| {
                        ui.heading("Aegis by Kavryn");
                        ui.label(format!("Version {}, a preview", update::VERSION));
                    });
                });
                ui.add_space(6.0);
                ui.label("Created by Ishan Munday.");
                ui.label("Built in Rust on the Servo engine. Free software under the Mozilla Public License 2.0; the licenses of all its parts are in LICENSES.txt, beside the program.");
                ui.label("Nobody outside the project has reviewed its security yet.");
                buttons(ui, actions, None, "Close");
            }
            Panel::Updates { result, loading } => {
                ui.heading("Updates");
                ui.label(format!("This is Aegis {}.", update::VERSION));
                match result {
                    None => {
                        ui.spinner();
                    }
                    Some(Err(e)) => {
                        ui.colored_label(ui.visuals().error_fg_color, e.as_str());
                    }
                    Some(Ok(None)) => {
                        ui.label("There is no newer version.");
                    }
                    Some(Ok(Some(update))) => {
                        ui.label(format!("Aegis {} is available.", update.version));
                        if *loading {
                            ui.label("Downloading and checking it...");
                            ui.spinner();
                        } else if ui.add(primary("Update")).clicked() {
                            actions.push(Do::Update(update.clone()));
                        }
                    }
                }
                if self.cell.keeps_data() {
                    let mut on = self.settings.check_updates;
                    let text = "Check each time this window opens. GitHub then sees your IP address and when you use Aegis.";
                    if ui.checkbox(&mut on, text).changed() {
                        actions.push(Do::SetUpdateCheck(on));
                    }
                }
                buttons(ui, actions, None, "Close");
            }
            Panel::Xray { url, result } => {
                ui.heading(format!(
                    "Site X-ray: {}",
                    url.host_str().unwrap_or_default()
                ));
                match result {
                    None => {
                        ui.spinner();
                    }
                    Some(Err(e)) => {
                        ui.colored_label(ui.visuals().error_fg_color, e.as_str());
                    }
                    Some(Ok(findings)) => {
                        for (severity, text) in findings {
                            let (word, color) = match severity {
                                Severity::Ok => ("OK", ui.visuals().text_color()),
                                Severity::Info => ("Note", ui.visuals().text_color()),
                                Severity::Warn => ("Weak", ui.visuals().warn_fg_color),
                            };
                            ui.colored_label(color, format!("{word}:  {text}"));
                        }
                    }
                }
                buttons(ui, actions, None, "Close");
            }
            Panel::Sweep { sites } if sites.is_empty() => {
                ui.label(format!(
                    "No site has data older than {} days.",
                    self.settings.sweep_after_days
                ));
                buttons(ui, actions, None, "Close");
            }
            Panel::Sweep { sites } => {
                ui.label(
                    "Clear cookies and storage of these sites? You will be signed out of them.",
                );
                egui::ScrollArea::vertical()
                    .max_height(160.0)
                    .show(ui, |ui| {
                        for site in sites.iter() {
                            ui.label(site.as_str());
                        }
                    });
                buttons(
                    ui,
                    actions,
                    Some(("Clear", Do::Sweep(sites.clone()))),
                    "Cancel",
                );
            }
            Panel::Guard { warning, sure } => {
                let site = site_of(&warning.url).unwrap_or_default();
                let block = warning.level == Level::Block;
                // Nothing speaks against the site, so it must not look like an alarm.
                let routine = matches!(&warning.signs[..], [s] if s.rule == FIRST_PASSWORD);
                ui.heading(match (warning.open, block) {
                    _ if routine => format!("First password on {site}"),
                    (false, false) => format!("Look twice before opening {site}"),
                    (false, true) => format!("Aegis stopped {site}"),
                    (true, false) => format!("Be careful on {site}"),
                    (true, true) => format!("Do not type anything on {site}"),
                });
                ui.label(shorten(warning.url.as_str(), 160));
                ui.add_space(6.0);
                sign_list(ui, &warning.signs);
                ui.add_space(6.0);
                ui.label(match (warning.open, warning.form) {
                    _ if routine => {
                        "Aegis asks this once for each site. Is this the address you wanted? Aegis cannot tell whether a site is honest."
                    }
                    (true, _) => "The page is open. These signs do not prove that it is a fraud.",
                    (_, true) => {
                        "What you typed was not sent. These signs do not prove that it is a fraud."
                    }
                    _ => {
                        "This page was not requested. These signs do not prove that it is a fraud."
                    }
                });
                if block {
                    ui.checkbox(sure, format!("I know {site} and want to go on anyway"));
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let leave = if warning.open {
                        "Leave this page"
                    } else {
                        "Do not open"
                    };
                    if ui.add(primary(leave)).clicked() {
                        actions.push(Do::Dismiss);
                    }
                    let elsewhere = !warning.open && !warning.form && self.preset.takes_pages();
                    if elsewhere
                        && let Ok(cell) = Cell::parse(&format!("{}~", self.preset.name))
                        && ui
                            .button("Open in a disposable Cell")
                            .on_hover_text(
                                "A separate window without your cookies. It asks once more.",
                            )
                            .clicked()
                    {
                        actions.push(Do::HandOff(cell, warning.url.clone()));
                    }
                    if ui
                        .add_enabled(!block || *sure, egui::Button::new("Go on"))
                        .clicked()
                    {
                        actions.push(Do::Proceed(false));
                    }
                    if !block
                        && !routine
                        && ui
                            .button("Go on, no more cautions here")
                            .on_hover_text(
                                "You can undo this under \"View Warning Signs and Trust Ledger\"",
                            )
                            .clicked()
                    {
                        actions.push(Do::Proceed(true));
                    }
                });
            }
            Panel::Command { origin, text, sign } => {
                ui.heading(format!("{origin}: a command for your clipboard"));
                ui.label(sign.text.as_str());
                egui::ScrollArea::vertical()
                    .max_height(120.0)
                    .show(ui, |ui| ui.monospace(shorten(text, 2_000)));
                buttons(
                    ui,
                    actions,
                    Some(("Copy it anyway", Do::Accept)),
                    "Do not copy",
                );
            }
            Panel::Trust { site, signs, sites } => {
                ui.heading("Warning signs and Trust Ledger");
                if signs.is_empty() {
                    ui.label("No warning signs on this page. That does not mean it is safe.");
                } else {
                    ui.label(format!("On this page of {site}:"));
                    sign_list(ui, signs);
                }
                ui.separator();
                ui.label("Aegis raises the protection of a site after a strong warning. It then asks before opening a page there with any warning sign. Only you can lower it.");
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| {
                        for (name, held) in sites.iter() {
                            ui.horizontal_wrapped(|ui| {
                                ui.strong(name.as_str());
                                let mut offer = |ui: &mut Ui, label, change| {
                                    if ui.button(label).clicked() {
                                        actions.push(Do::Trust(name.clone(), change));
                                    }
                                };
                                if held.quiet {
                                    ui.label("no cautions, as you chose");
                                    offer(ui, "Warn me again", Change::WarnAgain);
                                } else {
                                    offer(ui, "Lower", Change::Lower);
                                    offer(ui, "Never raise or caution here", Change::Quiet);
                                }
                            });
                            for reason in &held.reasons {
                                let when = ago(now().saturating_sub(reason.time));
                                ui.label(format!("- {} ({when})", reason.text));
                            }
                        }
                        if sites.is_empty() {
                            ui.weak("No site is raised.");
                        }
                    });
                buttons(ui, actions, None, "Close");
            }
            Panel::Offer { url, signs } => {
                let from = site_of(url).unwrap_or_default();
                ui.label(format!(
                    "Download {} from {from}?",
                    shorten(&file_name(url), 80)
                ));
                sign_list(ui, signs);
                buttons(
                    ui,
                    actions,
                    Some(("Download", Do::Download(url.clone()))),
                    "Cancel",
                );
            }
            Panel::HandOff { url, targets } => {
                ui.label(format!(
                    "Open this page of {} in another window?",
                    site_of(url).unwrap_or_default()
                ));
                ui.label("The full address goes there. Your sign-in and what you typed stay here.");
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for target in targets.iter() {
                        if ui.button(format!("Open in {}", target.label())).clicked() {
                            actions.push(Do::HandOff(target.clone(), url.clone()));
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        actions.push(Do::Dismiss);
                    }
                });
            }
            Panel::Cells { named, name } => {
                ui.label("Open a separate window. It has its own cookies and settings.");
                ui.add_space(6.0);
                let startable = PRESETS.iter().filter(|p| p.blocked.is_none());
                ui.horizontal_wrapped(|ui| {
                    for cell in startable.map(Cell::main).chain(named.iter().cloned()) {
                        if cell != self.cell && ui.button(cell.label()).clicked() {
                            actions.push(Do::OpenCell(cell.id()));
                        }
                    }
                });
                // Tor windows have no Cells.
                if !self.preset.uses_tor() {
                    let preset = self.preset;
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("New Cell in {}:", preset.label));
                        let field = ui.add(
                            TextEdit::singleline(name)
                                .hint_text("Name, such as Work")
                                .desired_width(160.0),
                        );
                        let entered =
                            field.lost_focus() && ui.input(|i| i.key_pressed(EguiKey::Enter));
                        if ui.button("Create").clicked() || entered {
                            actions.push(Do::OpenCell(format!("{}+{}", preset.name, name.trim())));
                        }
                        if ui
                            .button("Disposable")
                            .on_hover_text(
                                "Keeps nothing when it closes, except files you download",
                            )
                            .clicked()
                        {
                            actions.push(Do::OpenCell(format!("{}~", preset.name)));
                        }
                    });
                }
                buttons(ui, actions, None, "Cancel");
            }
            Panel::Audit {
                check,
                newest,
                total,
            } => {
                ui.heading(format!("Audit log of {}", self.cell.label()));
                match check {
                    Ok(()) => ui.label(format!(
                        "{total} entries. The check found none changed or missing. The log holds site names, never full addresses."
                    )),
                    Err(e) => ui.colored_label(
                        ui.visuals().error_fg_color,
                        format!("The log failed its check: {e}."),
                    ),
                };
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for entry in newest.iter() {
                            ui.label(format!(
                                "{}  {}  {}  {}",
                                ago(now().saturating_sub(entry.time)),
                                entry.event.replace('-', " "),
                                entry.site,
                                entry.detail
                            ));
                        }
                    });
                buttons(ui, actions, Some(("Clear log", Do::WipeLog)), "Close");
            }
            Panel::Dialog { origin, dialog } => {
                ui.strong(format!("{origin} says:"));
                egui::ScrollArea::vertical()
                    .max_height(160.0)
                    .show(ui, |ui| ui.label(dialog.message()));
                if let SimpleDialog::Prompt(prompt) = dialog {
                    let mut text = prompt.current_value().to_owned();
                    if ui.text_edit_singleline(&mut text).changed() {
                        prompt.set_current_value(&text);
                    }
                }
                let cancel = if matches!(dialog, SimpleDialog::Alert(_)) {
                    "Close"
                } else {
                    "Cancel"
                };
                let accept = (cancel == "Cancel").then_some(("OK", Do::Accept));
                buttons(ui, actions, accept, cancel);
            }
            Panel::Permission { origin, request } => {
                ui.label(format!("{origin} asks to use: {:?}", request.feature()));
                buttons(ui, actions, Some(("Allow once", Do::Accept)), "Refuse");
            }
            Panel::Select { select } => {
                let multiple = select.allow_select_multiple();
                let mut chosen = select.selected_options();
                let before = chosen.clone();
                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .show(ui, |ui| {
                        let mut row = |ui: &mut Ui, option: &servo::SelectElementOption| {
                            let on = chosen.contains(&option.id);
                            let label = egui::Button::selectable(on, option.label.as_str());
                            if ui.add_enabled(!option.is_disabled, label).clicked() {
                                match (multiple, on) {
                                    (true, true) => chosen.retain(|id| *id != option.id),
                                    (true, false) => chosen.push(option.id),
                                    (false, _) => {
                                        chosen = vec![option.id];
                                        actions.push(Do::Accept);
                                    }
                                }
                            }
                        };
                        for entry in select.options() {
                            match entry {
                                SelectElementOptionOrOptgroup::Option(option) => row(ui, option),
                                SelectElementOptionOrOptgroup::Optgroup { label, options } => {
                                    ui.strong(label.as_str());
                                    options.iter().for_each(|option| row(ui, option));
                                }
                            }
                        }
                    });
                if chosen != before {
                    select.select(chosen);
                }
                buttons(ui, actions, None, "Done");
            }
        }
    }
}

fn sign_list(ui: &mut Ui, signs: &[Sign]) {
    for sign in signs {
        ui.colored_label(ui.visuals().warn_fg_color, format!("- {}", sign.text));
    }
}

fn buttons(ui: &mut Ui, actions: &mut Vec<Do>, yes: Option<(&str, Do)>, no: &str) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if let Some((label, action)) = yes
            && ui.button(label).clicked()
        {
            actions.push(action);
        }
        if ui.button(no).clicked() {
            actions.push(Do::Dismiss);
        }
    });
}

fn point(position: PhysicalPosition<f64>) -> DevicePoint {
    DevicePoint::new(position.x as f32, position.y as f32)
}

fn page_modifiers(state: ModifiersState) -> Modifiers {
    let mut modifiers = Modifiers::empty();
    modifiers.set(Modifiers::CONTROL, state.control_key());
    modifiers.set(Modifiers::SHIFT, state.shift_key());
    modifiers.set(Modifiers::ALT, state.alt_key());
    modifiers.set(Modifiers::META, state.super_key());
    modifiers
}

/// Both libraries name keys after the W3C standard, so names carry over; only
/// the Windows key and the space bar are spelled differently.
fn page_key(key: &KeyEvent, modifiers: ModifiersState) -> KeyboardEvent {
    let value = match &key.logical_key {
        WinitKey::Character(text) => Key::Character(text.to_string()),
        WinitKey::Named(WinitNamedKey::Space) => Key::Character(" ".into()),
        WinitKey::Named(WinitNamedKey::Super) => Key::Named(NamedKey::Meta),
        WinitKey::Named(named) => Key::Named(
            format!("{named:?}")
                .parse()
                .unwrap_or(NamedKey::Unidentified),
        ),
        _ => Key::Named(NamedKey::Unidentified),
    };
    let code = match key.physical_key {
        PhysicalKey::Code(KeyCode::SuperLeft) => Code::MetaLeft,
        PhysicalKey::Code(KeyCode::SuperRight) => Code::MetaRight,
        PhysicalKey::Code(code) => format!("{code:?}").parse().unwrap_or(Code::Unidentified),
        PhysicalKey::Unidentified(_) => Code::Unidentified,
    };
    KeyboardEvent::new_without_event(
        if key.state == ElementState::Pressed {
            KeyState::Down
        } else {
            KeyState::Up
        },
        value,
        code,
        match key.location {
            KeyLocation::Standard => Location::Standard,
            KeyLocation::Left => Location::Left,
            KeyLocation::Right => Location::Right,
            KeyLocation::Numpad => Location::Numpad,
        },
        page_modifiers(modifiers),
        key.repeat,
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_edge_of_a_window_resizes_it() {
        use ResizeDirection::*;
        let at = |x, y| border((x, y), (1000.0, 800.0), 2.0);
        assert_eq!(at(500.0, 400.0), None);
        assert_eq!(at(20.0, 20.0), None);
        assert_eq!(at(9.0, 400.0), Some(West));
        assert_eq!(at(10.0, 400.0), None);
        assert_eq!(at(999.0, 400.0), Some(East));
        assert_eq!(at(500.0, 0.0), Some(North));
        assert_eq!(at(500.0, 799.0), Some(South));
        assert_eq!(at(20.0, 1.0), Some(NorthWest));
        assert_eq!(at(999.0, 780.0), Some(SouthEast));
    }

    #[test]
    fn turning_the_wheel_back_stops_the_page_first() {
        assert_eq!(add_turn(100.0, 76.0), 176.0);
        assert_eq!(add_turn(100.0, -76.0), -76.0);
        assert_eq!(add_turn(0.0, 76.0), 76.0);
    }
}
