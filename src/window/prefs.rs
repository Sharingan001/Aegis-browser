//! The settings. Every change takes effect at once, unless its line says that it waits for a
//! restart.

use egui::{
    Align, Button, Color32, Frame, Layout, Margin, RichText, ScrollArea, Sense, TextEdit,
    TextStyle, Ui, vec2,
};

use super::column::lit_bar;
use super::pages::confirm;
use super::view::{CELL_COLORS, View};
use super::widgets::{
    Chosen, Look, button, button_if, called, colored, combo, empty, faded, icon_button, list,
    name_it, numbers, option, primary, say_chosen, search_field, segments, title, toggle, turn_by,
    write_in,
};
use super::{Do, ago, motion};
use crate::address::sites_in;
use crate::cell::{self, Kind};
use crate::palette::{Action, COMMANDS, Command};
use crate::relay;
use crate::settings::{
    ACCENTS, Background, Density, EXPERIMENTS, Motion, Palette, RESOLVERS, SEARCH, Settings,
    Startup, TabWidth, Theme,
};
use crate::shortcuts::keys_of;
use crate::system::{Local, now};
use crate::theme::{self, colors, icon, size};
use crate::update;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Section {
    #[default]
    General,
    Appearance,
    Start,
    Tabs,
    Search,
    Privacy,
    Permissions,
    Sites,
    Downloads,
    Cells,
    Shortcuts,
    Notices,
    Data,
    Advanced,
    Developer,
    About,
}

/// With a space before those that begin something else.
const BREAKS: [Section; 3] = [Section::Privacy, Section::Shortcuts, Section::Advanced];

pub(super) const SECTIONS: [(Section, &str); 16] = [
    (Section::General, "General"),
    (Section::Appearance, "Appearance"),
    (Section::Start, "Start page"),
    (Section::Tabs, "Tabs"),
    (Section::Search, "Search and address bar"),
    (Section::Privacy, "Privacy and security"),
    (Section::Permissions, "Site permissions"),
    (Section::Sites, "Site data"),
    (Section::Downloads, "Downloads"),
    (Section::Cells, "Cells"),
    (Section::Shortcuts, "Keyboard"),
    (Section::Notices, "Notices"),
    (Section::Data, "Your data"),
    (Section::Advanced, "Advanced"),
    (Section::Developer, "Developer"),
    (Section::About, "About"),
];

const THEMES: [(Theme, &str); 3] = [
    (Theme::System, "As Windows"),
    (Theme::Dark, "Dark"),
    (Theme::Light, "Light"),
];

