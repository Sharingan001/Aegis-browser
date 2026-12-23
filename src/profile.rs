//! A Cell's own folder: settings, visit times and the engine's site data.
//! Everything here stays on this computer.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::audit::AuditLog;
use crate::ledger::Ledger;
use crate::links::KeepMap;
use crate::relay::DEFAULT_RESOLVER;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub link_cleaner: bool,
    pub link_cleaner_keep: KeepMap,
    pub sweep_after_days: u32,
    pub sweep_keep: Vec<String>,
    /// The encrypted DNS server. Its address must be a number.
    pub dns_resolver: String,
    /// Which of the window's colors marks this Cell.
    pub cell_color: usize,
    /// Off until the user turns it on, because it contacts a server.
    pub check_updates: bool,
}

/// Held open while a window uses the folder.
pub const LOCK: &str = "in-use.lock";

impl Default for Settings {
    fn default() -> Self {
        Self {
            link_cleaner: true,
            link_cleaner_keep: KeepMap::new(),
            sweep_after_days: 14,
            sweep_keep: Vec::new(),
            dns_resolver: DEFAULT_RESOLVER.into(),
            cell_color: 0,
            check_updates: false,
        }
    }
}

/// Registrable domain to the time of the last visit, in seconds since 1970.
pub type Visits = BTreeMap<String, u64>;

pub struct Profile {
    pub dir: PathBuf,
    pub settings: Settings,
    pub visits: Visits,
    pub ledger: Ledger,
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
        Ok(Self {
            settings: load(dir, "settings.json", &mut problems)?,
            visits: load(dir, "visits.json", &mut problems)?,
            ledger: load(dir, "ledger.json", &mut problems)?,
            forgets: false,
            dir: dir.to_owned(),
            audit,
            problems,
            _lock: lock,
        })
    }

    pub fn save(&self) -> io::Result<()> {
        store(&self.dir, "settings.json", &self.settings)?;
        store(&self.dir, "visits.json", &self.visits)?;
        if self.forgets {
            return Ok(());
        }
        store(&self.dir, "ledger.json", &self.ledger)
    }
}

fn load<T: Default + DeserializeOwned>(
    dir: &Path,
    name: &str,
    problems: &mut Vec<String>,
) -> io::Result<T> {
    let path = dir.join(name);
    let text = match fs::read(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(e),
    };
    serde_json::from_slice(&text).or_else(|e| {
        fs::rename(&path, dir.join(format!("{name}.unreadable")))?;
        problems.push(format!(
            "{name} could not be read ({e}). Defaults are in use."
        ));
        Ok(T::default())
    })
}

/// Writes beside the target and renames, so a crash cannot leave half a file.
fn store(dir: &Path, name: &str, value: &impl Serialize) -> io::Result<()> {
    let temporary = dir.join(format!("{name}.new"));
    fs::write(&temporary, serde_json::to_vec_pretty(value)?)?;
    fs::rename(temporary, dir.join(name))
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
        profile.forgets = true;
        profile.save().unwrap();
        assert!(!dir.path().join("ledger.json").exists());
        profile.forgets = false;
        profile.save().unwrap();
        drop(profile);

        let profile = Profile::open(dir.path()).unwrap();
        assert!(!profile.settings.link_cleaner);
        assert_eq!(profile.visits["a.example"], 5);
        assert!(profile.ledger.is_quiet("a.example"));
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
