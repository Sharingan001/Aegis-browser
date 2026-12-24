//! Aegis's own pages: Settings, History, Bookmarks and Downloads. Every change takes
//! effect at once, unless the page says that it waits for a restart.

use std::collections::BTreeSet;

use egui::{
    Align, Button, Color32, ComboBox, Frame, Key as EguiKey, Layout, Margin, RichText, ScrollArea,
    Sense, TextEdit, Ui, vec2,
};
use url::Url;

use super::dock::Dock;
use super::view::{
    CELL_COLORS, View, bytes, called, icon_button, option, pick, primary, tick, white, write_in,
};
use super::{Do, Page, Panel, ago, shorten};
use crate::cell::{self, Cell, Kind};
use crate::downloads::State;
use crate::engine::{site_of, sites_in};
use crate::history::{Filter, Found, Sort, Span};
use crate::palette::{Action, COMMANDS};
use crate::profile::now;
use crate::relay;
use crate::settings::{
    ACCENTS, Density, Motion, Palette, RESOLVERS, SEARCH, Settings, Startup, Theme,
};
use crate::shortcuts::keys_of;
use crate::system::{self, Local};
use crate::theme::{self, colors, icon};
use crate::update;

/// What the pages remember while the window is open.
#[derive(Default)]
pub(super) struct Pages {
    pub section: Section,
    search: String,
    /// Ctrl+F leads to the page's own search.
    pub focus_search: bool,
    /// Settings that are being dragged, until the user lets go.
    draft: Option<Settings>,
    /// Texts that are being typed, until the user leaves the field.
    typed: Option<(&'static str, String)>,
    typed_error: Option<(&'static str, String)>,
    /// The command that gets new keys with the next press.
    pub capturing: Option<&'static str>,
    pub capture_error: Option<String>,
    /// Read when the user looks at them, and again after a change.
    pub sites: Option<Vec<(String, String, Option<u64>)>>,
    pub cells: Option<Vec<Cell>>,
    pub history: HistoryPage,
    /// The address of the bookmark being changed, with its new title and address.
    pub editing: Option<(String, String, String)>,
    pub dock: Dock,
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
    Day(String),
    /// A place in `found`.
    Visit(usize),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Section {
    #[default]
    General,
    Appearance,
    Privacy,
    Sites,
    Downloads,
    Cells,
    Shortcuts,
    Notices,
    Data,
    Developer,
    About,
}

pub(super) const SECTIONS: [(Section, char, &str); 11] = [
    (Section::General, icon::SETTINGS, "General"),
    (Section::Appearance, icon::LOOK, "Appearance"),
    (Section::Privacy, icon::SHIELD, "Privacy and security"),
    (Section::Sites, icon::COOKIES, "Site data"),
    (Section::Downloads, icon::DOWNLOAD, "Downloads"),
    (Section::Cells, icon::WINDOWS, "Cells"),
    (Section::Shortcuts, icon::KEYBOARD, "Keyboard"),
    (Section::Notices, icon::BELL, "Notices"),
    (Section::Data, icon::FOLDER, "Your data"),
    (Section::Developer, icon::CODE, "Developer"),
    (Section::About, icon::INFO, "About"),
];

/// Looks that set several choices at once: name, theme, colors, accent and density.
const LOOKS: [(&str, Theme, Palette, usize, Density); 4] = [
    ("Aegis", Theme::Dark, Palette::Aegis, 0, Density::Standard),
    (
        "Daylight",
        Theme::Light,
        Palette::Aegis,
        0,
        Density::Standard,
    ),
    (
        "Quiet",
        Theme::Dark,
        Palette::Midnight,
        5,
        Density::Comfortable,
    ),
    (
        "Workbench",
        Theme::Light,
        Palette::Aegis,
        1,
        Density::Compact,
    ),
];

fn ui_is_dark(ui: &Ui) -> bool {
    ui.visuals().dark_mode
}

/// A small window in the colors of `palette`, with its name below.
fn swatch(
    ui: &mut Ui,
    on: bool,
    name: &str,
    palette: Palette,
    dark: bool,
    accent: [u8; 3],
) -> egui::Response {
    let c = theme::chosen(palette, dark, accent);
    let (area, button) = ui.allocate_exact_size(vec2(62.0, 60.0), Sense::click());
    button
        .widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, name));
    let over = button.hovered() || button.has_focus();
    let over = ui.ctx().animate_bool(button.id, over);
    let front = ui.ctx().animate_bool(button.id.with("on"), on);
    let part = |x: f32, y: f32, width: f32, height: f32| {
        egui::Rect::from_min_size(area.min + vec2(x, y), vec2(width, height))
    };
    let painter = ui.painter();
    let window = part(0.0, 0.0, 62.0, 40.0);
    painter.rect_filled(window, 7.0, c.base);
    painter.rect_filled(part(6.0, 6.0, 22.0, 8.0), 3.0, c.raised);
    painter.rect_filled(part(1.0, 12.0, 60.0, 9.0), 0.0, c.raised);
    painter.rect_filled(part(18.0, 14.0, 38.0, 5.0), 2.5, c.base);
    painter.rect_filled(part(6.0, 14.0, 5.0, 5.0), 2.5, c.accent);
    painter.rect_filled(part(8.0, 26.0, 30.0, 3.0), 1.5, c.text);
    painter.rect_filled(part(8.0, 32.0, 20.0, 3.0), 1.5, c.quiet);
    let now = colors();
    let edge = now
        .overlay
        .lerp_to_gamma(now.quiet, over)
        .lerp_to_gamma(now.accent, front);
    let edge = egui::Stroke::new(1.0 + front, edge);
    painter.rect_stroke(window, 7.0, edge, egui::StrokeKind::Inside);
    let color = now.quiet.lerp_to_gamma(now.text, front.max(over));
    let text = RichText::new(name).small().color(color);
    let below = Layout::centered_and_justified(egui::Direction::TopDown);
    write_in(ui, part(0.0, 42.0, 62.0, 18.0), below, text);
    button
}

/// Lays out the rows of the settings, and hides those that a search does not ask for.
struct Rows<'a> {
    ui: &'a mut Ui,
    /// What was searched, in small letters.
    words: Vec<String>,
    /// Shown before the next row that matches.
    heading: Option<&'static str>,
    any: bool,
}

