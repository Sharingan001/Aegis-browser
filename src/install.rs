//! Puts the Aegis configuration into a dedicated Firefox ESR folder and checks it.
//! Ported from tools/provision_aegis.py and tools/setup_fastpath_profile.sh.

use std::fs;
use std::path::Path;

const PINNED_VERSION: &str = include_str!("../upstream/VERSION");

const FILES: [(&str, &[u8]); 3] = [
    (
        "distribution/policies.json",
        include_bytes!("../config/policy/policies.json"),
    ),
    (
        "defaults/pref/autoconfig.js",
        include_bytes!("../config/autoconfig/autoconfig.js"),
    ),
    (
        "aegis.cfg",
        include_bytes!("../config/autoconfig/aegis.cfg"),
    ),
];

/// Refuse any Firefox other than the pinned ESR.
pub fn check_version(firefox: &Path) -> Result<(), String> {
    let path = firefox.join("application.ini");
    let ini = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let found = ini
        .lines()
        .find_map(|line| line.strip_prefix("Version="))
        .ok_or_else(|| format!("{} has no Version", path.display()))?
        .trim();
    let pinned = PINNED_VERSION.trim();
    if found.trim_end_matches("esr") != pinned.trim_end_matches("esr") {
        return Err(format!(
            "Firefox {found} found, but Aegis requires {pinned}"
        ));
    }
    Ok(())
}

/// Write the configuration built into this program into the Firefox folder.
pub fn write_files(firefox: &Path) -> Result<(), String> {
    if !firefox.join("firefox.exe").is_file() {
        return Err(format!("no firefox.exe in {}", firefox.display()));
    }
    for (name, bytes) in FILES {
        let path = firefox.join(name);
        fs::create_dir_all(path.parent().unwrap())
            .and_then(|()| fs::write(&path, bytes))
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    verify_files(firefox)
}

/// Every installed file must match the copy built into this program.
pub fn verify_files(firefox: &Path) -> Result<(), String> {
    for (name, bytes) in FILES {
        let path = firefox.join(name);
        let found = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if found != bytes {
            return Err(format!("{} was changed; run install again", path.display()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installs_verifies_and_detects_changes() {
        let dir = std::env::temp_dir().join(format!("aegis-install-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert!(
            write_files(&dir).is_err(),
            "a folder without Firefox must be refused"
        );

        fs::write(dir.join("firefox.exe"), "").unwrap();
        write_files(&dir).unwrap();
        fs::write(dir.join("aegis.cfg"), "// changed").unwrap();
        assert!(verify_files(&dir).unwrap_err().contains("was changed"));
        fs::remove_file(dir.join("aegis.cfg")).unwrap();
        assert!(verify_files(&dir).is_err());

        assert!(
            check_version(&dir).is_err(),
            "a missing version must be refused"
        );
        fs::write(dir.join("application.ini"), "[App]\nVersion=1.0\n").unwrap();
        assert!(check_version(&dir).is_err());
        let pinned = PINNED_VERSION.trim().trim_end_matches("esr");
        fs::write(
            dir.join("application.ini"),
            format!("[App]\r\nVersion={pinned}\r\n"),
        )
        .unwrap();
        check_version(&dir).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
