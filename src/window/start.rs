//! The start page. It is part of the interface: no site can open it or put anything here,
//! and it asks no server for anything.

use egui::{
    Align, Align2, Button, Color32, FontId, Id, Layout, Popup, Rect, RectAlign, RichText, Sense,
    StrokeKind, Ui, WidgetType, vec2,
};

use servo::WebView;

use super::bar::Field;
use super::view::View;
use super::widgets::{
    Look, caption, choice_row, faded, from_right, icon_button, icon_button_in, menu_row, name_it,
    write_in,
};
use super::{Do, Edited, Panel, motion, shorten};
use crate::bookmarks::Bookmark;
use crate::cell::Cell;
use crate::history::Found;
use crate::palette::Action;
use crate::preset::{PRESETS, Preset};
use crate::settings::Background;
use crate::system::{Local, now};
use crate::theme::{self, colors, icon, size};

/// The widest that the middle column gets.
const WIDEST: f32 = 760.0;
const TILE: egui::Vec2 = vec2(96.0, 92.0);
/// The surface with the letter in a tile.
const SIGN: f32 = 44.0;
const GAP: f32 = 12.0;
/// The large field, and its corners.
const FIELD: egui::Vec2 = vec2(640.0, 58.0);
const ROUND: f32 = 18.0;
/// How high the buttons in it are.
const IN_FIELD: f32 = 34.0;
/// More would be a list, not a choice. The rest can go to the bookmarks.
pub(super) const MAX_TILES: usize = 14;
/// As many sites as the page says that were visited last, and bookmarks where they are on.
const RECENT: usize = 2;
const BOOKMARKS: usize = 6;

/// How much of the free space of the page is above greeting and field. Half would be the middle.
const HIGH: f32 = 0.42;

/// The space above the greeting. It and the field are a little above the middle of the page,
/// where the eye looks for the middle, or higher if what comes below them needs the room.
fn above(page: f32, head: f32, rest: f32) -> f32 {
    let place = (page - head) * HIGH;
    place.min(page - head - rest - 24.0).max(24.0)
}

/// What a window with this preset is for, in a few words.
fn purpose(preset: &Preset) -> &'static str {
    match preset.name {
        "guarded" => "Encrypted pages only",
        "banking" => "For your bank only",
        "research_tor" => "Hides your IP address from sites",
        _ => "For everyday pages",
    }
}

/// What Aegis says when the clock of the computer shows this hour.
fn greeting(hour: u16) -> &'static str {
    match hour {
        5..12 => "Good morning",
        12..18 => "Good afternoon",
        _ => "Good evening",
    }
}

/// A picture as large as `area`, cut at its longer side.
fn cover(area: Rect, picture: egui::Vec2) -> Rect {
    let part = (area.width() / picture.x).max(area.height() / picture.y);
    let seen = area.size() / (picture * part);
    Rect::from_center_size(egui::pos2(0.5, 0.5), seen)
}

