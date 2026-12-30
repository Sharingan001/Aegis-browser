//! The developer tools, below the page in front. They show what the engine and the page
//! report, without passwords, tokens or the values of cookies (see `diagnostics`).

use std::collections::HashSet;
use std::ops::Range;
use std::time::{Duration, Instant};

use egui::{Align, Button, Key as EguiKey, Layout, RichText, ScrollArea, TextEdit, Ui, vec2};
use servo::{ConsoleLogLevel, WebView, WebViewId};

use super::pages::memory;
use super::view::View;
use super::widgets::{Look, button, button_if, bytes, faded, icon_button, list, pick, tick};
use super::{Do, motion, shorten};
use crate::address::site_of;
use crate::diagnostics::{CookieInfo, Element, Elements, Inspection, MOVED, Request, redacted_url};
use crate::system::{self, Local, Usage};
use crate::theme::{self, colors, icon};
use crate::update;

/// How often the element on screen is measured again, because pages move.
pub(super) const MEASURE_EVERY: Duration = Duration::from_millis(500);

/// Tab, address and whether it is loading.
pub(super) type Asked = (WebViewId, Option<url::Url>, bool);

#[derive(Default)]
pub(super) struct Dock {
    pub part: Part,
    /// What the answers of the page are about. When it changes, the page is asked again.
    pub asked: Option<Asked>,
    filter: String,
    /// The console shows errors and warnings only.
    problems: bool,
    /// Requests of every tab, not only of the one in front.
    all_tabs: bool,
    script: String,
    /// The user read what pasting a script can do.
    warned: bool,
    /// The request whose headers are shown.
    open: Option<usize>,
    /// What the page in front answered last.
    pub inspected: Option<Inspection>,
    pub elements: Option<Elements>,
    /// Elements whose contents are folded away.
    folded: HashSet<usize>,
    /// The element that was chosen, and what the page says about it.
    pub selected: Option<usize>,
    pub element: Option<Element>,
    pub measured: Option<Instant>,
    /// The chosen element has to come into sight.
    pub look_there: bool,
    source: Option<Source>,
    cookies: Option<(String, Vec<CookieInfo>)>,
    usage: Option<(Instant, Usage)>,
    pub profiler: bool,
}

impl Dock {
    /// Drops everything that a page answered.
    pub fn forget(&mut self) {
        (self.inspected, self.elements, self.source) = (None, None, None);
        (self.selected, self.element, self.cookies) = (None, None, None);
        self.folded.clear();
    }

    pub fn set_source(&mut self, text: String) {
        let mut source = Source {
            text,
            ..Source::default()
        };
        source.look_for("");
        self.source = Some(source);
    }

    /// The name of the chosen element.
    pub fn chosen(&self) -> Option<(usize, String)> {
        let at = self.selected?;
        Some((at, self.elements.as_ref()?.rows.get(at)?.1.clone()))
    }
}

/// The HTML of a page, and the lines of it on screen with their numbers.
#[derive(Default)]
struct Source {
    text: String,
    words: String,
    lines: Vec<(usize, Range<usize>)>,
}

impl Source {
    fn look_for(&mut self, words: &str) {
        self.words = words.to_lowercase();
        self.lines.clear();
        let mut start = 0;
        for (index, line) in self.text.split_inclusive('\n').enumerate() {
            if self.words.is_empty() || line.to_lowercase().contains(&self.words) {
                let end = start + line.trim_end().len();
                self.lines.push((index + 1, start..end));
            }
            start += line.len();
        }
    }
}

