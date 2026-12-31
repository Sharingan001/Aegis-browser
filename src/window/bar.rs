//! The toolbar above the page: going back and forth, the address in the middle, what tells about
//! the site, and the main menu. With the tabs beside the page, the buttons of the window are here.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::{
    Align, Area, Button, Color32, FontId, Frame, Id, Key as EguiKey, Layout, Margin, Order, Popup,
    PopupCloseBehavior, Response, RichText, TextBuffer, TextEdit, TextStyle, Ui, vec2,
};
use servo::WebView;

use super::view::View;
use super::widgets::{
    Chosen, Look, button, called, choice_row, chosen_color, empty, faded, icon_button,
    icon_button_in, icon_toggle, menu_row,
};
use super::{Do, Page, Tab, motion, shorten, whole_address};
use crate::address::site_of;
use crate::cell::Kind;
use crate::downloads::{self, State};
use crate::history::Suggestion;
use crate::palette::{Action, COMMANDS};
use crate::preset::Preset;
use crate::settings::{SEARCH, Settings};
use crate::theme::{self, colors, icon, size};

/// Where addresses and words are typed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum Field {
    /// The address bar.
    #[default]
    Bar,
    /// The middle of the start page.
    Start,
}

pub(super) const DOWNLOADS: &str = "downloads of this session";
/// How long the button says that the address was copied, in seconds.
const COPIED: f64 = 1.5;
/// How high a suggestion is, below the address and below the large field.
const ROW: f32 = 30.0;
const ROW_LARGE: f32 = 38.0;
/// The widest that the address field gets.
const ADDRESS: f32 = 520.0;
/// How far the suggestions of the large field reach below it now, for its shadow.
pub(super) const REACH: &str = "suggestions reach";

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

/// An address as it is shown while nobody types: without what the lock beside it says.
pub(super) fn shown(address: &str) -> &str {
    let bare = address.strip_prefix("https://").unwrap_or(address);
    // Without a path, the last stroke says nothing.
    match bare.strip_suffix('/') {
        Some(host) if !host.contains('/') => host,
        _ => bare,
    }
}

/// Where the name of the site is in an address. Without a scheme it begins at once.
fn host_in(address: &str) -> std::ops::Range<usize> {
    let start = address.find("://").map_or(0, |at| at + 3);
    let end = address[start..].find(['/', '?', '#']);
    start..end.map_or(address.len(), |at| start + at)
}

/// An address for a field with this much `room`. If the site does not fit, its beginning goes,
/// because its end says whose it is: `paypal.com.a.example` belongs to `a.example`.
fn fitted(address: &str, room: f32, width: impl Fn(&str) -> f32) -> String {
    let host = host_in(address);
    if width(&address[..host.end]) <= room {
        return address.to_owned();
    }
    let name = &address[host];
    let mut rest = name
        .char_indices()
        .map(|(at, _)| format!("\u{2026}{}", &name[at..]));
    // The last letters stay in any case.
    let all: Vec<String> = rest.by_ref().skip(1).collect();
    let fits = all.iter().find(|text| width(text) <= room);
    fits.or(all.last()).cloned().unwrap_or_default()
}

/// Writes an address with its site in clear letters and the rest in quiet ones, because the
/// site is what tells one page from another. `site` says that it is one, even without a scheme.
fn painted(font: &FontId, text: &str, plain: bool, site: bool) -> LayoutJob {
    let c = colors();
    let look = |color| TextFormat::simple(font.clone(), color);
    let mut job = LayoutJob::default();
    if plain || !(site || text.contains("://")) {
        job.append(text, 0.0, look(c.text));
        return job;
    }
    let host = host_in(text);
    job.append(&text[..host.start], 0.0, look(c.quiet));
    job.append(&text[host.clone()], 0.0, look(c.text));
    job.append(&text[host.end..], 0.0, look(c.quiet));
    job
}

