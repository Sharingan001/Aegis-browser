//! The lists beside the page, one at a time. They take the place of the tabs in the column. With
//! tabs above the page, they lie next to a row of icons and push the page aside. Sites are laid out
//! anew for every width, so a site gets only one: at once the width that it will have at the end of
//! the way. Until then its surface is as large as at the wider end.

use egui::{Id, Layout, Rect, RichText, ScrollArea, Sense, Ui, vec2};

use super::view::{ROOM, View};
use super::widgets::{
    Chosen, button, caption, chosen_color, empty, from_right, icon_button, icon_choice,
    icon_toggle, row, search_field,
};
use super::{Do, Page, ago, motion, shorten};
use crate::bookmarks::{Bookmark, folders};
use crate::cell;
use crate::history::{Filter, Found};
use crate::palette::{Action, COMMANDS};
use crate::system;
use crate::system::now;
use crate::theme::{self, colors, icon, size};

const LINE: f32 = 30.0;
/// As many visits as anybody scrolls through here. The history page has all of them.
const VISITS: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Bookmarks,
    Reading,
    History,
    Downloads,
    Closed,
    Cells,
    Tools,
}

/// Name in the settings file, icon and title.
pub(super) const SIDES: [(Side, &str, char, &str); 7] = [
    (Side::Bookmarks, "bookmarks", icon::STAR, "Bookmarks"),
    (Side::Reading, "reading", icon::READ_LATER, "Reading list"),
    (Side::History, "history", icon::HISTORY, "History"),
    (Side::Downloads, "downloads", icon::DOWNLOAD, "Downloads"),
    (Side::Closed, "closed", icon::UNDO, "Closed tabs"),
    (Side::Cells, "cells", icon::WINDOWS, "Cells"),
    (Side::Tools, "tools", icon::SHIELD, "Protection tools"),
];

/// What the sidebar remembers while the window is open.
#[derive(Default)]
pub(super) struct Sidebar {
    /// The list that was open last, by its name.
    pub last: String,
    /// How much of the open list is there beside the page, from 0 to 1, how wide that is, and how
    /// wide it will be.
    pub shown: f32,
    pub room: f32,
    pub goal: f32,
    search: String,
    /// The visits on screen, and what they were made from.
    visits: Vec<Found>,
    made: Option<(String, u64)>,
}

