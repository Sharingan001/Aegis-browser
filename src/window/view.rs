//! Puts the window's own parts together: bars, sidebar, panels, and what floats above the
//! page. It changes nothing itself; what the user does becomes a [`Do`].

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use egui::{
    Align, Align2, Area, Button, Color32, Frame, Id, Key as EguiKey, Layout, Margin, Order,
    RichText, StrokeKind, TextEdit, Ui, vec2,
};
use servo::{ContextMenuAction, ContextMenuItem, WebView};

use super::pages::Pages;
use super::widgets::{Look, button, bytes, faded, icon_button, menu_row, primary};
use super::{Do, Find, Menu, Panel, Suggestions, Tab, motion, shorten};
use crate::address::site_of;
use crate::cell::{Cell, Kind};
use crate::downloads::{self, Record, State};
use crate::engine::Engine;
use crate::palette::{Action, COMMANDS, Scope};
use crate::preset::Preset;
use crate::profile::LastTab;
use crate::settings::Settings;
use crate::shortcuts::keys_for;
use crate::theme::{self, colors, icon, size};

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
    /// The page in front has ended because of a mistake in the engine.
    pub crashed: bool,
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
    /// What Aegis has to say, and the name of what can be done about it.
    pub notice: Option<(&'a str, Option<&'static str>)>,
    /// Notices of this session with their times, the newest first.
    pub notices: &'a VecDeque<(u64, String)>,
    /// Downloads that the user has not put away.
    pub shown_downloads: &'a [usize],
    /// Where files go unless the user chose another folder.
    pub downloads_dir: &'a Path,
    /// Closed tabs of this session, the newest last.
    pub closed: &'a [LastTab],
    pub actions: &'a mut Vec<Do>,
}

/// Dark enough for white text, and unlike the colors of the presets.
pub(super) const CELL_COLORS: [(&str, Color32); 6] = [
    ("Blue", Color32::from_rgb(0x2f, 0x55, 0xa8)),
    ("Pink", Color32::from_rgb(0xa3, 0x3a, 0x66)),
    ("Olive", Color32::from_rgb(0x5a, 0x6b, 0x2a)),
    ("Red", Color32::from_rgb(0xa3, 0x35, 0x35)),
    ("Black", Color32::from_rgb(0x3a, 0x42, 0x4d)),
    ("Brown", Color32::from_rgb(0x7a, 0x52, 0x2a)),
];

/// The place of the page in `room`, in whole pixels, so that its text stays sharp. `left` is its
/// distance from what stands beside it.
fn card(mut room: egui::Rect, left: f32, maximized: bool, scale: f32) -> egui::Rect {
    room.min.x += left;
    if !maximized {
        room.max -= vec2(size::FRAME, size::FRAME);
    }
    let whole = |at: egui::Pos2| (at * scale).round() / scale;
    egui::Rect::from_min_max(whole(room.min), whole(room.max.max(room.min)))
}

