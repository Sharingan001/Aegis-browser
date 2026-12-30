//! `aegis [preset or Cell] [address]` opens the browser. The default is Standard.
//! `aegis link <address>` is what Windows runs for a link in another program.
// Otherwise Windows opens a console beside every window.
#![windows_subsystem = "windows"]

use std::error::Error;
use std::ffi::c_void;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use aegis::address::parse_address;
use aegis::cell::{self, Cell, Kind};
use aegis::handoff::{self, Outcome};
use aegis::preset::PRESETS;
use aegis::{sandbox, update, window};
use url::Url;

fn folder(variable: &str) -> Result<PathBuf, String> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .ok_or(format!("{variable} is not set"))
}

// Declared here because the feature of `windows-sys` that has it would rebuild the engine.
#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(owner: *mut c_void, text: *const u16, title: *const u16, kind: u32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn AttachConsole(process: u32) -> i32;
}

const TOR_WARNING: &str = "Research (Tor) hides your IP address from websites. It hides which websites you visit from your network.

It does not make you anonymous:
\u{2022} Websites may recognise this browser, because few people use it. It hides the screen, fonts, time zone and language.
\u{2022} A website you sign in to knows who you are.
\u{2022} Your network can see that you use Tor.
\u{2022} Files you download stay on this computer.

Open it?";

/// Shows a message box and returns the number of the button that closed it.
fn message(text: &str, title: &str, kind: u32) -> i32 {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (text, title) = (wide(text), wide(title));
    // SAFETY: both strings end in zero and outlive the call.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), kind) }
}

/// Asks before each start. Nothing connects until the user agrees.
fn accepts_tor_limits() -> bool {
    const YES_NO_WARNING_DEFAULT_NO: u32 = 0x4 | 0x30 | 0x100;
    const YES: i32 = 6;
    message(
        TOR_WARNING,
        "Aegis Research (Tor)",
        YES_NO_WARNING_DEFAULT_NO,
    ) == YES
}

/// Opens `url` in the Standard window, which `program` starts if there is none.
fn open_link(base: &Path, url: &Url, program: Option<&Path>) -> Result<(), Box<dyn Error>> {
    let standard = Cell::parse("standard")?;
    std::fs::create_dir_all(base)?;
    let dir = base.join(standard.id());
    match handoff::send_link(&dir, &standard, url, program) {
        Outcome::Accepted => Ok(()),
        Outcome::Refused(why) => Err(format!("The link was not opened. {}", why.message()).into()),
        Outcome::NotSent(why) | Outcome::Unknown(why) => {
            Err(format!("The Standard window did not open the link: {why}.").into())
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    // The first would send host names to other addresses, and the second switches
    // off the relay that encrypts DNS, so stray values must not reach the engine.
    for variable in ["HOST_FILE", "REQUEST_METHOD"] {
        // SAFETY: no other thread exists yet.
        unsafe { std::env::remove_var(variable) };
    }

    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if matches!(
        arguments.first().map(String::as_str),
        Some("help" | "--help" | "-h")
    ) {
        println!(
            "Usage: aegis [preset] [address]\n       aegis \"preset+Cell name\" [address]\n       aegis preset~ [address]    (a disposable Cell)\n\nPresets:"
        );
        for preset in PRESETS {
            println!(
                "  {:18}{}",
                preset.name,
                preset
                    .blocked
                    .map_or("ready".into(), |b| format!("not ready: {b}"))
            );
        }
        return Ok(());
    }
    let base = folder("LOCALAPPDATA")?.join("Aegis").join("browser");
    if arguments.first().is_some_and(|a| a == "link") {
        // The address comes from another program, so it may be anything.
        let [_, address] = arguments.as_slice() else {
            return Err("The link was not opened, because it is not one address.".into());
        };
        let url = Url::parse(address).map_err(|_| "The link is not a valid address.")?;
        return open_link(&base, &url, Some(&std::env::current_exe()?));
    }
    let cell = Cell::parse(arguments.first().map_or("standard", String::as_str))?;
    let address = arguments.get(1).map_or("about:blank", String::as_str);
    let first = parse_address(address, None).ok_or(format!("'{address}' is not a web address"))?;
    if cell.preset.uses_tor() && !accepts_tor_limits() {
        return Ok(());
    }
    cell::remove_leftovers(&base);
    // Fails while an installer is still running. The next start tries again.
    let _ = std::fs::remove_dir_all(update::folder(&base));
    let cell = cell::as_spelled(cell, &base);
    let profile = match cell.open(&base) {
        // Starting Aegis again brings its window to the front, with a new tab.
        Err(e) if e.kind() == ErrorKind::ResourceBusy && cell.id() == "standard" => {
            return open_link(&base, &first, None);
        }
        opened => opened.map_err(|e| format!("{} could not be opened: {e}", cell.label()))?,
    };
    let mut downloads = folder("USERPROFILE")?.join("Downloads");
    if matches!(cell.kind, Kind::Named(_)) {
        downloads.push(format!("Aegis {}", cell.label()));
    }
    window::run(cell, profile, first, downloads)
}

fn main() -> ExitCode {
    if let Some(code) = sandbox::page_process(servo::run_content_process) {
        return code;
    }
    const PARENT: u32 = u32::MAX;
    // SAFETY: no pointers. Shows messages in the console Aegis was started from, if any.
    unsafe { AttachConsole(PARENT) };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aegis: {e}");
            // A window opened from another one has nowhere else to say this.
            const ERROR: u32 = 0x10;
            message(&e.to_string(), "Aegis", ERROR);
            ExitCode::FAILURE
        }
    }
}
