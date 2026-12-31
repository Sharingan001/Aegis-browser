//! Aegis's own lists: History, Bookmarks and Downloads. The settings are in `prefs`.

use std::collections::BTreeSet;

use egui::{Align, Frame, Key as EguiKey, Layout, Margin, RichText, ScrollArea, Sense, Ui, vec2};
use servo::WebView;
use url::Url;

use super::dock::Dock;
use super::side::Sidebar;
use super::view::{Places, View};
use super::widgets::{
    button, button_if, bytes, caption, empty, icon_button, list, search_field, segments, tick,
    title, turn_by,
};
use super::{Do, Edited, Page, Panel, motion, shorten};
use crate::address::site_of;
use crate::bookmarks::{Bookmark, folders};
use crate::cell::Cell;
use crate::downloads::State;
use crate::history::{Filter, Found, Sort, Span};
use crate::palette::Action;
use crate::settings::Settings;
use crate::system::{self, Local, now};
use crate::theme::{self, colors, icon, size};

pub(super) use super::prefs::{SECTIONS, Section};

/// What the pages remember while the window is open.
#[derive(Default)]
pub(super) struct Pages {
    pub section: Section,
    pub(super) search: String,
    /// Ctrl+F leads to the page's own search.
    pub focus_search: bool,
    /// Settings that are being dragged, until the user lets go.
    pub(super) draft: Option<Settings>,
    /// Texts that are being typed, until the user leaves the field.
    pub(super) typed: Option<(&'static str, String)>,
    pub(super) typed_error: Option<(&'static str, String)>,
    /// The command that gets new keys with the next press.
    pub capturing: Option<&'static str>,
    pub capture_error: Option<String>,
    /// Read when the user looks at them, and again after a change.
    pub sites: Option<Vec<(String, String, Option<u64>)>>,
    pub cells: Option<Vec<Cell>>,
    pub history: HistoryPage,
    /// The folder of bookmarks on screen. Without one, all of them.
    folder: Option<String>,
    downloads: Kind,
    pub dock: Dock,
    pub side: Sidebar,
    pub places: Places,
    /// How far the wheel turned beside one of Aegis's own pages.
    pub(super) wheel: egui::Vec2,
    /// The last panel hung from the button of the site.
    pub aside: bool,
    /// What is typed in the middle of the start page.
    pub start: Typed,
    /// The search in the list of all tabs.
    pub tab_search: String,
    pub focus_tabs: bool,
    /// When the address was copied, for the mark that says so.
    pub copied: Option<f64>,
    /// The message above the page, which stays a moment while it fades.
    pub toast: (String, Option<&'static str>),
    /// Behind the start page.
    pub picture: Option<egui::TextureHandle>,
}

#[derive(Default)]
pub(super) struct Typed {
    pub text: String,
    pub editing: bool,
    /// The keyboard goes there with the next frame.
    pub focus: bool,
}

/// Which downloads the page shows.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    All,
    Active,
    Complete,
    Failed,
}

impl Kind {
    fn has(self, state: &State) -> bool {
        match self {
            Self::All => true,
            Self::Active => matches!(state, State::Running | State::Held),
            Self::Complete => matches!(state, State::Saved),
            Self::Failed => matches!(state, State::Failed(_)),
        }
    }
}

#[derive(Default)]
pub(super) struct HistoryPage {
    filter: Filter,
    /// What `rows` was made from: the filter, the version of the history, and the day.
    made: Option<(Filter, u64, u64)>,
    found: Vec<Found>,
    rows: Vec<Row>,
    pub selected: BTreeSet<u64>,
    /// The row whose details are shown.
    open: Option<u64>,
}

enum Row {
    /// A day, or a site.
    Heading(String),
    /// A place in `found`.
    Visit(usize),
}

/// Asks before something that cannot be undone.
pub(super) fn confirm(title: &str, text: &str, yes: &'static str, does: Do) -> Do {
    Do::Ask(Box::new(Panel::Confirm {
        title: title.into(),
        text: text.into(),
        yes,
        does: Some(Box::new(does)),
    }))
}

impl View<'_> {
    pub fn own_page(&mut self, ui: &mut Ui, page: Page) {
        ui.painter()
            .rect_filled(ui.available_rect_before_wrap(), 0.0, colors().page);
        let all = ui.available_rect_before_wrap();
        // In the middle of a wide window, or what belongs together would lie far apart.
        let side = match all.width() {
            narrow if narrow < 700.0 => 14.0,
            wide => ((wide - size::PAGES) / 2.0).round().max(28.0),
        };
        let inside = all.shrink2(vec2(side, 16.0));
        // The wheel turns the page also where nothing is beside it.
        let pointer = ui.ctx().pointer_latest_pos();
        let beside = pointer.is_some_and(|at| !inside.x_range().contains(at.x));
        self.pages.wheel = if beside && ui.rect_contains_pointer(all) {
            ui.input(|i| i.smooth_scroll_delta)
        } else {
            egui::Vec2::ZERO
        };
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(inside));
        let what = (self.view().map(WebView::id), page as usize);
        motion::cascade(ui, "page", what, motion::RISE, |ui| match page {
            Page::Settings => self.settings_page(ui),
            Page::History => self.history_page(ui),
            Page::Bookmarks => self.bookmarks_page(ui),
            Page::Downloads => self.downloads_page(ui),
            Page::Start => {}
        });
    }