impl View<'_> {
    pub(super) fn sides(
        &self,
    ) -> impl Iterator<Item = (Side, &'static str, char, &'static str)> + use<> {
        let keeps = self.cell.keeps_data();
        SIDES.into_iter().filter(move |(side, ..)| {
            keeps || !matches!(side, Side::Bookmarks | Side::Reading | Side::History)
        })
    }

    /// The list that is open now, with its title.
    pub(super) fn open_list(&self) -> Option<(Side, &'static str)> {
        let open = |(_, id, ..): &(Side, &str, char, &str)| *id == self.settings.sidebar;
        self.sides()
            .find(open)
            .map(|(side, _, _, title)| (side, title))
    }

    /// Makes room for the column of tabs, or for the icons and the open list. Returns where the
    /// column or the list goes.
    pub fn sidebar_room(&mut self, ui: &mut Ui) -> Rect {
        if !self.tabs_above(ui.ctx()) {
            return self.column_room(ui);
        }
        let wide = ui.available_width() >= ROOM;
        if self.rail_shown(ui.ctx()) {
            egui::Panel::left("icons of the sidebar")
                .frame(egui::Frame::NONE)
                .show_separator_line(false)
                .resizable(false)
                .exact_size(size::RAIL)
                .show_inside(ui, |ui| self.rail(ui));
        }
        let open = self.open_list().is_some();
        if open {
            self.pages.side.last.clone_from(&self.settings.sidebar);
        }
        let shown = motion::slide(ui.ctx(), "sidebar", open);
        let mut area = ui.available_rect_before_wrap();
        let whole = size::SIDEBAR.min(area.width() - 60.0);
        let width = whole * shown;
        area.max.x = area.min.x + width;
        let side = &mut self.pages.side;
        (side.shown, side.room) = if wide { (shown, width) } else { (0.0, 0.0) };
        side.goal = if wide && open { whole } else { 0.0 };
        if side.room > 0.0 {
            egui::Panel::left("sidebar")
                .frame(egui::Frame::NONE)
                .show_separator_line(false)
                .resizable(false)
                .exact_size(width)
                .show_inside(ui, |_| {});
        }
        area
    }

    fn rail(&mut self, ui: &mut Ui) {
        let area = ui.max_rect();
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.vertical_centered(|ui| {
            ui.add_space(4.0);
            motion::cascade(ui, "icons", (), motion::FROM_LEFT, |ui| {
                let mut chosen = Chosen::new(ui, Id::new("open list"));
                for (_, id, sign, title) in self.sides() {
                    let on = self.settings.sidebar == id;
                    let button = icon_choice(ui, on, sign, title);
                    chosen.see(on, button.rect);
                    if button.clicked() {
                        let next = if on { "" } else { id };
                        self.actions.push(Do::Side(next.into()));
                    }
                }
                // With it goes a mark at the edge.
                let marked = chosen.draw(ui, chosen_color());
                if let Some(marked) = marked.filter(|_| !self.settings.sidebar.is_empty()) {
                    let along = marked.y_range().shrink(7.0);
                    let across = egui::Rangef::new(area.min.x, area.min.x + 2.0);
                    let mark = Rect::from_x_y_ranges(across, along);
                    ui.painter().rect_filled(mark, 1.0, colors().light);
                }
            });
        });
        let bottom = Layout::bottom_up(egui::Align::Center);
        ui.with_layout(bottom, |ui| {
            ui.add_space(8.0);
            self.gear(ui);
        });
    }

    /// The way to the settings.
    pub(super) fn gear(&mut self, ui: &mut Ui) {
        let name = self.named("Settings", Action::Settings);
        let tab = self.tabs.get(self.active);
        let on = tab.is_some_and(|t| t.page() == Some(Page::Settings));
        let first = motion::next(ui);
        let gear = icon_toggle(ui, on, icon::SETTINGS, &name);
        // It has eight teeth, so it looks the same before and after an eighth of a turn.
        let turned = motion::slide(ui.ctx(), "gear", on || gear.hovered());
        motion::turn(ui, first, turned / 8.0);
        if gear.clicked() {
            self.actions.push(Do::Run(Action::Settings));
        }
    }

    /// The column of tabs, or with tabs above the page the open list or the one that is on its
    /// way out.
    pub fn sidebar(&mut self, ui: &mut Ui, area: Rect) {
        if !area.is_positive() {
            return;
        }
        if !self.tabs_above(ui.ctx()) {
            return self.column(ui, area);
        }
        let shown = area.width();
        let last = self.pages.side.last.clone();
        let Some((side, _, _, title)) = self.sides().find(|(_, id, ..)| *id == last) else {
            return;
        };
        let c = colors();
        let width = size::SIDEBAR.min(shown.max(ui.ctx().content_rect().width() - 60.0));
        // It is always as wide as it will be, so that nothing in it is laid out anew.
        let mut whole = area;
        whole.min.x = area.max.x - width;
        let ui = &mut ui.new_child(
            egui::UiBuilder::new()
                .id(Id::new(("sidebar", title)))
                .max_rect(whole.shrink2(vec2(12.0, 10.0))),
        );
        ui.set_clip_rect(area);
        // What lies below gets no clicks.
        ui.interact(whole, ui.id().with("behind"), Sense::CLICK | Sense::DRAG);
        ui.painter().rect_filled(whole, 0.0, c.base);
        // Only where it lies on the page. Beside it, the page has an edge of its own.
        if ui.ctx().content_rect().width() < ROOM {
            let edge = theme::line(c.edge);
            ui.painter().vline(whole.max.x - 0.5, whole.y_range(), edge);
        }
        self.side_list(ui, side, title);
    }

    /// One of the lists, with its name and the ways out of it.
    pub(super) fn side_list(&mut self, ui: &mut Ui, side: Side, title: &'static str) {
        from_right(ui, LINE, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if icon_button(ui, true, icon::CLOSE, "Close the sidebar").clicked() {
                self.actions.push(Do::Side(String::new()));
            }
            let all = match side {
                Side::Bookmarks => Some(Action::Bookmarks),
                Side::History => Some(Action::History),
                Side::Downloads => Some(Action::Downloads),
                _ => None,
            };
            if let Some(all) = all
                && icon_button(ui, true, icon::OPEN, "Open as a page").clicked()
            {
                self.actions.push(Do::Run(all));
            }
            let left = Layout::left_to_right(egui::Align::Center);
            ui.with_layout(left, |ui| {
                let title = RichText::new(title).font(theme::strong(14.5));
                ui.add(egui::Label::new(title).truncate().selectable(false));
            });
        });
        ui.add_space(6.0);
        motion::cascade(ui, "list", title, motion::FROM_LEFT, |ui| {
            if matches!(side, Side::Bookmarks | Side::History) {
                let text = &mut self.pages.side.search;
                search_field(ui, text, &mut false, "Search here", 400.0);
                ui.add_space(6.0);
            }
            ScrollArea::vertical()
                .id_salt(title)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    match side {
                        Side::Bookmarks => self.side_bookmarks(ui),
                        Side::Reading => self.side_reading(ui),
                        Side::History => self.side_history(ui),
                        Side::Downloads => self.side_downloads(ui),
                        Side::Closed => self.side_closed(ui),
                        Side::Cells => self.side_cells(ui),
                        Side::Tools => self.side_tools(ui),
                    }
                });
        });
    }

    /// A page to open: in this tab, or with the middle button in a new one.
    fn side_page(&mut self, ui: &mut Ui, sign: char, name: &str, address: &str) {
        let space = vec2(ui.available_width(), LINE);
        let line = row(ui, false, Some(sign), name, "", space);
        let line = line.on_hover_text(shorten(address, 200));
        if line.middle_clicked() || (line.clicked() && ui.input(|i| i.modifiers.command)) {
            self.actions.push(Do::Open(address.to_owned(), true));
        } else if line.clicked() {
            self.actions.push(Do::Go(address.to_owned()));
        }
    }

    fn side_bookmarks(&mut self, ui: &mut Ui) {
        let (marks, made) = self
            .engine
            .with_profile(|p| (p.bookmarks.clone(), p.kept.folders.clone()));
        if marks.is_empty() {
            let text = "Select the star in the address bar to save a page.";
            return empty(ui, icon::STAR, "No bookmarks yet", text);
        }
        let search = self.pages.side.search.to_lowercase();
        let wanted = |m: &&Bookmark| {
            let text = format!("{} {}", m.title, m.url).to_lowercase();
            search.split_whitespace().all(|word| text.contains(word))
        };
        let mut any = false;
        for folder in folders(&made, &marks) {
            let inside: Vec<_> = marks
                .iter()
                .filter(|m| m.folder == folder)
                .filter(wanted)
                .collect();
            if inside.is_empty() {
                continue;
            }
            any = true;
            let id = Id::new(("folder", &folder));
            // While searching, what was found must be in sight.
            let mut open = ui.data(|d| d.get_temp(id)).unwrap_or(false) || !search.is_empty();
            let space = vec2(ui.available_width(), LINE);
            let sign = if open { icon::DOWN } else { icon::CHEVRON };
            let count = inside.len().to_string();
            let line = row(ui, false, Some(sign), &folder, count, space);
            if line.clicked() {
                open = !open;
                ui.data_mut(|d| d.insert_temp(id, open));
            }
            if open {
                ui.indent(id, |ui| {
                    for mark in inside {
                        self.side_page(ui, icon::GLOBE, &mark.title, &mark.url);
                    }
                });
            }
        }
        for mark in marks
            .iter()
            .filter(|m| m.folder.is_empty())
            .filter(wanted)
            .take(500)
        {
            any = true;
            self.side_page(ui, icon::GLOBE, &mark.title, &mark.url);
        }
        if !any {
            empty(ui, icon::SEARCH, "Nothing found", "Try fewer words.");
        }
    }

    fn side_reading(&mut self, ui: &mut Ui) {
        let list = self.engine.with_profile(|p| p.kept.reading.clone());
        let here = self.tabs.get(self.active).and_then(super::Tab::address);
        let known = list.iter().any(|b| Some(&b.url) == here.as_ref());
        if self.has_site() && !known {
            if button(ui, "Add this page").clicked() {
                self.actions.push(Do::Run(Action::ReadLater));
            }
            ui.add_space(4.0);
        }
        if list.is_empty() {
            let text = "Pages you save to read later appear here.";
            return empty(ui, icon::READ_LATER, "Your reading list is empty", text);
        }
        for page in list.iter().rev() {
            from_right(ui, LINE, |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let done = format!("Done with {}", shorten(&page.title, 60));
                if icon_button(ui, true, icon::CHECK, &done).clicked() {
                    self.actions.push(Do::ReadDone(page.url.clone()));
                }
                self.side_page(ui, icon::READ_LATER, &page.title, &page.url);
            });
        }
    }

    fn side_history(&mut self, ui: &mut Ui) {
        let time = now();
        let side = &mut self.pages.side;
        let version = self.engine.with_profile(|p| p.history.version);
        let made = (side.search.clone(), version);
        if side.made.as_ref() != Some(&made) {
            let filter = Filter {
                text: side.search.clone(),
                ..Filter::default()
            };
            side.visits = self.engine.with_profile(|p| p.history.find(&filter, time));
            side.visits.truncate(VISITS);
            side.made = Some(made);
        }
        let visits = std::mem::take(&mut side.visits);
        if visits.is_empty() {
            let (title, text) = if !side.search.is_empty() {
                ("Nothing found", "Try fewer words.")
            } else if self.preset.keeps_history(&self.settings) {
                ("No history yet", "Pages you visit appear here.")
            } else {
                ("No history is kept", "You can change this in the settings.")
            };
            empty(ui, icon::HISTORY, title, text);
        }
        let mut day = String::new();
        for visit in &visits {
            let own = system::day_name(visit.time, time, self.settings.iso_dates);
            if own != day {
                caption(ui, &own);
                day = own;
            }
            self.side_page(ui, icon::GLOBE, visit.name(), &visit.url);
        }
        self.pages.side.visits = visits;
    }

    fn side_downloads(&mut self, ui: &mut Ui) {
        let records: Vec<_> = self
            .engine
            .with_profile(|p| p.downloads.iter().rev().take(30).cloned().collect());
        if records.is_empty() {
            let text = "Files you download appear here.";
            return empty(ui, icon::DOWNLOAD, "No downloads yet", text);
        }
        for record in &records {
            self.download_line(ui, record, false);
            ui.separator();
        }
    }

    fn side_closed(&mut self, ui: &mut Ui) {
        if self.closed.is_empty() {
            let text = "Tabs you close in this window appear here.";
            return empty(ui, icon::UNDO, "No closed tabs", text);
        }
        for (index, tab) in self.closed.iter().enumerate().rev() {
            let space = vec2(ui.available_width(), LINE);
            let line = row(ui, false, Some(icon::GLOBE), &tab.title, "", space);
            if line.on_hover_text(shorten(&tab.url, 200)).clicked() {
                self.actions.push(Do::Reopen(index));
            }
        }
    }

    fn side_cells(&mut self, ui: &mut Ui) {
        ui.weak("Separate windows, each with its own cookies, history and settings.");
        ui.add_space(6.0);
        if button(ui, "Open or create a Cell").clicked() {
            self.actions.push(Do::Run(Action::OpenCell));
        }
        let engine = self.engine;
        let cells = self
            .pages
            .cells
            .get_or_insert_with(|| cell::named(&engine.base()));
        let here = self.cell.clone();
        caption(ui, "This window");
        ui.label(here.label());
        let others: Vec<_> = cells.iter().filter(|c| **c != here).cloned().collect();
        if !others.is_empty() {
            caption(ui, "Your Cells");
        }
        for cell in others {
            let space = vec2(ui.available_width(), LINE);
            let sign = Some(icon::WINDOWS);
            if row(ui, false, sign, &cell.label(), "", space).clicked() {
                self.actions.push(Do::OpenCell(cell.id()));
            }
        }
    }

    /// The commands that protect, or say what protects.
    fn side_tools(&mut self, ui: &mut Ui) {
        let scope = self.scope();
        for category in ["Security", "Privacy"] {
            caption(ui, category);
            for command in COMMANDS
                .iter()
                .filter(|c| c.category == category && c.is_available(scope))
            {
                let space = vec2(ui.available_width(), LINE);
                let line = row(ui, false, None, command.title, "", space);
                if line.on_hover_text(command.description).clicked() {
                    self.actions.push(Do::Run(command.action));
                }
            }
        }
        let raised = self.engine.with_profile(|p| {
            let newest = p.audit.entries().last();
            newest.map(|e| (e.event.replace('-', " "), e.time))
        });
        if let Some((event, time)) = raised {
            caption(ui, "Latest audit log entry");
            ui.weak(format!("{event}, {}", ago(now().saturating_sub(time))));
        }
    }
}
