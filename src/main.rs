//! `aegis [preset] [address]` opens the browser. The default preset is Standard.

use std::error::Error;
use std::ffi::c_void;
use std::path::PathBuf;
use std::process::ExitCode;

use aegis::engine::parse_address;
use aegis::preset::{PRESETS, Preset};
use aegis::profile::Profile;
use aegis::{sandbox, window};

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

const TOR_WARNING: &str = "Research (Tor) hides your IP address from websites. It hides which websites you visit from your network.

It does not make you anonymous:
\u{2022} Websites may recognise this browser, because it does not look like other browsers yet.
\u{2022} A website you sign in to knows who you are.
\u{2022} Your network can see that you use Tor.
\u{2022} Files you download stay on this computer.

Open it?";

/// Asks before each start. Nothing connects until the user agrees.
fn accepts_tor_limits() -> bool {
    const YES_NO_WARNING_DEFAULT_NO: u32 = 0x4 | 0x30 | 0x100;
    const YES: i32 = 6;
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (text, title) = (wide(TOR_WARNING), wide("Aegis Research (Tor)"));
    // SAFETY: both strings end in zero and outlive the call.
    let answer = unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            YES_NO_WARNING_DEFAULT_NO,
        )
    };
    answer == YES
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
        println!("Usage: aegis [preset] [address]\n\nPresets:");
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
    let preset = Preset::startable(arguments.first().map_or("standard", String::as_str))?;
    let address = arguments.get(1).map_or("about:blank", String::as_str);
    let first = parse_address(address, false).ok_or(format!("'{address}' is not a web address"))?;
    if preset.uses_tor() && !accepts_tor_limits() {
        return Ok(());
    }
    let profile = Profile::open(
        &folder("LOCALAPPDATA")?
            .join("Aegis")
            .join("browser")
            .join(preset.name),
    )?;
    window::run(
        preset,
        profile,
        first,
        folder("USERPROFILE")?.join("Downloads"),
    )
}

fn main() -> ExitCode {
    if let Some(code) = sandbox::page_process(servo::run_content_process) {
        return code;
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aegis: {e}");
            ExitCode::FAILURE
        }
    }
}
