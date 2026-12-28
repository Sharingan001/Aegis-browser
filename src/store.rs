//! Reads and writes the files in a Cell's folder. Files that name addresses are locked
//! to the user's Windows account, so nobody else can read them from the disk.
//!
//! Limit: a program running as the same user can unlock them.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::thread::{self, JoinHandle};

use serde::{Serialize, de::DeserializeOwned};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Plain,
    Locked,
}

/// A file that cannot be read is set aside, not overwritten, and `problems` says so.
pub fn load<T: Default + DeserializeOwned>(
    dir: &Path,
    name: &str,
    form: Form,
    problems: &mut Vec<String>,
) -> io::Result<T> {
    let path = dir.join(name);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(e),
    };
    let text = match form {
        Form::Plain => Ok(bytes),
        Form::Locked => windows_account(&bytes, false),
    };
    text.and_then(|text| Ok(serde_json::from_slice(&text)?))
        .or_else(|e| {
            fs::rename(&path, dir.join(format!("{name}.unreadable")))?;
            problems.push(format!(
                "{name} could not be read ({e}). Defaults are in use."
            ));
            Ok(T::default())
        })
}

/// Writes beside the target and renames, so a crash cannot leave half a file.
pub fn save(dir: &Path, name: &str, form: Form, value: &impl Serialize) -> io::Result<()> {
    let bytes = match form {
        Form::Plain => serde_json::to_vec_pretty(value)?,
        Form::Locked => windows_account(&serde_json::to_vec(value)?, true)?,
    };
    write(dir, name, &bytes)
}

/// Saves a locked file without waiting for it: locking a long history takes Windows 150 ms.
pub fn save_later(
    dir: &Path,
    name: &'static str,
    value: &impl Serialize,
) -> io::Result<JoinHandle<io::Result<()>>> {
    let (dir, text) = (dir.to_owned(), serde_json::to_vec(value)?);
    Ok(thread::spawn(move || {
        write(&dir, name, &windows_account(&text, true)?)
    }))
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let temporary = dir.join(format!("{name}.new"));
    fs::write(&temporary, bytes)?;
    fs::rename(temporary, dir.join(name))
}

/// Locks or unlocks bytes with the signed-in Windows account (DPAPI).
pub fn windows_account(bytes: &[u8], lock: bool) -> io::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(io::Error::other)?,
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

    #[test]
    fn locked_files_hide_their_content_and_damaged_ones_are_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        let mut problems = Vec::new();
        let value = vec!["https://secret.example/".to_owned()];
        save(dir.path(), "a.bin", Form::Locked, &value).unwrap();
        let bytes = fs::read(dir.path().join("a.bin")).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("secret"));
        let read: Vec<String> = load(dir.path(), "a.bin", Form::Locked, &mut problems).unwrap();
        assert_eq!(read, value);
        assert!(problems.is_empty());

        fs::write(dir.path().join("a.bin"), "not locked").unwrap();
        let read: Vec<String> = load(dir.path(), "a.bin", Form::Locked, &mut problems).unwrap();
        assert!(read.is_empty() && problems.len() == 1);
        assert!(dir.path().join("a.bin.unreadable").exists());
    }
}
