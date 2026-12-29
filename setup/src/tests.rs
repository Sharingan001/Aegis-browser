//! Installs, updates and removes small files in folders and a part of the registry of their
//! own, also through the window. They never touch an Aegis that is installed here.

use std::os::windows::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Registry::{RRF_RT_ANY, RegGetValueW};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    BM_CLICK, FindWindowExW, FindWindowW, GetDlgItem, GetWindowTextW, IDCANCEL, IDOK,
    IsWindowVisible, SendMessageW, WM_CLOSE,
};
use windows::core::{PCWSTR, w};

use super::*;

struct Place {
    setup: Setup,
    home: PathBuf,
}

fn packed(version: &str) -> &'static [u8] {
    let files = FILES.map(|name| format!("{name} {version}").into_bytes());
    let all: usize = files.iter().map(Vec::len).sum();
    let mut plain = (all as u64).to_le_bytes().to_vec();
    for data in files {
        plain.extend((data.len() as u64).to_le_bytes());
        plain.extend(data);
    }
    Vec::leak(zstd::encode_all(&plain[..], 1).unwrap())
}

impl Place {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("aegis-setup-{}-{count}", std::process::id());
        let home = std::env::temp_dir().join(&name);
        let desktop = home.join("Desktop");
        fs::create_dir_all(&desktop).unwrap();
        let setup = Setup {
            packed: packed("1"),
            registry: format!(r"Software\{name}"),
            program: home.join("Aegis"),
            data: home.join("Data"),
            temporary: home.join("Temp"),
            start_menu: home.join("Start"),
            desktop,
        };
        Self { setup, home }
    }

    fn icons(&self) -> [bool; 2] {
        [&self.setup.start_menu, &self.setup.desktop].map(|f| f.join(LINKS[0]).exists())
    }

    fn holds(&self, version: &str) -> bool {
        FILES.iter().all(|name| {
            fs::read_to_string(self.setup.program.join(name))
                .is_ok_and(|text| text == format!("{name} {version}"))
        })
    }

    fn has_value(&self, key: &str, name: &str) -> bool {
        let (key, name) = (HSTRING::from(self.setup.key(key)), HSTRING::from(name));
        // SAFETY: only asks whether the value is there.
        unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_ANY, None, None, None) }
            .is_ok()
    }

    /// Runs the window on a thread of its own. Its result comes when it is closed.
    fn window(&self, job: fn(&Setup) -> Job) -> (Shown, mpsc::Receiver<bool>) {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let caption = format!("Aegis test {} {count}", std::process::id());
        let (setup, name) = (self.setup.clone(), caption.clone());
        let (closed, result) = mpsc::channel();
        thread::spawn(move || {
            let mut job = job(&setup);
            job.caption = name;
            let _ = closed.send(window::show(job).unwrap());
        });
        (Shown::find(&caption), result)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        // SAFETY: the key belongs to this test.
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.setup.registry)) };
        let _ = fs::remove_dir_all(&self.home);
    }
}

/// A window seen from outside, as a user or a screen reader sees it.
struct Shown(HWND);

