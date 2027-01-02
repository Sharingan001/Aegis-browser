//! Uses every control of the interface, for `tests/live.rs`: it draws the real interface
//! without a window, finds each button, switch and field in what a screen reader is told,
//! and clicks or types. A control that does nothing, or that has no name, is a mistake.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::time::{Duration, Instant};

use egui::accesskit::{Action as Can, Node, NodeId, Role, Toggled};
use egui::{Event, PointerButton, Pos2, RawInput, Rect, vec2};
use servo::{AuthenticationRequest, ConsoleLogLevel, EmbedderControl, WebView};
use url::Url;

use super::bar::Field;
use super::dock::PARTS;
use super::pages::{Pages, SECTIONS};
use super::side::SIDES;
use super::view::{ROOM, View};
use super::{Clear, Do, Edited, Find, Menu, Page, Panel, Suggestions, Tab};
use crate::cell::Cell;
use crate::downloads::{Record, State};
use crate::engine::{Engine, Warning};
use crate::history::suggest;
use crate::ledger::{Finding as Sign, Level, Reason, Site};
use crate::profile::{Kept, LastTab};
use crate::settings::Settings;
use crate::system::now;
use crate::theme;
use crate::update::Update;

/// The parts of the window that the interface borrows.
struct Stage<'a> {
    engine: &'a Engine,
    ctx: egui::Context,
    time: f64,
    /// Seconds between two frames.
    step: f64,
    size: egui::Vec2,
    applied: Settings,
    tabs: Vec<Tab>,
    active: usize,
    address: String,
    editing: bool,
    page_has_keys: bool,
    panel: Option<Panel>,
    pages: Pages,
    dock: bool,
    find: Option<Find>,
    menu: Option<Menu>,
    suggestions: Suggestions,
    notices: VecDeque<(u64, String)>,
    shown_downloads: Vec<usize>,
    closed: Vec<LastTab>,
    crashed: bool,
}

/// Every control on screen, with what a screen reader is told about it.
type Tree = Vec<(NodeId, Node)>;

impl Stage<'_> {
    /// Draws once. Returns what the user did, and what is on screen.
    fn frame(&mut self, events: Vec<Event>) -> (Vec<Do>, Tree) {
        self.time += self.step;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            focused: true,
            events,
            ..RawInput::default()
        };
        let cell = self.engine.cell().clone();
        let settings = self.engine.with_profile(|p| p.settings.clone());
        let own = self.tabs[self.active].page();
        let mut actions = Vec::new();
        let mut view = View {
            preset: cell.preset,
            cell,
            engine: self.engine,
            settings,
            applied: &self.applied,
            has_signs: true,
            camera: self.active == 0,
            raised: false,
            loading: false,
            crashed: self.crashed,
            tabs: &self.tabs,
            active: self.active,
            maximized: false,
            full: false,
            dock: self.dock,
            address: &mut self.address,
            editing: &mut self.editing,
            focus_address: false,
            page_has_keys: &mut self.page_has_keys,
            panel: &mut self.panel,
            pages: &mut self.pages,
            find: &mut self.find,
            menu: &self.menu,
            tooltip: None,
            suggestions: &mut self.suggestions,
            notice: Some(("A notice", Some("Do something"))),
            notices: &self.notices,
            shown_downloads: &self.shown_downloads,
            downloads_dir: Path::new("C:\\downloads"),
            closed: &self.closed,
            shots: &[],
            actions: &mut actions,
        };
        let output = self.ctx.clone().run_ui(input, |ui| {
            let side = view.show(ui);
            let (page, ..) = view.page_room();
            let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt("page").max_rect(page));
            match own {
                Some(Page::Start) => view.start_page(ui),
                Some(own) => view.own_page(ui, own),
                None => {}
            }
            view.page_edge(ui, page);
            view.sidebar(ui, side);
            view.show_above(ui, page, own.is_none());
        });
        let tree = output.platform_output.accesskit_update;
        let mut tree = tree.expect("the tree is on").nodes;
        // The order is not the same in each frame.
        tree.sort_by_key(|(id, _)| *id);
        (actions, tree)
    }

    fn idle(&mut self) -> (Vec<Do>, Tree) {
        let mut did = Vec::new();
        for _ in 0..3 {
            did.extend(self.frame(Vec::new()).0);
        }
        let (more, tree) = self.frame(Vec::new());
        did.extend(more);
        (did, tree)
    }

    fn click(&mut self, at: Pos2) -> (Vec<Do>, Tree) {
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut did = self.frame(vec![press(true)]).0;
        did.extend(self.frame(vec![press(false)]).0);
        let (more, tree) = self.idle();
        did.extend(more);
        (did, tree)
    }

    /// Forgets which menus are open and where the keyboard is.
    fn fresh(&mut self) {
        self.ctx.memory_mut(|m| *m = Default::default());
        let settings = self.engine.with_profile(|p| p.settings.clone());
        theme::apply(&self.ctx, &settings, true, false, true, None);
    }
}

