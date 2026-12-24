//! Draws the window's own parts: tabs, toolbar, menus, the line of downloads and the
//! start page. It changes nothing itself; what the user does becomes a [`Do`].

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::Ordering;

use egui::{
    Align, Align2, Area, Button, Color32, CornerRadius, Direction, Frame, Id, Key as EguiKey,
    Layout, Margin, Order, RichText, Sense, StrokeKind, TextEdit, Ui, WidgetInfo, WidgetType, vec2,
};
use servo::{ContextMenuAction, ContextMenuItem, WebView};

use super::pages::Pages;
use super::{Do, Find, Menu, Page, Panel, Suggestions, Tab, shorten};
use crate::cell::{Cell, Kind};
use crate::downloads::{self, Record, State};
use crate::engine::{Engine, site_of};
use crate::history::Suggestion;
use crate::palette::{Action, COMMANDS, Scope};
use crate::preset::{PRESETS, Preset};
use crate::settings::{SEARCH, Settings};
use crate::shortcuts::keys_for;
use crate::theme::{self, colors, icon};
use crate::update;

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
    pub loading: bool,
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
    pub notice: Option<&'a str>,
    /// Notices of this session with their times, the newest first.
    pub notices: &'a VecDeque<(u64, String)>,
    /// Downloads of this session that the user has not put away.
    pub shown_downloads: &'a [usize],
    /// Where files go unless the user chose another folder.
    pub downloads_dir: &'a Path,
    pub can_reopen: bool,
    pub actions: &'a mut Vec<Do>,
}

/// Dark enough for white text, and unlike the colors of the presets.
pub(super) const CELL_COLORS: [(&str, Color32); 6] = [
    ("Blue", Color32::from_rgb(0x1d, 0x4e, 0xd8)),
    ("Pink", Color32::from_rgb(0xbe, 0x18, 0x5d)),
    ("Olive", Color32::from_rgb(0x4d, 0x6b, 0x0f)),
    ("Red", Color32::from_rgb(0xb9, 0x1c, 0x1c)),
    ("Black", Color32::from_rgb(0x1f, 0x29, 0x37)),
    ("Brown", Color32::from_rgb(0x85, 0x4d, 0x0e)),
];

pub(super) fn white(text: &str) -> RichText {
    RichText::new(text).strong().color(Color32::WHITE)
}

/// Says to a screen reader what a widget without text is.
fn name_it(response: &egui::Response, kind: WidgetType, on: bool, name: &str) {
    response.widget_info(|| WidgetInfo::labeled(kind, on, name));
}

/// Brings a number to `goal`, a part of the way in each frame, so that the goal may change on
/// the way. It begins at `start`, and jumps where animations are off.
fn glide(ctx: &egui::Context, id: Id, start: f32, goal: f32) -> f32 {
    let time = ctx.global_style().animation_time;
    let before = ctx.data(|d| d.get_temp(id)).unwrap_or(start);
    let mut now = goal;
    if time > 0.0 {
        let passed = ctx.input(|i| i.stable_dt).min(0.1);
        now += (before - goal) * (-2.0 * passed / time).exp();
        if (now - goal).abs() < 0.5 {
            now = goal;
        } else {
            ctx.request_repaint();
        }
    }
    ctx.data_mut(|d| d.insert_temp(id, now));
    now
}

/// How far something that opens has come, from 0 to 1. It has to be asked while closed, too.
fn opening(ctx: &egui::Context, name: &str, open: bool) -> f32 {
    ctx.animate_bool_responsive(Id::new(name), open)
}

/// A button that is only an icon. Its name appears when the pointer rests on it.
pub(super) fn icon_button(ui: &mut Ui, on: bool, icon: char, name: &str) -> egui::Response {
    let behind = ui.painter().add(egui::Shape::Noop);
    let button = Button::new(theme::icon(icon, 14.0))
        .fill(Color32::TRANSPARENT)
        .stroke(egui::Stroke::NONE)
        .min_size(vec2(34.0, 30.0));
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = vec2(8.0, 4.0);
            ui.add_enabled(on, button)
        })
        .inner;
    name_it(&response, WidgetType::Button, on, name);
    let ctx = ui.ctx();
    let over = ctx.animate_bool(response.id, response.hovered());
    let held = response.is_pointer_button_down_on();
    let held = ctx.animate_bool(response.id.with("held"), held);
    let c = colors();
    let edge = if response.has_focus() {
        theme::line(c.accent)
    } else {
        egui::Stroke::NONE
    };
    let fill = c.overlay.gamma_multiply(0.7 * over + 0.3 * held);
    let area = egui::epaint::RectShape::new(response.rect, 7.0, fill, edge, StrokeKind::Inside);
    ui.painter().set(behind, area);
    response.on_hover_text(name)
}

/// Draws text in `area` without moving what comes next.
pub(super) fn write_in(ui: &mut Ui, area: egui::Rect, layout: Layout, text: RichText) {
    ui.new_child(egui::UiBuilder::new().max_rect(area).layout(layout))
        .add(egui::Label::new(text).truncate().selectable(false));
}

/// Minimize, maximize or close: as large as Windows draws them, and square.
fn window_button(ui: &mut Ui, icon: char, name: &str) -> egui::Response {
    let (area, button) = ui.allocate_exact_size(vec2(46.0, ui.available_height()), Sense::click());
    name_it(&button, WidgetType::Button, true, name);
    let over = ui.ctx().animate_bool(button.id, button.hovered());
    let closes = icon == icon::CLOSE;
    let color = if closes {
        Color32::from_rgb(0xc4, 0x2b, 0x1c)
    } else {
        colors().overlay
    };
    let painter = ui.painter();
    painter.rect_filled(area, 0.0, color.gamma_multiply(over));
    if button.has_focus() {
        let edge = theme::line(colors().accent);
        painter.rect_stroke(area, 0.0, edge, StrokeKind::Inside);
    }
    let middle = Layout::centered_and_justified(Direction::TopDown);
    let mut text = theme::icon(icon, 10.0);
    if closes && button.hovered() {
        text = text.color(Color32::WHITE);
    }
    write_in(ui, area, middle, text);
    button.on_hover_text(name)
}

