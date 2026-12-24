//! The developer tools, below the page in front. They show what the engine and the page
//! report, without passwords, tokens or the values of cookies (see `diagnostics`).

use std::time::{Duration, Instant};

use egui::{Align, Button, Key as EguiKey, Layout, RichText, ScrollArea, TextEdit, Ui, vec2};
use servo::{ConsoleLogLevel, WebView};

use super::pages::memory;
use super::view::{View, icon_button, option, pick, tick};
use super::{Do, shorten};
use crate::diagnostics::{CookieInfo, Inspection, redacted_url};
use crate::engine::site_of;
use crate::system::{self, Local, Usage};
use crate::theme::{colors, icon};
use crate::update;

#[derive(Default)]
pub(super) struct Dock {
    part: Part,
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
    cookies: Option<(String, Vec<CookieInfo>)>,
    usage: Option<(Instant, Usage)>,
    pub profiler: bool,
}

impl Dock {
    pub fn show(&mut self, part: Part) {
        self.part = part;
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Part {
    #[default]
    Console,
    Requests,
    Storage,
    Timing,
    System,
}

pub(super) const PARTS: [(Part, &str); 5] = [
    (Part::Console, "Console"),
    (Part::Requests, "Requests"),
    (Part::Storage, "Storage"),
    (Part::Timing, "Timing"),
    (Part::System, "System"),
];

fn is_problem(level: &ConsoleLogLevel) -> bool {
    matches!(level, ConsoleLogLevel::Error | ConsoleLogLevel::Warn)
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
            for (part, name) in PARTS {
                let now = &mut self.pages.dock.part;
                if pick(ui, now, part, name).clicked() {
                    self.actions.push(Do::Inspect);
                    self.pages.dock.cookies = None;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, true, icon::CLOSE, "Close the developer tools").clicked() {
                    let close = crate::palette::Action::Developer;
                    self.actions.push(Do::Run(close));
                }
            });
        });
        ui.separator();
        let tab = self.tabs.get(self.active);
        let site = tab.filter(|t| t.page().is_none()).map(|t| t.view.clone());
        match (self.pages.dock.part, site) {
            (Part::System, site) => self.system(ui, site.as_ref()),
            (Part::Requests, site) => self.requests(ui, site.as_ref()),
            (_, None) => {
                ui.weak("Open a web page to look into it.");
            }
            (Part::Console, Some(site)) => self.console(ui, &site),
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
            if ui.button("Clear").clicked() {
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
                        if ui.button("I understand").clicked() {
                            state.warned = true;
                        }
                    });
                    return;
                }
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let some = !state.script.trim().is_empty();
                        let run = ui.add_enabled(some, Button::new("Run")).clicked();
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
                ui.spacing_mut().item_spacing.y = 2.0;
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
            if ui.button("Clear").clicked() {
                self.engine.with_diagnostics(|d| d.requests.clear());
                state.open = None;
            }
            ui.weak(RichText::new("The engine does not report answers yet.").small());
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
            ScrollArea::vertical()
                .id_salt("requests")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    for (index, request) in shown {
                        let on = state.open == Some(index);
                        let time = Local::from(request.time).time(iso);
                        let mut about = request.kind.clone();
                        if request.redirect {
                            about += ", redirect";
                        }
                        if !request.note.is_empty() {
                            about = format!("{}, {about}", request.note);
                        }
                        let color = if request.note.is_empty() {
                            colors().quiet
                        } else {
                            colors().warning
                        };
                        let line = format!("{time}  {}  {}", request.method, request.url);
                        let row = Button::selectable(on, RichText::new(line).small())
                            .right_text(RichText::new(about).small().color(color))
                            .truncate()
                            .min_size(vec2(ui.available_width(), 0.0));
                        if option(ui, on, row).clicked() {
                            state.open = (!on).then_some(index);
                        }
                        if on {
                            egui::Grid::new(("headers", index))
                                .num_columns(2)
                                .show(ui, |ui| {
                                    fact(ui, "Address", request.url.as_str());
                                    for (name, value) in &request.headers {
                                        fact(ui, name, value.as_str());
                                    }
                                });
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
            if ui.button("Read again").clicked() {
                state.cookies = None;
                self.actions.push(Do::Inspect);
            }
            if let Some(site) = site_of(&url)
                && ui.button(format!("Clear the data of {site}")).clicked()
            {
                state.cookies = None;
                self.actions.push(Do::Sweep(vec![site]));
                self.actions.push(Do::Inspect);
            }
            ui.weak(
                RichText::new("Values are not shown, because they can sign somebody in.").small(),
            );
        });
        ScrollArea::vertical()
            .id_salt("storage")
            .auto_shrink([false, false])
            .show(ui, |ui| {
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
            if ui.button("Measure again").clicked() {
                self.actions.push(Do::Inspect);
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
                                size => super::view::bytes(size as u64),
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
            ("Aegis", format!("{} (preview)", update::VERSION)),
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
            if ui.button("Copy as a report").clicked() {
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
