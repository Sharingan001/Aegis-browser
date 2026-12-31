//! The tabs above the page, in the place of a title bar, what they share with those of `column`,
//! and the list of all tabs.

use egui::{
    Align, Color32, Direction, Id, Layout, Popup, PopupCloseBehavior, RichText, Sense, StrokeKind,
    Ui, WidgetInfo, WidgetType, vec2,
};

use super::view::{ROOM, View};
use super::widgets::{
    caption, from_right, icon_button, menu_row, name_it, row, search_field, write_in,
};
use super::{Do, Page, Tab, motion, shorten};
use crate::palette::Action;
use crate::settings::TabWidth;
use crate::shortcuts::keys_for;
use crate::theme::{self, colors, icon, size};

/// How wide a pinned tab is.
const PINNED: f32 = 44.0;
const NARROWEST: f32 = 88.0;
/// The space above and below a tab, which lies free in the frame of the window.
const ABOVE: f32 = 4.0;
/// The space between two tabs.
const BETWEEN: f32 = 4.0;
/// How far tabs that do not fit fade at the ends of the row.
const FADE: f32 = 28.0;

pub(super) const TAB_LIST: &str = "list of tabs";

pub(super) fn tab_id(tab: &Tab) -> Id {
    Id::new(("tab", tab.id))
}

pub(super) fn tab_label(tab: &Tab) -> String {
    tab.title().unwrap_or_else(|| "New tab".into())
}

/// What is said about a tab while the pointer rests on it.
pub(super) fn about(tab: &Tab, label: String) -> String {
    if tab.sleeping.is_some() {
        format!("{label}\nIt rests, and loads when you open it.")
    } else {
        label
    }
}

/// Brings the tab in front into sight, until it stands still at this `place` among the others.
/// Not after that, so that the user can still scroll away from it.
pub(super) fn keep_in_sight(tab: &egui::Response, place: Option<f32>, changes: bool) {
    let last = Id::new("place of the tab in front");
    let now = (tab.id, place);
    let before: Option<(Id, Option<f32>)> = tab.ctx.data(|d| d.get_temp(last));
    if changes || before != Some(now) {
        tab.scroll_to_me(None);
        tab.ctx.data_mut(|d| d.insert_temp(last, now));
    }
}

/// A tab as it was drawn last. It stays a moment after it is closed.
#[derive(Clone)]
struct Drawn {
    id: Id,
    label: String,
    /// From the corner of all tabs.
    place: egui::Rect,
}

/// Minimize, maximize or close: as large as Windows draws them, and square but for the corner of
/// the card.
fn window_button(ui: &mut Ui, icon: char, name: &str, round: u8) -> egui::Response {
    let (area, button) = ui.allocate_exact_size(vec2(46.0, ui.available_height()), Sense::click());
    name_it(&button, WidgetType::Button, true, name);
    let over = motion::state(ui.ctx(), button.id, button.hovered());
    let closes = icon == icon::CLOSE;
    let color = if closes {
        Color32::from_rgb(0xc4, 0x2b, 0x1c)
    } else {
        colors().overlay
    };
    let corners = egui::CornerRadius {
        ne: round,
        ..egui::CornerRadius::ZERO
    };
    let painter = ui.painter();
    painter.rect_filled(area, corners, color.gamma_multiply(over));
    if button.has_focus() {
        let edge = theme::line(colors().accent);
        painter.rect_stroke(area, corners, edge, StrokeKind::Inside);
    }
    let middle = Layout::centered_and_justified(Direction::TopDown);
    let mut text = theme::icon(icon, 10.0);
    if closes && button.hovered() {
        text = text.color(Color32::WHITE);
    }
    write_in(ui, area, middle, text);
    button.on_hover_text(name)
}

