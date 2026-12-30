//! Downloads and the Download Inspector. A file is checked while it is saved;
//! anything suspicious stays under a `.quarantine` name until the user keeps it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use http::HeaderMap;
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::{Host, Url};

use crate::address::is_onion;
use crate::relay::{Exit, Place};

const MAGIC: &[(&[u8], &str)] = &[
    (b"MZ", "windows-executable"),
    (b"\x7fELF", "linux-executable"),
    (b"%PDF", "pdf"),
    (b"PK\x03\x04", "zip-or-office"),
    (b"\x89PNG", "png"),
    (b"\xff\xd8\xff", "jpeg"),
    (b"GIF8", "gif"),
    (b"#!", "script"),
];
/// What Windows runs, installs, mounts or takes orders from when it is opened, and documents
/// that may carry programs. Disk images and shortcuts also hide the mark of the internet.
#[rustfmt::skip]
const RISKY: &[&str] = &[
    "exe", "scr", "com", "pif", "cpl", "dll", "ocx", "sys", "jar", "gadget",
    "msi", "msp", "mst", "msix", "msixbundle", "appx", "appxbundle", "appinstaller", "application", "appref-ms",
    "bat", "cmd", "ps1", "psm1", "ps1xml", "vb", "vbs", "vbe", "js", "jse", "ws", "wsf", "wsc", "wsh", "sct", "hta", "sh", "py", "pyw",
    "lnk", "url", "scf", "library-ms", "search-ms", "searchconnector-ms", "settingcontent-ms", "rdp",
    "reg", "inf", "msc", "chm", "hlp", "diagcab", "theme", "themepack",
    "iso", "img", "vhd", "vhdx",
    "docm", "dotm", "xlsm", "xltm", "xlsb", "xlam", "xll", "pptm", "potm", "ppsm", "ppam", "sldm", "iqy", "slk", "one", "onepkg",
];
#[rustfmt::skip]
const DECOY: &[&str] = &[
    "pdf", "doc", "docx", "xls", "xlsx", "jpg", "jpeg", "png", "txt", "mp4", "mp3", "zip",
];
/// Navigating to one of these offers a download, since the engine cannot show it.
/// Script types are absent: visiting `/app.js` should show the text.
#[rustfmt::skip]
const DOWNLOAD: &[&str] = &[
    "exe", "scr", "msi", "msix", "msixbundle", "appx", "appxbundle", "appinstaller", "application", "bat", "cmd", "ps1", "vbs", "hta", "lnk", "jar", "dll", "iso", "img", "vhd", "vhdx",
    "reg", "chm", "docm", "xlsm", "xlsb", "xll", "pptm", "zip", "7z", "rar", "gz", "xz", "tar", "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "csv", "apk", "dmg",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Low,
    Medium,
    High,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub sha256: String,
    pub size: u64,
    pub detected: &'static str,
    pub level: Level,
    pub flags: Vec<String>,
}

/// In the place of an error, when the user stopped a download.
pub const CANCELLED: &str = "Cancelled.";

fn extension(name: &str) -> Option<String> {
    let (stem, ext) = name.trim_end_matches(['.', ' ', '\t']).rsplit_once('.')?;
    (!stem.is_empty()).then(|| ext.to_lowercase())
}

pub fn is_download(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && extension(url.path()).is_some_and(|ext| DOWNLOAD.contains(&ext.as_str()))
}

/// Whether a click may open a file of this name. Windows still warns about files from the
/// internet, but a program should not be one click away.
pub fn opens(name: &str) -> bool {
    #[rustfmt::skip]
    const OPENS: &[&str] = &[
        "pdf", "txt", "csv", "jpg", "jpeg", "png", "gif", "webp", "mp3", "mp4", "wav", "flac",
        "docx", "xlsx", "pptx", "zip",
    ];
    extension(name).is_some_and(|ext| OPENS.contains(&ext.as_str()))
}

fn detect(start: &[u8]) -> &'static str {
    MAGIC
        .iter()
        .find(|(magic, _)| start.starts_with(magic))
        .map_or("unknown", |(_, kind)| kind)
}

