//! Carries out what the user did in the interface.

use std::mem;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use egui::Popup;
use servo::{WebRenderDebugOption, WebView, WebViewId};
use url::Url;
use winit::dpi::PhysicalSize;
use winit::window::Fullscreen;

use super::bar::{DOWNLOADS, Field};
use super::dock::Part;
use super::pages::Typed;
use super::start::MAX_TILES;
use super::tabs::TAB_LIST;
use super::{Again, Browser, Clear, Do, Find, Full, MAX_TABS, Page, Panel, Tab};
use crate::address::{parse_address, site_of};
use crate::bookmarks::{self, Bookmark};
use crate::cell::{self, Cell};
use crate::downloads::{self, State};
use crate::handoff;
use crate::ledger::Change;
use crate::palette::Action;
use crate::profile::{Kept, LastTab};
use crate::settings::{Background, Settings, Startup};
use crate::system::now;
use crate::update;

/// Larger files are no backups or bookmarks of a person.
const MAX_IMPORT: u64 = 50_000_000;

pub(super) fn blank() -> Url {
    Url::parse("about:blank").expect("about:blank is valid")
}

fn is_site(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

impl Browser {
    pub(super) fn act(&mut self, action: Do) {
        self.window.request_redraw();
        if !matches!(action, Do::Menu(_)) {
            self.menu = None;
        }
        match action {
            Do::Run(action) => self.run_command(action),
            Do::Go(text) => self.go(&text),
            Do::Open(text, behind) => self.open_tab(text, behind),
            Do::Show(index) => self.show_tab(index),
            Do::Close(index) => self.close(index),
            Do::CloseOthers(index, from) => self.close_others(index, from),
            Do::CloseThem(ids) => self.close_them(ids),
            Do::Reload(index) => {
                if let Some(view) = self.tabs.get(index).map(|t| t.view.clone()) {
                    self.drop_warning(&view);
                    view.reload();
                }
            }
            Do::Reopen(index) => {
                if index < self.closed.len() && self.has_room() {
                    let last = self.closed.remove(index);
                    self.act(Do::Open(last.url, false));
                }
            }
            Do::ForgetClosed => self.closed.clear(),
            Do::Duplicate(index) => {
                let url = self.tabs.get(index).and_then(Tab::address);
                if let Some(url) = url {
                    self.act(Do::Open(url, false));
                }
            }
            Do::MoveTab(from, to) => self.move_tab(from, to),
            Do::Pin(index) => self.pin_tab(index),
            Do::Switch(url) => self.switch_to(url),
            Do::Offer(url) => {
                self.menu = None;
                let signs = self.engine().check(&url);
                self.ask(Panel::Offer { url, signs });
            }
            Do::Download(url) => {
                self.panel = None;
                self.download(url);
                self.next_question();
            }
            Do::Cancel(id) => {
                if let Some(progress) = self.engine().progress(id) {
                    progress.cancel();
                }
            }
            Do::Retry(id) => self.retry_download(id),
            Do::Keep(id) => {
                if let Err(e) = self.engine().keep_download(id) {
                    self.tell(format!("Could not keep the file: {e}"));
                }
            }
            Do::PutAway(id) => self.shown_downloads.retain(|d| *d != id),
            Do::Forget(id) => {
                self.shown_downloads.retain(|d| *d != id);
                self.engine()
                    .with_profile(|p| p.downloads.retain(|r| r.id != id));
                self.engine().save_lists();
            }
            Do::ForgetDownloads => {
                self.engine()
                    .with_profile(|p| p.downloads.retain(|r| r.state == State::Running));
                self.engine().save_lists();
            }
            Do::ShowFile(path) => self.show_file(&path),
            Do::OpenFile(path) => self.open_file(&path),
            Do::DefaultBrowser => self.choose_default_browser(),
            Do::PickDownloads => {
                let dialog = rfd::FileDialog::new().set_parent(&self.window);
                if let Some(folder) = dialog.pick_folder() {
                    self.change_settings(|s| s.downloads_dir = Some(folder));
                }
            }
            Do::Sweep(sites) => self.sweep(sites),
            Do::Clear(choice) => {
                self.panel = None;
                self.clear(&choice);
                self.next_question();
            }
            Do::Set(settings) => self.set(*settings),
            Do::DeleteVisits(ids) => {
                self.engine().with_profile(|p| p.history.remove(&ids));
                self.engine().save_history();
                self.pages.history.selected.clear();
            }
            Do::ExportHistory(found) => {
                let text = self.engine().with_profile(|p| p.history.to_csv(&found));
                self.save_file("Aegis history.csv", ("Table", "csv"), &text);
            }
            Do::EditBookmark(old, new) => self.edit_bookmark(&old, new),
            Do::ShiftBookmark(from, to) => {
                self.keep(|p| bookmarks::shift(&mut p.bookmarks, from, to));
            }
            Do::FileBookmark(at, folder) => self.keep(|p| {
                if let Some(mark) = p.bookmarks.get_mut(at) {
                    mark.folder = folder;
                }
            }),
            Do::Folder(old, new) => self.edit_folder(old, new),
            Do::ReadDone(url) => self.keep(|p| p.kept.reading.retain(|b| b.url != url)),
            Do::MoveTile(from, to) => {
                self.keep(|p| bookmarks::shift(&mut p.kept.tiles, from, to));
            }
            Do::EditTile(at, new) => self.edit_tile(at, new),
            Do::ExportBookmarks => {
                let text = self
                    .engine()
                    .with_profile(|p| bookmarks::to_html(&p.bookmarks));
                self.save_file("Aegis bookmarks.html", ("Bookmarks", "html"), &text);
            }
            Do::ImportBookmarks => self.import_bookmarks(),
            Do::BackUp => {
                let text = self
                    .engine()
                    .with_profile(|p| backup(&p.settings, &p.bookmarks, &p.kept));
                self.save_file("Aegis backup.json", ("Aegis backup", "json"), &text);
            }
            Do::PickBackup => self.pick_backup(),
            Do::Restore(settings, marks, kept) => self.restore_backup(settings, marks, kept),
            Do::HandOff(to, url) => self.hand_off(to, url),
            Do::OpenCell(id) => self.open_cell(id),
            Do::DeleteCell(cell) => self.delete_cell(cell),
            Do::Proceed(quiet) => self.proceed(quiet),
            Do::Trust(site, change) => {
                self.change_trust(&site, change);
                self.panel = Some(self.trust_panel());
            }
            Do::WipeLog => {
                if let Err(e) = self.engine().with_profile(|p| p.audit.wipe()) {
                    self.tell(format!("Could not clear the whole audit log: {e}"));
                }
                self.panel = Some(self.audit_panel());
            }
            Do::Update(update) => {
                if let Some(Panel::Updates { loading, .. }) = &mut self.panel {
                    *loading = true;
                    self.engine().get_update(update);
                }
            }
            Do::Ask(panel) => self.ask(*panel),
            Do::Accept => self.answer(true),
            Do::Dismiss => self.answer(false),
            Do::AllowCamera(always) => {
                if let Some(Panel::Camera { site, .. }) = &self.panel
                    && always
                {
                    let site = site.clone();
                    self.change_settings(|s| s.camera_allowed.push(site));
                }
                self.answer(true);
            }
            Do::StopCamera => {
                if let Some(tab) = self.tab() {
                    self.engine().stop_camera(&tab.view);
                }
                self.tell("The camera is off. This page can ask again after you reload it.");
            }
            Do::ClearNotice => self.notice = None,
            Do::NoticeButton => {
                if let Some((_, does)) = self.notice.take().and_then(|n| n.does) {
                    self.act(*does);
                }
            }
            Do::ClearNotices => self.notices.clear(),
            Do::Find(back) => {
                if let (Some(find), Some(tab)) = (&self.find, self.tab()) {
                    self.engine().find(&tab.view, &find.words, back);
                }
            }
            Do::CloseFind => self.close_find(),
            Do::Menu(action) => {
                if let Some(menu) = self.menu.take() {
                    menu.control.select(action);
                }
                self.page_has_keys = true;
            }
            Do::Script(text) => {
                if let Some(tab) = self.tab().filter(|t| t.page().is_none()) {
                    self.engine().run_script(&tab.view, &text);
                }
            }
            Do::Inspect => self.inspect(),
            Do::Elements(point) => self.show_elements(point),
            Do::Element(at, name) => {
                if let Some(tab) = self.tab().filter(|t| t.page().is_none()) {
                    self.engine().element(&tab.view, at, &name);
                    self.pages.dock.measured = Some(Instant::now());
                }
            }
            Do::Profiler => self.toggle_profiler(),
            Do::Copy(text) => self.engine().copy(text),
            Do::Paste(field, go) => self.paste(field, go),
            Do::ClearCache => {
                self.engine().clear_cache();
                self.tell("The cache is empty.");
            }
            Do::Side(part) => {
                self.pages.cells = None;
                self.change_settings(|s| s.sidebar = part);
            }
            Do::Fold(small) => self.change_settings(|s| {
                s.small_column = small;
                // An open list needs the whole width.
                if small {
                    s.sidebar.clear();
                }
            }),
            Do::Section(section) => {
                self.open_page(Page::Settings);
                self.pages.section = section;
                self.pages.search.clear();
            }
            Do::Picture(choose) => self.change_picture(choose),
            Do::Restart => {
                self.again = Again::Itself;
                self.quit();
            }
            Do::Quit => {
                self.save_session();
                self.tabs.clear();
            }
            Do::Move => {
                // Fails only where a window cannot be moved this way.
                let _ = self.window.drag_window();
            }
            Do::Minimize => self.window.set_minimized(true),
            Do::Maximize => self.window.set_maximized(!self.window.is_maximized()),
        }
    }

    fn open_tab(&mut self, text: String, behind: bool) {
        let Some(url) = parse_address(&text, None) else {
            return self.tell("This address cannot be opened.");
        };
        if self.has_room() {
            let front = self.engine().with_profile(|p| p.settings.links_front);
            let behind = behind && !front;
            let view = self.engine().open(url, self.window.scale_factor() as f32);
            self.add_tab(Tab::new(view, Some(Page::Start)), behind);
        }
    }

    fn close_others(&mut self, index: usize, from: usize) {
        let others = self.tabs.iter().enumerate().skip(from);
        let others = others.filter(|(i, tab)| *i != index && !tab.pinned);
        let others: Vec<_> = others.map(|(_, tab)| tab.view.id()).collect();
        let count = others.len();
        let does = Do::CloseThem(others);
        if count > 1 && self.engine().with_profile(|p| p.settings.ask_close) {
            self.ask(Panel::Confirm {
                title: format!("Close {count} tabs?"),
                text: "You can open them again from the list of closed tabs.".into(),
                yes: "Close them",
                does: Some(Box::new(does)),
            });
        } else {
            self.act(does);
        }
    }

    fn close_them(&mut self, ids: Vec<WebViewId>) {
        for index in (0..self.tabs.len()).rev() {
            if ids.contains(&self.tabs[index].view.id()) {
                self.close_tab(index);
            }
        }
    }

    fn move_tab(&mut self, from: usize, to: usize) {
        if from < self.tabs.len() && to < self.tabs.len() {
            let active = self.tabs[self.active].view.id();
            let pins = self.tabs.iter().filter(|t| t.pinned).count();
            let tab = self.tabs.remove(from);
            // Pinned tabs stay before the others.
            let to = if tab.pinned {
                to.min(pins - 1)
            } else {
                to.max(pins)
            };
            self.tabs.insert(to, tab);
            let place = self.tabs.iter().position(|t| t.view.id() == active);
            self.active = place.unwrap_or(0);
        }
    }

    fn pin_tab(&mut self, index: usize) {
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.pinned = !tab.pinned;
            let pinned = tab.pinned;
            let pins = self.tabs.iter().filter(|t| t.pinned).count();
            self.act(Do::MoveTab(index, pins - usize::from(pinned)));
        }
    }

    fn switch_to(&mut self, url: String) {
        let mut others = self.tabs.iter().enumerate();
        let there = others.find(|(i, t)| *i != self.active && t.address().as_ref() == Some(&url));
        match there.map(|(index, _)| index) {
            Some(index) => self.show_tab(index),
            None => self.go(&url),
        }
    }

    fn retry_download(&mut self, id: usize) {
        let url = self.engine().with_profile(|p| {
            let record = p.downloads.iter().find(|r| r.id == id)?;
            Url::parse(&record.url).ok()
        });
        if url.is_some_and(|url| self.download(url)) {
            self.act(Do::Forget(id));
        }
    }

    fn choose_default_browser(&mut self) {
        // Only the installer tells Windows about Aegis.
        let installed = std::env::current_exe()
            .is_ok_and(|program| program.with_file_name("uninstall.exe").exists());
        let page = "ms-settings:defaultapps?registeredAppUser=Aegis";
        if !installed {
            self.tell("Install Aegis first. Windows offers only installed browsers.");
        } else if let Err(e) = Command::new("explorer.exe").arg(page).spawn() {
            self.tell(format!("Could not open Windows settings: {e}"));
        }
    }

    fn sweep(&mut self, sites: Vec<String>) {
        self.engine().sweep(&sites);
        self.pages.sites = None;
        self.tell(format!(
            "Cleared cookies and storage of {} site(s).",
            sites.len()
        ));
        if matches!(self.panel, Some(Panel::Sweep { .. })) {
            self.panel = None;
            self.next_question();
        }
    }

    fn edit_folder(&mut self, old: String, new: String) {
        if old.is_empty() && new.trim().is_empty() {
            return self.tell("A folder needs a name.");
        }
        self.keep(|p| {
            bookmarks::rename_folder(&mut p.kept.folders, &mut p.bookmarks, &old, &new);
        });
        self.edited();
    }

    fn import_bookmarks(&mut self) {
        if let Some(text) = self.read_file(("Bookmarks", "html")) {
            let text = String::from_utf8_lossy(&text);
            let count = self
                .engine()
                .with_profile(|p| bookmarks::from_html(&mut p.bookmarks, &text, now()));
            self.engine().save_lists();
            self.tell(format!("Added {count} new bookmark(s)."));
        }
    }

    fn pick_backup(&mut self) {
        if let Some(text) = self.read_file(("Aegis backup", "json")) {
            match read_backup(&text) {
                Ok((settings, bookmarks, kept)) => {
                    let changes = self
                        .engine()
                        .with_profile(|p| settings.protection_changes(&p.settings));
                    self.ask(Panel::Restore {
                        settings: Box::new(settings),
                        bookmarks,
                        kept,
                        changes,
                    });
                }
                Err(e) => self.tell(e),
            }
        }
    }

    fn restore_backup(&mut self, settings: Box<Settings>, marks: Vec<Bookmark>, kept: Kept) {
        self.panel = None;
        self.set(*settings);
        self.keep(|p| {
            for (list, new) in [
                (&mut p.bookmarks, &marks),
                (&mut p.kept.reading, &kept.reading),
                (&mut p.kept.tiles, &kept.tiles),
            ] {
                new.iter().for_each(|mark| bookmarks::restore(list, mark));
            }
            p.kept.tiles.truncate(MAX_TILES);
            p.kept.zoom.extend(kept.zoom);
            for folder in &kept.folders {
                bookmarks::rename_folder(&mut p.kept.folders, &mut [], "", folder);
            }
        });
        self.next_question();
    }

    fn hand_off(&mut self, to: Cell, url: Url) {
        self.panel = None;
        self.menu = None;
        self.tell(format!("Opening the page in {}...", to.label()));
        let program = std::env::current_exe().ok();
        self.engine().hand_off(to, url, program);
        self.next_question();
    }

    fn open_cell(&mut self, id: String) {
        let started = Cell::parse(&id).and_then(|cell| start(&cell));
        // A refused name stays, so that it can be corrected.
        match started {
            Ok(()) => {
                self.notice = None;
                self.panel = None;
                self.pages.cells = None;
                self.next_question();
            }
            Err(e) => self.tell(e),
        }
    }

    fn delete_cell(&mut self, cell: Cell) {
        self.pages.cells = None;
        match cell::remove_closed(&self.engine().base(), &cell) {
            Ok(()) => self.tell(format!("Deleted {}.", cell.label())),
            Err(e) => self.tell(format!("Could not delete {}: {e}.", cell.label())),
        }
    }

    fn proceed(&mut self, quiet: bool) {
        if let Some(Panel::Guard { warning, .. }) = self.panel.take() {
            let site = site_of(&warning.url).unwrap_or_default();
            if self.engine().proceed(&warning) {
                if quiet {
                    self.change_trust(&site, Change::Quiet);
                }
                if warning.form {
                    self.tell("Nothing was sent. Submit the form again to continue.");
                }
            }
        }
        self.page_has_keys = true;
        self.next_question();
    }

    fn inspect(&mut self) {
        if let Some(tab) = self.tab().filter(|t| t.page().is_none()) {
            match self.pages.dock.part {
                Part::Elements => self.engine().elements(&tab.view, None),
                Part::Source => self.engine().source(&tab.view),
                _ => self.engine().inspect(&tab.view),
            }
        }
    }

    fn show_elements(&mut self, point: Option<(f32, f32)>) {
        if let Some(tab) = self.tab().filter(|t| t.page().is_none()) {
            let view = tab.view.clone();
            let asked = (view.id(), view.url(), self.is_loading(tab));
            self.engine().elements(&view, point);
            self.dock = true;
            self.pages.dock.forget();
            self.pages.dock.part = Part::Elements;
            self.pages.dock.asked = Some(asked);
        }
    }

    fn toggle_profiler(&mut self) {
        // The engine draws for all tabs at once, so any tab reaches it.
        if let Some(tab) = self.tab() {
            tab.view
                .toggle_webrender_debugging(WebRenderDebugOption::Profiler);
            self.pages.dock.profiler ^= true;
        }
    }

    fn paste(&mut self, field: Field, go: bool) {
        let text = self.egui.egui_winit.clipboard_text().unwrap_or_default();
        // An address has one line. Others may come from what was copied around it.
        let line = text.lines().map(str::trim).find(|line| !line.is_empty());
        let line: String = line.unwrap_or_default().chars().take(8_000).collect();
        if line.is_empty() {
            self.tell("There is no text to paste.");
        } else if go {
            self.go(&line);
        } else if field == Field::Start {
            (self.pages.start.text, self.pages.start.focus) = (line, true);
        } else {
            self.address = line;
            self.editing = true;
            self.focus_address = true;
        }
    }

    fn go(&mut self, text: &str) {
        self.editing = false;
        if let Some(name) = text.trim().strip_prefix("aegis://") {
            match Page::named(name) {
                Some(page) => self.open_page(page),
                None => self.tell("Aegis has no page with this name."),
            }
            return;
        }
        let search = self.engine().with_profile(|p| p.settings.search.clone());
        let banking = self.engine().preset().is_banking();
        let search = (!banking && !search.is_empty()).then_some(search.as_str());
        match (parse_address(text, search), self.tab().is_some()) {
            (Some(url), true) => {
                self.leave_own_page();
                let view = self.tabs[self.active].view.clone();
                self.drop_warning(&view);
                self.engine().navigate(&view, url);
                self.page_has_keys = true;
                self.pages.start = Typed::default();
            }
            _ => {
                // What was typed on the start page is still there, so it can be corrected.
                self.pages.start.focus = !self.pages.start.text.is_empty();
                self.tell("Enter a web address, such as example.com.");
            }
        }
    }

    /// Changes what the user keeps, and writes it.
    fn keep<T>(&self, change: impl FnOnce(&mut crate::profile::Profile) -> T) -> T {
        let result = self.engine().with_profile(change);
        self.engine().save_lists();
        result
    }

    /// Goes to the user's home page, or to the start page.
    fn go_home(&mut self) {
        let home = self.engine().with_profile(|p| p.settings.home.clone());
        if !home.is_empty() {
            return self.go(&home);
        }
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        match (tab.own, tab.page()) {
            // A page opened it, and may still write in it.
            (None, _) => return self.new_tab(),
            (_, Some(_)) => tab.own = Some(Page::Start),
            _ => {
                let view = tab.view.clone();
                self.leave_own_page();
                self.drop_warning(&view);
                self.engine().navigate(&view, blank());
            }
        }
        self.pages.start.focus = true;
        self.update_title();
    }

    /// Shows one of Aegis's own pages: where it is open, in an unused tab, or in a new one.
    pub(super) fn open_page(&mut self, page: Page) {
        if !page.is_for(self.engine().cell()) {
            return self.tell("This window keeps no data, so this page is not available.");
        }
        if page == Page::Settings {
            // The settings offer it only if it is there.
            self.load_picture();
        }
        if let Some(index) = self.tabs.iter().position(|t| t.page() == Some(page)) {
            return self.show_tab(index);
        }
        if self.tab().is_some_and(|t| t.page().is_some()) {
            self.tabs[self.active].own = Some(page);
            self.editing = false;
            self.page_has_keys = false;
            self.update_title();
        } else if self.has_room() {
            let view = self
                .engine()
                .open(blank(), self.window.scale_factor() as f32);
            self.add_tab(Tab::new(view, Some(page)), false);
        }
    }

    /// A tab that goes to a site shows the start page if it ever becomes empty again. Else
    /// a site could go back and put Aegis's settings under the pointer.
    fn leave_own_page(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.own = tab.own.map(|_| Page::Start);
        }
    }

    pub(super) fn has_room(&mut self) -> bool {
        let room = self.tabs.len() < MAX_TABS;
        if !room {
            self.tell(format!("Aegis opens at most {MAX_TABS} tabs."));
        }
        room
    }

    /// Closes a tab, and with the last one the window, unless the user wants it to stay.
    fn close(&mut self, index: usize) {
        if self.tabs.len() > 1 {
            return self.close_tab(index);
        }
        let ends = self.engine().with_profile(|p| p.settings.last_tab_closes);
        if ends || self.tab().is_none_or(|t| t.page() == Some(Page::Start)) {
            self.quit();
        } else {
            let old = self.tabs[0].view.id();
            self.new_tab();
            self.act(Do::CloseThem(vec![old]));
        }
    }

    /// Closes the window. Downloads would be lost, so they are asked about.
    /// So are several tabs, if the user wants that and they would not come back.
    pub(super) fn quit(&mut self) {
        if update::is_closing(&self.engine().base()) {
            self.again = Again::Updated;
        }
        let count = self.tabs.len();
        let ask = self
            .engine()
            .with_profile(|p| p.settings.ask_close && p.settings.startup != Startup::LastTabs);
        let (text, yes) = if self.engine().is_downloading() {
            let text = "A download is still running. Closing the window cancels it.";
            (text.to_owned(), "Close and cancel it")
        } else if ask && count > 1 && self.again == Again::No {
            (format!("It has {count} tabs."), "Close it")
        } else {
            return self.act(Do::Quit);
        };
        let waits = |p: &Panel| matches!(p, Panel::Confirm { does: Some(d), .. } if matches!(**d, Do::Quit));
        if !self.panel.iter().chain(&self.waiting).any(waits) {
            self.ask(Panel::Confirm {
                title: "Close this window?".into(),
                text,
                yes,
                does: Some(Box::new(Do::Quit)),
            });
        }
    }

    /// Starts a download, unless the user is asked for a folder and names none.
    fn download(&mut self, url: Url) -> bool {
        let (dir, ask, show) = self.engine().with_profile(|p| {
            let s = &p.settings;
            (s.downloads_dir.clone(), s.ask_folder, s.show_downloads)
        });
        let mut dir = dir.unwrap_or_else(|| self.downloads_dir.clone());
        if ask {
            let dialog = rfd::FileDialog::new()
                .set_parent(&self.window)
                .set_title("Save in this folder")
                .set_directory(&dir);
            match dialog.pick_folder() {
                Some(chosen) => dir = chosen,
                None => return false,
            }
        }
        let engine = self
            .engine
            .as_mut()
            .expect("the engine runs until shut_down");
        let id = engine.download(url, dir);
        self.shown_downloads.push(id);
        if show {
            Popup::open_id(&self.egui.egui_ctx, egui::Id::new(DOWNLOADS));
        }
        true
    }

    /// Opens a downloaded file with the program that Windows has for it.
    fn open_file(&mut self, path: &Path) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if !downloads::opens(&name) || !path.is_file() {
            return self.tell("The file is missing, or Aegis cannot open this type.");
        }
        if let Err(e) = Command::new("explorer.exe").arg(path).spawn() {
            self.tell(format!("Could not open the file: {e}"));
        }
    }

    /// Puts a picture of the user behind the start page, or takes it away.
    fn change_picture(&mut self, choose: bool) {
        let place = self.picture_file();
        if !choose {
            self.pages.picture = None;
            if let Err(e) = std::fs::remove_file(&place)
                && place.exists()
            {
                self.tell(format!("Could not remove the picture: {e}"));
            }
            return self.change_settings(|s| s.start_background = Background::Plain);
        }
        let dialog = rfd::FileDialog::new()
            .set_parent(&self.window)
            .add_filter("Pictures", &["jpg", "jpeg", "png", "webp"]);
        let Some(chosen) = dialog.pick_file() else {
            return;
        };
        match crate::picture::copy(&chosen, &place) {
            Ok(()) => {
                self.pages.picture = None;
                self.load_picture();
                self.change_settings(|s| s.start_background = Background::Picture);
            }
            Err(e) => self.tell(format!("Could not use this picture: {e}")),
        }
    }

    fn picture_file(&self) -> PathBuf {
        let dir = self.engine().with_profile(|p| p.dir.clone());
        dir.join(crate::picture::FILE)
    }

    /// Reads the picture of the start page, if there is one that is not read yet.
    pub(super) fn load_picture(&mut self) {
        if self.pages.picture.is_none()
            && let Ok(picture) = crate::picture::read(&self.picture_file())
        {
            let size = [picture.width() as usize, picture.height() as usize];
            let image = egui::ColorImage::from_rgb(size, picture.as_raw());
            let look = egui::TextureOptions::LINEAR;
            let ctx = &self.egui.egui_ctx;
            self.pages.picture = Some(ctx.load_texture("start page", image, look));
        }
    }

    fn show_file(&mut self, path: &Path) {
        if !path.exists() {
            return self.tell("The file is no longer there.");
        }
        let mut explorer = Command::new("explorer.exe");
        if path.is_dir() {
            explorer.arg(path);
        } else {
            // Explorer has its own rules for quotes. A path on Windows cannot contain one.
            explorer.raw_arg(format!("/select,\"{}\"", path.display()));
        }
        if let Err(e) = explorer.spawn() {
            self.tell(format!("Could not open the folder: {e}"));
        }
    }

    fn save_file(&mut self, name: &str, (kind, end): (&str, &str), text: &str) {
        let dialog = rfd::FileDialog::new()
            .set_parent(&self.window)
            .set_file_name(name)
            .add_filter(kind, &[end]);
        if let Some(path) = dialog.save_file() {
            self.tell(match std::fs::write(&path, text) {
                Ok(()) => format!("Saved {}.", path.display()),
                Err(e) => format!("Could not save the file: {e}"),
            });
        }
    }

    pub(super) fn save_picture(&mut self, picture: Result<image::RgbaImage, String>) {
        let picture = match picture {
            Ok(picture) => picture,
            Err(e) => return self.tell(format!("The page could not be drawn: {e}")),
        };
        let site = self.tab().and_then(Tab::url).and_then(|u| site_of(&u));
        let dialog = rfd::FileDialog::new()
            .set_parent(&self.window)
            .set_file_name(format!("{}.png", site.as_deref().unwrap_or("Page")))
            .add_filter("Picture", &["png"]);
        if let Some(path) = dialog.save_file() {
            let saved = picture.save_with_format(&path, image::ImageFormat::Png);
            match saved {
                Ok(()) => {
                    let text = format!("Saved {}.", path.display());
                    self.tell_with(text, Some(("Show in folder", Do::ShowFile(path))));
                }
                Err(e) => self.tell(format!("Could not save the picture: {e}")),
            }
        }
    }

    fn read_file(&mut self, (kind, end): (&str, &str)) -> Option<Vec<u8>> {
        let dialog = rfd::FileDialog::new()
            .set_parent(&self.window)
            .add_filter(kind, &[end]);
        let path = dialog.pick_file()?;
        let read = || {
            if std::fs::metadata(&path)?.len() > MAX_IMPORT {
                return Err(std::io::Error::other("it is too large"));
            }
            std::fs::read(&path)
        };
        read()
            .map_err(|e| self.tell(format!("Could not read the file: {e}")))
            .ok()
    }

    pub(super) fn set(&mut self, new: Settings) {
        let new = new.repaired();
        if let Err(e) = self.engine().set_settings(new.clone()) {
            return self.tell(e);
        }
        if !new.developer {
            self.dock = false;
        }
        self.apply_look();
    }

    pub(super) fn change_settings(&mut self, change: impl FnOnce(&mut Settings)) {
        let mut settings = self.engine().with_profile(|p| p.settings.clone());
        change(&mut settings);
        self.set(settings);
    }

    fn clear(&mut self, choice: &Clear) {
        let since = choice.hours.map_or(0, |h| now().saturating_sub(h * 3_600));
        self.engine().with_profile(|p| {
            if choice.history {
                p.history.remove_since(since);
            }
            if choice.downloads {
                p.downloads
                    .retain(|r| r.state == State::Running || r.time < since);
            }
            if choice.tabs {
                p.last_tabs = Default::default();
            }
        });
        if choice.tabs {
            self.closed.clear();
        }
        if choice.sites {
            self.engine().with_profile(|p| p.kept.zoom.clear());
            self.engine().clear_sites();
            self.pages.sites = None;
        }
        if choice.cache {
            self.engine().clear_cache();
        }
        self.engine().record("browsing-data-cleared", "");
        self.engine().save_history();
        self.engine().save_lists();
        self.tell(
            "Cleared what you chose. Open pages may still remember you until you reload them.",
        );
    }

    /// Closes the panel in which something was changed.
    fn edited(&mut self) {
        if matches!(self.panel, Some(Panel::Edit { .. })) {
            self.panel = None;
            self.next_question();
        }
    }

    fn edit_tile(&mut self, at: Option<usize>, new: Option<(String, String)>) {
        let Some((title, address)) = new else {
            return self.keep(|p| {
                if let Some(at) = at.filter(|at| *at < p.kept.tiles.len()) {
                    p.kept.tiles.remove(at);
                }
            });
        };
        let Some(url) = parse_address(&address, None).filter(is_site) else {
            return self.tell("This is not a web address.");
        };
        let mut title: String = title.trim().chars().take(100).collect();
        if title.is_empty() {
            title = site_of(&url).unwrap_or_default();
        }
        let tile = Bookmark {
            url: url.into(),
            title,
            time: now(),
            ..Bookmark::default()
        };
        self.keep(|p| {
            let tiles = &mut p.kept.tiles;
            match at {
                Some(at) if at < tiles.len() => tiles[at] = tile,
                _ if tiles.len() < MAX_TILES => tiles.push(tile),
                _ => {}
            }
        });
        self.edited();
    }

    fn edit_bookmark(&mut self, old: &str, new: Option<(String, String, String)>) {
        let done = self.engine().with_profile(|p| {
            let Some(at) = p.bookmarks.iter().position(|b| b.url == old) else {
                return true;
            };
            let Some((title, address, folder)) = new else {
                p.bookmarks.remove(at);
                return true;
            };
            let Some(url) = parse_address(&address, None).filter(is_site) else {
                return false;
            };
            let twin = |(i, b): (usize, &Bookmark)| i != at && b.url == url.as_str();
            if p.bookmarks.iter().enumerate().any(twin) {
                return false;
            }
            // `add` finds it by its new address and checks the title.
            p.bookmarks[at].url = url.to_string();
            p.bookmarks[at].folder = bookmarks::folder_name(&folder);
            bookmarks::add(&mut p.bookmarks, url.as_str(), &title, now())
        });
        if done {
            self.engine().save_lists();
            self.edited();
        } else {
            self.tell("This is not a web address, or it is already bookmarked.");
        }
    }

    /// The user answered the question on screen.
    fn answer(&mut self, accept: bool) {
        match self.panel.take() {
            // Closing the warning leaves the page. Before it opened, there is nothing to leave.
            Some(Panel::Guard { warning, .. }) if warning.open => {
                self.engine().navigate(&warning.webview, blank());
            }
            Some(Panel::Command { text, .. }) if accept => self.engine().copy(text),
            Some(Panel::Dialog { dialog, .. }) if accept => dialog.confirm(),
            Some(Panel::Dialog { dialog, .. }) => dialog.dismiss(),
            Some(Panel::Permission { request, .. }) if accept => request.allow(),
            Some(Panel::Permission { request, .. }) => request.deny(),
            Some(Panel::Near { site, view, .. }) if accept => {
                self.change_settings(|s| s.near_allowed.push(site));
                view.reload();
            }
            Some(Panel::Camera { site, view, .. }) => {
                self.engine().answer_camera(&view, &site, accept);
            }
            Some(Panel::Select { select }) => select.submit(),
            Some(Panel::Color {
                mut picker, color, ..
            }) => {
                if accept {
                    let [red, green, blue] = color;
                    picker.select(Some(servo::RgbColor { red, green, blue }));
                }
                picker.submit();
            }
            // Not answering refuses the sign-in.
            Some(Panel::SignIn {
                request,
                user,
                password,
                ..
            }) if accept => request.authenticate(user, password),
            Some(Panel::Confirm { does: Some(d), .. }) if accept => self.act(*d),
            Some(Panel::Confirm { .. }) => self.again = Again::No,
            _ => {}
        }
        self.page_has_keys = self.tab().is_some_and(|t| t.page().is_none());
        self.next_question();
    }

    fn change_trust(&mut self, site: &str, change: Change) {
        if let Err(e) = self.engine().change_trust(site, change) {
            self.tell(format!("Could not save the Trust Ledger: {e}"));
        }
    }

    fn trust_panel(&self) -> Panel {
        let view = self.tab().map(|t| &t.view);
        Panel::Trust {
            site: view
                .and_then(WebView::url)
                .and_then(|u| site_of(&u))
                .unwrap_or_default(),
            signs: view.map_or(Vec::new(), |v| self.engine().signs(v)),
            sites: self.engine().with_profile(|p| {
                let sites = p.ledger.sites.iter();
                sites
                    .map(|(name, site)| (name.clone(), site.clone()))
                    .collect()
            }),
        }
    }

    fn audit_panel(&self) -> Panel {
        self.engine().with_profile(|p| Panel::Audit {
            check: p.audit.verify(),
            newest: p.audit.entries().iter().rev().take(200).cloned().collect(),
            total: p.audit.entries().len(),
        })
    }

    /// Puts one of Aegis's own panels on screen, but never in the place of a page's question.
    fn show_panel(&mut self, panel: Panel) {
        match &self.panel {
            Some(there) if there.is_question() => self.waiting.push_back(panel),
            _ => self.panel = Some(panel),
        }
        self.page_has_keys = false;
    }

    /// Changes the zoom of the page in front.
    fn zoom(&self, change: impl FnOnce(f32) -> f32) {
        if let Some(tab) = self.tab() {
            let zoom = change(tab.view.page_zoom());
            tab.view.set_page_zoom(zoom.clamp(0.3, 5.0));
            self.engine().keep_zoom(&tab.view);
        }
    }

    pub(super) fn leave_full_screen(&mut self) {
        if let Some(Full::Page(view)) = self.full.take() {
            view.exit_fullscreen();
        }
        self.window.set_fullscreen(None);
        if mem::take(&mut self.was_maximized) {
            self.window.set_maximized(true);
        }
    }

    pub(super) fn enter_full_screen(&mut self, full: Full) {
        if self.full.is_none() {
            // The window library leaves room for the taskbar if the window is maximized.
            self.was_maximized = self.window.is_maximized();
            self.window.set_maximized(false);
            self.window
                .set_fullscreen(Some(Fullscreen::Borderless(None)));
            // One row below the edge. With a window as large as the screen, some drivers keep the
            // screen for themselves: pictures of it, the volume and other windows are black.
            let size = self.window.inner_size();
            let _ = self
                .window
                .request_inner_size(PhysicalSize::new(size.width, size.height + 1));
        }
        self.full = Some(full);
        self.full_at = Instant::now();
    }

    pub(super) fn close_find(&mut self) {
        if let (Some(_), Some(tab)) = (self.find.take(), self.tab()) {
            // Without words, the selection in the page goes away.
            self.engine().find(&tab.view, "", None);
        }
        self.page_has_keys = true;
    }

    /// The tabs to open again, without those of Aegis itself.
    pub(super) fn open_tabs(&self) -> (Vec<LastTab>, usize) {
        let mut active = 0;
        let mut tabs = Vec::new();
        for (index, tab) in self.tabs.iter().enumerate() {
            if index == self.active {
                active = tabs.len();
            }
            if let Some(url) = tab.address() {
                let title = tab.title().unwrap_or_default();
                let pinned = tab.pinned;
                tabs.push(LastTab { url, title, pinned });
            }
        }
        (tabs, active)
    }

    /// Writes history and open tabs, as far as the user wants them kept.
    pub(super) fn save_session(&mut self) {
        self.saved_at = Instant::now();
        if !self.engine().cell().keeps_data() {
            return;
        }
        let (mut tabs, active) = self.open_tabs();
        let restart = self.again != Again::No;
        let changed = self.engine().with_profile(|p| {
            let keep = restart || p.settings.startup == Startup::LastTabs;
            tabs.retain(|t| keep || t.pinned);
            let last = &mut p.last_tabs;
            let changed = last.tabs != tabs || last.active != active || last.restarting != restart;
            (last.tabs, last.active, last.restarting) = (tabs, active, restart);
            changed
        });
        self.engine().save_history_soon();
        if changed {
            self.engine().save_lists();
        }
    }

    pub(super) fn run_command(&mut self, action: Action) {
        // The list of commands makes room for what was chosen in it.
        if matches!(self.panel, Some(Panel::Palette { .. })) {
            self.panel = None;
            if action == Action::Commands {
                self.page_has_keys = true;
                return self.next_question();
            }
        }
        self.menu = None;
        let count = self.tabs.len();
        let own = self.tab().and_then(Tab::page);
        let url = self
            .tab()
            .and_then(Tab::url)
            .filter(|u| is_site(u) && own.is_none());
        match (action, url) {
            (Action::NewTab, _) => self.new_tab(),
            (Action::Home, _) => self.go_home(),
            (Action::TabList, _) => {
                self.leave_full_screen();
                self.page_has_keys = false;
                self.pages.focus_tabs = true;
                Popup::open_id(&self.egui.egui_ctx, egui::Id::new(TAB_LIST));
            }
            (Action::Sidebar, _) if !self.tabs_above() => {
                let wide = self
                    .engine()
                    .with_profile(|p| !p.settings.small_column || !p.settings.sidebar.is_empty());
                self.act(Do::Fold(wide));
            }
            (Action::Sidebar, _) => {
                let open = self.engine().with_profile(|p| p.settings.sidebar.clone());
                let usual = if self.engine().cell().keeps_data() {
                    "bookmarks"
                } else {
                    "downloads"
                };
                let next = match self.pages.side.last.as_str() {
                    _ if !open.is_empty() => "",
                    "" => usual,
                    last => last,
                };
                self.act(Do::Side(next.into()));
            }
            (Action::CloseTab, _) => self.close(self.active),
            (Action::ReopenTab, _) => {
                if let Some(last) = self.closed.pop() {
                    self.act(Do::Open(last.url, false));
                }
            }
            (Action::DuplicateTab, _) => self.act(Do::Duplicate(self.active)),
            // An empty tab would not be there after a restart.
            (Action::PinTab, url) if url.is_some() || self.tab().is_some_and(|t| t.pinned) => {
                self.act(Do::Pin(self.active));
            }
            (Action::NextTab, _) if count > 0 => self.show_tab((self.active + 1) % count),
            (Action::PreviousTab, _) if count > 0 => {
                self.show_tab((self.active + count - 1) % count);
            }
            (Action::NextTab | Action::PreviousTab, _) => {}
            (Action::Address, _) => {
                self.leave_full_screen();
                self.focus_address = true;
            }
            (Action::Back, _) => {
                if self.tab().is_some_and(|t| t.view.can_go_back()) {
                    self.drop_own_warning();
                    self.leave_own_page();
                    self.tabs[self.active].view.go_back(1);
                }
            }
            (Action::Forward, _) => {
                if self.tab().is_some_and(|t| t.view.can_go_forward()) {
                    self.drop_own_warning();
                    self.leave_own_page();
                    self.tabs[self.active].view.go_forward(1);
                }
            }
            (Action::Reload, _) => {
                self.drop_own_warning();
                if let Some(tab) = self.tab().filter(|_| own.is_none()) {
                    tab.view.reload();
                }
            }
            (Action::Stop, _) => {
                if let Some(tab) = self.tab().filter(|_| own.is_none()) {
                    self.engine().stop(&tab.view);
                }
            }
            (Action::Find, _) => match own {
                Some(_) => self.pages.focus_search = true,
                None => {
                    let find = self.find.get_or_insert_with(Find::default);
                    find.focus = true;
                    self.page_has_keys = false;
                }
            },
            (Action::ZoomIn, _) => self.zoom(|z| z * 1.1),
            (Action::ZoomOut, _) => self.zoom(|z| z / 1.1),
            (Action::ZoomReset, _) => {
                let usual = self.engine().with_profile(|p| p.settings.page_zoom);
                self.zoom(|_| usual as f32 / 100.0);
                if let Some(tab) = self.tab() {
                    crate::engine::not_magnified(&tab.view);
                }
            }
            (Action::FullScreen, _) => match self.full {
                Some(_) => self.leave_full_screen(),
                None => self.enter_full_screen(Full::User),
            },
            (Action::Bookmarks, _) => self.open_page(Page::Bookmarks),
            (Action::History, _) => self.open_page(Page::History),
            (Action::Downloads, _) => self.open_page(Page::Downloads),
            (Action::Settings, _) => self.open_page(Page::Settings),
            (Action::ClearData, _) => self.show_panel(Panel::Clear(Clear::default())),
            (Action::Developer, _) => {
                self.dock = !self.dock;
                self.pages.dock.asked = None;
            }
            (Action::Commands, _) => self.show_panel(Panel::Palette {
                query: String::new(),
            }),
            (Action::Quit, _) => self.quit(),
            (Action::Posture, _) => self.show_panel(Panel::Posture),
            (Action::About, _) => self.show_panel(Panel::About),
            (Action::OpenCell, _) => {
                let named = cell::named(&self.engine().base());
                let name = String::new();
                self.show_panel(Panel::Cells { named, name });
            }
            (Action::Trust, _) => {
                let panel = self.trust_panel();
                self.show_panel(panel);
            }
            (Action::AuditLog, _) => {
                let panel = self.audit_panel();
                self.show_panel(panel);
            }
            (Action::BlockLists, _) => self.engine().renew_lists(true),
            (Action::Updates, _) => {
                self.engine().check_updates();
                self.show_panel(Panel::Updates {
                    result: None,
                    loading: false,
                });
            }
            (Action::SweepSites, _) => {
                let sites = self.engine().sweep_preview();
                self.show_panel(Panel::Sweep { sites });
            }
            (Action::PinTab, _) | (_, None) => self.tell("Open a web page first."),
            (Action::Picture, Some(_)) => {
                if let Some(tab) = self.tab() {
                    self.engine().picture(&tab.view);
                }
            }
            (Action::SiteInfo, Some(url)) => self.show_panel(Panel::Site { url }),
            (Action::Bookmark, Some(url)) => {
                let title = self.tab().and_then(Tab::title).unwrap_or_default();
                if self.engine().toggle_bookmark(&url, &title) {
                    let mark = self.engine().with_profile(|p| {
                        let here = |b: &&Bookmark| b.url == url.as_str();
                        p.bookmarks.iter().find(here).cloned()
                    });
                    let change = mark.map(|mark| ("Change...", super::pages::edit_bookmark(&mark)));
                    self.tell_with("Added to your bookmarks.", change);
                } else {
                    self.tell("Removed from your bookmarks.");
                }
            }
            (Action::ReadLater, Some(url)) => {
                let title = self.tab().and_then(Tab::title).unwrap_or_default();
                if self.engine().toggle_reading(&url, &title) {
                    let show = Some(("Show", Do::Side("reading".into())));
                    self.tell_with("Added to your reading list.", show);
                } else {
                    self.tell("Removed from your reading list.");
                }
            }
            (Action::CopyAddress, Some(url)) => {
                self.engine().copy(url.into());
                let ctx = &self.egui.egui_ctx;
                self.pages.copied = Some(ctx.input(|i| i.time));
                // The button that says so has no room in a small window.
                if ctx.content_rect().width() < 860.0 {
                    self.tell("Copied the address.");
                }
            }
            (Action::Elements, Some(_)) => self.act(Do::Elements(None)),
            (Action::Source, Some(_)) => {
                self.dock = true;
                self.pages.dock.part = Part::Source;
                self.pages.dock.asked = None;
            }
            (Action::CleanUrl, Some(url)) => {
                let keep = self
                    .engine()
                    .with_profile(|p| p.settings.link_cleaner_keep.clone());
                match crate::links::clean(&url, &keep) {
                    Some((cleaned, removed)) => {
                        self.tell(format!("Removed: {}", removed.join(", ")));
                        if let Some(tab) = self.tab() {
                            self.engine().navigate(&tab.view, cleaned);
                        }
                    }
                    None => self.tell("This address has no known tracking parameters."),
                }
            }
            (Action::SiteXray, Some(url)) => {
                self.engine().xray(url.clone());
                self.show_panel(Panel::Xray { url, result: None });
            }
            (Action::DownloadAddress, Some(url)) => {
                let signs = self.engine().check(&url);
                self.show_panel(Panel::Offer { url, signs });
            }
            (Action::HandOver, Some(url)) => {
                let targets = self.engine().cell().targets(&self.engine().base());
                self.show_panel(Panel::HandOff { url, targets });
            }
        }
        self.next_question();
    }

    /// Starts the installer, unless the user closed the question in the meantime.
    pub(super) fn start_update(&mut self, installer: Result<PathBuf, String>) {
        let Some(Panel::Updates {
            result: Some(Ok(Some(update))),
            loading: true,
        }) = &self.panel
        else {
            return;
        };
        let version = update.version.clone();
        let started = installer.and_then(|path| {
            if !self.engine().record("update-started", &version) {
                return Err("The audit log could not be written.".into());
            }
            Command::new(path)
                // The panel said that all windows close.
                .args(["update", "close"])
                .spawn()
                .map_err(|e| format!("The installer did not start: {e}"))
        });
        match started {
            Ok(_) => {
                self.panel = None;
                self.tell("Aegis closes to update, then opens again.");
                self.next_question();
            }
            Err(e) => {
                self.panel = Some(Panel::Updates {
                    result: Some(Err(e)),
                    loading: false,
                });
            }
        }
    }
}