    // ---- History ----

    fn history_page(&mut self, ui: &mut Ui) {
        let engine = self.engine;
        let iso = self.settings.iso_dates;
        let time = now();
        let page = &mut self.pages.history;
        let actions = &mut *self.actions;
        let (version, total) = engine.with_profile(|p| (p.history.version, p.history.len()));
        // Also made anew when the day changes, for "Today".
        let made = (page.filter.clone(), version, time / 3_600);
        if page.made.as_ref() != Some(&made) {
            page.found = engine.with_profile(|p| p.history.find(&page.filter, time));
            page.rows.clear();
            let mut heading = None;
            for (index, found) in page.found.iter().enumerate() {
                let own = match page.filter.sort {
                    Sort::Newest | Sort::Oldest => Some(system::day_name(found.time, time, iso)),
                    Sort::Site => Some(found.site()),
                    Sort::Title | Sort::MostVisited => None,
                };
                if own != heading {
                    heading.clone_from(&own);
                    page.rows.extend(own.map(Row::Heading));
                }
                page.rows.push(Row::Visit(index));
            }
            // What is no longer on screen must not be deleted with the rest.
            let shown: BTreeSet<u64> = page.found.iter().flat_map(|f| f.ids.clone()).collect();
            page.selected.retain(|id| shown.contains(id));
            page.made = Some(made);
        }
        ui.horizontal_wrapped(|ui| {
            title(ui, "History");
            ui.weak(match (page.found.len(), total) {
                (_, 0) => String::new(),
                (shown, _) if page.filter.text.is_empty() && page.filter.span == Span::All => {
                    format!("{shown} in all")
                }
                (shown, total) => format!("{shown} found in {total} visits"),
            });
        });
        ui.horizontal_wrapped(|ui| {
            let focus = &mut self.pages.focus_search;
            search_field(
                ui,
                &mut page.filter.text,
                focus,
                "Search titles and addresses",
                300.0,
            );
            let spans = [
                (Span::All, "All times".to_owned()),
                (Span::Day, "Last 24 hours".to_owned()),
                (Span::Week, "Last 7 days".to_owned()),
                (Span::Month, "Last 30 days".to_owned()),
            ];
            // A list does not move to the next line by itself.
            if ui.available_size_before_wrap().x < 280.0 {
                ui.end_row();
            }
            ui.spacing_mut().combo_width = 130.0;
            list(ui, "Time", &mut page.filter.span, &spans, "");
            let sorts = [
                (Sort::Newest, "Newest first".to_owned()),
                (Sort::Oldest, "Oldest first".to_owned()),
                (Sort::Title, "By title".to_owned()),
                (Sort::MostVisited, "Most visited".to_owned()),
                (Sort::Site, "By site".to_owned()),
            ];
            list(ui, "Order", &mut page.filter.sort, &sorts, "");
            let some = !page.found.is_empty();
            if button_if(ui, some, "Export...").clicked() {
                actions.push(Do::ExportHistory(page.found.clone()));
            }
            if button(ui, "Clear...").clicked() {
                actions.push(Do::Run(Action::ClearData));
            }
        });
        if !page.found.is_empty() {
            ui.horizontal_wrapped(|ui| {
                // Above the boxes of the lines.
                ui.add_space(4.0);
                let count: usize = page.found.iter().map(|f| f.ids.len()).sum();
                let mut all = page.selected.len() == count;
                if tick(ui, &mut all, "Select all").changed() {
                    page.selected.clear();
                    if all {
                        page.selected.extend(page.found.iter().flat_map(|f| &f.ids));
                    }
                }
                let chosen = page.selected.len();
                let delete = match chosen {
                    0 => "Delete".into(),
                    1 => "Delete 1 visit".into(),
                    _ => format!("Delete {chosen} visits"),
                };
                let typing = ui.ctx().text_edit_focused();
                let key = !typing && ui.input(|i| i.key_pressed(EguiKey::Delete));
                let button = button_if(ui, chosen > 0, delete);
                if button.clicked() || (key && chosen > 0) {
                    let ids: Vec<_> = page.selected.iter().copied().collect();
                    actions.push(if chosen > 1 {
                        confirm(
                            &format!("Delete {chosen} visits?"),
                            "They are removed from your history. This cannot be undone.",
                            "Delete them",
                            Do::DeleteVisits(ids),
                        )
                    } else {
                        Do::DeleteVisits(ids)
                    });
                }
            });
        }
        ui.add_space(4.0);
        if page.found.is_empty() {
            if total > 0 {
                let text = "Try fewer words, or a longer time.";
                empty(ui, icon::SEARCH, "Nothing found", text);
            } else if self.preset.keeps_history(&self.settings) {
                let text = "Pages you visit in this window appear here.";
                empty(ui, icon::HISTORY, "No history yet", text);
            } else {
                let text = "You can turn it on under Settings, Privacy and security.";
                empty(ui, icon::HISTORY, "This window keeps no history", text);
            }
            return;
        }
        let height = ui.spacing().interact_size.y.max(26.0);
        let open = page.open.and_then(|id| {
            let found = page.found.iter().find(|f| f.ids.contains(&id));
            found.cloned()
        });
        if let Some(found) = &open {
            egui::Panel::bottom("visit")
                .frame(Frame::NONE.inner_margin(Margin::symmetric(0, 10)))
                .show_inside(ui, |ui| {
                    visit_details(ui, actions, &mut page.open, found, iso);
                });
        }
        let rows = &page.rows;
        let wheel = self.pages.wheel;
        ScrollArea::vertical()
            .id_salt("history")
            .auto_shrink([false, false])
            .show_rows(ui, height, rows.len(), |ui, shown| {
                turn_by(ui, wheel);
                for row in &rows[shown] {
                    match row {
                        Row::Heading(day) => {
                            let place = vec2(ui.available_width(), height);
                            ui.allocate_ui_with_layout(
                                place,
                                Layout::left_to_right(Align::Max),
                                |ui| caption(ui, day),
                            );
                        }
                        Row::Visit(index) => visit_row(
                            ui,
                            height,
                            &page.found[*index],
                            &mut page.selected,
                            &mut page.open,
                            actions,
                            iso,
                        ),
                    }
                }
            });
    }