impl Rows<'_> {
    fn section(&mut self, title: &'static str) {
        self.heading = Some(title);
    }

    fn matches(&self, title: &str, about: &str) -> bool {
        let text = format!("{title} {about} {}", self.heading.unwrap_or_default()).to_lowercase();
        self.words.iter().all(|word| text.contains(word))
    }

    /// One line: what it is on the left, and what the user can do on the right.
    fn item(&mut self, title: &str, about: &str, add: impl FnOnce(&mut Ui)) {
        if !self.matches(title, about) {
            return;
        }
        let ui = &mut *self.ui;
        if let Some(heading) = self.heading.take() {
            ui.add_space(if self.any { 14.0 } else { 0.0 });
            ui.heading(heading);
            ui.add_space(10.0);
        }
        self.any = true;
        let text = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(title);
            if !about.is_empty() {
                ui.label(RichText::new(about).small().color(colors().quiet));
            }
        };
        let width = ui.available_width();
        if width < 520.0 {
            text(ui);
            ui.horizontal_wrapped(add);
        } else {
            let start = ui.cursor().min;
            let below = Layout::top_down(Align::Min);
            let left = ui.allocate_ui_with_layout(vec2(width * 0.56, 0.0), below, |ui| {
                ui.set_width(width * 0.56);
                if about.is_empty() {
                    ui.horizontal(text);
                } else {
                    text(ui);
                }
            });
            // Beside the text, in the middle of its height.
            let height = left
                .response
                .rect
                .height()
                .max(ui.spacing().interact_size.y);
            let mut area = egui::Rect::from_min_size(start, vec2(width, height));
            area.min.x = left.response.rect.right() + 12.0;
            let beside = Layout::right_to_left(Align::Center);
            let mut right = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(beside));
            add(&mut right);
            ui.advance_cursor_after_rect(area.union(right.min_rect()));
        }
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);
    }

    /// A line for one setting. Changed from its usual value, it can be put back.
    fn choice<T: PartialEq + Clone>(
        &mut self,
        title: &str,
        about: &str,
        value: &mut T,
        usual: &T,
        add: impl FnOnce(&mut Ui, &mut T),
    ) {
        self.item(title, about, |ui| {
            add(ui, value);
            if value != usual && icon_button(ui, true, icon::UNDO, "Put back").clicked() {
                value.clone_from(usual);
            }
        });
    }

    fn switch(&mut self, title: &str, about: &str, value: &mut bool, usual: bool) {
        self.choice(title, about, value, &usual, |ui, on| {
            toggle(ui, true, on, title);
        });
    }

    /// A switch that this preset has decided already.
    fn fixed(&mut self, title: &str, about: &str, on: bool) {
        self.item(title, about, |ui| {
            toggle(ui, false, &mut on.clone(), title);
        });
    }
}

/// A switch, which is on when its knob is at the right.
fn toggle(ui: &mut Ui, can: bool, on: &mut bool, name: &str) {
    let c = colors();
    let sense = if can { Sense::click() } else { Sense::hover() };
    let (area, mut answer) = ui.allocate_exact_size(vec2(38.0, 22.0), sense);
    if answer.clicked() {
        *on = !*on;
        answer.mark_changed();
    }
    let state = *on;
    answer.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, can, state, name.to_owned())
    });
    let way = ui.ctx().animate_bool(answer.id, state);
    let over = answer.hovered() || answer.has_focus();
    let track = c.surface.lerp_to_gamma(c.primary, way);
    let edge = match (state, over) {
        (_, true) => c.accent,
        (true, false) => c.primary,
        (false, false) => c.quiet,
    };
    let knob = c.quiet.lerp_to_gamma(Color32::WHITE, way);
    let fade = if can { 1.0 } else { 0.5 };
    let painter = ui.painter();
    painter.rect(
        area,
        11.0,
        track.gamma_multiply(fade),
        theme::line(edge.gamma_multiply(fade)),
        egui::StrokeKind::Inside,
    );
    let x = egui::lerp(area.left() + 11.0..=area.right() - 11.0, way);
    let middle = egui::pos2(x, area.center().y);
    painter.circle_filled(middle, 7.0, knob.gamma_multiply(fade));
}
/// Buttons beside each other, of which one is chosen.
fn segments<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, all: &[(T, &str)]) {
    // The row may run from right to left.
    let backwards = ui.layout().prefer_right_to_left();
    ui.spacing_mut().item_spacing.x = 4.0;
    let mut add = |(choice, name): &(T, &str)| {
        pick(ui, value, *choice, name);
    };
    if backwards {
        all.iter().rev().for_each(&mut add);
    } else {
        all.iter().for_each(&mut add);
    }
}

/// A list to choose from. A value that is not in it is shown as it is.
fn list<T: PartialEq + Clone>(
    ui: &mut Ui,
    name: &str,
    value: &mut T,
    all: &[(T, String)],
    other: &str,
) {
    let shown = all.iter().find(|(choice, _)| choice == value);
    let list = ComboBox::from_id_salt(name)
        .selected_text(shown.map_or(other, |(_, name)| name.as_str()))
        .show_ui(ui, |ui| {
            for (choice, name) in all {
                pick(ui, value, choice.clone(), name);
            }
        });
    called(list.response, name);
}

fn numbers(all: &[u32], name: impl Fn(u32) -> String) -> Vec<(u32, String)> {
    all.iter().map(|n| (*n, name(*n))).collect()
}

/// Asks before something that cannot be undone.
fn confirm(title: &str, text: &str, yes: &'static str, does: Do) -> Do {
    Do::Ask(Box::new(Panel::Confirm {
        title: title.into(),
        text: text.into(),
        yes,
        does: Some(Box::new(does)),
    }))
}

/// Says why a list is empty, and what to do about it.
fn empty(ui: &mut Ui, sign: char, title: &str, text: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(48.0);
        ui.label(theme::icon(sign, 28.0).color(colors().quiet));
        ui.strong(title);
        ui.weak(text);
    });
}

fn search_field(ui: &mut Ui, text: &mut String, focus: &mut bool, hint: &str) {
    let width = ui.available_width().min(300.0);
    let field = ui.add(
        TextEdit::singleline(text)
            .hint_text(hint)
            .margin(Margin::symmetric(8, 6))
            .desired_width(width),
    );
    if std::mem::take(focus) {
        field.request_focus();
    }
}

