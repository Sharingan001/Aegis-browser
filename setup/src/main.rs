//! Installs Aegis for one Windows account, without administrator rights, and removes it.
//!
//! `aegis-setup` asks and installs. `update` skips the question, because the browser
//! asked it, and `close` says that it also asked whether Aegis may be closed. `uninstall`
//! removes. `quiet` shows nothing and never deletes the user's data.
#![windows_subsystem = "windows"]

mod files;
mod running;
#[cfg(test)]
mod tests;
mod window;

use std::error::Error;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::time::Duration;

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, IPersistFile, STGM_READ,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW,
    RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, IShellLinkW, KF_FLAG_DEFAULT, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
    SHChangeNotify, SHGetKnownFolderPath, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use windows::core::{HSTRING, Interface};

use files::FILES;
use running::Closing;
use window::{Choice, Choices, Job, News, Page, Part, Report, Task};

const VERSION: &str = env!("AEGIS_VERSION");
static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/files.zst"));
/// Where Windows lists installed programs. All these keys are below `Setup::registry`.
const ENTRY: &str = r"Microsoft\Windows\CurrentVersion\Uninstall\Aegis";
/// What Aegis can open, for the list of browsers in the settings of Windows. The user
/// chooses there; Aegis never makes itself the default.
const CLASS: &str = r"Classes\AegisURL";
const CLIENT: &str = r"Clients\StartMenuInternet\Aegis";
const REGISTERED: &str = "RegisteredApplications";
/// Every sandboxed app may read the program's own files. The page sandbox has to load them.
const SANDBOXED_READ: &str = "*S-1-15-2-1:(OI)(CI)(RX)";
/// The name of the icons. The second is used where another program has the first.
const LINKS: [&str; 2] = ["Aegis.lnk", "Aegis Browser.lnk"];
const HOME: &str = "https://github.com/Sharingan001/Aegis-browser";
/// How much is unpacked and written before the bar moves on.
const PART: usize = 1 << 20;
/// Keeps the black window of a helper program away.
const NO_WINDOW: u32 = 0x0800_0000;

type Failure = Box<dyn Error>;
type Outcome = Result<(), Failure>;

#[derive(Clone)]
struct Setup {
    packed: &'static [u8],
    /// Below the user's part of the registry. Tests have a place of their own.
    registry: String,
    program: PathBuf,
    data: PathBuf,
    temporary: PathBuf,
    start_menu: PathBuf,
    desktop: PathBuf,
}

const LICENSE: &str = include_str!("../../LICENSE");

fn folder(variable: &str) -> Result<PathBuf, String> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(format!("{variable} is not set"))
}

/// The desktop can be in another folder, such as one of OneDrive.
fn desktop() -> Result<PathBuf, String> {
    // SAFETY: Windows gives a string that ends with zero, and wants it back.
    unsafe {
        match SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) {
            Ok(path) => {
                let found = std::ffi::OsString::from_wide(path.as_wide());
                CoTaskMemFree(Some(path.0.cast()));
                Ok(found.into())
            }
            Err(_) => Ok(folder("USERPROFILE")?.join("Desktop")),
        }
    }
}

impl Setup {
    fn new() -> Result<Self, String> {
        let local = folder("LOCALAPPDATA")?;
        Ok(Self {
            packed: PACKED,
            registry: "Software".into(),
            program: local.join("Programs").join("Aegis"),
            data: local.join("Aegis"),
            temporary: local.join("Temp"),
            start_menu: folder("APPDATA")?.join(r"Microsoft\Windows\Start Menu\Programs"),
            desktop: desktop()?,
        })
    }

    fn key(&self, below: &str) -> String {
        format!(r"{}\{below}", self.registry)
    }

    /// Here Aegis and its installer leave word for each other (`src/update.rs`). Aegis empties
    /// the folder when it starts.
    fn word(&self, name: &str) -> PathBuf {
        self.data.join("update").join(name)
    }