fn is_field(node: &Node) -> bool {
    matches!(
        node.role(),
        Role::TextInput | Role::PasswordInput | Role::MultilineTextInput
    )
}

fn is_control(node: &Node) -> bool {
    let role = matches!(
        node.role(),
        Role::Button
            | Role::CheckBox
            | Role::RadioButton
            | Role::ComboBox
            | Role::Link
            | Role::SpinButton
            | Role::ColorWell
            | Role::Slider
    );
    is_field(node) || (role && node.supports_action(Can::Click))
}

/// Something else is chosen by choosing this one, so choosing it again does nothing.
fn is_chosen(node: &Node) -> bool {
    node.role() != Role::CheckBox && node.toggled() == Some(Toggled::True)
}

fn name(node: &Node, tree: &Tree) -> String {
    let own = node.label().or(node.placeholder()).unwrap_or_default();
    if !own.is_empty() {
        return own.into();
    }
    let labels = node.labelled_by().iter();
    let labels = labels.filter_map(|id| tree.iter().find(|(other, _)| other == id));
    labels
        .filter_map(|(_, node)| node.label().or(node.value()))
        .collect()
}

fn middle(node: &Node) -> Option<Pos2> {
    let b = node.bounds()?;
    Some(Pos2::new(
        ((b.x0 + b.x1) / 2.0) as f32,
        ((b.y0 + b.y1) / 2.0) as f32,
    ))
}

/// What was tested, and what was wrong.
#[derive(Default)]
pub struct Report {
    pub tested: Vec<String>,
    pub mistakes: Vec<String>,
}

struct Scene<'a> {
    name: String,
    /// Puts everything back to where the scene starts.
    set: Box<dyn Fn(&mut Stage) + 'a>,
}

