//! Starts Firefox with a preset and ties its lifetime to this process.
//!
//! Windows replacements for the Linux kernel features the Python launcher used:
//! - prctl(PR_SET_PDEATHSIG) -> a job object that kills its processes on close.
//! - ip_unprivileged_port_start -> Windows has no privileged ports, so the
//!   launcher owns the dead-proxy port itself while the browser runs.

use crate::config::Preset;
use crate::install;
use std::io;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::process::{Child, Command};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::thread::sleep;
use std::time::Duration;
use windows_sys::Win32::Networking::WinSock::*;
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Fail-closed configurations send all traffic to this loopback port.
pub const DEAD_PROXY_PORT: u16 = 9;

/// Holds 127.0.0.1:9 without listening, so connections to it are refused and
/// no other program can take it.
// shortcut: one Aegis instance at a time, share the port when presets must run together
struct PortHold(SOCKET);

impl PortHold {
    fn new() -> io::Result<Self> {
        // SAFETY: plain WinSock calls; every pointer refers to a live local.
        unsafe {
            let mut data: WSADATA = zeroed();
            let code = WSAStartup(0x0202, &mut data);
            if code != 0 {
                return Err(io::Error::from_raw_os_error(code));
            }
            let socket = WSASocketW(
                AF_INET as i32,
                SOCK_STREAM,
                IPPROTO_TCP,
                null(),
                0,
                WSA_FLAG_NO_HANDLE_INHERIT,
            );
            if socket == INVALID_SOCKET {
                return Err(io::Error::from_raw_os_error(WSAGetLastError()));
            }
            let hold = PortHold(socket);
            let on = 1i32;
            let mut address: SOCKADDR_IN = zeroed();
            address.sin_family = AF_INET;
            address.sin_port = DEAD_PROXY_PORT.to_be();
            address.sin_addr.S_un.S_addr = u32::from_ne_bytes([127, 0, 0, 1]);
            if setsockopt(
                socket,
                SOL_SOCKET,
                SO_EXCLUSIVEADDRUSE,
                (&raw const on).cast(),
                size_of::<i32>() as i32,
            ) != 0
                || bind(
                    socket,
                    (&raw const address).cast(),
                    size_of::<SOCKADDR_IN>() as i32,
                ) != 0
            {
                return Err(io::Error::from_raw_os_error(WSAGetLastError()));
            }
            Ok(hold)
        }
    }
}

impl Drop for PortHold {
    fn drop(&mut self) {
        // SAFETY: this value owns the socket.
        unsafe { closesocket(self.0) };
    }
}

/// Put this process in a kill-on-close job. Child processes join it
/// automatically, so the browser cannot outlive the launcher.
fn job() -> Result<isize, String> {
    // Never closed on purpose: closing it would end this process too.
    static JOB: OnceLock<Result<isize, String>> = OnceLock::new();
    JOB.get_or_init(|| {
        // SAFETY: plain Win32 calls; `limits` outlives the call that reads it.
        unsafe {
            let job = CreateJobObjectW(null(), null());
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if job.is_null()
                || SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) == 0
                || AssignProcessToJobObject(job, GetCurrentProcess()) == 0
            {
                return Err(format!("job object: {}", io::Error::last_os_error()));
            }
            Ok(job as isize)
        }
    })
    .clone()
}

fn processes_in_job(job: isize) -> io::Result<u32> {
    // SAFETY: `info` is a live local of the size passed.
    unsafe {
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = zeroed();
        if QueryInformationJobObject(
            job as _,
            JobObjectBasicAccountingInformation,
            (&raw mut info).cast(),
            size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
            null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(info.ActiveProcesses)
    }
}

pub struct Browser {
    child: Child,
    job: isize,
    _port: PortHold,
}

impl Browser {
    /// Wait until every browser process has exited, including one that
    /// Firefox started to replace itself.
    pub fn wait(mut self) -> Result<(), String> {
        self.child.wait().map_err(|e| e.to_string())?;
        while processes_in_job(self.job).map_err(|e| e.to_string())? > 1 {
            sleep(Duration::from_millis(250));
        }
        Ok(())
    }
}

/// Start `preset`. Refuses if the installed configuration was changed, the
/// dead-proxy port is taken, or the browser could outlive this process.
/// customize runs last; tests use it to add remote control.
pub fn start(
    preset: &Preset,
    firefox: &Path,
    profile: &Path,
    customize: impl FnOnce(&mut Command),
) -> Result<Browser, String> {
    if let Some(reason) = preset.blocked {
        return Err(format!("preset {} is not available: {reason}", preset.name));
    }
    install::verify_files(firefox)?;
    let port = PortHold::new().map_err(|e| {
        format!("port {DEAD_PROXY_PORT} is in use (is Aegis already running?): {e}")
    })?;
    let job = job()?;
    std::fs::create_dir_all(profile).map_err(|e| format!("{}: {e}", profile.display()))?;

    let mut command = Command::new(firefox.join("firefox.exe"));
    command
        .args(["--wait-for-browser", "--no-remote", "--profile"])
        .arg(profile)
        .env("AEGIS_SURFACE_TIER", preset.surface)
        .env("AEGIS_IDENTITY_TIER", preset.identity)
        .env("AEGIS_NETWORK_TIER", preset.network)
        // Inherited values of these could weaken the preset.
        .env_remove("AEGIS_PERMISSIVE_COMBINATIONS")
        .env_remove("AEGIS_ALLOW_NON_CANONICAL")
        .env_remove("AEGIS_TOR_SOCKS_PORT")
        // Remote control of the browser is for tests only.
        .env_remove("MOZ_MARIONETTE")
        .env_remove("MOZ_REMOTE_ALLOW_SYSTEM_ACCESS")
        // All launchable presets need live revocation and blocklist updates (D-022).
        .env_remove("MOZ_REMOTE_SETTINGS_DEVTOOLS");
    customize(&mut command);
    let child = command
        .spawn()
        .map_err(|e| format!("could not start Firefox: {e}"))?;
    Ok(Browser {
        child,
        job,
        _port: port,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PRESETS;
    use std::net::{TcpListener, TcpStream};

    #[test]
    fn dead_proxy_port_is_held_and_refuses_connections() {
        let hold = PortHold::new().unwrap();
        assert!(TcpListener::bind(("127.0.0.1", DEAD_PROXY_PORT)).is_err());
        assert!(PortHold::new().is_err());
        assert!(TcpStream::connect(("127.0.0.1", DEAD_PROXY_PORT)).is_err());
        drop(hold);
        PortHold::new().unwrap();
    }

    #[test]
    fn unfinished_presets_are_refused() {
        for preset in PRESETS.iter().filter(|p| p.blocked.is_some()) {
            let error = start(preset, Path::new("missing"), Path::new("missing"), |_| {}).err();
            assert!(error.unwrap().contains("not available"), "{}", preset.name);
        }
    }
}