impl View<'_> {
    pub fn accent(&self) -> Color32 {
        match (&self.cell.kind, self.preset.name) {
            (Kind::Named(_), _) => CELL_COLORS[self.settings.cell_color % CELL_COLORS.len()].1,
            (Kind::Disposable(_), _) => Color32::from_rgb(0xa8, 0x4b, 0x1f),
            (_, "banking") => Color32::from_rgb(0x2b, 0x73, 0x4e),
            (_, "guarded") => Color32::from_rgb(0x2f, 0x68, 0x8f),
            (_, "research_tor") => Color32::from_rgb(0x76, 0x4d, 0x8c),
            _ => Color32::from_rgb(0x5b, 0x5e, 0x64),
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
    pub fn named(&self, name: &str, action: Action) -> String {
        match self.keys(action) {
            "" => name.into(),
            keys => format!("{name} ({keys})"),
        }
    }

    pub fn view(&self) -> Option<&WebView> {
        self.tabs.get(self.active).map(|t| &t.view)
    }

    pub fn download_folder(&self) -> PathBuf {
        let chosen = self.settings.downloads_dir.as_deref();
        chosen.unwrap_or(self.downloads_dir).to_owned()
    }

    /// Draws everything around the page. Returns where the list of the sidebar goes, which
    /// [`Self::sidebar`] draws above the page.
    pub fn show(&mut self, ui: &mut Ui) -> egui::Rect {
        let bar = |margin| Frame::NONE.fill(colors().base).inner_margin(margin);
        if !self.full {
            egui::Panel::top("tabs")
                .frame(bar(Margin::ZERO))
                .show_separator_line(false)
                .exact_size(size::TITLE_BAR)
                .show_inside(ui, |ui| self.tabs(ui));
            let toolbar = egui::Panel::top("toolbar")
                .frame(bar(Margin {
                    left: 6,
                    right: 6,
                    top: 2,
                    bottom: 7,
                }))
                .show_separator_line(false)
                .show_inside(ui, |ui| self.toolbar(ui));
            let mut bars = toolbar.response.rect;
            if self.settings.bookmarks_bar && self.cell.keeps_data() {
                let below = egui::Panel::top("bookmarks")
                    .frame(bar(Margin {
                        left: 8,
                        right: 8,
                        top: 0,
                        bottom: 6,
                    }))
                    .show_separator_line(false)
                    .show_inside(ui, |ui| self.bookmarks_bar(ui));
                bars = bars.union(below.response.rect);
            }
            self.progress(ui, bars);
        }
        let side = if self.full {
            egui::Rect::NOTHING
        } else {
            self.sidebar_room(ui)
        };
        if self.dock {
            egui::Panel::bottom("developer tools")
                .frame(bar(Margin::symmetric(12, 8)))
                .resizable(true)
                .default_size(300.0)
                .size_range(140.0..=(ui.available_height() * 0.8).max(150.0))
                .show_inside(ui, |ui| self.dock(ui));
        }
        side
    }

    /// Where the page lies: like a card in the frame that the toolbar and the sidebar form.
    /// Where the window reaches the edge of the screen, the page does, too, so that its scroll
    /// bar is found without looking. Returns the part that is seen, and all of a site, which can
    /// reach out of the window while the sidebar moves.
    pub fn page_room(&self, ui: &Ui) -> (egui::Rect, egui::Rect) {
        let room = ui.available_rect_before_wrap();
        ui.painter().rect_filled(room, 0.0, colors().base);
        if self.full {
            return (room, room);
        }
        let side = &self.pages.side;
        let mut whole = room;
        whole.min.x -= side.room;
        // The icons and the list of the sidebar keep their own distance.
        let alone = whole.min.x < ui.ctx().content_rect().min.x + 1.0;
        let left = if alone { size::FRAME } else { 0.0 };
        let card = |room, left| card(room, left, self.maximized, ui.pixels_per_point());
        let seen = card(room, left * (1.0 - side.shown));
        if side.shown == 1.0 {
            return (seen, seen);
        }
        let whole = card(whole, left).size();
        (seen, egui::Rect::from_min_size(seen.min, whole))
    }

    /// Takes away what reaches out of the frame on the right while the sidebar moves.
    pub fn trim(&self, ui: &Ui, seen: egui::Rect, whole: egui::Rect) {
        let window = ui.ctx().content_rect();
        if whole.max.x > seen.max.x && seen.max.x < window.max.x {
            let mut rest = whole;
            (rest.min.x, rest.max.x) = (seen.max.x, window.max.x);
            ui.painter().rect_filled(rest, 0.0, colors().base);
        }
    }

    /// The round corners and the edge of the page. In a window with other rules or cookies
    /// than the ordinary one, the edge has its color.
    pub fn page_edge(&self, ui: &Ui, page: egui::Rect) {
        if self.full {
            return;
        }
        let round = size::ROUND_LARGE as u8;
        let round = if self.maximized {
            egui::CornerRadius {
                nw: round,
                ..egui::CornerRadius::ZERO
            }
        } else {
            egui::CornerRadius::same(round)
        };
        let edge = if self.is_marked() {
            egui::Stroke::new(2.0_f32, self.accent())
        } else {
            theme::line(colors().edge)
        };
        theme::card(ui.painter(), page, round, edge);
    }

    /// What floats above the page: menus, suggestions, the find box and addresses of links.
    pub fn show_above(&mut self, ui: &mut Ui, page: egui::Rect, is_site: bool) {
        if is_site && self.crashed {
            self.crashed_page(ui, page);
        }
        if matches!(self.panel, Some(Panel::Select { .. })) {
            self.select_list(ui, page);
        } else {
            self.panel_window(ui, page);
        }
        self.suggestions(ui);
        self.find_box(ui, page);
        self.page_menu(ui, page);
        self.toast(ui, page);
        if !is_site || self.menu.is_some() {
            return;
        }
        self.mark_element(ui, page);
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

    /// What stands in the place of a page that has ended.
    fn crashed_page(&mut self, ui: &Ui, page: egui::Rect) {
        Area::new(Id::new("crashed"))
            .order(Order::Middle)
            .fixed_pos(page.min)
            .show(ui.ctx(), |ui| {
                let round = if self.full { 0.0 } else { size::ROUND_LARGE };
                ui.painter().rect_filled(page, round, colors().page);
                ui.set_min_size(page.size());
                ui.set_max_size(page.size());
                let text =
                    "Aegis and your other tabs are not affected. What you typed here is lost.";
                super::widgets::empty(ui, icon::WARNING, "This page stopped working", text);
                ui.add_space(12.0);
                ui.vertical_centered(|ui| {
                    if primary(ui, "Reload").clicked() {
                        self.actions.push(Do::Run(Action::Reload));
                    }
                });
            });
    }

    /// Aegis's questions and lists. The window hangs from the toolbar and lies partly on it,
    /// where no page can draw. What is below waits, dimmed, and is not laid out anew. Tabs and
    /// toolbar stay in reach, so that no page can lock them with its questions.
    fn panel_window(&mut self, ui: &mut Ui, page: egui::Rect) {
        let shown = motion::open(ui.ctx(), "panel shown", self.panel.is_some());
        let window = ui.ctx().content_rect();
        let below = egui::Rect::from_min_max(egui::pos2(window.left(), page.top()), window.max);
        let shade = Color32::from_black_alpha((110.0 * shown) as u8);
        let Some(panel) = &*self.panel else {
            // It is gone and holds nobody up. Only the light comes back slowly.
            if shown > 0.0 {
                let above = egui::LayerId::new(Order::Middle, Id::new("light comes back"));
                let painter = ui.ctx().layer_painter(above);
                painter.rect_filled(below, 0.0, shade);
            }
            return;
        };
        let what = std::mem::discriminant(panel);
        let leaves = !panel.is_question() && !matches!(panel, Panel::Edit { .. });
        let dim = Area::new(Id::new("panel dims"))
            .order(Order::Middle)
            .fixed_pos(below.min)
            .show(ui.ctx(), |ui| {
                let (area, dim) = ui.allocate_exact_size(below.size(), egui::Sense::CLICK);
                ui.painter().rect_filled(area, 0.0, shade);
                dim
            });
        if dim.inner.clicked() && leaves {
            self.actions.push(Do::Dismiss);
        }
        let width = (window.width() - 32.0).min(720.0) - 40.0;
        // Its buttons must stay in reach in a small window.
        let highest = below.height() * 0.85 - 28.0;
        Area::new(Id::new("panel"))
            .order(Order::Foreground)
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(egui::pos2(window.center().x, below.top() - 8.0 * shown))
            .constrain_to(window)
            .show(ui.ctx(), |ui| {
                ui.multiply_opacity(shown.max(0.05));
                Frame::popup(ui.style())
                    .inner_margin(Margin::symmetric(20, 14))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(highest)
                            // Or it keeps the height of its first frame, without the buttons.
                            .min_scrolled_height(highest)
                            .auto_shrink([false, true])
                            .max_width(width)
                            .show(ui, |ui| {
                                // Without the scroll bar, which would come and go as lines wrap.
                                ui.set_width(width - 12.0);
                                let name = "what the panel shows";
                                motion::cascade(ui, name, what, motion::RISE, |ui| self.panel(ui));
                            });
                    });
            });
    }

    /// A short message. It hangs from the toolbar and lies partly on it, where no page can
    /// draw, and it moves nothing.
    fn toast(&mut self, ui: &Ui, page: egui::Rect) {
        let shown = motion::open(ui.ctx(), "notice shown", self.notice.is_some());
        // What the user is doing now goes first.
        if !self.suggestions.found.is_empty() {
            return;
        }
        if let Some((text, does)) = self.notice {
            self.pages.toast = (text.to_owned(), does);
        } else if shown == 0.0 {
            return;
        }
        let (text, does) = self.pages.toast.clone();
        let top = ui.ctx().content_rect().top() + size::TITLE_BAR + 30.0;
        // A panel is there already, and dims the page, so nobody takes this for a part of it.
        let (pivot, y) = if self.panel.is_some() {
            (Align2::CENTER_BOTTOM, page.bottom() - 16.0)
        } else {
            let y = if self.full { page.top() + 16.0 } else { top };
            (Align2::CENTER_TOP, y - 8.0 * (1.0 - shown))
        };
        Area::new(Id::new("notice"))
            .order(Order::Foreground)
            .interactable(self.notice.is_some())
            .pivot(pivot)
            .fixed_pos(egui::pos2(page.center().x, y))
            .constrain_to(ui.ctx().content_rect())
            .show(ui.ctx(), |ui| {
                ui.multiply_opacity(shown.max(0.05));
                Frame::popup(ui.style())
                    .inner_margin(Margin {
                        left: 14,
                        right: 6,
                        top: 6,
                        bottom: 6,
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let widest = (page.width() - 160.0).clamp(160.0, 560.0);
                            ui.scope(|ui| {
                                ui.set_max_width(widest);
                                ui.add(egui::Label::new(text).wrap());
                            });
                            if let Some(name) = does
                                && button(ui, name).clicked()
                            {
                                self.actions.push(Do::NoticeButton);
                            }
                            if icon_button(ui, true, icon::CLOSE, "Close this message").clicked() {
                                self.actions.push(Do::ClearNotice);
                            }
                        });
                    });
            });
    }

    fn find_box(&mut self, ui: &mut Ui, page: egui::Rect) {
        let shown = motion::open(ui.ctx(), "find shown", self.find.is_some());
        let Some(find) = &mut *self.find else { return };
        let mut close = false;
        Area::new(Id::new("find"))
            .order(Order::Foreground)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(page.right_top() + vec2(-16.0, 16.0 * shown - 8.0))
            .constrain_to(ui.ctx().content_rect())
            .show(ui.ctx(), |ui| {
                ui.multiply_opacity(shown.max(0.05));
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

    /// The size of a CSS pixel of the page in front, as the interface counts.
    fn css_pixel(&self) -> f32 {
        let zoom = self.view().map_or(1.0, WebView::page_zoom);
        zoom / (self.settings.text_size as f32 / 100.0)
    }

    /// Shows which part of the page the developer tools are about.
    fn mark_element(&self, ui: &Ui, page: egui::Rect) {
        let element = self.pages.dock.element.as_ref().filter(|_| self.dock);
        let Some([x, y, width, height]) = element.map(|e| e.area) else {
            return;
        };
        let part = self.css_pixel();
        let corner = page.min + vec2(x, y) * part;
        let area = egui::Rect::from_min_size(corner, vec2(width, height) * part);
        let accent = colors().accent;
        ui.painter().with_clip_rect(page).rect(
            area,
            0.0,
            accent.gamma_multiply(0.2),
            theme::line(accent),
            StrokeKind::Outside,
        );
    }

    /// The menu of a right click on a page. It is drawn by Aegis, not by the page.
    fn page_menu(&mut self, ui: &mut Ui, page: egui::Rect) {
        let shown = motion::open(ui.ctx(), "page menu shown", self.menu.is_some());
        let Some(menu) = self.menu else { return };
        let info = menu.control.element_info();
        let (link, image) = (info.link_url.clone(), info.image_url.clone());
        let (back, forward) = self
            .view()
            .map_or((false, false), |t| (t.can_go_back(), t.can_go_forward()));
        let inspect = (menu.at - page.min) / self.css_pixel();
        let scope = self.scope();
        let mut chosen = None;
        let area = Area::new(Id::new("page menu"))
            .order(Order::Foreground)
            .fixed_pos(menu.at)
            .constrain_to(ui.ctx().content_rect());
        area.show(ui.ctx(), |ui| {
            ui.multiply_opacity(shown.max(0.05));
            Frame::menu(ui.style()).show(ui, |ui| {
                egui::containers::menu::menu_style(ui.style_mut());
                ui.spacing_mut().item_spacing.y = 1.0;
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
                    (true, Action::ReadLater),
                    (true, Action::CopyAddress),
                    (true, Action::Picture),
                    (true, Action::Find),
                    (true, Action::SiteXray),
                    (true, Action::Source),
                    (true, Action::Elements),
                ] {
                    let command = COMMANDS.iter().find(|c| c.action == action);
                    if let Some(command) = command.filter(|c| c.is_available(scope)) {
                        let keys = keys_for(action, shortcuts);
                        let (title, does) = match action {
                            Action::Elements => (
                                "Inspect this element",
                                Do::Elements(Some((inspect.x, inspect.y))),
                            ),
                            _ => (command.title, Do::Run(action)),
                        };
                        offer(ui, on, title, keys, does);
                    }
                }
            });
        });
        self.actions.extend(chosen);
    }

    fn bookmarks_bar(&mut self, ui: &mut Ui) {
        ui.spacing_mut().button_padding = vec2(8.0, 2.0);
        ui.spacing_mut().interact_size.y = 24.0;
        ui.spacing_mut().item_spacing.x = 2.0;
        let (marks, made) = self
            .engine
            .with_profile(|p| (p.bookmarks.clone(), p.kept.folders.clone()));
        if marks.is_empty() {
            ui.weak("Pages you bookmark appear here.");
            return;
        }
        egui::ScrollArea::horizontal()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for folder in crate::bookmarks::folders(&made, &marks) {
                        let inside: Vec<_> = marks.iter().filter(|m| m.folder == folder).collect();
                        if inside.is_empty() {
                            continue;
                        }
                        let sign = theme::icon(icon::FOLDER, size::ICON_SMALL);
                        let name = Button::new((sign, shorten(&folder, 24)));
                        let open = faded(ui, true, name, Look::bare());
                        egui::Popup::menu(&open).show(|ui| {
                            ui.set_width(280.0);
                            for mark in inside.iter().take(200) {
                                if menu_row(ui, true, &shorten(&mark.title, 40), "") {
                                    self.actions.push(Do::Go(mark.url.clone()));
                                }
                            }
                        });
                    }
                    // More would not fit on any screen.
                    for mark in marks.iter().filter(|m| m.folder.is_empty()).take(60) {
                        let name = Button::new(shorten(&mark.title, 24));
                        let button = faded(ui, true, name, Look::bare());
                        let button = button.on_hover_text(shorten(&mark.url, 200));
                        if button.clicked() {
                            self.actions.push(Do::Go(mark.url.clone()));
                        } else if button.middle_clicked() {
                            self.actions.push(Do::Open(mark.url.clone(), true));
                        }
                    }
                });
            });
    }

    /// One download with what can be done about it. `in_bar` is the list of the toolbar, from
    /// which it can be put away without being forgotten.
    pub fn download_line(&mut self, ui: &mut Ui, record: &Record, in_bar: bool) {
        ui.push_id(("download", record.id), |ui| {
            if ui.available_width() < 330.0 {
                self.download_text(ui, record);
                ui.horizontal(|ui| self.download_buttons(ui, record, in_bar));
            } else {
                // As high as its text, not as the space that is left.
                let space = vec2(ui.available_width(), ui.spacing().interact_size.y.max(40.0));
                let layout = Layout::right_to_left(Align::Center);
                ui.allocate_ui_with_layout(space, layout, |ui| {
                    self.download_buttons(ui, record, in_bar);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        self.download_text(ui, record);
                    });
                });
            }
        });
    }

    fn download_buttons(&mut self, ui: &mut Ui, record: &Record, in_bar: bool) {
        ui.spacing_mut().item_spacing.x = 2.0;
        let mut offer = |ui: &mut Ui, sign, name: &str, does: Do| {
            if icon_button(ui, true, sign, name).clicked() {
                self.actions.push(does);
            }
        };
        let id = record.id;
        match &record.state {
            State::Running => return offer(ui, icon::CLOSE, "Cancel", Do::Cancel(id)),
            _ if in_bar => offer(ui, icon::CLOSE, "Hide", Do::PutAway(id)),
            _ => offer(ui, icon::DELETE, "Remove from this list", Do::Forget(id)),
        }
        match &record.state {
            State::Running => {}
            State::Failed(_) => offer(ui, icon::RELOAD, "Try again", Do::Retry(id)),
            State::Held => {
                if button(ui, "Keep anyway").clicked() {
                    self.actions.push(Do::Keep(id));
                }
            }
            State::Saved => {
                let folder = Do::ShowFile(record.path.clone());
                offer(ui, icon::FOLDER, "Show in folder", folder);
                if downloads::opens(&record.name) && button(ui, "Open").clicked() {
                    self.actions.push(Do::OpenFile(record.path.clone()));
                }
            }
        }
    }

    fn download_text(&self, ui: &mut Ui, record: &Record) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let name = shorten(&record.name, 120);
        let site = url::Url::parse(&record.url).ok().and_then(|u| site_of(&u));
        let from = site.map_or(String::new(), |s| format!(" from {s}"));
        let title = match &record.state {
            State::Held => RichText::new(format!("Held back: {name}")).color(colors().warning),
            _ => RichText::new(name),
        };
        ui.add(egui::Label::new(title).truncate());
        let about = match &record.state {
            State::Running => {
                let progress = self.engine.progress(record.id);
                let (done, total) = progress.map_or((0, 0), |p| {
                    let read = |n: &std::sync::atomic::AtomicU64| n.load(Ordering::Relaxed);
                    (read(&p.done), read(&p.total))
                });
                // The worker does not wake the window for every piece.
                ui.ctx().request_repaint_after(Duration::from_millis(250));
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
            State::Failed(_) => colors().error,
            _ => colors().quiet,
        };
        let label = ui.label(RichText::new(about).small().color(color));
        if !record.sha256.is_empty() {
            label.on_hover_text(format!("SHA-256 {}", record.sha256));
        }
        for flag in &record.flags {
            ui.label(RichText::new(format!("- {flag}.")).small());
        }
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
    fn the_page_reaches_the_edge_only_in_a_maximized_window() {
        let room = egui::Rect::from_min_max(egui::pos2(44.0, 85.3), egui::pos2(1000.0, 700.0));
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let page = card(room, 0.0, true, scale);
            assert_eq!((page.min.x, page.max), (44.0, room.max), "{scale}");
            let page = card(room, 0.0, false, scale);
            let gap = room.max - page.max;
            for gap in [gap.x, gap.y] {
                assert!((gap - size::FRAME).abs() < 0.51 / scale, "{scale}: {gap}");
            }
            for edge in [page.min.x, page.min.y, page.max.x, page.max.y] {
                let pixel = edge * scale;
                assert!((pixel - pixel.round()).abs() < 0.01, "{scale}: {edge}");
            }
            let aside = card(room, size::FRAME, true, scale);
            assert!(aside.min.x > room.min.x, "{scale}");
        }
        // A window can be smaller than its frame.
        let none = egui::Rect::from_min_size(egui::pos2(0.0, 80.0), vec2(4.0, 2.0));
        assert!(!card(none, size::FRAME, false, 1.0).is_negative());
    }
}