/// The places of the elements to show with how deep they lie, without what is folded away.
fn unfolded(all: &Elements, folded: &HashSet<usize>, words: &str) -> Vec<(usize, usize)> {
    let mut depths: Vec<Option<usize>> = Vec::with_capacity(all.rows.len());
    let mut shown = Vec::new();
    for (index, (parent, name, id, class, text)) in all.rows.iter().enumerate() {
        // A parent always comes before what is in it.
        let depth = match parent {
            None => Some(0),
            Some(parent) if folded.contains(parent) && words.is_empty() => None,
            Some(parent) => depths[*parent].map(|depth| depth + 1),
        };
        depths.push(depth);
        let found = || {
            let all = format!("{name} #{id} .{class} {text}").to_lowercase();
            all.contains(words)
        };
        if let Some(depth) = depth.filter(|_| found()) {
            shown.push((index, if words.is_empty() { depth } else { 0 }));
        }
    }
    shown
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Part {
    #[default]
    Console,
    Elements,
    Requests,
    Storage,
    Timing,
    Source,
    System,
}

pub(super) const PARTS: [(Part, &str); 7] = [
    (Part::Console, "Console"),
    (Part::Elements, "Elements"),
    (Part::Requests, "Requests"),
    (Part::Storage, "Storage"),
    (Part::Timing, "Timing"),
    (Part::Source, "Source"),
    (Part::System, "System"),
];

fn is_problem(level: &ConsoleLogLevel) -> bool {
    matches!(level, ConsoleLogLevel::Error | ConsoleLogLevel::Warn)
}

/// Rows close together, for long lists. Set after the buttons above them.
fn dense(ui: &mut Ui) {
    ui.spacing_mut().interact_size.y = 20.0;
    ui.spacing_mut().item_spacing.y = 2.0;
}

/// Name and value beside each other.
fn fact(ui: &mut Ui, name: &str, value: impl Into<String>) {
    ui.weak(name);
    ui.add(egui::Label::new(value.into()).wrap());
    ui.end_row();
}

impl View<'_> {
    pub fn dock(&mut self, ui: &mut Ui) {
        ui.set_min_size(ui.available_size());
        ui.spacing_mut().interact_size.y = 26.0;
        ui.spacing_mut().button_padding.y = 3.0;
        ui.horizontal(|ui| {
            let now = &mut self.pages.dock.part;
            let before = *now;
            if ui.available_width() < 620.0 {
                let all = PARTS.map(|(part, name)| (part, name.to_owned()));
                list(ui, "Tool", now, &all, "");
            } else {
                for (part, name) in PARTS {
                    pick(ui, now, part, name);
                }
            }
            if *now != before {
                self.pages.dock.asked = None;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, true, icon::CLOSE, "Close the developer tools").clicked() {
                    let close = crate::palette::Action::Developer;
                    self.actions.push(Do::Run(close));
                }
            });
        });
        ui.separator();
        let below = motion::arrive(ui, "tool", self.pages.dock.part as usize);
        ui.add_space(below);
        let tab = self.tabs.get(self.active);
        let site = tab.filter(|t| t.page().is_none()).map(|t| t.view.clone());
        if let Some(site) = &site {
            let now = (site.id(), site.url(), self.loading);
            let state = &mut self.pages.dock;
            if state.asked.as_ref() != Some(&now) {
                state.forget();
                state.asked = Some(now);
                self.actions.push(Do::Inspect);
            }
        }
        match (self.pages.dock.part, site) {
            (Part::System, site) => self.system(ui, site.as_ref()),
            (Part::Requests, site) => self.requests(ui, site.as_ref()),
            (_, None) => {
                ui.weak("Open a web page to look into it.");
            }
            (Part::Console, Some(site)) => self.console(ui, &site),
            (Part::Elements, Some(_)) => self.elements(ui),
            (Part::Source, Some(_)) => self.source(ui),
            (Part::Storage, Some(site)) => self.storage(ui, &site),
            (Part::Timing, Some(_)) => self.timing(ui),
        }
    }

    fn console(&mut self, ui: &mut Ui, site: &WebView) {
        let state = &mut self.pages.dock;
        let actions = &mut *self.actions;
        let iso = self.settings.iso_dates;
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut state.filter)
                    .hint_text("Filter")
                    .desired_width(200.0),
            );
            tick(ui, &mut state.problems, "Only errors and warnings");
            if button(ui, "Clear").clicked() {
                let id = site.id();
                self.engine
                    .with_diagnostics(|d| d.messages.retain(|m| m.tab != id));
            }
        });
        // Laid out first, so that it stays in reach however high the list is.
        let frame = egui::Frame::NONE.inner_margin(egui::Margin::symmetric(0, 4));
        egui::Panel::bottom("console input")
            .frame(frame)
            .show_separator_line(false)
            .show_inside(ui, |ui| {
                if !state.warned {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("A script you paste here can act as you on this site. Never paste one that somebody sent you.")
                                .color(colors().warning),
                        );
                        if button(ui, "I understand").clicked() {
                            state.warned = true;
                        }
                    });
                    return;
                }
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let some = !state.script.trim().is_empty();
                        let run = button_if(ui, some, "Run").clicked();
                        let field = ui.add(
                            TextEdit::singleline(&mut state.script)
                                .code_editor()
                                .hint_text("A script to run in this page")
                                .desired_width(f32::INFINITY),
                        );
                        let entered =
                            field.lost_focus() && ui.input(|i| i.key_pressed(EguiKey::Enter));
                        if (run || entered) && some {
                            actions.push(Do::Script(std::mem::take(&mut state.script)));
                            field.request_focus();
                        }
                    });
                });
            });
        let filter = state.filter.to_lowercase();
        ScrollArea::vertical()
            .id_salt("console")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                dense(ui);
                self.engine.with_diagnostics(|d| {
                    let mut any = false;
                    for message in d.messages.iter().filter(|m| {
                        m.tab == site.id()
                            && (!state.problems || is_problem(&m.level))
                            && m.text.to_lowercase().contains(&filter)
                    }) {
                        any = true;
                        let color = match message.level {
                            ConsoleLogLevel::Error => colors().error,
                            ConsoleLogLevel::Warn => colors().warning,
                            _ if message.own => colors().accent,
                            _ => colors().text,
                        };
                        let time = Local::from(message.time).time(iso);
                        ui.horizontal_top(|ui| {
                            ui.weak(RichText::new(time).small());
                            let text = RichText::new(&message.text).monospace().color(color);
                            ui.add(egui::Label::new(text).wrap());
                        });
                    }
                    if !any {
                        ui.weak("No messages. The page has written nothing since the tools were turned on.");
                    }
                });
            });
    }

    fn elements(&mut self, ui: &mut Ui) {
        let state = &mut self.pages.dock;
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut state.filter)
                    .hint_text("Filter")
                    .desired_width(200.0),
            );
            if button(ui, "Read again").clicked() {
                state.asked = None;
            }
            if state.elements.as_ref().is_some_and(|e| e.more) {
                ui.weak(RichText::new("Only the first 4000 elements are shown.").small());
            }
        });
        let Some(all) = &state.elements else {
            ui.weak("The page has not answered yet.");
            return;
        };
        dense(ui);
        let mut chosen = None;
        if let Some(element) = &state.element {
            let width = (ui.available_width() * 0.4).min(380.0);
            egui::Panel::right("element")
                .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(12, 0)))
                .resizable(false)
                .exact_size(width)
                .show_inside(ui, |ui| element_facts(ui, element));
        }
        let shown = unfolded(all, &state.folded, &state.filter.trim().to_lowercase());
        let height = ui.spacing().interact_size.y;
        let mut area = ScrollArea::vertical()
            .id_salt("elements")
            .auto_shrink([false, false]);
        if std::mem::take(&mut state.look_there) {
            let place = shown.iter().position(|(at, _)| Some(*at) == state.selected);
            let step = height + ui.spacing().item_spacing.y;
            let middle = ui.available_height() / 2.0;
            area =
                area.vertical_scroll_offset((place.unwrap_or(0) as f32 * step - middle).max(0.0));
        }
        area.show_rows(ui, height, shown.len(), |ui, range| {
            ui.spacing_mut().button_padding = vec2(5.0, 1.0);
            for (index, depth) in &shown[range] {
                let (_, name, id, class, text) = &all.rows[*index];
                let next = all.rows.get(index + 1);
                let has_more = next.is_some_and(|row| row.0 == Some(*index));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    ui.add_space(14.0 * (*depth).min(30) as f32);
                    let is_folded = state.folded.contains(index);
                    if has_more {
                        let (sign, word) = if is_folded {
                            (icon::CHEVRON, "Unfold")
                        } else {
                            (icon::DOWN, "Fold")
                        };
                        let fold = Button::new(theme::icon(sign, 8.0)).min_size(vec2(18.0, 18.0));
                        let fold = faded(ui, true, fold, Look::bare());
                        let title = format!("{word} {name}");
                        super::widgets::name_it(&fold, egui::WidgetType::Button, true, &title);
                        if fold.clicked() && !state.folded.remove(index) {
                            state.folded.insert(*index);
                        }
                    } else {
                        ui.add_space(20.0);
                    }
                    let mut about = String::new();
                    if !id.is_empty() {
                        about += &format!("#{id} ");
                    }
                    for class in class.split_whitespace().take(4) {
                        about += &format!(".{class} ");
                    }
                    let c = colors();
                    let line = Button::new((
                        RichText::new(name).monospace().color(c.accent),
                        RichText::new(about).small().color(c.quiet),
                        RichText::new(shorten(text, 60)).small(),
                    ))
                    .truncate();
                    let on = state.selected == Some(*index);
                    let mut look = Look::bare();
                    if on {
                        look.rest = c.overlay;
                    }
                    if faded(ui, true, line, look).clicked() {
                        chosen = Some((*index, name.clone()));
                    }
                });
            }
        });
        if let Some((at, name)) = chosen {
            state.selected = Some(at);
            self.actions.push(Do::Element(at, name));
        }
    }

    fn source(&mut self, ui: &mut Ui) {
        let state = &mut self.pages.dock;
        let Some(source) = &mut state.source else {
            ui.weak("The page has not answered yet.");
            return;
        };
        ui.horizontal(|ui| {
            let field = TextEdit::singleline(&mut state.filter).hint_text("Filter");
            ui.add(field.desired_width(200.0));
            if button(ui, "Copy all").clicked() {
                self.actions.push(Do::Copy(source.text.clone()));
            }
            if button(ui, "Read again").clicked() {
                state.asked = None;
            }
            let about = "As it is now, after scripts. What fields hold is left out.";
            ui.weak(RichText::new(about).small());
        });
        if source.words != state.filter.to_lowercase() {
            source.look_for(&state.filter);
        }
        if source.lines.is_empty() {
            ui.weak("No line has these letters.");
        }
        dense(ui);
        let height = ui.spacing().interact_size.y;
        ScrollArea::both()
            .id_salt("source")
            .auto_shrink([false, false])
            .show_rows(ui, height, source.lines.len(), |ui, range| {
                for (number, line) in &source.lines[range] {
                    ui.horizontal(|ui| {
                        ui.weak(RichText::new(format!("{number:>5}")).monospace());
                        // Longer ones are found with the filter, and copied whole.
                        let text = shorten(&source.text[line.clone()], 1_000);
                        let text = RichText::new(text).monospace();
                        ui.add(egui::Label::new(text).extend());
                    });
                }
            });
    }

    fn requests(&mut self, ui: &mut Ui, site: Option<&WebView>) {
        let state = &mut self.pages.dock;
        let iso = self.settings.iso_dates;
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut state.filter)
                    .hint_text("Filter")
                    .desired_width(200.0),
            );
            tick(ui, &mut state.all_tabs, "All tabs");
            if button(ui, "Clear").clicked() {
                self.engine.with_diagnostics(|d| d.requests.clear());
                state.open = None;
            }
        });
        let filter = state.filter.to_lowercase();
        let tab = site.map(WebView::id);
        self.engine.with_diagnostics(|d| {
            let shown: Vec<_> = d
                .requests
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, r)| {
                    (state.all_tabs || (r.tab == tab && tab.is_some()))
                        && r.url.to_lowercase().contains(&filter)
                })
                .collect();
            if shown.is_empty() {
                ui.weak("No requests since the tools were turned on. Reload the page to see them.");
                return;
            }
            let answers = shown.iter().filter_map(|(_, r)| r.answer.as_ref());
            let size: usize = answers.filter(|a| !a.cached).map(|a| a.bytes).sum();
            let total = format!("{} requests, {} loaded", shown.len(), bytes(size as u64));
            ui.weak(RichText::new(total).small());
            ScrollArea::vertical()
                .id_salt("requests")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    dense(ui);
                    for (index, request) in shown {
                        let on = state.open == Some(index);
                        let mut about = request.kind.clone();
                        if request.redirect {
                            about += ", redirect";
                        }
                        if !request.note.is_empty() {
                            about = format!("{}, {about}", request.note);
                        }
                        if let Some(answer) = request.answer.as_ref().filter(|a| a.status.is_ok()) {
                            let from = if answer.cached { "from memory, " } else { "" };
                            let size = bytes(answer.bytes as u64);
                            about += &format!(", {from}{size}, {} ms", answer.millis);
                        }
                        let color = if request.note.is_empty() {
                            colors().quiet
                        } else {
                            colors().warning
                        };
                        let (status, warns) = status(request);
                        let shade = if warns {
                            colors().error
                        } else {
                            colors().quiet
                        };
                        let line = format!("{}  {}", request.method, request.url);
                        let row = Button::new((
                            RichText::new(format!("{status:<5}"))
                                .monospace()
                                .color(shade),
                            RichText::new(line).small(),
                        ))
                        .right_text(RichText::new(about).small().color(color))
                        .truncate()
                        .min_size(vec2(ui.available_width(), 0.0));
                        let mut look = Look::bare();
                        if on {
                            look.rest = colors().overlay;
                        }
                        if faded(ui, true, row, look).clicked() {
                            state.open = (!on).then_some(index);
                        }
                        if on {
                            request_facts(ui, index, request, iso);
                        }
                    }
                });
        });
    }

    fn storage(&mut self, ui: &mut Ui, site: &WebView) {
        let Some(url) = site.url() else { return };
        let engine = self.engine;
        let state = &mut self.pages.dock;
        let address = url.to_string();
        if state.cookies.as_ref().is_none_or(|(of, _)| *of != address) {
            state.cookies = Some((address, engine.cookies(url.clone())));
        }
        ui.horizontal(|ui| {
            if button(ui, "Read again").clicked() {
                state.asked = None;
            }
            if let Some(site) = site_of(&url)
                && button(ui, format!("Clear the data of {site}")).clicked()
            {
                state.asked = None;
                self.actions.push(Do::Sweep(vec![site]));
            }
            ui.weak(
                RichText::new("Values are not shown, because they can sign somebody in.").small(),
            );
        });
        ScrollArea::vertical()
            .id_salt("storage")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                dense(ui);
                let cookies = state.cookies.as_ref().map_or(&[][..], |(_, all)| all);
                ui.strong(format!("Cookies this page gets ({})", cookies.len()));
                egui::Grid::new("cookies")
                    .num_columns(4)
                    .striped(true)
                    .show(ui, |ui| {
                        for cookie in cookies {
                            ui.label(shorten(&cookie.name, 60));
                            ui.weak(format!("{} letters", cookie.length));
                            ui.weak(format!("{}{}", cookie.domain, cookie.path));
                            ui.weak(&cookie.rules);
                            ui.end_row();
                        }
                    });
                let empty = Inspection::default();
                let found = state.inspected.as_ref().unwrap_or(&empty);
                for (title, names) in [
                    ("Local storage", &found.local),
                    ("Session storage", &found.session),
                ] {
                    ui.add_space(4.0);
                    ui.strong(format!("{title} ({})", names.len()));
                    egui::Grid::new(title).num_columns(2).show(ui, |ui| {
                        for (name, length) in names {
                            ui.label(shorten(name, 80));
                            ui.weak(format!("{length} letters"));
                            ui.end_row();
                        }
                    });
                }
            });
    }

    fn timing(&mut self, ui: &mut Ui) {
        let state = &mut self.pages.dock;
        ui.horizontal(|ui| {
            if button(ui, "Measure again").clicked() {
                state.asked = None;
            }
            ui.weak(RichText::new("As the page itself reports it.").small());
        });
        let Some(found) = &state.inspected else {
            ui.weak("The page has not answered yet.");
            return;
        };
        ScrollArea::vertical()
            .id_salt("timing")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                dense(ui);
                let after = |ms: f64| match ms {
                    0.0 => "not yet".into(),
                    ms => format!("{ms:.0} ms"),
                };
                egui::Grid::new("timing").num_columns(2).show(ui, |ui| {
                    fact(ui, "Usable after", after(found.interactive));
                    fact(ui, "Document ready after", after(found.ready));
                    fact(ui, "Loaded after", after(found.loaded));
                    fact(ui, "Elements", found.elements.to_string());
                });
                ui.add_space(4.0);
                ui.strong(format!(
                    "Parts of the page, slowest first ({})",
                    found.parts.len()
                ));
                let mut parts: Vec<_> = found.parts.iter().collect();
                parts.sort_by(|a, b| b.2.total_cmp(&a.2));
                egui::Grid::new("parts")
                    .num_columns(4)
                    .striped(true)
                    .show(ui, |ui| {
                        for (address, kind, ms, size) in parts {
                            // The engine reports no time for some parts.
                            ui.label(if *ms > 0.0 {
                                format!("{ms:.0} ms")
                            } else {
                                "unknown".into()
                            });
                            ui.weak(kind);
                            ui.weak(match *size {
                                0.0 => String::new(),
                                size => bytes(size as u64),
                            });
                            ui.label(shorten(address, 120)).on_hover_text(address);
                            ui.end_row();
                        }
                    });
            });
    }

    /// Facts about this window that help to report a problem. None of them name a site.
    fn facts(&self, usage: &Usage) -> Vec<(&'static str, String)> {
        let (history, bookmarks, problems) = self
            .engine
            .with_profile(|p| (p.history.len(), p.bookmarks.len(), p.problems.len()));
        let settings = &self.settings;
        vec![
            ("Aegis", update::VERSION.into()),
            ("Engine", "Servo 0.9.0".into()),
            ("Computer", std::env::consts::ARCH.into()),
            ("Preset", self.preset.label.into()),
            ("Tabs", self.tabs.len().to_string()),
            ("Memory of this window", memory(usage.own_bytes)),
            (
                "Memory of pages",
                format!(
                    "{} in {} processes",
                    memory(usage.page_bytes),
                    usage.page_processes
                ),
            ),
            ("Kept", format!("{history} visits, {bookmarks} bookmarks")),
            ("Files set aside as damaged", problems.to_string()),
            (
                "Choices",
                format!(
                    "{:?} theme, {}% text, {:?} density, HTTPS only {}, plain scripts {}",
                    settings.theme,
                    settings.text_size,
                    settings.density,
                    settings.https_only || self.preset.https_only(),
                    settings.plain_scripts,
                ),
            ),
        ]
    }

    fn system(&mut self, ui: &mut Ui, site: Option<&WebView>) {
        const EVERY: Duration = Duration::from_secs(2);
        let old = self.pages.dock.usage.take();
        let (at, usage) = old
            .filter(|(at, _)| at.elapsed() < EVERY)
            .unwrap_or_else(|| (Instant::now(), system::usage()));
        let facts = self.facts(&usage);
        self.pages.dock.usage = Some((at, usage));
        ui.ctx().request_repaint_after(EVERY);
        ui.horizontal(|ui| {
            if button(ui, "Copy as a report").clicked() {
                let lines = facts
                    .iter()
                    .map(|(name, value)| format!("{name}: {value}\n"));
                self.actions.push(Do::Copy(lines.collect()));
            }
            let mut on = self.pages.dock.profiler;
            let text = "Draw the engine's own measurements over the page";
            let can = site.is_some() || on;
            let answer = ui.add_enabled_ui(can, |ui| tick(ui, &mut on, text));
            if answer.inner.changed() {
                self.actions.push(Do::Profiler);
            }
        });
        ScrollArea::vertical()
            .id_salt("system")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                dense(ui);
                egui::Grid::new("system").num_columns(2).show(ui, |ui| {
                    for (name, value) in facts {
                        fact(ui, name, value);
                    }
                    if let Some(url) = site.and_then(WebView::url) {
                        fact(ui, "Page in front", redacted_url(&url));
                    }
                });
                ui.add_space(4.0);
                ui.strong("Notices and errors of this session");
                if self.notices.is_empty() {
                    ui.weak("None.");
                }
                let iso = self.settings.iso_dates;
                for (time, text) in self.notices {
                    ui.horizontal_top(|ui| {
                        ui.weak(RichText::new(Local::from(*time).time(iso)).small());
                        ui.add(egui::Label::new(text).wrap());
                    });
                }
            });
    }
}