/// Judges a file by its name and first bytes.
pub fn inspect(name: &str, start: &[u8]) -> (Level, Vec<String>, &'static str) {
    let detected = detect(start);
    let ext = extension(name).unwrap_or_default();
    let risky = RISKY.contains(&ext.as_str());
    let executable = detected.ends_with("-executable");
    let mut level = Level::Low;
    let mut flags = Vec::new();
    let mut flag = |at: Level, text: String| {
        level = level.max(at);
        flags.push(text);
    };

    if name.ends_with(['.', ' ', '\t']) {
        flag(
            Level::Medium,
            "The name ends in dots or spaces, which hides its real type".into(),
        );
    }
    let parts: Vec<_> = name
        .to_lowercase()
        .split('.')
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty())
        .collect();
    if let [_, .., decoy, _] = parts.as_slice()
        && DECOY.contains(&decoy.as_str())
        && risky
    {
        flag(
            Level::High,
            format!("Double extension: looks like .{decoy} but is .{ext}"),
        );
    }
    if risky {
        flag(
            Level::Medium,
            format!("Files of this kind (.{ext}) can change your computer when opened"),
        );
    }
    if executable && !risky {
        flag(
            Level::High,
            format!("The content is a program ({detected}) but the name does not say so"),
        );
    }
    let expected = match ext.as_str() {
        "jpg" | "jpeg" => Some("jpeg"),
        "pdf" => Some("pdf"),
        "png" => Some("png"),
        "gif" => Some("gif"),
        _ => None,
    };
    if expected.is_some_and(|e| e != detected) && detected != "unknown" && !executable {
        flag(
            Level::Medium,
            format!("The name says .{ext} but the content looks like {detected}"),
        );
    }
    if name.contains(['\u{202e}', '\u{202d}']) {
        flag(
            Level::High,
            "The name contains a character that reverses text to hide its type".into(),
        );
    }
    if name.chars().count() > 120 {
        flag(Level::Low, "Very long file name".into());
    }
    (level, flags, detected)
}

/// The name a server or address suggests, before it is made fit for disk.
fn suggested_name(url: &Url, headers: &HeaderMap) -> String {
    let header = headers
        .get("content-disposition")
        .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
        .unwrap_or_default();
    let parameter = |key: &str| {
        header.split(';').skip(1).find_map(|part| {
            let (name, value) = part.split_once('=')?;
            name.trim()
                .eq_ignore_ascii_case(key)
                .then(|| value.trim().trim_matches('"').to_owned())
        })
    };
    let decode = |text: &str| percent_decode_str(text).decode_utf8_lossy().into_owned();
    parameter("filename*")
        .and_then(|v| v.splitn(3, '\'').nth(2).map(decode))
        .or_else(|| parameter("filename"))
        .or_else(|| url.path_segments()?.next_back().map(decode))
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "download".into())
}

/// A name that Windows stores as written, inside the chosen folder.
fn disk_name(name: &str) -> String {
    let mut safe: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    safe.truncate(safe.trim_end_matches(['.', ' ']).len());
    // Keep the end when shortening, because the end carries the type.
    let excess = safe.chars().count().saturating_sub(120);
    let mut safe: String = safe.chars().skip(excess).collect();
    let stem = safe
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.chars().count() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")));
    if safe.is_empty() || reserved {
        safe.insert(0, '_');
    }
    safe
}

/// `report.pdf`, then `report (1).pdf`, and so on.
fn free_path(dir: &Path, name: &str) -> PathBuf {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    (0u32..)
        .map(|n| match n {
            0 => dir.join(name),
            n => dir.join(format!("{stem} ({n}){ext}")),
        })
        .find(|p| !p.exists() && !with_suffix(p, "quarantine").exists())
        .expect("an unused name exists")
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(suffix);
    name.into()
}