    /// Tells the windows of Aegis that they close because of an update, so they keep their tabs.
    fn say_why(&self) {
        let word = self.word("closing");
        // Without it they close as they always do.
        let _ = fs::create_dir_all(self.data.join("update")).and_then(|()| fs::write(word, ""));
    }

    /// From here on, windows close as they always do.
    fn stop_closing(&self) {
        let _ = remove(&self.word("closing"));
        // Stays if there is more in it.
        let _ = fs::remove_dir(self.data.join("update"));
    }

    /// The Cells whose windows closed because of this update, each of them once.
    fn closed(&self) -> Vec<String> {
        let list = fs::read_to_string(self.word("closed")).unwrap_or_default();
        let mut cells: Vec<String> = Vec::new();
        // Anything else than a name would be an order to Aegis.
        for cell in list.lines().filter(|l| l.starts_with(char::is_alphabetic)) {
            if !cells.iter().any(|c| c == cell) {
                cells.push(cell.into());
            }
        }
        cells
    }

    /// Opens Aegis, with the windows that were open before.
    fn launch(&self) -> io::Result<()> {
        let mut cells = self.closed();
        let _ = remove(&self.word("closed"));
        if cells.is_empty() {
            cells.push("standard".into());
        }
        for cell in cells {
            Command::new(self.program.join("aegis.exe"))
                .arg(cell)
                .spawn()?;
        }
        Ok(())
    }

    /// Windows does not let anyone write to a program that is running.
    fn wait_until_closed(&self, report: Report) -> Outcome {
        // One that an earlier installer left would open the wrong windows.
        remove(&self.word("closed"))?;
        let done = self.close_and_wait(report);
        self.stop_closing();
        done
    }