/// Opens a window for `cell`.
pub(super) fn start(cell: &Cell) -> Result<(), String> {
    std::env::current_exe()
        .and_then(|program| handoff::start(&program, cell))
        .map_err(|e| format!("Could not open {}: {e}", cell.label()))
}

/// Settings, bookmarks and other kept pages in one file that people can read.
fn backup(settings: &Settings, bookmarks: &[Bookmark], kept: &Kept) -> String {
    let mut all = serde_json::to_value(settings).expect("settings always serialize");
    all["bookmarks"] = serde_json::to_value(bookmarks).expect("bookmarks always serialize");
    all["kept"] = serde_json::to_value(kept).expect("kept pages always serialize");
    serde_json::to_string_pretty(&all).expect("JSON always serializes")
}

fn read_backup(text: &[u8]) -> Result<(Settings, Vec<Bookmark>, Kept), String> {
    #[derive(serde::Deserialize)]
    struct Rest {
        #[serde(default)]
        bookmarks: Vec<Bookmark>,
        /// Files before 0.9.0 lack it.
        #[serde(default)]
        kept: Kept,
    }
    let settings = Settings::import(text)?;
    let rest: Rest = serde_json::from_slice(text)
        .map_err(|e| format!("The bookmarks could not be read: {e}"))?;
    Ok((settings, rest.bookmarks, rest.kept))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_holds_settings_and_bookmarks() {
        let settings = Settings {
            text_size: 125,
            ..Settings::default()
        };
        let mut marks = Vec::new();
        bookmarks::add(&mut marks, "https://a.example/", "A", 7);
        let kept = Kept {
            folders: vec!["Work".into()],
            tiles: marks.clone(),
            ..Kept::default()
        };
        let text = backup(&settings, &marks, &kept);
        assert_eq!(read_backup(text.as_bytes()), Ok((settings, marks, kept)));
        assert!(read_backup(b"{\"bookmarks\": []}").is_err());
    }
}
