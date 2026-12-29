//! Signed updates (D-039). An update is the installer of a newer release. Its version and
//! fingerprint are signed with a key that only the owner's release process has, so whoever
//! controls the download page can hold an update back, but cannot change or replace one.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use url::Url;

use crate::cell::Cell;
use crate::downloads::Fetch;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_INSTALLER: u64 = 300 << 20;
const WORD_COUNTS: Duration = Duration::from_secs(60 * 60);

/// Where updates come from, and whose signature counts.
#[derive(Clone)]
pub struct Source {
    /// Answers with the newest release first.
    pub list: String,
    /// Holds a folder of files for each release.
    pub files: String,
    pub key: Vec<u8>,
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

/// Requests a file for Aegis itself, not for a page.
pub(crate) fn get(fetch: &Fetch, address: &str, limit: u64) -> Result<Vec<u8>, String> {
    let url = Url::parse(address).map_err(|e| e.to_string())?;
    let (_, response) = Fetch {
        url,
        ..fetch.clone()
    }
    .send()?;
    if !response.status().is_success() {
        return Err(format!("The server answered {}.", response.status()));
    }
    let mut data = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(limit)
        .read_to_end(&mut data)
        .map_err(|e| format!("The download stopped: {e}"))?;
    Ok(data)
}

fn get_json<T: DeserializeOwned>(fetch: &Fetch, address: &str) -> Result<T, String> {
    serde_json::from_slice(&get(fetch, address, 1 << 20)?)
        .map_err(|_| "The answer about updates could not be read.".into())
}

/// Looks for a release newer than this one.
pub fn check(source: &Source, fetch: &Fetch) -> Result<Option<Update>, String> {
    let releases: Vec<Release> = get_json(fetch, &source.list)?;
    let Some(newest) = releases.first() else {
        return Ok(None);
    };
    let version = newest.tag_name.trim_start_matches('v');
    let offered = numbers(version).ok_or("The newest release has no usable version.")?;
    if Some(offered) <= numbers(VERSION) {
        return Ok(None);
    }
    let signed: Signed = get_json(fetch, &format!("{}/v{version}/update.json", source.files))?;
    let update = signed.check(&source.key)?;
    // Otherwise an old release with known holes could be passed off as a new one.
    if update.version != version {
        return Err("The update is not the version it claims to be. It was not used.".into());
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
