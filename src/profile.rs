//! A Cell's own folder: settings, visit times, history, bookmarks and the engine's site data.
//! Everything here stays on this computer.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::audit::AuditLog;
use crate::bookmarks::Bookmark;
use crate::downloads::{Record, State};
use crate::history::History;
use crate::ledger::Ledger;
use crate::settings::Settings;
use crate::store::{Form, load, save};

/// Held open while a window uses the folder.
pub const LOCK: &str = "in-use.lock";

/// Registrable domain to the time of the last visit, in seconds since 1970.
pub type Visits = BTreeMap<String, u64>;

/// A tab to open again: its address and title.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LastTab {
    pub url: String,
    pub title: String,
    /// Opens again after every start, whatever the settings say.
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LastTabs {
    pub tabs: Vec<LastTab>,
    pub active: usize,
    /// The window restarts itself, so the tabs open again whatever the settings say.
    pub restarting: bool,
}

/// Pages that the user put aside, other than bookmarks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// The reading list, the oldest first.
    pub reading: Vec<Bookmark>,
    /// The user's own places on the start page.
    pub tiles: Vec<Bookmark>,
    /// Folders for bookmarks, which may still be empty.
    pub folders: Vec<String>,
    /// Sites with a zoom of their own, in percent.
    pub zoom: BTreeMap<String, u32>,
}