impl View<'_> {
    /// `buttons` says that those of the window belong here, too.
    pub fn toolbar(&mut self, ui: &mut Ui, buttons: bool) {
        let area = ui.max_rect();
        self.moves_window(ui, area, "toolbar back");
        // Everything is as high as the address field, so that it has one middle.
        ui.spacing_mut().interact_size.y = 32.0;
        ui.spacing_mut().item_spacing.x = 2.0;
        let part = |ui: &mut Ui, name: &str, area: egui::Rect, layout: Layout| {
            let part = egui::UiBuilder::new().id_salt(name);
            ui.new_child(part.max_rect(area).layout(layout))
        };
        let mut inside = area.shrink2(vec2(8.0, 0.0));
        let left = &mut part(ui, "ways", inside, Layout::left_to_right(Align::Center));
        // The icons of the lists do the same as the button for them.
        let lists = !buttons && !self.rail_shown(left.ctx());
        self.ways(left, lists);
        inside.min.x = left.min_rect().max.x.max(inside.min.x) + 8.0;
        // The buttons of the window reach the edge of the card.
        inside.max.x = if buttons { area.max.x } else { inside.max.x };
        let right = &mut part(ui, "tools", inside, Layout::right_to_left(Align::Center));
        if buttons {
            self.window_buttons(right, self.corners().ne);
            right.spacing_mut().item_spacing.x = 2.0;
            right.add_space(6.0);
        }
        self.main_menu(right);
        // The list of all downloads is beside the page and in the menu.
        if !self.shown_downloads.is_empty() {
            self.download_button(right);
        }
        self.pages.places.shield = egui::Rect::NOTHING;
        if self.has_site() {
            self.star(right);
            self.shield(right);
        }
        if self.camera {
            self.camera_sign(right, area.width() < 560.0);
        }
        inside.max.x = right.min_rect().min.x.min(inside.max.x) - 8.0;
        // The start page has a larger field for the same.
        if self.on_start_page() {
            self.pages.start.focus |= self.focus_address;
            return;
        }
        let width = inside.width().min(ADDRESS);
        if width < 40.0 {
            return;
        }
        // In the middle of the page, as far as there is room.
        let middle = (inside.min.x + width / 2.0).max(area.center().x);
        let middle = middle.min(inside.max.x - width / 2.0);
        let place = egui::pos2(middle, area.center().y);
        let field = egui::Rect::from_center_size(place, vec2(width, 32.0));
        let c = colors();
        let typing = motion::state(ui.ctx(), Id::new("typing"), *self.editing);
        let over = ui.rect_contains_pointer(field);
        let over = motion::state(ui.ctx(), Id::new("over address"), over);
        let edge = Color32::TRANSPARENT.lerp_to_gamma(c.light, 0.8 * typing);
        ui.painter().rect(
            field,
            size::FIELD,
            c.surface.lerp_to_gamma(c.raised, over.max(typing)),
            theme::line(edge),
            egui::StrokeKind::Inside,
        );
        let inside = field.shrink2(vec2(4.0, 3.0));
        let ui = &mut part(ui, "address", inside, Layout::left_to_right(Align::Center));
        self.address(ui, field);
    }

    /// Back, forward and reload, and what else the user wants there.
    fn ways(&mut self, ui: &mut Ui, lists: bool) {
        if lists {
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
    }

    /// A line of light below the toolbar that grows from its middle while a page loads.
    pub fn progress(&self, ui: &Ui, bars: egui::Rect) {
        let painter = ui.ctx().layer_painter(ui.layer_id());
        let shown = motion::open(ui.ctx(), "loading", self.loading);
        if shown == 0.0 {
            return;
        }
        let (mut width, mut light) = (bars.width(), shown);
        if motion::is_on(ui.ctx()) {
            let way = (ui.input(|i| i.time) / 1.3).fract() as f32;
            width *= egui::emath::easing::cubic_out((way * 1.4).min(1.0));
            light *= 1.0 - egui::emath::easing::cubic_in(way);
            ui.ctx().request_repaint();
        }
        let middle = egui::pos2(bars.center().x, bars.max.y - 0.75);
        let line = egui::Rect::from_center_size(middle, vec2(width, 1.5));
        theme::lit_edge(&painter, line, light);
    }

    /// Whether this window has other rules or cookies than the ordinary one.
    pub fn is_marked(&self) -> bool {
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
                .show(ui, |ui| {
                    motion::cascade(ui, "menu", (), motion::RISE, |ui| self.main_menu_rows(ui));
                });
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
            (true, _) => "Downloads, one needs your decision".into(),
            (_, 0) => "Downloads".into(),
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
                motion::cascade(ui, DOWNLOADS, (), motion::RISE, |ui| self.downloads(ui));
            });
    }

    fn downloads(&mut self, ui: &mut Ui) {
        let records: Vec<_> = self.engine.with_profile(|p| {
            let shown = |r: &&downloads::Record| self.shown_downloads.contains(&r.id);
            p.downloads.iter().rev().filter(shown).cloned().collect()
        });
        if records.is_empty() {
            let text = "Files you download appear here.";
            empty(ui, icon::DOWNLOAD, "No downloads yet", text);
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

    fn address(&mut self, ui: &mut Ui, whole: egui::Rect) {
        let url = self.view().and_then(WebView::url);
        let narrow = whole.width() < 360.0;
        ui.spacing_mut().interact_size.y = 26.0;
        ui.spacing_mut().button_padding = vec2(8.0, 3.0);
        let own = self.tabs.get(self.active).and_then(Tab::page);
        // An ordinary window needs no mark, and the site needs the room.
        if self.is_marked() {
            self.preset_badge(ui, narrow);
        }
        if let Some(own) = own {
            let (place, _) = ui.allocate_exact_size(vec2(28.0, 26.0), egui::Sense::hover());
            let (middle, font) = (egui::Align2::CENTER_CENTER, theme::icons(13.0));
            let painter = ui.painter();
            painter.text(place.center(), middle, own.icon(), font, colors().quiet);
        }
        self.transport(ui, url.as_ref(), narrow);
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
            let button = faded(ui, true, button, Look::bare().inside());
            let name = format!("{mark}. See why");
            super::widgets::name_it(&button, egui::WidgetType::Button, true, &name);
            if button.on_hover_text(name).clicked() {
                self.actions.push(Do::Run(Action::Trust));
            }
        }
        ui.add_space(4.0);
        let before = ui.cursor().min.x - whole.min.x;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            self.says_copied(ui);
            let zoom = |view: &WebView| view.page_zoom() * view.pinch_zoom();
            let zoom = self.view().map_or(1.0, zoom) * 100.0;
            if (zoom - 100.0).abs() > 0.5 && self.has_site() {
                let text = RichText::new(format!("{zoom:.0}%")).small();
                let zoom = faded(ui, true, Button::new(text), Look::bare().inside());
                if zoom.on_hover_text("Reset zoom").clicked() {
                    self.actions.push(Do::Run(Action::ZoomReset));
                }
            }
            let font = TextStyle::Body.resolve(ui.style());
            if !*self.editing {
                let painter = ui.painter().clone();
                let width = |text: &str| {
                    let text = painter.layout_no_wrap(text.into(), font.clone(), Color32::WHITE);
                    text.size().x
                };
                let left = ui.available_rect_before_wrap();
                let room = left.width() - 12.0;
                if self.has_site() {
                    *self.address = fitted(self.address, room, width);
                }
                // In the middle of the whole field, not only of what is left of it.
                let spare = room - width(self.address);
                let after = whole.max.x - left.max.x;
                ui.add_space((before - after).min(spare).max(0.0));
            }
            self.type_in(ui, Field::Bar, font);
            if self.suggestions.field == Field::Bar {
                self.suggestions.below = whole;
            }
        });
    }

    /// Says for a moment that the address was copied.
    fn says_copied(&self, ui: &mut Ui) {
        let time = ui.input(|i| i.time);
        let left = self.pages.copied.map_or(0.0, |at| at + COPIED - time);
        if left <= 0.0 {
            return;
        }
        let again = std::time::Duration::from_secs_f64(left);
        ui.ctx().request_repaint_after(again);
        ui.add_space(6.0);
        ui.label(RichText::new("Copied").small().color(colors().accent));
        ui.add_space(4.0);
        ui.label(theme::icon(icon::CHECK, size::ICON_SMALL).color(colors().accent));
    }

    /// Which window this is. Only a page in the ordinary one has no color here.
    fn preset_badge(&mut self, ui: &mut Ui, narrow: bool) {
        let text = match self.cell.name() {
            Some(name) if narrow => shorten(name, 8),
            Some(name) => format!("{name}: {}", self.preset.label),
            None => self.preset.label.into(),
        };
        // Room for the light, which is drawn there.
        let text = RichText::new(format!("    {text}")).font(theme::strong(12.5));
        let text = text.color(colors().light);
        let badge = faded(ui, true, Button::new(text), Look::bare().inside());
        let light = badge.rect.left_center() + vec2(11.5, 0.0);
        theme::lamp(ui.painter(), light, colors().light);
        let name = format!("{}: what it protects", self.preset.label);
        super::widgets::name_it(&badge, egui::WidgetType::Button, true, &name);
        let badge = badge.on_hover_text(name);
        if badge.clicked() {
            self.actions.push(Do::Run(Action::Posture));
        }
    }

    /// States how the page travelled, not whether to trust it, and what the user allowed here.
    fn transport(&mut self, ui: &mut Ui, url: Option<&url::Url>, narrow: bool) {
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
                // The site needs the room more. What is not encrypted is always said.
                let text = "This computer";
                let short = if narrow { "" } else { text };
                (icon::COMPUTER, short, text.to_owned(), c.quiet)
            }
            _ => {
                let text = "Not encrypted";
                (icon::UNLOCKED, text, text.to_owned(), c.warning)
            }
        };
        let allowed: Vec<_> = [
            (&self.settings.ads_allowed, "ads and trackers"),
            (&self.settings.cross_site_cookies, "cookies of other sites"),
            (&self.settings.near_allowed, "a way into your network"),
            (&self.settings.camera_allowed, "the camera"),
        ]
        .into_iter()
        .filter(|(sites, _)| sites.contains(&site))
        .map(|(_, what)| what)
        .collect();
        let mut clicked = false;
        let mut part = |ui: &mut Ui, sign: char, text: &str, color: Color32, about: &str| {
            let sign = theme::icon(sign, size::ICON_SMALL).color(color);
            let text = RichText::new(text).small().color(color);
            let part = faded(ui, true, Button::new((sign, text)), Look::bare().inside());
            let name = format!("{about}. About this site");
            super::widgets::name_it(&part, egui::WidgetType::Button, true, &name);
            clicked |= part.on_hover_text(name).clicked();
        };
        part(ui, sign, text, color, &about);
        if !allowed.is_empty() {
            let about = format!("You allowed {} here", allowed.join(" and "));
            part(ui, icon::PERMISSIONS, "", c.warning, &about);
        }
        if clicked {
            self.actions.push(Do::Run(Action::SiteInfo));
        }
    }

    /// Says that the page sees something, and ends it. No page can draw here or hide it.
    fn camera_sign(&mut self, ui: &mut Ui, narrow: bool) {
        let color = colors().light;
        let sign = theme::icon(icon::CAMERA, size::ICON).color(color);
        let button = if narrow {
            Button::new(sign)
        } else {
            let text = RichText::new("Camera is on").font(theme::strong(12.5));
            Button::new((sign, text.color(color)))
        };
        let mut look = Look::bare();
        look.rest = chosen_color();
        ui.spacing_mut().button_padding = vec2(10.0, 4.0);
        let button = faded(ui, true, button.min_size(vec2(32.0, 30.0)), look);
        let name = "The camera is on. Turn it off";
        super::widgets::name_it(&button, egui::WidgetType::Button, true, name);
        if button.on_hover_text(name).clicked() {
            self.actions.push(Do::StopCamera);
        }
    }

    /// How much was blocked on this page, and the way to what else is known about the site.
    fn shield(&mut self, ui: &mut Ui) {
        let view = self.view();
        let blocked: usize = view.map_or(0, |v| self.engine.blocked(v).values().sum());
        let about = match blocked {
            0 => "No ads or trackers blocked on this page".to_owned(),
            n => format!("{n} ads and trackers blocked on this page"),
        };
        let on = matches!(*self.panel, Some(super::Panel::Site { .. }));
        let color = if on { colors().light } else { colors().quiet };
        let sign = theme::icon(icon::SHIELD, size::ICON).color(color);
        let button = if blocked > 0 {
            let count = RichText::new(blocked.to_string()).size(12.5).color(color);
            Button::new((sign, count))
        } else {
            Button::new(sign)
        };
        let mut look = Look::bare();
        if on {
            look.rest = chosen_color();
        }
        ui.spacing_mut().button_padding = vec2(8.0, 4.0);
        let button = faded(ui, true, button.min_size(vec2(32.0, 30.0)), look);
        let name = format!("{about}. About this site");
        super::widgets::name_it(&button, egui::WidgetType::Button, true, &name);
        self.pages.places.shield = button.rect;
        if button.clicked() {
            self.actions.push(if on {
                Do::Dismiss
            } else {
                Do::Run(Action::SiteInfo)
            });
        }
        button.on_hover_text(name);
    }

    /// Keeps the page in front.
    fn star(&mut self, ui: &mut Ui) {
        let here = self.tabs.get(self.active).and_then(Tab::address);
        let Some(here) = here.filter(|_| self.cell.keeps_data()) else {
            return;
        };
        let known = |b: &crate::bookmarks::Bookmark| b.url == here;
        let kept = self.engine.with_profile(|p| p.bookmarks.iter().any(known));
        let (star, name) = if kept {
            (icon::STARRED, "Remove from bookmarks")
        } else {
            (icon::STAR, "Add to bookmarks")
        };
        // The star fills with a short pulse of color, which says that it was kept.
        let way = motion::state(ui.ctx(), Id::new("star"), kept);
        let color = colors().text.lerp_to_gamma(colors().light, way);
        let sign = theme::icon(star, size::ICON).color(color);
        let name = self.named(name, Action::Bookmark);
        if icon_button_in(ui, true, sign, &name, Look::bare()).clicked() {
            self.actions.push(Do::Run(Action::Bookmark));
        }
    }

    /// A field for an address or for words, with known pages, the arrow keys, Enter and a menu.
    /// Both fields are this one, so that they do the same.
    pub fn type_in(&mut self, ui: &mut Ui, place: Field, font: FontId) -> Response {
        let site = self.has_site();
        let hint = hint(self.preset, &self.settings);
        let (text, editing, focus) = match place {
            Field::Bar => (&mut *self.address, &mut *self.editing, self.focus_address),
            Field::Start => {
                let start = &mut self.pages.start;
                let focus = std::mem::take(&mut start.focus);
                (&mut start.text, &mut start.editing, focus)
            }
        };
        // Taken before the field sees them, because there they would move the cursor.
        let here = self.suggestions.field == place;
        if *editing && here && !self.suggestions.found.is_empty() {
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
        let plain = *editing;
        // Read in the middle, and typed from the left.
        let across = if place == Field::Bar && !plain {
            Align::Center
        } else {
            Align::Min
        };
        let mut layout = |ui: &Ui, text: &dyn TextBuffer, _: f32| -> Arc<egui::Galley> {
            let job = painted(&font, text.as_str(), plain, site && place == Field::Bar);
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let field = ui.add_sized(
            ui.available_size(),
            TextEdit::singleline(text)
                // Buttons beside it come and go, and it must stay the same field for the keyboard.
                .id(Id::new(("typing", place)))
                .font(font.clone())
                .frame(Frame::NONE)
                .vertical_align(Align::Center)
                .horizontal_align(across)
                .layouter(&mut layout)
                .hint_text(RichText::new(hint).font(font.clone())),
        );
        let field = called(
            field,
            match place {
                Field::Bar => "Address",
                Field::Start => "Search or address",
            },
        );
        field.context_menu(|ui| {
            egui::containers::menu::menu_style(ui.style_mut());
            ui.set_width(200.0);
            for (can, text, does) in [
                (site, "Copy the address", Do::Run(Action::CopyAddress)),
                (true, "Paste", Do::Paste(place, false)),
                (true, "Paste and go", Do::Paste(place, true)),
            ] {
                // Nothing there has an address to copy.
                if place == Field::Start && !can {
                    continue;
                }
                if menu_row(ui, can, text, "") {
                    self.actions.push(does);
                    ui.close();
                }
            }
        });
        if field.changed() {
            self.suggestions.field = place;
            let others = self.tabs.iter().enumerate();
            let others = others.filter(|(index, _)| *index != self.active);
            let open: Vec<_> = others
                .filter_map(|(_, tab)| Some((tab.address()?, tab.title().unwrap_or_default())))
                .collect();
            self.suggestions.look(
                text,
                &open,
                self.engine,
                self.settings.suggestions && self.cell.keeps_data(),
            );
        }
        if focus {
            field.request_focus();
            *self.page_has_keys = false;
        }
        if field.gained_focus() || focus {
            // Until now it may have shown the site only.
            if place == Field::Bar
                && !*editing
                && let Some(tab) = self.tabs.get(self.active)
            {
                *text = whole_address(tab);
            }
            *editing = true;
            if let Some(mut state) = TextEdit::load_state(ui.ctx(), field.id) {
                let end = CCursor::new(text.chars().count());
                let all = CCursorRange::two(CCursor::new(0), end);
                state.cursor.set_char_range(Some(all));
                state.store(ui.ctx(), field.id);
            }
        }
        if field.lost_focus() {
            *editing = false;
            if ui.input(|i| i.key_pressed(EguiKey::Enter)) {
                let picked = self.suggestions.picked.take().filter(|_| here);
                let known = picked.and_then(|p| self.suggestions.found.get(p));
                match known {
                    Some(known) => self.actions.push(go_to(known)),
                    // On the start page, Enter in an empty field is no question.
                    None if place == Field::Start && text.trim().is_empty() => {}
                    None => self.actions.push(Do::Go(text.clone())),
                }
                self.suggestions.found.clear();
            }
        }
        if *self.page_has_keys && field.has_focus() {
            field.surrender_focus();
        }
        field
    }

    pub fn on_start_page(&self) -> bool {
        let tab = self.tabs.get(self.active);
        tab.is_some_and(|tab| tab.page() == Some(Page::Start))
    }

    /// What Enter does with the words in a field, and known pages for them.
    pub fn suggestions(&mut self, ui: &mut Ui) {
        let content = ui.ctx().content_rect();
        let (typed, editing) = match self.suggestions.field {
            Field::Bar => (&*self.address, *self.editing),
            Field::Start => {
                let start = &self.pages.start;
                (&start.text, start.editing && self.on_start_page())
            }
        };
        let typed = typed.trim().to_owned();
        let large = self.suggestions.field == Field::Start;
        let row = if large { ROW_LARGE } else { ROW };
        // As many as there is room for below the field. The first row says what Enter does.
        let rows = (content.bottom() - self.suggestions.below.bottom() - 30.0) / (row + 1.0);
        self.suggestions.found.truncate((rows as usize).max(2) - 1);
        let some = !self.suggestions.found.is_empty();
        let shown = motion::open(ui.ctx(), "suggestions shown", some);
        let reach = Id::new(REACH);
        if !some {
            ui.data_mut(|d| d.insert_temp(reach, 0.0_f32));
            return;
        }
        let below = self.suggestions.below;
        let width = below.width().max(320.0).min(content.width() - 24.0);
        let mut chosen = None;
        let goes = crate::address::parse_address(&typed, None).is_some();
        let first = match engine_name(&self.settings) {
            _ if goes => format!("Go to {typed}"),
            Some(name) => format!("Search {name} for \"{typed}\""),
            None => format!("Search for \"{typed}\""),
        };
        let c = colors();
        let id = Id::new("suggestions");
        // Those of the large field are a part of it, which opens downwards.
        ui.data_mut(|d| d.insert_temp(super::glass::grows_out(id), large));
        let (frame, gap) = if large {
            let corner = size::ROUND_LARGE as u8;
            let frame = Frame::NONE
                .fill(c.surface)
                .stroke(theme::line(c.edge))
                .corner_radius(egui::CornerRadius {
                    sw: corner,
                    se: corner,
                    ..egui::CornerRadius::ZERO
                })
                .inner_margin(Margin::symmetric(7, 7));
            (frame, -1.0)
        } else {
            (Frame::menu(ui.style()), 6.0 * shown)
        };
        let around = frame.total_margin().sum().x;
        let high = id.with("high");
        let area = Area::new(id)
            .order(Order::Foreground)
            .fixed_pos(egui::pos2(below.left(), below.bottom() + gap))
            .constrain_to(content)
            .show(ui.ctx(), |ui| {
                ui.multiply_opacity(shown.max(0.05));
                let whole = ui.data(|d| d.get_temp::<f32>(high)).unwrap_or(0.0);
                if large && shown < 1.0 {
                    let mut seen = ui.max_rect();
                    seen.max.y = seen.min.y + whole * shown;
                    ui.shrink_clip_rect(seen.expand2(vec2(2.0, 0.0)));
                }
                frame.show(ui, |ui| {
                    ui.set_width(width - around);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let space = vec2(width - around, row);
                    let mut now = Chosen::new(ui, Id::new("picked suggestion"));
                    let sign = if goes { icon::GLOBE } else { icon::SEARCH };
                    let none = self.suggestions.picked.is_none();
                    // Without a search engine, words lead nowhere.
                    if goes || !self.settings.search.is_empty() {
                        let line = choice_row(ui, none, sign, &first, "Enter", space);
                        now.see(none, line.rect);
                        if line.clicked() {
                            chosen = Some(Do::Go(typed.clone()));
                        }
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
                        let line = choice_row(ui, on, sign, title, note, space);
                        now.see(on, line.rect);
                        if line.on_hover_text(shorten(&known.url, 200)).clicked() {
                            chosen = Some(go_to(known));
                        }
                    }
                    now.draw(ui, chosen_color());
                });
            });
        let whole = area.response.rect.height();
        ui.data_mut(|d| {
            d.insert_temp(high, whole);
            d.insert_temp(reach, if large { whole * shown } else { 0.0 });
        });
        if let Some(does) = chosen {
            self.actions.push(does);
            self.suggestions.found.clear();
        } else if !editing && !ui.input(|i| i.pointer.any_down()) {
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
            for (text, plain, site) in [
                ("http://a.example/b?c", false, true),
                ("https://a.example", false, true),
                (shown("https://a.example/b?c"), false, true),
                (shown("https://a.example/"), false, true),
                ("https://a.example/b", true, true),
                ("Settings", false, false),
            ] {
                let font = TextStyle::Body.resolve(ui.style());
                let job = painted(&font, text, plain, site);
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
            "a.example",
            "a.example",
            "https://a.example/b",
            "Settings",
        ];
        assert_eq!(parts[..6], wanted);
        // One letter is as wide as another here.
        let width = |text: &str| text.chars().count() as f32;
        for (address, room, seen) in [
            ("a.example/path", 40.0, "a.example/path"),
            ("a.example/a/long/path", 12.0, "a.example/a/long/path"),
            ("paypal.com.login.a.example/x", 12.0, "\u{2026}n.a.example"),
            ("http://paypal.com.b.example/", 10.0, "\u{2026}b.example"),
            ("a.example", 0.0, "\u{2026}e"),
        ] {
            assert_eq!(fitted(address, room, width), seen, "{address}");
        }
        // What is not encrypted never looks as if it were.
        assert_eq!(shown("http://a.example/"), "http://a.example/");
    }
}