    fn close_and_wait(&self, report: Report) -> Outcome {
        let program = self.program.join("aegis.exe");
        let mut closing = None;
        loop {
            let open = match OpenOptions::new().write(true).open(&program) {
                Ok(_) => false,
                Err(e) => e.kind() != io::ErrorKind::NotFound,
            };
            if !report(if open { News::StillOpen } else { News::Begin }) {
                return Err("Aegis is still open. Nothing was changed.".into());
            }
            if !open {
                return Ok(());
            }
            if report(News::MayClose) {
                let closing = closing.get_or_insert_with(|| {
                    self.say_why();
                    Closing::new(&program)
                });
                closing.go_on();
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    /// The version that is installed already.
    fn installed(&self) -> Option<String> {
        let mut text = [0_u16; 64];
        let mut size = size_of_val(&text) as u32;
        let (key, name) = (
            HSTRING::from(self.key(ENTRY)),
            HSTRING::from("DisplayVersion"),
        );
        // SAFETY: `size` is that of the buffer, and every string outlives the call.
        let found = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &key,
                &name,
                RRF_RT_REG_SZ,
                None,
                Some(text.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        found.ok().ok()?;
        let end = text.iter().position(|c| *c == 0)?;
        self.program
            .join("aegis.exe")
            .exists()
            .then(|| String::from_utf16_lossy(&text[..end]))
    }

    /// Without a question, a new installation gets both icons, and an update brings back
    /// nothing that the user removed.
    fn usual_icons(&self) -> Choices {
        let first = !self.program.join("aegis.exe").exists();
        let there = |folder: &Path| first || LINKS.iter().any(|n| self.is_ours(&folder.join(n)));
        let mut icons = Choices::default();
        for (folder, choice) in [
            (&self.start_menu, Choice::StartMenu),
            (&self.desktop, Choice::Desktop),
        ] {
            if there(folder) {
                icons = icons.with(choice);
            }
        }
        icons
    }

    /// How many bytes the files need.
    fn size(&self) -> io::Result<u64> {
        number(&mut zstd::Decoder::new(self.packed)?)
    }

    fn unpack(&self, report: Report) -> Result<Vec<(&'static str, Vec<u8>)>, Failure> {
        report(News::Doing(Task::Unpack));
        let mut packed = zstd::Decoder::new(self.packed)?;
        let all = number(&mut packed)?;
        let (mut contents, mut ready) = (Vec::new(), 0);
        for name in FILES {
            let mut data = vec![0; usize::try_from(number(&mut packed)?)?];
            for part in data.chunks_mut(PART) {
                packed.read_exact(part)?;
                ready += part.len() as u64;
                if !report(News::Percent((ready * 50 / all) as u32)) {
                    return Err("The installation was cancelled. Nothing was changed.".into());
                }
            }
            contents.push((name, data));
        }
        Ok(contents)
    }

    fn install(&self, icons: Choices, report: Report) -> Outcome {
        // Everything is unpacked before anything is changed.
        let contents = self.unpack(report)?;
        let size: usize = contents.iter().map(|(_, data)| data.len()).sum();
        self.wait_until_closed(report)?;
        fs::create_dir_all(&self.program)?;
        let icacls = folder("SystemRoot")?.join(r"System32\icacls.exe");
        let granted = Command::new(icacls)
            .arg(&self.program)
            .args(["/grant", SANDBOXED_READ, "/Q"])
            .creation_flags(NO_WINDOW)
            .output()?;
        if !granted.status.success() {
            return Err("The page sandbox could not be given access to the program.".into());
        }
        report(News::Doing(Task::Copy));
        let mut written = 0;
        for (name, data) in &contents {
            let mut file = File::create(self.program.join(format!("{name}.new")))?;
            for part in data.chunks(PART) {
                file.write_all(part)?;
                written += part.len();
                report(News::Percent((50 + written * 45 / size) as u32));
            }
        }
        for name in FILES {
            fs::rename(
                self.program.join(format!("{name}.new")),
                self.program.join(name),
            )?;
        }
        report(News::Doing(Task::Register));
        self.register(size)?;
        self.offer()?;
        report(News::Doing(Task::Shortcuts));
        // Last, because everything else has to work without them.
        for (folder, wanted) in [
            (&self.start_menu, Choice::StartMenu),
            (&self.desktop, Choice::Desktop),
        ] {
            if icons.has(wanted) {
                self.make_shortcut(folder)?;
            } else {
                self.remove_shortcuts(folder)?;
            }
        }
        report(News::Percent(100));
        Ok(())
    }

    fn make_shortcut(&self, folder: &Path) -> Outcome {
        fs::create_dir_all(folder)?;
        let links = LINKS.map(|name| folder.join(name));
        let link = links
            .iter()
            .find(|link| !link.exists() || self.is_ours(link))
            .ok_or(
                "Aegis is installed, but icons of other programs with its name are in the way.",
            )?;
        // SAFETY: every string outlives its call.
        unsafe {
            let made = shell_link()?;
            made.SetPath(&HSTRING::from(self.program.join("aegis.exe").as_path()))?;
            made.SetWorkingDirectory(&HSTRING::from(self.program.as_path()))?;
            made.SetIconLocation(&HSTRING::from(self.program.join("aegis.ico").as_path()), 0)?;
            made.SetDescription(&HSTRING::from("Browse with Aegis"))?;
            made.cast::<IPersistFile>()?
                .Save(&HSTRING::from(link.as_path()), true)?;
        }
        Ok(())
    }

    /// Icons that open something else stay, whatever their name.
    fn remove_shortcuts(&self, folder: &Path) -> io::Result<()> {
        LINKS
            .iter()
            .map(|name| folder.join(name))
            .filter(|link| self.is_ours(link))
            .try_for_each(|link| remove(&link))
    }

    fn is_ours(&self, link: &Path) -> bool {
        let read = || -> windows::core::Result<PathBuf> {
            let mut path = [0; 1024];
            // SAFETY: the buffer and the string outlive the calls.
            unsafe {
                let found = shell_link()?;
                found
                    .cast::<IPersistFile>()?
                    .Load(&HSTRING::from(link), STGM_READ)?;
                found.GetPath(&mut path, std::ptr::null_mut(), 0)?;
            }
            let end = path.iter().position(|c| *c == 0).unwrap_or(path.len());
            Ok(std::ffi::OsString::from_wide(&path[..end]).into())
        };
        let program = self.program.join("aegis.exe");
        link.exists()
            && read().is_ok_and(|opens| {
                match (fs::canonicalize(&opens), fs::canonicalize(&program)) {
                    (Ok(opens), Ok(program)) => opens == program,
                    // One of them is gone.
                    _ => opens.as_os_str().eq_ignore_ascii_case(&program),
                }
            })
    }

    /// Lists Aegis under "Installed apps".
    fn register(&self, size: usize) -> Outcome {
        let program = self.program.display();
        let texts = [
            ("DisplayName", "Aegis".to_owned()),
            ("DisplayVersion", VERSION.to_owned()),
            ("Publisher", "Kavryn".to_owned()),
            ("DisplayIcon", format!(r"{program}\aegis.ico")),
            ("InstallLocation", program.to_string()),
            ("UninstallString", format!("\"{program}\\uninstall.exe\"")),
            (
                "QuietUninstallString",
                format!("\"{program}\\uninstall.exe\" quiet"),
            ),
            ("URLInfoAbout", HOME.to_owned()),
            ("URLUpdateInfo", format!("{HOME}/releases")),
            ("HelpLink", format!("{HOME}#readme")),
        ];
        let numbers = [
            ("NoModify", 1),
            ("NoRepair", 1),
            ("EstimatedSize", u32::try_from(size / 1024)?),
        ];
        for (name, text) in texts {
            set_text(&self.key(ENTRY), name, &text)?;
        }
        for (name, number) in numbers {
            set(&self.key(ENTRY), name, REG_DWORD.0, &number.to_le_bytes())?;
        }
        Ok(())
    }

    /// Offers Aegis as a browser. Only web addresses, because it opens no local files.
    fn offer(&self) -> Outcome {
        let program = self.program.display();
        let (icon, run) = (
            format!(r"{program}\aegis.ico"),
            format!("\"{program}\\aegis.exe\""),
        );
        let (class, client) = (&self.key(CLASS), &self.key(CLIENT));
        let abilities = format!(r"{client}\Capabilities");
        let about = "A browser with separate windows for banking and other sites, by Kavryn.";
        for (key, name, text) in [
            (class, "", "Aegis web address"),
            (class, "URL Protocol", ""),
            (&format!(r"{class}\DefaultIcon"), "", &icon),
            (
                &format!(r"{class}\shell\open\command"),
                "",
                &format!("{run} link \"%1\""),
            ),
            (client, "", "Aegis"),
            (&format!(r"{client}\DefaultIcon"), "", &icon),
            (&format!(r"{client}\shell\open\command"), "", &run),
            (&abilities, "ApplicationName", "Aegis"),
            (&abilities, "ApplicationDescription", about),
            (&abilities, "ApplicationIcon", &icon),
            (
                &format!(r"{abilities}\StartMenu"),
                "StartMenuInternet",
                "Aegis",
            ),
            (&format!(r"{abilities}\URLAssociations"), "http", "AegisURL"),
            (
                &format!(r"{abilities}\URLAssociations"),
                "https",
                "AegisURL",
            ),
            // Last, because it makes Windows look at the others.
            (&self.key(REGISTERED), "Aegis", &abilities),
        ] {
            set_text(key, name, text)?;
        }
        tell_windows();
        Ok(())
    }

    fn uninstall(&self, wipe: bool, report: Report) -> Outcome {
        self.wait_until_closed(report)?;
        remove(&self.word("closed"))?;
        report(News::Doing(Task::Remove));
        self.remove_shortcuts(&self.start_menu)?;
        self.remove_shortcuts(&self.desktop)?;
        report(News::Percent(20));
        let running = std::env::current_exe()?;
        // In reverse, so that the browser goes first.
        for name in FILES.iter().rev() {
            let path = self.program.join(name);
            if path == running {
                // Windows can move a running program, but not delete it.
                fs::create_dir_all(&self.temporary)?;
                let name = format!("aegis-uninstalled-{}.exe", std::process::id());
                fs::rename(&path, self.temporary.join(name))?;
            } else {
                remove(&path)?;
            }
            remove(&self.program.join(format!("{name}.new")))?;
        }
        // Stays if it holds anything that Aegis did not put there.
        let _ = fs::remove_dir(&self.program);
        let (list, name) = (HSTRING::from(self.key(REGISTERED)), HSTRING::from("Aegis"));
        // SAFETY: the strings outlive the calls.
        let mut removed = vec![unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &list, &name) }];
        for key in [CLIENT, CLASS, ENTRY] {
            let key = HSTRING::from(self.key(key));
            // SAFETY: as above.
            removed.push(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &key) });
        }
        for result in removed {
            if result != ERROR_FILE_NOT_FOUND {
                result.ok()?;
            }
        }
        tell_windows();
        report(News::Percent(60));
        if wipe {
            report(News::Doing(Task::Data));
            fs::remove_dir_all(&self.data)
                .map_err(|e| format!("Aegis is gone, but not all its data: {e}"))?;
        }
        report(News::Percent(100));
        Ok(())
    }