/// A look that sets several choices at once: name, theme, colors, accent, density, and whether the
/// tabs lie above the page.
type Set = (&'static str, Theme, Palette, usize, Density, bool);

#[rustfmt::skip]
const LOOKS: [Set; 6] = [
    ("Black", Theme::Dark, Palette::Black, 0, Density::Standard, true),
    ("Daylight", Theme::Light, Palette::Black, 0, Density::Standard, true),
    // The usual looks before 0.25.0 and 0.23.0.
    ("Ash", Theme::System, Palette::Ash, 1, Density::Standard, true),
    ("Classic", Theme::System, Palette::Graphite, 2, Density::Standard, true),
    ("Quiet", Theme::Dark, Palette::Carbon, 7, Density::Comfortable, false),
    ("Workbench", Theme::Light, Palette::Stone, 7, Density::Compact, true),
];

/// How wide the picture of a palette is.
const SWATCH: f32 = 62.0;
/// The names of the sections, and the space between them and the settings.
const SIDE: f32 = 216.0;
const BESIDE: f32 = 52.0;
/// How far the light of the pointer reaches: along a line, and to the next ones.
const ALONG: f32 = 320.0;
const ACROSS: f32 = 78.0;

/// Settings are read and compared, so they are larger than the rest and have more air.
fn larger(ui: &mut Ui) {
    let style = ui.style_mut();
    for (name, size) in [
        (TextStyle::Small, 13.25),
        (TextStyle::Body, 15.5),
        (TextStyle::Button, 14.5),
    ] {
        if let Some(font) = style.text_styles.get_mut(&name) {
            font.size = size;
        }
    }
    style.spacing.interact_size.y += 6.0;
    style.spacing.button_padding += vec2(2.0, 1.0);
}

/// A thin line across the settings. The light of the window runs along it with the pointer.
fn thin_line(ui: &Ui, y: f32) {
    let across = ui.max_rect().x_range();
    ui.painter().hline(across, y, theme::line(colors().edge));
    let near = ui.rect_contains_pointer(ui.clip_rect());
    let Some(at) = ui.ctx().pointer_latest_pos().filter(|_| near) else {
        return;
    };
    let strength = 1.0 - (at.y - y).abs() / ACROSS;
    if strength > 0.0 {
        let place = egui::Rangef::new(at.x - ALONG / 2.0, at.x + ALONG / 2.0);
        let seen = ui
            .clip_rect()
            .intersect(ui.max_rect().expand2(vec2(0.0, 2.0)));
        let line = egui::Rect::from_x_y_ranges(place, y - 0.5..=y + 0.75);
        theme::lit_edge(&ui.painter().with_clip_rect(seen), line, strength * 0.9);
    }
}

/// The window in small, as the choices make it. The tabs move to their place in it.
fn picture(ui: &mut Ui, new: &Settings) {
    let c = colors();
    let wide = ui.available_width();
    let (area, _) = ui.allocate_exact_size(vec2(wide, 236.0), Sense::hover());
    let ctx = ui.ctx();
    let above = motion::slide(ctx, "picture: tabs above", new.tabs_above);
    let small = motion::slide(ctx, "picture: only icons", new.small_column);
    let lerp = |a: f32, b: f32, way: f32| a + (b - a) * way;
    let rect = |x: f32, y: f32, w: f32, h: f32| {
        egui::Rect::from_min_size(area.min + vec2(x, y), vec2(w, h))
    };
    let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    painter.rect(
        area,
        14.0,
        c.base,
        theme::line(c.edge),
        egui::StrokeKind::Inside,
    );
    let column = lerp(152.0, 42.0, small);
    let card = rect(
        lerp(column, 34.0, above),
        lerp(9.0, 36.0, above),
        area.width() - lerp(column, 34.0, above) - 9.0,
        area.height() - lerp(9.0, 36.0, above) - 9.0,
    );
    painter.rect(
        card,
        9.0,
        c.page,
        theme::line(c.edge),
        egui::StrokeKind::Inside,
    );
    theme::logo(&painter, rect(10.0, 10.0, 15.0, 15.0));
    let bar = |place: egui::Rect, color: Color32| {
        painter.rect_filled(place, place.height() / 2.0, color);
    };
    for index in 0..3 {
        let next = index as f32;
        let beside = rect(9.0, 36.0 + 27.0 * next, lerp(134.0, 24.0, small), 23.0);
        let row = rect(34.0 + 124.0 * next, 7.0, 118.0, 23.0);
        let tab = egui::Rect::from_min_max(
            beside.min.lerp(row.min, above),
            beside.max.lerp(row.max, above),
        );
        let front = index == 1;
        if front {
            painter.rect_filled(tab, 6.0, c.raised);
            let below = egui::Rect::from_x_y_ranges(tab.x_range(), card.top()..=card.top() + 1.5);
            theme::lit_edge(&painter, below, above);
            let side = egui::Rect::from_center_size(tab.left_center(), vec2(2.0, 11.0));
            painter.rect_filled(side, 1.0, c.light.gamma_multiply(1.0 - above));
        }
        let color = if front { c.text } else { c.quiet };
        let sign =
            egui::Rect::from_center_size(tab.left_center() + vec2(12.0, 0.0), vec2(9.0, 9.0));
        painter.rect_filled(sign, 3.0, color.gamma_multiply(0.85));
        let words = (tab.width() - 40.0).min(if front { 62.0 } else { 48.0 });
        if words > 6.0 {
            let words =
                egui::Rect::from_min_size(sign.right_center() + vec2(8.0, -2.0), vec2(words, 4.0));
            bar(words, color.gamma_multiply(0.7));
        }
    }
    let inside = |x: f32, y: f32, w: f32, h: f32| {
        egui::Rect::from_min_size(card.min + vec2(x, y), vec2(w, h))
    };
    let address = (card.width() * 0.42).min(260.0);
    let field = inside((card.width() - address) / 2.0, 8.0, address, 19.0);
    painter.rect_filled(field, 6.0, c.surface);
    bar(
        egui::Rect::from_center_size(field.center(), vec2(address * 0.4, 4.0)),
        c.quiet,
    );
    let under = card.top() + 35.0;
    painter.hline(card.x_range(), under, theme::line(c.edge));
    // The letters show the font, and the button the color of what Aegis recommends.
    let text = |x: f32, y: f32, words: &str, font: egui::FontId, color: Color32| {
        painter.text(
            card.min + vec2(x, y),
            egui::Align2::LEFT_TOP,
            words,
            font,
            color,
        );
    };
    text(30.0, 54.0, "Aa", theme::headline(46.0), c.text);
    let plain = egui::FontId::proportional(14.0);
    text(
        118.0,
        64.0,
        "Text in this font",
        theme::strong(17.0),
        c.text,
    );
    text(118.0, 88.0, "Smaller text below it", plain, c.quiet);
    let button = inside(118.0, 118.0, 92.0, 27.0);
    painter.rect_filled(button, 7.0, c.primary);
    bar(
        egui::Rect::from_center_size(button.center(), vec2(44.0, 4.0)),
        c.on_primary,
    );
    let other = inside(218.0, 118.0, 92.0, 27.0);
    painter.rect(
        other,
        7.0,
        c.raised,
        theme::line(c.edge),
        egui::StrokeKind::Inside,
    );
    bar(
        egui::Rect::from_center_size(other.center(), vec2(44.0, 4.0)),
        c.text,
    );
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
    let (area, button) = ui.allocate_exact_size(vec2(SWATCH, 60.0), Sense::click());
    button
        .widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, name));
    let over = button.hovered() || button.has_focus();
    let over = motion::state(ui.ctx(), button.id, over);
    let front = motion::state(ui.ctx(), button.id.with("on"), on);
    let part = |x: f32, y: f32, width: f32, height: f32| {
        egui::Rect::from_min_size(area.min + vec2(x, y), vec2(width, height))
    };
    let painter = ui.painter();
    let window = part(0.0, 0.0, SWATCH, 40.0);
    painter.rect_filled(window, 7.0, c.base);
    painter.rect_filled(part(6.0, 5.0, 5.0, 5.0), 2.5, c.accent);
    painter.rect_filled(part(15.0, 5.0, 41.0, 5.0), 2.5, c.raised);
    painter.rect(
        part(6.0, 14.0, 50.0, 21.0),
        4.0,
        c.page,
        theme::line(c.edge),
        egui::StrokeKind::Inside,
    );
    painter.rect_filled(part(12.0, 20.0, 28.0, 3.0), 1.5, c.text);
    painter.rect_filled(part(12.0, 26.0, 19.0, 3.0), 1.5, c.quiet);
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
    write_in(ui, part(0.0, 42.0, SWATCH, 18.0), below, text);
    button
}
/// Lays out the rows of the settings in groups, and hides those that a search does not ask for.
struct Rows<'a> {
    ui: &'a mut Ui,
    /// What was searched, in small letters.
    words: Vec<String>,
    section: &'static str,
    /// The section and the group, shown before the next row that matches.
    heading: Option<&'static str>,
    group: Option<&'static str>,
    /// Rows of the group were drawn already.
    open: bool,
    any: bool,
    /// The name of the section was drawn last.
    fresh: bool,
    /// How wide the controls of the next row are, where they need more than usual.
    needs: f32,
    /// Above and below each row. Less where there are very many.
    air: i8,
}