impl View<'_> {
    pub fn own_page(&mut self, ui: &mut Ui, page: Page) {
        ui.painter()
            .rect_filled(ui.available_rect_before_wrap(), 0.0, colors().base);
        let width = ui.available_width();
        let side = if width < 700.0 { 14.0 } else { 28.0 };
        Frame::NONE
            .inner_margin(Margin::symmetric(side as i8, 16))
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                match page {
                    Page::Settings => self.settings_page(ui),
                    Page::History => self.history_page(ui),
                    Page::Bookmarks => self.bookmarks_page(ui),
                    Page::Downloads => self.downloads_page(ui),
                    Page::Start => {}
                }
            });
    }

    // ---- Settings ----

    fn settings_page(&mut self, ui: &mut Ui) {
        let wide = ui.available_width() >= 760.0;
        ui.horizontal(|ui| {
            ui.heading("Settings");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let focus = &mut self.pages.focus_search;
                search_field(ui, &mut self.pages.search, focus, "Search the settings");
            });
        });
        let who = match self.cell.name() {
            Some(name) => format!("For the Cell {name} ({}).", self.preset.label),
            None => format!("For the {} window.", self.preset.label),
        };
        let kept = if self.cell.keeps_data() {
            "Each preset and Cell has its own settings."
        } else {
            "This window forgets its settings when it closes."
        };
        ui.weak(format!("{who} {kept}"));
        if self.settings.needs_restart(self.applied) && self.cell.keeps_data() {
            Frame::NONE
                .fill(colors().raised)
                .stroke(theme::line(colors().overlay))
                .corner_radius(7.0)
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Some changes wait until this window opens again.");
                        if ui.add(primary("Restart now")).clicked() {
                            self.actions.push(Do::Restart);
                        }
                    });
                });
        }
        ui.add_space(8.0);
        let searching = !self.pages.search.trim().is_empty();
        if wide {
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(190.0, ui.available_height()),
                    Layout::top_down_justified(Align::Min),
                    |ui| self.sections(ui, searching),
                );
                ui.add_space(20.0);
                ui.vertical(|ui| self.settings_rows(ui, searching));
            });
        } else {
            let now = SECTIONS.iter().find(|(s, ..)| *s == self.pages.section);
            let list = ComboBox::from_id_salt("section")
                .selected_text(now.map_or("", |(_, _, name)| name))
                .show_ui(ui, |ui| self.sections(ui, searching));
            called(list.response, "Section");
            ui.add_space(6.0);
            self.settings_rows(ui, searching);
        }
    }

    fn sections(&mut self, ui: &mut Ui, searching: bool) {
        ui.spacing_mut().item_spacing.y = 2.0;
        for (section, sign, name) in SECTIONS {
            let on = self.pages.section == section && !searching;
            let row = Button::selectable(on, (theme::icon(sign, 14.0), name))
                .right_text("")
                .min_size(vec2(180.0, 0.0));
            if option(ui, on, row).clicked() {
                self.pages.section = section;
                self.pages.search.clear();
                self.pages.capturing = None;
                self.pages.sites = None;
                self.pages.cells = None;
            }
        }
    }

    fn settings_rows(&mut self, ui: &mut Ui, searching: bool) {
        // What the user changes here goes out as a whole, once the pointer is released.
        let draft = self.pages.draft.take();
        let mut new = draft.unwrap_or_else(|| self.settings.clone());
        let search = self.pages.search.to_lowercase();
        let salt = if searching {
            Section::General
        } else {
            self.pages.section
        };
        ScrollArea::vertical()
            .id_salt(("settings", salt as usize, searching))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(820.0));
                let mut rows = Rows {
                    ui,
                    words: search.split_whitespace().map(str::to_owned).collect(),
                    heading: None,
                    any: false,
                };
                for (section, _, name) in SECTIONS {
                    if searching || section == self.pages.section {
                        rows.section(name);
                        self.section(&mut rows, section, &mut new);
                    }
                }
                if !rows.any {
                    empty(
                        rows.ui,
                        icon::SEARCH,
                        "No setting matches",
                        "Try another word, such as \"theme\" or \"history\".",
                    );
                }
            });
        if new != self.settings {
            if ui.input(|i| i.pointer.any_down()) {
                self.pages.draft = Some(new);
            } else {
                self.actions.push(Do::Set(Box::new(new)));
            }
        }
    }

    fn section(&mut self, rows: &mut Rows, section: Section, new: &mut Settings) {
        let usual = Settings::default();
        match section {
            Section::General => self.general(rows, new, &usual),
            Section::Appearance => self.appearance(rows, new, &usual),
            Section::Privacy => self.privacy(rows, new, &usual),
            Section::Sites => self.site_data(rows),
            Section::Downloads => self.download_settings(rows, new, &usual),
            Section::Cells => self.cells(rows, new),
            Section::Shortcuts => self.shortcuts(rows, new),
            Section::Notices => self.notices(rows, new, &usual),
            Section::Data => self.data(rows),
            Section::Developer => self.developer(rows, new, &usual),
            Section::About => self.about(rows, new),
        }
    }

    /// A text that counts when the user leaves the field or presses Enter.
    fn typed(
        &mut self,
        ui: &mut Ui,
        id: &'static str,
        value: &mut String,
        hint: &str,
        check: impl Fn(&str) -> Result<(), String>,
    ) {
        let mut text = match &self.pages.typed {
            Some((typing, text)) if *typing == id => text.clone(),
            _ => value.clone(),
        };
        let field = ui.add(
            TextEdit::singleline(&mut text)
                .hint_text(hint)
                .margin(Margin::symmetric(8, 6))
                .desired_width(ui.available_width().min(260.0)),
        );
        let field = called(field, id);
        if field.changed() {
            self.pages.typed = Some((id, text.clone()));
            self.pages.typed_error = None;
        }
        if field.lost_focus() && self.pages.typed.as_ref().is_some_and(|(t, _)| *t == id) {
            self.pages.typed = None;
            match check(text.trim()) {
                Ok(()) => *value = text.trim().to_owned(),
                Err(e) => self.pages.typed_error = Some((id, e)),
            }
        }
        if let Some((wrong, e)) = &self.pages.typed_error
            && *wrong == id
        {
            let e = RichText::new(e).small().color(colors().error);
            ui.add(egui::Label::new(e).wrap());
        }
    }
    fn general(&mut self, rows: &mut Rows, new: &mut Settings, usual: &Settings) {
        if self.cell.keeps_data() {
            rows.choice(
                "When the window opens",
                "An address given to Aegis always opens instead.",
                &mut new.startup,
                &usual.startup,
                |ui, value| {
                    let all = [
                        (Startup::StartPage, "Show the start page".to_owned()),
                        (Startup::LastTabs, "Open the last tabs again".to_owned()),
                        (Startup::Home, "Open my home page".to_owned()),
                    ];
                    // Without a home page there is nothing to open.
                    let count = if new.home.is_empty() { 2 } else { 3 };
                    list(ui, "When the window opens", value, &all[..count], "");
                },
            );
            rows.item("Home page", "An address, such as example.com.", |ui| {
                self.typed(ui, "Home page", &mut new.home, "None", |text| {
                    let known = crate::engine::parse_address(text, None);
                    match known {
                        _ if text.is_empty() => Ok(()),
                        Some(url) if matches!(url.scheme(), "http" | "https") => Ok(()),
                        _ => Err("This is not a web address.".into()),
                    }
                });
            });
        }
        if self.cell.id() == "standard" {
            rows.item(
                "Default browser",
                "Links in other programs then open here, in Standard. Only you can choose this, in the settings of Windows.",
                |ui| {
                    if ui.button("Choose in Windows").clicked() {
                        self.actions.push(Do::DefaultBrowser);
                    }
                },
            );
        }
        if self.preset.is_banking() {
            rows.fixed(
                "Search from the address bar",
                "Off in Banking, so that a mistyped address does not become a search.",
                false,
            );
        } else {
            let known = SEARCH.iter().any(|(_, url)| *url == new.search);
            let custom = "https://example.com/?q=%s";
            rows.choice(
                "Search engine",
                "Gets the words that you type in the address bar when you press Enter. Nothing is sent before.",
                &mut new.search,
                &usual.search,
                |ui, value| {
                    let mut all: Vec<_> = SEARCH
                        .iter()
                        .map(|(name, url)| ((*url).to_owned(), (*name).to_owned()))
                        .collect();
                    all.push((String::new(), "None, only addresses".into()));
                    if known || value.is_empty() {
                        all.push((custom.into(), "Another one...".into()));
                    }
                    list(ui, "Search engine", value, &all, "Another one");
                },
            );
            if !known && !new.search.is_empty() {
                let about = "An https address in which %s stands for your words.";
                rows.item("Address of the search engine", about, |ui| {
                    self.typed(
                        ui,
                        "Address of the search engine",
                        &mut new.search,
                        custom,
                        |text| {
                            crate::settings::search_url(text, "a").map(drop).ok_or(
                                "It has to start with https:// and contain %s after the site."
                                    .into(),
                            )
                        },
                    );
                });
            }
        }
        if self.cell.keeps_data() {
            rows.switch(
                "Suggest known pages",
                "Offers pages from your history and bookmarks while you type. This happens on your computer only.",
                &mut new.suggestions,
                usual.suggestions,
            );
            rows.switch(
                "Bookmarks bar",
                "Shows your bookmarks under the address bar.",
                &mut new.bookmarks_bar,
                usual.bookmarks_bar,
            );
        }
    }

    fn appearance(&mut self, rows: &mut Rows, new: &mut Settings, usual: &Settings) {
        rows.item(
            "Look",
            "Sets theme, colors, accent and density at once.",
            |ui| {
                for (name, theme, palette, accent, density) in LOOKS.into_iter().rev() {
                    let look = (theme, palette, ACCENTS[accent].1, density);
                    let on = (new.theme, new.palette, new.accent, new.density) == look;
                    if option(ui, on, Button::selectable(on, name)).clicked() {
                        (new.theme, new.palette, new.accent, new.density) = look;
                    }
                }
            },
        );
        rows.choice(
            "Theme",
            "System follows the app mode of Windows.",
            &mut new.theme,
            &usual.theme,
            |ui, value| {
                let all = [
                    (Theme::System, "System"),
                    (Theme::Dark, "Dark"),
                    (Theme::Light, "Light"),
                ];
                segments(ui, value, &all);
            },
        );
        let (dark, accent) = (ui_is_dark(rows.ui), new.accent);
        rows.choice(
            "Colors",
            "Each has a dark and a light form, which the theme decides.",
            &mut new.palette,
            &usual.palette,
            |ui, value| {
                ui.spacing_mut().item_spacing.x = 6.0;
                // Beside the text the row runs from right to left, below it from left to right.
                let mut all = Palette::ALL;
                if ui.layout().prefer_right_to_left() {
                    all.reverse();
                }
                for (palette, name) in all {
                    if swatch(ui, *value == palette, name, palette, dark, accent).clicked() {
                        *value = palette;
                    }
                }
            },
        );
        rows.choice(
            "Accent color",
            "Aegis changes its brightness where it could not be read.",
            &mut new.accent,
            &usual.accent,
            |ui, value| {
                ui.spacing_mut().item_spacing.x = 6.0;
                called(ui.color_edit_button_srgb(value), "Another color")
                    .on_hover_text("Another color");
                for (name, color) in ACCENTS.iter().rev() {
                    let [r, g, b] = *color;
                    let (area, dot) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                    let on = value == color;
                    dot.widget_info(|| {
                        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, *name)
                    });
                    let middle = area.center();
                    ui.painter()
                        .circle_filled(middle, 8.0, Color32::from_rgb(r, g, b));
                    if on || dot.hovered() || dot.has_focus() {
                        let edge = if on { colors().text } else { colors().quiet };
                        ui.painter()
                            .circle_stroke(middle, 11.0, egui::Stroke::new(1.5_f32, edge));
                    }
                    if dot.on_hover_text(*name).clicked() {
                        *value = *color;
                    }
                }
            },
        );
        rows.choice(
            "Text size",
            "Of Aegis itself. Pages have their own zoom.",
            &mut new.text_size,
            &usual.text_size,
            |ui, value| {
                let all = numbers(&[80, 90, 100, 110, 125, 150], |n| format!("{n}%"));
                let other = format!("{value}%");
                list(ui, "Text size", value, &all, &other);
            },
        );
        rows.choice(
            "Density",
            "",
            &mut new.density,
            &usual.density,
            |ui, value| {
                let all = [
                    (Density::Comfortable, "Comfortable"),
                    (Density::Standard, "Standard"),
                    (Density::Compact, "Compact"),
                ];
                segments(ui, value, &all);
            },
        );
        rows.choice(
            "Animations",
            "System follows \"Animation effects\" in the settings of Windows. Off also stops the smooth wheel.",
            &mut new.motion,
            &usual.motion,
            |ui, value| {
                let all = [
                    (Motion::System, "System"),
                    (Motion::On, "On"),
                    (Motion::Off, "Off"),
                ];
                segments(ui, value, &all);
            },
        );
        rows.switch(
            "Start page: presets",
            "Shows the windows with other protection.",
            &mut new.start_presets,
            usual.start_presets,
        );
        if self.cell.keeps_data() {
            rows.switch(
                "Start page: bookmarks",
                "Shows your first six bookmarks.",
                &mut new.start_bookmarks,
                usual.start_bookmarks,
            );
            rows.switch(
                "Start page: visited lately",
                "Shows six pages from your history.",
                &mut new.start_recent,
                usual.start_recent,
            );
        }
        rows.choice(
            "Zoom of new tabs",
            "",
            &mut new.page_zoom,
            &usual.page_zoom,
            |ui, value| {
                let all = numbers(&[50, 67, 80, 90, 100, 110, 125, 150, 175, 200], |n| {
                    format!("{n}%")
                });
                let other = format!("{value}%");
                list(ui, "Zoom of new tabs", value, &all, &other);
            },
        );
        rows.switch(
            "Ask pages for dark colors",
            "Only pages that offer them change. Every site can see this choice, which helps to recognize you.",
            &mut new.dark_pages,
            usual.dark_pages,
        );
        rows.choice(
            "Dates",
            "",
            &mut new.iso_dates,
            &usual.iso_dates,
            |ui, value| {
                segments(ui, value, &[(false, "As Windows"), (true, "2026-12-24")]);
            },
        );
    }

    fn privacy(&mut self, rows: &mut Rows, new: &mut Settings, usual: &Settings) {
        rows.item(
            "What this preset protects",
            "A list of what is on and what is not.",
            |ui| self.command(ui, "Show", Action::Posture),
        );
        rows.item(
            "Warning signs and Trust Ledger",
            "The sites whose protection Aegis raised, and those where you turned cautions off.",
            |ui| self.command(ui, "Show", Action::Trust),
        );
        if self.preset.has_modules() {
            rows.switch(
                "Link Cleaner",
                "Removes known tracking parameters from links before they open.",
                &mut new.link_cleaner,
                usual.link_cleaner,
            );
            self.kept_parameters(rows, new);
        }
        rows.switch(
            "Block ads and trackers",
            "Stops requests that EasyList and EasyPrivacy name. The lists, by the EasyList authors, are part of Aegis and as old as this version. Some ads and trackers still get through.",
            &mut new.block_ads,
            usual.block_ads,
        );
        if new.block_ads {
            self.site_list(
                rows,
                "Sites where ads and trackers are allowed",
                "If something is missing on a site, add it here and reload it. Separated by spaces.",
                &mut new.ads_allowed,
            );
        }
        self.site_list(
            rows,
            "Sites where other sites may use cookies",
            "Sites inside a page of another site get no cookies and no storage. If a sign-in or payment field on a site does not work, add that site here and reload it. Separated by spaces.",
            &mut new.cross_site_cookies,
        );
        let encrypted = "Refuses pages and parts of pages that are not encrypted.";
        if self.preset.https_only() {
            rows.fixed("HTTPS only", &format!("{encrypted} Always on here."), true);
        } else if self.cell.keeps_data() {
            let about = format!("{encrypted} Takes effect after a restart.");
            rows.switch("HTTPS only", &about, &mut new.https_only, usual.https_only);
        }
        let plain = "Turns off WebAssembly and the speed-ups of the script engine, where attacks often start. Heavy pages get slower.";
        if self.preset.surface >= crate::preset::Surface::S3 {
            rows.fixed("Plain scripts", &format!("{plain} Always on here."), true);
        } else if self.cell.keeps_data() {
            let about = format!("{plain} Takes effect after a restart.");
            rows.switch(
                "Plain scripts",
                &about,
                &mut new.plain_scripts,
                usual.plain_scripts,
            );
        }
        if self.cell.keeps_data() {
            let mut keeps = new.keeps_history(self.preset);
            let own = usual.keeps_history(self.preset);
            rows.switch(
                "Keep a history",
                "On this computer only, locked to your Windows account.",
                &mut keeps,
                own,
            );
            if keeps != new.keeps_history(self.preset) {
                new.keep_history = (keeps != own).then_some(keeps);
            }
            rows.choice(
                "Forget history after",
                "",
                &mut new.history_days,
                &usual.history_days,
                |ui, value| {
                    let all = numbers(&[1, 7, 30, 90, 365, 3650], |n| match n {
                        1 => "1 day".into(),
                        3650 => "10 years".into(),
                        n => format!("{n} days"),
                    });
                    let other = format!("{value} days");
                    list(ui, "Forget history after", value, &all, &other);
                },
            );
            rows.switch(
                "Forget everything when this window closes",
                "Clears history, cookies, storage of sites, the list of downloads and open tabs. Bookmarks, settings, files and the audit log stay.",
                &mut new.forget_on_close,
                usual.forget_on_close,
            );
        }
        if self.preset.has_modules() {
            rows.choice(
                "A site is old after",
                "Session Sweeper offers to clear sites that you did not visit for this long.",
                &mut new.sweep_after_days,
                &usual.sweep_after_days,
                |ui, value| {
                    let days = egui::DragValue::new(value).range(1..=365).suffix(" days");
                    called(ui.add(days), "A site is old after");
                },
            );
            rows.item(
                "Sites the Sweeper leaves alone",
                "Separated by spaces, such as example.com example.org.",
                |ui| {
                    let mut text = new.sweep_keep.join(" ");
                    self.typed(
                        ui,
                        "Sites the Sweeper leaves alone",
                        &mut text,
                        "None",
                        |_| Ok(()),
                    );
                    new.sweep_keep = text.split_whitespace().map(str::to_lowercase).collect();
                },
            );
        }
        if self.preset.uses_tor() {
            let about = "Names of sites are looked up through Tor.";
            rows.item("DNS server", about, |ui| {
                ui.weak("Not used here");
            });
        } else if self.cell.keeps_data() {
            let known = RESOLVERS.iter().any(|(_, url)| *url == new.dns_resolver);
            rows.choice(
                "DNS server",
                "Learns the names of the sites you visit, over an encrypted connection. Takes effect after a restart.",
                &mut new.dns_resolver,
                &usual.dns_resolver,
                |ui, value| {
                    let all: Vec<_> = RESOLVERS
                        .iter()
                        .map(|(name, url)| ((*url).to_owned(), (*name).to_owned()))
                        .collect();
                    list(ui, "DNS server", value, &all, "Another one");
                },
            );
            let about = if known {
                "Or type another one. It has to contain a number instead of a name."
            } else {
                "It has to contain a number instead of a name."
            };
            rows.item("Address of the DNS server", about, |ui| {
                self.typed(
                    ui,
                    "Address of the DNS server",
                    &mut new.dns_resolver,
                    "",
                    |text| relay::resolver(text).map(drop).map_err(|e| e.to_string()),
                );
            });
        }
        rows.item(
            "Audit log",
            "What Aegis blocked, handed over or changed.",
            |ui| self.command(ui, "Show", Action::AuditLog),
        );
    }

    fn site_list(
        &mut self,
        rows: &mut Rows,
        name: &'static str,
        about: &str,
        sites: &mut Vec<String>,
    ) {
        rows.item(name, about, |ui| {
            let mut text = sites.join(" ");
            self.typed(ui, name, &mut text, "None", |text| sites_in(text).map(drop));
            if let Ok(new) = sites_in(&text) {
                *sites = new;
            }
        });
    }

    /// Parameters that Link Cleaner leaves alone, each for one site.
    fn kept_parameters(&mut self, rows: &mut Rows, new: &mut Settings) {
        let mut text: Vec<_> = new
            .link_cleaner_keep
            .iter()
            .flat_map(|(site, names)| names.iter().map(move |name| format!("{site}:{name}")))
            .collect();
        text.sort();
        let before = text.join(" ");
        let mut after = before.clone();
        rows.item(
            "Parameters Link Cleaner keeps",
            "Site and name, separated by spaces, such as example.com:ref.",
            |ui| {
                self.typed(
                    ui,
                    "Parameters Link Cleaner keeps",
                    &mut after,
                    "None",
                    |text| {
                        let fine = |part: &str| {
                            part.split_once(':')
                                .is_some_and(|(site, name)| site.contains('.') && !name.is_empty())
                        };
                        match text.split_whitespace().all(fine) {
                            true => Ok(()),
                            false => Err("Write each one like example.com:ref.".into()),
                        }
                    },
                );
            },
        );
        if after != before {
            new.link_cleaner_keep.clear();
            for (site, name) in after.split_whitespace().filter_map(|p| p.split_once(':')) {
                let names = new.link_cleaner_keep.entry(site.to_lowercase());
                names.or_default().push(name.to_owned());
            }
        }
    }

    fn command(&mut self, ui: &mut Ui, label: &str, action: Action) {
        if ui.button(label).clicked() {
            self.actions.push(Do::Run(action));
        }
    }

    fn site_data(&mut self, rows: &mut Rows) {
        rows.item(
            "Clear all sites",
            "Deletes the cookies and storage of every site. You will be signed out everywhere in this window.",
            |ui| {
                if ui.button("Clear all...").clicked() {
                    let choice = super::Clear {
                        hours: None,
                        history: false,
                        downloads: false,
                        tabs: false,
                        sites: true,
                        cache: true,
                    };
                    let text = "You will be signed out of every site. This cannot be undone.";
                    let ask = confirm("Clear all sites?", text, "Clear all", Do::Clear(choice));
                    self.actions.push(ask);
                }
            },
        );
        if self.preset.has_modules() {
            rows.item(
                "Clear sites you no longer visit",
                "Session Sweeper shows them before it clears anything.",
                |ui| self.command(ui, "Look for them", Action::SweepSites),
            );
        }
        let engine = self.engine;
        let sites = self.pages.sites.get_or_insert_with(|| engine.sites());
        if sites.is_empty() {
            rows.item(
                "No site has data here",
                "Sites store it when you visit them.",
                |_| {},
            );
        }
        let mut cleared = None;
        for (site, kinds, last) in sites.iter() {
            let last = match last {
                Some(last) => format!("last visit {}", ago(now().saturating_sub(*last))),
                None => "only as a part of other pages".into(),
            };
            rows.item(site, &format!("{kinds}; {last}"), |ui| {
                if ui.button("Clear").clicked() {
                    cleared = Some(site.clone());
                }
            });
        }
        if let Some(site) = cleared {
            self.actions.push(Do::Sweep(vec![site]));
        }
    }

    fn download_settings(&mut self, rows: &mut Rows, new: &mut Settings, usual: &Settings) {
        let folder = new
            .downloads_dir
            .clone()
            .unwrap_or_else(|| self.downloads_dir.to_owned());
        let shown = folder.display().to_string();
        rows.choice(
            "Folder",
            &shown,
            &mut new.downloads_dir,
            &usual.downloads_dir,
            |ui, _| {
                if ui.button("Change...").clicked() {
                    self.actions.push(Do::PickDownloads);
                }
                if ui.button("Open").clicked() {
                    self.actions.push(Do::ShowFile(folder));
                }
            },
        );
        rows.fixed(
            "Ask before every download",
            "And hold back files whose name or content is suspicious. Always on.",
            true,
        );
        rows.item("Your downloads", "The list of files.", |ui| {
            self.command(ui, "Show", Action::Downloads);
        });
    }

    fn cells(&mut self, rows: &mut Rows, new: &mut Settings) {
        if matches!(self.cell.kind, Kind::Named(_)) {
            rows.item(
                "Color of this Cell",
                "Marks its window, so that you know where you are.",
                |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (index, (name, color)) in CELL_COLORS.iter().enumerate().rev() {
                        let on = new.cell_color % CELL_COLORS.len() == index;
                        let edge = if on { colors().text } else { *color };
                        let button = Button::new(white(name))
                            .fill(*color)
                            .stroke(egui::Stroke::new(2.0_f32, edge));
                        if option(ui, on, button).clicked() {
                            new.cell_color = index;
                        }
                    }
                },
            );
        }
        rows.item(
            "Open or create a Cell",
            "A separate window with its own cookies, history and settings.",
            |ui| self.command(ui, "Open...", Action::OpenCell),
        );
        let engine = self.engine;
        let cells = self
            .pages
            .cells
            .get_or_insert_with(|| cell::named(&engine.base()));
        if cells.is_empty() {
            rows.item("You have no named Cells yet", "", |_| {});
        }
        for cell in cells.iter() {
            let here = *cell == self.cell;
            let about = if here { "This window" } else { "" };
            rows.item(&cell.label(), about, |ui| {
                if here {
                    return;
                }
                if ui.button("Delete...").clicked() {
                    self.actions.push(confirm(
                        &format!("Delete {}?", cell.label()),
                        "Its cookies, history, bookmarks, settings and audit log are deleted from this computer. Files you downloaded stay. This cannot be undone.",
                        "Delete it",
                        Do::DeleteCell(cell.clone()),
                    ));
                }
                if ui.button("Open").clicked() {
                    self.actions.push(Do::OpenCell(cell.id()));
                }
            });
        }
    }

    fn shortcuts(&mut self, rows: &mut Rows, new: &mut Settings) {
        rows.item(
            "Put all keys back",
            "Click the keys of a command to change them.",
            |ui| {
                let changed = !new.shortcuts.is_empty();
                if ui.add_enabled(changed, Button::new("Put back")).clicked() {
                    new.shortcuts.clear();
                }
            },
        );
        let scope = self.scope();
        for command in COMMANDS.iter().filter(|c| c.is_available(scope)) {
            let waits = self.pages.capturing == Some(command.id);
            let about = match &self.pages.capture_error {
                Some(e) if waits => e.clone(),
                _ => command.description.to_owned(),
            };
            rows.item(command.title, &about, |ui| {
                let changed = new.shortcuts.contains_key(command.id);

                let keys = keys_of(command, &new.shortcuts).to_owned();
                if icon_button(ui, !keys.is_empty(), icon::CLOSE, "Use no keys").clicked() {
                    new.shortcuts.insert(command.id.into(), String::new());
                }
                let text = match keys.as_str() {
                    _ if waits => "Press the keys, or Esc",
                    "" => "None",
                    keys => keys,
                };
                let button = Button::selectable(waits, text)
                    .frame_when_inactive(true)
                    .min_size(vec2(150.0, 0.0));
                if ui.add(button).clicked() {
                    self.pages.capturing = (!waits).then_some(command.id);
                    self.pages.capture_error = None;
                    *self.page_has_keys = false;
                }
                if changed && icon_button(ui, true, icon::UNDO, "Put back").clicked() {
                    new.shortcuts.remove(command.id);
                }
            });
        }
    }

    fn notices(&mut self, rows: &mut Rows, new: &mut Settings, usual: &Settings) {
        rows.choice(
            "Hide a notice after",
            "Of the messages above the page. Questions and warnings stay until you answer them.",
            &mut new.notice_seconds,
            &usual.notice_seconds,
            |ui, value| {
                let all = numbers(&[0, 5, 10, 20, 60], |n| match n {
                    0 => "Never".into(),
                    n => format!("{n} seconds"),
                });
                let other = format!("{value} seconds");
                list(ui, "Hide a notice after", value, &all, &other);
            },
        );
        rows.item(
            "Notices of this session",
            "Kept until the window closes.",
            |ui| {
                let some = !self.notices.is_empty();
                if ui.add_enabled(some, Button::new("Clear")).clicked() {
                    self.actions.push(Do::ClearNotices);
                }
            },
        );
        for (time, text) in self.notices {
            let when = Local::from(*time).time(self.settings.iso_dates);
            rows.item(text, &when, |_| {});
        }
    }

    fn data(&mut self, rows: &mut Rows) {
        rows.item(
            "Clear browsing data",
            "History, cookies, downloads and more. You choose what and how far back.",
            |ui| self.command(ui, "Choose...", Action::ClearData),
        );
        rows.item(
            "Back up settings and bookmarks",
            "Saves them to a file of your choice. The file is not encrypted. It holds no history, cookies or passwords.",
            |ui| {
                if ui.button("Back up...").clicked() {
                    self.actions.push(Do::BackUp);
                }
            },
        );
        rows.item(
            "Restore a backup",
            "Shows what changes before it does anything.",
            |ui| {
                if ui.button("Restore...").clicked() {
                    self.actions.push(Do::PickBackup);
                }
            },
        );
        if self.cell.keeps_data() {
            rows.item(
                "Bookmarks of other browsers",
                "Reads and writes the HTML file that Firefox, Chrome and Edge use.",
                |ui| {
                    if ui.button("Export...").clicked() {
                        self.actions.push(Do::ExportBookmarks);
                    }
                    if ui.button("Import...").clicked() {
                        self.actions.push(Do::ImportBookmarks);
                    }
                },
            );
        }
        let folder = self.engine.with_profile(|p| p.dir.clone());
        rows.item(
            "Folder of this window",
            &folder.display().to_string(),
            |ui| {
                if ui.button("Open").clicked() {
                    self.actions.push(Do::ShowFile(folder.clone()));
                }
            },
        );
        rows.item(
            "Put all settings back",
            "Bookmarks, history and cookies stay.",
            |ui| {
                if ui.button("Put back...").clicked() {
                    self.actions.push(confirm(
                        "Put all settings back?",
                        "Every setting of this window gets its usual value, also your shortcuts and lists.",
                        "Put back",
                        Do::Set(Box::default()),
                    ));
                }
            },
        );
    }

    fn developer(&mut self, rows: &mut Rows, new: &mut Settings, usual: &Settings) {
        if self.preset.is_banking() {
            rows.fixed(
                "Developer tools",
                "Not in Banking, where nobody should be able to talk you into pasting a script.",
                false,
            );
            return;
        }
        rows.switch(
            "Developer tools",
            "Console, requests, storage and timing of the page in front. Records only while this is on, and only in memory. Values that could sign somebody in are left out.",
            &mut new.developer,
            usual.developer,
        );
        if self.settings.developer {
            let keys = self.keys(Action::Developer).to_owned();
            rows.item("Open the tools", &keys, |ui| {
                self.command(ui, "Open or close", Action::Developer);
            });
        }
    }

    fn about(&mut self, rows: &mut Rows, new: &mut Settings) {
        let version = format!(
            "Version {}, a preview. Built on Servo 0.9.0.",
            update::VERSION
        );
        rows.item("Aegis by Kavryn", &version, |ui| {
            self.command(ui, "About", Action::About);
        });
        rows.item(
            "Updates",
            "GitHub sees your IP address when Aegis asks.",
            |ui| self.command(ui, "Check now", Action::Updates),
        );
        if self.cell.keeps_data() {
            rows.switch(
                "Check each time this window opens",
                "GitHub then also sees when you use Aegis.",
                &mut new.check_updates,
                false,
            );
        }
        rows.item(
            "Accounts and sync",
            "Aegis has none. What it keeps stays on this computer.",
            |_| {},
        );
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
            let by_day = matches!(page.filter.sort, Sort::Newest | Sort::Oldest);
            let mut day = String::new();
            for (index, found) in page.found.iter().enumerate() {
                if by_day {
                    let own = system::day_name(found.time, time, iso);
                    if own != day {
                        day.clone_from(&own);
                        page.rows.push(Row::Day(own));
                    }
                }
                page.rows.push(Row::Visit(index));
            }
            // What is no longer on screen must not be deleted with the rest.
            let shown: BTreeSet<u64> = page.found.iter().flat_map(|f| f.ids.clone()).collect();
            page.selected.retain(|id| shown.contains(id));
            page.made = Some(made);
        }
        ui.horizontal_wrapped(|ui| {
            ui.heading("History");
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
            ];
            list(ui, "Order", &mut page.filter.sort, &sorts, "");
            let some = !page.found.is_empty();
            if ui.add_enabled(some, Button::new("Export...")).clicked() {
                actions.push(Do::ExportHistory(page.found.clone()));
            }
            if ui.button("Clear...").clicked() {
                actions.push(Do::Run(Action::ClearData));
            }
        });
        if !page.found.is_empty() {
            ui.horizontal_wrapped(|ui| {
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
                let button = ui.add_enabled(chosen > 0, Button::new(delete));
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
            } else if self.settings.keeps_history(self.preset) {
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
        ScrollArea::vertical()
            .id_salt("history")
            .auto_shrink([false, false])
            .show_rows(ui, height, rows.len(), |ui, shown| {
                for row in &rows[shown] {
                    match row {
                        Row::Day(day) => {
                            let place = vec2(ui.available_width(), height);
                            ui.allocate_ui_with_layout(
                                place,
                                Layout::left_to_right(Align::Max),
                                |ui| ui.strong(day.as_str()),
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
        let marks = self.engine.with_profile(|p| p.bookmarks.clone());
        ui.horizontal_wrapped(|ui| {
            ui.heading("Bookmarks");
            if !marks.is_empty() {
                ui.weak(format!("{} in all", marks.len()));
            }
        });
        ui.horizontal_wrapped(|ui| {
            let focus = &mut self.pages.focus_search;
            search_field(
                ui,
                &mut self.pages.search,
                focus,
                "Search titles and addresses",
            );
            if ui.button("Import...").clicked() {
                self.actions.push(Do::ImportBookmarks);
            }
            let some = !marks.is_empty();
            if ui.add_enabled(some, Button::new("Export...")).clicked() {
                self.actions.push(Do::ExportBookmarks);
            }
        });
        ui.add_space(6.0);
        if marks.is_empty() {
            let text = "Press the star in the address bar to keep a page, or import a file.";
            return empty(ui, icon::STAR, "No bookmarks yet", text);
        }
        let search = self.pages.search.to_lowercase();
        let found: Vec<_> = marks
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                let text = format!("{} {}", m.title, m.url).to_lowercase();
                search.split_whitespace().all(|word| text.contains(word))
            })
            .collect();
        if found.is_empty() {
            return empty(ui, icon::SEARCH, "Nothing found", "Try fewer words.");
        }
        if let Some((old, title, address)) = &mut self.pages.editing {
            let (mut save, mut cancel) = (false, false);
            Frame::NONE
                .fill(colors().raised)
                .corner_radius(7.0)
                .inner_margin(12.0)
                .show(ui, |ui| {
                    egui::Grid::new("bookmark").num_columns(2).show(ui, |ui| {
                        for (name, text) in [("Title", &mut *title), ("Address", &mut *address)] {
                            let label = ui.label(name);
                            let width = (ui.available_width() - 20.0).clamp(160.0, 560.0);
                            let field = TextEdit::singleline(text)
                                .margin(Margin::symmetric(8, 6))
                                .desired_width(width);
                            ui.add(field).labelled_by(label.id);
                            ui.end_row();
                        }
                    });
                    ui.horizontal(|ui| {
                        save = ui.add(primary("Save")).clicked();
                        cancel = ui.button("Cancel").clicked();
                    });
                });
            ui.add_space(6.0);
            if save {
                let new = (title.clone(), address.clone());
                self.actions.push(Do::EditBookmark(old.clone(), Some(new)));
            } else if cancel {
                self.pages.editing = None;
            }
        }
        let height = ui.spacing().interact_size.y.max(26.0);
        let all = search.trim().is_empty();
        ScrollArea::vertical()
            .id_salt("bookmarks")
            .auto_shrink([false, false])
            .show_rows(ui, height, found.len(), |ui, shown| {
                for (index, mark) in &found[shown] {
                    let size = vec2(ui.available_width(), height);
                    let row = |ui: &mut Ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let forget = Do::EditBookmark(mark.url.clone(), None);
                        if icon_button(ui, true, icon::DELETE, "Remove").clicked() {
                            self.actions.push(forget);
                        }
                        if icon_button(ui, true, icon::EDIT, "Change").clicked() {
                            let mark = (*mark).clone();
                            self.pages.editing = Some((mark.url.clone(), mark.title, mark.url));
                        }
                        // In a part of the list, the place would mislead.
                        if icon_button(ui, all && *index > 0, icon::UP, "Move up").clicked() {
                            self.actions.push(Do::RaiseBookmark(*index));
                        }
                        link_row(ui, self.actions, &mark.title, &mark.url);
                    };
                    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), row);
                }
            });
    }

    // ---- Downloads ----

    fn downloads_page(&mut self, ui: &mut Ui) {
        let records = self.engine.with_profile(|p| p.downloads.clone());
        ui.heading("Downloads");
        ui.horizontal_wrapped(|ui| {
            let focus = &mut self.pages.focus_search;
            search_field(ui, &mut self.pages.search, focus, "Search names and sites");
            let folder = self.settings.downloads_dir.as_deref();
            let folder = folder.unwrap_or(self.downloads_dir).to_owned();
            if ui.button("Open the folder").clicked() {
                self.actions.push(Do::ShowFile(folder));
            }
            let done = records.iter().any(|r| r.state != State::Running);
            let button = ui
                .add_enabled(done, Button::new("Clear the list"))
                .on_hover_text("The files stay where they are");
            if button.clicked() {
                self.actions.push(Do::ForgetDownloads);
            }
        });
        ui.add_space(6.0);
        let search = self.pages.search.to_lowercase();
        let found: Vec<_> = records
            .iter()
            .rev()
            .filter(|r| {
                let text = format!("{} {}", r.name, r.url).to_lowercase();
                search.split_whitespace().all(|word| text.contains(word))
            })
            .collect();
        if records.is_empty() {
            let text = "Files you download in this window appear here.";
            return empty(ui, icon::DOWNLOAD, "No downloads yet", text);
        }
        if found.is_empty() {
            return empty(ui, icon::SEARCH, "Nothing found", "Try fewer words.");
        }
        let (time, iso) = (now(), self.settings.iso_dates);
        ScrollArea::vertical()
            .id_salt("downloads")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(900.0));
                let mut day = String::new();
                for record in found {
                    let own = system::day_name(record.time, time, iso);
                    if own != day {
                        ui.add_space(6.0);
                        ui.strong(&own);
                        day = own;
                    }
                    self.download_line(ui, record, false);
                    ui.separator();
                }
            });
    }
}

/// A title with its site, which opens the page in a new tab.
fn link_row(ui: &mut Ui, actions: &mut Vec<Do>, title: &str, address: &str) -> egui::Response {
    let site = Url::parse(address).ok().and_then(|u| site_of(&u));
    let site = RichText::new(site.unwrap_or_default())
        .small()
        .color(colors().quiet);
    let row = Button::new(shorten(title, 160))
        .right_text(site)
        .frame_when_inactive(false)
        .truncate()
        .min_size(ui.available_size());
    let button = ui.add(row).on_hover_text(shorten(address, 300));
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
            super::view::write_in(ui, place, Layout::left_to_right(Align::Center), when);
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
                    if ui.button("Copy address").clicked() {
                        actions.push(Do::Copy(found.url.clone()));
                    }
                    if ui.button("Open").clicked() {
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