    /// The wizard that installs. An update asks nothing and opens Aegis at the end. With
    /// `closes`, the user has agreed that Aegis is closed for it.
    fn install_window(&self, update: bool, closes: bool) -> Job {
        let setup = self.clone();
        let megabytes = self.size().unwrap_or(0).div_ceil(1_000_000);
        let place = self.program.display().to_string();
        let greeting = if self.program.join("aegis.exe").exists() {
            // Without its entry in Windows, its version is not known.
            let old = self.installed().map_or_else(
                || "the Aegis on your computer".into(),
                |old| format!("Aegis {old}"),
            );
            format!(
                "The Setup Wizard will replace {old} with version {VERSION}. Your Cells, bookmarks and settings stay."
            )
        } else {
            format!("The Setup Wizard will install Aegis {VERSION} on your computer.")
        };
        let questions = move |number: usize, choices: Choices| {
            let page = match number {
                0 => {
                    let text = format!(
                        "{greeting} Click Next to continue or Cancel to exit the Setup Wizard."
                    );
                    let mut page = Page::outer("Welcome to the Aegis Setup Wizard", text, "&Next");
                    page.parts = vec![Part::Text(
                        [135, 160, 220, 66],
                        "Nobody outside the project has reviewed the security of Aegis yet.\n\nAegis by Kavryn. Created by Ishan Munday.".into(),
                    )];
                    page
                }
                1 => {
                    let mut page = Page::inner(
                        "License Agreement",
                        "Aegis is free software. Please read its license.",
                        "&Next",
                    );
                    page.parts = vec![
                        Part::Scroll([20, 56, 330, 144], flowing(LICENSE)),
                        Part::Tick(
                            [20, 208, 330, 16],
                            Choice::Accept,
                            "I &accept the terms in the License Agreement",
                        ),
                    ];
                    page.needs = Some(Choice::Accept);
                    page
                }
                2 => {
                    let mut page = Page::inner(
                        "Destination Folder and Shortcuts",
                        "Choose the shortcuts that Setup creates.",
                        "&Next",
                    );
                    page.parts = vec![
                        Part::Text([20, 60, 330, 13], "Aegis is installed to:".into()),
                        Part::Field([20, 75, 330, 17], place.clone()),
                        Part::Text(
                            [20, 97, 330, 13],
                            format!(
                                "Space required: {megabytes} MB. Aegis is installed for your Windows account only."
                            ),
                        ),
                        Part::Text([20, 130, 330, 13], "Create shortcuts:".into()),
                        Part::Tick([30, 146, 320, 14], Choice::StartMenu, "In the &Start menu"),
                        Part::Tick([30, 163, 320, 14], Choice::Desktop, "On the &desktop"),
                    ];
                    page
                }
                3 => {
                    let chosen =
                        match (choices.has(Choice::StartMenu), choices.has(Choice::Desktop)) {
                            (true, true) => "Start menu and desktop",
                            (true, false) => "Start menu",
                            (false, true) => "Desktop",
                            (false, false) => "None",
                        };
                    let mut page = Page::inner("Ready to install Aegis", "", "&Install");
                    page.parts = vec![
                        Part::Text(
                            [25, 62, 320, 40],
                            "Click Install to begin the installation. Click Back to review or change any of your installation settings. Click Cancel to exit the wizard.".into(),
                        ),
                        Part::Text(
                            [25, 112, 320, 76],
                            format!("Destination folder:\n{place}\n\nShortcuts:\n{chosen}"),
                        ),
                    ];
                    page
                }
                _ => return None,
            };
            Some(page)
        };
        let after = self.clone();
        let mut choices = self.usual_icons().with(Choice::Launch);
        if !update {
            // The user sees both boxes and can untick them.
            choices = choices.with(Choice::StartMenu).with(Choice::Desktop);
        }
        Job {
            caption: "Aegis Setup".into(),
            choices,
            questions: Box::new(move |number, choices| {
                if update {
                    None
                } else {
                    questions(number, choices)
                }
            }),
            sure: None,
            closes,
            cancel: if update {
                "Are you sure you want to cancel the update of Aegis?"
            } else {
                "Are you sure you want to cancel the installation of Aegis?"
            },
            working: if update {
                [
                    "Updating Aegis",
                    "Please wait while the Setup Wizard updates Aegis.",
                ]
            } else {
                [
                    "Installing Aegis",
                    "Please wait while the Setup Wizard installs Aegis.",
                ]
            },
            work: Arc::new(move |choices, report| {
                setup.install(choices, report).map_err(|e| e.to_string())
            }),
            done: Box::new(move |_| {
                let mut page = Page::outer(
                    "Completed the Aegis Setup Wizard",
                    "Aegis was installed. Click the Finish button to exit the Setup Wizard.".into(),
                    "&Finish",
                );
                page.parts = vec![Part::Tick(
                    [135, 190, 220, 16],
                    Choice::Launch,
                    "&Launch Aegis",
                )];
                (!update).then_some(page)
            }),
            finish: Box::new(move |choices| {
                if choices.has(Choice::Launch) {
                    after
                        .launch()
                        .map_err(|e| format!("Aegis is installed, but did not start: {e}"))?;
                }
                Ok(())
            }),
        }
    }

