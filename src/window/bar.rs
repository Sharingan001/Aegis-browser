//! The toolbar: going back and forth, the address, downloads and the main menu.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::{
    Align, Area, Button, Color32, Frame, Id, Key as EguiKey, Layout, Margin, Order, Popup,
    PopupCloseBehavior, RichText, TextBuffer, TextEdit, Ui, vec2,
};
use servo::WebView;

use super::view::View;
use super::widgets::{
    Look, button, called, empty, faded, icon_button, icon_button_in, icon_toggle, menu_row, row,
    white,
};
use super::{Do, Tab, motion, shorten, whole_address};
use crate::address::site_of;
use crate::cell::Kind;
use crate::downloads::{self, State};
use crate::history::Suggestion;
use crate::palette::{Action, COMMANDS};
use crate::preset::Preset;
use crate::settings::{SEARCH, Settings};
use crate::theme::{self, colors, icon, size};

pub(super) const DOWNLOADS: &str = "downloads of this session";
/// How long the button says that the address was copied, in seconds.
const COPIED: f64 = 1.5;

fn go_to(known: &Suggestion) -> Do {
    let url = known.url.clone();
    if known.open {
        Do::Switch(url)
    } else {
        Do::Go(url)
    }
}

pub(super) fn hint(preset: &Preset, settings: &Settings) -> String {
    if preset.is_banking() {
        return "Enter your bank's address".into();
    }
    match engine_name(settings) {
        Some(name) => format!("Search with {name} or enter an address"),
        None if settings.search.is_empty() => "Enter an address".into(),
        None => "Search or enter an address".into(),
    }
}

fn engine_name(settings: &Settings) -> Option<&'static str> {
    let known = SEARCH.iter().find(|(_, url)| *url == settings.search);
    known.map(|(name, _)| *name)
}

/// Writes an address with its site in clear letters and the rest in quiet ones, because the
/// site is what tells one page from another.
fn painted(ui: &Ui, text: &str, plain: bool) -> LayoutJob {
    let c = colors();
    let font = egui::TextStyle::Body.resolve(ui.style());
    let look = |color| TextFormat::simple(font.clone(), color);
    let mut job = LayoutJob::default();
    let host = text.find("://").map(|at| at + 3).filter(|_| !plain);
    match host {
        Some(start) => {
            let end = text[start..].find(['/', '?', '#']);
            let end = end.map_or(text.len(), |at| start + at);
            job.append(&text[..start], 0.0, look(c.quiet));
            job.append(&text[start..end], 0.0, look(c.text));
            job.append(&text[end..], 0.0, look(c.quiet));
        }
        None => job.append(text, 0.0, look(c.text)),
    }
    job
}