impl View<'_> {
    pub fn start_page(&mut self, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap();
        self.start_background(ui, area);
        let wide = (area.width() - 48.0).min(WIDEST);
        let remembers = self.cell.keeps_data();
        let settings = &self.settings;
        let (recent, marks, tiles) = self.engine.with_profile(|p| {
            let on = |on: bool, count| if on && remembers { count } else { 0 };
            let marks = on(settings.start_bookmarks, BOOKMARKS);
            (
                p.history.recent_sites(on(settings.start_recent, RECENT)),
                p.bookmarks.iter().take(marks).cloned().collect::<Vec<_>>(),
                p.kept.tiles.clone(),
            )
        });
        let tab = self.view().map(WebView::id);
        let scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
        scroll.show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, 8.0);
            let id = Id::new("heights on the start page");
            let (head, rest) = ui.data(|d| d.get_temp(id)).unwrap_or((130.0, 160.0));
            ui.add_space(above(area.height(), head, rest));
            motion::cascade(ui, "page", (tab, "start"), motion::RISE, |ui| {
                ui.vertical_centered(|ui| {
                    let top = ui.cursor().min.y;
                    self.start_head(ui);
                    ui.add_space(14.0);
                    self.start_field(ui, wide);
                    let middle = ui.min_rect().max.y;
                    if !recent.is_empty() {
                        ui.add_space(8.0);
                        self.start_recent(ui, &recent, wide);
                    }
                    if self.settings.start_tiles && remembers {
                        ui.add_space(18.0);
                        self.start_tiles(ui, &tiles, wide);
                    }
                    if !marks.is_empty() {
                        ui.add_space(12.0);
                        self.start_bookmarks(ui, &marks, wide);
                    }
                    let heights = (middle - top, ui.min_rect().max.y - middle);
                    ui.data_mut(|d| d.insert_temp(id, heights));
                });
            });
            ui.add_space(24.0);
        });
        self.start_corner(ui, area);
    }

    fn start_background(&mut self, ui: &Ui, area: Rect) {
        let c = colors();
        let painter = ui.painter();
        painter.rect_filled(area, 0.0, c.page);
        match self.settings.start_background {
            Background::Plain => {}
            Background::Lines => {
                let line = theme::line(c.edge.gamma_multiply(0.45));
                let step = 48.0;
                let mut at = area.min + vec2(step, step) / 2.0;
                while at.x < area.max.x {
                    painter.vline(at.x, area.y_range(), line);
                    at.x += step;
                }
                while at.y < area.max.y {
                    painter.hline(area.x_range(), at.y, line);
                    at.y += step;
                }
            }
            Background::Picture => {
                if let Some(picture) = &self.pages.picture {
                    let seen = cover(area, picture.size_vec2());
                    painter.image(picture.id(), area, seen, Color32::WHITE);
                    // Text has to stay readable on any picture.
                    painter.rect_filled(area, 0.0, c.page.gamma_multiply(0.62));
                }
            }
        }
    }

    /// The mark and a greeting, or the time.
    fn start_head(&self, ui: &mut Ui) {
        let c = colors();
        let time = now();
        let local = Local::from(time);
        if self.settings.start_clock {
            let iso = self.settings.iso_dates;
            ui.label(RichText::new(local.time(iso)).font(theme::headline(54.0)));
            ui.label(RichText::new(local.day(iso)).color(c.quiet));
            let left = std::time::Duration::from_secs(60 - time % 60);
            ui.ctx().request_repaint_after(left);
        } else {
            // The mark and the words are one line, in the middle together.
            let words = greeting(local.hour()).to_owned();
            let words = ui
                .painter()
                .layout_no_wrap(words, theme::headline(34.0), c.text);
            let (mark, gap) = (34.0, 14.0);
            let space = vec2(mark + gap + words.size().x, words.size().y);
            let (line, all) = ui.allocate_exact_size(space, Sense::hover());
            name_it(&all, WidgetType::Label, true, words.text());
            let place = egui::pos2(line.min.x + mark / 2.0, line.center().y - 4.0);
            let place = Rect::from_center_size(place, vec2(mark, mark));
            theme::logo(ui.painter(), place);
            let corner = egui::pos2(place.max.x + gap, line.min.y);
            ui.painter().galley(corner, words, c.text);
        }
    }

    /// A field to type in. The one at the top does the same.
    fn start_field(&mut self, ui: &mut Ui, wide: f32) {
        let c = colors();
        let space = vec2(wide.min(FIELD.x), FIELD.y);
        let (area, _) = ui.allocate_exact_size(space, Sense::hover());
        // Beside the words, a click leads into the field, too.
        let around = ui.interact(area, Id::new("start field"), Sense::CLICK);
        if around.clicked() {
            self.pages.start.focus = true;
        }
        let around = around.on_hover_cursor(egui::CursorIcon::Text);
        let over = ui.rect_contains_pointer(area);
        let over = motion::state(ui.ctx(), around.id.with("over"), over);
        let typing = self.pages.start.editing;
        let typing = motion::state(ui.ctx(), around.id.with("typing"), typing);
        let mut shadow = theme::shadow();
        shadow.color = shadow.color.gamma_multiply(0.4 + 0.35 * typing);
        ui.painter().add(shadow.as_shape(area, ROUND));
        let edge = c.overlay.lerp_to_gamma(c.solid, 0.6 * over);
        ui.painter().rect(
            area,
            ROUND,
            c.surface.lerp_to_gamma(c.raised, over.max(typing)),
            theme::line(edge.lerp_to_gamma(c.accent, typing)),
            StrokeKind::Inside,
        );
        ui.painter().text(
            egui::pos2(area.min.x + 27.0, area.center().y),
            Align2::CENTER_CENTER,
            icon::SEARCH,
            theme::icons(size::ICON),
            c.quiet.lerp_to_gamma(c.accent, typing),
        );
        let mut inside = area.shrink2(vec2(11.0, 8.0));
        inside.min.x = area.min.x + 48.0;
        let layout = Layout::right_to_left(Align::Center);
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(inside).layout(layout));
        ui.spacing_mut().item_spacing.x = 0.0;
        self.start_go(ui);
        if self.settings.start_presets {
            self.start_windows(ui);
            ui.add_space(8.0);
        }
        self.type_in(ui, Field::Start, FontId::proportional(15.5));
        if self.suggestions.field == Field::Start {
            self.suggestions.below = area;
        }
    }

    /// Does what Enter does. It comes once there is something to go to.
    fn start_go(&mut self, ui: &mut Ui) {
        let some = !self.pages.start.text.trim().is_empty();
        let there = motion::open(ui.ctx(), "go", some);
        if there == 0.0 {
            return;
        }
        let (place, _) = ui.allocate_exact_size(vec2(40.0 * there, IN_FIELD), Sense::hover());
        let button = Rect::from_min_size(place.right_top() - vec2(36.0, 0.0), vec2(36.0, IN_FIELD));
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(button));
        ui.shrink_clip_rect(place.expand(1.0));
        ui.multiply_opacity(there);
        ui.spacing_mut().interact_size.y = IN_FIELD;
        let sign = theme::icon(icon::FORWARD, 13.0).color(Color32::WHITE);
        let look = Look {
            corners: 10.0,
            ..Look::filled(colors().primary)
        };
        if icon_button_in(ui, some, sign, "Go", look).clicked() {
            self.actions.push(Do::Go(self.pages.start.text.clone()));
        }
    }

    /// Which window this is, and the way to those with other protection.
    fn start_windows(&mut self, ui: &mut Ui) {
        let c = colors();
        let name = self.cell.name().unwrap_or(self.preset.label);
        let text = RichText::new(shorten(name, 24)).size(13.0).color(c.quiet);
        let sign = theme::icon(icon::DOWN, 9.0).color(c.quiet);
        let look = Look {
            corners: 10.0,
            ..Look::bare()
        };
        ui.spacing_mut().interact_size.y = IN_FIELD;
        let button = faded(ui, true, Button::new((text, sign)), look);
        let about = format!("This is a {name} window. Open another one");
        name_it(&button, WidgetType::Button, true, &about);
        let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&button));
        let shown = motion::open(ui.ctx(), "windows shown", open);
        Popup::menu(&button)
            .align(RectAlign::BOTTOM_END)
            .gap((FIELD.y - IN_FIELD) / 2.0 + 8.0 * shown)
            .show(|ui| {
                ui.multiply_opacity(shown.max(0.05));
                ui.set_width(300.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                motion::cascade(ui, "windows", (), motion::RISE, |ui| {
                    caption(ui, "Open a window");
                    ui.add_space(4.0);
                    for preset in PRESETS.iter().filter(|p| p.blocked.is_none()) {
                        self.window_row(ui, preset);
                    }
                });
            });
    }

    /// One of these windows, and what it is for.
    fn window_row(&mut self, ui: &mut Ui, preset: &'static Preset) {
        let c = colors();
        let here = self.cell == Cell::main(preset);
        let about = purpose(preset);
        let first = motion::next(ui);
        let space = vec2(ui.available_width(), 48.0);
        let (area, button) = ui.allocate_exact_size(space, Sense::click());
        let does = if here {
            "This window"
        } else {
            "Opens another window"
        };
        let name = format!("{}: {about}. {does}.", preset.label);
        name_it(&button, WidgetType::Button, true, &name);
        let over = button.hovered() || button.has_focus();
        let over = motion::state(ui.ctx(), button.id, over);
        let held = button.is_pointer_button_down_on();
        let held = motion::state(ui.ctx(), button.id.with("held"), held);
        let edge = if button.has_focus() {
            c.accent
        } else {
            Color32::TRANSPARENT
        };
        let painter = ui.painter();
        painter.rect(
            area,
            size::ROUND,
            c.overlay.gamma_multiply(0.75 * over),
            theme::line(edge),
            StrokeKind::Inside,
        );
        let color = if here { c.accent } else { c.quiet };
        let middle = area.left_center() + vec2(20.0, 0.0);
        theme::window_sign(painter, middle, preset.name, color);
        let left = area.left_center() + vec2(43.0, 0.0);
        for (down, text, font, color) in [
            (-9.0, preset.label, FontId::proportional(13.5), c.text),
            (9.0, about, FontId::proportional(12.0), c.quiet),
        ] {
            let at = left + vec2(0.0, down);
            painter.text(at, Align2::LEFT_CENTER, text, font, color);
        }
        if here {
            let at = area.right_center() - vec2(18.0, 0.0);
            let font = theme::icons(size::ICON_SMALL);
            painter.text(at, Align2::CENTER_CENTER, icon::CHECK, font, c.accent);
        }
        motion::press(ui, first, area, held);
        if button.clicked() {
            self.actions.push(if here {
                Do::Run(Action::Posture)
            } else {
                Do::OpenCell(Cell::main(preset).id())
            });
            ui.close();
        }
    }

    /// The last sites, by their names. Titles of pages say more than others should read here.
    fn start_recent(&mut self, ui: &mut Ui, sites: &[Found], wide: f32) {
        let c = colors();
        let (pad, sign, gap, high) = (10.0, 20.0, 8.0, 32.0);
        let write = |text: String, size: f32| {
            let font = FontId::proportional(size);
            ui.painter().layout_no_wrap(text, font, c.quiet)
        };
        let label = write("Last visited".into(), 12.0);
        let most = if wide < 420.0 { 16 } else { 30 };
        let names: Vec<_> = sites
            .iter()
            .map(|site| write(shorten(&site.host(), most), 13.0))
            .collect();
        let width = |name: &egui::Galley| pad + sign + gap + name.size().x + pad;
        // A narrow page has no room for what it says before them.
        let sum: f32 = names.iter().map(|n| width(n) + 4.0).sum();
        let before = label.size().x + 6.0;
        let before = if before + sum > wide { 0.0 } else { before };
        let (line, _) = ui.allocate_exact_size(vec2(before + sum - 4.0, high), Sense::hover());
        let middle = line.center().y;
        if before > 0.0 {
            let corner = egui::pos2(line.min.x, middle - label.size().y / 2.0);
            ui.painter().galley(corner, label, c.quiet);
        }
        let mut left = line.min.x + before;
        for (index, (site, name)) in sites.iter().zip(names).enumerate() {
            let space = vec2(width(&name), high);
            let area = Rect::from_min_size(egui::pos2(left, line.min.y), space);
            left += space.x + 4.0;
            let button = ui.interact(area, Id::new(("last visited", index)), Sense::click());
            let said = format!("Last visited: {}", site.host());
            name_it(&button, WidgetType::Button, true, &said);
            let over = button.hovered() || button.has_focus();
            let over = motion::state(ui.ctx(), button.id, over);
            let held = button.is_pointer_button_down_on();
            let held = motion::state(ui.ctx(), button.id.with("held"), held);
            let edge = if button.has_focus() {
                c.accent
            } else {
                Color32::TRANSPARENT
            };
            let first = motion::next(ui);
            ui.painter().rect(
                area,
                size::ROUND,
                c.overlay.gamma_multiply(0.75 * over),
                theme::line(edge),
                StrokeKind::Inside,
            );
            let place = egui::pos2(area.min.x + pad, middle - sign / 2.0);
            let place = Rect::from_min_size(place, vec2(sign, sign));
            let color = c.quiet.lerp_to_gamma(c.text, over);
            letter(ui, place, &site.host(), 11.0, color, over);
            let corner = egui::pos2(place.max.x + gap, middle - name.size().y / 2.0);
            ui.painter()
                .galley_with_override_text_color(corner, name, color);
            motion::press(ui, first, area, held);
            if button.clicked() {
                self.actions.push(Do::Go(site.url.clone()));
            } else if button.middle_clicked() {
                self.actions.push(Do::Open(site.url.clone(), true));
            }
            button.on_hover_text(shorten(&site.url, 200));
        }
    }

    /// The user's own places, and a way to add one.
    fn start_tiles(&mut self, ui: &mut Ui, tiles: &[Bookmark], wide: f32) {
        let more = usize::from(tiles.len() < MAX_TILES);
        let all = tiles.len() + more;
        let columns = (((wide + GAP) / (TILE.x + GAP)) as usize)
            .clamp(1, 7)
            .min(all);
        let lines = all.div_ceil(columns);
        let space = vec2(
            (TILE.x + GAP) * columns as f32 - GAP,
            (TILE.y + GAP) * lines as f32 - GAP,
        );
        let (area, _) = ui.allocate_exact_size(space, Sense::hover());
        for index in 0..all {
            let place = vec2((index % columns) as f32, (index / columns) as f32);
            let corner = area.min + place * (TILE + vec2(GAP, GAP));
            self.one_tile(ui, Rect::from_min_size(corner, TILE), tiles, index);
        }
    }

    fn one_tile(&mut self, ui: &mut Ui, area: Rect, tiles: &[Bookmark], index: usize) {
        let c = colors();
        let tile = tiles.get(index);
        let title = tile.map_or("Add a shortcut", |t| t.title.as_str());
        let button = ui.interact(area, Id::new(("tile", index)), Sense::click());
        name_it(&button, WidgetType::Button, true, title);
        let over = button.hovered() || button.has_focus();
        let over = motion::state(ui.ctx(), button.id, over);
        let painter = ui.painter();
        painter.rect_filled(area, size::ROUND_LARGE, c.surface.gamma_multiply(over));
        if button.has_focus() {
            let edge = theme::line(c.accent);
            painter.rect_stroke(area, size::ROUND_LARGE, edge, StrokeKind::Inside);
        }
        // It rises a little to meet the pointer.
        let middle = area.center_top() + vec2(0.0, 10.0 + SIGN / 2.0 - 2.0 * over);
        let sign = Rect::from_center_size(middle, vec2(SIGN, SIGN));
        match tile {
            Some(tile) => letter(ui, sign, &tile.title, 17.0, c.text, over),
            None => {
                surface(ui, sign, over);
                let (middle, font) = (Align2::CENTER_CENTER, theme::icons(15.0));
                ui.painter()
                    .text(sign.center(), middle, icon::ADD, font, c.quiet);
            }
        }
        let mut below = area;
        below.min.y = area.min.y + 10.0 + SIGN + 6.0;
        let text = RichText::new(shorten(title, 40)).size(12.0);
        let color = c.quiet.lerp_to_gamma(c.text, over);
        let layout = Layout::top_down(Align::Center);
        let below = below.shrink2(vec2(4.0, 0.0));
        write_in(ui, below, layout, text.color(color));
        let Some(tile) = tile else {
            if button.clicked() {
                self.actions.push(Do::Ask(Box::new(Panel::Edit {
                    what: Edited::Tile(None),
                    title: String::new(),
                    url: String::new(),
                    folder: String::new(),
                })));
            }
            return;
        };
        if button.clicked() {
            self.actions.push(Do::Go(tile.url.clone()));
        } else if button.middle_clicked() {
            self.actions.push(Do::Open(tile.url.clone(), true));
        }
        let count = tiles.len();
        button.context_menu(|ui| {
            ui.set_width(200.0);
            for (can, text, does) in [
                (true, "Open in new tab", Do::Open(tile.url.clone(), true)),
                (true, "Change...", edit_tile(index, tile)),
                (
                    index > 0,
                    "Move left",
                    Do::MoveTile(index, index.wrapping_sub(1)),
                ),
                (
                    index + 1 < count,
                    "Move right",
                    Do::MoveTile(index, index + 1),
                ),
                (true, "Remove", Do::EditTile(Some(index), None)),
            ] {
                if menu_row(ui, can, text, "") {
                    self.actions.push(does);
                    ui.close();
                }
            }
        });
        button.on_hover_text(shorten(&tile.url, 200));
    }

    fn start_bookmarks(&mut self, ui: &mut Ui, marks: &[Bookmark], wide: f32) {
        let width = wide.min(FIELD.x);
        let space = vec2(width, 34.0 + 32.0 * marks.len() as f32);
        let (area, _) = ui.allocate_exact_size(space, Sense::hover());
        let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt("marks").max_rect(area));
        ui.spacing_mut().item_spacing.y = 2.0;
        from_right(ui, 30.0, |ui| {
            let more = Button::new(RichText::new("See all").small().color(colors().quiet));
            let more = faded(ui, true, more, Look::bare());
            name_it(&more, WidgetType::Button, true, "See all: Bookmarks");
            if more.clicked() {
                self.actions.push(Do::Run(Action::Bookmarks));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add_space(8.0);
                ui.label(RichText::new("Bookmarks").font(theme::strong(13.0)));
            });
        });
        for mark in marks {
            let space = vec2(width, 30.0);
            let line = choice_row(ui, false, icon::STAR, &mark.title, "", space);
            let line = line.on_hover_text(shorten(&mark.url, 200));
            if line.clicked() {
                self.actions.push(Do::Go(mark.url.clone()));
            } else if line.middle_clicked() {
                self.actions.push(Do::Open(mark.url.clone(), true));
            }
        }
    }

    /// The way to the settings of this page, in its lower corner.
    fn start_corner(&mut self, ui: &mut Ui, area: Rect) {
        let place = Rect::from_min_size(area.max - vec2(48.0, 46.0), vec2(36.0, 34.0));
        let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt("corner").max_rect(place));
        if icon_button(ui, true, icon::EDIT, "Customize the start page").clicked() {
            self.actions.push(Do::Section(super::pages::Section::Start));
        }
    }
}