/// The number of an answer, and whether it says that something went wrong.
fn status(request: &Request) -> (String, bool) {
    match request.answer.as_ref().map(|a| &a.status) {
        Some(Ok(status)) => (status.to_string(), *status >= 400),
        Some(Err(why)) if why == MOVED => ("moved".into(), false),
        Some(Err(_)) => ("error".into(), true),
        None if request.note.is_empty() => ("...".into(), false),
        None => ("-".into(), false),
    }
}

fn request_facts(ui: &mut Ui, index: usize, request: &Request, iso: bool) {
    let grid = |name: &'static str| egui::Grid::new((name, index)).num_columns(2);
    grid("asked").show(ui, |ui| {
        fact(ui, "Address", request.url.as_str());
        fact(ui, "Time", Local::from(request.time).time(iso));
        for (name, value) in &request.headers {
            fact(ui, name, value.as_str());
        }
    });
    let Some(answer) = &request.answer else {
        return;
    };
    ui.add_space(4.0);
    ui.strong("Answer");
    grid("answered").show(ui, |ui| {
        match &answer.status {
            Ok(status) => fact(ui, "Status", status.to_string()),
            Err(why) => fact(ui, "Status", why.as_str()),
        }
        for (name, value) in &answer.headers {
            fact(ui, name, value.as_str());
        }
    });
}