/// Whether Aegis itself may connect: the same rule the engine applies to pages.
pub fn may_connect(url: &Url, https_only: bool) -> bool {
    let local = match url.host() {
        Some(Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => return false,
    };
    url.scheme() == "https" || (url.scheme() == "http" && (local || is_onion(url) || !https_only))
}

#[derive(Clone)]
pub struct Fetch {
    pub url: Url,
    pub https_only: bool,
    pub user_agent: String,
    /// The relay, which is the only way out.
    pub exit: Exit,
    /// Sent to the first address only, never to where it redirects.
    pub cookies: Option<String>,
}

impl Fetch {
    /// Requests the address, checking every redirect against the preset's rules.
    pub fn send(mut self) -> Result<(Url, http::Response<ureq::Body>), String> {
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::WebPki)
            .build();
        let proxy = ureq::Proxy::new(&self.exit.own).map_err(|e| e.to_string())?;
        let agent = ureq::Agent::config_builder()
            .proxy(Some(proxy))
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .timeout_connect(Some(std::time::Duration::from_secs(30)))
            .user_agent(&self.user_agent)
            .tls_config(tls)
            .build()
            .new_agent();
        for _ in 0..10 {
            if !may_connect(&self.url, self.https_only) {
                return Err("Refused: the address is not encrypted (HTTPS).".into());
            }
            let mut request = agent.get(self.url.as_str());
            if let Some(cookies) = self.cookies.take() {
                request = request.header("Cookie", cookies);
            }
            let response = request
                .call()
                .map_err(|e| format!("Could not connect: {e}"))?;
            let location = response
                .headers()
                .get("location")
                .and_then(|l| l.to_str().ok());
            match location {
                Some(location) if response.status().is_redirection() => {
                    let next = self.url.join(location);
                    let next = next.map_err(|e| format!("Bad redirect: {e}"))?;
                    // The user wanted something of the internet, not to give a device an order.
                    let place = |url: &Url| self.exit.find(url.host_str()?);
                    if place(&self.url) != Some(Place::Near)
                        && place(&next) != Some(Place::Internet)
                    {
                        return Err("Refused: the site sent this on into your own network, or to a name that nobody knows.".into());
                    }
                    self.url = next;
                }
                _ => return Ok((self.url, response)),
            }
        }
        Err("Stopped after 10 redirects.".into())
    }
}

/// Requests a file for Aegis itself, not for a page.
pub fn get(fetch: &Fetch, address: &str, limit: u64) -> Result<Vec<u8>, String> {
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

#[derive(Debug)]
pub struct Saved {
    pub path: PathBuf,
    pub quarantined: bool,
    pub report: Report,
}

/// How far a download has come. The window reads it while a worker writes it.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    /// Zero when the server does not say.
    pub total: AtomicU64,
    cancelled: AtomicBool,
    partial: Mutex<Option<PathBuf>>,
}

impl Progress {
    /// Stops the download and removes what was saved of it.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        // The worker may still wait for the server, and does not live on when Aegis closes.
        if let Ok(partial) = self.partial.lock()
            && let Some(path) = &*partial
        {
            let _ = fs::remove_file(path);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum State {
    Running,
    Saved,
    /// Something about the file is suspicious, and it waits for the user.
    Held,
    Failed(String),
}

/// A line in the list of downloads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub id: usize,
    pub url: String,
    pub name: String,
    /// Empty until the file is complete.
    pub path: PathBuf,
    /// Seconds since 1970.
    pub time: u64,
    pub size: u64,
    pub sha256: String,
    pub flags: Vec<String>,
    pub state: State,
}

impl Record {
    pub fn new(id: usize, url: &Url, time: u64) -> Self {
        Self {
            id,
            url: url.to_string(),
            name: suggested_name(url, &HeaderMap::new()),
            path: PathBuf::new(),
            time,
            size: 0,
            sha256: String::new(),
            flags: Vec::new(),
            state: State::Running,
        }
    }

    pub fn finish(&mut self, result: &Result<Saved, String>) {
        match result {
            Ok(saved) => {
                self.path.clone_from(&saved.path);
                if let Some(name) = saved.path.file_name() {
                    self.name = name.to_string_lossy().into_owned();
                }
                self.size = saved.report.size;
                self.sha256.clone_from(&saved.report.sha256);
                self.flags.clone_from(&saved.report.flags);
                self.state = if saved.quarantined {
                    State::Held
                } else {
                    State::Saved
                };
            }
            Err(e) => self.state = State::Failed(e.clone()),
        }
    }
}

/// Downloads into `dir`, inspecting on the way. Runs on a worker thread.
pub fn download(fetch: Fetch, dir: &Path, progress: &Progress) -> Result<Saved, String> {
    let (url, response) = fetch.send()?;
    if !response.status().is_success() {
        return Err(format!("The server answered {}.", response.status()));
    }
    let name = suggested_name(&url, response.headers());
    let length = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok()?.parse().ok());
    let body = response.into_body().into_reader();
    save(&name, length, body, dir, progress).map_err(|e| {
        if progress.cancelled.load(Ordering::Relaxed) {
            CANCELLED.into()
        } else {
            format!("Could not save the file: {e}")
        }
    })
}

