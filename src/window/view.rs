//! Puts the window's own parts together: bars, sidebar, panels, and what floats above the
//! page. It changes nothing itself; what the user does becomes a [`Do`].

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use egui::{
    Align, Align2, Area, Button, Color32, Frame, Id, Key as EguiKey, Layout, Margin, Order,
    RichText, StrokeKind, TextEdit, Ui, vec2,
};
use servo::{ContextMenuAction, ContextMenuItem, WebView};

use super::pages::Pages;
use super::widgets::{Look, button, bytes, faded, icon_button, menu_row, primary};
use super::{Do, Find, Menu, Panel, Suggestions, Tab, motion, shorten};
use crate::address::site_of;
use crate::cell::{Cell, Kind};
use crate::downloads::{self, Record, State};
use crate::engine::Engine;
use crate::palette::{Action, COMMANDS, Scope};
use crate::preset::Preset;
use crate::profile::LastTab;
use crate::settings::Settings;
use crate::shortcuts::keys_for;
use crate::theme::{self, colors, icon, size};

/// Everything the interface shows, borrowed for one frame.
pub(super) struct View<'a> {
    pub preset: &'static Preset,
    pub cell: Cell,
    pub engine: &'a Engine,
    pub settings: Settings,
    /// What the running engine was started with.
    pub applied: &'a Settings,
    pub has_signs: bool,
    pub raised: bool,
    /// The page in front sees through the camera now.
    pub camera: bool,
    pub loading: bool,
    /// The page in front has ended because of a mistake in the engine.
    pub crashed: bool,
    pub tabs: &'a [Tab],
    pub active: usize,
    pub maximized: bool,
    /// A page or the user has the whole screen, so the bars are away.
    pub full: bool,
    /// The developer tools are open.
    pub dock: bool,
    pub address: &'a mut String,
    pub editing: &'a mut bool,
    pub focus_address: bool,
    pub page_has_keys: &'a mut bool,
    pub panel: &'a mut Option<Panel>,
    pub pages: &'a mut Pages,
    pub find: &'a mut Option<Find>,
    pub menu: &'a Option<Menu>,
    pub tooltip: Option<&'a str>,
    pub suggestions: &'a mut Suggestions,
    /// What Aegis has to say, and the name of what can be done about it.
    pub notice: Option<(&'a str, Option<&'static str>)>,
    /// Notices of this session with their times, the newest first.
    pub notices: &'a VecDeque<(u64, String)>,
    /// Downloads that the user has not put away.
    pub shown_downloads: &'a [usize],
    /// Where files go unless the user chose another folder.
    pub downloads_dir: &'a Path,
    /// Closed tabs of this session, the newest last.
    pub closed: &'a [LastTab],
    /// Small pictures of the last sites, by their names. They are only in memory.
    pub shots: &'a [(String, egui::TextureId)],
    pub actions: &'a mut Vec<Do>,
}

/// Dark enough for white text, and unlike the colors of the presets.
pub(super) const CELL_COLORS: [(&str, Color32); 6] = [
    ("Blue", Color32::from_rgb(0x2f, 0x55, 0xa8)),
    ("Pink", Color32::from_rgb(0xa3, 0x3a, 0x66)),
    ("Olive", Color32::from_rgb(0x5a, 0x6b, 0x2a)),
    ("Red", Color32::from_rgb(0xa3, 0x35, 0x35)),
    ("Black", Color32::from_rgb(0x3a, 0x42, 0x4d)),
    ("Brown", Color32::from_rgb(0x7a, 0x52, 0x2a)),
];

/// The color of a window with other rules or cookies than the ordinary one.
pub(crate) fn own_color(cell: &Cell, settings: &Settings) -> Option<Color32> {
    let (red, green, blue) = match (&cell.kind, cell.preset.name) {
        (Kind::Named(_), _) => {
            return Some(CELL_COLORS[settings.cell_color % CELL_COLORS.len()].1);
        }
        (Kind::Disposable(_), _) => (0xa8, 0x4b, 0x1f),
        (_, "standard") => return None,
        (_, "banking") => (0x2b, 0x73, 0x4e),
        (_, "guarded") => (0x2f, 0x68, 0x8f),
        (_, "research_tor") => (0x76, 0x4d, 0x8c),
        _ => (0x5b, 0x5e, 0x64),
    };
    Some(Color32::from_rgb(red, green, blue))
}

/// Narrower windows have their tabs above the page, because the address needs the room.
pub(super) const ROOM: f32 = 760.0;

