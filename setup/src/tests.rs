//! Installs, updates and removes small files in folders and a part of the registry of their
//! own, also through the window. They never touch an Aegis that is installed here.

use std::os::windows::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Registry::{RRF_RT_ANY, RegDeleteKeyValueW, RegGetValueW};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    BM_CLICK, CreateWindowExW, DispatchMessageW, FindWindowExW, FindWindowW, GW_ENABLEDPOPUP,
    GetDlgItem, GetMessageW, GetWindow, GetWindowTextW, IDCANCEL, IDNO, IDOK, IDYES, IsWindow,
    IsWindowVisible, MESSAGEBOX_RESULT, MSG, SendMessageW, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW,
    WS_VISIBLE,
};
use windows::core::{PCWSTR, w};

use super::window::BACK;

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

/// What the window said when it closed.
fn end_of(result: &mpsc::Receiver<bool>) -> bool {
    let end = result.recv_timeout(Duration::from_secs(20));
    end.expect("the window closes")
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

    /// The button that goes on, without the sign for the keyboard.
    fn next(&self) -> String {
        self.label(IDOK.0).replace('&', "")
    }

    fn wait_for(&self, button: &str) {
        until(button, || (self.next() == button).then_some(()));
    }

    fn tick(&self, choice: Choice) {
        self.click(window::FIRST_TICK + choice as i32);
    }

    /// Clicks, and answers the question that this brings.
    fn click_and_answer(&self, id: i32, answer: MESSAGEBOX_RESULT) {
        // The question keeps the window busy, so the click must not wait for it here.
        let window = self.0.0 as usize;
        let clicked = thread::spawn(move || Shown(HWND(window as *mut _)).click(id));
        until("question", || self.question());
        self.answer(answer, clicked);
    }

    /// The question that is on screen.
    fn question(&self) -> Option<HWND> {
        // SAFETY: only asks.
        unsafe { GetWindow(self.0, GW_ENABLEDPOPUP) }.ok()
    }

    /// Answers the question that `clicked` brought. Windows can lose such a click when another
    /// window comes to the front, so it is repeated.
    fn answer(&self, answer: MESSAGEBOX_RESULT, clicked: thread::JoinHandle<()>) {
        until("end of the question", || {
            // SAFETY: a message without data to a button of the question.
            unsafe {
                if let Some(question) = self.question()
                    && let Ok(button) = GetDlgItem(Some(question), answer.0)
                {
                    SendMessageW(button, BM_CLICK, None, None);
                }
            }
            clicked.is_finished().then_some(())
        });
        clicked.join().unwrap();
    }
}

const GO_ON: Report = &|_| true;
const STOP: Report = &|news| !matches!(news, News::StillOpen);

fn both() -> Choices {
    let none = Choices::default();
    none.with(Choice::StartMenu).with(Choice::Desktop)
}

#[test]
fn an_update_brings_back_nothing_the_user_removed() {
    let mut place = Place::new();
    assert_eq!(place.setup.usual_icons(), both(), "a new installation");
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

    place.setup.install(both(), GO_ON).unwrap();
    let ours = place.setup.desktop.join(LINKS[1]);
    assert!(place.setup.is_ours(&ours) && !place.setup.is_ours(&foreign));
    assert!(place.setup.usual_icons().has(Choice::Desktop));
    place.setup.uninstall(false, GO_ON).unwrap();
    assert!(!ours.exists() && !place.icons()[0]);
    assert_eq!(fs::read(&foreign).unwrap(), before);
}

#[test]
fn everything_is_listed_and_goes_again() {
    let place = Place::new();
    place.setup.install(both(), GO_ON).unwrap();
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
    place.setup.install(both(), GO_ON).unwrap();
    place.setup.packed = packed("2");
    let open = hold(&place);
    assert!(place.setup.install(both(), STOP).is_err());
    assert!(place.setup.uninstall(true, STOP).is_err());
    assert!(place.holds("1") && place.icons() == [true, true]);
    drop(open);

    // An update waits in its window, and goes on by itself. These files cannot start.
    let open = hold(&place);
    let (shown, result) = place.window(|setup| setup.install_window(true, false));
    until("wait", || {
        shown.texts().contains("Aegis is open.").then_some(())
    });
    assert_eq!(shown.next(), "Close Aegis");
    assert!(place.holds("1"));
    drop(open);
    shown.wait_for("Finish");
    assert!(place.holds("2"), "{}", shown.texts());
    assert!(shown.texts().contains("did not start"), "{}", shown.texts());
    shown.click(IDOK.0);
    assert!(!end_of(&result), "a program that cannot start is told");

    // Or it is cancelled, and nothing changes, also when Aegis closes during the question.
    place.setup.packed = packed("3");
    let open = hold(&place);
    let (shown, result) = place.window(|setup| setup.install_window(true, false));
    until("wait", || {
        shown.texts().contains("Aegis is open.").then_some(())
    });
    shown.click_and_answer(IDCANCEL.0, IDNO);
    let window = shown.0.0 as usize;
    let clicked = thread::spawn(move || Shown(HWND(window as *mut _)).click(IDCANCEL.0));
    until("question", || shown.question());
    drop(open);
    thread::sleep(Duration::from_secs(1));
    assert!(place.holds("2"), "nothing begins while the user is asked");
    shown.answer(IDYES, clicked);
    assert!(end_of(&result));
    thread::sleep(Duration::from_millis(600));
    assert!(place.holds("2") && place.icons() == [true, true]);
}