fn element_facts(ui: &mut Ui, element: &Element) {
    let [x, y, width, height] = element.area;
    ScrollArea::vertical()
        .id_salt("element")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.label(RichText::new(&element.name).font(theme::strong(14.0)));
            ui.weak(format!(
                "{width:.0} by {height:.0} pixels, at {x:.0}, {y:.0}"
            ));
            for (title, facts) in [
                ("Attributes", &element.attributes),
                ("Style", &element.style),
            ] {
                if facts.is_empty() {
                    continue;
                }
                ui.add_space(6.0);
                ui.strong(title);
                egui::Grid::new(title).num_columns(2).show(ui, |ui| {
                    for (name, value) in facts {
                        fact(ui, name, value.as_str());
                    }
                });
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_hides_what_is_inside() {
        let text = r#"{"rows":[[null,"html","","",""],[0,"body","","",""],[1,"p","a","","Hi"],[0,"i","","",""]],"at":null,"more":false}"#;
        let all = Elements::read(text).unwrap();
        let shown =
            |folded: &[usize], words| unfolded(&all, &folded.iter().copied().collect(), words);
        assert_eq!(shown(&[], ""), [(0, 0), (1, 1), (2, 2), (3, 1)]);
        assert_eq!(shown(&[1], ""), [(0, 0), (1, 1), (3, 1)]);
        assert_eq!(shown(&[0], ""), [(0, 0)]);
        // A search finds what is folded away, too.
        assert_eq!(shown(&[0], "#a"), [(2, 0)]);
    }

    #[test]
    fn lines_of_the_source_keep_their_numbers() {
        let mut source = Source {
            text: "<p>\r\n\u{c4} <b>\n\nend".into(),
            ..Source::default()
        };
        source.look_for("");
        let lines: Vec<_> = source
            .lines
            .iter()
            .map(|(n, at)| (*n, &source.text[at.clone()]))
            .collect();
        assert_eq!(lines, [(1, "<p>"), (2, "\u{c4} <b>"), (3, ""), (4, "end")]);
        source.look_for("\u{c4}");
        assert_eq!(source.lines.len(), 1);
        assert_eq!(source.lines[0].0, 2);
    }
}
