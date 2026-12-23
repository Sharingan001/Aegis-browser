//! Audit log: what Aegis blocked, handed over or changed, kept in the preset's
//! own folder. Each entry is sealed together with the one before it, so edits,
//! removals and reordering show. Only site names are written, never addresses.
//!
//! Limit: the key is protected by the Windows account. A program running as the
//! same user can still use it, or put back an older copy of the whole log.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use aws_lc_rs::{hmac, rand};
use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

use crate::profile::now;

const LOG: &str = "audit.jsonl";
/// Older entries, moved here when the log grows too large.
const PREVIOUS: &str = "audit.previous.jsonl";
/// How far the log had come, so that a shortened log shows.
const HEAD: &str = "audit.head";
const KEY: &str = "audit.key";
const MAX_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub number: u64,
    /// Seconds since 1970.
    pub time: u64,
    pub event: String,
    pub site: String,
    pub detail: String,
    seal: String,
}

#[derive(Serialize, Deserialize)]
struct Head {
    number: u64,
    last: String,
    seal: String,
}

pub struct AuditLog {
    dir: PathBuf,
    key: hmac::Key,
    entries: Vec<Entry>,
    bytes: u64,
    /// Set after a failed write. The file may hold half an entry, so nothing
    /// that must be recorded may happen until the next start.
    failed: bool,
}

/// Seals fields so that no two different lists give the same input.
fn seal(key: &hmac::Key, fields: &[&str]) -> hmac::Tag {
    let mut context = hmac::Context::with_key(key);
    for field in fields {
        context.update(&(field.len() as u64).to_be_bytes());
        context.update(field.as_bytes());
    }
    context.sign()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn seal_entry(key: &hmac::Key, previous: &str, e: &Entry) -> String {
    let (number, time) = (e.number.to_string(), e.time.to_string());
    let fields = [
        "entry", previous, &number, &time, &e.event, &e.site, &e.detail,
    ];
    hex(seal(key, &fields).as_ref())
}

fn seal_head(key: &hmac::Key, number: u64, last: &str) -> String {
    hex(seal(key, &["head", &number.to_string(), last]).as_ref())
}

/// Reads and checks the log. `Err` says what is wrong with it.
fn read(dir: &Path, key: &hmac::Key) -> io::Result<Result<(Vec<Entry>, u64), String>> {
    let optional = |name: &str| match fs::read(dir.join(name)) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    };
    let (log, head) = match (optional(LOG)?, optional(HEAD)?) {
        (None, None) => return Ok(Ok((Vec::new(), 0))),
        (Some(log), Some(head)) => (log, head),
        (None, Some(_)) => return Ok(Err("the log was removed".into())),
        (Some(_), None) => return Ok(Err("its end marker is missing".into())),
    };
    let mut entries: Vec<Entry> = Vec::new();
    for line in log.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        let expected = entries.len() as u64 + 1;
        let previous = entries.last().map_or("", |e| e.seal.as_str());
        match serde_json::from_slice::<Entry>(line) {
            Ok(e) if e.number == expected && e.seal == seal_entry(key, previous, &e) => {
                entries.push(e)
            }
            _ => return Ok(Err(format!("entry {expected} was changed"))),
        }
    }
    let reached = serde_json::from_slice::<Head>(&head)
        .ok()
        .filter(|h| h.seal == seal_head(key, h.number, &h.last))
        // One entry more than the marker is a crash between the two writes.
        .is_some_and(|h| {
            h.number
                .checked_sub(1)
                .and_then(|i| entries.get(i as usize))
                .is_some_and(|e| e.seal == h.last)
        });
    Ok(if reached {
        Ok((entries, log.len() as u64))
    } else {
        Err("entries are missing at the end".into())
    })
}

impl AuditLog {
    /// Opens the log in a preset's folder. A log that fails its check is set
    /// aside, not overwritten, and the reason is returned.
    pub fn open(dir: &Path) -> io::Result<(Self, Option<String>)> {
        let mut problem = None;
        let known = load_key(dir)?;
        let fresh = known.is_none();
        let key = match known {
            Some(key) => key,
            None => new_key(dir)?,
        };
        let mut log = Self {
            dir: dir.to_owned(),
            key,
            entries: Vec::new(),
            bytes: 0,
            failed: false,
        };
        let found = if fresh && (dir.join(LOG).exists() || dir.join(HEAD).exists()) {
            Err("its key is missing or unreadable".into())
        } else {
            read(dir, &log.key)?
        };
        match found {
            Ok((_, bytes)) if bytes > MAX_BYTES => {
                fs::rename(dir.join(LOG), dir.join(PREVIOUS))?;
                fs::remove_file(dir.join(HEAD))?;
                log.append("log-continued", "", PREVIOUS)?;
            }
            Ok((entries, bytes)) => (log.entries, log.bytes) = (entries, bytes),
            Err(why) => {
                let aside = format!("audit.damaged-{}.jsonl", now());
                if dir.join(LOG).exists() {
                    fs::rename(dir.join(LOG), dir.join(&aside))?;
                }
                if dir.join(HEAD).exists() {
                    fs::remove_file(dir.join(HEAD))?;
                }
                log.append("log-damaged", "", &why)?;
                problem = Some(format!(
                    "The audit log failed its check: {why}. What was left is in {aside}, and a new log was started."
                ));
            }
        }
        Ok((log, problem))
    }

