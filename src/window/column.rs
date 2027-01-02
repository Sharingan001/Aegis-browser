//! The column beside the page: pinned tabs as tiles, all others below each other, and at its foot
//! the ways to the lists of `side`, which take the place of the tabs. Without names it is as
//! narrow as its icons. In small windows, and if the user wants it, `tabs` puts the tabs above.

use egui::emath::lerp;
use egui::{
    Align, Align2, Color32, FontId, Id, Layout, Pos2, Rangef, Rect, RichText, Sense, StrokeKind,
    Ui, UiBuilder, WidgetInfo, WidgetType, vec2,
};

use super::side::Side;
use super::tabs::{about, keep_in_sight, tab_id, tab_label};
use super::view::View;
use super::widgets::{Chosen, chosen_color, icon_button, icon_choice, name_it, write_in};
use super::{Do, Page, motion, shorten};
use crate::palette::Action;
use crate::theme::{self, colors, icon, size};

/// How high a tab is, and how far the next one is below it.
const TALL: f32 = 36.0;
const STEP: f32 = 40.0;
/// Tiles of pinned tabs, beside each other and in the narrow column.
const ACROSS: usize = 4;
const TILE: egui::Vec2 = vec2(51.5, 42.0);
const TILE_SMALL: egui::Vec2 = vec2(40.0, 36.0);
const GAP: f32 = 6.0;
/// Between the edge of the window and what is in the column.
const EDGE: f32 = 10.0;
/// How far the icons at its foot are from each other in the narrow column.
const ICONS: f32 = 34.0;
/// A lower column without names shows only the way to the settings at its foot.
const LOW: f32 = 600.0;

/// The place of a pinned tab, without names or with them.
fn tile(index: usize, shown: f32) -> Rect {
    let small = vec2(0.0, (TILE_SMALL.y + GAP) * index as f32);
    let (across, down) = ((index % ACROSS) as f32, (index / ACROSS) as f32);
    let large = vec2((TILE.x + GAP) * across, (TILE.y + GAP) * down);
    let corner = small.to_pos2().lerp(large.to_pos2(), shown);
    Rect::from_min_size(corner, lerp(TILE_SMALL..=TILE, shown))
}

/// Which place a dragged tile is over, of so many.
fn tile_at(at: egui::Vec2, shown: f32, count: usize) -> usize {
    let far = |index: &usize| tile(*index, shown).min.to_vec2() - at;
    let near = (0..count).min_by(|a, b| far(a).length_sq().total_cmp(&far(b).length_sq()));
    near.unwrap_or(0)
}

/// The light beside the tab in front.
pub(super) fn lit_bar(painter: &egui::Painter, tab: Rect) {
    let middle = tab.left_center() + vec2(1.25, 0.0);
    let bar = Rect::from_center_size(middle, vec2(2.5, 16.0));
    let around = Rect::from_center_size(middle, vec2(34.0, 38.0));
    theme::glow(painter, around, colors().light, 0.34);
    painter.rect_filled(bar, 1.25, colors().light);
}

/// Room for one icon, which lies in its middle.
fn centered(name: &str, place: Rect) -> UiBuilder {
    let layout = Layout::top_down(Align::Center);
    UiBuilder::new()
        .id_salt(name)
        .max_rect(place)
        .layout(layout)
}

/// How high the tiles of so many pinned tabs are together.
fn tiles(count: usize, small: bool) -> f32 {
    match (count, small) {
        (0, _) => 0.0,
        (_, true) => (TILE_SMALL.y + GAP) * count as f32 + 8.0,
        (_, false) => (TILE.y + GAP) * count.div_ceil(ACROSS) as f32 + 8.0,
    }
}

