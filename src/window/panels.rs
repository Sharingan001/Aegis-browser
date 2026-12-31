//! The panels above the page: Aegis's questions, warnings and lists. They hang from the toolbar,
//! so that nobody can take them for a part of the page (`View::panel_window`).

use std::time::{Duration, Instant};

use egui::{Align, Key as EguiKey, Layout, RichText, Sense, TextEdit, Ui, vec2};
use servo::{
    AuthenticationRequest, PermissionRequest, SelectElementOptionOrOptgroup, SimpleDialog,
};
use url::Url;

use super::view::{CELL_COLORS, View};
use super::widgets::{
    button, button_if, called, colored, option, primary, row, segments, tick, toggle, write_in,
};
use super::{Clear, Do, Edited, Panel, ago, file_name, shorten};
use crate::address::{site_of, sites_in};
use crate::audit::Entry;
use crate::bookmarks::Bookmark;
use crate::cell::{Cell, Kind};
use crate::downloads;
use crate::engine::Warning;
use crate::ledger::{Change, Finding as Sign, Level, Site};
use crate::linkguard::FIRST_PASSWORD;
use crate::palette::{self, Action};
use crate::preset::PRESETS;
use crate::profile::Kept;
use crate::settings::Settings;
use crate::shortcuts::keys_of;
use crate::system::now;
use crate::theme::{self, icon};
use crate::update::{self, Update};
use crate::xray::{Finding, Severity};

/// A switch with its name and what it does. Returns whether the user changed it.
fn switch(ui: &mut Ui, on: &mut bool, title: &str, about: &str) -> bool {
    let before = *on;
    ui.add_space(4.0);
    let width = ui.available_width() - 52.0;
    let line = ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(title);
            let about = RichText::new(about).size(12.5);
            ui.label(about.color(theme::colors().quiet));
        });
    });
    // In the middle of the text, at the right end.
    let area = line.response.rect;
    let at = egui::pos2(area.left() + width + 34.0, area.center().y);
    let place = egui::Rect::from_center_size(at, vec2(36.0, 20.0));
    let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt(title).max_rect(place));
    toggle(ui, true, on, title);
    *on != before
}

/// Takes over the settings with one change.
fn change(settings: &Settings, change: &dyn Fn(&mut Settings)) -> Do {
    let mut settings = settings.clone();
    change(&mut settings);
    Do::Set(Box::new(settings))
}