impl Scene<'_> {
    fn start(&self, stage: &mut Stage, path: &[NodeId]) -> Tree {
        stage.fresh();
        (self.set)(stage);
        let mut tree = stage.idle().1;
        for step in path {
            let at = tree.iter().find(|(id, _)| id == step);
            let at = at.and_then(|(_, node)| middle(node));
            let Some(at) = at else { break };
            stage.frame(vec![Event::PointerMoved(at)]);
            tree = stage.click(at).1;
        }
        tree
    }

    /// Uses each control that is not in `known`, and then those that it brings up.
    fn run(
        &self,
        stage: &mut Stage,
        path: &[NodeId],
        known: &mut HashSet<NodeId>,
        report: &mut Report,
    ) {
        let tree = self.start(stage, path);
        let controls: Vec<_> = tree.iter().filter(|(_, n)| is_control(n)).collect();
        let new: Vec<_> = controls
            .into_iter()
            .filter(|(id, _)| known.insert(*id))
            .collect();
        for (id, node) in new {
            let name = name(node, &tree);
            let title = format!("{}: {:?} '{name}'", self.name, node.role());
            let place = middle(node).unwrap_or_default();
            let mut wrong = |what: &str| {
                let place = format!("{:.0},{:.0}", place.x, place.y);
                report.mistakes.push(format!("{title} {what} at {place}"));
            };
            if name.trim().is_empty() {
                wrong("has no name");
            }
            let wide = f64::from(stage.size.x);
            if node
                .bounds()
                .is_some_and(|b| b.x0 < -1.0 || b.x1 > wide + 1.0)
            {
                wrong("reaches out of the window");
            }
            if node.is_disabled() || is_chosen(node) {
                continue;
            }
            let Some(at) = middle(node) else {
                wrong("has no place");
                continue;
            };
            if at.x < 0.0 || at.x > stage.size.x || at.y < 0.0 || at.y > stage.size.y {
                wrong("cannot be reached");
                continue;
            }
            self.start(stage, path);
            // The pointer changes how things look, which is not an effect.
            stage.frame(vec![Event::PointerMoved(at)]);
            let before = stage.idle().1;
            let (did, mut after) = stage.click(at);
            let value = |tree: &Tree| {
                let node = tree.iter().find(|(other, _)| other == id);
                node.and_then(|(_, n)| n.value().map(str::to_owned))
            };
            if is_field(node) {
                let typed = stage.frame(vec![Event::Text("7".into())]).0;
                after = stage.idle().1;
                // What comes up while the user types must not take the keyboard away.
                let once = value(&after);
                stage.frame(vec![Event::Text("8".into())]);
                let twice = value(&stage.idle().1);
                if typed.is_empty() && once != value(&before) && once == twice {
                    wrong("takes one letter only");
                }
                // A password is not told to screen readers, so its field looks empty.
                let hidden = matches!(&stage.panel, Some(Panel::SignIn { password, .. }) if !password.is_empty());
                if typed.is_empty() && !hidden && value(&before) == value(&after) {
                    wrong("does not take text");
                }
            } else if did.is_empty() && before == after {
                wrong("does nothing");
            }
            report.tested.push(title);
            // Each section of the settings has a scene of its own.
            let section = SECTIONS.iter().any(|(_, section)| *section == name);
            let opened =
                did.is_empty() && !section && !is_field(node) && node.role() != Role::ColorWell;
            let more = after
                .iter()
                .any(|(id, n)| is_control(n) && !known.contains(id));
            if opened && more && path.len() < 2 {
                let path = [path, &[*id]].concat();
                self.run(stage, &path, known, report);
            }
        }
    }
}

fn sign() -> Sign {
    Sign {
        rule: "test",
        points: 5,
        text: "A reason".into(),
    }
}

/// Fills the profile, so that every list has something in it.
fn fill(engine: &Engine) {
    let url = |path: &str| Url::parse(&format!("https://example.com/{path}")).unwrap();
    engine.with_profile(|p| {
        for index in 0..4 {
            p.history
                .add(&url(&index.to_string()), now() - index * 90_000);
        }
        p.visits.insert("example.com".into(), now());
        for path in ["a", "b", "c"] {
            crate::bookmarks::add(&mut p.bookmarks, url(path).as_str(), path, now());
        }
        let states = [
            State::Saved,
            State::Held,
            State::Failed("Cancelled.".into()),
        ];
        p.downloads = states
            .into_iter()
            .enumerate()
            .map(|(id, state)| {
                let mut record = Record::new(id, &url("file.pdf"), now());
                (record.size, record.state) = (5_000, state);
                record
            })
            .collect();
        // Not usual values, so that everything can be put back.
        p.settings.text_size = 110;
        p.settings.bookmarks_bar = true;
        p.settings.link_cleaner = false;
        p.settings.search = "https://example.com/?q=%s".into();
        p.settings
            .shortcuts
            .insert("reload".into(), "F5".to_owned());
        p.settings.developer = true;
        p.settings.ask_close = true;
        p.kept = Kept {
            reading: p.bookmarks.clone(),
            tiles: p.bookmarks[..2].to_vec(),
            folders: vec!["Work".into()],
            ..Kept::default()
        };
    });
}

