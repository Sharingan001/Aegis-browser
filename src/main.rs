//! `aegis [preset] [address]` opens the browser. The default preset is Standard.

use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;

use aegis::engine::parse_address;
use aegis::preset::{PRESETS, Preset};
use aegis::profile::Profile;
use aegis::window;

fn folder(variable: &str) -> Result<PathBuf, String> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .ok_or(format!("{variable} is not set"))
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
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aegis: {e}");
            ExitCode::FAILURE
        }
    }
}