impl View<'_> {
    pub fn panel(&mut self, ui: &mut Ui) {
        // Out of its place while it is drawn, so that each part can use the rest of the view.
        let mut panel = self.panel.take().expect("called only with a panel");
        match &mut panel {
            Panel::Palette { query } => self.palette_panel(ui, query),
            Panel::Posture => self.posture_panel(ui),
            Panel::Site { url } => self.site_panel(ui, url),
            Panel::About => self.about_panel(ui),
            Panel::Edit {
                what,
                title,
                url,
                folder,
            } => self.edit_panel(ui, what, title, url, folder),
            Panel::Updates { result, loading } => self.updates_panel(ui, result, *loading),
            Panel::Xray { url, result } => self.xray_panel(ui, url, result),
            Panel::Sweep { sites } => self.sweep_panel(ui, sites),
            Panel::Guard { warning, sure } => self.guard_panel(ui, warning, sure),
            Panel::Command { origin, text, sign } => self.command_panel(ui, origin, text, sign),
            Panel::Trust { site, signs, sites } => self.trust_panel(ui, site, signs, sites),
            Panel::Offer { url, signs } => self.offer_panel(ui, url, signs),
            Panel::HandOff { url, targets } => self.hand_off_panel(ui, url, targets),
            Panel::Cells { named, name } => self.cells_panel(ui, named, name),
            Panel::Audit {
                check,
                newest,
                total,
            } => self.audit_panel(ui, check, newest, *total),
            Panel::Clear(choice) => self.clear_panel(ui, choice),
            Panel::Restore {
                settings,
                bookmarks,
                kept,
                changes,
            } => self.restore_panel(ui, settings, bookmarks, kept, changes),
            Panel::Confirm {
                title, text, yes, ..
            } => self.confirm_panel(ui, title, text, yes),
            Panel::Color { origin, color, .. } => self.color_panel(ui, origin, color),
            Panel::SignIn {
                request,
                user,
                password,
                signs,
            } => self.sign_in_panel(ui, request, user, password, signs),
            Panel::Dialog { origin, dialog } => self.dialog_panel(ui, origin, dialog),
            Panel::Permission { origin, request } => self.permission_panel(ui, origin, request),
            Panel::Near { site, host, .. } => self.near_panel(ui, site, host),
            Panel::Camera { site, since, .. } => self.camera_panel(ui, site, since),
            Panel::Select { .. } => {} // see `select_list`
        }
        *self.panel = Some(panel);
    }

    fn palette_panel(&mut self, ui: &mut Ui, query: &mut String) {
        let scope = self.scope();
        let actions = &mut *self.actions;
        let field = ui.add(
            TextEdit::singleline(query)
                .margin(egui::Margin::symmetric(12, 7))
                .hint_text("Type a command")
                .desired_width(f32::INFINITY),
        );
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(EguiKey::Enter));
        if !field.has_focus() {
            field.request_focus();
        }
        let found = palette::search(query, scope);
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.spacing_mut().interact_size.y = 28.0;
        ui.spacing_mut().button_padding.y = 3.0;
        ui.add_space(6.0);
        // In a small window a description would push its row out of the panel.
        let narrow = ui.available_width() < 620.0;
        for (index, command) in found.iter().enumerate() {
            let about = match keys_of(command, &self.settings.shortcuts) {
                keys if narrow => keys.to_owned(),
                "" => command.description.to_owned(),
                keys => format!("{}   {keys}", command.description),
            };
            let space = vec2(ui.available_width(), 28.0);
            let row = super::widgets::row(ui, index == 0, None, command.title, about, space);
            if row.on_hover_text(command.description).clicked() || (index == 0 && entered) {
                actions.push(Do::Run(command.action));
            }
        }
        if found.is_empty() {
            ui.weak("No matching command.");
        }
    }

    fn posture_panel(&mut self, ui: &mut Ui) {
        let actions = &mut *self.actions;
        ui.heading(match self.cell.name() {
            Some(name) => format!("{name}: {} preset", self.preset.label),
            None => format!("{} preset", self.preset.label),
        });
        for (on, text) in self.preset.posture(self.cell.keeps_data(), self.applied) {
            ui.spacing_mut().interact_size.y = 20.0;
            ui.horizontal(|ui| {
                let (word, color) = if on {
                    ("On", theme::colors().accent)
                } else {
                    ("Off", theme::colors().quiet)
                };
                let (place, _) = ui.allocate_exact_size(vec2(28.0, 20.0), Sense::hover());
                let word = RichText::new(word).color(color);
                write_in(ui, place, Layout::left_to_right(Align::Center), word);
                // Inside `vertical`, a long line wraps.
                ui.vertical(|ui| ui.label(text));
            });
        }
        ui.reset_style();
        if matches!(self.cell.kind, Kind::Named(_)) {
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Color of this Cell:");
                for (index, (name, color)) in CELL_COLORS.iter().enumerate() {
                    if colored(ui, name, *color).clicked() {
                        actions.push(change(&self.settings, &|s| s.cell_color = index));
                    }
                }
            });
        }
        ui.add_space(4.0);
        if button(ui, "Change it in the settings").clicked() {
            actions.push(Do::Dismiss);
            actions.push(Do::Run(Action::Settings));
        }
        buttons(ui, actions, None, "Close");
    }

    /// What is known about the site, and what is different there. It hangs from the shield in the
    /// toolbar.
    fn site_panel(&mut self, ui: &mut Ui, url: &Url) {
        let actions = &mut *self.actions;
        let site = site_of(url).unwrap_or_default();
        let quiet = |text: &str| {
            let text = RichText::new(text).size(13.0);
            text.color(theme::colors().quiet)
        };
        ui.label(RichText::new(site.as_str()).font(theme::strong(16.0)));
        ui.label(quiet(match url.scheme() {
            "https" => {
                "The connection is encrypted: others on the network cannot read or change it. This says nothing about who runs the site."
            }
            _ if crate::address::is_onion(url) => {
                "Tor encrypts the connection to this onion service."
            }
            _ if downloads::may_connect(url, true) => "This page is from this computer.",
            _ => {
                "The connection is not encrypted: others on the network can read and change what you see and send."
            }
        }));
        ui.add_space(4.0);
        let tab = self.tabs.get(self.active);
        let blocked = tab.map_or_else(Default::default, |t| self.engine.blocked(&t.view));
        let count: usize = blocked.values().sum();
        let mut hosts: Vec<_> = blocked.iter().collect();
        hosts.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        let hosts: Vec<_> = hosts.iter().map(|(h, n)| format!("{h} ({n})")).collect();
        let (first, more) = hosts.split_at(hosts.len().min(6));
        let from = match (first.len(), more.len()) {
            (0, _) => String::new(),
            (_, 0) => format!("From {}.", first.join(", ")),
            (_, n) => format!("From {} and {n} more.", first.join(", ")),
        };
        // Only names that the settings accept.
        if sites_in(&site) == Ok(vec![site.clone()]) {
            if self.settings.block_ads {
                let mut on = !self.settings.ads_allowed.contains(&site);
                let about = match (on, count) {
                    (false, _) => "Off on this site. Reload the page to see it without.".to_owned(),
                    (_, 0) => "None on this page so far.".to_owned(),
                    (_, n) => format!(
                        "{n} blocked on this page. If something is missing, turn this off and reload."
                    ),
                };
                if switch(ui, &mut on, "Block ads and trackers", &about) {
                    actions.push(change(&self.settings, &|s| {
                        s.ads_allowed.retain(|s| *s != site);
                        if !on {
                            s.ads_allowed.push(site.clone());
                        }
                    }));
                }
                if !from.is_empty() {
                    ui.label(quiet(&from).size(12.0));
                }
            } else {
                ui.label(quiet("The ad blocker is off in the settings."));
            }
            let mut on = self.settings.cross_site_cookies.contains(&site);
            let about = "Inside pages of this site. Try it if a sign-in or payment field does not work, and reload.";
            if switch(ui, &mut on, "Cookies of other sites", about) {
                actions.push(change(&self.settings, &|s| {
                    s.cross_site_cookies.retain(|s| *s != site);
                    if on {
                        s.cross_site_cookies.push(site.clone());
                    }
                }));
            }
            // Aegis asks when a site wants it for the first time.
            if self.settings.near_allowed.contains(&site) {
                let about =
                    "You let this site reach this computer and other devices on your network.";
                if switch(ui, &mut true, "Reach your network", about) {
                    let without = |s: &mut Settings| s.near_allowed.retain(|s| *s != site);
                    actions.push(change(&self.settings, &without));
                }
            }
            if self.settings.camera_allowed.contains(&site) {
                let about = "You let this site use the camera without asking you.";
                if switch(ui, &mut true, "Use the camera", about) {
                    let without = |s: &mut Settings| s.camera_allowed.retain(|s| *s != site);
                    actions.push(change(&self.settings, &without));
                    actions.push(Do::StopCamera);
                }
            }
        }
        ui.add_space(4.0);
        ui.separator();
        ui.spacing_mut().item_spacing.y = 1.0;
        let space = vec2(ui.available_width(), 34.0);
        let clear = row(
            ui,
            false,
            Some(icon::DELETE),
            "Clear cookies and storage",
            "",
            space,
        );
        let clear = clear.on_hover_text("You will be signed out of this site.");
        if clear.clicked() {
            actions.push(Do::Sweep(vec![site.clone()]));
        }
        if row(ui, false, Some(icon::WARNING), "Warning signs", "", space).clicked() {
            actions.push(Do::Dismiss);
            actions.push(Do::Run(Action::Trust));
        }
    }

    fn about_panel(&mut self, ui: &mut Ui) {
        let actions = &mut *self.actions;
        ui.horizontal(|ui| {
            let (mark, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
            theme::logo(ui.painter(), mark);
            ui.vertical(|ui| {
                ui.heading("Aegis by Kavryn");
                ui.label(format!("Version {}", update::VERSION));
            });
        });
        ui.add_space(6.0);
        ui.label("Created by Ishan Munday.");
        ui.label("Built in Rust on the Servo engine. Free software under the Mozilla Public License 2.0; the licenses of all its parts are in LICENSES.txt, beside the program.");
        ui.label("Its security has not been reviewed by anyone outside the project.");
        buttons(ui, actions, None, "Close");
    }

    fn edit_panel(
        &mut self,
        ui: &mut Ui,
        what: &Edited,
        title: &mut String,
        url: &mut String,
        folder: &mut String,
    ) {
        let actions = &mut *self.actions;
        let (heading, name) = match what {
            Edited::Tile(None) => ("Add a shortcut", "Title"),
            Edited::Tile(Some(_)) => ("Change the shortcut", "Title"),
            Edited::Bookmark(_) => ("Change the bookmark", "Title"),
            Edited::Folder(old) if old.is_empty() => ("New folder", "Name"),
            Edited::Folder(_) => ("Rename the folder", "Name"),
        };
        ui.heading(heading);
        ui.add_space(4.0);
        let mut fields = vec![(name, &mut *title, "")];
        if !matches!(what, Edited::Folder(_)) {
            fields.push(("Address", &mut *url, "example.com"));
        }
        if matches!(what, Edited::Bookmark(_)) {
            fields.push(("Folder", &mut *folder, "None"));
        }
        let mut entered = false;
        egui::Grid::new("edit").num_columns(2).show(ui, |ui| {
            for (index, (name, text, hint)) in fields.into_iter().enumerate() {
                let label = ui.label(name);
                let width = (ui.available_width() - 20.0).clamp(160.0, 520.0);
                let field = TextEdit::singleline(text)
                    .hint_text(hint)
                    .margin(egui::Margin::symmetric(8, 6))
                    .desired_width(width);
                let field = ui.add(field).labelled_by(label.id);
                // The keyboard starts in the first one, once.
                let shown = ui.id().with("keyboard");
                if index == 0 && !ui.data(|d| d.get_temp(shown)).unwrap_or(false) {
                    ui.data_mut(|d| d.insert_temp(shown, true));
                    field.request_focus();
                }
                entered |= field.lost_focus() && ui.input(|i| i.key_pressed(EguiKey::Enter));
                ui.end_row();
            }
        });
        if matches!(what, Edited::Bookmark(_)) {
            let folders = self
                .engine
                .with_profile(|p| crate::bookmarks::folders(&p.kept.folders, &p.bookmarks));
            ui.horizontal_wrapped(|ui| {
                for name in folders.iter().take(20) {
                    if option(ui, folder == name, shorten(name, 30)).clicked() {
                        folder.clone_from(name);
                    }
                }
            });
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if primary(ui, "Save").clicked() || entered {
                actions.push(match what {
                    Edited::Tile(at) => Do::EditTile(*at, Some((title.clone(), url.clone()))),
                    Edited::Bookmark(old) => {
                        let new = (title.clone(), url.clone(), folder.clone());
                        Do::EditBookmark(old.clone(), Some(new))
                    }
                    Edited::Folder(old) => Do::Folder(old.clone(), title.clone()),
                });
            }
            if button(ui, "Cancel").clicked() {
                actions.push(Do::Dismiss);
            }
        });
    }

    fn updates_panel(
        &mut self,
        ui: &mut Ui,
        result: &Option<Result<Option<Update>, String>>,
        loading: bool,
    ) {
        let actions = &mut *self.actions;
        ui.heading("Updates");
        ui.label(format!("This is Aegis {}.", update::VERSION));
        match result {
            None => {
                ui.spinner();
            }
            Some(Err(e)) => {
                ui.colored_label(ui.visuals().error_fg_color, e.as_str());
            }
            Some(Ok(None)) => {
                ui.label("Aegis is up to date.");
            }
            Some(Ok(Some(update))) => {
                ui.label(format!("Aegis {} is available.", update.version));
                if loading {
                    ui.label("Downloading and checking it...");
                    ui.spinner();
                } else {
                    ui.label("All Aegis windows close, then open again with their tabs. Disposable and Tor windows do not open again.");
                    if primary(ui, "Update and restart").clicked() {
                        actions.push(Do::Update(update.clone()));
                    }
                }
            }
        }
        if self.cell.keeps_data() {
            let mut on = self.settings.check_updates;
            let text = "Check by itself when this window opens. GitHub then sees your IP address and when you use Aegis.";
            if tick(ui, &mut on, text).changed() {
                actions.push(change(&self.settings, &|s| s.check_updates = on));
            }
        }
        buttons(ui, actions, None, "Close");
    }

    fn xray_panel(
        &mut self,
        ui: &mut Ui,
        url: &Url,
        result: &Option<Result<Vec<Finding>, String>>,
    ) {
        let actions = &mut *self.actions;
        ui.heading(format!(
            "Site X-ray: {}",
            url.host_str().unwrap_or_default()
        ));
        match result {
            None => {
                ui.spinner();
            }
            Some(Err(e)) => {
                ui.colored_label(ui.visuals().error_fg_color, e.as_str());
            }
            Some(Ok(findings)) => {
                for (severity, text) in findings {
                    let (word, color) = match severity {
                        Severity::Ok => ("OK", ui.visuals().text_color()),
                        Severity::Info => ("Note", ui.visuals().text_color()),
                        Severity::Warn => ("Weak", ui.visuals().warn_fg_color),
                    };
                    ui.colored_label(color, format!("{word}:  {text}"));
                }
            }
        }
        buttons(ui, actions, None, "Close");
    }

    fn sweep_panel(&mut self, ui: &mut Ui, sites: &[String]) {
        let actions = &mut *self.actions;
        if sites.is_empty() {
            ui.label(format!(
                "No site has data older than {} days.",
                self.settings.sweep_after_days
            ));
            buttons(ui, actions, None, "Close");
            return;
        }
        ui.label("Clear cookies and storage of these sites? You will be signed out of them.");
        egui::ScrollArea::vertical()
            .max_height(160.0)
            .show(ui, |ui| {
                for site in sites.iter() {
                    ui.label(site.as_str());
                }
            });
        buttons(
            ui,
            actions,
            Some(("Clear", Do::Sweep(sites.to_vec()))),
            "Cancel",
        );
    }

    fn guard_panel(&mut self, ui: &mut Ui, warning: &Warning, sure: &mut bool) {
        let actions = &mut *self.actions;
        let site = site_of(&warning.url).unwrap_or_default();
        let block = warning.level == Level::Block;
        // Nothing speaks against the site, so it must not look like an alarm.
        let routine = matches!(&warning.signs[..], [s] if s.rule == FIRST_PASSWORD);
        ui.heading(match (warning.open, block) {
            _ if routine => format!("First password on {site}"),
            (false, false) => format!("Check {site} before you open it"),
            (false, true) => format!("Aegis stopped {site}"),
            (true, false) => format!("Be careful on {site}"),
            (true, true) => format!("Do not type anything on {site}"),
        });
        ui.label(shorten(warning.url.as_str(), 160));
        ui.add_space(6.0);
        sign_list(ui, &warning.signs);
        ui.add_space(6.0);
        ui.label(match (warning.open, warning.form) {
                    _ if routine => {
                        "Is this the address you wanted? Aegis asks once per site. It cannot tell whether a site is honest."
                    }
                    (true, _) => "The page is open. These signs do not prove fraud.",
                    (_, true) => {
                        "What you typed was not sent. These signs do not prove fraud."
                    }
                    _ => {
                        "This page was not requested. These signs do not prove fraud."
                    }
                });
        if block {
            tick(ui, sure, format!("I know {site} and want to continue"));
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let leave = if warning.open {
                "Leave this page"
            } else {
                "Do not open"
            };
            if primary(ui, leave).clicked() {
                actions.push(Do::Dismiss);
            }
            let elsewhere = !warning.open && !warning.form && self.preset.takes_pages();
            if elsewhere
                && let Ok(cell) = Cell::parse(&format!("{}~", self.preset.name))
                && button(ui, "Open in a disposable Cell")
                    .on_hover_text("A separate window without your cookies. It asks once more.")
                    .clicked()
            {
                actions.push(Do::HandOff(cell, warning.url.clone()));
            }
            if button_if(ui, !block || *sure, "Continue").clicked() {
                actions.push(Do::Proceed(false));
            }
            if !block
                && !routine
                && button(ui, "Continue, no more cautions here")
                    .on_hover_text("You can undo this under \"Warning signs and Trust Ledger\"")
                    .clicked()
            {
                actions.push(Do::Proceed(true));
            }
        });
    }

    fn command_panel(&mut self, ui: &mut Ui, origin: &str, text: &str, sign: &Sign) {
        let actions = &mut *self.actions;
        ui.heading(format!("{origin}: a command for your clipboard"));
        ui.label(sign.text.as_str());
        egui::ScrollArea::vertical()
            .max_height(120.0)
            .show(ui, |ui| ui.monospace(shorten(text, 2_000)));
        buttons(
            ui,
            actions,
            Some(("Copy it anyway", Do::Accept)),
            "Do not copy",
        );
    }

    fn trust_panel(&mut self, ui: &mut Ui, site: &str, signs: &[Sign], sites: &[(String, Site)]) {
        let actions = &mut *self.actions;
        ui.heading("Warning signs and Trust Ledger");
        if signs.is_empty() {
            ui.label("No warning signs on this page. That does not mean it is safe.");
        } else {
            ui.label(format!("On this page of {site}:"));
            sign_list(ui, signs);
        }
        ui.separator();
        ui.label("Aegis raises the protection of a site after a strong warning. It then asks before opening a page there with any warning sign. Only you can lower it.");
        egui::ScrollArea::vertical()
            .max_height(220.0)
            .show(ui, |ui| {
                for (name, held) in sites.iter() {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(name.as_str());
                        let mut offer = |ui: &mut Ui, label, change| {
                            if button(ui, label).clicked() {
                                actions.push(Do::Trust(name.clone(), change));
                            }
                        };
                        if held.quiet {
                            ui.label("no cautions, as you chose");
                            offer(ui, "Warn me again", Change::WarnAgain);
                        } else {
                            offer(ui, "Lower", Change::Lower);
                            offer(ui, "Never raise or caution here", Change::Quiet);
                        }
                    });
                    for reason in &held.reasons {
                        let when = ago(now().saturating_sub(reason.time));
                        ui.label(format!("- {} ({when})", reason.text));
                    }
                }
                if sites.is_empty() {
                    ui.weak("No site is raised.");
                }
            });
        buttons(ui, actions, None, "Close");
    }

    fn offer_panel(&mut self, ui: &mut Ui, url: &Url, signs: &[Sign]) {
        let actions = &mut *self.actions;
        let from = site_of(url).unwrap_or_default();
        ui.label(format!(
            "Download {} from {from}?",
            shorten(&file_name(url), 80)
        ));
        sign_list(ui, signs);
        buttons(
            ui,
            actions,
            Some(("Download", Do::Download(url.clone()))),
            "Cancel",
        );
    }

    fn hand_off_panel(&mut self, ui: &mut Ui, url: &Url, targets: &[Cell]) {
        let actions = &mut *self.actions;
        ui.label(format!(
            "Open this page of {} in another window?",
            site_of(url).unwrap_or_default()
        ));
        ui.label("The full address goes there. Your sign-in and what you typed stay here.");
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for target in targets.iter() {
                if button(ui, format!("Open in {}", target.label())).clicked() {
                    actions.push(Do::HandOff(target.clone(), url.clone()));
                }
            }
            if button(ui, "Cancel").clicked() {
                actions.push(Do::Dismiss);
            }
        });
    }

    fn cells_panel(&mut self, ui: &mut Ui, named: &[Cell], name: &mut String) {
        let actions = &mut *self.actions;
        ui.label("Open a separate window. It has its own cookies and settings.");
        ui.add_space(6.0);
        let startable = PRESETS.iter().filter(|p| p.blocked.is_none());
        ui.horizontal_wrapped(|ui| {
            for cell in startable.map(Cell::main).chain(named.iter().cloned()) {
                if cell != self.cell && button(ui, cell.label()).clicked() {
                    actions.push(Do::OpenCell(cell.id()));
                }
            }
        });
        // Tor windows have no Cells.
        if !self.preset.uses_tor() {
            let preset = self.preset;
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("New Cell in {}:", preset.label));
                let field = ui.add(
                    TextEdit::singleline(name)
                        .hint_text("Name, such as Work")
                        .desired_width(160.0),
                );
                let entered = field.lost_focus() && ui.input(|i| i.key_pressed(EguiKey::Enter));
                if button(ui, "Create").clicked() || entered {
                    actions.push(Do::OpenCell(format!("{}+{}", preset.name, name.trim())));
                }
                if button(ui, "Disposable")
                    .on_hover_text("Keeps nothing when it closes, except files you download")
                    .clicked()
                {
                    actions.push(Do::OpenCell(format!("{}~", preset.name)));
                }
            });
        }
        buttons(ui, actions, None, "Cancel");
    }

    fn audit_panel(
        &mut self,
        ui: &mut Ui,
        check: &Result<(), String>,
        newest: &[Entry],
        total: usize,
    ) {
        let actions = &mut *self.actions;
        ui.heading(format!("Audit log of {}", self.cell.label()));
        match check {
                    Ok(()) => ui.label(format!(
                        "{total} entries. The check found none changed or missing. The log holds site names, never full addresses."
                    )),
                    Err(e) => ui.colored_label(
                        ui.visuals().error_fg_color,
                        format!("The log failed its check: {e}."),
                    ),
                };
        egui::ScrollArea::vertical()
            .max_height(220.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for entry in newest.iter() {
                    ui.label(format!(
                        "{}  {}  {}  {}",
                        ago(now().saturating_sub(entry.time)),
                        entry.event.replace('-', " "),
                        entry.site,
                        entry.detail
                    ));
                }
            });
        buttons(ui, actions, Some(("Clear log", Do::WipeLog)), "Close");
    }

    fn clear_panel(&mut self, ui: &mut Ui, choice: &mut Clear) {
        let actions = &mut *self.actions;
        ui.heading("Clear browsing data");
        let keeps = self.cell.keeps_data();
        ui.horizontal_wrapped(|ui| {
            ui.label("How far back:");
            let all = [
                (Some(1), "Last hour"),
                (Some(24), "Last day"),
                (Some(7 * 24), "Last week"),
                (None, "Everything"),
            ];
            segments(ui, &mut choice.hours, &all);
        });
        if keeps {
            tick(ui, &mut choice.history, "History");
        }
        tick(ui, &mut choice.downloads, "Download list. The files stay.");
        tick(ui, &mut choice.tabs, "All closed tabs");
        tick(ui, &mut choice.cache, "The whole memory cache");
        tick(
            ui,
            &mut choice.sites,
            "All cookies and site storage. You will be signed out.",
        );
        ui.weak("Bookmarks, settings, the Trust Ledger and the audit log stay.");
        let clear = Do::Clear(choice.clone());
        buttons(ui, actions, Some(("Clear", clear)), "Cancel");
    }

    fn restore_panel(
        &mut self,
        ui: &mut Ui,
        settings: &Settings,
        bookmarks: &[Bookmark],
        kept: &Kept,
        changes: &[String],
    ) {
        let actions = &mut *self.actions;
        ui.heading("Restore this backup?");
        ui.label(format!(
            "All settings of this window are replaced. Bookmarks to add: {}.",
            bookmarks.len()
        ));
        if !changes.is_empty() {
            ui.label("It changes your protection:");
            for change in changes.iter() {
                ui.colored_label(ui.visuals().warn_fg_color, format!("- {change}"));
            }
        }
        let restore = Do::Restore(Box::new(settings.clone()), bookmarks.to_vec(), kept.clone());
        buttons(ui, actions, Some(("Restore", restore)), "Cancel");
    }

    fn confirm_panel(&mut self, ui: &mut Ui, title: &str, text: &str, yes: &'static str) {
        let actions = &mut *self.actions;
        ui.heading(title);
        ui.label(text);
        buttons(ui, actions, Some((yes, Do::Accept)), "Cancel");
    }

    fn color_panel(&mut self, ui: &mut Ui, origin: &str, color: &mut [u8; 3]) {
        let actions = &mut *self.actions;
        ui.strong(format!("{origin} asks for a color:"));
        ui.horizontal(|ui| {
            called(ui.color_edit_button_srgb(color), "Color");
            let [r, g, b] = color;
            ui.monospace(format!("#{r:02x}{g:02x}{b:02x}"));
        });
        buttons(ui, actions, Some(("Use this color", Do::Accept)), "Cancel");
    }

    fn sign_in_panel(
        &mut self,
        ui: &mut Ui,
        request: &AuthenticationRequest,
        user: &mut String,
        password: &mut String,
        signs: &[Sign],
    ) {
        let actions = &mut *self.actions;
        let origin = request.url().origin().ascii_serialization();
        ui.heading(format!("{origin} asks you to sign in"));
        sign_list(ui, signs);
        let hidden = downloads::may_connect(request.url(), true);
        if !hidden {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "This connection is not encrypted. Others on the network can read your password.",
            );
        }
        let mut entered = false;
        egui::Grid::new("sign in").num_columns(2).show(ui, |ui| {
            let label = ui.label("Name");
            let margin = egui::Margin::symmetric(8, 6);
            let field = TextEdit::singleline(user).margin(margin);
            ui.add(field.desired_width(260.0)).labelled_by(label.id);
            ui.end_row();
            let label = ui.label("Password");
            let field = ui
                .add(
                    TextEdit::singleline(password)
                        .password(true)
                        .margin(margin)
                        .desired_width(260.0),
                )
                .labelled_by(label.id);
            entered = field.lost_focus() && ui.input(|i| i.key_pressed(EguiKey::Enter));
            ui.end_row();
        });
        ui.weak("Aegis does not keep the password after this window closes.");
        if entered {
            actions.push(Do::Accept);
        }
        buttons(ui, actions, Some(("Sign in", Do::Accept)), "Cancel");
    }

    fn dialog_panel(&mut self, ui: &mut Ui, origin: &str, dialog: &mut SimpleDialog) {
        let actions = &mut *self.actions;
        ui.strong(format!("{origin} says:"));
        egui::ScrollArea::vertical()
            .max_height(160.0)
            .show(ui, |ui| ui.label(dialog.message()));
        if let SimpleDialog::Prompt(prompt) = dialog {
            let mut text = prompt.current_value().to_owned();
            let field = ui.text_edit_singleline(&mut text);
            if called(field, "Answer").changed() {
                prompt.set_current_value(&text);
            }
        }
        let cancel = if matches!(dialog, SimpleDialog::Alert(_)) {
            "Close"
        } else {
            "Cancel"
        };
        let accept = (cancel == "Cancel").then_some(("OK", Do::Accept));
        buttons(ui, actions, accept, cancel);
    }

    fn camera_panel(&mut self, ui: &mut Ui, site: &str, since: &mut Option<Instant>) {
        /// A page could have the user click where "allow" will be a moment later.
        const TIME_TO_READ: Duration = Duration::from_millis(700);
        let since = since.get_or_insert_with(Instant::now);
        let left = TIME_TO_READ.saturating_sub(since.elapsed());
        let can = left.is_zero();
        if !can {
            ui.ctx().request_repaint_after(left);
        }
        let actions = &mut *self.actions;
        ui.heading(format!("{site} wants to use your camera"));
        ui.label("The camera is off. If you allow it, the site can see and keep what the camera sees, until you leave the page or press \"Camera is on\" in the toolbar.");
        ui.label("Aegis never records sound.");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            // Whoever answers without reading should not have let somebody look.
            if primary(ui, "Do not allow").clicked() {
                actions.push(Do::Dismiss);
            }
            if button_if(ui, can, "Allow this time").clicked() {
                actions.push(Do::AllowCamera(false));
            }
            if self.preset.keeps_yes_for_camera()
                && sites_in(site) == Ok(vec![site.to_owned()])
                && button_if(ui, can, "Always allow this site").clicked()
            {
                actions.push(Do::AllowCamera(true));
            }
        });
    }

    fn near_panel(&mut self, ui: &mut Ui, site: &str, host: &str) {
        let actions = &mut *self.actions;
        ui.heading(format!("{site} wants to reach your own network"));
        ui.label(format!(
            "It asked for {}, which is this computer or a device on your network, such as your router. Aegis blocked the request.",
            shorten(host, 80)
        ));
        ui.label("Only sites that work with a program or device of yours need this. Allow it only if you know why.");
        let allow = Some(("Allow this site and reload", Do::Accept));
        buttons(ui, actions, allow, "Refuse");
    }

    fn permission_panel(&mut self, ui: &mut Ui, origin: &str, request: &PermissionRequest) {
        let actions = &mut *self.actions;
        ui.label(format!("{origin} asks to use: {:?}", request.feature()));
        buttons(ui, actions, Some(("Allow once", Do::Accept)), "Refuse");
    }

    /// The choices of a list in a page. They hang from its field, as people expect.
    pub fn select_list(&mut self, ui: &Ui, page: egui::Rect) {
        let Some(Panel::Select { select }) = &mut *self.panel else {
            return;
        };
        let window = ui.ctx().content_rect();
        let points = ui.ctx().pixels_per_point();
        let at = select.position().to_f32();
        let field = egui::Rect::from_min_max(
            page.min + vec2(at.min.x, at.min.y) / points,
            page.min + vec2(at.max.x, at.max.y) / points,
        );
        let (id, mut close) = (select.id(), false);
        // A click beside the list closes it, and the page does not see it.
        egui::Area::new(egui::Id::new("beside the list"))
            .order(egui::Order::Middle)
            .fixed_pos(window.min)
            .show(ui.ctx(), |ui| {
                let (_, beside) = ui.allocate_exact_size(window.size(), Sense::CLICK);
                close = beside.clicked();
            });
        let multiple = select.allow_select_multiple();
        let mut chosen = select.selected_options();
        let before = chosen.clone();
        let (below, above) = (page.bottom() - field.bottom(), field.top() - page.top());
        let up = below < 200.0 && above > below;
        let (pivot, y, room) = if up {
            (egui::Align2::LEFT_BOTTOM, field.top() - 2.0, above)
        } else {
            (egui::Align2::LEFT_TOP, field.bottom() + 2.0, below)
        };
        egui::Area::new(egui::Id::new("list of the page"))
            .order(egui::Order::Foreground)
            .pivot(pivot)
            .fixed_pos(egui::pos2(field.left(), y))
            .constrain_to(window)
            .show(ui.ctx(), |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.set_width(field.width().clamp(140.0, (page.width() - 24.0).max(140.0)));
                    let mut row = |ui: &mut Ui, option: &servo::SelectElementOption| {
                        let on = chosen.contains(&option.id);
                        let label = option.label.trim();
                        let label = if label.is_empty() { " " } else { label };
                        let space = vec2(ui.available_width(), 26.0);
                        let line = ui.add_enabled_ui(!option.is_disabled, |ui| {
                            super::widgets::row(ui, on, None, label, "", space)
                        });
                        let first = ui.id().with("first");
                        if on && ui.data(|d| d.get_temp(first)) != Some(id) {
                            ui.data_mut(|d| d.insert_temp(first, id));
                            line.inner.request_focus();
                            line.inner.scroll_to_me(Some(Align::Center));
                        }
                        if line.inner.clicked() {
                            match (multiple, on) {
                                (true, true) => chosen.retain(|id| *id != option.id),
                                (true, false) => chosen.push(option.id),
                                (false, _) => {
                                    chosen = vec![option.id];
                                    close = true;
                                }
                            }
                        }
                    };
                    let highest = (room - 24.0).clamp(100.0, 360.0);
                    egui::ScrollArea::vertical()
                        .max_height(highest)
                        .min_scrolled_height(highest)
                        .show(ui, |ui| {
                            for entry in select.options() {
                                match entry {
                                    SelectElementOptionOrOptgroup::Option(option) => {
                                        row(ui, option)
                                    }
                                    SelectElementOptionOrOptgroup::Optgroup { label, options } => {
                                        ui.strong(label.as_str());
                                        options.iter().for_each(|option| row(ui, option));
                                    }
                                }
                            }
                        });
                });
            });
        if chosen != before {
            select.select(chosen);
        }
        if close {
            self.actions.push(Do::Accept);
        }
    }
}

fn sign_list(ui: &mut Ui, signs: &[Sign]) {
    for sign in signs {
        ui.colored_label(ui.visuals().warn_fg_color, format!("- {}", sign.text));
    }
}

pub(super) fn buttons(ui: &mut Ui, actions: &mut Vec<Do>, yes: Option<(&str, Do)>, no: &str) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if let Some((label, action)) = yes
            && button(ui, label).clicked()
        {
            actions.push(action);
        }
        if button(ui, no).clicked() {
            actions.push(Do::Dismiss);
        }
    });
}