/// The surface behind the sign of a place.
fn surface(ui: &Ui, area: Rect, over: f32) {
    let c = colors();
    ui.painter().rect(
        area,
        area.width() * 0.27,
        c.surface.lerp_to_gamma(c.raised, over),
        theme::line(c.edge.lerp_to_gamma(c.overlay, over)),
        StrokeKind::Inside,
    );
}

/// The first letter of a name, as the sign of a place. Aegis asks no site for a picture.
fn letter(ui: &Ui, area: Rect, name: &str, size: f32, color: Color32, over: f32) {
    surface(ui, area, over);
    let name = name.trim_start_matches("www.");
    let letter = name.chars().find(|c| c.is_alphanumeric());
    let letter = letter.unwrap_or('#').to_uppercase().to_string();
    let (middle, font) = (Align2::CENTER_CENTER, theme::strong(size));
    ui.painter()
        .text(area.center(), middle, letter, font, color);
}

pub(super) fn edit_tile(index: usize, tile: &Bookmark) -> Do {
    Do::Ask(Box::new(Panel::Edit {
        what: Edited::Tile(Some(index)),
        title: tile.title.clone(),
        url: tile.url.clone(),
        folder: String::new(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hour_has_a_greeting() {
        for (hour, says) in [
            (0, "Good evening"),
            (5, "Good morning"),
            (11, "Good morning"),
            (12, "Good afternoon"),
            (17, "Good afternoon"),
            (18, "Good evening"),
        ] {
            assert_eq!(greeting(hour), says, "{hour}");
        }
    }

    #[test]
    fn greeting_and_field_are_a_little_above_the_middle() {
        for (page, head, rest) in [
            (730.0, 130.0, 160.0),
            (900.0, 150.0, 40.0),
            (600.0, 130.0, 150.0),
        ] {
            let middle = above(page, head, rest) + head / 2.0;
            assert!((0.42..0.48).contains(&(middle / page)), "{page}: {middle}");
        }
        // Where that would push the rest out of sight, they go up, but never out of the page.
        let top = above(600.0, 130.0, 380.0);
        assert!(top < 235.0 && top + 130.0 + 380.0 <= 600.0, "{top}");
        assert_eq!(above(200.0, 130.0, 380.0), 24.0);
    }

    #[test]
    fn a_picture_fills_the_page_without_being_stretched() {
        let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 500.0));
        for picture in [
            vec2(4000.0, 3000.0),
            vec2(300.0, 900.0),
            vec2(1000.0, 500.0),
        ] {
            let seen = cover(area, picture);
            assert!(seen.width() <= 1.001 && seen.height() <= 1.001, "{seen:?}");
            assert!(seen.width() > 0.999 || seen.height() > 0.999, "{seen:?}");
            let ratio = (seen.width() * picture.x) / (seen.height() * picture.y);
            assert!((ratio - 2.0).abs() < 0.01, "{ratio}");
        }
    }
}