/// The button that Aegis recommends. There is at most one in a panel.
pub(super) fn primary(text: &str) -> Button<'_> {
    Button::new(white(text)).fill(colors().primary)
}

/// A box to tick, in the accent color when it is on.
pub(super) fn tick(ui: &mut Ui, on: &mut bool, text: impl Into<String>) -> egui::Response {
    ui.scope(|ui| {
        let c = colors();
        let widgets = &mut ui.visuals_mut().widgets;
        for state in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            state.bg_fill = if *on { c.primary } else { c.base };
            state.bg_stroke = theme::line(if *on { c.primary } else { c.quiet });
        }
        widgets.hovered.bg_stroke = theme::line(c.accent);
        if *on {
            ui.visuals_mut().widgets.inactive.fg_stroke.color = Color32::WHITE;
        }
        // The text keeps its color, only the mark is white.
        ui.checkbox(on, RichText::new(text).color(c.text))
    })
    .inner
}

/// Tells a screen reader the name of a field whose label stands beside it.
pub(super) fn called(field: egui::Response, name: &str) -> egui::Response {
    field
        .ctx
        .accesskit_node_builder(field.id, |node| node.set_label(name));
    field
}

/// A button that is one of several choices. Tells a screen reader whether it is chosen.
pub(super) fn option(ui: &mut Ui, on: bool, button: Button) -> egui::Response {
    let button = ui.add(button);
    button
        .ctx
        .accesskit_node_builder(button.id, |node| node.set_toggled(on.into()));
    button
}

pub(super) fn pick<T: PartialEq>(
    ui: &mut Ui,
    value: &mut T,
    choice: T,
    name: &str,
) -> egui::Response {
    let on = *value == choice;
    let button = option(ui, on, Button::selectable(on, name));
    if button.clicked() {
        *value = choice;
    }
    button
}

fn go_to(known: &Suggestion) -> Do {
    let url = known.url.clone();
    if known.open {
        Do::Switch(url)
    } else {
        Do::Go(url)
    }
}

/// A line in a menu, with its shortcut.
fn menu_row(ui: &mut Ui, on: bool, text: &str, keys: &str) -> bool {
    let keys = RichText::new(keys).small().color(colors().quiet);
    let row = Button::new(text)
        .right_text(keys)
        .min_size(vec2(ui.available_width(), 0.0));
    ui.add_enabled(on, row).clicked()
}

/// How wide a pinned tab is.
const PINNED: f32 = 44.0;

fn tab_id(tab: &Tab) -> Id {
    Id::new(("tab", tab.view.id()))
}

fn tab_label(tab: &Tab) -> String {
    tab.title().unwrap_or_else(|| "New tab".into())
}

pub(super) fn hint(preset: &Preset, settings: &Settings) -> String {
    if preset.is_banking() {
        return "Enter your bank's address".into();
    }
    let engine = SEARCH.iter().find(|(_, url)| *url == settings.search);
    match engine {
        Some((name, _)) => format!("Enter an address, or words to search {name}"),
        None if settings.search.is_empty() => "Enter an address".into(),
        None => "Enter an address, or words to search".into(),
    }
}

pub(super) fn bytes(count: u64) -> String {
    let count = count as f64;
    match count {
        0.0..1e3 => format!("{count} bytes"),
        1e3..1e6 => format!("{:.0} KB", count / 1e3),
        1e6..1e9 => format!("{:.1} MB", count / 1e6),
        _ => format!("{:.2} GB", count / 1e9),
    }
}

