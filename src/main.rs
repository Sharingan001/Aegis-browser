use aegis::{config, install, launch};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "Usage:
  aegis install <firefox-folder>           Set up a dedicated copy of Firefox ESR
  aegis verify <firefox-folder>            Check that the setup was not changed
  aegis launch <preset> <firefox-folder>   Start the browser
  aegis gen-config [--check]               Rebuild or check aegis.cfg (run in the repository)";

fn run(args: &[&str]) -> Result<(), String> {
    match args {
        ["install", dir] => {
            let dir = Path::new(dir);
            install::check_version(dir)?;
            install::write_files(dir)?;
            println!("Installed and verified: {}", dir.display());
        }
        ["verify", dir] => {
            let dir = Path::new(dir);
            install::check_version(dir)?;
            install::verify_files(dir)?;
            println!("OK: {}", dir.display());
        }
        ["launch", name, dir] => {
            let preset = config::PRESETS
                .iter()
                .find(|p| p.name == *name)
                .ok_or_else(|| {
                    let names: Vec<_> = config::PRESETS.iter().map(|p| p.name).collect();
                    format!("unknown preset {name}; choose one of: {}", names.join(", "))
                })?;
            let dir = Path::new(dir);
            install::check_version(dir)?;
            let data = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?;
            let profile = PathBuf::from(data)
                .join("Aegis")
                .join("profiles")
                .join(preset.name);
            launch::start(preset, dir, &profile, |_| {})?.wait()?;
        }
        ["gen-config"] => {
            std::fs::write(config::CFG_PATH, config::generate(Path::new("."))?)
                .map_err(|e| format!("{}: {e}", config::CFG_PATH))?;
            println!("Wrote {}", config::CFG_PATH);
        }
        ["gen-config", "--check"] => {
            let current = std::fs::read_to_string(config::CFG_PATH)
                .map_err(|e| format!("{}: {e}", config::CFG_PATH))?;
            if current != config::generate(Path::new("."))? {
                return Err(format!(
                    "{} is out of date; run gen-config",
                    config::CFG_PATH
                ));
            }
            println!("OK: {} is up to date", config::CFG_PATH);
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args.iter().map(String::as_str).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