fn until<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = found() {
            return found;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "no {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

impl Shown {
    fn find(caption: &str) -> Self {
        let caption = HSTRING::from(caption);
        Self(until("window", || {
            // SAFETY: the strings outlive the calls.
            unsafe {
                FindWindowW(w!("AegisSetup"), PCWSTR(caption.as_ptr()))
                    .ok()
                    .filter(|w| IsWindowVisible(*w).as_bool())
            }
        }))
    }

    /// The part with this number, if it can be used now.
    fn part(&self, id: i32) -> Option<HWND> {
        // SAFETY: only asks.
        unsafe {
            GetDlgItem(Some(self.0), id)
                .ok()
                .filter(|p| IsWindowVisible(*p).as_bool() && IsWindowEnabled(*p).as_bool())
        }
    }

    fn label(&self, id: i32) -> String {
        let mut text = [0; 200];
        // SAFETY: the buffer outlives the call.
        let length = self
            .part(id)
            .map_or(0, |p| unsafe { GetWindowTextW(p, &mut text) });
        String::from_utf16_lossy(&text[..length as usize])
    }

    /// Everything that is written in it.
    fn texts(&self) -> String {
        let (mut all, mut part) = (Vec::new(), None);
        // SAFETY: goes through the parts of a window that is there.
        while let Ok(next) = unsafe { FindWindowExW(Some(self.0), part, None, None) } {
            let mut text = [0; 400];
            // SAFETY: the buffer outlives the call.
            let length = unsafe { GetWindowTextW(next, &mut text) };
            all.push(String::from_utf16_lossy(&text[..length as usize]));
            part = Some(next);
        }
        all.join(" | ")
    }

    fn click(&self, id: i32) {
        let part = self
            .part(id)
            .unwrap_or_else(|| panic!("part {id} cannot be used"));
        // SAFETY: a message without data.
        unsafe { SendMessageW(part, BM_CLICK, Some(WPARAM(0)), Some(LPARAM(0))) };
    }

    fn wait_for(&self, button: &str) {
        until(button, || (self.label(IDOK.0) == button).then_some(()));
    }
}

const GO_ON: Report = &|_| true;
const STOP: Report = &|news| !matches!(news, News::StillOpen);
const BOTH: Icons = Icons {
    start_menu: true,
    desktop: true,
};

#[test]
fn an_update_brings_back_nothing_the_user_removed() {
    let mut place = Place::new();
    assert_eq!(place.setup.usual_icons(), BOTH, "a new installation");
    assert!(place.setup.installed().is_none());
    place
        .setup
        .install(place.setup.usual_icons(), GO_ON)
        .unwrap();
    assert!(place.holds("1") && place.icons() == [true, true]);
    assert_eq!(place.setup.installed().as_deref(), Some(VERSION));

    fs::remove_file(place.setup.desktop.join(LINKS[0])).unwrap();
    place.setup.packed = packed("2");
    place
        .setup
        .install(place.setup.usual_icons(), GO_ON)
        .unwrap();
    assert!(place.holds("2"));
    assert_eq!(place.icons(), [true, false]);
}

#[test]
fn icons_of_other_programs_stay() {
    let place = Place::new();
    let mut other = place.setup.clone();
    other.program = place.home.join("Other");
    fs::create_dir_all(&other.program).unwrap();
    fs::write(other.program.join("aegis.exe"), "another product").unwrap();
    other.make_shortcut(&place.setup.desktop).unwrap();
    let foreign = place.setup.desktop.join(LINKS[0]);
    let before = fs::read(&foreign).unwrap();

    place.setup.install(BOTH, GO_ON).unwrap();
    let ours = place.setup.desktop.join(LINKS[1]);
    assert!(place.setup.is_ours(&ours) && !place.setup.is_ours(&foreign));
    assert!(place.setup.usual_icons().desktop);
    place.setup.uninstall(false, GO_ON).unwrap();
    assert!(!ours.exists() && !place.icons()[0]);
    assert_eq!(fs::read(&foreign).unwrap(), before);
}

#[test]
fn everything_is_listed_and_goes_again() {
    let place = Place::new();
    place.setup.install(BOTH, GO_ON).unwrap();
    let listed = [
        (ENTRY, "DisplayName"),
        (ENTRY, "EstimatedSize"),
        (ENTRY, "UninstallString"),
        (ENTRY, "QuietUninstallString"),
        (ENTRY, "URLInfoAbout"),
        (CLASS, "URL Protocol"),
        (REGISTERED, "Aegis"),
    ];
    for (key, name) in listed {
        assert!(place.has_value(key, name), "{name}");
    }
    fs::create_dir_all(&place.setup.data).unwrap();
    fs::write(place.setup.program.join("mine.txt"), "").unwrap();
    place.setup.uninstall(false, GO_ON).unwrap();
    for (key, name) in listed {
        assert!(!place.has_value(key, name), "{name} is left");
    }
    let left: Vec<_> = fs::read_dir(&place.setup.program).unwrap().collect();
    assert_eq!(left.len(), 1, "only Aegis' own files go");
    assert!(
        place.setup.data.exists(),
        "data goes only when the user says so"
    );
}

/// Holds the browser the way Windows holds a running program: nobody may write.
fn hold(place: &Place) -> File {
    OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(place.setup.program.join("aegis.exe"))
        .unwrap()
}

#[test]
fn nothing_changes_while_aegis_is_open() {
    let mut place = Place::new();
    place.setup.install(BOTH, GO_ON).unwrap();
    place.setup.packed = packed("2");
    let open = hold(&place);
    assert!(place.setup.install(BOTH, STOP).is_err());
    assert!(place.setup.uninstall(true, STOP).is_err());
    assert!(place.holds("1") && place.icons() == [true, true]);
    drop(open);

    // An update waits in its window, and goes on by itself. These files cannot start.
    let open = hold(&place);
    let (shown, result) = place.window(|setup| setup.install_window(true));
    until("offer to cancel", || shown.part(IDCANCEL.0));
    assert!(place.holds("1"));
    drop(open);
    shown.wait_for("Close");
    assert!(place.holds("2"), "{}", shown.texts());
    shown.click(IDOK.0);
    assert!(
        !result.recv().unwrap(),
        "a program that cannot start is told"
    );

    // Or it is cancelled, and nothing has changed.
    place.setup.packed = packed("3");
    let open = hold(&place);
    let (shown, result) = place.window(|setup| setup.install_window(true));
    until("offer to cancel", || shown.part(IDCANCEL.0));
    shown.click(IDCANCEL.0);
    assert!(result.recv().unwrap());
    drop(open);
    thread::sleep(Duration::from_secs(1));
    assert!(place.holds("2"));
}

#[test]
fn the_window_installs_what_is_ticked() {
    let place = Place::new();
    let (shown, result) = place.window(|setup| setup.install_window(false));
    shown.wait_for("Install");
    assert!(
        !place.setup.program.exists(),
        "nothing happens before the user agrees"
    );
    assert!(shown.label(window::FIRST_BOX).contains("Start menu"));
    assert!(shown.label(window::FIRST_BOX + 1).contains("desktop"));
    shown.click(window::FIRST_BOX + 1);
    shown.click(IDOK.0);
    shown.wait_for("Finish");
    assert!(place.holds("1"));
    assert_eq!(place.icons(), [true, false]);
    // Not to open Aegis, because these files are none.
    shown.click(window::FIRST_BOX);
    shown.click(IDOK.0);
    assert!(result.recv().unwrap());

    // Cancelled, and closed with the cross.
    for message in [None, Some(WM_CLOSE)] {
        let (shown, result) = place.window(|setup| setup.uninstall_window());
        shown.wait_for("Remove");
        match message {
            None => shown.click(IDCANCEL.0),
            // SAFETY: a message without data.
            Some(message) => unsafe {
                SendMessageW(shown.0, message, None, None);
            },
        }
        assert!(result.recv().unwrap() && place.holds("1"));
    }
}

#[test]
fn the_window_deletes_data_only_after_a_second_yes() {
    let place = Place::new();
    place.setup.install(BOTH, GO_ON).unwrap();
    fs::create_dir_all(&place.setup.data).unwrap();
    let (shown, result) = place.window(|setup| setup.uninstall_window());
    shown.wait_for("Remove");
    shown.click(window::FIRST_BOX);
    // The question keeps the window busy, so the click must not wait for it.
    let window = shown.0.0 as usize;
    let clicked = thread::spawn(move || Shown(HWND(window as *mut _)).click(IDOK.0));
    let answer = |id: i32| {
        until("question", || {
            // SAFETY: only looks for the question of this window and answers it.
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{GW_ENABLEDPOPUP, GetWindow};
                let asked = GetWindow(shown.0, GW_ENABLEDPOPUP).ok()?;
                let button = GetDlgItem(Some(asked), id).ok()?;
                SendMessageW(button, BM_CLICK, None, None);
                Some(())
            }
        });
    };
    answer(7);
    clicked.join().unwrap();
    assert!(
        place.holds("1") && place.setup.data.exists(),
        "No changes nothing"
    );

    let clicked = thread::spawn(move || Shown(HWND(window as *mut _)).click(IDOK.0));
    answer(6);
    clicked.join().unwrap();
    shown.wait_for("Close");
    shown.click(IDOK.0);
    assert!(result.recv().unwrap());
    assert!(!place.setup.data.exists() && !place.setup.program.exists());
    assert_eq!(place.icons(), [false, false]);
}

/// For looking by hand: `cargo test --release --bins -- --ignored look`.
#[test]
#[ignore = "waits for somebody to use the windows"]
fn look_at_the_windows() {
    let mut place = Place::new();
    if !PACKED.is_empty() {
        place.setup.packed = PACKED;
    }
    let (_, installed) = place.window(|setup| setup.install_window(false));
    assert!(installed.recv().unwrap());
    fs::create_dir_all(&place.setup.data).unwrap();
    let (_, removed) = place.window(|setup| setup.uninstall_window());
    assert!(removed.recv().unwrap());
}
