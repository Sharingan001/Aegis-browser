//! Installs Aegis for one Windows account, without administrator rights, and removes it.
//!
//! `aegis-setup` asks and installs. `update` skips the first question, because the browser
//! asked it. `uninstall` removes. `quiet` shows nothing and never deletes the user's data.
#![windows_subsystem = "windows"]

mod files;

use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW, RegSetKeyValueW,
};
use windows::Win32::UI::Shell::{
    IShellLinkW, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDCANCEL, IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK,
    MB_OKCANCEL, MB_RETRYCANCEL, MB_YESNO, MESSAGEBOX_RESULT, MESSAGEBOX_STYLE, MessageBoxW,
};
use windows::core::{HSTRING, Interface};

use files::FILES;

const VERSION: &str = env!("AEGIS_VERSION");
static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/files.zst"));
/// Where Windows lists installed programs.
const ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Aegis";
/// What Aegis can open, for the list of browsers in the settings of Windows. The user
/// chooses there; Aegis never makes itself the default.
const CLASS: &str = r"Software\Classes\AegisURL";
const CLIENT: &str = r"Software\Clients\StartMenuInternet\Aegis";
const REGISTERED: &str = r"Software\RegisteredApplications";
/// Every sandboxed app may read the program's own files. The page sandbox has to load them.
const SANDBOXED_READ: &str = "*S-1-15-2-1:(OI)(CI)(RX)";

type Outcome = Result<(), Box<dyn Error>>;

struct Setup {
    quiet: bool,
    program: PathBuf,
    data: PathBuf,
    temporary: PathBuf,
    shortcut: PathBuf,
}

fn folder(variable: &str) -> Result<PathBuf, String> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(format!("{variable} is not set"))
}

fn message(text: &str, kind: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    // SAFETY: both strings outlive the call.
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from("Aegis"), kind) }
}

impl Setup {
    fn new(quiet: bool) -> Result<Self, String> {
        let local = folder("LOCALAPPDATA")?;
        Ok(Self {
            quiet,
            program: local.join("Programs").join("Aegis"),
            data: local.join("Aegis"),
            temporary: local.join("Temp"),
            shortcut: folder("APPDATA")?.join(r"Microsoft\Windows\Start Menu\Programs\Aegis.lnk"),
        })
    }

    /// Windows does not let anyone write to a program that is running.
    fn wait_until_closed(&self) -> io::Result<()> {
        loop {
            match OpenOptions::new()
                .write(true)
                .open(self.program.join("aegis.exe"))
            {
                Ok(_) => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(e) if self.quiet => return Err(e),
                Err(_) => {
                    let text = "Close all Aegis windows first, then choose Retry.";
                    if message(text, MB_RETRYCANCEL | MB_ICONINFORMATION) == IDCANCEL {
                        return Err(io::Error::other("Nothing was changed."));
                    }
                }
            }
        }
    }

    fn install(&self, update: bool) -> Outcome {
        let question = format!(
            "Install Aegis {VERSION} by Kavryn?\nCreated by Ishan Munday.\n\nThis is a preview. Nobody outside the project has reviewed its security yet, so do not use it for real banking.\n\nIt is installed for your Windows account only, in\n{}\nThe licenses are there too, in LICENSES.txt.",
            self.program.display()
        );
        if !self.quiet
            && !update
            && message(&question, MB_OKCANCEL | MB_ICONINFORMATION) == IDCANCEL
        {
            return Ok(());
        }
        // Everything is unpacked before anything is changed.
        let mut unpacked = zstd::Decoder::new(PACKED)?;
        let mut contents = Vec::new();
        for name in FILES {
            let mut size = [0; 8];
            unpacked.read_exact(&mut size)?;
            let mut data = vec![0; usize::try_from(u64::from_le_bytes(size))?];
            unpacked.read_exact(&mut data)?;
            contents.push((name, data));
        }
        self.wait_until_closed()?;
        fs::create_dir_all(&self.program)?;
        let icacls = folder("SystemRoot")?.join(r"System32\icacls.exe");
        let granted = Command::new(icacls)
            .arg(&self.program)
            .args(["/grant", SANDBOXED_READ, "/Q"])
            .output()?;
        if !granted.status.success() {
            return Err("The page sandbox could not be given access to the program.".into());
        }
        for (name, data) in &contents {
            fs::write(self.program.join(format!("{name}.new")), data)?;
        }
        for name in FILES {
            fs::rename(
                self.program.join(format!("{name}.new")),
                self.program.join(name),
            )?;
        }
        self.make_shortcut()?;
        self.register(contents.iter().map(|(_, data)| data.len()).sum())?;
        self.offer()?;
        if !self.quiet {
            Command::new(self.program.join("aegis.exe")).spawn()?;
        }
        Ok(())
    }

