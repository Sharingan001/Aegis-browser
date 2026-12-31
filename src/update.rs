//! Signed updates (D-039). An update is the installer of a newer release. Its version and
//! fingerprint are signed with a key that only the owner's release process has, so whoever
//! controls the download page can hold an update back, but cannot change or replace one.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::cell::Cell;
use crate::downloads::{Fetch, get};
use crate::store::{self, Form};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_INSTALLER: u64 = 300 << 20;
const WORD_COUNTS: Duration = Duration::from_secs(60 * 60);
/// Several windows can open at once. One question in this time, in seconds, is enough for all.
const ONCE_IN: u64 = 10 * 60;
/// So long, in seconds, Aegis is silent if nobody answers, as without internet. Then the user has
/// to know, because updates close holes.
const SILENT_FOR: u64 = 7 * 24 * 60 * 60;

/// Where updates come from, and whose signature counts.
#[derive(Clone)]
pub struct Source {
    /// Answers with the newest release first.
    pub list: String,
    /// Holds a folder of files for each release.
    pub files: String,
    pub key: Vec<u8>,
    /// How long a new window is left in peace before Aegis asks by itself.
    pub calm: Duration,
}

impl Default for Source {
    fn default() -> Self {
        Self {
            list: "https://api.github.com/repos/Sharingan001/Aegis-browser/releases?per_page=1"
                .into(),
            files: "https://github.com/Sharingan001/Aegis-browser/releases/download".into(),
            // A public key file: twelve bytes that name the kind of key, then the key.
            key: BASE64_STANDARD
                .decode(include_str!("update-key.pub").trim())
                .expect("the built-in key is valid")
                .split_off(12),
            calm: Duration::from_secs(5),
        }
    }
}

/// A newer release whose signature was checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub version: String,
    pub(crate) sha256: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
}

/// `update.json` of a release.
#[derive(Deserialize)]
struct Signed {
    version: String,
    sha256: String,
    signature: String,
}

/// `1.2.3`, spelled in no other way.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let numbers: Vec<u32> = version
        .split('.')
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    let numbers: [u32; 3] = numbers.try_into().ok()?;
    (numbers.map(|n| n.to_string()).join(".") == version).then_some(numbers)
}

impl Signed {
    fn check(self, key: &[u8]) -> Result<Update, String> {
        let text = format!("aegis-update {} {}", self.version, self.sha256);
        BASE64_STANDARD
            .decode(&self.signature)
            .ok()
            .and_then(|signature| {
                UnparsedPublicKey::new(&ED25519, key)
                    .verify(text.as_bytes(), &signature)
                    .ok()
            })
            .ok_or("The update is not signed by the Aegis project. It was not used.")?;
        Ok(Update {
            version: self.version,
            sha256: self.sha256,
        })
    }
}

/// Where installers are saved, given the folder of all profiles. Cleared when Aegis starts.
pub fn folder(base: &Path) -> PathBuf {
    base.with_file_name("update")
}

/// Whether an installer is closing all windows of Aegis at the moment, with the user's yes. It
/// leaves word in the folder above. One that was ended in the middle cannot take it back.
pub fn is_closing(base: &Path) -> bool {
    let word = fs::metadata(folder(base).join("closing")).and_then(|word| word.modified());
    word.is_ok_and(|at| at.elapsed().is_ok_and(|age| age < WORD_COUNTS))
}

/// Asks the installer to open this window again (`Setup::launch` in `setup/src/main.rs`).
pub fn open_again(base: &Path, cell: &Cell) -> io::Result<()> {
    let list = folder(base).join("closed");
    let mut list = File::options().append(true).create(true).open(list)?;
    // In one piece, because several windows close at the same time.
    list.write_all(format!("{}\n", cell.id()).as_bytes())
}

fn get_json<T: DeserializeOwned>(fetch: &Fetch, address: &str) -> Result<T, String> {
    serde_json::from_slice(&get(fetch, address, 1 << 20)?)
        .map_err(|_| "The answer about updates could not be read.".into())
}

/// What a window does about updates when it opens.
#[derive(Debug, PartialEq)]
pub enum Turn {
    /// The user does not know yet that Aegis asks by itself. Now they are told.
    First,
    Ask,
    /// The user or this kind of window does not want it, or another window has just asked.
    Nothing,
}

/// When Aegis asked by itself, in one file for all windows, and when there was an answer.
#[derive(Default, Serialize, Deserialize)]
struct Asked {
    asked: u64,
    answered: u64,
}

impl Asked {
    const FILE: &str = "updates.json";

    /// Nothing if the user was never told, or if the file cannot be read.
    fn read(base: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(base.with_file_name(Self::FILE)).ok()?).ok()
    }

    fn write(&self, base: &Path) -> io::Result<()> {
        let folder = base.parent().unwrap_or(Path::new(""));
        store::save(folder, Self::FILE, Form::Plain, self)
    }
}

/// Whether it is time to ask, given the folder of all profiles. Counts as asked from now on.
pub fn turn(base: &Path, now: u64) -> io::Result<Turn> {
    let last = Asked::read(base);
    let turn = match &last {
        None => Turn::First,
        // A clock that was set back must not stop it for ever.
        Some(last) if last.asked <= now && now - last.asked < ONCE_IN => return Ok(Turn::Nothing),
        Some(_) => Turn::Ask,
    };
    let answered = last.map_or(now, |last| last.answered.min(now));
    let asked = now;
    Asked { asked, answered }.write(base)?;
    Ok(turn)
}