impl View<'_> {
    pub fn toolbar(&mut self, ui: &mut Ui) {
        // The row is as high as the address field, so that everything has one middle.
        ui.spacing_mut().interact_size.y = 32.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let open = !self.settings.sidebar.is_empty();
            let name = if open {
                "Hide the sidebar"
            } else {
                "Show the sidebar"
            };
            let name = self.named(name, Action::Sidebar);
            if icon_toggle(ui, open, icon::SIDEBAR, &name).clicked() {
                self.actions.push(Do::Run(Action::Sidebar));
            }
            let back = self.view().is_some_and(WebView::can_go_back);
            let forward = self.view().is_some_and(WebView::can_go_forward);
            let reload = if self.loading {
                (icon::CLOSE, "Stop", Action::Stop)
            } else {
                (icon::RELOAD, "Reload", Action::Reload)
            };
            let home = (icon::HOME, "Home", Action::Home);
            // Without it, the address keeps its room. The keys stay.
            let wide = ui.available_width() >= 600.0;
            for (shown, on, (icon, name, action)) in [
                (true, back, (icon::BACK, "Back", Action::Back)),
                (true, forward, (icon::FORWARD, "Forward", Action::Forward)),
                (true, true, reload),
                (self.settings.home_button && wide, true, home),
            ] {
                if shown && icon_button(ui, on, icon, &self.named(name, action)).clicked() {
                    self.actions.push(Do::Run(action));
                }
            }
            ui.add_space(4.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.main_menu(ui);
                self.download_button(ui);
                ui.add_space(4.0);
                let c = colors();
                let typing = motion::state(ui.ctx(), Id::new("typing"), *self.editing);
                let before = Id::new("address field");
                let over = ui
                    .data(|d| d.get_temp::<egui::Rect>(before))
                    .is_some_and(|area| ui.rect_contains_pointer(area));
                let over = motion::state(ui.ctx(), Id::new("over address"), over);
                let fill = c.base.lerp_to_gamma(c.raised, 0.4 * over.max(typing));
                let edge = c
                    .edge
                    .lerp_to_gamma(c.overlay, over)
                    .lerp_to_gamma(c.accent, typing);
                let field = Frame::NONE
                    .fill(fill)
                    .stroke(theme::line(edge))
                    .corner_radius(size::ROUND_LARGE)
                    .inner_margin(Margin::symmetric(3, 2))
                    .show(ui, |ui| {
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| self.address(ui));
                    });
                ui.data_mut(|d| d.insert_temp(before, field.response.rect));
            });
        });
    }

    /// The color of the window's preset or Cell, under the toolbar. It moves while a page loads.
    pub fn progress(&self, ui: &Ui, toolbar: egui::Rect) {
        let mut line = toolbar;
        let painter = ui.ctx().layer_painter(ui.layer_id());
        if self.is_marked() {
            line.min.y = line.max.y - 2.0;
            painter.rect_filled(line, 0.0, self.accent());
        } else {
            line.min.y = line.max.y - 1.0;
            painter.rect_filled(line, 0.0, colors().edge);
        }
        let shown = motion::open(ui.ctx(), "loading", self.loading);
        if shown == 0.0 {
            return;
        }
        line.min.y = line.max.y - 2.0;
        if motion::is_on(ui.ctx()) {
            let part = line.width() * 0.3;
            let way = (ui.input(|i| i.time) / 1.2).fract() as f32;
            line.min.x += (line.width() + part) * way - part;
            line.max.x = line.min.x + part;
            ui.ctx().request_repaint();
        }
        let color = colors().accent.gamma_multiply(shown);
        painter.rect_filled(line.intersect(toolbar), 0.0, color);
    }

    /// Whether this window has other rules or cookies than the ordinary one.
    fn is_marked(&self) -> bool {
        self.preset.name != "standard" || self.cell.kind != Kind::Main
    }

    fn main_menu(&mut self, ui: &mut Ui) {
        let button = icon_button(ui, true, icon::MORE, "Menu");
        if button.clicked() {
            *self.page_has_keys = false;
        }
        let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&button));
        let shown = motion::open(ui.ctx(), "menu shown", open);
        Popup::menu(&button).gap(6.0 * shown - 2.0).show(|ui| {
            ui.multiply_opacity(shown.max(0.05));
            ui.set_width(290.0);
            // In a small window, the rest is reached with the wheel.
            let highest = ui.ctx().content_rect().height() - 100.0;
            egui::ScrollArea::vertical()
                .max_height(highest)
                // Or it keeps the height of its first frame.
                .min_scrolled_height(highest)
                .show(ui, |ui| self.main_menu_rows(ui));
        });
    }

    fn main_menu_rows(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 1.0;
        let scope = self.scope();
        for group in [
            &[
                Action::NewTab,
                Action::ReopenTab,
                Action::TabList,
                Action::OpenCell,
            ][..],
            &[
                Action::Bookmarks,
                Action::ReadLater,
                Action::History,
                Action::Downloads,
                Action::ClearData,
            ],
            &[Action::Find, Action::FullScreen, Action::HandOver],
            &[
                Action::Commands,
                Action::Settings,
                Action::Developer,
                Action::Source,
                Action::Updates,
                Action::About,
            ],
            &[Action::Quit],
        ] {
            for action in group {
                let command = COMMANDS.iter().find(|c| c.action == *action);
                let Some(command) = command.filter(|c| c.is_available(scope)) else {
                    continue;
                };
                let on = match action {
                    Action::ReopenTab => !self.closed.is_empty(),
                    Action::ReadLater | Action::HandOver | Action::Source => self.has_site(),
                    _ => true,
                };
                if menu_row(ui, on, command.title, self.keys(*action)) {
                    self.actions.push(Do::Run(*action));
                    ui.close();
                }
            }
            if group.contains(&Action::Find) {
                self.zoom_row(ui);
            }
            if !group.contains(&Action::Quit) {
                ui.add_space(3.0);
                ui.separator();
                ui.add_space(3.0);
            }
        }
    }

    fn zoom_row(&mut self, ui: &mut Ui) {
        let zoom = self.view().map_or(1.0, WebView::page_zoom);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label("Zoom");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.spacing_mut().button_padding = vec2(9.0, 3.0);
                for (text, action) in [
                    ("+".to_owned(), Action::ZoomIn),
                    (format!("{:.0}%", zoom * 100.0), Action::ZoomReset),
                    ("\u{2212}".to_owned(), Action::ZoomOut),
                ] {
                    let title = COMMANDS.iter().find(|c| c.action == action);
                    let button = button(ui, text);
                    if button
                        .on_hover_text(title.map_or("", |c| c.title))
                        .clicked()
                    {
                        self.actions.push(Do::Run(action));
                    }
                }
            });
        });
    }

    /// Opens the downloads of this session. Its line shows how far the running ones are.
    fn download_button(&mut self, ui: &mut Ui) {
        let (mut done, mut total, mut running, mut held) = (0, 0, 0, false);
        self.engine.with_profile(|p| {
            for record in p.downloads.iter().rev().take(50) {
                held |= record.state == State::Held && self.shown_downloads.contains(&record.id);
                if record.state == State::Running
                    && let Some(progress) = self.engine.progress(record.id)
                {
                    running += 1;
                    done += progress.done.load(Ordering::Relaxed);
                    total += progress.total.load(Ordering::Relaxed);
                }
            }
        });
        let c = colors();
        let name = match (held, running) {
            (true, _) => "Downloads, one waits for you".into(),
            (_, 0) => "Downloads of this session".into(),
            (_, 1) => "Downloads, one is running".into(),
            (_, n) => format!("Downloads, {n} are running"),
        };
        let color = if held {
            c.warning
        } else if running > 0 {
            c.accent
        } else {
            c.text
        };
        let sign = theme::icon(icon::DOWNLOAD, size::ICON).color(color);
        let button = icon_button_in(ui, true, sign, &name, Look::bare());
        if button.clicked() {
            *self.page_has_keys = false;
        }
        if running > 0 {
            let mut line = button.rect.shrink2(vec2(6.0, 0.0));
            line.min.y = line.max.y - 3.0;
            line.max.y -= 1.0;
            ui.painter().rect_filled(line, 1.0, c.overlay);
            // Without a known size, the line says only that something happens.
            let part = if total > 0 {
                (done as f32 / total as f32).min(1.0)
            } else {
                0.3
            };
            line.set_width(line.width() * part);
            ui.painter().rect_filled(line, 1.0, c.accent);
            // The worker does not wake the window for every piece.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
        }
        let id = Id::new(DOWNLOADS);
        let shown = motion::open(ui.ctx(), DOWNLOADS, Popup::is_id_open(ui.ctx(), id));
        Popup::from_toggle_button_response(&button)
            .id(id)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .gap(6.0 * shown - 2.0)
            .show(|ui| {
                ui.multiply_opacity(shown.max(0.05));
                let width = (ui.ctx().content_rect().width() - 40.0).min(400.0);
                ui.set_width(width);
                self.downloads(ui);
            });
    }

    fn downloads(&mut self, ui: &mut Ui) {
        let records: Vec<_> = self.engine.with_profile(|p| {
            let shown = |r: &&downloads::Record| self.shown_downloads.contains(&r.id);
            p.downloads.iter().rev().filter(shown).cloned().collect()
        });
        if records.is_empty() {
            let text = "Files that you download appear here.";
            empty(ui, icon::DOWNLOAD, "Nothing downloaded yet", text);
            ui.add_space(24.0);
        }
        let highest = (ui.ctx().content_rect().height() - 180.0).clamp(120.0, 360.0);
        egui::ScrollArea::vertical()
            .max_height(highest)
            .min_scrolled_height(highest)
            .show(ui, |ui| {
                for record in &records {
                    self.download_line(ui, record, true);
                }
            });
        ui.separator();
        ui.horizontal(|ui| {
            if button(ui, "Show all").clicked() {
                self.actions.push(Do::Run(Action::Downloads));
                ui.close();
            }
            if button(ui, "Open the folder").clicked() {
                self.actions.push(Do::ShowFile(self.download_folder()));
                ui.close();
            }
        });
    }

    fn address(&mut self, ui: &mut Ui) {
        let url = self.view().and_then(WebView::url);
        let narrow = ui.available_width() < 400.0;
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.spacing_mut().interact_size.y = 26.0;
        ui.spacing_mut().button_padding = vec2(8.0, 3.0);
        // An ordinary window needs no mark, and the site needs the room.
        if !narrow || self.is_marked() {
            self.preset_badge(ui, narrow);
        }
        self.transport(ui, url.as_ref());
        let mark = match (self.has_signs, self.raised) {
            (true, _) => "Warning signs",
            (false, true) => "Protection raised",
            _ => "",
        };
        if !mark.is_empty() {
            let text = RichText::new(mark).small().color(colors().warning);
            let sign = theme::icon(icon::WARNING, size::ICON_SMALL).color(colors().warning);
            let button = if narrow {
                Button::new(sign)
            } else {
                Button::new((sign, text))
            };
            let button = faded(ui, true, button, Look::bare());
            let name = format!("{mark}. See why");
            super::widgets::name_it(&button, egui::WidgetType::Button, true, &name);
            if button.on_hover_text(name).clicked() {
                self.actions.push(Do::Run(Action::Trust));
            }
        }
        ui.add_space(4.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if self.has_site()
                && let Some(url) = &url
            {
                self.page_buttons(ui, url, narrow);
            }
            let zoom = self.view().map_or(1.0, WebView::page_zoom) * 100.0;
            if (zoom - 100.0).abs() > 0.5 && self.has_site() {
                let text = RichText::new(format!("{zoom:.0}%")).small();
                let zoom = faded(ui, true, Button::new(text), Look::bare());
                if zoom.on_hover_text("Reset zoom").clicked() {
                    self.actions.push(Do::Run(Action::ZoomReset));
                }
            }
            self.address_field(ui);
        });
    }

    /// Which window this is. Only a page in the ordinary one has no color here.
    fn preset_badge(&mut self, ui: &mut Ui, narrow: bool) {
        let text = match self.cell.name() {
            Some(name) if narrow => shorten(name, 8),
            Some(name) => format!("{name}: {}", self.preset.label),
            None => self.preset.label.into(),
        };
        let badge = if self.is_marked() {
            let button = Button::new(white(&text).size(12.0));
            let mut look = Look::bare();
            (look.rest, look.over) = (self.accent(), self.accent());
            faded(ui, true, button, look)
        } else {
            let sign = theme::icon(icon::SHIELD, size::ICON_SMALL).color(colors().quiet);
            let text = RichText::new(text).small().color(colors().quiet);
            faded(ui, true, Button::new((sign, text)), Look::bare())
        };
        let name = format!("{}: what it protects", self.preset.label);
        super::widgets::name_it(&badge, egui::WidgetType::Button, true, &name);
        let badge = badge.on_hover_text(name);
        if badge.clicked() {
            self.actions.push(Do::Run(Action::Posture));
        }
    }

    /// States how the page travelled, not whether to trust it, and what is different on this
    /// site: how much was blocked, and what the user allowed.
    fn transport(&mut self, ui: &mut Ui, url: Option<&url::Url>) {
        let Some(url) = url.filter(|_| self.has_site()) else {
            return;
        };
        let c = colors();
        let site = site_of(url).unwrap_or_default();
        let (sign, text, about, color) = match url.scheme() {
            "https" => (icon::LOCK, "", format!("Encrypted to {site}"), c.quiet),
            _ if crate::address::is_onion(url) => {
                (icon::LOCK, "", "Encrypted by Tor".to_owned(), c.quiet)
            }
            _ if downloads::may_connect(url, true) => {
                let text = "This computer";
                (icon::COMPUTER, text, text.to_owned(), c.quiet)
            }
            _ => {
                let text = "Not encrypted";
                (icon::UNLOCKED, text, text.to_owned(), c.warning)
            }
        };
        let blocked: usize = self
            .view()
            .map_or(0, |v| self.engine.blocked(v).values().sum());
        let allowed: Vec<_> = [
            (&self.settings.ads_allowed, "ads and trackers"),
            (&self.settings.cross_site_cookies, "cookies of other sites"),
            (&self.settings.near_allowed, "a way into your network"),
        ]
        .into_iter()
        .filter(|(sites, _)| sites.contains(&site))
        .map(|(_, what)| what)
        .collect();
        let mut clicked = false;
        let mut part = |ui: &mut Ui, sign: char, text: &str, color: Color32, about: &str| {
            let sign = theme::icon(sign, size::ICON_SMALL).color(color);
            let text = RichText::new(text).small().color(color);
            let part = faded(ui, true, Button::new((sign, text)), Look::bare());
            let name = format!("{about}. About this site");
            super::widgets::name_it(&part, egui::WidgetType::Button, true, &name);
            clicked |= part.on_hover_text(name).clicked();
        };
        part(ui, sign, text, color, &about);
        if !allowed.is_empty() {
            let about = format!("You allowed {} here", allowed.join(" and "));
            part(ui, icon::PERMISSIONS, "", c.warning, &about);
        }
        if blocked > 0 {
            let about = format!("{blocked} ads and trackers blocked on this page");
            part(ui, icon::BLOCKED, &blocked.to_string(), c.quiet, &about);
        }
        if clicked {
            self.actions.push(Do::Run(Action::SiteInfo));
        }
    }

    /// What can be done with the page in front: copy its address, or keep it.
    fn page_buttons(&mut self, ui: &mut Ui, url: &url::Url, narrow: bool) {
        let c = colors();
        if self.cell.keeps_data() {
            let (kept, reading) = self.engine.with_profile(|p| {
                let here = |b: &crate::bookmarks::Bookmark| b.url == url.as_str();
                (
                    p.bookmarks.iter().any(here),
                    p.kept.reading.iter().any(here),
                )
            });
            let star = if kept { icon::STARRED } else { icon::STAR };
            let name = if kept {
                "Remove from bookmarks"
            } else {
                "Add to bookmarks"
            };
            // The star fills with a short pulse of color, which says that it was kept.
            let way = motion::state(ui.ctx(), Id::new("star"), kept);
            let color = c.text.lerp_to_gamma(c.accent, way);
            let sign = theme::icon(star, size::ICON).color(color);
            let name = self.named(name, Action::Bookmark);
            if icon_button_in(ui, true, sign, &name, Look::bare()).clicked() {
                self.actions.push(Do::Run(Action::Bookmark));
            }
            if !narrow {
                let name = if reading {
                    "Remove from the reading list"
                } else {
                    "Read later"
                };
                let color = if reading { c.accent } else { c.text };
                let sign = theme::icon(icon::READ_LATER, size::ICON).color(color);
                let name = self.named(name, Action::ReadLater);
                if icon_button_in(ui, true, sign, &name, Look::bare()).clicked() {
                    self.actions.push(Do::Run(Action::ReadLater));
                }
            }
        }
        let time = ui.input(|i| i.time);
        let left = self.pages.copied.map_or(0.0, |at| at + COPIED - time);
        let (sign, color, name) = if left > 0.0 {
            let left = std::time::Duration::from_secs_f64(left);
            ui.ctx().request_repaint_after(left);
            (icon::CHECK, c.accent, "Copied".to_owned())
        } else {
            let name = self.named("Copy the address", Action::CopyAddress);
            (icon::COPY, c.text, name)
        };
        let sign = theme::icon(sign, size::ICON).color(color);
        if !narrow && icon_button_in(ui, true, sign, &name, Look::bare()).clicked() {
            self.actions.push(Do::Run(Action::CopyAddress));
        }
    }

    fn address_field(&mut self, ui: &mut Ui) {
        // Taken before the field sees them, because there they would move the cursor.
        if *self.editing && !self.suggestions.found.is_empty() {
            let count = self.suggestions.found.len();
            let step = |i: &mut egui::InputState| {
                let down = i.consume_key(egui::Modifiers::NONE, EguiKey::ArrowDown);
                let up = i.consume_key(egui::Modifiers::NONE, EguiKey::ArrowUp);
                (down, up)
            };
            // One place more than there are rows: what the user typed.
            let now = self.suggestions.picked.map_or(0, |p| p + 1);
            let next = match ui.input_mut(step) {
                (true, _) => (now + 1) % (count + 1),
                (_, true) => (now + count) % (count + 1),
                _ => now,
            };
            self.suggestions.picked = next.checked_sub(1);
        }
        let hint = hint(self.preset, &self.settings);
        let plain = *self.editing;
        let mut layout = |ui: &Ui, text: &dyn TextBuffer, _: f32| -> Arc<egui::Galley> {
            let job = painted(ui, text.as_str(), plain);
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let field = ui.add_sized(
            ui.available_size(),
            TextEdit::singleline(self.address)
                .frame(Frame::NONE)
                .vertical_align(Align::Center)
                .layouter(&mut layout)
                .hint_text(hint),
        );
        let field = called(field, "Address");
        let site = self.has_site();
        field.context_menu(|ui| {
            egui::containers::menu::menu_style(ui.style_mut());
            ui.set_width(200.0);
            for (can, text, does) in [
                (site, "Copy the address", Do::Run(Action::CopyAddress)),
                (true, "Paste", Do::Paste(false)),
                (true, "Paste and go", Do::Paste(true)),
            ] {
                if menu_row(ui, can, text, "") {
                    self.actions.push(does);
                    ui.close();
                }
            }
        });
        self.suggestions.below = field.rect;
        if field.changed() {
            let others = self.tabs.iter().enumerate();
            let others = others.filter(|(index, _)| *index != self.active);
            let open: Vec<_> = others
                .filter_map(|(_, tab)| Some((tab.address()?, tab.title().unwrap_or_default())))
                .collect();
            self.suggestions.look(
                self.address,
                &open,
                self.engine,
                self.settings.suggestions && self.cell.keeps_data(),
            );
        }
        if self.focus_address {
            field.request_focus();
            *self.page_has_keys = false;
        }
        if field.gained_focus() || self.focus_address {
            // Until now it may have shown the site only.
            if !*self.editing
                && let Some(tab) = self.tabs.get(self.active)
            {
                *self.address = whole_address(tab);
            }
            *self.editing = true;
            if let Some(mut state) = TextEdit::load_state(ui.ctx(), field.id) {
                let end = CCursor::new(self.address.chars().count());
                let all = CCursorRange::two(CCursor::new(0), end);
                state.cursor.set_char_range(Some(all));
                state.store(ui.ctx(), field.id);
            }
        }
        if field.lost_focus() {
            *self.editing = false;
            if ui.input(|i| i.key_pressed(EguiKey::Enter)) {
                let picked = self.suggestions.picked.take();
                let known = picked.and_then(|p| self.suggestions.found.get(p));
                self.actions.push(match known {
                    Some(known) => go_to(known),
                    None => Do::Go(self.address.clone()),
                });
                self.suggestions.found.clear();
            }
        }
        if *self.page_has_keys && field.has_focus() {
            field.surrender_focus();
        }
    }

    /// What Enter does with the words in the address field, and known pages for them.
    pub fn suggestions(&mut self, ui: &mut Ui) {
        let some = !self.suggestions.found.is_empty();
        let shown = motion::open(ui.ctx(), "suggestions shown", some);
        if !some {
            return;
        }
        let below = self.suggestions.below;
        let width = below
            .width()
            .max(320.0)
            .min(ui.ctx().content_rect().width() - 24.0);
        let mut chosen = None;
        let typed = self.address.trim().to_owned();
        let goes = crate::address::parse_address(&typed, None).is_some();
        let first = match engine_name(&self.settings) {
            _ if goes => format!("Go to {typed}"),
            Some(name) => format!("Search {name} for \"{typed}\""),
            None => format!("Search for \"{typed}\""),
        };
        Area::new(Id::new("suggestions"))
            .order(Order::Foreground)
            .fixed_pos(egui::pos2(below.left(), below.bottom() + 8.0 * shown))
            .constrain_to(ui.ctx().content_rect())
            .show(ui.ctx(), |ui| {
                ui.multiply_opacity(shown.max(0.05));
                Frame::menu(ui.style()).show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let space = vec2(width, 30.0);
                    let sign = if goes { icon::GLOBE } else { icon::SEARCH };
                    let none = self.suggestions.picked.is_none();
                    // Without a search engine, words lead nowhere.
                    if (goes || !self.settings.search.is_empty())
                        && row(ui, none, Some(sign), &first, "Enter", space).clicked()
                    {
                        chosen = Some(Do::Go(typed.clone()));
                    }
                    for (index, known) in self.suggestions.found.iter().enumerate() {
                        let on = self.suggestions.picked == Some(index);
                        let (sign, note) = if known.open {
                            (icon::WINDOWS, "Switch to this tab")
                        } else if known.bookmark {
                            (icon::STARRED, "")
                        } else {
                            (icon::HISTORY, "")
                        };
                        let title = if known.title.is_empty() {
                            &known.url
                        } else {
                            &known.title
                        };
                        let site = url::Url::parse(&known.url).ok();
                        let site = site.and_then(|u| site_of(&u)).unwrap_or_default();
                        let note = if note.is_empty() { site.as_str() } else { note };
                        let line = row(ui, on, Some(sign), title, note, space);
                        if line.on_hover_text(shorten(&known.url, 200)).clicked() {
                            chosen = Some(go_to(known));
                        }
                    }
                });
            });
        if let Some(does) = chosen {
            self.actions.push(does);
            self.suggestions.found.clear();
        } else if !*self.editing && !ui.input(|i| i.pointer.any_down()) {
            // The field lost the keyboard to something else than a row here.
            self.suggestions.found.clear();
        }
    }

    /// The page in front is a site, not one of Aegis's own pages.
    pub fn has_site(&self) -> bool {
        self.tabs
            .get(self.active)
            .is_some_and(|tab: &Tab| tab.page().is_none() && tab.address().is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_site_stands_out_in_an_address() {
        let ctx = egui::Context::default();
        let mut parts = Vec::new();
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            for (text, plain) in [
                ("https://a.example/b?c", false),
                ("https://a.example", false),
                ("https://a.example/b", true),
                ("aegis://settings", false),
                ("words", false),
            ] {
                let job = painted(ui, text, plain);
                assert_eq!(job.text, text);
                let clear = job
                    .sections
                    .iter()
                    .filter(|s| s.format.color == colors().text);
                parts.push(
                    clear
                        .map(|s| &job.text[s.byte_range.clone()])
                        .collect::<String>(),
                );
            }
        });
        let wanted = [
            "a.example",
            "a.example",
            "https://a.example/b",
            "settings",
            "words",
        ];
        assert_eq!(parts[..5], wanted);
    }
}