/// Plays Aegis for the test below: a copy of this program runs only this. With "hangs" in its
/// environment it has no window.
#[test]
#[ignore = "is started by the test below"]
fn stand_in() {
    let Some(data) = std::env::var_os("AEGIS_TEST_DATA").map(PathBuf::from) else {
        return;
    };
    let cell = std::env::var("AEGIS_TEST_CELL").unwrap();
    if cell == "hangs" {
        thread::sleep(Duration::from_secs(60));
    }
    // SAFETY: a plain window of Windows' own, which `WM_CLOSE` destroys. Strings outlive the calls.
    unsafe {
        let (style, title) = (WS_OVERLAPPEDWINDOW | WS_VISIBLE, HSTRING::from(&cell));
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            &title,
            style,
            0,
            0,
            300,
            200,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let mut message = MSG::default();
        while IsWindow(Some(window)).as_bool() && GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
    // As `update::open_again` in the browser.
    if data.join("update").join("closing").exists() {
        let list = data.join("update").join("closed");
        let mut list = OpenOptions::new()
            .append(true)
            .create(true)
            .open(list)
            .unwrap();
        list.write_all(format!("{cell}\n").as_bytes()).unwrap();
    }
}

/// Ends with the test, also if that fails.
struct StandIn(std::process::Child);

impl StandIn {
    fn runs(&mut self) -> bool {
        self.0.try_wait().unwrap().is_none()
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts the stand-in from where Aegis is installed.
fn start_stand_in(place: &Place, cell: &str) -> StandIn {
    let program = place.setup.program.join("aegis.exe");
    // One that runs already is the same file.
    let _ = fs::copy(std::env::current_exe().unwrap(), &program);
    let child = Command::new(program)
        .args(["--ignored", "--exact", "tests::stand_in"])
        .env("AEGIS_TEST_DATA", &place.setup.data)
        .env("AEGIS_TEST_CELL", cell)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(StandIn)
        .unwrap();
    if cell != "hangs" {
        until("stand-in", || {
            // SAFETY: only looks for a window.
            unsafe { FindWindowW(w!("STATIC"), &HSTRING::from(cell)) }.ok()
        });
    }
    child
}

/// Nobody has to look for open windows. Those of other programs stay, whatever their name.
#[test]
fn aegis_closes_only_when_the_user_agrees() {
    let mut place = Place::new();
    place.setup.install(both(), GO_ON).unwrap();
    place.setup.packed = packed("2");
    let id = std::process::id();
    let cells = [format!("standard+A{id}"), format!("standard+B{id}")];
    let other = Place::new();
    other.setup.install(both(), GO_ON).unwrap();
    let mut stays = start_stand_in(&other, &format!("standard+C{id}"));

    // By hand: the wizard offers it, and does nothing before the click.
    let mut open = cells.clone().map(|cell| start_stand_in(&place, &cell));
    let (shown, result) = place.window(|setup| setup.install_window(true, false));
    shown.wait_for("Close Aegis");
    thread::sleep(Duration::from_millis(700));
    assert!(open.iter_mut().all(StandIn::runs));
    assert!(!place.setup.word("closing").exists());
    shown.click(IDOK.0);
    shown.wait_for("Finish");
    assert!(place.holds("2"), "{}", shown.texts());
    let mut closed = place.setup.closed();
    // The files of this test cannot start, so nothing took the list.
    assert!(closed.is_empty(), "it was used: {closed:?}");
    shown.click(IDOK.0);
    end_of(&result);
    assert!(!open.iter_mut().any(StandIn::runs));

    // Agreed in the browser: without a click. They are told why, and are listed.
    place.setup.packed = packed("3");
    let start = Instant::now();
    let in_time: Report = &|_| start.elapsed() < Duration::from_secs(60);
    let mut open = cells.clone().map(|cell| start_stand_in(&place, &cell));
    place.setup.install(both(), in_time).unwrap();
    assert!(place.holds("3"));
    closed = place.setup.closed();
    closed.sort();
    assert_eq!(closed, cells);
    assert!(!place.setup.word("closing").exists());
    assert!(!open.iter_mut().any(StandIn::runs));

    // What hangs without a window is ended.
    let mut hangs = start_stand_in(&place, "hangs");
    place.setup.install(both(), in_time).unwrap();
    assert!(!hangs.runs() && place.holds("3"));

    assert!(stays.runs(), "another program");
}

#[test]
fn only_cells_are_opened_again() {
    let place = Place::new();
    assert!(place.setup.closed().is_empty());
    fs::create_dir_all(place.setup.data.join("update")).unwrap();
    let list = "standard\nstandard+My bank\n--sandboxed-pages\n\nstandard\n/x\n";
    fs::write(place.setup.word("closed"), list).unwrap();
    assert_eq!(place.setup.closed(), ["standard", "standard+My bank"]);
}

#[test]
fn the_wizard_installs_what_is_ticked() {
    let place = Place::new();
    let (shown, result) = place.window(|setup| setup.install_window(false, false));
    let says = |text: &str| assert!(shown.texts().contains(text), "{}", shown.texts());
    says("Welcome to the Aegis Setup Wizard");
    says("Nobody outside the project has reviewed the security");
    assert!(shown.part(BACK).is_none());
    shown.click(IDOK.0);

    says("License Agreement");
    assert!(shown.part(IDOK.0).is_none(), "the license comes first");
    shown.tick(Choice::Accept);
    shown.click(IDOK.0);

    says("Destination Folder");
    shown.tick(Choice::Desktop);
    shown.click(IDOK.0);
    assert_eq!(shown.next(), "Install");
    says("Start menu");
    // Back and forth, nothing is forgotten.
    shown.click(BACK);
    shown.click(BACK);
    assert!(
        shown.part(IDOK.0).is_some(),
        "the license is still accepted"
    );
    shown.click(IDOK.0);
    shown.click(IDOK.0);
    assert!(!shown.texts().contains("Start menu and desktop"));
    assert!(
        !place.setup.program.exists(),
        "nothing happens before Install"
    );
    shown.click(IDOK.0);

    shown.wait_for("Finish");
    says("Completed the Aegis Setup Wizard");
    assert!(shown.part(BACK).is_none() && shown.part(IDCANCEL.0).is_none());
    assert!(place.holds("1"));
    assert_eq!(place.icons(), [true, false]);
    // These files cannot be started.
    shown.tick(Choice::Launch);
    shown.click(IDOK.0);
    assert!(end_of(&result));
}

/// Whoever has an Aegis hears that it is replaced, also when Windows forgot its version.
#[test]
fn an_update_is_greeted_as_one() {
    let place = Place::new();
    let greets = |begin: &str| {
        let job = place.setup.install_window(false, false);
        let text = (job.questions)(0, job.choices).unwrap().text;
        assert!(text.starts_with(begin), "{text}");
    };
    greets("The Setup Wizard will install Aegis ");
    place.setup.install(both(), GO_ON).unwrap();
    greets(&format!(
        "The Setup Wizard will replace Aegis {VERSION} with version {VERSION}."
    ));
    let entry = HSTRING::from(place.setup.key(ENTRY));
    // SAFETY: the key belongs to this test, and the strings outlive the call.
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &entry, w!("DisplayVersion")) }
        .ok()
        .unwrap();
    greets("The Setup Wizard will replace the Aegis on your computer with version ");
}

#[test]
fn nothing_happens_without_a_yes() {
    let place = Place::new();
    place.setup.install(both(), GO_ON).unwrap();
    fs::create_dir_all(&place.setup.data).unwrap();
    let there = || place.holds("1") && place.setup.data.exists();
    let (shown, result) = place.window(|setup| setup.uninstall_window());
    shown.wait_for("Remove");
    shown.click_and_answer(IDCANCEL.0, IDNO);
    assert_eq!(shown.next(), "Remove", "the wizard is still there");
    // Deleting the data needs a second yes.
    shown.tick(Choice::Wipe);
    shown.click_and_answer(IDOK.0, IDNO);
    assert!(there() && shown.next() == "Remove");
    shown.click_and_answer(IDCANCEL.0, IDYES);
    assert!(end_of(&result) && there());

    let (shown, result) = place.window(|setup| setup.uninstall_window());
    shown.wait_for("Remove");
    shown.tick(Choice::Wipe);
    shown.click_and_answer(IDOK.0, IDYES);
    shown.wait_for("Finish");
    shown.click(IDOK.0);
    assert!(end_of(&result));
    assert!(!place.setup.data.exists() && !place.setup.program.exists());
    assert_eq!(place.icons(), [false, false]);
}

/// With a long name of the user, and at every scaling that Windows offers, up to 250 %.
#[test]
fn every_text_fits() {
    let mut place = Place::new();
    place.setup.install(both(), GO_ON).unwrap();
    fs::create_dir_all(&place.setup.data).unwrap();
    let mut pages = Vec::new();
    let installed = place.setup.install_window(false, false);
    let removed = place.setup.uninstall_window();
    place.setup.program = r"C:\Users\maximiliane.mustermann\AppData\Local\Programs\Aegis".into();
    let new = place.setup.install_window(false, false);
    for job in [&installed, &removed, &new] {
        for choices in [job.choices, job.choices.with(Choice::Wipe)] {
            pages.extend((0..).map_while(|number| (job.questions)(number, choices)));
            pages.extend((job.done)(choices));
        }
    }
    pages.extend(window::OPEN.map(|text| {
        let mut page = Page::inner("Updating Aegis", "", "&Next");
        page.parts = vec![Part::Text(window::WORDS, text.into())];
        page
    }));
    assert!(pages.len() > 20);
    for page in &pages {
        for dpi in [96, 120, 144, 168, 192, 216, 240] {
            assert_eq!(page.cut_off(dpi), [""; 0], "at {dpi} dots per inch");
        }
    }
}

#[test]
fn the_license_is_shown_whole() {
    let words = |text: &str| -> Vec<String> {
        text.split_whitespace()
            .filter(|word| !word.chars().all(|c| "*-=".contains(c)))
            .map(Into::into)
            .collect()
    };
    let shown = flowing(LICENSE);
    assert!(words(LICENSE).len() > 2000);
    assert_eq!(words(&shown), words(LICENSE));
    assert!(!shown.contains("**") && !shown.contains("---"));
}

/// Updates a real Aegis with two windows, in folders of its own. `LOCALAPPDATA` must name an empty
/// folder for tests, and `AEGIS_FILES` the files of Aegis when this is compiled.
#[test]
#[ignore = "opens windows of the real browser"]
fn a_real_update_opens_the_same_windows() {
    let address = std::env::var("AEGIS_TEST_ADDRESS").unwrap();
    let mut place = Place::new();
    let local = folder("LOCALAPPDATA").unwrap();
    assert!(fs::read_dir(&local).unwrap().next().is_none(), "not empty");
    place.setup.data = local.join("Aegis");
    place.setup.program = local.join("Programs").join("Aegis");
    place.setup.packed = PACKED;
    place.setup.install(both(), GO_ON).unwrap();
    let program = place.setup.program.join("aegis.exe");
    let titles = || -> Vec<String> {
        let windows = Closing::new(&program).windows();
        let titles = windows.into_iter().map(|window| {
            let mut text = [0; 200];
            // SAFETY: the buffer outlives the call.
            let length = unsafe { GetWindowTextW(window, &mut text) };
            String::from_utf16_lossy(&text[..length as usize])
        });
        let mut titles: Vec<_> = titles.filter(|title| !title.is_empty()).collect();
        titles.sort();
        titles
    };
    let shows = |page: &str| titles().iter().any(|title| title.contains(page));
    // Ended if this fails.
    let _open = [("standard", "first"), ("standard+Work", "second")].map(|(cell, page)| {
        let mut open = Command::new(&program);
        open.args([cell, &format!("{address}/{page}.html")]);
        let open = StandIn(open.spawn().unwrap());
        until(page, || shows(page).then_some(()));
        open
    });
    let before = titles();
    let start = Instant::now();
    let (_, result) = place.window(|setup| setup.install_window(true, true));
    assert!(result.recv().unwrap());
    println!("updated after {:?}", start.elapsed());
    until("both windows", || (titles() == before).then_some(()));
    println!("{before:?} are back after {:?}", start.elapsed());
    // Closed without an update, they are not kept.
    assert!(!place.setup.word("closing").exists());
    let mut closing = Closing::new(&program);
    until("end", || {
        closing.go_on();
        let opened = OpenOptions::new().write(true).open(&program);
        opened.is_ok().then_some(())
    });
}

/// For looking by hand: `cargo test --release --bins -- --ignored look`.
#[test]
#[ignore = "waits for somebody to use the windows"]
fn look_at_the_windows() {
    let mut place = Place::new();
    if !PACKED.is_empty() {
        place.setup.packed = PACKED;
    }
    let (_, installed) = place.window(|setup| setup.install_window(false, false));
    assert!(installed.recv().unwrap());
    fs::create_dir_all(&place.setup.data).unwrap();
    let (_, removed) = place.window(|setup| setup.uninstall_window());
    assert!(removed.recv().unwrap());
}
