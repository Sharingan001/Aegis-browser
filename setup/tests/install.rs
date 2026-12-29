//! Installs and removes the real files, in folders of its own. Windows' list of installed
//! programs has one place for each user, so this stops if Aegis is installed already.
//! `AEGIS_FILES` must be set, or there is nothing to install.

use std::fs::{self, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const ENTRY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Aegis";

const CLASS: &str = r"HKCU\Software\Classes\AegisURL";
const CLIENT: &str = r"HKCU\Software\Clients\StartMenuInternet\Aegis";

fn listed() -> Option<String> {
    query(&[ENTRY])
}

fn query(what: &[&str]) -> Option<String> {
    let found = Command::new("reg")
        .arg("query")
        .args(what)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&found.stdout).into_owned();
    found.status.success().then_some(text)
}

fn run(program: &Path, home: &Path, argument: &str) -> Output {
    Command::new(program)
        .arg(argument)
        .env("LOCALAPPDATA", home.join("Local"))
        .env("APPDATA", home.join("Roaming"))
        .output()
        .unwrap()
}

#[test]
fn installs_refuses_while_running_and_removes() {
    let source = PathBuf::from(std::env::var_os("AEGIS_FILES").expect("AEGIS_FILES is set"));
    assert!(
        listed().is_none(),
        "Aegis is installed here; this test would break it"
    );
    let home = std::env::temp_dir().join(format!("aegis-setup-{}", std::process::id()));
    let program = home.join(r"Local\Programs\Aegis");
    let shortcut = home.join(r"Roaming\Microsoft\Windows\Start Menu\Programs\Aegis.lnk");
    // Windows says where the desktop is, so this one is real.
    let desktop = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "[Environment]::GetFolderPath('Desktop')",
        ])
        .output()
        .unwrap();
    let desktop = PathBuf::from(String::from_utf8(desktop.stdout).unwrap().trim());
    let icon = desktop.join("Aegis.lnk");
    assert!(desktop.is_absolute() && !icon.exists());
    let install = || run(Path::new(env!("CARGO_BIN_EXE_aegis-setup")), &home, "quiet");
    let same =
        |name: &str| fs::read(program.join(name)).unwrap() == fs::read(source.join(name)).unwrap();
    let names = || -> Vec<String> {
        fs::read_dir(&program)
            .unwrap()
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect()
    };

    let done = install();
    assert!(done.status.success(), "{done:?}");
    assert_eq!(names().len(), 9, "{:?}", names());
    assert!(names().iter().all(|n| same(n)));
    assert!(shortcut.exists() && icon.exists());
    let entry = listed().unwrap();
    assert!(
        [env!("AEGIS_VERSION"), "Kavryn", "uninstall.exe"]
            .iter()
            .all(|text| entry.contains(text)),
        "{entry}"
    );
    // Windows offers it as a browser, and gives it the address as one quoted argument.
    let class = query(&[CLASS, "/s"]).unwrap();
    let command = format!("\"{}\" link \"%1\"", program.join("aegis.exe").display());
    assert!(
        class.contains(&command) && class.contains("URL Protocol"),
        "{class}"
    );
    let client = query(&[CLIENT, "/s"]).unwrap();
    assert_eq!(client.matches("AegisURL").count(), 2, "{client}");
    let registered = [r"HKCU\Software\RegisteredApplications", "/v", "Aegis"];
    assert!(query(&registered).unwrap().contains(r"Aegis\Capabilities"));
    // The page sandbox needs this right to load the runtime.
    let found = Command::new("icacls")
        .arg(program.join("msvcp140.dll"))
        .args(["/findsid", "*S-1-15-2-1"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&found.stdout).contains("msvcp140.dll"));
    let help = run(&program.join("aegis.exe"), &home, "help");
    assert!(help.status.success() && String::from_utf8_lossy(&help.stdout).contains("Usage"));

    // Held the way Windows holds a running program: nobody may write.
    fs::write(program.join("LICENSES.txt"), "old").unwrap();
    let running = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(program.join("aegis.exe"))
        .unwrap();
    assert!(!install().status.success());
    assert_eq!(fs::read(program.join("LICENSES.txt")).unwrap(), b"old");
    drop(running);
    fs::remove_file(&icon).unwrap();
    assert!(install().status.success());
    assert!(
        shortcut.exists() && !icon.exists(),
        "a removed icon stays away"
    );
    assert!(same("LICENSES.txt"), "an update replaces the files");

    let data = home.join(r"Local\Aegis\browser\standard");
    fs::create_dir_all(&data).unwrap();
    fs::write(program.join("mine.txt"), "").unwrap();
    let gone = run(&program.join("uninstall.exe"), &home, "quiet");
    assert!(gone.status.success(), "{gone:?}");
    assert!(listed().is_none() && !shortcut.exists());
    assert!(query(&[CLASS]).is_none() && query(&[CLIENT]).is_none());
    assert!(query(&registered).is_none());
    assert_eq!(names(), ["mine.txt"], "only Aegis' own files go");
    assert!(data.exists(), "data goes only when the user says so");
    fs::remove_dir_all(home).unwrap();
}