/// Where the parts of the window are, for what is drawn above them.
#[derive(Clone, Copy)]
pub(super) struct Places {
    /// The toolbar and the page.
    pub card: egui::Rect,
    /// What the card leaves for the page.
    page: egui::Rect,
    /// How wide the page of a site is now. It is wider than what is seen while the column moves.
    wide: f32,
    /// How wide it will be when nothing moves any more.
    next: f32,
    /// The button that tells about the site.
    pub shield: egui::Rect,
    /// The tab in front, if it lies above the page.
    pub front: egui::Rect,
}

impl Default for Places {
    fn default() -> Self {
        let nothing = egui::Rect::NOTHING;
        Self {
            card: nothing,
            page: nothing,
            wide: 0.0,
            next: 0.0,
            shield: nothing,
            front: nothing,
        }
    }
}

/// The same place in whole pixels, so that text and edges stay sharp.
fn sharp(area: egui::Rect, scale: f32) -> egui::Rect {
    let whole = |at: egui::Pos2| (at * scale).round() / scale;
    egui::Rect::from_min_max(whole(area.min), whole(area.max.max(area.min)))
}

/// The place of the card in `room`. `left` and `top` are its distance from what stands there.
fn card(mut room: egui::Rect, left: f32, top: f32, maximized: bool, scale: f32) -> egui::Rect {
    room.min.x += left;
    if !maximized {
        room.min.y += top;
        room.max -= vec2(size::FRAME, size::FRAME);
    }
    sharp(room, scale)
}

