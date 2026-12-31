//! The start page. It is part of the interface: no site can open it or put anything here,
//! and it asks no server for anything.

use egui::{
    Align, Align2, Button, Color32, Id, Layout, Rect, RichText, Sense, StrokeKind, Ui, WidgetType,
    vec2,
};

use servo::WebView;

use super::bar::hint;
use super::view::View;
use super::widgets::{icon_button, menu_row, name_it, row, write_in};
use super::{Do, Edited, Panel, motion, shorten};
use crate::bookmarks::Bookmark;
use crate::cell::Cell;
use crate::palette::Action;
use crate::preset::{PRESETS, Preset};
use crate::settings::Background;
use crate::system::{Local, now};
use crate::theme::{self, colors, icon, size};

/// The widest that the middle column gets.
const WIDEST: f32 = 760.0;
const TILE: egui::Vec2 = vec2(98.0, 102.0);
/// The surface with the letter in a tile.
const SIGN: f32 = 54.0;
const GAP: f32 = 12.0;
/// More would be a list, not a choice. The rest can go to the bookmarks.
pub(super) const MAX_TILES: usize = 14;

/// A list of pages: its name, icon and command, and the name and address of each page.
type List = (&'static str, char, Action, Vec<(String, String)>);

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
            let on = |on: bool| if on && remembers { 6 } else { 0 };
            let recent = p.history.recent(on(settings.start_recent)).into_iter();
            let marks = p.bookmarks.iter().take(on(settings.start_bookmarks));
            (
                recent
                    .map(|f| (f.name().to_owned(), f.url))
                    .collect::<Vec<_>>(),
                marks
                    .map(|m| (m.title.clone(), m.url.clone()))
                    .collect::<Vec<_>>(),
                p.kept.tiles.clone(),
            )
        });
        let mut lists = vec![
            ("Bookmarks", icon::STAR, Action::Bookmarks, marks),
            ("Visited lately", icon::HISTORY, Action::History, recent),
        ];
        lists.retain(|(.., rows)| !rows.is_empty());
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(GAP, 8.0);
                let tab = self.view().map(WebView::id);
                let below = motion::arrive(ui, "page", (tab, "start"));
                ui.vertical_centered(|ui| {
                    // A third above, so that the middle of the page looks like its middle.
                    let id = Id::new("height of the start page");
                    let height: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(420.0);
                    let above = ((area.height() - height) * 0.38).max(24.0);
                    ui.add_space(above + below);
                    let top = ui.cursor().min.y;
                    self.start_head(ui, wide);
                    if self.settings.start_tiles && remembers {
                        self.start_tiles(ui, &tiles, wide);
                    }
                    if !lists.is_empty() {
                        ui.add_space(12.0);
                        self.start_lists(ui, &lists, wide);
                    }
                    if self.settings.start_presets {
                        ui.add_space(12.0);
                        self.start_presets(ui, wide);
                    }
                    let height = ui.cursor().min.y - top;
                    ui.data_mut(|d| d.insert_temp(id, height));
                    ui.add_space(24.0);
                });
            });
        self.start_corner(ui, area);
    }

    fn start_background(&mut self, ui: &Ui, area: Rect) {
        let c = colors();
        let painter = ui.painter();
        painter.rect_filled(area, 0.0, c.page);
        match self.settings.start_background {
            Background::Glow => theme::glow(painter, area),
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

    /// The mark and a greeting, or the time, and the way to the address bar.
    fn start_head(&mut self, ui: &mut Ui, wide: f32) {
        let c = colors();
        let time = now();
        let local = Local::from(time);
        if self.settings.start_clock {
            let iso = self.settings.iso_dates;
            ui.label(RichText::new(local.time(iso)).font(theme::strong(52.0)));
            ui.label(RichText::new(local.day(iso)).color(c.quiet));
            let left = std::time::Duration::from_secs(60 - time % 60);
            ui.ctx().request_repaint_after(left);
        } else {
            let (mark, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
            theme::logo(ui.painter(), mark);
            ui.add_space(6.0);
            ui.label(RichText::new(greeting(local.hour())).font(theme::strong(32.0)));
            ui.label(RichText::new("Where would you like to go?").color(c.quiet));
        }
        ui.add_space(16.0);
        // The address bar is the one place to type in, so this only leads there.
        let words = hint(self.preset, &self.settings);
        let space = vec2(wide.min(580.0), 54.0);
        let (area, field) = ui.allocate_exact_size(space, Sense::click());
        name_it(&field, WidgetType::Button, true, &words);
        let over = field.hovered() || field.has_focus();
        let over = motion::state(ui.ctx(), field.id, over);
        let round = area.height() / 2.0;
        let shadow = ui.visuals().popup_shadow;
        ui.painter().add(shadow.as_shape(area, round));
        ui.painter().rect(
            area,
            round,
            c.surface.lerp_to_gamma(c.raised, over),
            theme::line(c.overlay.lerp_to_gamma(c.accent, over)),
            StrokeKind::Inside,
        );
        let middle = Layout::left_to_right(Align::Center);
        let mut inside = area;
        inside.min.x += 22.0;
        inside.max.x -= 58.0;
        let words = RichText::new(words).size(14.5).color(c.quiet);
        write_in(ui, inside, middle, words);
        let end = egui::pos2(area.max.x - round, area.center().y);
        let fill = c.primary.lerp_to_gamma(Color32::WHITE, 0.12 * over);
        ui.painter().circle_filled(end, 20.0, fill);
        ui.painter().text(
            end,
            Align2::CENTER_CENTER,
            icon::SEARCH,
            theme::icons(size::ICON),
            Color32::WHITE,
        );
        if field.clicked() {
            self.actions.push(Do::Run(Action::Address));
        }
        ui.add_space(16.0);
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
        painter.rect_filled(area, size::ROUND_LARGE, c.raised.gamma_multiply(0.8 * over));
        if button.has_focus() {
            let edge = theme::line(c.accent);
            painter.rect_stroke(area, size::ROUND_LARGE, edge, StrokeKind::Inside);
        }
        let middle = area.center_top() + vec2(0.0, 10.0 + SIGN / 2.0);
        let sign = Rect::from_center_size(middle, vec2(SIGN, SIGN));
        let (surface, color) = match tile {
            Some(tile) => theme::tint(&tile.title),
            None => (c.surface, c.quiet),
        };
        painter.rect(
            sign,
            16.0,
            surface,
            theme::line(c.edge.lerp_to_gamma(c.overlay, over)),
            StrokeKind::Inside,
        );
        let mut below = area;
        below.min.y = sign.max.y + 6.0;
        let text = RichText::new(shorten(title, 40)).size(12.0);
        match tile {
            Some(tile) => {
                let name = tile.title.trim_start_matches("www.");
                let letter = name.chars().find(|c| c.is_alphanumeric());
                let letter = letter.unwrap_or('#').to_uppercase().to_string();
                let middle = Align2::CENTER_CENTER;
                painter.text(sign.center(), middle, letter, theme::strong(21.0), color);
            }
            None => {
                let middle = Align2::CENTER_CENTER;
                painter.text(sign.center(), middle, icon::ADD, theme::icons(15.0), color);
            }
        }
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

    fn start_lists(&mut self, ui: &mut Ui, lists: &[List], wide: f32) {
        let beside = wide >= 560.0 && lists.len() == 2;
        let width = if beside { (wide - 24.0) / 2.0 } else { wide };
        let height = |rows: usize| 34.0 + 32.0 * rows as f32;
        let heights = lists.iter().map(|(.., rows)| height(rows.len()));
        let whole = if beside {
            heights.fold(0.0, f32::max)
        } else {
            heights.map(|h| h + GAP).sum()
        };
        let (area, _) = ui.allocate_exact_size(vec2(wide, whole), Sense::hover());
        let mut corner = area.min;
        for (title, sign, all, rows) in lists {
            let space = vec2(width, height(rows.len()));
            let place = Rect::from_min_size(corner, space);
            let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt(title).max_rect(place));
            ui.spacing_mut().item_spacing.y = 2.0;
            super::widgets::from_right(ui, 30.0, |ui| {
                let more = Button::new(RichText::new("See all").small().color(colors().quiet));
                let more = super::widgets::faded(ui, true, more, super::widgets::Look::bare());
                name_it(
                    &more,
                    WidgetType::Button,
                    true,
                    &format!("See all: {title}"),
                );
                if more.clicked() {
                    self.actions.push(Do::Run(*all));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new(*title).font(theme::strong(13.0)));
                });
            });
            for (name, url) in rows {
                let line = row(ui, false, Some(*sign), name, "", vec2(width, 30.0));
                let line = line.on_hover_text(shorten(url, 200));
                if line.clicked() {
                    self.actions.push(Do::Go(url.clone()));
                } else if line.middle_clicked() {
                    self.actions.push(Do::Open(url.clone(), true));
                }
            }
            if beside {
                corner.x += width + 24.0;
            } else {
                corner.y += space.y + GAP;
            }
        }
    }

    /// Windows with other protection.
    fn start_presets(&mut self, ui: &mut Ui, wide: f32) {
        let ready: Vec<_> = PRESETS.iter().filter(|p| p.blocked.is_none()).collect();
        // Narrower ones would cut off what they say.
        let columns = if wide >= 740.0 { ready.len() } else { 2 };
        let lines = ready.len().div_ceil(columns);
        let width = (wide - GAP * (columns - 1) as f32) / columns as f32;
        let tile = vec2(width, 64.0);
        let whole = vec2(wide, (tile.y + GAP) * lines as f32 - GAP);
        let (area, _) = ui.allocate_exact_size(whole, Sense::hover());
        for (index, preset) in ready.into_iter().enumerate() {
            let place = vec2((index % columns) as f32, (index / columns) as f32);
            let corner = area.min + place * (tile + vec2(GAP, GAP));
            self.preset_tile(ui, preset, Rect::from_min_size(corner, tile));
        }
    }

    fn preset_tile(&mut self, ui: &mut Ui, preset: &'static Preset, area: Rect) {
        let c = colors();
        let here = self.cell == Cell::main(preset);
        let (icon, about) = match preset.name {
            "guarded" => (icon::LOCK, "Encrypted pages only"),
            "banking" => (icon::BANK, "Kept apart"),
            "research_tor" => (icon::ROUTE, "Hides your IP address"),
            _ => (icon::GLOBE, "Everyday pages"),
        };
        let about = if here { "This window" } else { about };
        let button = ui.interact(area, Id::new(("preset", preset.name)), Sense::click());
        let name = format!("{}: {about}", preset.label);
        name_it(&button, WidgetType::Button, true, &name);
        let over = button.hovered() || button.has_focus();
        let over = motion::state(ui.ctx(), button.id, over);
        ui.painter().rect(
            area,
            size::ROUND_LARGE,
            c.surface.lerp_to_gamma(c.raised, over),
            theme::line(c.edge.lerp_to_gamma(c.overlay, over)),
            StrokeKind::Inside,
        );
        let color = if here { c.accent } else { c.quiet };
        let mut inside = area.shrink2(vec2(12.0, 13.0));
        let middle = egui::pos2(inside.min.x + 17.0, area.center().y);
        let sign = Rect::from_center_size(middle, vec2(34.0, 34.0));
        ui.painter().rect_filled(sign, 10.0, c.raised);
        let font = theme::icons(16.0);
        ui.painter()
            .text(middle, Align2::CENTER_CENTER, icon, font, color);
        inside.min.x += 44.0;
        for (text, height) in [
            (RichText::new(preset.label).font(theme::strong(13.0)), 19.0),
            (RichText::new(about).size(11.5).color(c.quiet), 20.0),
        ] {
            write_in(ui, inside, Layout::top_down(Align::Min), text);
            inside.min.y += height;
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

    /// The way to the settings of this page, in its lower corner.
    fn start_corner(&mut self, ui: &mut Ui, area: Rect) {
        let place = Rect::from_min_size(area.max - vec2(48.0, 46.0), vec2(36.0, 34.0));
        let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt("corner").max_rect(place));
        if icon_button(ui, true, icon::EDIT, "Change the start page").clicked() {
            self.actions.push(Do::Section(super::pages::Section::Start));
        }
    }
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