/// Fills the developer tools, whose own buttons empty them.
fn talk(engine: &Engine, webview: &WebView) {
    engine.with_diagnostics(|d| {
        d.messages.clear();
        d.requests.clear();
        d.message(webview.id(), ConsoleLogLevel::Error, "broken", false);
        d.message(webview.id(), ConsoleLogLevel::Log, "fine", false);
        d.requests.push_back(crate::diagnostics::Request {
            time: now(),
            tab: Some(webview.id()),
            method: "GET".into(),
            url: "https://example.com/".into(),
            kind: "Document".into(),
            headers: vec![("accept".into(), "text/html".into())],
            redirect: false,
            note: "",
            started: std::time::Instant::now(),
            answer: Some(crate::diagnostics::Answer {
                status: Ok(200),
                headers: vec![("content-type".into(), "text/html".into())],
                bytes: 5_000,
                cached: false,
                millis: 12,
            }),
        });
    });
}

/// Panels of Aegis that need nothing from a page.
fn panels<'a>(engine: &'a Engine, webview: &'a WebView) -> Vec<(&'static str, PanelMaker<'a>)> {
    let url = Url::parse("https://example.com/file.pdf").unwrap();
    let cell = engine.cell().clone();
    let another = Cell::parse("standard+Another").unwrap();
    let warning = {
        let url = url.clone();
        move |level, open, sure| Panel::Guard {
            warning: Warning {
                webview: webview.clone(),
                url: url.clone(),
                signs: vec![sign()],
                level,
                open,
                form: false,
            },
            sure,
        }
    };
    let (warning_2, warning_3) = (warning.clone(), warning.clone());
    let (offer, xray, about, hand) = (url.clone(), url.clone(), url.clone(), url);
    let targets = vec![another.clone(), cell];
    let entries: Vec<_> = engine.with_profile(|p| p.audit.entries().to_vec());
    vec![
        (
            "commands",
            Box::new(|| Panel::Palette {
                query: String::new(),
            }),
        ),
        ("posture", Box::new(|| Panel::Posture)),
        ("site", Box::new(move || Panel::Site { url: about.clone() })),
        ("about", Box::new(|| Panel::About)),
        ("clearing", Box::new(|| Panel::Clear(Clear::default()))),
        (
            "x-ray",
            Box::new(move || Panel::Xray {
                url: xray.clone(),
                result: Some(Ok(Vec::new())),
            }),
        ),
        (
            "sweeper",
            Box::new(|| Panel::Sweep {
                sites: vec!["old.example".into()],
            }),
        ),
        (
            "download",
            Box::new(move || Panel::Offer {
                url: offer.clone(),
                signs: vec![sign()],
            }),
        ),
        (
            "caution",
            Box::new(move || warning(Level::Caution, true, false)),
        ),
        (
            "blocked page",
            Box::new(move || warning_2(Level::Block, false, false)),
        ),
        (
            "blocked page, second step",
            Box::new(move || warning_3(Level::Block, false, true)),
        ),
        (
            "clipboard",
            Box::new(|| Panel::Command {
                origin: "https://example.com".into(),
                text: "powershell".into(),
                sign: sign(),
            }),
        ),
        (
            "camera",
            Box::new(move || Panel::Camera {
                site: "example.com".into(),
                view: webview.clone(),
                since: Instant::now().checked_sub(Duration::from_secs(9)),
            }),
        ),
        (
            "a way into the network",
            Box::new(move || Panel::Near {
                site: "example.com".into(),
                host: "192.168.1.1".into(),
                view: webview.clone(),
            }),
        ),
        (
            "ledger",
            Box::new(|| {
                let reason = Reason {
                    rule: "test".into(),
                    text: "A reason".into(),
                    time: now(),
                };
                let raised = Site {
                    reasons: vec![reason],
                    ..Site::default()
                };
                let quiet = Site {
                    quiet: true,
                    ..Site::default()
                };
                let sites = vec![
                    ("example.com".into(), raised),
                    ("example.org".into(), quiet),
                ];
                Panel::Trust {
                    site: "example.com".into(),
                    signs: vec![sign()],
                    sites,
                }
            }),
        ),
        (
            "handing over",
            Box::new(move || Panel::HandOff {
                url: hand.clone(),
                targets: targets.clone(),
            }),
        ),
        (
            "Cells",
            Box::new(move || Panel::Cells {
                named: vec![another.clone()],
                name: "New".into(),
            }),
        ),
        (
            "audit log",
            Box::new(move || Panel::Audit {
                check: Ok(()),
                newest: entries.clone(),
                total: 1,
            }),
        ),
        (
            "damaged audit log",
            Box::new(|| Panel::Audit {
                check: Err("Entry 3 was changed.".into()),
                newest: Vec::new(),
                total: 1,
            }),
        ),
        (
            "updates",
            Box::new(|| Panel::Updates {
                result: Some(Ok(None)),
                loading: false,
            }),
        ),
        (
            "a newer version",
            Box::new(|| Panel::Updates {
                result: Some(Ok(Some(Update {
                    version: "99.0.0".into(),
                    sha256: String::new(),
                }))),
                loading: false,
            }),
        ),
        (
            "restoring",
            Box::new(|| Panel::Restore {
                settings: Box::default(),
                bookmarks: Vec::new(),
                kept: Kept::default(),
                changes: vec!["HTTPS only off".into()],
            }),
        ),
        (
            "changing a bookmark",
            Box::new(|| Panel::Edit {
                what: Edited::Bookmark("https://example.com/a".into()),
                title: "a".into(),
                url: "https://example.com/a".into(),
                folder: String::new(),
            }),
        ),
        (
            "new shortcut",
            Box::new(|| Panel::Edit {
                what: Edited::Tile(None),
                title: String::new(),
                url: String::new(),
                folder: String::new(),
            }),
        ),
        (
            "asking first",
            Box::new(|| Panel::Confirm {
                title: "Sure?".into(),
                text: "This cannot be undone.".into(),
                yes: "Yes",
                does: None,
            }),
        ),
    ]
}