pub struct Profile {
    pub dir: PathBuf,
    pub settings: Settings,
    pub visits: Visits,
    pub ledger: Ledger,
    pub history: History,
    pub bookmarks: Vec<Bookmark>,
    pub kept: Kept,
    pub downloads: Vec<Record>,
    pub last_tabs: LastTabs,
    /// Set where nothing about a visit is kept. The ledger then stays in memory.
    pub forgets: bool,
    pub audit: AuditLog,
    /// Files that could not be read. They were set aside, not overwritten.
    pub problems: Vec<String>,
    _lock: File,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Profile {
    /// Opens the folder, creating it if needed. Only one window may use it at a
    /// time, because two engines would overwrite each other's cookies.
    pub fn open(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(dir.join(LOCK))
            .map_err(|e| match e.raw_os_error() {
                Some(32) => io::Error::new(
                    ErrorKind::ResourceBusy,
                    "it is already open in another Aegis window",
                ),
                _ => e,
            })?;
        // A window that cannot keep its audit log does not open.
        let (audit, problem) = AuditLog::open(dir).map_err(|e| {
            io::Error::new(e.kind(), format!("the audit log cannot be opened: {e}"))
        })?;
        let mut problems = Vec::from_iter(problem);
        let settings: Settings = load(dir, "settings.json", Form::Plain, &mut problems)?;
        let mut downloads: Vec<Record> = load(dir, "downloads.bin", Form::Locked, &mut problems)?;
        for record in &mut downloads {
            if record.state == State::Running {
                record.state = State::Failed("Aegis closed before it was complete".into());
            }
        }
        let mut history: History = load(dir, "history.bin", Form::Locked, &mut problems)?;
        history.expire(settings.history_days, now());
        Ok(Self {
            settings: settings.repaired(),
            visits: load(dir, "visits.json", Form::Plain, &mut problems)?,
            ledger: load(dir, "ledger.json", Form::Plain, &mut problems)?,
            history,
            bookmarks: load(dir, "bookmarks.bin", Form::Locked, &mut problems)?,
            kept: load(dir, "kept.bin", Form::Locked, &mut problems)?,
            downloads,
            last_tabs: load(dir, "tabs.bin", Form::Locked, &mut problems)?,
            forgets: false,
            dir: dir.to_owned(),
            audit,
            problems,
            _lock: lock,
        })
    }

    pub fn save(&self) -> io::Result<()> {
        save(&self.dir, "settings.json", Form::Plain, &self.settings)?;
        save(&self.dir, "visits.json", Form::Plain, &self.visits)?;
        if self.forgets {
            return Ok(());
        }
        save(&self.dir, "ledger.json", Form::Plain, &self.ledger)
    }

    /// Writes the history, if it changed.
    pub fn save_history(&mut self) -> io::Result<()> {
        if self.history.unsaved && !self.forgets {
            save(&self.dir, "history.bin", Form::Locked, &self.history)?;
            self.history.unsaved = false;
        }
        Ok(())
    }

    /// Writes the bookmarks and other kept pages, the list of downloads and the open tabs.
    pub fn save_lists(&self) -> io::Result<()> {
        if self.forgets {
            return Ok(());
        }
        save(&self.dir, "bookmarks.bin", Form::Locked, &self.bookmarks)?;
        save(&self.dir, "kept.bin", Form::Locked, &self.kept)?;
        save(&self.dir, "downloads.bin", Form::Locked, &self.downloads)?;
        save(&self.dir, "tabs.bin", Form::Locked, &self.last_tabs)
    }
}

/// Session Sweeper: which `stored` sites were last visited too long ago.
/// A site with no recorded visit is left alone; the caller starts its clock.
pub fn stale_sites(
    stored: &[String],
    visits: &Visits,
    settings: &Settings,
    now: u64,
) -> Vec<String> {
    let limit = u64::from(settings.sweep_after_days) * 86_400;
    stored
        .iter()
        .filter(|site| {
            !settings
                .sweep_keep
                .iter()
                .any(|k| k.trim().eq_ignore_ascii_case(site))
        })
        .filter(|site| {
            visits
                .get(*site)
                .is_some_and(|last| now.saturating_sub(*last) > limit)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::Change;

    #[test]
    fn sweeps_only_old_known_sites_that_are_not_kept() {
        let day = 86_400;
        let now = 100 * day;
        let visits = Visits::from([
            ("old.example".into(), now - 15 * day),
            ("edge.example".into(), now - 14 * day),
            ("kept.example".into(), 0),
            ("future.example".into(), now + day),
        ]);
        let settings = Settings {
            sweep_keep: vec!["Kept.example ".into()],
            ..Settings::default()
        };
        let stored: Vec<String> = [
            "old.example",
            "edge.example",
            "kept.example",
            "future.example",
            "unknown.example",
        ]
        .map(String::from)
        .into();
        assert_eq!(
            stale_sites(&stored, &visits, &settings, now),
            ["old.example"]
        );
    }

    #[test]
    fn profile_round_trips_locks_and_sets_aside_damaged_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut profile = Profile::open(dir.path()).unwrap();
        assert!(Profile::open(dir.path()).is_err_and(|e| e.kind() == ErrorKind::ResourceBusy));
        profile.settings.link_cleaner = false;
        profile.visits.insert("a.example".into(), 5);
        profile.ledger.change("a.example", Change::Quiet);
        profile
            .history
            .add(&"https://a.example/".parse().unwrap(), now());
        crate::bookmarks::add(&mut profile.bookmarks, "https://b.example/", "B", 5);
        let everything = |profile: &mut Profile| {
            profile.save().unwrap();
            profile.save_history().unwrap();
            profile.save_lists().unwrap();
        };
        profile.forgets = true;
        everything(&mut profile);
        for name in [
            "ledger.json",
            "history.bin",
            "bookmarks.bin",
            "kept.bin",
            "downloads.bin",
            "tabs.bin",
        ] {
            assert!(!dir.path().join(name).exists(), "{name}");
        }
        profile.forgets = false;
        everything(&mut profile);
        drop(profile);

        let profile = Profile::open(dir.path()).unwrap();
        assert!(!profile.settings.link_cleaner);
        assert_eq!(profile.visits["a.example"], 5);
        assert!(profile.ledger.is_quiet("a.example"));
        assert_eq!((profile.history.len(), profile.bookmarks.len()), (1, 1));
        drop(profile);

        fs::write(dir.path().join("settings.json"), "{broken").unwrap();
        let profile = Profile::open(dir.path()).unwrap();
        assert_eq!(profile.settings, Settings::default());
        assert_eq!(profile.problems.len(), 1);
        assert!(dir.path().join("settings.json.unreadable").exists());
    }

    #[test]
    fn a_profile_without_a_working_audit_log_does_not_open() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("audit.key")).unwrap();
        let error = Profile::open(dir.path()).err().expect("opened anyway");
        assert!(error.to_string().contains("audit log"), "{error}");
    }
}