fn save(
    name: &str,
    length: Option<u64>,
    mut body: impl Read,
    dir: &Path,
    progress: &Progress,
) -> io::Result<Saved> {
    progress.total.store(length.unwrap_or(0), Ordering::Relaxed);
    fs::create_dir_all(dir)?;
    let target = free_path(dir, &disk_name(name));
    let partial = with_suffix(&target, "aegis-part");
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)?;
    let show = |path: Option<&PathBuf>| {
        if let Ok(mut partial) = progress.partial.lock() {
            *partial = path.cloned();
        }
    };
    show(Some(&partial));
    let written = write_checked(name, length, &mut body, file, &partial, progress);
    show(None);
    let result = written.and_then(|report| {
        let quarantined = report.level > Level::Low;
        let path = if quarantined {
            with_suffix(&target, "quarantine")
        } else {
            target
        };
        fs::rename(&partial, &path)?;
        Ok(Saved {
            path,
            quarantined,
            report,
        })
    });
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result
}

fn write_checked(
    name: &str,
    length: Option<u64>,
    body: &mut impl Read,
    mut file: File,
    path: &Path,
    progress: &Progress,
) -> io::Result<Report> {
    // Windows then warns before opening it, as for any file from the internet.
    let marked = fs::write(with_stream(path), "[ZoneTransfer]\r\nZoneId=3\r\n").is_ok();
    let mut hash = Sha256::new();
    let mut size = 0u64;
    let mut start = Vec::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        if progress.cancelled.load(Ordering::Relaxed) {
            return Err(ErrorKind::Interrupted.into());
        }
        let read = match body.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        let chunk = &buffer[..read];
        if start.len() < 16 {
            start.extend_from_slice(&chunk[..read.min(16)]);
        }
        hash.update(chunk);
        file.write_all(chunk)?;
        size += read as u64;
        progress.done.store(size, Ordering::Relaxed);
    }
    if length.is_some_and(|expected| size < expected) {
        return Err(io::Error::new(
            ErrorKind::UnexpectedEof,
            "the connection ended early",
        ));
    }
    file.sync_all()?;
    let (level, mut flags, detected) = inspect(name, &start);
    if !marked {
        flags.push("This drive cannot record that the file came from the internet".into());
    }
    let sha256 = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok(Report {
        sha256,
        size,
        detected,
        level,
        flags,
    })
}

fn with_stream(path: &Path) -> PathBuf {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    stream.into()
}

