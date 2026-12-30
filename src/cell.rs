//! Cells: compartments that share nothing. Each one is a process of its own with
//! a folder of its own, so its cookies, storage, settings and audit log are too.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use aws_lc_rs::rand;

use crate::preset::Preset;
use crate::profile::{LOCK, Profile};
use crate::settings::Settings;

const MAX_NAME: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The preset's own window.
    Main,
    Named(String),
    /// Forgets everything when it closes. The text is a random number.
    Disposable(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub preset: &'static Preset,
    pub kind: Kind,
}

impl Cell {
    pub fn main(preset: &'static Preset) -> Self {
        let kind = Kind::Main;
        Self { preset, kind }
    }

    /// Reads `standard`, `standard+Work` or `standard~`, which is a new disposable
    /// Cell. The result is also a folder name, so little is allowed in it.
    pub fn parse(id: &str) -> Result<Self, String> {
        let (preset, kind) = if let Some((preset, name)) = id.split_once('+') {
            (preset, Kind::Named(checked_name(name)?))
        } else if let Some((preset, number)) = id.split_once('~') {
            let number = match number {
                "" => random_number()?,
                n if n.len() == 16 && n.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) => {
                    n.into()
                }
                _ => return Err("a disposable Cell cannot have a name".into()),
            };
            (preset, Kind::Disposable(number))
        } else {
            (id, Kind::Main)
        };
        let preset = Preset::startable(preset)?;
        if preset.uses_tor() && kind != Kind::Main {
            return Err(format!(
                "{} has no Cells. It already forgets everything when it closes.",
                preset.label
            ));
        }
        Ok(Self { preset, kind })
    }

    /// What [`Cell::parse`] reads. Also the name of the folder.
    pub fn id(&self) -> String {
        match &self.kind {
            Kind::Main => self.preset.name.into(),
            Kind::Named(name) => format!("{}+{name}", self.preset.name),
            Kind::Disposable(number) => format!("{}~{number}", self.preset.name),
        }
    }

    /// The name to show, unless this is the preset's own window.
    pub fn name(&self) -> Option<&str> {
        match &self.kind {
            Kind::Main => None,
            Kind::Named(name) => Some(name),
            Kind::Disposable(_) => Some("Disposable"),
        }
    }

    pub fn label(&self) -> String {
        match self.name() {
            None => self.preset.label.into(),
            Some(name) => format!("{name} ({})", self.preset.label),
        }
    }

    /// Whether anything about a visit may be written to disk.
    pub fn keeps_data(&self) -> bool {
        !self.preset.uses_tor() && !matches!(self.kind, Kind::Disposable(_))
    }

    /// Opens this Cell's folder in `base`. A new Cell starts with the settings of
    /// its preset, but without the lists that name sites.
    pub fn open(&self, base: &Path) -> io::Result<Profile> {
        let dir = base.join(self.id());
        let mut profile = Profile::open(&dir)?;
        if self.kind != Kind::Main && !dir.join("settings.json").exists() {
            let own: Settings = match fs::read(base.join(self.preset.name).join("settings.json")) {
                Ok(text) => serde_json::from_slice(&text)?,
                Err(e) if e.kind() == ErrorKind::NotFound => Settings::default(),
                Err(e) => return Err(e),
            };
            profile.settings = Settings {
                link_cleaner_keep: Default::default(),
                sweep_keep: Vec::new(),
                cross_site_cookies: Vec::new(),
                ads_allowed: Vec::new(),
                near_allowed: Vec::new(),
                cell_color: named(base).len().saturating_sub(1),
                // The user agreed to these for the other window only.
                check_updates: false,
                renew_lists: false,
                developer: false,
                home: String::new(),
                downloads_dir: None,
                ..own
            }
            .repaired();
            profile.save()?;
        }
        Ok(profile)
    }

    /// Where a page of this Cell may be handed: to other Cells of its preset, and
    /// to stricter presets and their Cells.
    pub fn targets(&self, base: &Path) -> Vec<Cell> {
        let named = named(base);
        [self.preset]
            .into_iter()
            .chain(self.preset.stricter())
            .filter(|preset| preset.takes_pages())
            .flat_map(|preset| {
                let disposable = Cell::parse(&format!("{}~", preset.name));
                [Cell::main(preset)]
                    .into_iter()
                    .chain(named.iter().filter(move |c| c.preset == preset).cloned())
                    .chain(disposable)
            })
            .filter(|cell| cell != self)
            .collect()
    }
}

