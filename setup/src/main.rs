//! Installs Aegis for one Windows account, without administrator rights, and removes it.
//!
//! `aegis-setup` asks and installs. `update` skips the question, because the browser
//! asked it. `uninstall` removes. `quiet` shows nothing and never deletes the user's data.
#![windows_subsystem = "windows"]

mod files;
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
use window::{Job, News, Page, Report};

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

/// Where the user wants an icon.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Icons {
    start_menu: bool,
    desktop: bool,
}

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

    /// Windows does not let anyone write to a program that is running.
    fn wait_until_closed(&self, report: Report) -> Outcome {
        let program = self.program.join("aegis.exe");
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
    fn usual_icons(&self) -> Icons {
        let first = !self.program.join("aegis.exe").exists();
        let there = |folder: &Path| first || LINKS.iter().any(|n| self.is_ours(&folder.join(n)));
        Icons {
            start_menu: there(&self.start_menu),
            desktop: there(&self.desktop),
        }
    }

    /// How many bytes the files need.
    fn size(&self) -> io::Result<u64> {
        number(&mut zstd::Decoder::new(self.packed)?)
    }

    fn unpack(&self, report: Report) -> Result<Vec<(&'static str, Vec<u8>)>, Failure> {
        let mut packed = zstd::Decoder::new(self.packed)?;
        let all = number(&mut packed)?;
        let (mut contents, mut ready) = (Vec::new(), 0);
        for name in FILES {
            let mut data = vec![0; usize::try_from(number(&mut packed)?)?];
            for part in data.chunks_mut(PART) {
                packed.read_exact(part)?;
                ready += part.len() as u64;
                report(News::Percent((ready * 50 / all) as u32));
            }
            contents.push((name, data));
        }
        Ok(contents)
    }

    fn install(&self, icons: Icons, report: Report) -> Outcome {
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
        self.register(size)?;
        self.offer()?;
        // Last, because everything else has to work without them.
        for (folder, wanted) in [
            (&self.start_menu, icons.start_menu),
            (&self.desktop, icons.desktop),
        ] {
            if wanted {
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
            fs::remove_dir_all(&self.data)
                .map_err(|e| format!("Aegis is gone, but not all its data: {e}"))?;
        }
        report(News::Percent(100));
        Ok(())
    }

    /// The window that installs. An update asks nothing and opens Aegis at the end.
    fn install_window(&self, update: bool) -> Job {
        let megabytes = self.size().unwrap_or(0).div_ceil(1_000_000);
        let place = self.program.display().to_string();
        let before = self.installed().map_or_else(
            || format!("It is installed for your Windows account only and needs {megabytes} MB."),
            |old| format!("It replaces version {old}. Your Cells, bookmarks and settings stay."),
        );
        let question = Page {
            title: format!("Install Aegis {VERSION}"),
            text: format!("{before}\nNobody outside the project has reviewed its security yet."),
            boxes: vec![
                ("Show Aegis in the Start menu", true),
                ("Put an icon on the desktop", true),
            ],
            button: "Install",
            sure: None,
        };
        let (setup, program) = (self.clone(), self.program.clone());
        Job {
            caption: "Aegis Setup".into(),
            about: format!("Version {VERSION} by Kavryn"),
            ask: (!update).then_some(question),
            working: if update {
                "Updating Aegis"
            } else {
                "Installing Aegis"
            },
            work: Arc::new(move |ticked, report| {
                let icons = match *ticked {
                    [start_menu, desktop] => Icons {
                        start_menu,
                        desktop,
                    },
                    _ => setup.usual_icons(),
                };
                setup.install(icons, report).map_err(|e| e.to_string())
            }),
            done: Box::new(move |ticked| {
                let text = match *ticked {
                    [true, true] => "You find it in the Start menu and on your desktop.".into(),
                    [true, false] => "You find it in the Start menu.".into(),
                    [false, true] => "You find it on your desktop.".into(),
                    _ => format!("You find it in\n{place}"),
                };
                (!update).then(|| Page {
                    title: "Aegis is ready".into(),
                    text,
                    boxes: vec![("Open Aegis now", true)],
                    button: "Finish",
                    sure: None,
                })
            }),
            finish: Box::new(move |ticked| {
                if ticked.first() != Some(&false) {
                    Command::new(program.join("aegis.exe"))
                        .spawn()
                        .map_err(|e| format!("Aegis is installed, but did not start: {e}"))?;
                }
                Ok(())
            }),
        }
    }

    fn uninstall_window(&self) -> Job {
        let data = self.data.display().to_string();
        let mut boxes = Vec::new();
        let mut text = "Your downloaded files stay.".to_owned();
        if self.data.exists() {
            boxes.push(("Also delete everything Aegis saved", false));
            text += &format!(
                " So do your Cells, bookmarks, cookies and settings, unless you tick the box. They are in\n{data}"
            );
        }
        let setup = self.clone();
        Job {
            caption: "Remove Aegis".into(),
            about: format!("Version {VERSION} by Kavryn"),
            ask: Some(Page {
                title: "Remove Aegis from this computer?".into(),
                text,
                boxes,
                button: "Remove",
                sure: Some("Delete all Cells, bookmarks, cookies, settings and audit logs of Aegis?\n\nThis cannot be undone.".into()),
            }),
            working: "Removing Aegis",
            work: Arc::new(move |ticked, report| {
                let wipe = ticked.first() == Some(&true);
                setup.uninstall(wipe, report).map_err(|e| e.to_string())
            }),
            done: Box::new(move |ticked| {
                Some(Page {
                    title: "Aegis was removed".into(),
                    text: match *ticked {
                        [true] => "Everything it saved is deleted.".into(),
                        [false] => format!("What it saved is still in\n{data}"),
                        _ => String::new(),
                    },
                    boxes: Vec::new(),
                    button: "Close",
                    sure: None,
                })
            }),
            finish: Box::new(|_| Ok(())),
        }
    }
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

fn run(quiet: bool, remove: bool, update: bool) -> Result<bool, Failure> {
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
    Ok(window::show(if remove {
        setup.uninstall_window()
    } else {
        setup.install_window(update)
    })?)
}

fn main() -> ExitCode {
    let has = |word: &str| std::env::args().skip(1).any(|a| a == word);
    let quiet = has("quiet");
    match run(quiet, PACKED.is_empty() || has("uninstall"), has("update")) {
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