impl View<'_> {
    /// Whether the tabs lie above the page, not beside it.
    pub fn tabs_above(&self, ctx: &egui::Context) -> bool {
        self.settings.tabs_above || ctx.content_rect().width() < ROOM
    }

    /// Whether the icons of the lists stand beside the page, with the tabs above it.
    pub fn rail_shown(&self, ctx: &egui::Context) -> bool {
        self.settings.side_rail && self.tabs_above(ctx) && ctx.content_rect().width() >= ROOM
    }

    pub fn scope(&self) -> Scope {
        Scope {
            preset: self.preset,
            keeps_data: self.cell.keeps_data(),
            developer: self.settings.developer,
        }
    }

    pub fn keys(&self, action: Action) -> &str {
        keys_for(action, &self.settings.shortcuts)
    }

    /// `Reload (Ctrl+R)`
    pub fn named(&self, name: &str, action: Action) -> String {
        match self.keys(action) {
            "" => name.into(),
            keys => format!("{name} ({keys})"),
        }
    }

    pub fn view(&self) -> Option<&WebView> {
        self.tabs.get(self.active).map(|t| &t.view)
    }

    pub fn download_folder(&self) -> PathBuf {
        let chosen = self.settings.downloads_dir.as_deref();
        chosen.unwrap_or(self.downloads_dir).to_owned()
    }

    /// Draws everything around the page. Returns where the column of tabs or the list of the
    /// sidebar goes, which [`Self::sidebar`] draws above the page.
    pub fn show(&mut self, ui: &mut Ui) -> egui::Rect {
        let above = self.tabs_above(ui.ctx());
        let scale = ui.pixels_per_point();
        let mut side = egui::Rect::NOTHING;
        let mut place = ui.available_rect_before_wrap();
        let (mut wide, mut next) = (place.width(), place.width());
        self.pages.places.front = egui::Rect::NOTHING;
        if !self.full {
            ui.painter().rect_filled(place, 0.0, colors().base);
            if above {
                egui::Panel::top("tabs")
                    .frame(Frame::NONE)
                    .show_separator_line(false)
                    .exact_size(size::TITLE_BAR)
                    .show_inside(ui, |ui| self.tabs(ui));
            }
            side = self.sidebar_room(ui);
            let room = ui.available_rect_before_wrap();
            // What stands beside it keeps its own distance.
            let alone = room.min.x < ui.ctx().content_rect().min.x + 1.0;
            let left = if alone { size::FRAME } else { 0.0 };
            let top = if above { 0.0 } else { size::FRAME };
            let card = |room| card(room, left, top, self.maximized, scale);
            place = card(room);
            let mut most = room;
            most.min.x -= self.pages.side.room;
            wide = card(most).width();
            most.min.x += self.pages.side.goal;
            next = card(most).width();
            if self.is_marked() {
                theme::halo(ui.painter(), place);
            }
            let round = self.corners();
            ui.painter().rect_filled(place, round, colors().page);
            let front = self.pages.places.front;
            // On a light window it would look like a shadow, so there the line alone tells it.
            if front.is_positive() && ui.visuals().dark_mode {
                let below = egui::pos2(front.center().x, place.top());
                let around = egui::Rect::from_center_size(below, vec2(front.width() * 1.25, 52.0));
                theme::glow(ui.painter(), around, colors().light, 0.2);
            }
        }
        let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt("card").max_rect(place));
        ui.set_clip_rect(place);
        if !self.full {
            let bar = egui::Panel::top("toolbar")
                .frame(Frame::NONE)
                .show_separator_line(false)
                .exact_size(size::TOOLBAR)
                .show_inside(ui, |ui| self.toolbar(ui, !above));
            let mut bars = bar.response.rect;
            if self.settings.bookmarks_bar && self.cell.keeps_data() {
                let below = egui::Panel::top("bookmarks")
                    .frame(Frame::NONE.inner_margin(Margin {
                        left: 10,
                        right: 10,
                        top: 0,
                        bottom: 8,
                    }))
                    .show_separator_line(false)
                    .show_inside(ui, |ui| self.bookmarks_bar(ui));
                bars = bars.union(below.response.rect);
            }
            self.progress(ui, bars);
        }
        if self.dock {
            egui::Panel::bottom("developer tools")
                .frame(Frame::NONE.inner_margin(Margin::symmetric(12, 8)))
                .resizable(true)
                .default_size(300.0)
                .size_range(140.0..=(ui.available_height() * 0.8).max(150.0))
                .show_inside(ui, |ui| self.dock(ui));
        }
        self.pages.places.card = place;
        self.pages.places.page = sharp(ui.available_rect_before_wrap(), scale);
        (self.pages.places.wide, self.pages.places.next) = (wide, next);
        side
    }

    /// The corners of the card. Those at the edge of the screen are square, so that the scroll
    /// bar and the button that closes the window are found without looking.
    pub fn corners(&self) -> egui::CornerRadius {
        let round = size::CARD as u8;
        if self.maximized {
            egui::CornerRadius {
                nw: round,
                sw: round,
                ..egui::CornerRadius::ZERO
            }
        } else {
            egui::CornerRadius::same(round)
        }
    }

    /// Where the page lies: in the card, below the toolbar. Returns the part that is seen, and
    /// all of a site, which can reach out of the window while what stands beside it moves. Last
    /// comes how wide the site is laid out.
    pub fn page_room(&self) -> (egui::Rect, egui::Rect, f32) {
        let places = &self.pages.places;
        let mut whole = places.page;
        if self.full {
            return (places.page, whole, whole.width());
        }
        if self.pages.side.shown != 1.0 {
            whole.max.x = whole.min.x + places.wide;
        }
        (places.page, whole, places.next)
    }

    /// Takes away what reaches out of the card on the right while the column moves.
    pub fn trim(&self, ui: &Ui, seen: egui::Rect, whole: egui::Rect) {
        let window = ui.ctx().content_rect();
        if whole.max.x > seen.max.x && seen.max.x < window.max.x {
            let mut rest = whole;
            (rest.min.x, rest.max.x) = (seen.max.x, window.max.x);
            ui.painter().rect_filled(rest, 0.0, colors().base);
        }
    }

    /// The round corners and the edge of the card. In a window with other rules or cookies than
    /// the ordinary one, its light goes around the whole page.
    pub fn page_edge(&self, ui: &Ui, page: egui::Rect) {
        if self.full {
            return;
        }
        let c = colors();
        if !self.on_start_page() {
            // No page can draw above this line.
            ui.painter()
                .hline(page.x_range(), page.top() - 0.5, theme::line(c.edge));
        }
        let edge = if self.is_marked() {
            egui::Stroke::new(1.5_f32, c.page.lerp_to_gamma(c.light, 0.75))
        } else {
            theme::line(c.edge)
        };
        let Places { card, front, .. } = self.pages.places;
        theme::card(ui.painter(), card, self.corners(), edge);
        // The tab in front lights the edge of what belongs to it.
        if front.is_positive() {
            let line = egui::Rangef::new(card.top(), card.top() + 1.5);
            let line = egui::Rect::from_x_y_ranges(front.x_range(), line);
            theme::lit_edge(ui.painter(), line, 1.0);
        }
    }

    /// What floats above the page: menus, suggestions, the find box and addresses of links.
    pub fn show_above(&mut self, ui: &mut Ui, page: egui::Rect, is_site: bool) {
        if is_site && self.crashed {
            self.crashed_page(ui, page);
        }
        if matches!(self.panel, Some(Panel::Select { .. })) {
            self.select_list(ui, page);
        } else {
            self.panel_window(ui, page);
        }
        self.suggestions(ui);
        self.find_box(ui, page);
        self.page_menu(ui, page);
        self.toast(ui, page);
        if !is_site || self.menu.is_some() {
            return;
        }
        self.mark_element(ui, page);
        let ctx = ui.ctx().clone();
        let status = self.view().and_then(WebView::status_text);
        if let Some(status) = status.filter(|s| !s.trim().is_empty()) {
            let at = page.left_bottom() + vec2(6.0, -6.0);
            Area::new(Id::new("status"))
                .order(Order::Tooltip)
                .interactable(false)
                .pivot(Align2::LEFT_BOTTOM)
                .fixed_pos(at)
                .show(&ctx, |ui| {
                    Frame::popup(ui.style())
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.set_max_width((page.width() * 0.7).max(200.0));
                            // The page decides what stands here, so the site comes in full.
                            ui.add(egui::Label::new(
                                RichText::new(shorten(&status, 300)).small(),
                            ));
                        });
                });
        }
        if let (Some(text), Some(at)) = (self.tooltip, ctx.pointer_latest_pos()) {
            Area::new(Id::new("page tooltip"))
                .order(Order::Tooltip)
                .interactable(false)
                .fixed_pos(at + vec2(12.0, 18.0))
                .constrain_to(page)
                .show(&ctx, |ui| {
                    Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_max_width(360.0);
                        ui.label(RichText::new(shorten(text, 400)).small());
                    });
                });
        }
    }

    /// What stands in the place of a page that has ended.
    fn crashed_page(&mut self, ui: &Ui, page: egui::Rect) {
        Area::new(Id::new("crashed"))
            .order(Order::Middle)
            .fixed_pos(page.min)
            .show(ui.ctx(), |ui| {
                let mut round = self.corners();
                (round.nw, round.ne) = (0, 0);
                if self.full {
                    round = egui::CornerRadius::ZERO;
                }
                ui.painter().rect_filled(page, round, colors().page);
                ui.set_min_size(page.size());
                ui.set_max_size(page.size());
                let text =
                    "Aegis and your other tabs are not affected. What you typed here is lost.";
                super::widgets::empty(ui, icon::WARNING, "This page stopped working", text);
                ui.add_space(12.0);
                ui.vertical_centered(|ui| {
                    if primary(ui, "Reload").clicked() {
                        self.actions.push(Do::Run(Action::Reload));
                    }
                });
            });
    }

    /// Aegis's questions and lists. The window hangs from the toolbar and lies partly on it,
    /// where no page can draw. What is below waits, dimmed, and is not laid out anew. Tabs and
    /// toolbar stay in reach, so that no page can lock them with its questions.
    fn panel_window(&mut self, ui: &mut Ui, page: egui::Rect) {
        let shown = motion::open(ui.ctx(), "panel shown", self.panel.is_some());
        let window = ui.ctx().content_rect();
        let card = self.pages.places.card;
        let below = egui::Rect::from_min_max(egui::pos2(card.left(), page.top()), card.max);
        // What tells about the site hangs from its button, and the page stays as it is.
        let aside = matches!(*self.panel, Some(Panel::Site { .. }));
        if self.panel.is_some() {
            self.pages.aside = aside;
        }
        let dark = if self.pages.aside { 0.0 } else { 130.0 };
        let shade = Color32::from_black_alpha((dark * shown) as u8);
        let mut round = self.corners();
        (round.nw, round.ne) = (0, 0);
        let Some(panel) = &*self.panel else {
            // It is gone and holds nobody up. Only the light comes back slowly.
            if shown > 0.0 {
                let above = egui::LayerId::new(Order::Middle, Id::new("light comes back"));
                let painter = ui.ctx().layer_painter(above);
                painter.rect_filled(below, round, shade);
            }
            return;
        };
        let what = std::mem::discriminant(panel);
        let leaves = !panel.is_question() && !matches!(panel, Panel::Edit { .. });
        let dim = Area::new(Id::new("panel dims"))
            .order(Order::Middle)
            .fixed_pos(below.min)
            .show(ui.ctx(), |ui| {
                let (area, dim) = ui.allocate_exact_size(below.size(), egui::Sense::CLICK);
                ui.painter().rect_filled(area, round, shade);
                dim
            });
        if dim.inner.clicked() && leaves {
            self.actions.push(Do::Dismiss);
        }
        // Its buttons must stay in reach in a small window.
        let highest = below.height() * 0.85 - 28.0;
        let button = self.pages.places.shield;
        let right = if button.is_positive() {
            (button.right() + 90.0).min(card.right() - 8.0)
        } else {
            card.right() - 8.0
        };
        let (pivot, at, most) = if aside {
            let top = below.top() + 2.0 - 8.0 * (1.0 - shown);
            (Align2::RIGHT_TOP, egui::pos2(right, top), 376.0)
        } else {
            let top = below.top() - 8.0 * shown;
            let middle = egui::pos2(card.center().x, top);
            (Align2::CENTER_TOP, middle, 720.0)
        };
        let width = (card.width() - 32.0).min(most) - 40.0;
        Area::new(Id::new("panel"))
            .order(Order::Foreground)
            .pivot(pivot)
            .fixed_pos(at)
            .constrain_to(window)
            .show(ui.ctx(), |ui| {
                ui.multiply_opacity(shown.max(0.05));
                Frame::popup(ui.style())
                    .inner_margin(Margin::symmetric(20, 14))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(highest)
                            // Or it keeps the height of its first frame, without the buttons.
                            .min_scrolled_height(highest)
                            .auto_shrink([false, true])
                            .max_width(width)
                            .show(ui, |ui| {
                                // Without the scroll bar, which would come and go as lines wrap.
                                ui.set_width(width - 12.0);
                                let name = "what the panel shows";
                                motion::cascade(ui, name, what, motion::RISE, |ui| self.panel(ui));
                            });
                    });
            });
    }

    /// A short message. It hangs from the toolbar and lies partly on it, where no page can
    /// draw, and it moves nothing.
    fn toast(&mut self, ui: &Ui, page: egui::Rect) {
        let shown = motion::open(ui.ctx(), "notice shown", self.notice.is_some());
        // What the user is doing now goes first.
        if !self.suggestions.found.is_empty() {
            return;
        }
        if let Some((text, does)) = self.notice {
            self.pages.toast = (text.to_owned(), does);
        } else if shown == 0.0 {
            return;
        }
        let (text, does) = self.pages.toast.clone();
        let top = self.pages.places.card.top() + size::TOOLBAR - 10.0;
        // A panel is there already, and dims the page, or a list lies on the page and this lies
        // partly on the list. So nobody takes it for a part of the page.
        let window = ui.ctx().content_rect().width();
        let covers = window < ROOM && self.open_list().is_some() && !self.full;
        let (pivot, y) = if self.panel.is_some() || covers {
            (Align2::CENTER_BOTTOM, page.bottom() - 16.0)
        } else {
            let y = if self.full { page.top() + 16.0 } else { top };
            (Align2::CENTER_TOP, y - 8.0 * (1.0 - shown))
        };
        Area::new(Id::new("notice"))
            .order(Order::Foreground)
            .interactable(self.notice.is_some())
            .pivot(pivot)
            .fixed_pos(egui::pos2(page.center().x, y))
            .constrain_to(ui.ctx().content_rect())
            .show(ui.ctx(), |ui| {
                ui.multiply_opacity(shown.max(0.05));
                Frame::popup(ui.style())
                    .inner_margin(Margin {
                        left: 14,
                        right: 6,
                        top: 6,
                        bottom: 6,
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let widest = (page.width() - 160.0).clamp(160.0, 560.0);
                            ui.scope(|ui| {
                                ui.set_max_width(widest);
                                ui.add(egui::Label::new(text).wrap());
                            });
                            if let Some(name) = does
                                && button(ui, name).clicked()
                            {
                                self.actions.push(Do::NoticeButton);
                            }
                            if icon_button(ui, true, icon::CLOSE, "Close this message").clicked() {
                                self.actions.push(Do::ClearNotice);
                            }
                        });
                    });
            });
    }

    fn find_box(&mut self, ui: &mut Ui, page: egui::Rect) {
        let shown = motion::open(ui.ctx(), "find shown", self.find.is_some());
        // A message comes first, and the field stays in reach below it.
        let lower = motion::open(ui.ctx(), "find below a message", self.notice.is_some());
        let Some(find) = &mut *self.find else { return };
        let mut close = false;
        Area::new(Id::new("find"))
            .order(Order::Foreground)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(page.right_top() + vec2(-16.0, 16.0 * shown - 8.0 + 34.0 * lower))
            .constrain_to(ui.ctx().content_rect())
            .show(ui.ctx(), |ui| {
                ui.multiply_opacity(shown.max(0.05));
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let field = ui.add(
                            TextEdit::singleline(&mut find.words)
                                .hint_text("Find in page")
                                .desired_width(200.0),
                        );
                        if std::mem::take(&mut find.focus) {
                            field.request_focus();
                        }
                        if field.changed() {
                            self.actions.push(Do::Find(None));
                        }
                        let (enter, back) =
                            ui.input(|i| (i.key_pressed(EguiKey::Enter), i.modifiers.shift));
                        if field.lost_focus() && enter {
                            self.actions.push(Do::Find(Some(back)));
                            field.request_focus();
                        }
                        let none = find.count == 0 && !find.words.is_empty();
                        let color = if none {
                            colors().warning
                        } else {
                            colors().quiet
                        };
                        let text = if find.words.is_empty() {
                            String::new()
                        } else {
                            format!("{} of {}", find.current, find.count)
                        };
                        ui.add_sized(
                            vec2(76.0, 20.0),
                            egui::Label::new(RichText::new(text).small().color(color)),
                        );
                        let some = find.count > 0;
                        if icon_button(ui, some, icon::UP, "Previous (Shift+Enter)").clicked() {
                            self.actions.push(Do::Find(Some(true)));
                        }
                        if icon_button(ui, some, icon::DOWN, "Next (Enter)").clicked() {
                            self.actions.push(Do::Find(Some(false)));
                        }
                        close = icon_button(ui, true, icon::CLOSE, "Close (Esc)").clicked();
                    });
                });
            });
        if close {
            self.actions.push(Do::CloseFind);
        }
    }

    /// The size of a CSS pixel of the page in front, as the interface counts.
    fn css_pixel(&self) -> f32 {
        let zoom = self.view().map_or(1.0, WebView::page_zoom);
        zoom / (self.settings.text_size as f32 / 100.0)
    }

    /// Shows which part of the page the developer tools are about.
    fn mark_element(&self, ui: &Ui, page: egui::Rect) {
        let element = self.pages.dock.element.as_ref().filter(|_| self.dock);
        let Some([x, y, width, height]) = element.map(|e| e.area) else {
            return;
        };
        let part = self.css_pixel();
        let corner = page.min + vec2(x, y) * part;
        let area = egui::Rect::from_min_size(corner, vec2(width, height) * part);
        let accent = colors().accent;
        ui.painter().with_clip_rect(page).rect(
            area,
            0.0,
            accent.gamma_multiply(0.2),
            theme::line(accent),
            StrokeKind::Outside,
        );
    }

    /// The menu of a right click on a page. It is drawn by Aegis, not by the page.
    fn page_menu(&mut self, ui: &mut Ui, page: egui::Rect) {
        let shown = motion::open(ui.ctx(), "page menu shown", self.menu.is_some());
        let Some(menu) = self.menu else { return };
        let info = menu.control.element_info();
        let (link, image) = (info.link_url.clone(), info.image_url.clone());
        let (back, forward) = self
            .view()
            .map_or((false, false), |t| (t.can_go_back(), t.can_go_forward()));
        let inspect = (menu.at - page.min) / self.css_pixel();
        let scope = self.scope();
        let mut chosen = None;
        let area = Area::new(Id::new("page menu"))
            .order(Order::Foreground)
            .fixed_pos(menu.at)
            .constrain_to(ui.ctx().content_rect());
        area.show(ui.ctx(), |ui| {
            ui.multiply_opacity(shown.max(0.05));
            Frame::menu(ui.style()).show(ui, |ui| {
                egui::containers::menu::menu_style(ui.style_mut());
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.set_width(280.0);
                let mut offer = |ui: &mut Ui, on: bool, text: &str, keys: &str, does: Do| {
                    if menu_row(ui, on, text, keys) {
                        chosen = Some(does);
                    }
                };
                let scheme = |u: &url::Url| matches!(u.scheme(), "http" | "https");
                if let Some(url) = link.filter(scheme) {
                    let open = Do::Open(url.to_string(), true);
                    offer(ui, true, "Open link in new tab", "", open);
                    if self.preset.takes_pages()
                        && let Ok(cell) = Cell::parse(&format!("{}~", self.preset.name))
                    {
                        let apart = Do::HandOff(cell, url.clone());
                        offer(ui, true, "Open link in a disposable Cell", "", apart);
                    }
                    let copy = Do::Menu(ContextMenuAction::CopyLink);
                    offer(ui, true, "Copy link address", "", copy);
                    offer(ui, true, "Save link as a file", "", Do::Offer(url));
                    ui.separator();
                }
                if let Some(url) = image.filter(scheme) {
                    let open = Do::Open(url.to_string(), true);
                    offer(ui, true, "Open image in new tab", "", open);
                    let copy = Do::Menu(ContextMenuAction::CopyImageLink);
                    offer(ui, true, "Copy image address", "", copy);
                    offer(ui, true, "Save image as a file", "", Do::Offer(url));
                    ui.separator();
                }
                for item in menu.control.items() {
                    let ContextMenuItem::Item {
                        action, enabled, ..
                    } = item
                    else {
                        continue;
                    };
                    let (text, keys) = match action {
                        ContextMenuAction::Cut => ("Cut", "Ctrl+X"),
                        ContextMenuAction::Copy => ("Copy", "Ctrl+C"),
                        ContextMenuAction::Paste => ("Paste", "Ctrl+V"),
                        ContextMenuAction::SelectAll => ("Select all", "Ctrl+A"),
                        _ => continue,
                    };
                    offer(ui, *enabled, text, keys, Do::Menu(*action));
                }
                ui.separator();
                let shortcuts = &self.settings.shortcuts;
                for (on, action) in [
                    (back, Action::Back),
                    (forward, Action::Forward),
                    (true, Action::Reload),
                    (true, Action::Bookmark),
                    (true, Action::ReadLater),
                    (true, Action::CopyAddress),
                    (true, Action::Picture),
                    (true, Action::Find),
                    (true, Action::SiteXray),
                    (true, Action::Source),
                    (true, Action::Elements),
                ] {
                    let command = COMMANDS.iter().find(|c| c.action == action);
                    if let Some(command) = command.filter(|c| c.is_available(scope)) {
                        let keys = keys_for(action, shortcuts);
                        let (title, does) = match action {
                            Action::Elements => (
                                "Inspect this element",
                                Do::Elements(Some((inspect.x, inspect.y))),
                            ),
                            _ => (command.title, Do::Run(action)),
                        };
                        offer(ui, on, title, keys, does);
                    }
                }
            });
        });
        self.actions.extend(chosen);
    }

    fn bookmarks_bar(&mut self, ui: &mut Ui) {
        ui.spacing_mut().button_padding = vec2(8.0, 2.0);
        ui.spacing_mut().interact_size.y = 24.0;
        ui.spacing_mut().item_spacing.x = 2.0;
        let (marks, made) = self
            .engine
            .with_profile(|p| (p.bookmarks.clone(), p.kept.folders.clone()));
        if marks.is_empty() {
            ui.weak("Pages you bookmark appear here.");
            return;
        }
        egui::ScrollArea::horizontal()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for folder in crate::bookmarks::folders(&made, &marks) {
                        let inside: Vec<_> = marks.iter().filter(|m| m.folder == folder).collect();
                        if inside.is_empty() {
                            continue;
                        }
                        let sign = theme::icon(icon::FOLDER, size::ICON_SMALL);
                        let name = Button::new((sign, shorten(&folder, 24)));
                        let open = faded(ui, true, name, Look::bare());
                        egui::Popup::menu(&open).show(|ui| {
                            ui.set_width(280.0);
                            for mark in inside.iter().take(200) {
                                if menu_row(ui, true, &shorten(&mark.title, 40), "") {
                                    self.actions.push(Do::Go(mark.url.clone()));
                                }
                            }
                        });
                    }
                    // More would not fit on any screen.
                    for mark in marks.iter().filter(|m| m.folder.is_empty()).take(60) {
                        let name = Button::new(shorten(&mark.title, 24));
                        let button = faded(ui, true, name, Look::bare());
                        let button = button.on_hover_text(shorten(&mark.url, 200));
                        if button.clicked() {
                            self.actions.push(Do::Go(mark.url.clone()));
                        } else if button.middle_clicked() {
                            self.actions.push(Do::Open(mark.url.clone(), true));
                        }
                    }
                });
            });
    }

    /// One download with what can be done about it. `in_bar` is the list of the toolbar, from
    /// which it can be put away without being forgotten.
    pub fn download_line(&mut self, ui: &mut Ui, record: &Record, in_bar: bool) {
        ui.push_id(("download", record.id), |ui| {
            if ui.available_width() < 330.0 {
                self.download_text(ui, record);
                ui.horizontal(|ui| self.download_buttons(ui, record, in_bar));
            } else {
                // As high as its text, not as the space that is left.
                let space = vec2(ui.available_width(), ui.spacing().interact_size.y.max(40.0));
                let layout = Layout::right_to_left(Align::Center);
                ui.allocate_ui_with_layout(space, layout, |ui| {
                    self.download_buttons(ui, record, in_bar);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        self.download_text(ui, record);
                    });
                });
            }
        });
    }

    fn download_buttons(&mut self, ui: &mut Ui, record: &Record, in_bar: bool) {
        ui.spacing_mut().item_spacing.x = 2.0;
        let mut offer = |ui: &mut Ui, sign, name: &str, does: Do| {
            if icon_button(ui, true, sign, name).clicked() {
                self.actions.push(does);
            }
        };
        let id = record.id;
        match &record.state {
            State::Running => return offer(ui, icon::CLOSE, "Cancel", Do::Cancel(id)),
            _ if in_bar => offer(ui, icon::CLOSE, "Hide", Do::PutAway(id)),
            _ => offer(ui, icon::DELETE, "Remove from this list", Do::Forget(id)),
        }
        match &record.state {
            State::Running => {}
            State::Failed(_) => offer(ui, icon::RELOAD, "Try again", Do::Retry(id)),
            State::Held => {
                if button(ui, "Keep anyway").clicked() {
                    self.actions.push(Do::Keep(id));
                }
            }
            State::Saved => {
                let folder = Do::ShowFile(record.path.clone());
                offer(ui, icon::FOLDER, "Show in folder", folder);
                if downloads::opens(&record.name) && button(ui, "Open").clicked() {
                    self.actions.push(Do::OpenFile(record.path.clone()));
                }
            }
        }
    }

    fn download_text(&self, ui: &mut Ui, record: &Record) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let name = shorten(&record.name, 120);
        let site = url::Url::parse(&record.url).ok().and_then(|u| site_of(&u));
        let from = site.map_or(String::new(), |s| format!(" from {s}"));
        let title = match &record.state {
            State::Held => RichText::new(format!("Held back: {name}")).color(colors().warning),
            _ => RichText::new(name),
        };
        ui.add(egui::Label::new(title).truncate());
        let about = match &record.state {
            State::Running => {
                let progress = self.engine.progress(record.id);
                let (done, total) = progress.map_or((0, 0), |p| {
                    let read = |n: &std::sync::atomic::AtomicU64| n.load(Ordering::Relaxed);
                    (read(&p.done), read(&p.total))
                });
                // The worker does not wake the window for every piece.
                ui.ctx().request_repaint_after(Duration::from_millis(250));
                if total > 0 {
                    let part = done as f32 / total as f32;
                    let bar = egui::ProgressBar::new(part.min(1.0))
                        .desired_height(4.0)
                        .desired_width(ui.available_width().min(360.0))
                        .fill(colors().accent);
                    ui.add(bar);
                    format!("{} of {}{from}", bytes(done), bytes(total))
                } else {
                    format!("{}{from}", bytes(done))
                }
            }
            State::Failed(why) => format!("{why}{from}"),
            _ => format!("{}{from}", bytes(record.size)),
        };
        let color = match record.state {
            State::Failed(_) => colors().error,
            _ => colors().quiet,
        };
        let label = ui.label(RichText::new(about).small().color(color));
        if !record.sha256.is_empty() {
            label.on_hover_text(format!("SHA-256 {}", record.sha256));
        }
        for flag in &record.flags {
            ui.label(RichText::new(format!("- {flag}.")).small());
        }
    }

    /// Says how to leave, when a page takes the whole screen.
    pub fn full_screen_hint(&self, ui: &Ui, page: egui::Rect) {
        let site = self.view().and_then(WebView::url).and_then(|u| site_of(&u));
        Area::new(Id::new("full screen hint"))
            .order(Order::Tooltip)
            .interactable(false)
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(page.center_top() + vec2(0.0, 24.0))
            .show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).inner_margin(14.0).show(ui, |ui| {
                    ui.strong(format!(
                        "{} fills the whole screen. Press Esc to leave.",
                        site.as_deref().unwrap_or("This window")
                    ));
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_reaches_the_edge_only_in_a_maximized_window() {
        let room = egui::Rect::from_min_max(egui::pos2(244.0, 0.3), egui::pos2(1000.0, 700.0));
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let place = card(room, 0.0, size::FRAME, true, scale);
            assert_eq!((place.min.x, place.max), (244.0, room.max), "{scale}");
            assert!(place.min.y < 0.51, "{scale}: its buttons are at the edge");
            let place = card(room, 0.0, size::FRAME, false, scale);
            let gap = room.max - place.max;
            for gap in [gap.x, gap.y, place.min.y - room.min.y] {
                assert!((gap - size::FRAME).abs() < 0.51 / scale, "{scale}: {gap}");
            }
            for edge in [place.min.x, place.min.y, place.max.x, place.max.y] {
                let pixel = edge * scale;
                assert!((pixel - pixel.round()).abs() < 0.01, "{scale}: {edge}");
            }
            let aside = card(room, size::FRAME, 0.0, true, scale);
            assert!(aside.min.x > room.min.x, "{scale}");
        }
        // A window can be smaller than its frame.
        let none = egui::Rect::from_min_size(egui::pos2(0.0, 80.0), vec2(4.0, 2.0));
        assert!(!card(none, size::FRAME, size::FRAME, false, 1.0).is_negative());
    }
}