    fn uninstall_window(&self) -> Job {
        let (setup, data) = (self.clone(), self.data.display().to_string());
        let kept = self.data.exists();
        Job {
            caption: "Aegis Setup".into(),
            choices: Choices::default(),
            questions: Box::new(move |number, _| {
                let mut page = Page::inner("Ready to remove Aegis", "", "&Remove");
                page.parts = vec![Part::Text(
                    [25, 62, 320, 28],
                    "Click Remove to remove Aegis from your computer. Click Cancel to exit the wizard.".into(),
                )];
                if kept {
                    page.parts.extend([
                        Part::Text(
                            [25, 100, 320, 54],
                            format!("Your Cells, bookmarks, cookies and settings stay in this folder, unless you tick the box below:\n{data}"),
                        ),
                        Part::Tick([25, 160, 320, 16], Choice::Wipe, "&Delete them too"),
                    ]);
                }
                (number == 0).then_some(page)
            }),
            sure: Some((
                Choice::Wipe,
                "Delete all Cells, bookmarks, cookies, settings and audit logs of Aegis?\n\nThis cannot be undone.".into(),
            )),
            closes: false,
            cancel: "Are you sure you want to cancel? Aegis stays on your computer.",
            working: ["Removing Aegis", "Please wait while the Setup Wizard removes Aegis."],
            work: Arc::new(move |choices, report| {
                let wipe = choices.has(Choice::Wipe);
                setup.uninstall(wipe, report).map_err(|e| e.to_string())
            }),
            done: Box::new(move |choices| {
                let kept = if kept && !choices.has(Choice::Wipe) {
                    " Your Cells, bookmarks, cookies and settings were kept."
                } else {
                    ""
                };
                Some(Page::outer(
                    "Completed the Aegis Setup Wizard",
                    format!("Aegis was removed.{kept} Click the Finish button to exit the Setup Wizard."),
                    "&Finish",
                ))
            }),
            finish: Box::new(|_| Ok(())),
        }
    }
}