impl View<'_> {
    /// Makes room for the column. Returns where it is.
    pub fn column_room(&mut self, ui: &mut Ui) -> Rect {
        let list = self.open_list().is_some();
        if list {
            self.pages.side.last.clone_from(&self.settings.sidebar);
        }
        let wide = list || !self.settings.small_column;
        let shown = motion::slide(ui.ctx(), "column", wide);
        let whole = size::COLUMN - size::COLUMN_SMALL;
        let more = whole * shown;
        let mut area = ui.available_rect_before_wrap();
        area.max.x = area.min.x + size::COLUMN_SMALL + more;
        egui::Panel::left("column")
            .frame(egui::Frame::NONE)
            .show_separator_line(false)
            .resizable(false)
            .exact_size(area.width())
            .show_inside(ui, |_| {});
        let side = &mut self.pages.side;
        (side.shown, side.room) = (shown, more);
        side.goal = if wide { whole } else { 0.0 };
        area
    }

    pub fn column(&mut self, ui: &mut Ui, area: Rect) {
        let shown = self.pages.side.shown;
        let ui = &mut ui.new_child(UiBuilder::new().id(Id::new("column")).max_rect(area));
        ui.set_clip_rect(area);
        self.moves_window(ui, area, "column back");
        let mut inside = area.shrink2(vec2(EDGE, 0.0));
        inside.min.y += size::FRAME;
        inside.max.y -= EDGE;
        let head = self.column_head(ui, inside, shown);
        let foot = self.column_foot(ui, inside, shown);
        let middle = Rect::from_x_y_ranges(inside.x_range(), Rangef::new(head + 8.0, foot - 8.0));
        if !middle.is_positive() {
            return;
        }
        let mut room = ui.new_child(UiBuilder::new().id_salt("middle").max_rect(middle));
        room.set_clip_rect(Rect::from_x_y_ranges(area.x_range(), middle.y_range()));
        if let Some((side, title)) = self.open_list() {
            // It is always as wide as it will be, so that nothing in it is laid out anew.
            let width = size::COLUMN - 2.0 * EDGE;
            let place = Rect::from_min_size(middle.min, vec2(width, middle.height()));
            let mut room = room.new_child(UiBuilder::new().id_salt(title).max_rect(place));
            self.side_list(&mut room, side, title);
        } else {
            egui::ScrollArea::vertical()
                .id_salt("tabs")
                .auto_shrink([false, false])
                // The space below the tabs moves the window.
                .scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(&mut room, |ui| self.column_tabs(ui, shown));
        }
    }

    /// The mark, the name of a window that is not the ordinary one, and what changes the column.
    /// Returns where it ends.
    fn column_head(&mut self, ui: &mut Ui, area: Rect, shown: f32) -> f32 {
        let c = colors();
        let line = area.min.y + 20.0;
        let right = lerp(area.center().x..=area.right() - 16.0, shown);
        // It is gone before the icons come to its place.
        let seen = ((shown - 0.55) / 0.45).max(0.0);
        if seen > 0.0 {
            let ui = &mut ui.new_child(UiBuilder::new().id_salt("mark").max_rect(area));
            ui.multiply_opacity(seen);
            let mark =
                Rect::from_center_size(Pos2::new(area.left() + 17.0, line), vec2(24.0, 24.0));
            theme::logo(ui.painter(), mark);
            // Pages cannot see this name, so they cannot imitate it.
            if self.is_marked() {
                let name = self.cell.name().unwrap_or(self.preset.label).to_owned();
                let mut place = mark.translate(vec2(34.0, 0.0));
                place.max.x = area.left() + size::COLUMN - 2.0 * EDGE - 72.0;
                let text = RichText::new(&name).font(theme::strong(13.0)).color(c.text);
                write_in(ui, place, Layout::left_to_right(Align::Center), text);
                let about = ui.interact(place, Id::new("name of the window"), Sense::hover());
                about.on_hover_text(format!("All tabs here belong to {name}"));
            }
        }
        let wide = !self.settings.small_column || self.open_list().is_some();
        let button = |ui: &mut Ui, at: Pos2, salt: &str| {
            let place = Rect::from_center_size(at, vec2(32.0, 30.0));
            ui.new_child(centered(salt, place))
        };
        let name = if wide {
            "Show only icons"
        } else {
            "Show the names of the tabs"
        };
        let name = self.named(name, Action::Sidebar);
        let ui_fold = &mut button(ui, Pos2::new(right, line), "fold");
        if icon_button(ui_fold, true, icon::SIDEBAR, &name).clicked() {
            self.actions.push(Do::Fold(wide));
        }
        let below = Pos2::new(right, line + ICONS);
        let at = below.lerp(Pos2::new(right - ICONS, line), shown);
        self.tab_list(&mut button(ui, at, "all tabs"));
        area.min.y + 40.0 + ICONS * (1.0 - shown)
    }

    /// The ways to the lists and the settings. Returns where it begins.
    fn column_foot(&mut self, ui: &mut Ui, area: Rect, shown: f32) -> f32 {
        // Closed tabs are in the list of all tabs, too.
        let sides: Vec<_> = self
            .sides()
            .filter(|(side, ..)| *side != Side::Closed)
            .collect();
        let count = sides.len() + 1;
        let low = area.height() < LOW;
        let line = area.max.y - 16.0;
        let far = (size::COLUMN - 2.0 * EDGE - 32.0) / (count - 1) as f32;
        let place = |index: usize| {
            let below = if low { 0 } else { count - 1 - index };
            let small = Pos2::new(area.left() + 20.0, line - ICONS * below as f32);
            let large = Pos2::new(area.left() + 16.0 + far * index as f32, line);
            Rect::from_center_size(small.lerp(large, shown), vec2(32.0, 30.0))
        };
        let ui = &mut ui.new_child(UiBuilder::new().id_salt("foot").max_rect(area));
        let mut chosen = Chosen::new(ui, Id::new("open list"));
        for (index, (_, id, sign, title)) in sides.into_iter().enumerate() {
            let seen = if low { shown } else { 1.0 };
            if seen < 0.5 {
                continue;
            }
            let on = self.settings.sidebar == id;
            let ui = &mut ui.new_child(centered(id, place(index)));
            ui.multiply_opacity(seen);
            let button = icon_choice(ui, on, sign, title);
            chosen.see(on, button.rect);
            if button.clicked() {
                let next = if on { "" } else { id };
                self.actions.push(Do::Side(next.into()));
            }
        }
        chosen.draw(ui, chosen_color());
        self.gear(&mut ui.new_child(centered("gear", place(count - 1))));
        let lines = if low { 1 } else { count };
        area.max.y - lerp(ICONS * lines as f32..=ICONS, shown)
    }

    /// New tabs grow, the others glide to their places, a dragged one follows the pointer, and a
    /// closed one shrinks while the others take its place.
    fn column_tabs(&mut self, ui: &mut Ui, shown: f32) {
        let ctx = ui.ctx().clone();
        let count = self.tabs.len();
        let pins = self.tabs.iter().filter(|t| t.pinned).count();
        let id = Id::new("tab column");
        // Right after the start, everything is in its place at once.
        let first = motion::place(&ctx, id).is_none();
        let new = f32::from(u8::from(!self.on_start_page()));
        let whole = STEP * ((count - pins) as f32 + new);
        let whole = motion::glide(&ctx, id, whole, whole);
        let above = |small| {
            let goal = tiles(pins, small);
            motion::glide(&ctx, id.with(("tiles", small)), goal, goal)
        };
        let above = lerp(above(true)..=above(false), shown);
        let space = vec2(ui.available_width(), above + whole);
        let (all, _) = ui.allocate_exact_size(space, Sense::hover());
        let from = all.min + vec2(0.0, above);
        let mut dragged = None;
        let mut edge = 0.0;
        let mut places = Vec::new();
        for index in 0..count {
            let id = tab_id(&self.tabs[index]).with("column");
            let grab: Option<egui::Vec2> = ctx.data(|d| d.get_temp(id.with("grab")));
            let held = ctx.is_being_dragged(tab_id(&self.tabs[index]));
            let held = grab.filter(|_| held).zip(ctx.pointer_interact_pos());
            if index < pins {
                let goal = tile(index, shown);
                let glide = |name, goal| motion::glide(&ctx, id.with(name), goal, goal);
                let (x, y) = (glide("x", goal.min.x), glide("y", goal.min.y));
                let mut at = vec2(x, y);
                if let Some((grab, pointer)) = held {
                    dragged = Some(index);
                    at = pointer - grab - all.min;
                    motion::put(&ctx, id.with("x"), at.x);
                    motion::put(&ctx, id.with("y"), at.y);
                    let to = tile_at(at, shown, pins);
                    if to != index {
                        self.actions.push(Do::MoveTab(index, to));
                    }
                } else if shown > 0.0 && shown < 1.0 {
                    // The whole column moves. It must not trail behind.
                    at = goal.min.to_vec2();
                    motion::put(&ctx, id.with("x"), at.x);
                    motion::put(&ctx, id.with("y"), at.y);
                }
                places.push(Rect::from_min_size(all.min + at, goal.size()));
                continue;
            }
            let goal = STEP * (index - pins) as f32;
            let (at, high) = if first { (goal, STEP) } else { (edge, 0.0) };
            let high = motion::glide(&ctx, id.with("high"), high, STEP);
            let mut y = motion::glide(&ctx, id.with("down"), at, goal);
            edge = y + high;
            if let Some((grab, pointer)) = held {
                dragged = Some(index);
                let last = STEP * (count - pins - 1) as f32;
                y = (pointer.y - grab.y - from.y).clamp(0.0, last);
                motion::put(&ctx, id.with("down"), y);
                let to = pins + ((y + STEP / 2.0) / STEP) as usize;
                if to != index {
                    self.actions.push(Do::MoveTab(index, to));
                }
            }
            let size = vec2(all.width(), (high - (STEP - TALL)).max(0.0));
            places.push(Rect::from_min_size(from + vec2(0.0, y), size));
        }
        self.closing_tabs(ui, all.min, &places, true);
        let c = colors();
        for place in &places[..pins] {
            let fill = c.raised.gamma_multiply(0.75);
            ui.painter().rect_filled(*place, size::ROUND, fill);
        }
        // What lies behind the tab in front glides to the next one.
        if let Some(front) = places.get(self.active) {
            let (x, y) = (id.with("front x"), id.with("front y"));
            let goal = front.translate(-all.min.to_vec2());
            if dragged == Some(self.active) || (shown > 0.0 && shown < 1.0) {
                motion::hold(&ctx, x, goal.x_range());
                motion::hold(&ctx, y, goal.y_range());
            }
            let across = motion::follow(&ctx, x, goal.x_range());
            let along = motion::follow(&ctx, y, goal.y_range());
            let place = Rect::from_x_y_ranges(across, along).translate(all.min.to_vec2());
            if place.is_positive() {
                ui.painter().rect_filled(place, size::ROUND, c.raised);
                lit_bar(ui.painter(), place);
            }
        }
        // The dragged one comes last, so that it lies above the others.
        for index in (0..count).filter(|i| Some(*i) != dragged).chain(dragged) {
            self.column_tab(ui, index, places[index], shown, Some(index) == dragged);
        }
        if new > 0.0 {
            let goal = STEP * (count - pins) as f32;
            let y = motion::glide(&ctx, id.with("new"), goal, goal);
            let place = Rect::from_min_size(from + vec2(0.0, y), vec2(all.width(), TALL));
            self.new_tab_row(ui, place, shown);
        } else {
            motion::put(&ctx, id.with("new"), STEP * (count - pins) as f32);
        }
    }

    /// The row below the last tab. It takes the place of an empty tab in front, which is new
    /// already.
    fn new_tab_row(&mut self, ui: &mut Ui, area: Rect, shown: f32) {
        let c = colors();
        let button = ui.interact(area, Id::new("new tab"), Sense::click());
        let name = self.named("New tab", Action::NewTab);
        name_it(&button, WidgetType::Button, true, &name);
        let over = button.hovered() || button.has_focus();
        let over = motion::state(ui.ctx(), button.id, over);
        let held = button.is_pointer_button_down_on();
        let held = motion::state(ui.ctx(), button.id.with("held"), held);
        let first = motion::next(ui);
        let edge = if button.has_focus() {
            c.accent
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect(
            area,
            size::ROUND,
            c.raised.gamma_multiply(0.75 * over),
            theme::line(edge),
            StrokeKind::Inside,
        );
        let color = c.quiet.lerp_to_gamma(c.text, over);
        let middle = area.center().y;
        let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        painter.text(
            Pos2::new(area.left() + 20.0, middle),
            Align2::CENTER_CENTER,
            icon::ADD,
            theme::icons(13.0),
            color,
        );
        painter.text(
            Pos2::new(area.left() + 39.0, middle),
            Align2::LEFT_CENTER,
            "New tab",
            FontId::proportional(13.5),
            color.gamma_multiply(shown),
        );
        painter.text(
            Pos2::new(area.right() - 11.0, middle),
            Align2::RIGHT_CENTER,
            self.keys(Action::NewTab),
            FontId::proportional(11.5),
            c.quiet.gamma_multiply(0.85 * shown),
        );
        motion::press(ui, first, area, held);
        if button.clicked() {
            self.actions.push(Do::Run(Action::NewTab));
        }
        if shown < 1.0 {
            button.on_hover_text(name);
        }
    }

    fn column_tab(&mut self, ui: &mut Ui, index: usize, area: Rect, shown: f32, dragged: bool) {
        let c = colors();
        let tab = &self.tabs[index];
        let active = index == self.active;
        let pinned = tab.pinned;
        let label = if pinned {
            format!("{}, pinned", tab_label(tab))
        } else {
            tab_label(tab)
        };
        let id = tab_id(tab);
        // What does not fit yet is cut off, not squeezed.
        let ui = &mut ui.new_child(UiBuilder::new().id_salt(id).max_rect(area));
        ui.shrink_clip_rect(area);
        let button = ui.interact(area, id, Sense::click_and_drag());
        button.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, active, &label));
        let front = motion::state(ui.ctx(), id.with("front"), active);
        let over = motion::state(ui.ctx(), id.with("over"), button.contains_pointer());
        // A dragged one covers the others.
        let fill = if dragged {
            c.raised
        } else {
            c.raised.gamma_multiply(0.75 * over * (1.0 - front))
        };
        let edge = match (button.has_focus(), dragged) {
            (true, _) => c.accent,
            (_, true) => c.edge,
            _ => Color32::TRANSPARENT,
        };
        ui.painter().rect(
            area,
            size::ROUND,
            fill,
            theme::line(edge),
            StrokeKind::Inside,
        );
        let color = c.quiet.lerp_to_gamma(c.text, front.max(over));
        let middle = if pinned {
            area.center()
        } else {
            Pos2::new(area.left() + 20.0, area.top() + TALL / 2.0)
        };
        let sign = Rect::from_center_size(middle, vec2(17.0, 17.0));
        self.tab_sign(ui, index, sign, color);
        let mut closed = button.middle_clicked();
        // A pinned tab is closed with the keys or its menu, so not by mistake. Without names there
        // is no room for a cross.
        if !pinned && shown > 0.0 {
            let mut text = Rect::from_min_size(area.min, vec2(area.width(), TALL));
            text.min.x += 39.0;
            text.max.x -= if active || over > 0.0 { 34.0 } else { 10.0 };
            let words = RichText::new(shorten(&label, 80)).size(13.5);
            let words = words.color(color.gamma_multiply(shown));
            write_in(ui, text, Layout::left_to_right(Align::Center), words);
            if shown > 0.5 {
                let end = Pos2::new(area.right() - 18.0, middle.y);
                let seen = front.max(over) * shown;
                closed |= self.tab_cross(ui, id, end, &label, color, seen);
            }
        }
        if active {
            let place = motion::place(ui.ctx(), id.with("column").with("down"));
            keep_in_sight(&button, place, front < 1.0);
        }
        if button.drag_started()
            && let Some(at) = ui.input(|i| i.pointer.press_origin())
        {
            let grab = id.with("column").with("grab");
            ui.data_mut(|d| d.insert_temp(grab, at - area.min));
        }
        if closed {
            self.actions.push(Do::Close(index));
        } else if button.clicked() || (button.drag_started() && !active) {
            self.actions.push(Do::Show(index));
        }
        button.context_menu(|ui| self.tab_menu(ui, index));
        // While a menu is open, a name beside it would only be in the way.
        if !egui::Popup::is_any_open(ui.ctx()) && !button.dragged() {
            button.on_hover_text(about(tab, label));
        }
    }

    /// The picture of a site, the sign of one of Aegis's own pages, or that it loads.
    pub fn tab_sign(&self, ui: &mut Ui, index: usize, area: Rect, color: Color32) {
        let c = colors();
        let tab = &self.tabs[index];
        let loading = tab.page().is_none() && self.engine.is_loading(&tab.view);
        if loading && motion::is_on(ui.ctx()) {
            let spinner = egui::Spinner::new().color(c.light);
            spinner.paint_at(ui, area.shrink(1.0));
        } else if let Some(picture) = tab.icon.as_ref().filter(|_| tab.page().is_none()) {
            let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            let picture = egui::epaint::RectShape::filled(area, 4.0, Color32::WHITE)
                .with_texture(picture.id(), whole);
            ui.painter().add(picture);
        } else if tab.page() == Some(Page::Start) && self.tabs_above(ui.ctx()) {
            // The button for a new one stands beside it, and has the other sign.
            theme::logo(ui.painter(), area);
        } else {
            // An empty tab in the back is no way to a new one.
            let own = tab
                .page()
                .filter(|page| *page != Page::Start || index == self.active);
            let sign = own.map_or(icon::GLOBE, Page::icon);
            let (middle, font) = (Align2::CENTER_CENTER, theme::icons(13.0));
            ui.painter().text(area.center(), middle, sign, font, color);
        }
    }

    /// The cross that closes a tab. Returns whether it was used.
    pub fn tab_cross(
        &self,
        ui: &mut Ui,
        id: Id,
        at: Pos2,
        label: &str,
        color: Color32,
        seen: f32,
    ) -> bool {
        let place = Rect::from_center_size(at, vec2(24.0, 24.0));
        let close = ui.interact(place, id.with("close"), Sense::click());
        name_it(
            &close,
            WidgetType::Button,
            true,
            &format!("Close tab {label}"),
        );
        let on_it = close.hovered() || close.has_focus();
        let on_it = motion::state(ui.ctx(), close.id, on_it);
        let fill = colors().overlay.gamma_multiply(on_it);
        ui.painter().rect_filled(place, 6.0, fill);
        let color = color.gamma_multiply(seen.max(on_it) * (0.7 + 0.3 * on_it));
        let (middle, font) = (Align2::CENTER_CENTER, theme::icons(9.0));
        ui.painter().text(at, middle, icon::CLOSE, font, color);
        close
            .on_hover_text(self.named("Close tab", Action::CloseTab))
            .clicked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_tabs_lie_in_the_column_without_touching() {
        for shown in [0.0, 1.0] {
            let width = if shown == 0.0 {
                size::COLUMN_SMALL
            } else {
                size::COLUMN
            };
            let width = width - 2.0 * EDGE;
            for count in 0..10 {
                let all: Vec<_> = (0..count).map(|index| tile(index, shown)).collect();
                for (index, place) in all.iter().enumerate() {
                    assert!(
                        place.min.x >= 0.0 && place.max.x <= width + 0.1,
                        "{place:?}"
                    );
                    assert!(place.max.y <= tiles(count, shown == 0.0), "{place:?}");
                    let others = all[..index].iter().all(|o| !o.intersects(*place));
                    assert!(others, "{shown}: {place:?}");
                    // Dropped a little beside its place, it still goes there.
                    let near = place.min.to_vec2() + vec2(5.0, -7.0);
                    assert_eq!(tile_at(near, shown, count), index);
                }
            }
        }
        assert_eq!(tiles(0, true) + tiles(0, false), 0.0);
    }
}