    /// Records one event and returns once it is on the disk. When this fails,
    /// whatever had to be recorded must not happen.
    pub fn append(&mut self, event: &str, site: &str, detail: &str) -> io::Result<()> {
        if self.failed {
            return Err(io::Error::other("an earlier entry could not be written"));
        }
        let previous = self.entries.last().map_or("", |e| e.seal.as_str());
        let mut entry = Entry {
            number: self.entries.len() as u64 + 1,
            time: now(),
            event: event.into(),
            site: site.into(),
            detail: detail.into(),
            seal: String::new(),
        };
        entry.seal = seal_entry(&self.key, previous, &entry);
        let mut line = serde_json::to_vec(&entry)?;
        line.push(b'\n');
        let written = self.write(&line, &entry);
        self.failed = written.is_err();
        written?;
        self.bytes += line.len() as u64;
        self.entries.push(entry);
        Ok(())
    }

    fn write(&self, line: &[u8], entry: &Entry) -> io::Result<()> {
        let mut file = OpenOptions::new()
            .append(true)
            .create(self.entries.is_empty())
            .open(self.dir.join(LOG))?;
        if file.metadata()?.len() != self.bytes {
            return Err(io::Error::other("another program changed the audit log"));
        }
        file.write_all(line)?;
        file.sync_data()?;
        let head = Head {
            number: entry.number,
            last: entry.seal.clone(),
            seal: seal_head(&self.key, entry.number, &entry.seal),
        };
        let new = self.dir.join("audit.head.new");
        fs::write(&new, serde_json::to_vec(&head)?)?;
        fs::rename(new, self.dir.join(HEAD))
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Checks the file on disk against what was written.
    pub fn verify(&self) -> Result<(), String> {
        if self.failed {
            return Err("an entry could not be written".into());
        }
        let (entries, _) = read(&self.dir, &self.key).map_err(|e| e.to_string())??;
        if entries == self.entries {
            Ok(())
        } else {
            Err("the file differs from what Aegis wrote".into())
        }
    }

    /// Deletes every entry, older and damaged logs included. The new log starts
    /// with a note of it, under a new key, so an old copy cannot be put back.
    pub fn wipe(&mut self) -> io::Result<()> {
        // Until the new log exists, nothing may count as recorded.
        self.failed = true;
        for file in fs::read_dir(&self.dir)? {
            let file = file?;
            let name: OsString = file.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("audit.") {
                fs::remove_file(file.path())?;
            }
        }
        self.key = new_key(&self.dir)?;
        self.entries.clear();
        self.bytes = 0;
        self.failed = false;
        self.append("log-cleared", "", "")
    }
}

/// `None` when there is no usable key: the first start, or a damaged file.
fn load_key(dir: &Path) -> io::Result<Option<hmac::Key>> {
    match fs::read(dir.join(KEY)) {
        Ok(locked) => Ok(windows_account(&locked, false)
            .ok()
            .filter(|secret| secret.len() == 32)
            .map(|secret| hmac::Key::new(hmac::HMAC_SHA256, &secret))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn new_key(dir: &Path) -> io::Result<hmac::Key> {
    let mut secret = [0; 32];
    rand::fill(&mut secret).map_err(|_| io::Error::other("no random numbers"))?;
    fs::write(dir.join(KEY), windows_account(&secret, true)?)?;
    Ok(hmac::Key::new(hmac::HMAC_SHA256, &secret))
}

/// Locks or unlocks bytes with the signed-in Windows account (DPAPI).
fn windows_account(bytes: &[u8], lock: bool) -> io::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let flags = CRYPTPROTECT_UI_FORBIDDEN;
    // SAFETY: `input` describes `bytes`, which outlives the call and is only
    // read. On success Windows fills `output` with memory we copy and free.
    unsafe {
        let ok = if lock {
            CryptProtectData(&input, null(), null(), null(), null(), flags, &mut output)
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                flags,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let copy = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log_with(dir: &Path, sites: &[&str]) -> AuditLog {
        let (mut log, problem) = AuditLog::open(dir).unwrap();
        assert_eq!(problem, None);
        for site in sites {
            log.append("test", site, "").unwrap();
        }
        log
    }

    /// Changes the closed log and returns what the next start says about it.
    fn after(change: impl FnOnce(&Path)) -> String {
        let dir = tempfile::tempdir().unwrap();
        drop(log_with(dir.path(), &["a.test", "b.test", "c.test"]));
        change(dir.path());
        let (log, problem) = AuditLog::open(dir.path()).unwrap();
        assert_eq!(log.entries().len(), 1, "a new log starts");
        assert_eq!(log.entries()[0].event, "log-damaged");
        log.verify().unwrap();
        problem.expect("the change was not noticed")
    }

    fn edit(dir: &Path, change: impl FnOnce(Vec<String>) -> Vec<String>) {
        let text = fs::read_to_string(dir.join(LOG)).unwrap();
        let lines = change(text.lines().map(String::from).collect());
        fs::write(dir.join(LOG), lines.join("\n") + "\n").unwrap();
    }

    #[test]
    fn survives_a_restart_and_continues() {
        let dir = tempfile::tempdir().unwrap();
        drop(log_with(dir.path(), &["a.test", "b.test"]));
        let log = log_with(dir.path(), &["c.test"]);
        log.verify().unwrap();
        let sites: Vec<_> = log.entries().iter().map(|e| e.site.as_str()).collect();
        assert_eq!(sites, ["a.test", "b.test", "c.test"]);
    }

    #[test]
    fn notices_every_kind_of_tampering() {
        let changed = after(|d| {
            edit(d, |lines| {
                lines
                    .iter()
                    .map(|l| l.replace("b.test", "x.test"))
                    .collect()
            })
        });
        assert!(changed.contains("entry 2 was changed"), "{changed}");
        after(|d| {
            edit(d, |mut lines| {
                lines.swap(0, 1);
                lines
            })
        });
        after(|d| {
            edit(d, |mut lines| {
                lines.remove(1);
                lines
            })
        });
        let cut = after(|d| {
            edit(d, |mut lines| {
                lines.pop();
                lines
            })
        });
        assert!(cut.contains("missing at the end"), "{cut}");
        after(|d| fs::write(d.join(LOG), "").unwrap());
        after(|d| fs::remove_file(d.join(LOG)).unwrap());
        after(|d| fs::remove_file(d.join(HEAD)).unwrap());
        after(|d| fs::remove_file(d.join(KEY)).unwrap());
        after(|d| fs::write(d.join(KEY), "not a key").unwrap());
    }

    #[test]
    fn a_log_from_another_folder_is_not_accepted() {
        let other = tempfile::tempdir().unwrap();
        drop(log_with(other.path(), &["planted.test"]));
        after(|d| {
            fs::copy(other.path().join(LOG), d.join(LOG)).unwrap();
            fs::copy(other.path().join(HEAD), d.join(HEAD)).unwrap();
        });
    }

    #[test]
    fn different_fields_never_share_a_seal() {
        let key = hmac::Key::new(hmac::HMAC_SHA256, &[7; 32]);
        let tag = |fields: &[&str]| hex(seal(&key, fields).as_ref());
        assert_ne!(tag(&["a|b", "c"]), tag(&["a", "b|c"]));
        assert_ne!(tag(&["ab", ""]), tag(&["a", "b"]));
        assert_ne!(tag(&["", ""]), tag(&[""]));
    }

    #[test]
    fn stops_recording_when_the_file_changes_or_cannot_be_written() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = log_with(dir.path(), &["a.test"]);
        edit(dir.path(), |mut lines| {
            lines.push("{}".into());
            lines
        });
        assert!(log.append("test", "b.test", "").is_err());
        assert!(log.append("test", "b.test", "").is_err());
        assert!(log.verify().is_err());
        assert_eq!(log.entries().len(), 1);
    }

    #[test]
    fn wiping_leaves_only_a_note_of_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = log_with(dir.path(), &["secret.test"]);
        let old = (
            fs::read(dir.path().join(LOG)).unwrap(),
            fs::read(dir.path().join(HEAD)).unwrap(),
        );
        fs::write(dir.path().join("audit.damaged-1.jsonl"), "secret.test").unwrap();
        log.wipe().unwrap();
        assert_eq!(log.entries().len(), 1);
        assert_eq!(log.entries()[0].event, "log-cleared");
        log.verify().unwrap();
        for file in fs::read_dir(dir.path()).unwrap() {
            let bytes = fs::read(file.unwrap().path()).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains("secret.test"));
        }
        drop(log);
        fs::write(dir.path().join(LOG), old.0).unwrap();
        fs::write(dir.path().join(HEAD), old.1).unwrap();
        assert!(AuditLog::open(dir.path()).unwrap().1.is_some());
    }

    #[test]
    fn a_large_log_is_continued_in_a_new_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = log_with(dir.path(), &["a.test"]);
        log.append("test", "", &"x".repeat(MAX_BYTES as usize))
            .unwrap();
        drop(log);
        let (log, problem) = AuditLog::open(dir.path()).unwrap();
        assert_eq!(problem, None);
        assert_eq!(log.entries()[0].event, "log-continued");
        assert!(dir.path().join(PREVIOUS).exists());
    }
}