    // ---- Bookmarks ----

    fn bookmarks_page(&mut self, ui: &mut Ui) {
        let (marks, made) = self
            .engine
            .with_profile(|p| (p.bookmarks.clone(), p.kept.folders.clone()));
        let folders = folders(&made, &marks);
        ui.horizontal_wrapped(|ui| {
            title(ui, "Bookmarks");
            if !marks.is_empty() {
                ui.weak(format!("{} in all", marks.len()));
            }
        });
        ui.horizontal_wrapped(|ui| {
            let (text, focus) = (&mut self.pages.search, &mut self.pages.focus_search);
            search_field(ui, text, focus, "Search titles and addresses", 300.0);
            if button(ui, "New folder...").clicked() {
                self.actions.push(edit_folder(""));
            }
            if button(ui, "Import...").clicked() {
                self.actions.push(Do::ImportBookmarks);
            }
            if button_if(ui, !marks.is_empty(), "Export...").clicked() {
                self.actions.push(Do::ExportBookmarks);
            }
        });
        ui.add_space(8.0);
        // A folder that is gone cannot be shown.
        let chosen = self.pages.folder.take();
        self.pages.folder = chosen.filter(|f| f.is_empty() || folders.contains(f));
        let search = self.pages.search.to_lowercase();
        let found: Vec<_> = marks
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                let text = format!("{} {}", m.title, m.url).to_lowercase();
                let here = self.pages.folder.as_ref().is_none_or(|f| m.folder == *f);
                here && search.split_whitespace().all(|word| text.contains(word))
            })
            .collect();
        if folders.is_empty() {
            return self.bookmark_rows(ui, &marks, &found);
        }
        if ui.available_width() < 700.0 {
            let mut all = vec![(None, "All folders".to_owned())];
            all.push((Some(String::new()), "Without a folder".to_owned()));
            all.extend(folders.iter().map(|f| (Some(f.clone()), f.clone())));
            list(ui, "Folder", &mut self.pages.folder, &all, "");
            ui.add_space(6.0);
            return self.bookmark_rows(ui, &marks, &found);
        }
        ui.horizontal_top(|ui| {
            let space = vec2(200.0, ui.available_height());
            ui.allocate_ui_with_layout(space, Layout::top_down(Align::Min), |ui| {
                ui.set_width(200.0);
                ScrollArea::vertical()
                    .id_salt("folders")
                    .show(ui, |ui| self.folder_rows(ui, &folders, &marks));
            });
            ui.add_space(16.0);
            ui.vertical(|ui| self.bookmark_rows(ui, &marks, &found));
        });
    }

    fn folder_rows(&mut self, ui: &mut Ui, folders: &[String], marks: &[Bookmark]) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let space = vec2(ui.available_width(), 30.0);
        let ends = [
            (None, icon::STAR, "All folders"),
            (Some(""), icon::GLOBE, "Without a folder"),
        ];
        let own = folders
            .iter()
            .map(|f| (Some(f.as_str()), icon::FOLDER, f.as_str()));
        for (folder, sign, name) in ends.into_iter().chain(own) {
            let inside = |m: &&Bookmark| folder.is_none_or(|f| m.folder == f);
            let count = marks.iter().filter(inside).count().to_string();
            let on = self.pages.folder.as_deref() == folder;
            let line = super::widgets::row(ui, on, Some(sign), name, count, space);
            line.ctx
                .accesskit_node_builder(line.id, |node| node.set_toggled(on.into()));
            if line.clicked() {
                self.pages.folder = folder.map(str::to_owned);
            }
            if let (Some(folder), Some(at)) = (folder, line.dnd_release_payload::<usize>()) {
                self.actions.push(Do::FileBookmark(*at, folder.into()));
            }
            let Some(folder) = folder.filter(|f| !f.is_empty()) else {
                continue;
            };
            line.context_menu(|ui| {
                ui.set_width(200.0);
                if super::widgets::menu_row(ui, true, "Rename...", "") {
                    self.actions.push(edit_folder(folder));
                    ui.close();
                }
                if super::widgets::menu_row(ui, true, "Delete the folder", "") {
                    self.actions.push(confirm(
                        &format!("Delete the folder {folder}?"),
                        "Its bookmarks stay, without a folder.",
                        "Delete it",
                        Do::Folder(folder.into(), String::new()),
                    ));
                    ui.close();
                }
            });
        }
        if let Some(folder) = self.pages.folder.clone().filter(|f| !f.is_empty()) {
            ui.add_space(8.0);
            if button(ui, "Rename this folder...").clicked() {
                self.actions.push(edit_folder(&folder));
            }
        }
    }

    fn bookmark_rows(&mut self, ui: &mut Ui, marks: &[Bookmark], found: &[(usize, &Bookmark)]) {
        if marks.is_empty() {
            let text = "Select the star in the address bar to save a page, or import a file.";
            return empty(ui, icon::STAR, "No bookmarks yet", text);
        }
        if found.is_empty() {
            let text = if self.pages.search.trim().is_empty() {
                "Drag bookmarks here, or change the folder of one."
            } else {
                "Try fewer words, or all folders."
            };
            return empty(ui, icon::SEARCH, "Nothing here", text);
        }
        let height = ui.spacing().interact_size.y.max(28.0);
        ScrollArea::vertical()
            .id_salt("bookmarks")
            .auto_shrink([false, false])
            .show_rows(ui, height, found.len(), |ui, shown| {
                turn_by(ui, self.pages.wheel);
                for place in shown {
                    let (index, mark) = found[place];
                    let before = place.checked_sub(1).map(|p| found[p].0);
                    let after = found.get(place + 1).map(|f| f.0);
                    let space = vec2(ui.available_width(), height);
                    let layout = Layout::right_to_left(Align::Center);
                    ui.allocate_ui_with_layout(space, layout, |ui| {
                        self.bookmark_row(ui, index, mark, before, after);
                    });
                }
            });
    }

    /// `before` and `after` are the places of the rows above and below, if any.
    fn bookmark_row(
        &mut self,
        ui: &mut Ui,
        index: usize,
        mark: &Bookmark,
        before: Option<usize>,
        after: Option<usize>,
    ) {
        ui.spacing_mut().item_spacing.x = 2.0;
        if icon_button(ui, true, icon::DELETE, "Remove").clicked() {
            let forget = Do::EditBookmark(mark.url.clone(), None);
            self.actions.push(forget);
        }
        if icon_button(ui, true, icon::EDIT, "Change").clicked() {
            self.actions.push(edit_bookmark(mark));
        }
        for (to, sign, name) in [
            (after, icon::DOWN, "Move down"),
            (before, icon::UP, "Move up"),
        ] {
            if icon_button(ui, to.is_some(), sign, name).clicked()
                && let Some(to) = to
            {
                self.actions.push(Do::ShiftBookmark(index, to));
            }
        }
        let row = link_row(ui, self.actions, &mark.title, &mark.url);
        let row = row.interact(Sense::click_and_drag());
        row.dnd_set_drag_payload(index);
        if row.dnd_hover_payload::<usize>().is_some() {
            let edge = theme::line(colors().accent);
            ui.painter().hline(row.rect.x_range(), row.rect.top(), edge);
        }
        if let Some(from) = row.dnd_release_payload::<usize>()
            && *from != index
        {
            self.actions.push(Do::ShiftBookmark(*from, index));
        }
    }

    // ---- Downloads ----

    fn downloads_page(&mut self, ui: &mut Ui) {
        let records = self.engine.with_profile(|p| p.downloads.clone());
        title(ui, "Downloads");
        ui.horizontal_wrapped(|ui| {
            let (text, focus) = (&mut self.pages.search, &mut self.pages.focus_search);
            search_field(ui, text, focus, "Search names and sites", 300.0);
            if button(ui, "Open the folder").clicked() {
                let folder = self.download_folder();
                self.actions.push(Do::ShowFile(folder));
            }
            let done = records.iter().any(|r| r.state != State::Running);
            let clear = button_if(ui, done, "Clear the list");
            if clear
                .on_hover_text("The files stay where they are")
                .clicked()
            {
                self.actions.push(Do::ForgetDownloads);
            }
        });
        if records.is_empty() {
            let text = "Files you download in this window appear here.";
            return empty(ui, icon::DOWNLOAD, "No downloads yet", text);
        }
        ui.horizontal(|ui| {
            let count = |kind: Kind| records.iter().filter(|r| kind.has(&r.state)).count();
            let kinds = [
                (Kind::All, "All"),
                (Kind::Active, "Active"),
                (Kind::Complete, "Complete"),
                (Kind::Failed, "Failed or cancelled"),
            ];
            let names = kinds.map(|(kind, name)| (kind, format!("{name} ({})", count(kind))));
            let all = names.each_ref().map(|(kind, name)| (*kind, name.as_str()));
            segments(ui, &mut self.pages.downloads, &all);
        });
        ui.add_space(6.0);
        let search = self.pages.search.to_lowercase();
        let found: Vec<_> = records
            .iter()
            .rev()
            .filter(|r| {
                let text = format!("{} {}", r.name, r.url).to_lowercase();
                let words = search.split_whitespace().all(|word| text.contains(word));
                words && self.pages.downloads.has(&r.state)
            })
            .collect();
        if found.is_empty() {
            let text = "Try fewer words, or \"All\".";
            return empty(ui, icon::SEARCH, "Nothing found", text);
        }
        let (time, iso) = (now(), self.settings.iso_dates);
        ScrollArea::vertical()
            .id_salt("downloads")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                turn_by(ui, self.pages.wheel);
                let mut day = String::new();
                for record in found {
                    let own = system::day_name(record.time, time, iso);
                    if own != day {
                        caption(ui, &own);
                        day = own;
                    }
                    self.download_line(ui, record, false);
                    ui.separator();
                }
            });
    }
}