impl Rows<'_> {
    fn section(&mut self, title: &'static str) {
        self.end();
        self.section = title;
        self.air = 17;
        self.heading = Some(title);
        self.group = None;
    }

    /// Begins a group with a name of its own.
    fn group(&mut self, title: &'static str) {
        self.end();
        self.group = Some(title);
    }

    /// Draws the line below the last row of a group.
    fn end(&mut self) {
        if std::mem::take(&mut self.open) {
            thin_line(self.ui, self.ui.cursor().min.y);
        }
    }

    /// The name of the section, before the first thing in it.
    fn head(&mut self) {
        let Some(heading) = self.heading.take() else {
            return;
        };
        // Among what was found, each section is one of several.
        let size = if self.words.is_empty() { 30.0 } else { 24.0 };
        self.ui.add_space(if self.any { 52.0 } else { 0.0 });
        self.ui
            .label(RichText::new(heading).font(theme::headline(size)));
        self.ui.add_space(14.0);
        self.any = true;
        self.fresh = true;
    }

    fn matches(&self, title: &str, about: &str) -> bool {
        let group = self.group.unwrap_or_default();
        let text = format!("{title} {about} {} {group}", self.section).to_lowercase();
        self.words.iter().all(|word| text.contains(word))
    }

    /// One line: what it is on the left, and what the user can do on the right.
    fn item(&mut self, title: &str, about: &str, add: impl FnOnce(&mut Ui)) {
        let needs = std::mem::take(&mut self.needs);
        if !self.matches(title, about) {
            return;
        }
        self.ui.spacing_mut().item_spacing.y = 0.0;
        self.head();
        let ui = &mut *self.ui;
        if !std::mem::replace(&mut self.open, true)
            && let Some(group) = self.group.take()
        {
            ui.add_space(if self.fresh { 8.0 } else { 40.0 });
            ui.label(RichText::new(group).font(theme::strong(18.0)));
            ui.add_space(12.0);
        }
        self.fresh = false;
        thin_line(ui, ui.cursor().min.y);
        Frame::NONE
            .inner_margin(Margin::symmetric(0, self.air))
            .show(ui, |ui| row(ui, title, about, needs, add));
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
            if value != usual {
                let name = format!("Reset: {title}");
                if icon_button(ui, true, icon::UNDO, &name).clicked() {
                    value.clone_from(usual);
                }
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

    /// A line that only says how something is.
    fn fact(&mut self, title: &str, about: &str, value: &str) {
        self.item(title, about, |ui| {
            ui.weak(value);
        });
    }
}

/// The text of a row beside its controls, or above them where there is little room.
fn row(ui: &mut Ui, title: &str, about: &str, needs: f32, add: impl FnOnce(&mut Ui)) {
    ui.set_min_width(ui.available_width());
    let text = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(title);
        if !about.is_empty() {
            ui.label(RichText::new(about).small().color(colors().quiet));
        }
    };
    let width = ui.available_width();
    let left = (width * 0.56).min(width - needs - 12.0);
    if width < 500.0 || left < 180.0 {
        text(ui);
        ui.add_space(10.0);
        ui.horizontal_wrapped(add);
        return;
    }
    let start = ui.cursor().min;
    let below = Layout::top_down(Align::Min);
    let left = ui.allocate_ui_with_layout(vec2(left, 0.0), below, |ui| {
        ui.set_width(left);
        text(ui);
    });
    // Beside the text, in the middle of its height.
    let text = left.response.rect;
    let height = text.height().max(ui.spacing().interact_size.y);
    let mut area = egui::Rect::from_min_size(start, vec2(width, height));
    if text.height() < height {
        // A single line of text stands in the middle, too.
        area = area.translate(vec2(0.0, (text.height() - height) / 2.0));
    }
    area.min.x = text.right() + 20.0;
    let beside = Layout::right_to_left(Align::Center);
    let mut right = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(beside));
    add(&mut right);
    ui.advance_cursor_after_rect(text.union(right.min_rect()));
}