type PanelMaker<'a> = Box<dyn Fn() -> Panel + 'a>;

/// Opens, closes and drags tabs with animations on, and measures each frame. The tabs follow each
/// other from left to right `above` the page, or from top to bottom beside it.
fn check_motion(stage: &mut Stage, above: bool) -> Result<(), String> {
    stage.engine.with_profile(|p| p.settings.tabs_above = above);
    stage.fresh();
    let settings = stage.engine.with_profile(|p| p.settings.clone());
    theme::apply(&stage.ctx, &settings, true, true, true, None);
    stage.step = 1.0 / 60.0;
    // The place of a tab along its row, and how long it is there.
    let along = |r: &Rect| if above { r.min.x } else { r.min.y };
    let long = |r: &Rect| if above { r.width() } else { r.height() };
    let here = |r: &Rect| {
        if above {
            r.max.y <= 60.0
        } else {
            r.max.x <= theme::size::COLUMN && r.width() > 150.0
        }
    };
    let places = |tree: &Tree| -> Vec<Rect> {
        let tabs = tree
            .iter()
            .filter(|(_, n)| n.role() == Role::Button && n.toggled().is_some());
        let mut found: Vec<_> = tabs
            .filter_map(|(_, n)| n.bounds())
            .map(|b| {
                Rect::from_min_max(
                    Pos2::new(b.x0 as f32, b.y0 as f32),
                    Pos2::new(b.x1 as f32, b.y1 as f32),
                )
            })
            .filter(here)
            .collect();
        found.sort_by(|a, b| along(a).total_cmp(&along(b)));
        found
    };
    let settle = |stage: &mut Stage| {
        let mut tree = Vec::new();
        for _ in 0..60 {
            tree = stage.frame(Vec::new()).1;
        }
        places(&tree)
    };
    let two = settle(stage);
    if two.len() != 2 {
        return Err(format!("motion: found {two:?} instead of two tabs"));
    }
    // A new tab grows, frame by frame, and nothing jumps.
    let view = stage.engine.open(super::blank(), 1.0);
    stage.tabs.push(Tab::new(view, Some(Page::Start)));
    let mut sizes = Vec::new();
    for _ in 0..60 {
        let now = places(&stage.frame(Vec::new()).1);
        sizes.push(now.get(2).map_or(0.0, long));
    }
    let steps: Vec<_> = sizes.windows(2).map(|w| w[1] - w[0]).collect();
    let whole = sizes[59];
    let grows = steps.iter().all(|s| (-0.01..whole * 0.5).contains(s));
    let moved = steps.iter().filter(|s| **s > 0.0).count();
    if !grows || moved < 5 || whole < if above { 80.0 } else { 30.0 } {
        return Err(format!("motion: a new tab does not grow: {sizes:?}"));
    }
    // The first tab is dragged over the second, and asks to change places once.
    let three = settle(stage);
    let from = three[0].left_center() + vec2(60.0, 0.0);
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    stage.frame(vec![Event::PointerMoved(from)]);
    stage.frame(vec![press(from, true)]);
    let mut moves = Vec::new();
    let way = three[1].center() - three[0].center();
    for part in 1..=20 {
        let at = from + way * part as f32 / 20.0;
        for does in stage.frame(vec![Event::PointerMoved(at)]).0 {
            if let Do::MoveTab(a, b) = does {
                moves.push((a, b));
                let tab = stage.tabs.remove(a);
                stage.tabs.insert(b, tab);
            }
        }
    }
    stage.frame(vec![press(from + way, false)]);
    let after = settle(stage);
    // Back to their order, also for what is tested after a mistake here.
    stage.tabs.swap(0, 1);
    // From the first tab, because a row that is too long can lie a little further along. How wide
    // it is depends on the fonts of the computer.
    let same = |a: &[Rect], b: &[Rect]| {
        let from = |all: &[Rect], index: usize| all[index].min - all[0].min;
        let mut both = 0..a.len().min(b.len());
        both.all(|index| (from(a, index) - from(b, index)).length() < 1.0)
    };
    if moves != [(0, 1)] || after.len() != 3 || !same(&after, &three) {
        return Err(format!(
            "motion: dragging gave {moves:?}, and {after:?} from {three:?}"
        ));
    }
    // The others close the gap of a tab that is gone.
    stage.tabs.remove(1);
    let gap = places(&stage.frame(Vec::new()).1);
    let closed = settle(stage);
    let jumped = gap.len() != 2 || along(&gap[1]) < along(&three[1]) + 1.0;
    if jumped || closed.len() != 2 || !same(&closed, &two) {
        return Err(format!(
            "motion: the gap closed from {gap:?} to {closed:?}, but there were {two:?} and {three:?}"
        ));
    }
    let view = stage.engine.open(super::blank(), 1.0);
    stage.tabs[1] = Tab::new(view, Some(Page::Start));
    Ok(())
}