fn checked_name(name: &str) -> Result<String, String> {
    let known = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_');
    if name.is_empty() || name.chars().count() > MAX_NAME || !name.chars().all(known) {
        return Err(format!(
            "A Cell's name has 1 to {MAX_NAME} letters, digits, spaces, '-' or '_'."
        ));
    }
    if name.trim() != name {
        return Err("A Cell's name cannot start or end with a space.".into());
    }
    if name.eq_ignore_ascii_case("disposable") {
        return Err("'Disposable' is the name of Cells that keep nothing.".into());
    }
    Ok(name.into())
}

pub(crate) fn random_number() -> Result<String, String> {
    let mut bytes = [0; 8];
    rand::fill(&mut bytes).map_err(|_| "no random numbers")?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn all(base: &Path) -> impl Iterator<Item = Cell> {
    fs::read_dir(base)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Cell::parse(entry.file_name().to_str()?).ok())
}

/// The Cells the user made, in order of their names.
pub fn named(base: &Path) -> Vec<Cell> {
    let mut cells: Vec<_> = all(base)
        .filter(|cell| matches!(cell.kind, Kind::Named(_)))
        .collect();
    cells.sort_by_key(|cell| cell.id().to_lowercase());
    cells
}

/// Windows does not tell `Work` from `work`, so an existing Cell keeps its spelling.
pub fn as_spelled(cell: Cell, base: &Path) -> Cell {
    let id = cell.id().to_lowercase();
    let known = named(base)
        .into_iter()
        .find(|known| known.id().to_lowercase() == id);
    known.unwrap_or(cell)
}

/// Deletes what disposable Cells left behind when they were ended by force.
pub fn remove_leftovers(base: &Path) {
    for cell in all(base).filter(|cell| matches!(cell.kind, Kind::Disposable(_))) {
        // Tried again at the next start.
        let _ = remove_closed(base, &cell);
    }
}

/// Deletes a Cell with everything in it, unless a window uses it.
pub fn remove_closed(base: &Path, cell: &Cell) -> io::Result<()> {
    if cell.kind == Kind::Main {
        return Err(io::Error::other("a preset's own window cannot be deleted"));
    }
    let dir = base.join(cell.id());
    // Without its lock file a Cell may be starting. While one runs, its lock
    // file cannot be opened.
    let lock = OpenOptions::new()
        .write(true)
        .share_mode(0)
        .open(dir.join(LOCK))
        .map_err(|_| io::Error::other("it is open in a window, so close that first"))?;
    drop(lock);
    remove(&dir)
}

