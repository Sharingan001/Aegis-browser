//! Checks the presets in a real, headless Firefox.
//!
//! Set AEGIS_TEST_FIREFOX to a Firefox folder. It is copied, never modified.
//!   cargo test --test live_firefox -- --ignored --exact presets_apply_in_firefox
#![cfg(windows)]

use aegis::{config, install, launch};
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Firefox ESR takes the system-access flag; newer versions the variable.
fn headless(command: &mut Command) {
    command
        .args(["--headless", "--marionette", "--remote-allow-system-access"])
        .env("MOZ_REMOTE_ALLOW_SYSTEM_ACCESS", "1");
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn new_profile(work: &Path, name: &str) -> (PathBuf, u16) {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let profile = work.join(name);
    fs::create_dir_all(&profile).unwrap();
    fs::write(
        profile.join("user.js"),
        format!("user_pref(\"marionette.port\", {port});\n"),
    )
    .unwrap();
    (profile, port)
}

fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(
            start.elapsed() < Duration::from_secs(45),
            "timed out: {what}"
        );
        sleep(Duration::from_millis(200));
    }
}

struct Marionette(TcpStream);

impl Marionette {
    fn connect(port: u16) -> Self {
        let mut stream = None;
        wait_until("Firefox to start", || {
            stream = TcpStream::connect(("127.0.0.1", port)).ok();
            stream.is_some()
        });
        let mut client = Marionette(stream.unwrap());
        client
            .0
            .set_read_timeout(Some(Duration::from_secs(45)))
            .unwrap();
        client.read();
        client.call("WebDriver:NewSession", json!({})).unwrap();
        client
    }

    fn read(&mut self) -> Value {
        let (mut length, mut byte) = (0, [0]);
        loop {
            self.0.read_exact(&mut byte).unwrap();
            if byte[0] == b':' {
                break;
            }
            length = length * 10 + usize::from(byte[0] - b'0');
        }
        let mut body = vec![0; length];
        self.0.read_exact(&mut body).unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    fn call(&mut self, command: &str, params: Value) -> Result<Value, Value> {
        let body = json!([0, 1, command, params]).to_string();
        write!(self.0, "{}:{body}", body.len()).unwrap();
        let mut reply = self.read();
        if reply[2].is_null() {
            Ok(reply[3].take())
        } else {
            Err(reply[2].take())
        }
    }

    fn script(&mut self, context: &str, script: &str) -> Value {
        self.call("Marionette:SetContext", json!({ "value": context }))
            .unwrap();
        let result = self.call(
            "WebDriver:ExecuteScript",
            json!({ "script": script, "args": [] }),
        );
        result.unwrap()["value"].take()
    }

    fn tiers(&mut self) -> Value {
        self.script(
            "chrome",
            r#"return ["surface", "identity", "network"].map(a => [
                Services.prefs.getStringPref(`aegis.${a}.active_tier`, ""),
                Services.prefs.getBoolPref(`aegis.${a}.fail_closed`, true)])"#,
        )
    }

    /// [value, locked]
    fn pref(&mut self, name: &str) -> Value {
        self.script(
            "chrome",
            &format!(
                r#"const p = Services.prefs, n = "{name}";
                const get = {{ [p.PREF_BOOL]: "getBoolPref", [p.PREF_INT]: "getIntPref",
                               [p.PREF_STRING]: "getStringPref" }}[p.getPrefType(n)];
                return [get ? p[get](n) : null, p.prefIsLocked(n)]"#
            ),
        )
    }

    /// [typeof WebAssembly, timezone offset] as a page's own script sees them.
    fn page_view(&mut self) -> Vec<String> {
        let page = "data:text/html,<script>document.title = typeof WebAssembly %2B ' ' \
                    %2B new Date(2026, 0, 1).getTimezoneOffset()</script>";
        self.call("Marionette:SetContext", json!({ "value": "content" }))
            .unwrap();
        self.call("WebDriver:Navigate", json!({ "url": page }))
            .unwrap();
        let title = self.script("content", "return document.title");
        title
            .as_str()
            .unwrap()
            .split(' ')
            .map(String::from)
            .collect()
    }

    fn quit(mut self) {
        self.call("Marionette:Quit", json!({ "flags": ["eForceQuit"] }))
            .unwrap();
    }
}

fn preset(name: &str) -> &'static config::Preset {
    config::PRESETS.iter().find(|p| p.name == name).unwrap()
}