/// Uses every control in a window of this width. `webview` shows a site. The controls
/// that the site asked for, and its request to sign in, are answered along the way.
pub fn check_controls(
    engine: &Engine,
    webview: &WebView,
    asked: Vec<EmbedderControl>,
    sign_in: Option<AuthenticationRequest>,
    width: f32,
) -> Report {
    fill(engine);
    let ctx = egui::Context::default();
    let usual = engine.with_profile(|p| p.settings.clone());
    theme::apply(&ctx, &usual, true, false, true, None);
    // Takes the fonts over, before the memory is emptied for the first control.
    let _ = ctx.run_ui(RawInput::default(), |_| {});
    ctx.enable_accesskit();
    let mut applied = engine.with_profile(|p| p.settings.clone());
    applied.https_only = !applied.https_only;
    let empty = engine.open(super::blank(), 1.0);
    let mut stage = Stage {
        engine,
        ctx,
        time: 1.0,
        step: 0.4,
        // High enough that nothing has to be scrolled into view.
        size: vec2(width, 9000.0),
        applied,
        tabs: vec![
            Tab::new(webview.clone(), None),
            Tab::new(empty, Some(Page::Start)),
        ],
        active: 0,
        address: String::new(),
        editing: false,
        page_has_keys: false,
        panel: None,
        pages: Pages::default(),
        dock: false,
        find: None,
        menu: None,
        suggestions: Suggestions {
            found: Vec::new(),
            picked: None,
            field: Field::default(),
            below: Rect::NOTHING,
        },
        notices: VecDeque::from([(now(), "A notice".to_owned())]),
        shown_downloads: vec![0, 1, 2],
        closed: vec![LastTab {
            url: "https://example.com/closed".into(),
            title: "Closed".into(),
            pinned: false,
        }],
        crashed: false,
    };
    let clean = |stage: &mut Stage| {
        talk(engine, webview);
        stage.tabs[0].pinned = false;
        stage.active = 0;
        stage.address = "https://example.com/".into();
        stage.editing = false;
        stage.panel = None;
        stage.pages = Pages::default();
        stage.dock = false;
        stage.crashed = false;
        stage.find = None;
        stage.menu = None;
        stage.suggestions.found.clear();
        engine.with_profile(|p| {
            p.settings.sidebar.clear();
            (p.settings.tabs_above, p.settings.small_column) = (true, false);
        });
    };
    let on_page = |page: Page| {
        move |stage: &mut Stage| {
            clean(stage);
            stage.active = 1;
            stage.tabs[1].own = Some(page);
        }
    };
    let cell = engine.cell().clone();
    let mut scenes = vec![
        Scene {
            name: "window".into(),
            set: Box::new(clean),
        },
        Scene {
            name: "page that stopped".into(),
            set: Box::new(move |stage| {
                clean(stage);
                stage.crashed = true;
            }),
        },
    ];
    scenes.push(Scene {
        name: "tabs beside the page".into(),
        set: Box::new(move |stage| {
            clean(stage);
            engine.with_profile(|p| p.settings.tabs_above = false);
        }),
    });
    scenes.push(Scene {
        name: "only icons beside the page".into(),
        set: Box::new(move |stage| {
            clean(stage);
            engine.with_profile(|p| {
                (p.settings.tabs_above, p.settings.small_column) = (false, true);
            });
        }),
    });
    scenes.push(Scene {
        name: "a list in the place of the tabs".into(),
        set: Box::new(move |stage| {
            clean(stage);
            engine.with_profile(|p| {
                p.settings.tabs_above = false;
                p.settings.sidebar = "downloads".into();
            });
        }),
    });
    for page in [Page::Start, Page::History, Page::Bookmarks, Page::Downloads] {
        if page.is_for(&cell) {
            scenes.push(Scene {
                name: format!("{page:?}"),
                set: Box::new(on_page(page)),
            });
        }
    }
    for (section, name) in SECTIONS {
        scenes.push(Scene {
            name: format!("Settings, {name}"),
            set: Box::new(move |stage| {
                on_page(Page::Settings)(stage);
                stage.pages.section = section;
                stage.pages.sites = Some(vec![("example.com".into(), "cookies".into(), None)]);
                let another = Cell::parse("standard+Another").unwrap();
                stage.pages.cells = Some(vec![another]);
            }),
        });
    }
    if !engine.preset().is_banking() {
        for (part, name) in PARTS {
            scenes.push(Scene {
                name: format!("Developer tools, {name}"),
                set: Box::new(move |stage| {
                    clean(stage);
                    stage.dock = true;
                    stage.pages.dock.part = part;
                    let text = r#"{"rows":[[null,"html","","",""],[0,"body","","",""]],"at":null,"more":false}"#;
                    stage.pages.dock.elements = crate::diagnostics::Elements::read(text);
                    stage.pages.dock.set_source("<html>\n<body>".into());
                    let url = webview.url();
                    stage.pages.dock.asked = Some((webview.id(), url, false));
                }),
            });
        }
    }
    for (_, id, _, name) in SIDES {
        scenes.push(Scene {
            name: format!("sidebar, {name}"),
            set: Box::new(move |stage| {
                clean(stage);
                stage.pages.cells = Some(vec![Cell::parse("standard+Another").unwrap()]);
                engine.with_profile(|p| p.settings.sidebar = id.into());
            }),
        });
    }
    scenes.push(Scene {
        name: "pinned tab".into(),
        set: Box::new(move |stage| {
            clean(stage);
            stage.tabs[0].pinned = true;
        }),
    });
    scenes.push(Scene {
        name: "find".into(),
        set: Box::new(move |stage| {
            clean(stage);
            stage.find = Some(Find {
                words: "a".into(),
                focus: false,
                current: 1,
                count: 2,
            });
        }),
    });
    let start = on_page(Page::Start);
    scenes.push(Scene {
        name: "start page with words".into(),
        set: Box::new(move |stage| {
            start(stage);
            stage.pages.start.text = "words".into();
        }),
    });
    if cell.keeps_data() {
        scenes.push(Scene {
            name: "suggestions".into(),
            set: Box::new(move |stage| {
                clean(stage);
                stage.editing = true;
                let open = [("https://example.com/tab".into(), "Tab".into())];
                stage.suggestions.found =
                    engine.with_profile(|p| suggest("exam", &open, &p.history, &p.bookmarks, 6));
            }),
        });
    }
    for (name, make) in panels(engine, webview) {
        scenes.push(Scene {
            name: format!("panel, {name}"),
            set: Box::new(move |stage| {
                clean(stage);
                stage.panel = Some(make());
            }),
        });
    }
    // What a page asks for cannot be asked twice, so it is lent out and taken back.
    let origin = "https://example.com".to_owned();
    let mut lent: Vec<(String, Option<Panel>, Option<Menu>)> = Vec::new();
    for control in asked {
        let origin = origin.clone();
        lent.push(match control {
            EmbedderControl::ContextMenu(control) => {
                let at = Pos2::new(20.0, 400.0);
                ("page menu".into(), None, Some(Menu { control, at }))
            }
            EmbedderControl::SimpleDialog(dialog) => {
                let panel = Panel::Dialog { origin, dialog };
                ("dialog of a page".into(), Some(panel), None)
            }
            EmbedderControl::SelectElement(select) => (
                "list of a page".into(),
                Some(Panel::Select { select }),
                None,
            ),
            EmbedderControl::ColorPicker(picker) => {
                let color = [1, 2, 3];
                let panel = Panel::Color {
                    origin,
                    picker,
                    color,
                };
                ("color of a page".into(), Some(panel), None)
            }
            _ => continue,
        });
    }
    if let Some(request) = sign_in {
        let panel = Panel::SignIn {
            request,
            user: String::new(),
            password: String::new(),
            signs: vec![sign()],
        };
        lent.push(("sign-in".into(), Some(panel), None));
    }
    for (name, panel, menu) in lent {
        let own = (panel.is_some(), menu.is_some());
        let kept = RefCell::new((panel, menu));
        scenes.push(Scene {
            name,
            set: Box::new(move |stage| {
                let mut kept = kept.borrow_mut();
                let (panel, menu) = &mut *kept;
                let (panel, menu) = (
                    panel
                        .take()
                        .or_else(|| stage.panel.take().filter(|_| own.0)),
                    menu.take().or_else(|| stage.menu.take().filter(|_| own.1)),
                );
                clean(stage);
                (stage.panel, stage.menu) = (panel, menu);
            }),
        });
    }
    let mut report = Report::default();
    clean(&mut stage);
    for above in [true, false] {
        // A small window has them above in any case.
        if (above || width >= ROOM)
            && let Err(e) = check_motion(&mut stage, above)
        {
            report.mistakes.push(e);
        }
        (stage.step, stage.active) = (0.4, 0);
        stage.tabs.truncate(2);
    }
    // The bars around the page are the same everywhere, so they are used once.
    let mut bars = HashSet::new();
    for scene in scenes {
        let mut known = bars.clone();
        scene.run(&mut stage, &[], &mut known, &mut report);
        if scene.name == "window" {
            bars = known;
        }
    }
    report
}