pub(super) fn edit_bookmark(mark: &Bookmark) -> Do {
    Do::Ask(Box::new(Panel::Edit {
        what: Edited::Bookmark(mark.url.clone()),
        title: mark.title.clone(),
        url: mark.url.clone(),
        folder: mark.folder.clone(),
    }))
}

/// Without a name, a new folder.
fn edit_folder(name: &str) -> Do {
    Do::Ask(Box::new(Panel::Edit {
        what: Edited::Folder(name.into()),
        title: name.into(),
        url: String::new(),
        folder: String::new(),
    }))
}

/// A title with its site, which opens the page in a new tab.
fn link_row(ui: &mut Ui, actions: &mut Vec<Do>, title: &str, address: &str) -> egui::Response {
    let site = Url::parse(address).ok().and_then(|u| site_of(&u));
    let site = site.unwrap_or_default();
    let sign = Some(icon::GLOBE);
    let row = super::widgets::row(ui, false, sign, title, site, ui.available_size());
    let button = row.on_hover_text(shorten(address, 300));
    if button.clicked() || button.middle_clicked() {
        let behind = button.middle_clicked() || ui.input(|i| i.modifiers.command);
        actions.push(Do::Open(address.to_owned(), behind));
    }
    button
}

fn visit_row(
    ui: &mut Ui,
    height: f32,
    found: &Found,
    selected: &mut BTreeSet<u64>,
    open: &mut Option<u64>,
    actions: &mut Vec<Do>,
    iso: bool,
) {
    let id = found.ids[0];
    ui.push_id(id, |ui| {
        let size = vec2(ui.available_width(), height);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            let mut on = selected.contains(&id);
            let mark = tick(ui, &mut on, "");
            mark.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, found.name())
            });
            if mark.changed() {
                for id in &found.ids {
                    if on {
                        selected.insert(*id);
                    } else {
                        selected.remove(id);
                    }
                }
            }
            let when = match found.ids.len() {
                1 => Local::from(found.time).time(iso),
                count => format!("{count} visits"),
            };
            let (place, _) = ui.allocate_exact_size(vec2(60.0, height), Sense::hover());
            let when = RichText::new(when).small().color(colors().quiet);
            super::widgets::write_in(ui, place, Layout::left_to_right(Align::Center), when);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if icon_button(ui, true, icon::DELETE, "Delete").clicked() {
                    actions.push(Do::DeleteVisits(found.ids.clone()));
                }
                if icon_button(ui, true, icon::INFO, "Details").clicked() {
                    *open = if *open == Some(id) { None } else { Some(id) };
                }
                link_row(ui, actions, found.name(), &found.url);
            });
        });
    });
}

fn visit_details(
    ui: &mut Ui,
    actions: &mut Vec<Do>,
    open: &mut Option<u64>,
    found: &Found,
    iso: bool,
) {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if icon_button(ui, true, icon::CLOSE, "Close the details").clicked() {
                *open = None;
            }
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.strong(shorten(found.name(), 300));
                ui.label(RichText::new(&found.url).small());
                let when = Local::from(found.time);
                let count = match found.ids.len() {
                    1 => String::new(),
                    count => format!(", {count} visits in all"),
                };
                let when = format!("{}, {}{count}", when.day(iso), when.time(iso));
                ui.weak(RichText::new(when).small());
                ui.horizontal(|ui| {
                    if button(ui, "Copy address").clicked() {
                        actions.push(Do::Copy(found.url.clone()));
                    }
                    if button(ui, "Open").clicked() {
                        actions.push(Do::Open(found.url.clone(), false));
                    }
                });
            });
        });
    });
}

/// `12.3 MB`, for the developer tools as well.
pub(super) fn memory(count: u64) -> String {
    if count == 0 {
        "unknown".into()
    } else {
        bytes(count)
    }
}