/// Looks for a release by itself. That nobody answers is nothing to talk about for a while. An
/// answer that is not signed as it should be always is.
pub fn look(
    source: &Source,
    fetch: &Fetch,
    base: &Path,
    now: u64,
) -> Result<Option<Update>, String> {
    match newest(source, fetch) {
        Ok(found) => {
            let (asked, answered) = (now, now);
            // `turn` wrote the same file a moment ago, and says so if that is not possible.
            let _ = Asked { asked, answered }.write(base);
            Ok(found)
        }
        Err(Failed::Refused(why)) => Err(why),
        Err(Failed::NoAnswer(why)) => {
            let answered = Asked::read(base).map_or(0, |last| last.answered);
            if now.saturating_sub(answered) < SILENT_FOR {
                return Ok(None);
            }
            Err(why)
        }
    }
}

/// Why it is not known whether there is an update.
enum Failed {
    NoAnswer(String),
    Refused(String),
}

/// Looks for a release newer than this one.
pub fn check(source: &Source, fetch: &Fetch) -> Result<Option<Update>, String> {
    newest(source, fetch).map_err(|failed| match failed {
        Failed::NoAnswer(why) | Failed::Refused(why) => why,
    })
}

fn newest(source: &Source, fetch: &Fetch) -> Result<Option<Update>, Failed> {
    let releases: Vec<Release> = get_json(fetch, &source.list).map_err(Failed::NoAnswer)?;
    let Some(newest) = releases.first() else {
        return Ok(None);
    };
    let version = newest.tag_name.trim_start_matches('v');
    let no_version = || Failed::Refused("The newest release has no usable version.".into());
    let offered = numbers(version).ok_or_else(no_version)?;
    if Some(offered) <= numbers(VERSION) {
        return Ok(None);
    }
    let address = format!("{}/v{version}/update.json", source.files);
    let signed: Signed = get_json(fetch, &address).map_err(Failed::NoAnswer)?;
    let update = signed.check(&source.key).map_err(Failed::Refused)?;
    // Otherwise an old release with known holes could be passed off as a new one.
    if update.version != version {
        let why = "The update is not the version it claims to be. It was not used.";
        return Err(Failed::Refused(why.into()));
    }
    Ok(Some(update))
}

/// Saves the installer in `dir`, if it is the one that was signed.
pub fn download(
    source: &Source,
    fetch: &Fetch,
    update: &Update,
    dir: &Path,
) -> Result<PathBuf, String> {
    let address = format!("{}/v{}/aegis-setup.exe", source.files, update.version);
    let installer = get(fetch, &address, MAX_INSTALLER)?;
    let found: String = Sha256::digest(&installer)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if found != update.sha256 {
        return Err("The installer is not the one that was signed. It was not used.".into());
    }
    let path = dir.join("aegis-setup.exe");
    fs::create_dir_all(dir)
        .and_then(|()| fs::write(&path, installer))
        .map_err(|e| format!("Could not save the installer: {e}"))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_have_one_spelling_and_an_order() {
        assert!(numbers("0.10.0") > numbers("0.9.9") && numbers("1.0.0") > numbers("0.10.0"));
        for bad in [
            "", "1.0", "1.0.0.0", "+1.0.0", "01.0.0", "1.0.0-a", "1.0.0/..", "v1.0.0",
        ] {
            assert_eq!(numbers(bad), None, "{bad}");
        }
        assert!(numbers(VERSION).is_some());
    }

    /// Aegis and its installer agree on the names of these files and on what is in them.
    #[test]
    fn the_user_is_told_once_and_one_window_asks_for_all() {
        let folder = tempfile::tempdir().unwrap();
        let base = folder.path().join("browser");
        let turn = |now| turn(&base, now).unwrap();
        assert_eq!(turn(1_000_000), Turn::First);
        assert_eq!(turn(1_000_000), Turn::Nothing);
        assert_eq!(turn(1_000_000 + ONCE_IN - 1), Turn::Nothing);
        assert_eq!(turn(1_000_000 + ONCE_IN), Turn::Ask);
        assert_eq!(turn(1_000_001 + ONCE_IN), Turn::Nothing);
        // The clock was set back.
        assert_eq!(turn(5_000), Turn::Ask);
        assert_eq!(Asked::read(&base).unwrap().answered, 5_000);
        // Who told it is not known, so it is told again.
        fs::write(folder.path().join(Asked::FILE), "{").unwrap();
        assert_eq!(turn(6_000), Turn::First);
    }

    #[test]
    fn windows_know_why_they_close_and_are_listed() {
        let home = tempfile::tempdir().unwrap();
        let (home, base) = (home.path(), home.path().join("browser"));
        assert!(!is_closing(&base));
        fs::create_dir_all(home.join("update")).unwrap();
        fs::write(home.join("update").join("closing"), "").unwrap();
        assert!(is_closing(&base));
        for id in ["standard", "standard+My bank"] {
            open_again(&base, &Cell::parse(id).unwrap()).unwrap();
        }
        let list = fs::read_to_string(home.join("update").join("closed")).unwrap();
        assert_eq!(list, "standard\nstandard+My bank\n");
        // The word of an installer that never finished.
        let word = home.join("update").join("closing");
        let word = File::options().write(true).open(word);
        let long_ago = std::time::SystemTime::now() - WORD_COUNTS;
        word.unwrap().set_modified(long_ago).unwrap();
        assert!(!is_closing(&base));
    }

    #[test]
    fn the_built_in_key_is_a_whole_key() {
        assert_eq!(Source::default().key.len(), 32);
    }
}