    fn make_shortcut(&self) -> Outcome {
        if let Some(folder) = self.shortcut.parent() {
            fs::create_dir_all(folder)?;
        }
        // SAFETY: COM is started on this thread first, and every string outlives its call.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(self.program.join("aegis.exe").as_path()))?;
            link.SetWorkingDirectory(&HSTRING::from(self.program.as_path()))?;
            link.SetIconLocation(&HSTRING::from(self.program.join("aegis.ico").as_path()), 0)?;
            link.cast::<IPersistFile>()?
                .Save(&HSTRING::from(self.shortcut.as_path()), true)?;
        }
        Ok(())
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
        ];
        let numbers = [
            ("NoModify", 1),
            ("NoRepair", 1),
            ("EstimatedSize", u32::try_from(size / 1024)?),
        ];
        for (name, text) in texts {
            set_text(ENTRY, name, &text)?;
        }
        for (name, number) in numbers {
            set(ENTRY, name, REG_DWORD.0, &number.to_le_bytes())?;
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
        let abilities = format!(r"{CLIENT}\Capabilities");
        let about = "A browser with separate windows for banking and other sites, by Kavryn.";
        for (key, name, text) in [
            (CLASS, "", "Aegis web address"),
            (CLASS, "URL Protocol", ""),
            (&format!(r"{CLASS}\DefaultIcon"), "", &icon),
            (
                &format!(r"{CLASS}\shell\open\command"),
                "",
                &format!("{run} link \"%1\""),
            ),
            (CLIENT, "", "Aegis"),
            (&format!(r"{CLIENT}\DefaultIcon"), "", &icon),
            (&format!(r"{CLIENT}\shell\open\command"), "", &run),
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
            (REGISTERED, "Aegis", &abilities),
        ] {
            set_text(key, name, text)?;
        }
        tell_windows();
        Ok(())
    }

    fn uninstall(&self) -> Outcome {
        let question = "Remove Aegis from this computer?";
        if !self.quiet && message(question, MB_OKCANCEL | MB_ICONINFORMATION) == IDCANCEL {
            return Ok(());
        }
        self.wait_until_closed()?;
        let question = format!(
            "Also delete everything Aegis saved: Cells, cookies, settings and audit logs?\n\nThis cannot be undone. Your downloaded files stay. If you choose No, the data stays in\n{}",
            self.data.display()
        );
        let wipe = !self.quiet
            && self.data.exists()
            && message(&question, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES;

        remove(&self.shortcut)?;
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
        let (list, name) = (HSTRING::from(REGISTERED), HSTRING::from("Aegis"));
        // SAFETY: the strings outlive the calls.
        let mut removed = vec![unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &list, &name) }];
        for key in [CLIENT, CLASS, ENTRY] {
            // SAFETY: as above.
            removed.push(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) });
        }
        for result in removed {
            if result != ERROR_FILE_NOT_FOUND {
                result.ok()?;
            }
        }
        tell_windows();
        if wipe {
            fs::remove_dir_all(&self.data)
                .map_err(|e| format!("Aegis is gone, but not all its data: {e}"))?;
        }
        if !self.quiet {
            message("Aegis was removed.", MB_OK | MB_ICONINFORMATION);
        }
        Ok(())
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

fn main() -> ExitCode {
    let has = |word: &str| std::env::args().skip(1).any(|a| a == word);
    let quiet = has("quiet");
    let result = Setup::new(quiet).map_err(Into::into).and_then(|setup| {
        if PACKED.is_empty() || has("uninstall") {
            setup.uninstall()
        } else {
            setup.install(has("update"))
        }
    });
    let Err(e) = result else {
        return ExitCode::SUCCESS;
    };
    eprintln!("aegis-setup: {e}");
    if !quiet {
        message(&format!("This did not work. {e}"), MB_OK | MB_ICONERROR);
    }
    ExitCode::FAILURE
}