impl View<'_> {
    pub fn accent(&self) -> Color32 {
        match (&self.cell.kind, self.preset.name) {
            (Kind::Named(_), _) => CELL_COLORS[self.settings.cell_color % CELL_COLORS.len()].1,
            (Kind::Disposable(_), _) => Color32::from_rgb(0xc2, 0x41, 0x0c),
            (_, "banking") => Color32::from_rgb(0x1b, 0x7f, 0x4b),
            (_, "guarded") => Color32::from_rgb(0x1f, 0x6f, 0x9f),
            (_, "research_tor") => Color32::from_rgb(0x7d, 0x46, 0x98),
            _ => Color32::from_rgb(0x5b, 0x60, 0x70),
        }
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
    fn named(&self, name: &str, action: Action) -> String {
        match self.keys(action) {
            "" => name.into(),
            keys => format!("{name} ({keys})"),
        }
    }

    fn view(&self) -> Option<&WebView> {
        self.tabs.get(self.active).map(|t| &t.view)
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let c = colors();
        let bar = |fill| Frame::NONE.fill(fill);
        let row = bar(c.surface).inner_margin(Margin::symmetric(12, 6));
        if !self.full {
            egui::Panel::top("tabs")
                .frame(bar(c.base))
                .show_separator_line(false)
                .exact_size(40.0)
                .show_inside(ui, |ui| self.tabs(ui));
            let toolbar = egui::Panel::top("toolbar")
                .frame(bar(c.raised).inner_margin(6.0))
                .show_separator_line(false)
                .show_inside(ui, |ui| self.toolbar(ui));
            self.progress(ui, toolbar.response.rect);
            if self.settings.bookmarks_bar && self.cell.keeps_data() {
                egui::Panel::top("bookmarks")
                    .frame(bar(c.raised).inner_margin(Margin::symmetric(8, 3)))
                    .show_inside(ui, |ui| self.bookmarks_bar(ui));
            }
            let shown = opening(ui.ctx(), "notice shown", self.notice.is_some());
            if let Some(notice) = self.notice {
                egui::Panel::top("notice").frame(row).show_inside(ui, |ui| {
                    ui.multiply_opacity(shown.max(0.05));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, true, icon::CLOSE, "Close").clicked() {
                            self.actions.push(Do::ClearNotice);
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(egui::Label::new(notice).wrap())
                        });
                    });
                });
            }
            let some = !self.shown_downloads.is_empty();
            let shown = opening(ui.ctx(), "downloads shown", some);
            if some {
                egui::Panel::top("downloads")
                    .frame(row)
                    .show_inside(ui, |ui| {
                        ui.multiply_opacity(shown.max(0.05));
                        self.downloads(ui);
                    });
            }
        }
        if self.dock {
            egui::Panel::bottom("developer tools")
                .frame(bar(c.surface).inner_margin(Margin::symmetric(12, 8)))
                .resizable(true)
                .default_size(280.0)
                .size_range(140.0..=(ui.available_height() * 0.8).max(150.0))
                .show_inside(ui, |ui| self.dock(ui));
        }
        // The text fades in. The page below moves only once, because it would be laid out anew.
        let shown = opening(ui.ctx(), "panel shown", self.panel.is_some());
        if self.panel.is_some() {
            // Its buttons must stay in reach in a small window.
            let highest = ui.available_height() * 0.8;
            egui::Panel::top("panel")
                .frame(row.inner_margin(Margin::symmetric(20, 14)))
                .show_inside(ui, |ui| {
                    ui.multiply_opacity(shown.max(0.05));
                    // Without the scroll bar, which would come and go as lines wrap around it.
                    let width = (ui.available_width() - 12.0).min(860.0);
                    egui::ScrollArea::vertical()
                        .max_height(highest)
                        // Or it keeps the height of its first frame, without the buttons.
                        .min_scrolled_height(highest)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_max_width(width);
                            self.panel(ui);
                        });
                });
        }
    }

    /// What floats above the page: menus, suggestions, the find box and addresses of links.
    pub fn show_above(&mut self, ui: &mut Ui, page: egui::Rect, is_site: bool) {
        self.suggestions(ui, page);
        self.find_box(ui, page);
        self.page_menu(ui);
        if !is_site || self.menu.is_some() {
            return;
        }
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
        painter.rect_filled(line.intersect(toolbar), 0.0, colors().accent);
    }

    /// The tabs, in the place of a title bar. Its empty part moves the window.
    fn tabs(&mut self, ui: &mut Ui) {
        let empty = ui.interact(ui.max_rect(), Id::new("title bar"), Sense::click_and_drag());
        if empty.double_clicked() {
            self.actions.push(Do::Maximize);
        } else if empty.drag_started_by(egui::PointerButton::Primary) {
            self.actions.push(Do::Move);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if window_button(ui, icon::CLOSE, "Close (Alt+F4)").clicked() {
                self.actions.push(Do::Run(Action::Quit));
            }
            let (icon, name) = if self.maximized {
                (icon::RESTORE, "Restore")
            } else {
                (icon::MAXIMIZE, "Maximize")
            };
            if window_button(ui, icon, name).clicked() {
                self.actions.push(Do::Maximize);
            }
            if window_button(ui, icon::MINIMIZE, "Minimize").clicked() {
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
                let pins = self.tabs.iter().filter(|t| t.pinned).count();
                let others = (self.tabs.len() - pins).max(1) as f32;
                let width = (space - PINNED * pins as f32) / others;
                let width = width.clamp(88.0, 220.0);
                egui::ScrollArea::horizontal()
                    .max_width(space)
                    .scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| self.tab_row(ui, width));
                let name = self.named("New tab", Action::NewTab);
                if icon_button(ui, true, icon::ADD, &name).clicked() {
                    self.actions.push(Do::Run(Action::NewTab));
                }
            });
        });
    }

    /// New tabs grow, the others glide to their places, and a dragged one follows the pointer.
    fn tab_row(&mut self, ui: &mut Ui, width: f32) {
        let ctx = ui.ctx().clone();
        let count = self.tabs.len();
        let pins = self.tabs.iter().filter(|t| t.pinned).count();
        let whole = PINNED * pins as f32 + width * (count - pins) as f32;
        let id = Id::new("tab row");
        // Right after the start, everything is in its place at once.
        let first = ctx.data(|d| d.get_temp::<f32>(id)).is_none();
        let size = vec2(glide(&ctx, id, whole, whole), 40.0);
        let (row, _) = ui.allocate_exact_size(size, Sense::hover());
        let mut dragged = None;
        let mut edge = 0.0;
        let mut places = Vec::new();
        for index in 0..count {
            let id = tab_id(&self.tabs[index]);
            // The tabs among which this one can be moved: the first, how many, where, how wide.
            let (from, among, start, width) = if index < pins {
                (0, pins, 0.0, PINNED)
            } else {
                (pins, count - pins, PINNED * pins as f32, width)
            };
            let goal = start + width * (index - from) as f32;
            let (at, wide) = if first { (goal, width) } else { (edge, 0.0) };
            let wide = glide(&ctx, id.with("width"), wide, width);
            let mut x = glide(&ctx, id.with("x"), at, goal);
            edge = x + wide;
            let grab: Option<f32> = ctx.data(|d| d.get_temp(id.with("grab")));
            if let (true, Some(grab), Some(pointer)) =
                (ctx.is_being_dragged(id), grab, ctx.pointer_interact_pos())
            {
                dragged = Some(index);
                let last = start + width * (among - 1) as f32;
                x = (pointer.x - grab - row.min.x).clamp(start, last);
                ctx.data_mut(|d| d.insert_temp(id.with("x"), x));
                let to = from + ((x - start + width / 2.0) / width) as usize;
                if to != index {
                    self.actions.push(Do::MoveTab(index, to));
                }
            }
            let place = row.min + vec2(x, 0.0);
            places.push(egui::Rect::from_min_size(place, vec2(wide, 40.0)));
        }
        // The dragged one comes last, so that it lies above the others.
        for index in (0..count).filter(|i| Some(*i) != dragged).chain(dragged) {
            let width = if index < pins { PINNED } else { width };
            self.one_tab(ui, index, places[index], width);
        }
    }

    /// Draws a tab in `area`, which is on its way to being `width` wide.
    fn one_tab(&mut self, ui: &mut Ui, index: usize, mut area: egui::Rect, width: f32) {
        let c = colors();
        let tab = &self.tabs[index];
        let active = index == self.active;
        let pinned = tab.pinned;
        let label = if pinned {
            format!("{}, pinned", tab_label(tab))
        } else {
            tab_label(tab)
        };
        let left = area.min.x;
        let settled = area.width() == width;
        area.min.y += 6.0;
        area.max.x = (area.max.x - 2.0).max(left);
        let id = tab_id(tab);
        // What does not fit yet is cut off, not squeezed.
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(area));
        ui.shrink_clip_rect(area);
        let button = ui.interact(area, id, Sense::click_and_drag());
        button.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, active, &label));
        let front = ui.ctx().animate_bool(id.with("front"), active);
        let over = ui
            .ctx()
            .animate_bool(id.with("over"), button.contains_pointer());
        let fill = c
            .base
            .lerp_to_gamma(c.raised, 0.55 * over)
            .lerp_to_gamma(c.raised, front);
        let round = CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        };
        ui.painter().rect_filled(area, round, fill);
        if button.has_focus() {
            let edge = theme::line(c.accent);
            ui.painter()
                .rect_stroke(area, round, edge, StrokeKind::Inside);
        }
        if !pinned {
            area.max.x = area.max.x.max(left + width - 2.0);
        }
        let mut inside = area.shrink2(vec2(10.0, 0.0));
        inside.max.x -= 20.0;
        let middle = if pinned {
            left + width / 2.0 - 1.0
        } else {
            inside.min.x + 8.0
        };
        let mark =
            egui::Rect::from_center_size(egui::pos2(middle, inside.center().y), vec2(16.0, 16.0));
        let color = if active { c.text } else { c.quiet };
        let centered = Layout::centered_and_justified(Direction::TopDown);
        let moving = ui.style().animation_time > 0.0;
        if moving && tab.page().is_none() && self.engine.is_loading(&tab.view) {
            let spinner = egui::Spinner::new().color(c.accent);
            spinner.paint_at(ui, mark.shrink(1.0));
        } else if let Some(picture) = tab.icon.as_ref().filter(|_| tab.page().is_none()) {
            let whole = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
            ui.painter()
                .image(picture.id(), mark, whole, Color32::WHITE);
        } else {
            let sign = tab.page().map_or(icon::GLOBE, Page::icon);
            write_in(ui, mark, centered, theme::icon(sign, 12.0).color(color));
        }
        let mut closed = button.middle_clicked();
        // A pinned tab is closed with the keys or its menu, so not by mistake.
        if !pinned {
            inside.min.x += 24.0;
            let text = RichText::new(shorten(&label, 80)).size(13.0).color(color);
            write_in(ui, inside, Layout::left_to_right(Align::Center), text);
            let end = egui::pos2(area.max.x - 16.0, area.center().y);
            let close = ui.interact(
                egui::Rect::from_center_size(end, vec2(20.0, 20.0)),
                id.with("close"),
                Sense::click(),
            );
            name_it(&close, WidgetType::Button, true, &format!("Close {label}"));
            let over = close.hovered() || close.has_focus();
            let over = ui.ctx().animate_bool(close.id, over);
            let fill = c.overlay.gamma_multiply(over);
            ui.painter().rect_filled(close.rect, 5.0, fill);
            let cross = theme::icon(icon::CLOSE, 9.0).color(color);
            write_in(ui, close.rect, centered, cross);
            closed |= close
                .on_hover_text(self.named("Close tab", Action::CloseTab))
                .clicked();
        }
        // Only when it comes to the front, so that the user can still scroll away from it.
        if active {
            let shown = Id::new("tab in front");
            let before: Option<Id> = ui.data(|d| d.get_temp(shown));
            // After a start there is no movement, but the tab may be far to the right.
            if front < 1.0 || !settled || before != Some(id) {
                button.scroll_to_me(None);
                ui.data_mut(|d| d.insert_temp(shown, id));
            }
        }
        if button.drag_started()
            && let Some(at) = ui.input(|i| i.pointer.press_origin())
        {
            ui.data_mut(|d| d.insert_temp(id.with("grab"), at.x - left));
        }
        if closed {
            self.actions.push(Do::Close(index));
        } else if button.clicked() || (button.drag_started() && !active) {
            self.actions.push(Do::Show(index));
        }
        let count = self.tabs.len();
        let bare = tab.page().is_some();
        button.context_menu(|ui| {
            ui.set_width(260.0);
            let keys = |action| keys_for(action, &self.settings.shortcuts);
            let mut offer = |ui: &mut Ui, on, text, keys, does: Do| {
                if menu_row(ui, on, text, keys) {
                    self.actions.push(does);
                    ui.close();
                }
            };
            let (new, undo) = (Action::NewTab, Action::ReopenTab);
            offer(ui, true, "New tab", keys(new), Do::Run(new));
            let twin = keys(Action::DuplicateTab);
            offer(ui, !bare, "Duplicate", twin, Do::Duplicate(index));
            let pin = if pinned { "Unpin tab" } else { "Pin tab" };
            let keys_of_pin = keys(Action::PinTab);
            offer(ui, !bare || pinned, pin, keys_of_pin, Do::Pin(index));
            ui.separator();
            let close = keys(Action::CloseTab);
            offer(ui, true, "Close", close, Do::Close(index));
            let others = Do::CloseOthers(index, 0);
            offer(ui, count > 1, "Close other tabs", "", others);
            let right = Do::CloseOthers(index, index);
            let more = index + 1 < count;
            offer(ui, more, "Close tabs to the right", "", right);
            let on = self.can_reopen;
            offer(ui, on, "Reopen closed tab", keys(undo), Do::Run(undo));
        });
        // While a menu is open, a name beside it would only be in the way.
        if !egui::Popup::is_any_open(ui.ctx()) && !button.dragged() {
            button.on_hover_text(label);
        }
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        // The row is as high as the address field, so that everything has one middle.
        ui.spacing_mut().interact_size.y = 36.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let back = self.view().is_some_and(WebView::can_go_back);
            let forward = self.view().is_some_and(WebView::can_go_forward);
            let reload = if self.loading {
                (icon::CLOSE, "Stop", Action::Stop)
            } else {
                (icon::RELOAD, "Reload", Action::Reload)
            };
            for (on, (icon, name, action)) in [
                (back, (icon::BACK, "Back", Action::Back)),
                (forward, (icon::FORWARD, "Forward", Action::Forward)),
                (true, reload),
            ] {
                if icon_button(ui, on, icon, &self.named(name, action)).clicked() {
                    self.actions.push(Do::Run(action));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.main_menu(ui);
                let typing = ui.ctx().animate_bool(Id::new("typing"), *self.editing);
                let edge = colors().overlay.lerp_to_gamma(colors().accent, typing);
                Frame::NONE
                    .fill(ui.visuals().extreme_bg_color)
                    .stroke(theme::line(edge))
                    .corner_radius(9.0)
                    .inner_margin(3.0)
                    .show(ui, |ui| {
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| self.address(ui));
                    });
            });
        });
    }

    fn main_menu(&mut self, ui: &mut Ui) {
        let button = icon_button(ui, true, icon::MORE, "Menu");
        if button.clicked() {
            *self.page_has_keys = false;
        }
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&button));
        let gap = 6.0 * opening(ui.ctx(), "menu shown", open) - 2.0;
        egui::Popup::menu(&button).gap(gap).show(|ui| {
            ui.set_width(280.0);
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
        let scope = self.scope();
        let zoom = self.view().map_or(1.0, WebView::page_zoom);
        for group in [
            &[Action::NewTab, Action::ReopenTab, Action::OpenCell][..],
            &[
                Action::Bookmarks,
                Action::History,
                Action::Downloads,
                Action::ClearData,
            ],
            &[Action::Find, Action::FullScreen, Action::HandOver],
            &[
                Action::Commands,
                Action::Settings,
                Action::Developer,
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
                let on = *action != Action::ReopenTab || self.can_reopen;
                if menu_row(ui, on, command.title, self.keys(*action)) {
                    self.actions.push(Do::Run(*action));
                    ui.close();
                }
            }
            if group.contains(&Action::Find) {
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    ui.label("Zoom");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        for (text, action) in [
                            ("+", Action::ZoomIn),
                            ("", Action::ZoomReset),
                            ("\u{2212}", Action::ZoomOut),
                        ] {
                            let text = if text.is_empty() {
                                format!("{:.0}%", zoom * 100.0)
                            } else {
                                text.to_owned()
                            };
                            let title = COMMANDS.iter().find(|c| c.action == action);
                            let button =
                                ui.button(text).on_hover_text(title.map_or("", |c| c.title));
                            if button.clicked() {
                                self.actions.push(Do::Run(action));
                            }
                        }
                    });
                });
            }
            if !group.contains(&Action::Quit) {
                ui.separator();
            }
        }
    }

    fn address(&mut self, ui: &mut Ui) {
        let url = self.view().and_then(WebView::url);
        let page = self.tabs.get(self.active).and_then(Tab::page);
        let narrow = ui.available_width() < 520.0;
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.spacing_mut().interact_size.y = 26.0;
        ui.spacing_mut().button_padding = vec2(10.0, 3.0);
        let badge = white(&match self.cell.name() {
            Some(name) => format!("{name}: {}", self.preset.label),
            None => self.preset.label.into(),
        });
        let badge = ui
            .add(
                Button::new(badge.size(13.0))
                    .fill(self.accent())
                    .stroke(egui::Stroke::NONE)
                    .corner_radius(6.0),
            )
            .on_hover_text("What this preset protects");
        if badge.clicked() {
            self.actions.push(Do::Run(Action::Posture));
        }
        // States how the page travelled, not whether to trust it.
        let transport = url.as_ref().and_then(|url| match url.scheme() {
            "https" if narrow => None,
            "https" => Some(format!("Encrypted to {}", site_of(url).unwrap_or_default())),
            "http" if downloads::is_onion(url) => Some("Encrypted by Tor".into()),
            "http" if downloads::may_connect(url, true) => Some("This computer".into()),
            "http" => Some("Not encrypted".into()),
            _ => None,
        });
        if let Some(mut transport) = transport {
            let color = if transport == "Not encrypted" {
                ui.visuals().warn_fg_color
            } else {
                colors().quiet
            };
            let blocked: usize = self
                .view()
                .map_or(0, |v| self.engine.blocked(v).values().sum());
            if blocked > 0 && !narrow {
                transport += &format!(" • {blocked} blocked");
            }
            let text = RichText::new(transport).small().color(color);
            let label = Button::new(text).frame_when_inactive(false);
            let label = ui.add(label.stroke(egui::Stroke::NONE));
            if label.on_hover_text("About this site").clicked() {
                self.actions.push(Do::Run(Action::SiteInfo));
            }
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
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let site = url
                .as_ref()
                .filter(|u| matches!(u.scheme(), "http" | "https"));
            if let Some(url) = site.filter(|_| self.cell.keeps_data() && page.is_none()) {
                let kept = self
                    .engine
                    .with_profile(|p| p.bookmarks.iter().any(|b| b.url == url.as_str()));
                let (star, name) = if kept {
                    (icon::STARRED, "Remove from bookmarks")
                } else {
                    (icon::STAR, "Add to bookmarks")
                };
                let button = icon_button(ui, true, star, &self.named(name, Action::Bookmark));
                if button.clicked() {
                    self.actions.push(Do::Run(Action::Bookmark));
                }
            }
            let zoom = self.view().map_or(1.0, WebView::page_zoom) * 100.0;
            if (zoom - 100.0).abs() > 0.5 && page.is_none() {
                let text = RichText::new(format!("{zoom:.0}%")).small();
                if ui.button(text).on_hover_text("Reset zoom").clicked() {
                    self.actions.push(Do::Run(Action::ZoomReset));
                }
            }
            self.address_field(ui);
        });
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
        let field = ui.add_sized(
            ui.available_size(),
            TextEdit::singleline(self.address)
                .frame(Frame::NONE)
                .vertical_align(Align::Center)
                .hint_text(hint),
        );
        let field = called(field, "Address");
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

    /// Known pages for what is being typed, under the address field.
    fn suggestions(&mut self, ui: &mut Ui, page: egui::Rect) {
        let some = !self.suggestions.found.is_empty();
        let shown = opening(ui.ctx(), "suggestions shown", some);
        if !some {
            return;
        }
        let below = self.suggestions.below;
        let width = below.width().max(320.0).min(page.width() - 16.0);
        let mut chosen = None;
        Area::new(Id::new("suggestions"))
            .order(Order::Foreground)
            .fixed_pos(egui::pos2(below.left(), below.bottom() + 6.0 * shown))
            .constrain_to(ui.ctx().content_rect())
            .show(ui.ctx(), |ui| {
                Frame::menu(ui.style()).show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (index, known) in self.suggestions.found.iter().enumerate() {
                        let on = self.suggestions.picked == Some(index);
                        let sign = if known.open {
                            icon::WINDOWS
                        } else if known.bookmark {
                            icon::STARRED
                        } else {
                            icon::HISTORY
                        };
                        let title = if known.title.is_empty() {
                            &known.url
                        } else {
                            &known.title
                        };
                        let quiet = if on { Color32::WHITE } else { colors().quiet };
                        let url = shorten(&known.url, 200);
                        let url = if known.open {
                            format!("Switch to this tab \u{2022} {url}")
                        } else {
                            url
                        };
                        let url = RichText::new(url).small().color(quiet);
                        let row = Button::selectable(
                            on,
                            (
                                theme::icon(sign, 12.0).color(quiet),
                                shorten(title, 70),
                                url,
                            ),
                        )
                        .truncate()
                        .min_size(vec2(width, 0.0));
                        if ui.add(row).clicked() {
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

    fn find_box(&mut self, ui: &mut Ui, page: egui::Rect) {
        let shown = opening(ui.ctx(), "find shown", self.find.is_some());
        let Some(find) = &mut *self.find else { return };
        let mut close = false;
        Area::new(Id::new("find"))
            .order(Order::Foreground)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(page.right_top() + vec2(-16.0, 16.0 * shown - 8.0))
            .constrain_to(ui.ctx().content_rect())
            .show(ui.ctx(), |ui| {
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

    /// The menu of a right click on a page. It is drawn by Aegis, not by the page.
    fn page_menu(&mut self, ui: &mut Ui) {
        let Some(menu) = self.menu else { return };
        let info = menu.control.element_info();
        let (link, image) = (info.link_url.clone(), info.image_url.clone());
        let (back, forward) = self
            .view()
            .map_or((false, false), |t| (t.can_go_back(), t.can_go_forward()));
        let mut chosen = None;
        let area = Area::new(Id::new("page menu"))
            .order(Order::Foreground)
            .fixed_pos(menu.at)
            .constrain_to(ui.ctx().content_rect());
        area.show(ui.ctx(), |ui| {
            Frame::menu(ui.style()).show(ui, |ui| {
                egui::containers::menu::menu_style(ui.style_mut());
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
                    (true, Action::Find),
                    (true, Action::SiteXray),
                    (true, Action::Developer),
                ] {
                    let command = COMMANDS.iter().find(|c| c.action == action);
                    let scope = Scope {
                        preset: self.preset,
                        keeps_data: self.cell.keeps_data(),
                        developer: self.settings.developer,
                    };
                    if let Some(command) = command.filter(|c| c.is_available(scope)) {
                        let keys = keys_for(action, shortcuts);
                        offer(ui, on, command.title, keys, Do::Run(action));
                    }
                }
            });
        });
        self.actions.extend(chosen);
    }

    fn bookmarks_bar(&mut self, ui: &mut Ui) {
        ui.spacing_mut().button_padding = vec2(8.0, 2.0);
        ui.spacing_mut().interact_size.y = 24.0;
        let engine = self.engine;
        engine.with_profile(|p| {
            if p.bookmarks.is_empty() {
                ui.weak("Pages you bookmark appear here.");
                return;
            }
            egui::ScrollArea::horizontal()
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        // More would not fit on any screen.
                        for mark in p.bookmarks.iter().take(60) {
                            let row = Button::new(shorten(&mark.title, 24))
                                .fill(Color32::TRANSPARENT)
                                .stroke(egui::Stroke::NONE);
                            let button = ui.add(row).on_hover_text(shorten(&mark.url, 200));
                            if button.clicked() {
                                self.actions.push(Do::Go(mark.url.clone()));
                            } else if button.middle_clicked() {
                                self.actions.push(Do::Open(mark.url.clone(), true));
                            }
                        }
                    });
                });
        });
    }

    /// Shown in place of an empty tab that the user opened. It is not a page, and no
    /// page can put anything here.
    pub fn start_page(&mut self, ui: &mut Ui) {
        let c = colors();
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 0.0, c.base);
        let ready: Vec<_> = PRESETS.iter().filter(|p| p.blocked.is_none()).collect();
        let wide = (area.width() - 48.0).min(760.0);
        let columns = if wide >= 640.0 { ready.len() } else { 2 };
        let tile = vec2((wide - 12.0 * (columns - 1) as f32) / columns as f32, 104.0);
        let remembers = self.cell.keeps_data();
        let (recent, marks) = self.engine.with_profile(|p| {
            let recent = if remembers && self.settings.start_recent {
                p.history.recent(6)
            } else {
                Vec::new()
            };
            let marks: Vec<_> = if remembers && self.settings.start_bookmarks {
                p.bookmarks.iter().take(6).cloned().collect()
            } else {
                Vec::new()
            };
            (recent, marks)
        });
        type Rows = Vec<(String, String)>;
        let marks: Rows = marks.into_iter().map(|m| (m.title, m.url)).collect();
        let recent = recent.into_iter().map(|f| (f.name().to_owned(), f.url));
        let mut lists = vec![
            ("Bookmarks", Action::Bookmarks, marks),
            ("Visited lately", Action::History, recent.collect()),
        ];
        lists.retain(|(_, _, rows)| !rows.is_empty());
        let full = !lists.is_empty() && self.settings.start_presets;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
            ui.vertical_centered(|ui| {
                let above = if full { 340.0 } else { 260.0 };
                ui.add_space((area.height() * 0.5 - above).max(16.0));
                let (mark, _) = ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
                theme::logo(ui.painter(), mark);
                ui.label(RichText::new("Aegis").heading().size(26.0));
                ui.add_space(4.0);
                // The address bar is the one place to type in, so this only leads there.
                let search = Button::new((
                    theme::icon(icon::SEARCH, 14.0).color(c.quiet),
                    RichText::new(hint(self.preset, &self.settings)).color(c.quiet),
                ))
                .fill(ui.visuals().panel_fill)
                .corner_radius(9.0)
                .right_text("")
                .min_size(vec2(wide.min(560.0), 42.0));
                if ui.add(search).clicked() {
                    self.actions.push(Do::Run(Action::Address));
                }
                ui.add_space(12.0);
                if self.settings.start_presets {
                    let height = (tile.y + 12.0) * ready.len().div_ceil(columns) as f32;
                    ui.allocate_ui(vec2(wide, height), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for preset in ready {
                                self.preset_tile(ui, preset, tile);
                            }
                        });
                    });
                }
                if !lists.is_empty() {
                    let beside = wide >= 560.0 && lists.len() == 2;
                    let width = if beside { (wide - 12.0) / 2.0 } else { wide };
                    let rows = |list: &Rows| 40.0 + 32.0 * list.len() as f32;
                    let heights = lists.iter().map(|(_, _, list)| rows(list));
                    let height = if beside {
                        heights.fold(0.0, f32::max)
                    } else {
                        heights.map(|h| h + 12.0).sum()
                    };
                    // Their headings stand side by side, however long each list is.
                    let beside = Layout::left_to_right(Align::Min).with_main_wrap(true);
                    ui.allocate_ui(vec2(wide, height), |ui| {
                        ui.with_layout(beside, |ui| {
                            for (title, action, rows) in &lists {
                                let size = vec2(width, 0.0);
                                ui.allocate_ui_with_layout(
                                    size,
                                    Layout::top_down(Align::Min),
                                    |ui| self.start_list(ui, width, title, *action, rows),
                                );
                            }
                        });
                    });
                }
                ui.add_space(4.0);
                let maker = format!(
                    "Aegis {} preview by Kavryn. Created by Ishan Munday.",
                    update::VERSION
                );
                ui.weak(RichText::new(maker).small());
                ui.add_space(12.0);
            });
        });
    }

    fn start_list(
        &mut self,
        ui: &mut Ui,
        width: f32,
        title: &str,
        all: Action,
        rows: &[(String, String)],
    ) {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.spacing_mut().interact_size.y = 28.0;
        ui.horizontal(|ui| {
            ui.strong(title);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let more = Button::new(RichText::new("See all").small()).frame(false);
                if ui.add(more).clicked() {
                    self.actions.push(Do::Run(all));
                }
            });
        });
        for (name, url) in rows {
            let button = Button::new((
                theme::icon(icon::GLOBE, 12.0).color(colors().quiet),
                shorten(name, 90),
            ))
            .frame_when_inactive(false)
            .truncate()
            .right_text("")
            .min_size(vec2(width, 30.0));
            let button = ui.add(button).on_hover_text(shorten(url, 200));
            if button.clicked() {
                self.actions.push(Do::Go(url.clone()));
            } else if button.middle_clicked() {
                self.actions.push(Do::Open(url.clone(), true));
            }
        }
    }

    fn preset_tile(&mut self, ui: &mut Ui, preset: &'static Preset, size: egui::Vec2) {
        let c = colors();
        let here = self.cell == Cell::main(preset);
        let (icon, about) = match preset.name {
            "guarded" => (icon::SHIELD, "Refuses unencrypted pages"),
            "banking" => (icon::BANK, "Kept apart, without modules"),
            "research_tor" => (icon::ROUTE, "Hides your IP address"),
            _ => (icon::GLOBE, "For everyday pages"),
        };
        let (area, button) = ui.allocate_exact_size(size, Sense::click());
        let about = if here { "This window" } else { about };
        let name = format!("{}: {about}", preset.label);
        name_it(&button, WidgetType::Button, true, &name);
        let over = ui
            .ctx()
            .animate_bool(button.id, button.hovered() || button.has_focus());
        let edge = c.overlay.lerp_to_gamma(c.accent, over);
        ui.painter().rect(
            area,
            9.0,
            c.surface.lerp_to_gamma(c.raised, over),
            theme::line(edge),
            StrokeKind::Inside,
        );
        let mut line = area.shrink(14.0);
        for (text, height) in [
            (theme::icon(icon, 20.0).color(c.accent), 30.0),
            (RichText::new(preset.label).strong(), 24.0),
            (RichText::new(about).small().color(c.quiet), 20.0),
        ] {
            write_in(ui, line, Layout::top_down(Align::Min), text);
            line.min.y += height;
        }
        let text = if here {
            "What this preset protects"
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

    /// The downloads of this session, until the user puts them away.
    fn downloads(&mut self, ui: &mut Ui) {
        let records: Vec<Record> = self.engine.with_profile(|p| {
            let shown = |r: &&Record| self.shown_downloads.contains(&r.id);
            p.downloads.iter().rev().filter(shown).cloned().collect()
        });
        egui::ScrollArea::vertical()
            .max_height(150.0)
            .min_scrolled_height(150.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for record in &records {
                    self.download_line(ui, record, true);
                }
            });
    }

    /// One download with what can be done about it.
    pub fn download_line(&mut self, ui: &mut Ui, record: &Record, in_bar: bool) {
        ui.push_id(("download", record.id), |ui| {
            // As high as its text, not as the space that is left.
            let size = vec2(ui.available_width(), ui.spacing().interact_size.y.max(38.0));
            ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
                let running = record.state == State::Running;
                if !running {
                    let (sign, name) = if in_bar {
                        (icon::CLOSE, "Put away")
                    } else {
                        (icon::DELETE, "Remove from this list")
                    };
                    if icon_button(ui, true, sign, name).clicked() {
                        self.actions.push(if in_bar {
                            Do::PutAway(record.id)
                        } else {
                            Do::Forget(record.id)
                        });
                    }
                }
                match &record.state {
                    State::Running => {
                        if ui.button("Cancel").clicked() {
                            self.actions.push(Do::Cancel(record.id));
                        }
                    }
                    State::Failed(_) => {
                        if ui.button("Try again").clicked() {
                            self.actions.push(Do::Retry(record.id));
                        }
                    }
                    State::Held => {
                        if ui.button("Keep anyway").clicked() {
                            self.actions.push(Do::Keep(record.id));
                        }
                    }
                    State::Saved => {
                        if ui.button("Show in folder").clicked() {
                            self.actions.push(Do::ShowFile(record.path.clone()));
                        }
                    }
                }
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let name = shorten(&record.name, 80);
                    let site = url::Url::parse(&record.url).ok().and_then(|u| site_of(&u));
                    let from = site.map_or(String::new(), |s| format!(" from {s}"));
                    match &record.state {
                        State::Held => ui.colored_label(
                            ui.visuals().warn_fg_color,
                            format!("Held back: {name}"),
                        ),
                        State::Saved if in_bar => ui.label(format!("Saved {name}")),
                        _ => ui.label(name),
                    };
                    let about = match &record.state {
                        State::Running => {
                            let progress = self.engine.progress(record.id);
                            let (done, total) = progress.map_or((0, 0), |p| {
                                let read =
                                    |n: &std::sync::atomic::AtomicU64| n.load(Ordering::Relaxed);
                                (read(&p.done), read(&p.total))
                            });
                            // The worker does not wake the window for every piece.
                            ui.ctx()
                                .request_repaint_after(std::time::Duration::from_millis(250));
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
                        State::Failed(_) => ui.visuals().error_fg_color,
                        _ => colors().quiet,
                    };
                    let label = ui.label(RichText::new(about).small().color(color));
                    if !record.sha256.is_empty() {
                        label.on_hover_text(format!("SHA-256 {}", record.sha256));
                    }
                    for flag in &record.flags {
                        ui.label(RichText::new(format!("- {flag}.")).small());
                    }
                });
            });
        });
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
    fn things_glide_to_their_place_and_then_rest() {
        let ctx = egui::Context::default();
        let mut time = 0.0;
        let mut frame = |moving: bool, goal: f32| {
            ctx.all_styles_mut(|s| s.animation_time = if moving { 0.12 } else { 0.0 });
            time += 1.0 / 60.0;
            let input = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            let mut now = 0.0;
            let output = ctx.run_ui(input, |ui| {
                now = glide(ui.ctx(), Id::new("a"), 0.0, goal);
            });
            let next = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            (now, next.is_zero())
        };
        // A new style or a first frame asks for one more frame by itself.
        for _ in 0..5 {
            assert_eq!(frame(true, 0.0).0, 0.0);
        }
        let mut before = 0.0;
        let mut frames = 0;
        while before < 100.0 {
            let (now, again) = frame(true, 100.0);
            assert!(now > before && now <= 100.0, "{before} to {now}");
            assert!(again || now == 100.0, "stopped at {now}");
            (before, frames) = (now, frames + 1);
        }
        assert!((10..=30).contains(&frames), "{frames} frames");
        // The goal may change on the way.
        let half = (0..4).map(|_| frame(true, 0.0).0).last().unwrap();
        assert!(half > 5.0 && half < 95.0 && frame(true, 100.0).0 > half);
        assert_eq!(frame(false, 40.0).0, 40.0);
        for _ in 0..30 {
            frame(true, 40.0);
        }
        assert!(!frame(true, 40.0).1, "it must not draw while nothing moves");
    }
}
