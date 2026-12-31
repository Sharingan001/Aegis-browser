//! The tabs, in the place of a title bar, and the list of all tabs.

use egui::{
    Align, Color32, Direction, Id, Layout, Popup, PopupCloseBehavior, RichText, Sense, StrokeKind,
    Ui, WidgetInfo, WidgetType, vec2,
};

use super::view::View;
use super::widgets::{
    caption, from_right, icon_button, menu_row, name_it, row, search_field, white, write_in,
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
const ABOVE: f32 = 5.0;
/// The space between two tabs.
const BETWEEN: f32 = 4.0;

pub(super) const TAB_LIST: &str = "list of tabs";

fn tab_id(tab: &Tab) -> Id {
    Id::new(("tab", tab.view.id()))
}

pub(super) fn tab_label(tab: &Tab) -> String {
    tab.title().unwrap_or_else(|| "New tab".into())
}

/// A tab as it was drawn last. It stays a moment after it is closed.
#[derive(Clone)]
struct Drawn {
    id: Id,
    label: String,
    x: f32,
    width: f32,
}

/// Minimize, maximize or close: as large as Windows draws them, and square.
fn window_button(ui: &mut Ui, icon: char, name: &str) -> egui::Response {
    let (area, button) = ui.allocate_exact_size(vec2(46.0, ui.available_height()), Sense::click());
    name_it(&button, WidgetType::Button, true, name);
    let over = motion::state(ui.ctx(), button.id, button.hovered());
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

impl View<'_> {
    /// Its empty part moves the window.
    pub fn tabs(&mut self, ui: &mut Ui) {
        // Not for the keyboard or a screen reader, which have the buttons beside it.
        let sense = Sense::CLICK | Sense::DRAG;
        let empty = ui.interact(ui.max_rect(), Id::new("title bar"), sense);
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
                // The mark stands above the icons of the sidebar.
                ui.add_space((size::RAIL - 20.0) / 2.0);
                let (area, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                theme::logo(ui.painter(), area);
                ui.add_space((size::RAIL - 20.0) / 2.0);
                // Pages cannot see this name, so they cannot imitate it.
                if let Some(name) = self.cell.name() {
                    let mark = white(name).background_color(self.accent());
                    ui.add(egui::Label::new(mark).selectable(false))
                        .on_hover_text("All tabs here belong to this Cell");
                    ui.add_space(10.0);
                }
                let space = (ui.available_width() - 76.0).max(0.0);
                let pins = self.tabs.iter().filter(|t| t.pinned).count();
                let others = (self.tabs.len() - pins).max(1) as f32;
                let widest = match self.settings.tab_width {
                    TabWidth::Narrow => 150.0,
                    TabWidth::Standard => 220.0,
                    TabWidth::Wide => 300.0,
                };
                let width = (space - PINNED * pins as f32) / others;
                let width = width.clamp(NARROWEST, widest);
                egui::ScrollArea::horizontal()
                    .max_width(space)
                    .scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| self.tab_row(ui, width));
                ui.add_space(4.0);
                let name = self.named("New tab", Action::NewTab);
                if icon_button(ui, true, icon::ADD, &name).clicked() {
                    self.actions.push(Do::Run(Action::NewTab));
                }
                self.tab_list(ui);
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
        self.closing_tabs(ui, row.min, &places);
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
            let (c, inside) = (colors(), StrokeKind::Inside);
            if area.is_positive() {
                ui.painter()
                    .rect(area, size::ROUND, c.raised, theme::line(c.edge), inside);
            }
        }
        // The dragged one comes last, so that it lies above the others.
        for index in (0..count).filter(|i| Some(*i) != dragged).chain(dragged) {
            let width = if index < pins { PINNED } else { width };
            self.one_tab(ui, index, places[index], width, Some(index) == dragged);
        }
    }

    /// Draws tabs that are gone, until nothing is left of them.
    fn closing_tabs(&self, ui: &Ui, corner: egui::Pos2, places: &[egui::Rect]) {
        let ctx = ui.ctx();
        let (before, gone) = (Id::new("tabs before"), Id::new("tabs gone"));
        let now = self.tabs.iter().zip(places).map(|(tab, place)| Drawn {
            id: tab_id(tab),
            label: tab_label(tab),
            x: place.min.x - corner.x,
            width: place.width(),
        });
        let now: Vec<Drawn> = now.collect();
        let last: Vec<Drawn> = ctx.data(|d| d.get_temp(before)).unwrap_or_default();
        let mut leaving: Vec<Drawn> = ctx.data(|d| d.get_temp(gone)).unwrap_or_default();
        let closed = |old: &Drawn| now.iter().all(|tab| tab.id != old.id);
        leaving.extend(last.into_iter().filter(closed));
        for tab in &leaving {
            let width = motion::glide(ctx, tab.id.with("leaving"), tab.width, 0.0);
            let place = corner + vec2(tab.x, ABOVE);
            let area = egui::Rect::from_min_size(place, vec2(width, size::TITLE_BAR - 2.0 * ABOVE));
            let left = width / tab.width.max(1.0);
            let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
            painter.rect_filled(area, size::ROUND, colors().surface.gamma_multiply(left));
            let text = area.left_center() + vec2(34.0, 0.0);
            painter.text(
                text,
                egui::Align2::LEFT_CENTER,
                shorten(&tab.label, 40),
                egui::FontId::proportional(13.0),
                colors().quiet.gamma_multiply(left),
            );
        }
        leaving.retain(|tab| {
            motion::place(ctx, tab.id.with("leaving")).is_some_and(|width| width > 0.0)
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
        // What does not fit yet is cut off, not squeezed.
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(area));
        ui.shrink_clip_rect(area);
        let button = ui.interact(area, id, Sense::click_and_drag());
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
        inside.max.x -= 20.0;
        let middle = if pinned {
            left + (width - BETWEEN) / 2.0
        } else {
            inside.min.x + 8.0
        };
        let mark =
            egui::Rect::from_center_size(egui::pos2(middle, inside.center().y), vec2(16.0, 16.0));
        let color = c.quiet.lerp_to_gamma(c.text, front.max(over));
        let centered = Layout::centered_and_justified(Direction::TopDown);
        let loading = tab.page().is_none() && self.engine.is_loading(&tab.view);
        if loading && motion::is_on(ui.ctx()) {
            let spinner = egui::Spinner::new().color(c.accent);
            spinner.paint_at(ui, mark.shrink(1.0));
        } else if let Some(picture) = tab.icon.as_ref().filter(|_| tab.page().is_none()) {
            let whole = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
            ui.painter()
                .image(picture.id(), mark, whole, Color32::WHITE);
        } else {
            let sign = tab.page().map_or(icon::GLOBE, Page::icon);
            let sign = theme::icon(sign, size::ICON_SMALL).color(color);
            write_in(ui, mark, centered, sign);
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
            name_it(
                &close,
                WidgetType::Button,
                true,
                &format!("Close tab {label}"),
            );
            let on_it = close.hovered() || close.has_focus();
            let on_it = motion::state(ui.ctx(), close.id, on_it);
            let fill = c.overlay.gamma_multiply(on_it);
            ui.painter().rect_filled(close.rect, 4.0, fill);
            let seen = 0.45 + 0.55 * front.max(over);
            let cross = theme::icon(icon::CLOSE, 9.0).color(color.gamma_multiply(seen));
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
        button.context_menu(|ui| self.tab_menu(ui, index));
        // While a menu is open, a name beside it would only be in the way.
        if !Popup::is_any_open(ui.ctx()) && !button.dragged() {
            button.on_hover_text(label);
        }
    }

    fn tab_menu(&mut self, ui: &mut Ui, index: usize) {
        ui.set_width(270.0);
        let tab = &self.tabs[index];
        let (pinned, bare) = (tab.pinned, tab.page().is_some());
        let site = tab.address().is_some();
        let count = self.tabs.len();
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
        offer(ui, more, "Close tabs to the right", "", right);
        let on = !self.closed.is_empty();
        offer(ui, on, "Reopen closed tab", keys(undo), Do::Run(undo));
    }

    /// Every tab in a list, for when there are more than fit beside each other.
    fn tab_list(&mut self, ui: &mut Ui) {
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