/// The user chose to keep a quarantined file: give it its real name.
pub fn release(quarantined: &Path) -> io::Result<PathBuf> {
    let original = quarantined.with_extension("");
    let (Some(dir), Some(name)) = (original.parent(), original.file_name()) else {
        return Err(ErrorKind::InvalidInput.into());
    };
    let mut target = original.clone();
    if target.exists() {
        target = free_path(dir, &name.to_string_lossy());
    }
    fs::rename(quarantined, &target)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(name: &str, start: &[u8]) -> Level {
        inspect(name, start).0
    }

    #[test]
    fn flags_disguised_and_risky_files() {
        assert_eq!(level("invoice.pdf.exe", b"MZ"), Level::High);
        assert_eq!(level("invoice.pdf..exe", b""), Level::High);
        assert_eq!(level("invoice.pdf.exe. ", b""), Level::High);
        assert_eq!(level("photo.png", b"MZ\x90"), Level::High);
        assert_eq!(level("gpj.\u{202e}exe", b""), Level::High);
        assert_eq!(level("setup.exe", b"MZ"), Level::Medium);
        assert_eq!(level("photo.png", b"%PDF-1"), Level::Medium);
        // Orders to Windows, a disk that hides the mark of the internet, a table with a program.
        for name in [
            "a.reg",
            "a.URL",
            "a.vhdx",
            "a.xlsm",
            "a.settingcontent-ms",
            "a.one",
        ] {
            assert_eq!(level(name, b""), Level::Medium, "{name}");
            assert!(!opens(name), "{name}");
        }
        assert_eq!(level("report.pdf.url", b""), Level::High);
        assert_eq!(level("table.xlsx", b"PK\x03\x04"), Level::Low);
        assert_eq!(level("report.pdf", b"%PDF-1"), Level::Low);
        assert_eq!(level("v1.2.zip", b"PK\x03\x04"), Level::Low);
        assert_eq!(level("README", b"hello"), Level::Low);
    }

    #[test]
    fn only_harmless_kinds_open_with_a_click() {
        assert!(opens("report.PDF") && opens("a.b.txt"));
        for name in [
            "a.exe",
            "a.pdf.exe",
            "a.js",
            "a.html",
            "a.docm",
            "pdf",
            "a.pdf.lnk ",
            "",
        ] {
            assert!(!opens(name), "{name}");
        }
    }

    #[test]
    fn names_from_servers_cannot_leave_the_folder() {
        let url = Url::parse("https://a.example/x/my%20file.zip?y=1").unwrap();
        let name = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert("content-disposition", value.parse().unwrap());
            suggested_name(&url, &headers)
        };
        assert_eq!(suggested_name(&url, &HeaderMap::new()), "my file.zip");
        assert_eq!(name("attachment; filename=\"a.txt\""), "a.txt");
        assert_eq!(
            name("attachment; filename=a.txt; filename*=UTF-8''%C3%A9.txt"),
            "é.txt"
        );
        assert_eq!(disk_name("..\\..\\evil.exe"), ".._.._evil.exe");
        assert_eq!(disk_name("a.txt:stream"), "a.txt_stream");
        assert_eq!(disk_name("nul.txt"), "_nul.txt");
        assert_eq!(disk_name("a\u{202e}b. . "), "a_b");
        assert_eq!(disk_name("..."), "_");
        assert!(disk_name(&format!("{}.exe", "a".repeat(400))).ends_with(".exe"));
    }

    #[test]
    fn only_loopback_may_be_unencrypted_when_https_only() {
        let may = |url: &str, only| may_connect(&Url::parse(url).unwrap(), only);
        assert!(may("https://a.example/", true) && may("http://127.0.0.1:8/", true));
        assert!(may("http://a.example/", false) && !may("http://a.example/", true));
        assert!(!may("http://localhost.evil.example/", true));
        assert!(may("http://a.onion/", true) && !may("http://a.onion.example/", true));
        assert!(!may("file:///C:/Windows/win.ini", false));
    }

    #[test]
    fn a_cancelled_download_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let progress = Progress::default();
        progress.cancel();
        let result = save("a.zip", Some(9), &b"PK\x03\x04"[..], dir.path(), &progress);
        assert!(result.is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn saves_marks_quarantines_and_releases() {
        let dir = tempfile::tempdir().unwrap();
        let clean = save(
            "a.pdf",
            Some(5),
            &b"%PDF-"[..],
            dir.path(),
            &Progress::default(),
        )
        .unwrap();
        assert!(!clean.quarantined);
        assert_eq!(clean.path, dir.path().join("a.pdf"));
        assert_eq!(
            clean.report.sha256,
            Sha256::digest(b"%PDF-")
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        let mark = fs::read_to_string(with_stream(&clean.path)).unwrap();
        assert!(mark.contains("ZoneId=3"));
        assert_eq!(
            save(
                "a.pdf",
                None,
                &b"%PDF-"[..],
                dir.path(),
                &Progress::default()
            )
            .unwrap()
            .path,
            dir.path().join("a (1).pdf")
        );

        let bad = save(
            "b.pdf.exe",
            None,
            &b"MZ"[..],
            dir.path(),
            &Progress::default(),
        )
        .unwrap();
        assert!(bad.quarantined);
        assert_eq!(bad.path, dir.path().join("b.pdf.exe.quarantine"));
        let kept = release(&bad.path).unwrap();
        assert_eq!(kept, dir.path().join("b.pdf.exe"));
        assert!(
            fs::read_to_string(with_stream(&kept))
                .unwrap()
                .contains("ZoneId=3")
        );

        assert!(
            save(
                "c.zip",
                Some(9),
                &b"PK"[..],
                dir.path(),
                &Progress::default()
            )
            .is_err()
        );
        assert!(!fs::read_dir(dir.path()).unwrap().any(|f| {
            f.unwrap()
                .file_name()
                .to_string_lossy()
                .contains("aegis-part")
        }));
    }
}