impl View<'_> {
    /// Lets the user take hold of the window where nothing else is.
    pub fn moves_window(&mut self, ui: &Ui, area: egui::Rect, name: &str) {
        // Not for the keyboard or a screen reader, which have the buttons beside it.
        let empty = ui.interact(area, Id::new(name), Sense::CLICK | Sense::DRAG);
        if empty.double_clicked() {
            self.actions.push(Do::Maximize);
        } else if empty.drag_started_by(egui::PointerButton::Primary) {
            self.actions.push(Do::Move);
        }
    }

    /// Close, maximize and minimize, from the right. `round` is the corner that they lie in.
    pub fn window_buttons(&mut self, ui: &mut Ui, round: u8) {
        ui.spacing_mut().item_spacing.x = 0.0;
        if window_button(ui, icon::CLOSE, "Close (Alt+F4)", round).clicked() {
            self.actions.push(Do::Run(Action::Quit));
        }
        let (icon, name) = if self.maximized {
            (icon::RESTORE, "Restore")
        } else {
            (icon::MAXIMIZE, "Maximize")
        };
        if window_button(ui, icon, name, 0).clicked() {
            self.actions.push(Do::Maximize);
        }
        if window_button(ui, icon::MINIMIZE, "Minimize", 0).clicked() {
            self.actions.push(Do::Minimize);
        }
    }

    /// The tabs in the place of a title bar.
    pub fn tabs(&mut self, ui: &mut Ui) {
        self.moves_window(ui, ui.max_rect(), "title bar");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            self.window_buttons(ui, 0);
            ui.add_space(6.0);
            self.tab_list(ui);
            // Always leaves a place to take hold of the window.
            ui.add_space(24.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                // The mark stands above the icons of the sidebar.
                ui.add_space((size::RAIL - 22.0) / 2.0);
                let (area, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                theme::logo(ui.painter(), area);
                ui.add_space((size::RAIL - 22.0) / 2.0);
                // Pages cannot see this name, so they cannot imitate it. In a small window, the tabs
                // need the room, and the address and the light tell the kind of the window.
                let small = ui.ctx().content_rect().width() < ROOM;
                let kind = (self.is_marked() && !small).then_some(self.preset.label);
                if let Some(name) = self.cell.name().or(kind) {
                    let text = RichText::new(name).font(theme::strong(13.0));
                    let text = text.color(colors().text);
                    ui.add(egui::Label::new(text).selectable(false))
                        .on_hover_text(format!("All tabs here belong to {name}"));
                    ui.add_space(14.0);
                }
                let space = (ui.available_width() - 40.0).max(0.0);
                let pins = self.tabs.iter().filter(|t| t.pinned).count();
                let others = (self.tabs.len() - pins).max(1) as f32;
                let widest = match self.settings.tab_width {
                    TabWidth::Narrow => 150.0,
                    TabWidth::Standard => 220.0,
                    TabWidth::Wide => 300.0,
                };
                let width = (space - PINNED * pins as f32) / others;
                let width = width.clamp(NARROWEST, widest);
                let row = egui::ScrollArea::horizontal()
                    .max_width(space)
                    .scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| self.tab_row(ui, width));
                let (seen, before) = (row.inner_rect, row.state.offset.x);
                let after = row.content_size.x - seen.width() - before;
                for (hidden, at_left) in [(before, true), (after, false)] {
                    let mut end = seen;
                    if at_left {
                        end.max.x = seen.min.x + FADE;
                    } else {
                        end.min.x = seen.max.x - FADE;
                    }
                    let much = (hidden / FADE).clamp(0.0, 1.0);
                    if much > 0.0 {
                        theme::fade(
                            ui.painter(),
                            end,
                            colors().base.gamma_multiply(much),
                            at_left,
                        );
                    }
                }
                ui.add_space(4.0);
                let name = self.named("New tab", Action::NewTab);
                if icon_button(ui, true, icon::ADD, &name).clicked() {
                    self.actions.push(Do::Run(Action::NewTab));
                }
            });
        });
    }

    /// New tabs grow, the others glide to their places, a dragged one follows the pointer,
    /// and a closed one shrinks while the others take its place.
    fn tab_row(&mut self, ui: &mut Ui, width: f32) {
        let ctx = ui.ctx().clone();
        let count = self.tabs.len();
        let pins = self.tabs.iter().filter(|t| t.pinned).count();
        let whole = PINNED * pins as f32 + width * (count - pins) as f32;
        let id = Id::new("tab row");
        // Right after the start, everything is in its place at once.
        let first = motion::place(&ctx, id).is_none();
        let space = vec2(motion::glide(&ctx, id, whole, whole), size::TITLE_BAR);
        let (row, _) = ui.allocate_exact_size(space, Sense::hover());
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
            let wide = motion::glide(&ctx, id.with("width"), wide, width);
            let mut x = motion::glide(&ctx, id.with("x"), at, goal);
            edge = x + wide;
            let grab: Option<f32> = ctx.data(|d| d.get_temp(id.with("grab")));
            if let (true, Some(grab), Some(pointer)) =
                (ctx.is_being_dragged(id), grab, ctx.pointer_interact_pos())
            {
                dragged = Some(index);
                let last = start + width * (among - 1) as f32;
                x = (pointer.x - grab - row.min.x).clamp(start, last);
                motion::put(&ctx, id.with("x"), x);
                let to = from + ((x - start + width / 2.0) / width) as usize;
                if to != index {
                    self.actions.push(Do::MoveTab(index, to));
                }
            }
            let place = row.min + vec2(x, 0.0);
            places.push(egui::Rect::from_min_size(
                place,
                vec2(wide, size::TITLE_BAR),
            ));
        }
        self.closing_tabs(ui, row.min, &places, false);
        // What lies behind the tab in front glides to the next one.
        if let Some(front) = places.get(self.active) {
            let id = id.with("front");
            let (x, held) = (front.x_range(), dragged == Some(self.active));
            let goal = egui::Rangef::new(x.min - row.min.x, x.max - row.min.x);
            if held {
                motion::hold(&ctx, id, goal);
            }
            let at = motion::follow(&ctx, id, goal);
            let across = egui::Rangef::new(row.min.x + at.min, row.min.x + at.max - BETWEEN);
            let mut area = egui::Rect::from_x_y_ranges(across, front.y_range());
            area = area.shrink2(vec2(0.0, ABOVE));
            if area.is_positive() {
                ui.painter().rect_filled(area, size::ROUND, colors().raised);
                self.pages.places.front = area.intersect(ui.clip_rect());
            }
        }
        // The dragged one comes last, so that it lies above the others.
        for index in (0..count).filter(|i| Some(*i) != dragged).chain(dragged) {
            let width = if index < pins { PINNED } else { width };
            self.one_tab(ui, index, places[index], width, Some(index) == dragged);
        }
    }

    /// Draws tabs that are gone, until nothing is left of them. They shrink in the direction in
    /// which the tabs follow each other.
    pub(super) fn closing_tabs(
        &self,
        ui: &Ui,
        corner: egui::Pos2,
        places: &[egui::Rect],
        down: bool,
    ) {
        let ctx = ui.ctx();
        let (before, gone) = (Id::new("tabs before"), Id::new("tabs gone"));
        let now = self.tabs.iter().zip(places).map(|(tab, place)| Drawn {
            id: tab_id(tab),
            label: tab_label(tab),
            place: place.translate(-corner.to_vec2()),
        });
        let now: Vec<Drawn> = now.collect();
        let last: Vec<Drawn> = ctx.data(|d| d.get_temp(before)).unwrap_or_default();
        let mut leaving: Vec<Drawn> = ctx.data(|d| d.get_temp(gone)).unwrap_or_default();
        let closed = |old: &Drawn| now.iter().all(|tab| tab.id != old.id);
        leaving.extend(last.into_iter().filter(closed));
        for tab in &leaving {
            let mut area = tab.place.translate(corner.to_vec2());
            if !down {
                area = area.shrink2(vec2(0.0, ABOVE));
            }
            let whole = if down { area.height() } else { area.width() };
            let size = motion::glide(ctx, tab.id.with("leaving"), whole, 0.0);
            if down {
                area.max.y = area.min.y + size;
            } else {
                area.max.x = area.min.x + size;
            }
            let left = size / whole.max(1.0);
            let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
            painter.rect_filled(area, size::ROUND, colors().surface.gamma_multiply(left));
            painter.text(
                area.left_center() + vec2(39.0, 0.0),
                egui::Align2::LEFT_CENTER,
                shorten(&tab.label, 40),
                egui::FontId::proportional(13.0),
                colors().quiet.gamma_multiply(left),
            );
        }
        leaving.retain(|tab| {
            motion::place(ctx, tab.id.with("leaving")).is_some_and(|size| size > 0.0)
        });
        ctx.data_mut(|d| {
            d.insert_temp(gone, leaving);
            d.insert_temp(before, now);
        });
    }

    /// Draws a tab in `area`, which is on its way to being `width` wide.
    fn one_tab(
        &mut self,
        ui: &mut Ui,
        index: usize,
        mut area: egui::Rect,
        width: f32,
        dragged: bool,
    ) {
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
        area.min.y += ABOVE;
        area.max.y -= ABOVE;
        area.max.x = (area.max.x - BETWEEN).max(left);
        let id = tab_id(tab);
        // At the edge of the screen, the tab is found without looking.
        let mut reach = area;
        if self.maximized {
            reach.min.y -= ABOVE;
        }
        let button = ui.interact(reach, id, Sense::click_and_drag());
        // What does not fit yet is cut off, not squeezed.
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(area));
        ui.shrink_clip_rect(area);
        button.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, active, &label));
        let front = motion::state(ui.ctx(), id.with("front"), active);
        let over = motion::state(ui.ctx(), id.with("over"), button.contains_pointer());
        // A dragged one covers the others.
        let fill = if dragged {
            c.raised
        } else {
            c.surface.gamma_multiply(over * (1.0 - front))
        };
        let edge = match (button.has_focus(), dragged) {
            (true, _) => c.accent,
            (_, true) => c.edge,
            _ => Color32::TRANSPARENT,
        };
        let edge = theme::line(edge);
        ui.painter()
            .rect(area, size::ROUND, fill, edge, StrokeKind::Inside);
        // A thin line between two tabs that lie in the back.
        if !active && index + 1 != self.active && index + 1 < self.tabs.len() {
            let line = egui::Rangef::new(area.center().y - 8.0, area.center().y + 8.0);
            let color = c.overlay.gamma_multiply(1.0 - over);
            ui.painter()
                .vline(area.max.x - 0.5, line, theme::line(color));
        }
        if !pinned {
            area.max.x = area.max.x.max(left + width - BETWEEN);
        }
        let mut inside = area.shrink2(vec2(10.0, 0.0));
        // The cross comes when it is needed. Until then, the name has its room.
        if active || over > 0.0 {
            inside.max.x -= 20.0;
        }
        let middle = if pinned {
            left + (width - BETWEEN) / 2.0
        } else {
            inside.min.x + 8.0
        };
        let mark =
            egui::Rect::from_center_size(egui::pos2(middle, inside.center().y), vec2(17.0, 17.0));
        let color = c.quiet.lerp_to_gamma(c.text, front.max(over));
        self.tab_sign(ui, index, mark, color);
        let mut closed = button.middle_clicked();
        // A pinned tab is closed with the keys or its menu, so not by mistake.
        if !pinned {
            inside.min.x += 25.0;
            let text = RichText::new(shorten(&label, 80)).size(13.0).color(color);
            write_in(ui, inside, Layout::left_to_right(Align::Center), text);
            let end = egui::pos2(area.max.x - 17.0, area.center().y);
            closed |= self.tab_cross(ui, id, end, &label, color, front.max(over));
        }
        if active {
            let place = motion::place(ui.ctx(), id.with("x"));
            keep_in_sight(&button, place, front < 1.0 || !settled);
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
        button.context_menu(|ui| self.tab_menu(ui, index));
        // While a menu is open, a name beside it would only be in the way.
        if !Popup::is_any_open(ui.ctx()) && !button.dragged() {
            button.on_hover_text(about(tab, label));
        }
    }

    pub fn tab_menu(&mut self, ui: &mut Ui, index: usize) {
        ui.set_width(270.0);
        let tab = &self.tabs[index];
        let (pinned, bare) = (tab.pinned, tab.page().is_some());
        let site = tab.address().is_some();
        let count = self.tabs.len();
        let rest = if self.tabs_above(ui.ctx()) {
            "Close tabs to the right"
        } else {
            "Close tabs below"
        };
        let keys = |action| keys_for(action, &self.settings.shortcuts);
        let mut offer = |ui: &mut Ui, on, text, keys, does: Do| {
            if menu_row(ui, on, text, keys) {
                self.actions.push(does);
                ui.close();
            }
        };
        let (new, undo) = (Action::NewTab, Action::ReopenTab);
        offer(ui, true, "New tab", keys(new), Do::Run(new));
        let reload = keys(Action::Reload);
        offer(ui, !bare, "Reload", reload, Do::Reload(index));
        let twin = keys(Action::DuplicateTab);
        offer(ui, !bare, "Duplicate", twin, Do::Duplicate(index));
        let pin = if pinned { "Unpin tab" } else { "Pin tab" };
        let keys_of_pin = keys(Action::PinTab);
        offer(ui, !bare || pinned, pin, keys_of_pin, Do::Pin(index));
        let address = tab.address().unwrap_or_default();
        offer(ui, site, "Copy address", "", Do::Copy(address));
        ui.separator();
        let close = keys(Action::CloseTab);
        offer(ui, true, "Close", close, Do::Close(index));
        let others = Do::CloseOthers(index, 0);
        offer(ui, count > 1, "Close other tabs", "", others);
        let right = Do::CloseOthers(index, index);
        let more = index + 1 < count;
        offer(ui, more, rest, "", right);
        let on = !self.closed.is_empty();
        offer(ui, on, "Reopen closed tab", keys(undo), Do::Run(undo));
    }

    /// Every tab in a list, for when there are more than fit beside each other.
    pub fn tab_list(&mut self, ui: &mut Ui) {
        let name = self.named("List all tabs", Action::TabList);
        let button = icon_button(ui, true, icon::DOWN, &name);
        let id = Id::new(TAB_LIST);
        let fresh = !Popup::is_id_open(ui.ctx(), id);
        let shown = motion::open(ui.ctx(), TAB_LIST, !fresh);
        if button.clicked() {
            *self.page_has_keys = false;
        }
        if fresh {
            self.pages.tab_search.clear();
            self.pages.focus_tabs = true;
        }
        Popup::from_toggle_button_response(&button)
            .id(id)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .gap(6.0 * shown - 4.0)
            .show(|ui| {
                ui.multiply_opacity(shown.max(0.05));
                ui.set_width(340.0);
                let (text, focus) = (&mut self.pages.tab_search, &mut self.pages.focus_tabs);
                search_field(ui, text, focus, "Search your tabs", 400.0);
                ui.add_space(4.0);
                let highest = (ui.ctx().content_rect().height() - 160.0).min(460.0);
                egui::ScrollArea::vertical()
                    .max_height(highest)
                    .min_scrolled_height(highest)
                    .show(ui, |ui| {
                        motion::cascade(ui, TAB_LIST, (), motion::RISE, |ui| {
                            self.tab_list_rows(ui)
                        });
                    });
            });
    }

    fn tab_list_rows(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let search = self.pages.tab_search.to_lowercase();
        let wanted = |title: &str, address: &str| {
            let text = format!("{title} {address}").to_lowercase();
            search.split_whitespace().all(|word| text.contains(word))
        };
        let mut any = false;
        let mut chosen = None;
        for (index, tab) in self.tabs.iter().enumerate() {
            let (label, address) = (tab_label(tab), tab.address().unwrap_or_default());
            if !wanted(&label, &address) {
                continue;
            }
            any = true;
            let sign = tab.page().map_or(icon::GLOBE, Page::icon);
            from_right(ui, 30.0, |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let close = icon_button(ui, true, icon::CLOSE, &format!("Close {label}"));
                if close.clicked() {
                    self.actions.push(Do::Close(index));
                }
                let on = index == self.active;
                let space = ui.available_size();
                if row(ui, on, Some(sign), &label, "", space).clicked() {
                    chosen = Some(Do::Show(index));
                }
            });
        }
        let closed: Vec<_> = self.closed.iter().enumerate().rev().take(15).collect();
        let closed = closed.into_iter().filter(|(_, t)| wanted(&t.title, &t.url));
        let mut closed = closed.peekable();
        if closed.peek().is_some() {
            any = true;
            caption(ui, "Closed lately");
        }
        for (index, tab) in closed {
            let space = vec2(ui.available_width(), 30.0);
            let line = row(ui, false, Some(icon::HISTORY), &tab.title, "", space);
            if line.on_hover_text(shorten(&tab.url, 200)).clicked() {
                chosen = Some(Do::Reopen(index));
            }
        }
        if !any {
            ui.weak("No tab has these words.");
        }
        if let Some(does) = chosen {
            self.actions.push(does);
            ui.close();
        }
    }
}