/// Deletes a folder. The engine's threads may take a moment to let go of it.
pub fn remove(dir: &Path) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match fs::remove_dir_all(dir) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(_) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_hostile_names_are_refused() {
        for id in [
            "standard",
            "standard+Work",
            "guarded+CON",
            "banking+My bank",
        ] {
            assert_eq!(Cell::parse(id).unwrap().id(), id);
        }
        let disposable = Cell::parse("standard~").unwrap();
        assert_eq!(Cell::parse(&disposable.id()).unwrap(), disposable);
        assert_ne!(Cell::parse("standard~").unwrap(), disposable);
        assert!(!disposable.keeps_data());
        for id in [
            "",
            "+Work",
            "nope+Work",
            "strict+Work",
            "research_tor+Work",
            "research_tor~",
            "standard+",
            "standard+ Work",
            "standard+Work ",
            "standard+..",
            "standard+a.b",
            "standard+a/b",
            r"standard+a\b",
            r"standard+..\..\x",
            "standard+a:b",
            "standard+a+b",
            "standard+a~b",
            "standard+a\"b",
            "standard+a\nb",
            "standard+a\u{202e}b",
            "standard+DISPOSABLE",
            "standard+1234567890123456789012345",
            "standard~name",
            "standard~..",
            "standard~00000000000000AA",
        ] {
            assert!(Cell::parse(id).is_err(), "{id:?}");
        }
    }

    #[test]
    fn a_new_cell_takes_over_settings_but_no_site_names() {
        let base = tempfile::tempdir().unwrap();
        let open = |id: &str| Cell::parse(id).unwrap().open(base.path());
        let mut main = open("standard").unwrap();
        main.settings.dns_resolver = "https://9.9.9.10/dns-query".into();
        main.settings.sweep_keep = vec!["kept.example".into()];
        main.settings.cross_site_cookies = vec!["kept.example".into()];
        main.settings.ads_allowed = vec!["kept.example".into()];
        main.settings.near_allowed = vec!["kept.example".into()];
        main.settings.check_updates = true;
        main.settings
            .link_cleaner_keep
            .insert("site.example".into(), vec!["id".into()]);
        main.visits.insert("visited.example".into(), 1);
        main.save().unwrap();

        let mut work = open("standard+Work").unwrap();
        assert_eq!(work.settings.dns_resolver, "https://9.9.9.10/dns-query");
        assert!(work.settings.sweep_keep.is_empty());
        assert!(work.settings.cross_site_cookies.is_empty());
        assert!(work.settings.ads_allowed.is_empty());
        assert!(work.settings.near_allowed.is_empty());
        assert!(!work.settings.check_updates);
        assert!(work.settings.link_cleaner_keep.is_empty());
        assert!(work.visits.is_empty());
        assert_ne!(
            open("standard+Shop").unwrap().settings.cell_color,
            work.settings.cell_color
        );
        // Only the first time.
        work.settings.dns_resolver = "https://1.1.1.1/dns-query".into();
        work.save().unwrap();
        drop(work);
        let again = as_spelled(Cell::parse("standard+WORK").unwrap(), base.path());
        assert_eq!(again.id(), "standard+Work");
        let again = again.open(base.path()).unwrap();
        assert_eq!(again.settings.dns_resolver, "https://1.1.1.1/dns-query");

        // Settings that cannot be read are not replaced with others unnoticed.
        fs::write(base.path().join("standard/settings.json"), "{broken").unwrap();
        assert!(open("standard+New").is_err());
    }

    #[test]
    fn leftovers_go_but_running_and_kept_cells_stay() {
        let base = tempfile::tempdir().unwrap();
        let folder = |cell: &Cell| base.path().join(cell.id());
        let cells: Vec<_> = ["standard~", "standard~", "standard+Work", "standard"]
            .map(|id| Cell::parse(id).unwrap())
            .into();
        let mut open: Vec<_> = cells.iter().map(|c| c.open(base.path()).unwrap()).collect();
        let starting = Cell::parse("standard~").unwrap();
        fs::create_dir(folder(&starting)).unwrap();
        drop(open.remove(0));
        drop(open.split_off(1));
        remove_leftovers(base.path());
        assert!(!folder(&cells[0]).exists(), "a leftover stayed");
        for cell in cells[1..].iter().chain([&starting]) {
            assert!(folder(cell).exists(), "{cell:?} was deleted");
        }
    }

    #[test]
    fn pages_can_go_only_where_the_rules_allow() {
        let base = tempfile::tempdir().unwrap();
        let url = url::Url::parse("https://example.com/").unwrap();
        for id in ["standard+Work", "guarded+Work", "banking+Work"] {
            fs::create_dir(base.path().join(id)).unwrap();
        }
        let targets = |id: &str| {
            let from = Cell::parse(id).unwrap();
            let to = from.targets(base.path());
            for to in &to {
                assert_eq!(crate::handoff::check(&from, to, &url), Ok(()));
            }
            to.iter().map(Cell::label).collect::<Vec<_>>()
        };
        assert_eq!(
            targets("standard+Work"),
            [
                "Standard",
                "Disposable (Standard)",
                "Guarded",
                "Work (Guarded)",
                "Disposable (Guarded)"
            ]
        );
        assert_eq!(
            targets("guarded"),
            ["Work (Guarded)", "Disposable (Guarded)"]
        );
        assert!(targets("banking+Work").is_empty());
        assert!(targets("research_tor").is_empty());
    }
}