/// The license for a window that breaks lines by itself: without the breaks and the lines of
/// signs in the file. No word is left out.
fn flowing(text: &str) -> String {
    let lines = text.lines().map(|line| line.trim_matches(['*', ' ']));
    let mut paragraphs = vec![String::new()];
    for line in lines {
        let drawn = line.chars().all(|c| "-=".contains(c));
        match paragraphs.last_mut() {
            Some(last) if !drawn => {
                if !last.is_empty() {
                    last.push(' ');
                }
                last.push_str(line);
            }
            Some(last) if !last.is_empty() => paragraphs.push(String::new()),
            _ => (),
        }
    }
    paragraphs.join("\r\n\r\n").trim_end().to_owned()
}

fn number(from: &mut impl Read) -> io::Result<u64> {
    let mut bytes = [0; 8];
    from.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

/// An empty shortcut.
fn shell_link() -> windows::core::Result<IShellLinkW> {
    // SAFETY: COM is started on this thread first. Starting it again changes nothing.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
    }
}

/// Says that the programs for web addresses changed.
fn tell_windows() {
    // SAFETY: this message needs no data.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

fn set_text(key: &str, name: &str, text: &str) -> windows::core::Result<()> {
    let wide: Vec<u8> = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    set(key, name, REG_SZ.0, &wide)
}

fn set(key: &str, name: &str, kind: u32, data: &[u8]) -> windows::core::Result<()> {
    // SAFETY: the length is that of the data.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            kind,
            Some(data.as_ptr().cast()),
            data.len() as u32,
        )
        .ok()
    }
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn run(quiet: bool, remove: bool, update: bool, closes: bool) -> Result<bool, Failure> {
    let setup = Setup::new()?;
    if quiet {
        let report = |news| !matches!(news, News::StillOpen);
        if remove {
            setup.uninstall(false, &report)?;
        } else {
            setup.install(setup.usual_icons(), &report)?;
        }
        return Ok(true);
    }
    let shown = window::show(if remove {
        setup.uninstall_window()
    } else {
        setup.install_window(update, closes)
    });
    // The work may still wait if it was cancelled.
    setup.stop_closing();
    Ok(shown?)
}

fn main() -> ExitCode {
    let has = |word: &str| std::env::args().skip(1).any(|a| a == word);
    let quiet = has("quiet");
    let removes = PACKED.is_empty() || has("uninstall");
    match run(quiet, removes, has("update"), has("close")) {
        Ok(true) => ExitCode::SUCCESS,
        // The window has shown why.
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("aegis-setup: {e}");
            if !quiet {
                let text = HSTRING::from(format!("This did not work. {e}"));
                let kind = MB_OK | MB_ICONERROR;
                // SAFETY: both strings outlive the call.
                unsafe { MessageBoxW(None, &text, &HSTRING::from("Aegis"), kind) };
            }
            ExitCode::FAILURE
        }
    }
}