#[test]
#[ignore = "needs AEGIS_TEST_FIREFOX"]
fn presets_apply_in_firefox() {
    let source = std::env::var_os("AEGIS_TEST_FIREFOX").expect("set AEGIS_TEST_FIREFOX");
    let work = std::env::temp_dir().join(format!("aegis-live-{}", std::process::id()));
    let firefox = work.join("firefox");
    copy_dir(Path::new(&source), &firefox);
    install::write_files(&firefox).unwrap();

    // Standard: right tiers, encrypted DNS only, updates locked off.
    let (profile, port) = new_profile(&work, "standard");
    let browser = launch::start(preset("standard"), &firefox, &profile, headless).unwrap();
    let mut m = Marionette::connect(port);
    assert_eq!(
        m.tiers(),
        json!([["S1", false], ["I3", false], ["N1", false]])
    );
    assert_eq!(m.pref("network.trr.mode"), json!([3, true]));
    assert_eq!(
        m.pref("extensions.systemAddon.update.enabled"),
        json!([false, true])
    );
    assert_eq!(
        m.script("chrome", "return Services.policies.isAllowed('appUpdate')"),
        false
    );
    assert_eq!(m.page_view()[0], "object");
    let second = launch::start(preset("guarded"), &firefox, &work.join("second"), headless);
    assert!(second.err().unwrap().contains("in use"));
    m.quit();
    browser.wait().unwrap();

    // Guarded: HTTPS-only.
    let (profile, port) = new_profile(&work, "guarded");
    let browser = launch::start(preset("guarded"), &firefox, &profile, headless).unwrap();
    let mut m = Marionette::connect(port);
    assert_eq!(
        m.tiers(),
        json!([["S2", false], ["I3", false], ["N1", false]])
    );
    assert_eq!(m.pref("dom.security.https_only_mode"), json!([true, true]));
    m.quit();
    browser.wait().unwrap();

    // Strict: pages really lose WebAssembly, and the clock reports UTC.
    let (profile, port) = new_profile(&work, "strict");
    let browser = launch::start(preset("strict"), &firefox, &profile, headless).unwrap();
    let mut m = Marionette::connect(port);
    assert_eq!(
        m.tiers(),
        json!([["S3", false], ["I2", false], ["N1", false]])
    );
    assert_eq!(m.pref("javascript.options.ion"), json!([false, true]));
    assert_eq!(m.pref("privacy.resistFingerprinting"), json!([true, true]));
    assert_eq!(m.page_view(), ["undefined", "0"]);
    m.quit();
    browser.wait().unwrap();

    // Started without the launcher, Firefox must cut all network access.
    let (profile, port) = new_profile(&work, "no-launcher");
    let mut command = Command::new(firefox.join("firefox.exe"));
    command
        .args(["--wait-for-browser", "--no-remote", "--profile"])
        .arg(&profile);
    headless(&mut command);
    let mut child = command.spawn().unwrap();
    let mut m = Marionette::connect(port);
    assert_eq!(
        m.tiers(),
        json!([["S4", true], ["I4", true], ["NONE", true]])
    );
    assert_eq!(m.pref("network.proxy.type"), json!([1, true]));
    assert_eq!(
        m.pref("network.proxy.socks_port"),
        json!([launch::DEAD_PROXY_PORT, true])
    );
    m.call("Marionette:SetContext", json!({ "value": "content" }))
        .unwrap();
    assert!(
        m.call(
            "WebDriver:Navigate",
            json!({ "url": "http://example.com/" })
        )
        .is_err()
    );
    m.quit();
    child.wait().unwrap();

    // Killing the launcher must take the browser with it.
    let (profile, port) = new_profile(&work, "killed");
    let mut launcher = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "helper_launch_and_hang"])
        .env("AEGIS_HELPER", &profile)
        .env("AEGIS_HELPER_FIREFOX", &firefox)
        .spawn()
        .unwrap();
    wait_until("helper browser", || {
        TcpStream::connect(("127.0.0.1", port)).is_ok()
    });
    launcher.kill().unwrap();
    launcher.wait().unwrap();
    wait_until("browser to die with its launcher", || {
        TcpStream::connect(("127.0.0.1", port)).is_err()
    });

    // Windows can hold files for a moment after a process ends.
    wait_until("cleanup", || fs::remove_dir_all(&work).is_ok());
}

/// Not a test by itself: the process that the test above kills.
#[test]
#[ignore = "helper"]
fn helper_launch_and_hang() {
    let Some(profile) = std::env::var_os("AEGIS_HELPER") else {
        return;
    };
    let firefox = std::env::var_os("AEGIS_HELPER_FIREFOX").unwrap();
    let browser = launch::start(
        preset("standard"),
        Path::new(&firefox),
        Path::new(&profile),
        headless,
    );
    browser.unwrap().wait().unwrap();
}