impl View<'_> {
    pub fn settings_page(&mut self, ui: &mut Ui) {
        larger(ui);
        let searching = !self.pages.search.trim().is_empty();
        if ui.available_width() < 760.0 {
            self.settings_head(ui);
            ui.add_space(14.0);
            let now = SECTIONS.iter().find(|(s, _)| *s == self.pages.section);
            let list = combo("section")
                .selected_text(now.map_or("", |(_, name)| name))
                .show_ui(ui, |ui| self.sections(ui, searching));
            called(list.response, "Section");
            ui.add_space(18.0);
            self.waits_for_restart(ui);
            return self.settings_rows(ui, searching);
        }
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.horizontal_top(|ui| {
            let space = vec2(SIDE, ui.available_height());
            ui.allocate_ui_with_layout(space, Layout::top_down(Align::Min), |ui| {
                ui.set_width(SIDE);
                self.settings_head(ui);
                ui.add_space(18.0);
                ScrollArea::vertical()
                    .id_salt("sections")
                    .auto_shrink([false, true])
                    .show(ui, |ui| self.sections(ui, searching));
            });
            ui.add_space(BESIDE);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                self.waits_for_restart(ui);
                self.settings_rows(ui, searching);
            });
        });
    }

    /// What this page is, for which window, and the field that finds a setting.
    fn settings_head(&mut self, ui: &mut Ui) {
        title(ui, "Settings");
        ui.add_space(4.0);
        let who = match self.cell.name() {
            Some(name) => format!("For the Cell {name} ({}).", self.preset.label),
            None => format!("For the {} window.", self.preset.label),
        };
        let kept = if self.cell.keeps_data() {
            "Each preset and Cell has its own settings."
        } else {
            "This window forgets its settings when it closes."
        };
        let about = RichText::new(format!("{who} {kept}")).small();
        ui.label(about.color(colors().quiet));
        ui.add_space(14.0);
        let (text, focus) = (&mut self.pages.search, &mut self.pages.focus_search);
        search_field(ui, text, focus, "Search the settings", 400.0);
    }

    fn waits_for_restart(&mut self, ui: &mut Ui) {
        let waits = self.settings.needs_restart(self.applied) && self.cell.keeps_data();
        let shown = motion::open(ui.ctx(), "restart shown", waits);
        if waits {
            ui.scope(|ui| {
                ui.multiply_opacity(shown.max(0.05));
                Frame::NONE
                    .fill(colors().raised)
                    .stroke(theme::line(colors().edge))
                    .corner_radius(size::ROUND_LARGE)
                    .inner_margin(Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Some changes take effect after a restart.");
                            if primary(ui, "Restart now").clicked() {
                                self.actions.push(Do::Restart);
                            }
                        });
                    });
            });
            ui.add_space(20.0);
        }
    }

    /// The names of the sections. The one on screen steps aside for the light beside it.
    fn sections(&mut self, ui: &mut Ui, searching: bool) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let c = colors();
        let mut chosen = Chosen::new(ui, egui::Id::new("section on screen"));
        for (section, name) in SECTIONS {
            if BREAKS.contains(&section) {
                ui.add_space(12.0);
            }
            let on = self.pages.section == section && !searching;
            let space = vec2(ui.available_width().max(200.0), 31.0);
            let (area, line) = ui.allocate_exact_size(space, Sense::click());
            name_it(&line, egui::WidgetType::Button, true, name);
            say_chosen(&line, on);
            chosen.see(on, area);
            let front = motion::state(ui.ctx(), line.id.with("front"), on);
            let over = line.hovered() || line.has_focus();
            let over = motion::state(ui.ctx(), line.id, over);
            if line.has_focus() {
                let edge = theme::line(c.accent);
                let around = area.shrink2(vec2(0.0, 2.0));
                ui.painter()
                    .rect_stroke(around, size::ROUND, edge, egui::StrokeKind::Inside);
            }
            let at =
                area.left_center() + vec2(1.0 + 15.0 * front + 3.0 * over * (1.0 - front), 0.0);
            let font = if on {
                theme::strong(15.0)
            } else {
                egui::FontId::proportional(15.0)
            };
            let color = c.quiet.lerp_to_gamma(c.text, front.max(over));
            ui.painter()
                .text(at, egui::Align2::LEFT_CENTER, name, font, color);
            if line.clicked() {
                self.pages.section = section;
                self.pages.search.clear();
                self.pages.capturing = None;
                self.pages.sites = None;
                self.pages.cells = None;
            }
        }
        if let Some(now) = chosen.draw(ui, Color32::TRANSPARENT) {
            lit_bar(ui.painter(), now.translate(vec2(1.0, 0.0)));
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
        let what = (salt as usize, searching);
        let scroll = ScrollArea::vertical()
            .id_salt(("settings", what))
            .auto_shrink([false, false]);
        motion::cascade(ui, "section", what, motion::RISE, |ui| {
            scroll.show(ui, |ui| {
                turn_by(ui, self.pages.wheel);
                ui.set_max_width(ui.available_width().min(size::PAGE));
                let mut rows = Rows {
                    ui,
                    words: search.split_whitespace().map(str::to_owned).collect(),
                    section: "",
                    heading: None,
                    group: None,
                    open: false,
                    any: false,
                    fresh: false,
                    needs: 0.0,
                    air: 17,
                };
                for (section, name) in SECTIONS {
                    if searching || section == self.pages.section {
                        rows.section(name);
                        self.section(&mut rows, section, &mut new);
                    }
                }
                rows.end();
                rows.ui.add_space(48.0);
                if !rows.any {
                    empty(
                        rows.ui,
                        icon::SEARCH,
                        "No setting matches",
                        "Try another word, such as \"theme\" or \"history\".",
                    );
                }
            });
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
            Section::Start => self.start_settings(rows, new, &usual),
            Section::Tabs => self.tab_settings(rows, new, &usual),
            Section::Search => self.search_settings(rows, new, &usual),
            Section::Privacy => self.privacy(rows, new, &usual),
            Section::Permissions => self.permissions(rows, new),
            Section::Sites => self.site_data(rows),
            Section::Downloads => self.download_settings(rows, new, &usual),
            Section::Cells => self.cells(rows, new),
            Section::Shortcuts => self.shortcuts(rows, new),
            Section::Notices => self.notices(rows, new, &usual),
            Section::Data => self.data(rows),
            Section::Advanced => self.advanced(rows, new, &usual),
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
                "If you open Aegis with a link, the link opens instead.",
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
                    let known = crate::address::parse_address(text, None);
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
                "Links from other programs open in Standard. You choose this in Windows settings.",
                |ui| {
                    if button(ui, "Choose in Windows").clicked() {
                        self.actions.push(Do::DefaultBrowser);
                    }
                },
            );
        }
        rows.switch(
            "Home button",
            "Beside the address bar. Opens your home page or the start page.",
            &mut new.home_button,
            usual.home_button,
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

    fn search_settings(&mut self, rows: &mut Rows, new: &mut Settings, usual: &Settings) {
        if self.preset.is_banking() {
            rows.fixed(
                "Search from the address bar",
                "Off in Banking, so a mistyped address is not sent as a search.",
                false,
            );
        } else {
            let known = SEARCH.iter().any(|(_, url)| *url == new.search);
            let custom = "https://example.com/?q=%s";
            rows.choice(
                "Search engine",
                "Receives what you type in the address bar when you press Enter, not before.",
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
                let about = "An https address with %s in place of your search.";
                rows.item("Address of the search engine", about, |ui| {
                    self.typed(
                        ui,
                        "Address of the search engine",
                        &mut new.search,
                        custom,
                        |text| {
                            crate::address::search_url(text, "a").map(drop).ok_or(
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
                "Shows pages from your history and bookmarks as you type. Nothing leaves your computer.",
                &mut new.suggestions,
                usual.suggestions,
            );
        }
        rows.switch(
            "Show the whole address",
            "When off, the address bar shows only the site until you click it.",
            &mut new.full_address,
            usual.full_address,
        );
    }

    fn appearance(&mut self, rows: &mut Rows, new: &mut Settings, usual: &Settings) {
        if rows.words.is_empty() {
            rows.head();
            picture(rows.ui, new);
            rows.fresh = false;
        }
        rows.group("Colors");
        rows.needs = 470.0;
        rows.item(
            "Look",
            "Sets theme, colors, accent, density and the place of the tabs together.",
            |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (name, theme, palette, accent, density, above) in LOOKS.into_iter().rev() {
                    let look = (theme, palette, ACCENTS[accent].1, density, above);
                    let now = (
                        new.theme,
                        new.palette,
                        new.accent,
                        new.density,
                        new.tabs_above,
                    );
                    if option(ui, now == look, name).clicked() {
                        (
                            new.theme,
                            new.palette,
                            new.accent,
                            new.density,
                            new.tabs_above,
                        ) = look;
                    }
                }
            },
        );
        rows.choice(
            "Theme",
            "Follows Windows, or stays dark or light.",
            &mut new.theme,
            &usual.theme,
            |ui, value| {
                segments(ui, value, &THEMES);
            },
        );
        let (dark, accent) = (rows.ui.visuals().dark_mode, new.accent);
        // The pictures, and the button that puts back what was usual.
        rows.needs = (SWATCH + 6.0) * Palette::ALL.len() as f32 + 32.0;
        rows.choice(
            "Colors",
            "Each has a dark and a light version.",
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
            "Aegis adjusts the brightness to keep text readable.",
            &mut new.accent,
            &usual.accent,
            |ui, value| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.spacing_mut().interact_size = vec2(28.0, 24.0);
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
        rows.group("Text and size");
        rows.choice(
            "Font",
            "For Aegis itself. Pages choose their own fonts.",
            &mut new.font,
            &usual.font,
            |ui, value| {
                let here = theme::fonts_here();
                let all: Vec<_> = here.iter().map(|f| ((*f).into(), (*f).into())).collect();
                let other = value.clone();
                list(ui, "Font", value, &all, &other);
            },
        );
        rows.choice(
            "Text size",
            "For Aegis itself. Pages have their own zoom.",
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
        rows.group("Window");
        rows.choice(
            "Tabs",
            "Above the page, or beside it. In small windows they are always above.",
            &mut new.tabs_above,
            &usual.tabs_above,
            |ui, value| {
                segments(ui, value, &[(true, "Above"), (false, "Beside")]);
            },
        );
        rows.switch(
            "Only icons beside the page",
            "With tabs beside the page. Without their names, it gets more room.",
            &mut new.small_column,
            usual.small_column,
        );
        rows.choice(
            "Width of tabs above the page",
            "Tabs get narrower when there are many.",
            &mut new.tab_width,
            &usual.tab_width,
            |ui, value| {
                let all = [
                    (TabWidth::Narrow, "Narrow"),
                    (TabWidth::Standard, "Standard"),
                    (TabWidth::Wide, "Wide"),
                ];
                segments(ui, value, &all);
            },
        );
        rows.switch(
            "Icons of the sidebar",
            "With tabs above the page. Shown even when the sidebar is closed, but not in small windows.",
            &mut new.side_rail,
            usual.side_rail,
        );
        if self.cell.keeps_data() {
            rows.switch(
                "Bookmarks bar",
                "Shows your bookmarks under the address bar.",
                &mut new.bookmarks_bar,
                usual.bookmarks_bar,
            );
        }
        rows.choice(
            "Animations",
            "Off also stops smooth scrolling and tells pages that you want less motion.",
            &mut new.motion,
            &usual.motion,
            |ui, value| {
                let all = [
                    (Motion::System, "As Windows"),
                    (Motion::On, "On"),
                    (Motion::Off, "Off"),
                ];
                segments(ui, value, &all);
            },
        );
        rows.choice(
            "Transparency",
            "Menus and panels show a blurred part of the page behind them.",
            &mut new.glass,
            &usual.glass,
            |ui, value| {
                let all = [
                    (Motion::System, "As Windows"),
                    (Motion::On, "On"),
                    (Motion::Off, "Off"),
                ];
                segments(ui, value, &all);
            },
        );
        rows.group("Pages");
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
        rows.choice(
            "Theme of pages",
            "Applies to pages that offer a dark version. Sites can see this choice, so \"As Windows\" is always light in Research.",
            &mut new.page_theme,
            &usual.page_theme,
            |ui, value| {
                segments(ui, value, &THEMES);
            },
        );
    }

    fn start_settings(&mut self, rows: &mut Rows, new: &mut Settings, usual: &Settings) {
        rows.group("What it shows");
        if self.cell.keeps_data() {
            rows.switch(
                "Your shortcuts",
                "Sites you add to the start page.",
                &mut new.start_tiles,
                usual.start_tiles,
            );
            rows.switch(
                "Bookmarks on the start page",
                "Your first six bookmarks, as a list.",
                &mut new.start_bookmarks,
                usual.start_bookmarks,
            );
            rows.switch(
                "Last visited",
                "Small pictures of the last two sites. They stay in memory and end with the window. Banking and Research show none.",
                &mut new.start_recent,
                usual.start_recent,
            );
        }
        rows.switch(
            "Other windows",
            "A menu in the search field that opens windows with other protection.",
            &mut new.start_presets,
            usual.start_presets,
        );
        rows.switch(
            "Time and date",
            "Replaces the logo and greeting.",
            &mut new.start_clock,
            usual.start_clock,
        );
        rows.group("Background");
        let picture = self.pages.picture.is_some();
        rows.choice(
            "Background",
            "Pictures are dimmed to keep text readable.",
            &mut new.start_background,
            &usual.start_background,
            |ui, value| {
                let all = [
                    (Background::Plain, "Plain"),
                    (Background::Lines, "Lines"),
                    (Background::Picture, "Picture"),
                ];
                // Without a picture there is nothing to show.
                let count = if picture { 3 } else { 2 };
                segments(ui, value, &all[..count]);
            },
        );
        rows.item(
            "Your own picture",
            "Aegis keeps a smaller copy on this computer.",
            |ui| {
                if picture {
                    let remove = icon_button(ui, true, icon::DELETE, "Remove the picture");
                    if remove.clicked() {
                        self.actions.push(Do::Picture(false));
                    }
                }
                if button(ui, "Choose a picture...").clicked() {
                    self.actions.push(Do::Picture(true));
                }
            },
        );
    }

    fn tab_settings(&mut self, rows: &mut Rows, new: &mut Settings, usual: &Settings) {
        rows.group("Opening");
        rows.choice(
            "New tabs open",
            "",
            &mut new.tabs_beside,
            &usual.tabs_beside,
            |ui, value| {
                let all = [(false, "At the end"), (true, "Beside this tab")];
                segments(ui, value, &all);
            },
        );
        rows.switch(
            "Go to a link's new tab at once",
            "When off, new tabs open behind the page.",
            &mut new.links_front,
            usual.links_front,
        );
        rows.group("Memory");
        rows.choice(
            "Rest tabs that you do not use",
            "They give their memory back, and load again when you open them, without the pages before. Tabs with typed text, sound or a pin never rest.",
            &mut new.rest_tabs,
            &usual.rest_tabs,
            |ui, value| {
                let all = [
                    (30, "After 30 minutes"),
                    (60, "After an hour"),
                    (240, "After 4 hours"),
                    (0, "Never"),
                ];
                let all = all.map(|(minutes, name)| (minutes, name.to_owned()));
                let other = format!("After {value} minutes");
                list(ui, "Rest tabs that you do not use", value, &all, &other);
            },
        );
        rows.group("Closing");
        rows.switch(
            "Ask before several tabs close",
            "When you close the other tabs, or a window with more than one.",
            &mut new.ask_close,
            usual.ask_close,
        );
        rows.switch(
            "Close the window with its last tab",
            "When off, the start page opens.",
            &mut new.last_tab_closes,
            usual.last_tab_closes,
        );
        let count = self.closed.len();
        rows.item(
            "Closed tabs",
            &format!("You can open {count} again, until the window closes."),
            |ui| {
                if button_if(ui, count > 0, "Forget them").clicked() {
                    self.actions.push(Do::ForgetClosed);
                }
            },
        );
    }

    /// What pages may do here. The engine offers none of the first group to any page.
    fn permissions(&mut self, rows: &mut Rows, new: &mut Settings) {
        rows.group("On every site");
        if self.preset.may_ask_for_camera() {
            rows.switch(
                "Sites may ask for the camera",
                "Aegis asks you first. A page sees something only while its tab is in front, and the toolbar shows it. When off, every page is refused.",
                &mut new.camera_asks,
                Settings::default().camera_asks,
            );
        } else {
            rows.fact(
                "Camera",
                "Not in Banking and Research. A picture tells who you are.",
                "Refused",
            );
        }
        rows.fact(
            "Microphone and screen",
            "Not supported in this version. No page can use them.",
            "Refused",
        );
        rows.fact(
            "Location",
            "Never shared by Aegis. Sites can still guess it from your IP address.",
            "Refused",
        );
        rows.fact(
            "Notifications",
            "Pages cannot show messages outside their tab.",
            "Refused",
        );
        rows.fact(
            "New tabs and downloads",
            "A page can open a tab only after a click. Aegis asks before every download.",
            "Limited",
        );
        rows.group("On single sites");
        if new.block_ads {
            self.site_list(
                rows,
                "Sites where ads and trackers are allowed",
                "If something is missing on a site, add it here and reload. Separate sites with spaces.",
                &mut new.ads_allowed,
            );
        }
        self.site_list(
            rows,
            "Sites where other sites may use cookies",
            "Sites embedded in another site get no cookies or storage. If a sign-in or payment field does not work, add the site here and reload. Separate sites with spaces.",
            &mut new.cross_site_cookies,
        );
        if self.preset.keeps_yes_for_camera() {
            self.site_list(
                rows,
                "Sites that may use the camera without asking",
                "The toolbar still shows when it is on. Separate sites with spaces.",
                &mut new.camera_allowed,
            );
        }
        if !self.preset.uses_tor() {
            self.site_list(
                rows,
                "Sites that may reach your network",
                "Your router, printer and local programs often trust your whole network. Aegis asks once when a website wants to reach them. Separate sites with spaces.",
                &mut new.near_allowed,
            );
        }
    }

    fn privacy(&mut self, rows: &mut Rows, new: &mut Settings, usual: &Settings) {
        rows.group("Overview");
        rows.item(
            "What this preset protects",
            "What is on and what is not.",
            |ui| self.command(ui, "Show", Action::Posture),
        );
        rows.item(
            "Warning signs and Trust Ledger",
            "Sites with raised protection, and sites where you turned cautions off.",
            |ui| self.command(ui, "Show", Action::Trust),
        );
        rows.fact(
            "Passwords",
            "Aegis does not save or fill in passwords. A separate password manager works beside it.",
            "Never kept",
        );
        rows.group("Tracking");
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
            "Blocks requests named in EasyList and EasyPrivacy, hides ad spaces and removes ads from YouTube videos. The lists are made by the EasyList authors. Some ads and trackers still get through.",
            &mut new.block_ads,
            usual.block_ads,
        );
        if self.cell.keeps_data() {
            rows.item(
                "Block lists",
                &format!(
                    "This window uses those of {}. New ones work from the next start.",
                    crate::blocker::day()
                ),
                |ui| self.command(ui, "Get new ones", Action::BlockLists),
            );
            rows.switch(
                "Update the lists",
                "Asks easylist.to every four days, when this window opens. It sees your IP address, but not the sites you visit.",
                &mut new.renew_lists,
                false,
            );
        }
        rows.item(
            "Exceptions for single sites",
            "Sites where ads or cookies of other sites are allowed.",
            |ui| {
                if button(ui, "Show").clicked() {
                    self.actions.push(Do::Section(Section::Permissions));
                }
            },
        );
        rows.group("Security");
        let encrypted = "Blocks pages and parts of pages that are not encrypted.";
        if self.preset.https_only() {
            rows.fixed("HTTPS only", &format!("{encrypted} Always on here."), true);
        } else if self.cell.keeps_data() {
            let about = format!("{encrypted} Takes effect after a restart.");
            rows.switch("HTTPS only", &about, &mut new.https_only, usual.https_only);
        }
        let plain = "Turns off WebAssembly and script optimizations, which attacks often target. Heavy pages get slower.";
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
        rows.group("What this window remembers");
        if self.cell.keeps_data() {
            let mut keeps = self.preset.keeps_history(new);
            let own = self.preset.keeps_history(usual);
            rows.switch(
                "Keep a history",
                "On this computer only, locked to your Windows account.",
                &mut keeps,
                own,
            );
            if keeps != self.preset.keeps_history(new) {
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
                "Session Sweeper offers to clear sites you have not visited for this long.",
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
        rows.item(
            "Audit log",
            "What Aegis blocked, handed over or changed.",
            |ui| self.command(ui, "Show", Action::AuditLog),
        );
    }

    fn advanced(&mut self, rows: &mut Rows, new: &mut Settings, usual: &Settings) {
        rows.group("Network");
        if self.preset.uses_tor() {
            let about = "Names of sites are looked up through Tor.";
            rows.item("DNS server", about, |ui| {
                ui.weak("Not used here");
            });
        } else if self.cell.keeps_data() {
            let known = RESOLVERS.iter().any(|(_, url)| *url == new.dns_resolver);
            rows.choice(
                "DNS server",
                "This service sees the names of the sites you visit. The connection to it is encrypted. Takes effect after a restart.",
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
                "Or enter another one. It must contain an IP address, not a name."
            } else {
                "It must contain an IP address, not a name."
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
        rows.switch(
            "Keep parts of pages in memory",
            "Pages you return to open faster. Nothing is written to disk.",
            &mut new.cache,
            usual.cache,
        );
        rows.item(
            "Clear the cache",
            "Cookies, history and open pages stay.",
            |ui| {
                if button(ui, "Clear now").clicked() {
                    self.actions.push(Do::ClearCache);
                }
            },
        );
        rows.group("Drawing");
        rows.fixed(
            "Use the graphics card",
            "Always on. The engine cannot draw a window without it.",
            true,
        );
        rows.choice(
            "Default text size of pages",
            "For pages that do not set a text size. Takes effect after a restart.",
            &mut new.page_text,
            &usual.page_text,
            |ui, value| {
                let all = numbers(&[12, 14, 16, 18, 20, 24], |n| format!("{n} pixels"));
                let other = format!("{value} pixels");
                list(ui, "Default text size of pages", value, &all, &other);
            },
        );
        rows.group("Experiments");
        if !self.preset.may_experiment() {
            rows.fact(
                "Experimental engine features",
                "Not available in Banking and Research.",
                "Off",
            );
            return;
        }
        for (id, title, about) in EXPERIMENTS {
            let mut on = new.experiments.iter().any(|e| e == id);
            let about = format!("{about} Takes effect after a restart.");
            rows.switch(title, &about, &mut on, false);
            new.experiments.retain(|e| e != id);
            if on {
                new.experiments.push(id.into());
            }
        }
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
        if button(ui, label).clicked() {
            self.actions.push(Do::Run(action));
        }
    }

    fn site_data(&mut self, rows: &mut Rows) {
        rows.item(
            "Clear all sites",
            "Deletes the cookies and storage of every site. You will be signed out everywhere in this window.",
            |ui| {
                if button(ui, "Clear all...").clicked() {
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
                if button(ui, "Clear").clicked() {
                    cleared = Some(site.clone());
                }
            });
        }
        if let Some(site) = cleared {
            self.actions.push(Do::Sweep(vec![site]));
        }
    }

    fn download_settings(&mut self, rows: &mut Rows, new: &mut Settings, usual: &Settings) {
        let folder = self.download_folder();
        let shown = folder.display().to_string();
        rows.group("Where files go");
        rows.choice(
            "Folder",
            &shown,
            &mut new.downloads_dir,
            &usual.downloads_dir,
            |ui, _| {
                if button(ui, "Change...").clicked() {
                    self.actions.push(Do::PickDownloads);
                }
                if button(ui, "Open").clicked() {
                    self.actions.push(Do::ShowFile(folder));
                }
            },
        );
        rows.switch(
            "Ask for the folder each time",
            "Instead of using the folder above.",
            &mut new.ask_folder,
            usual.ask_folder,
        );
        rows.group("While files load");
        rows.switch(
            "Show the list when a download starts",
            "",
            &mut new.show_downloads,
            usual.show_downloads,
        );
        rows.switch(
            "Say when a download has ended",
            "With a message, and in the taskbar if the window is behind others.",
            &mut new.tell_downloads,
            usual.tell_downloads,
        );
        rows.fixed(
            "Ask before every download",
            "Also holds back files with a suspicious name or content. Always on.",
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
                "Marks its window, so you can tell Cells apart.",
                |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (index, (name, color)) in CELL_COLORS.iter().enumerate().rev() {
                        let on = new.cell_color % CELL_COLORS.len() == index;
                        let button = colored(ui, name, *color);
                        button
                            .ctx
                            .accesskit_node_builder(button.id, |node| node.set_toggled(on.into()));
                        if on {
                            let edge = egui::Stroke::new(2.0_f32, colors().text);
                            let middle = egui::StrokeKind::Outside;
                            ui.painter()
                                .rect_stroke(button.rect, size::ROUND, edge, middle);
                        }
                        if button.clicked() {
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
                if button(ui, "Delete...").clicked() {
                    self.actions.push(confirm(
                        &format!("Delete {}?", cell.label()),
                        "Its cookies, history, bookmarks, settings and audit log are deleted from this computer. Files you downloaded stay. This cannot be undone.",
                        "Delete it",
                        Do::DeleteCell(cell.clone()),
                    ));
                }
                if button(ui, "Open").clicked() {
                    self.actions.push(Do::OpenCell(cell.id()));
                }
            });
        }
    }

    fn shortcuts(&mut self, rows: &mut Rows, new: &mut Settings) {
        rows.item(
            "Reset all shortcuts",
            "Select a shortcut to change it.",
            |ui| {
                let changed = !new.shortcuts.is_empty();
                if button_if(ui, changed, "Reset").clicked() {
                    new.shortcuts.clear();
                }
            },
        );
        rows.air = 9;
        let scope = self.scope();
        let commands = || COMMANDS.iter().filter(|c| c.is_available(scope));
        let mut categories: Vec<&str> = Vec::new();
        for command in commands() {
            if !categories.contains(&command.category) {
                categories.push(command.category);
            }
        }
        for category in categories {
            rows.group(category);
            for command in commands().filter(|c| c.category == category) {
                self.shortcut(rows, new, command);
            }
        }
    }

    fn shortcut(&mut self, rows: &mut Rows, new: &mut Settings, command: &'static Command) {
        let waits = self.pages.capturing == Some(command.id);
        let about = match &self.pages.capture_error {
            Some(e) if waits => e.clone(),
            _ => command.description.to_owned(),
        };
        rows.item(command.title, &about, |ui| {
            let changed = new.shortcuts.contains_key(command.id);
            let keys = keys_of(command, &new.shortcuts).to_owned();
            let none = format!("Use no keys: {}", command.title);
            if icon_button(ui, !keys.is_empty(), icon::CLOSE, &none).clicked() {
                new.shortcuts.insert(command.id.into(), String::new());
            }
            let text = match keys.as_str() {
                _ if waits => "Press the keys, or Esc",
                "" => "None",
                keys => keys,
            };
            let mut look = Look::bare();
            (look.rest, look.edge) = (colors().raised, colors().edge);
            if waits {
                look.edge = colors().accent;
            }
            let keys = Button::new(text).min_size(vec2(150.0, 0.0));
            if faded(ui, true, keys, look).clicked() {
                self.pages.capturing = (!waits).then_some(command.id);
                self.pages.capture_error = None;
                *self.page_has_keys = false;
            }
            let back = format!("Reset: {}", command.title);
            if changed && icon_button(ui, true, icon::UNDO, &back).clicked() {
                new.shortcuts.remove(command.id);
            }
        });
    }

    fn notices(&mut self, rows: &mut Rows, new: &mut Settings, usual: &Settings) {
        rows.choice(
            "Hide a notice after",
            "Questions and warnings stay until you answer them.",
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
        rows.group("This session");
        rows.item(
            "Notices of this session",
            "Kept until the window closes.",
            |ui| {
                let some = !self.notices.is_empty();
                if button_if(ui, some, "Clear").clicked() {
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
            "Saves to a file you choose. The file is not encrypted. It holds no history, cookies or passwords.",
            |ui| {
                if button(ui, "Back up...").clicked() {
                    self.actions.push(Do::BackUp);
                }
            },
        );
        rows.item(
            "Restore a backup",
            "Shows what changes before it does anything.",
            |ui| {
                if button(ui, "Restore...").clicked() {
                    self.actions.push(Do::PickBackup);
                }
            },
        );
        if self.cell.keeps_data() {
            rows.item(
                "Bookmarks of other browsers",
                "Reads and writes the HTML file that Firefox, Chrome and Edge use.",
                |ui| {
                    if button(ui, "Export...").clicked() {
                        self.actions.push(Do::ExportBookmarks);
                    }
                    if button(ui, "Import...").clicked() {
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
                if button(ui, "Open").clicked() {
                    self.actions.push(Do::ShowFile(folder.clone()));
                }
            },
        );
        rows.item(
            "Reset all settings",
            "Bookmarks, history and cookies stay.",
            |ui| {
                if button(ui, "Reset...").clicked() {
                    self.actions.push(confirm(
                        "Reset all settings?",
                        "All settings of this window return to their defaults, including shortcuts and lists.",
                        "Reset",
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
                "Not available in Banking, so nobody can talk you into pasting a script.",
                false,
            );
            return;
        }
        rows.switch(
            "Developer tools",
            "Console, elements, requests, storage, timing and source of the current page. Records only while this is on, and only in memory. Sign-in values are left out.",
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
        let version = format!("Version {}. Built on Servo 0.9.0.", update::VERSION);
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
                "Check by itself when this window opens",
                "GitHub then also sees when you use Aegis.",
                &mut new.check_updates,
                true,
            );
        }
        rows.item(
            "Accounts and sync",
            "Aegis has no accounts. What it stores stays on this computer.",
            |_| {},
        );
    }
}
