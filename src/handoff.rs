//! Hand-off: opening an address in the window of another preset or Cell.
//!
//! Each window is a process of its own and listens on a named pipe that only
//! this Windows user can open. Both ends check that the other one is the same
//! Aegis program, and both apply [`check`]; neither trusts the other's answer.
//! See `docs/protocols/handoff-v2.md`.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use url::{Host, Url};
use windows_sys::Win32::Foundation::{
    ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::{
    ACL, ACL_REVISION, AddAccessAllowedAce, GetLengthSid, GetTokenInformation, InitializeAcl,
    InitializeSecurityDescriptor, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR,
    SetSecurityDescriptorDacl, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ALL_ACCESS, FILE_FLAG_FIRST_PIPE_INSTANCE, FlushFileBuffers, PIPE_ACCESS_DUPLEX,
    SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};

use crate::cell::Cell;

/// Stands in place of the sending window for a link of another program.
const LINK: &str = "link";
const VERSION: u64 = 2;
const MAX_FRAME: usize = 65_536;
const MAX_CLIENTS: u32 = 8;
/// How long a window that was just started may take to listen.
const START_TIME: Duration = Duration::from_secs(30);
const ANSWER_TIME: Duration = Duration::from_secs(10);

/// Why a hand-off was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Refusal {
    Address,
    Scheme,
    Credentials,
    PrivateAddress,
    Onion,
    Direction,
    Banking,
    WrongWindow,
    Unavailable,
}

impl Refusal {
    pub fn code(self) -> &'static str {
        match self {
            Self::Address => "address",
            Self::Scheme => "scheme",
            Self::Credentials => "credentials",
            Self::PrivateAddress => "private-address",
            Self::Onion => "onion",
            Self::Direction => "direction",
            Self::Banking => "banking",
            Self::WrongWindow => "wrong-window",
            Self::Unavailable => "unavailable",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Address => "The address is not valid.",
            Self::Scheme => "Only http and https addresses can be handed over.",
            Self::Credentials => "The address contains a user name or password.",
            Self::PrivateAddress => {
                "The address is on this computer or a private network, so it stays in this window."
            }
            Self::Onion => "Onion addresses open only in Research (Tor). Type the address there.",
            Self::Direction => {
                "A page can only go to another Cell of the same preset or to a stricter preset, and never from Tor to a window without it."
            }
            Self::Banking => {
                "Banking takes no links from other windows. Type your bank's address there."
            }
            Self::WrongWindow => "The other window is a different preset or Cell.",
            Self::Unavailable => "The other window could not take the page.",
        }
    }
}

/// The rules, applied by the sender and again by the receiver.
pub fn check(from: &Cell, to: &Cell, url: &Url) -> Result<(), Refusal> {
    if to.preset.is_banking() {
        return Err(Refusal::Banking);
    }
    let other_cell = to.preset == from.preset && to != from;
    if !(other_cell || to.preset.surface > from.preset.surface)
        || (from.preset.uses_tor() && !to.preset.uses_tor())
    {
        return Err(Refusal::Direction);
    }
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Refusal::Scheme);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Refusal::Credentials);
    }
    match url.host() {
        None => Err(Refusal::Address),
        Some(Host::Ipv4(ip)) if private_v4(ip) => Err(Refusal::PrivateAddress),
        Some(Host::Ipv6(ip)) if private_v6(ip) => Err(Refusal::PrivateAddress),
        Some(Host::Domain(name)) if private_name(name) => Err(Refusal::PrivateAddress),
        // These presets would ask an ordinary name server for it.
        Some(Host::Domain(name)) if ends_with_label(name, "onion") => Err(Refusal::Onion),
        Some(_) => Ok(()),
    }
}

/// The rules for a link that the user opened in another program. Only the main Standard
/// window takes them, so none gets into Banking or a Cell unasked. Local addresses are
/// fine, because no page chose to go there. `about:blank` asks for a new tab.
pub fn check_link(to: &Cell, url: &Url) -> Result<(), Refusal> {
    if to.preset.is_banking() {
        return Err(Refusal::Banking);
    }
    if to.id() != "standard" {
        return Err(Refusal::Direction);
    }
    if url.as_str() == "about:blank" {
        return Ok(());
    }
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Refusal::Scheme);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Refusal::Credentials);
    }
    match url.host() {
        Some(Host::Domain(name)) if ends_with_label(name, "onion") => Err(Refusal::Onion),
        _ => Ok(()),
    }
}

pub(crate) fn private_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_documentation()
        || a == 0
        || a >= 240
        || (a == 100 && (64..128).contains(&b))
        || (a == 198 && matches!(b, 18 | 19))
}

pub(crate) fn private_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    let inner = |high: u16, low: u16| {
        let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
        private_v4(Ipv4Addr::new(a, b, c, d))
    };
    match s {
        // Loopback, unspecified, and IPv4 written as IPv6.
        [0, 0, 0, 0, 0, 0 | 0xffff, high, low] => inner(high, low),
        [0x64, 0xff9b, 0, 0, 0, 0, high, low] => inner(high, low),
        [0x2002, high, low, ..] => inner(high, low),
        [0x2001, 0xdb8, ..] => true,
        // Unique local, link local, site local and multicast.
        [first, ..] => matches!(first >> 8, 0xfc | 0xfd | 0xff) || (first & 0xff00) == 0xfe00,
    }
}

fn ends_with_label(name: &str, suffix: &str) -> bool {
    let name = name.trim_end_matches('.');
    name.strip_suffix(suffix)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

/// Names that lead to this computer or network by convention or by design. Any
/// other name can still point there; only asking a name server would tell.
fn private_name(name: &str) -> bool {
    [
        "localhost",
        "local",
        "internal",
        "home.arpa",
        "lan",
        "localtest.me",
        "lvh.me",
        "nip.io",
        "sslip.io",
    ]
    .iter()
    .any(|suffix| ends_with_label(name, suffix))
        || name.trim_end_matches('.').is_empty()
}

// ---- Messages ----

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
enum Message {
    Open {
        from: String,
        to: String,
        url: String,
    },
    Accepted {},
    Refused {
        reason: Refusal,
    },
}

fn invalid(why: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, why)
}

/// A length in four bytes, then that much JSON with a version number.
fn write_message(stream: &mut impl Write, message: &Message) -> io::Result<()> {
    let mut value = serde_json::to_value(message)?;
    value["v"] = VERSION.into();
    let body = serde_json::to_vec(&value)?;
    if body.len() > MAX_FRAME {
        return Err(invalid("the message is too long"));
    }
    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
    frame.extend(body);
    stream.write_all(&frame)
}

fn read_message(stream: &mut impl Read) -> io::Result<Message> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_be_bytes(length) as usize;
    if length == 0 || length > MAX_FRAME {
        return Err(invalid("bad message length"));
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body)?;
    let mut value: Value = serde_json::from_slice(&body)?;
    let version = value.as_object_mut().and_then(|o| o.remove("v"));
    if version != Some(VERSION.into()) {
        return Err(invalid("unknown protocol version"));
    }
    Ok(serde_json::from_value(value)?)
}

// ---- Receiving ----

/// An address another window handed over, already checked. Dropping it refuses.
pub struct Arrival {
    /// Nothing for a link of another program.
    pub from: Option<Cell>,
    pub url: Url,
    answer: Sender<()>,
}

impl Arrival {
    /// Tells the sender yes. `false` means it stopped waiting; then the address
    /// must not be opened, because the sender reports it as refused.
    pub fn accept(&self) -> bool {
        self.answer.send(()).is_ok()
    }
}

fn receive(message: Message, own: &Cell) -> Result<(Option<Cell>, Url), Refusal> {
    let Message::Open {
        from,
        to,
        url: text,
    } = message
    else {
        return Err(Refusal::Address);
    };
    if to != own.id() {
        return Err(Refusal::WrongWindow);
    }
    // A sender writes addresses in their one standard form. Anything else could
    // be read differently by another parser.
    let url = Url::parse(&text)
        .ok()
        .filter(|url| url.as_str() == text)
        .ok_or(Refusal::Address)?;
    if from == LINK {
        check_link(own, &url)?;
        return Ok((None, url));
    }
    let from = Cell::parse(&from).map_err(|_| Refusal::Direction)?;
    check(&from, own, &url)?;
    Ok((Some(from), url))
}

/// Starts listening for hand-offs to `own`, whose profile is in `dir`. Fails if
/// another program already took the name.
pub fn listen(
    dir: &Path,
    own: Cell,
    deliver: impl Fn(Arrival) + Send + Sync + 'static,
) -> io::Result<()> {
    let name = pipe_name(dir)?;
    let mut pipe = create_pipe(&name, true)?;
    let deliver = Arc::new(deliver);
    thread::Builder::new()
        .name("aegis-handoff".into())
        .spawn(move || {
            loop {
                let connected = wait_for_client(&pipe);
                // The next one must exist before this one closes, or the name would
                // be free for a moment.
                let next = loop {
                    match create_pipe(&name, false) {
                        Ok(next) => break next,
                        Err(_) => thread::sleep(Duration::from_millis(200)),
                    }
                };
                let client = std::mem::replace(&mut pipe, next);
                let (own, deliver) = (own.clone(), deliver.clone());
                if connected {
                    thread::spawn(move || serve(client, &own, &*deliver));
                }
            }
        })?;
    Ok(())
}

fn serve(mut pipe: File, own: &Cell, deliver: &dyn Fn(Arrival)) {
    let mut client = 0;
    // SAFETY: the handle is an open pipe and `client` is a valid place to write.
    let known = unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut client) } != 0;
    if !known || !is_this_program(client) {
        return;
    }
    let Ok(message) = read_message(&mut pipe) else {
        return;
    };
    let reply = match receive(message, own) {
        Err(reason) => Message::Refused { reason },
        Ok((from, url)) => {
            let (answer, answered) = channel();
            deliver(Arrival { from, url, answer });
            // Shorter than the sender's patience, so that it hears the answer.
            match answered.recv_timeout(ANSWER_TIME / 2) {
                Ok(()) => Message::Accepted {},
                Err(_) => Message::Refused {
                    reason: Refusal::Unavailable,
                },
            }
        }
    };
    if write_message(&mut pipe, &reply).is_ok() {
        // SAFETY: the handle is open. Waits until the client has read the reply.
        unsafe { FlushFileBuffers(pipe.as_raw_handle()) };
    }
}

// ---- Sending ----

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    Refused(Refusal),
    /// The address did not leave this window.
    NotSent(String),
    /// The address was sent, but no usable answer came back.
    Unknown(String),
}

/// Hands `url` to the window of `to`, whose profile is in `dir`. Starts
/// that window with `program` if it is not open. Blocks; call from a worker.
pub fn send(dir: &Path, from: &Cell, to: &Cell, url: &Url, program: Option<&Path>) -> Outcome {
    match check(from, to, url) {
        Err(refusal) => Outcome::Refused(refusal),
        Ok(()) => pass(dir, from.id(), to, url, program),
    }
}

/// Like [`send`], for a link that Windows gave to Aegis.
pub fn send_link(dir: &Path, to: &Cell, url: &Url, program: Option<&Path>) -> Outcome {
    match check_link(to, url) {
        Err(refusal) => Outcome::Refused(refusal),
        Ok(()) => pass(dir, LINK.into(), to, url, program),
    }
}

#[link(name = "user32")]
unsafe extern "system" {
    fn AllowSetForegroundWindow(process: u32) -> i32;
}

fn pass(dir: &Path, from: String, to: &Cell, url: &Url, program: Option<&Path>) -> Outcome {
    let mut pipe = match connect(dir, to, program) {
        Ok(pipe) => pipe,
        Err(e) => return Outcome::NotSent(e.to_string()),
    };
    let mut server = 0;
    // SAFETY: the handle is an open pipe and `server` is a valid place to write.
    let known = unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut server) } != 0;
    if !known || !is_this_program(server) {
        return Outcome::NotSent("another program is answering in its place".into());
    }
    // The user is here now, and wants to see the page there. Without this, that window
    // could only blink in the taskbar.
    // SAFETY: takes a number and has no other effect.
    unsafe { AllowSetForegroundWindow(server) };
    let message = Message::Open {
        from,
        to: to.id(),
        url: url.as_str().into(),
    };
    let (answer, answered) = channel();
    // A pipe read cannot time out, so it waits in a thread of its own.
    thread::spawn(move || {
        let reply = write_message(&mut pipe, &message).and_then(|()| read_message(&mut pipe));
        let _ = answer.send(reply);
    });
    match answered.recv_timeout(ANSWER_TIME) {
        Ok(Ok(Message::Accepted {})) => Outcome::Accepted,
        Ok(Ok(Message::Refused { reason })) => Outcome::Refused(reason),
        Ok(Ok(_)) => Outcome::Unknown("it gave an unexpected answer".into()),
        Ok(Err(e)) => Outcome::Unknown(e.to_string()),
        Err(_) => Outcome::Unknown("it did not answer in time".into()),
    }
}

fn connect(dir: &Path, to: &Cell, program: Option<&Path>) -> io::Result<File> {
    let name = pipe_name(dir)?;
    let mut deadline = Instant::now() + Duration::from_secs(3);
    let mut program = program;
    loop {
        let error = match OpenOptions::new()
            .read(true)
            .write(true)
            // The other end may learn who is calling, but not act as them.
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(&name)
        {
            Ok(pipe) => return Ok(pipe),
            Err(e) => e,
        };
        let busy = error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32);
        if !busy && error.kind() != ErrorKind::NotFound {
            return Err(error);
        }
        if !busy && let Some(program) = program.take() {
            start(program, to)?;
            deadline = Instant::now() + START_TIME;
        }
        if Instant::now() > deadline {
            return Err(io::Error::new(
                ErrorKind::TimedOut,
                "it is not open or does not answer",
            ));
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Opens a preset's or Cell's window as a process of its own.
pub fn start(program: &Path, cell: &Cell) -> io::Result<()> {
    Command::new(program)
        .arg(cell.id())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(drop)
}

// ---- Windows ----

/// One pipe for each profile folder, so tests and other users never meet.
pub fn pipe_name(dir: &Path) -> io::Result<String> {
    let (Some(parent), Some(name)) = (dir.parent(), dir.file_name()) else {
        return Err(invalid("the profile folder has no name"));
    };
    let path = fs::canonicalize(parent)?.join(name);
    let digest = Sha256::digest(path.to_string_lossy().to_lowercase().as_bytes());
    let id: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!(r"\\.\pipe\aegis-handoff-{id}"))
}

fn wait_for_client(pipe: &File) -> bool {
    // SAFETY: the handle is an open pipe made for blocking calls.
    let connected = unsafe { ConnectNamedPipe(pipe.as_raw_handle(), null_mut()) };
    connected != 0 || io::Error::last_os_error().raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32)
}

/// Makes a pipe that only this Windows user can open, from this computer only.
fn create_pipe(name: &str, first: bool) -> io::Result<File> {
    let name: Vec<u16> = OsStr::new(name).encode_wide().chain([0]).collect();
    let user = current_user()?;
    // SAFETY: `user` holds a TOKEN_USER that Windows wrote, in memory aligned for
    // it. The list has room for the one entry added. The descriptor points to the
    // list, and both outlive the call that reads them.
    unsafe {
        let sid = (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        // Room for the list, and one entry whose last field is replaced by the SID.
        let size = size_of::<ACL>() + 8 + GetLengthSid(sid) as usize;
        let mut list = vec![0u64; size.div_ceil(8)];
        let acl: *mut ACL = list.as_mut_ptr().cast();
        let mut descriptor: SECURITY_DESCRIPTOR = std::mem::zeroed();
        let place = (&raw mut descriptor).cast();
        if InitializeAcl(acl, (list.len() * 8) as u32, ACL_REVISION) == 0
            || AddAccessAllowedAce(acl, ACL_REVISION, FILE_ALL_ACCESS, sid) == 0
            || InitializeSecurityDescriptor(place, 1) == 0
            || SetSecurityDescriptorDacl(place, 1, acl, 0) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: place,
            bInheritHandle: 0,
        };
        let only_first = if first {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
        let handle = CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | only_first,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            MAX_CLIENTS,
            4096,
            4096,
            0,
            &attributes,
        );
        owned(handle).map(File::from)
    }
}

/// # Safety
/// `handle` must be a new handle that nothing else closes.
unsafe fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        Err(io::Error::last_os_error())
    } else {
        // SAFETY: valid, and ours to close, as the caller promises.
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }
}

/// A `TOKEN_USER` followed by the identifier it points to.
fn current_user() -> io::Result<Vec<u64>> {
    // SAFETY: every pointer is to a live local. The second call may write only as
    // many bytes as the first one asked for, which the buffer holds.
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = owned(token)?;
        let handle = token.as_raw_handle();
        let mut size = 0;
        GetTokenInformation(handle, TokenUser, null_mut(), 0, &mut size);
        let mut buffer = vec![0u64; (size as usize).div_ceil(8).max(1)];
        let place = buffer.as_mut_ptr().cast();
        if GetTokenInformation(handle, TokenUser, place, size, &mut size) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(buffer)
    }
}

/// Whether a process runs from the same file as this one.
fn is_this_program(id: u32) -> bool {
    // SAFETY: takes no arguments and cannot fail.
    let own = unsafe { GetCurrentProcessId() };
    matches!((program_of(id), program_of(own)), (Some(a), Some(b)) if a == b)
}

fn program_of(id: u32) -> Option<String> {
    let mut path = vec![0u16; 32_768];
    let mut length = path.len() as u32;
    // SAFETY: the handle is checked before use, and `length` tells Windows how
    // much fits in `path`.
    let ok = unsafe {
        let process = owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id)).ok()?;
        QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &mut length)
    };
    (ok != 0).then(|| String::from_utf16_lossy(&path[..length as usize]).to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preset::PRESETS;

    /// Also finds presets that cannot start yet.
    fn cell(id: &str) -> Cell {
        match PRESETS.iter().find(|p| p.name == id) {
            Some(preset) => Cell::main(preset),
            None => Cell::parse(id).unwrap(),
        }
    }

    fn rule(url: &str) -> Result<(), Refusal> {
        let url = Url::parse(url).map_err(|_| Refusal::Address)?;
        check(&cell("standard"), &cell("guarded"), &url)
    }

    #[test]
    fn only_stricter_presets_receive_and_banking_never_does() {
        let url = Url::parse("https://example.com/").unwrap();
        let go = |from: &str, to: &str| check(&cell(from), &cell(to), &url);
        assert_eq!(go("standard", "guarded"), Ok(()));
        assert_eq!(go("standard", "strict"), Ok(()));
        assert_eq!(go("guarded", "strict"), Ok(()));
        assert_eq!(go("banking", "strict"), Ok(()));
        assert_eq!(go("guarded", "guarded"), Err(Refusal::Direction));
        assert_eq!(go("guarded", "standard"), Err(Refusal::Direction));
        assert_eq!(go("banking", "guarded"), Err(Refusal::Direction));
        assert_eq!(go("strict", "guarded"), Err(Refusal::Direction));
        assert_eq!(go("research_tor", "guarded"), Err(Refusal::Direction));
        assert_eq!(go("research_tor", "strict"), Err(Refusal::Direction));
        assert_eq!(go("standard", "research_tor"), Err(Refusal::Direction));
        // Between Cells of one preset nothing gets weaker.
        assert_eq!(go("standard", "standard+Work"), Ok(()));
        assert_eq!(go("standard+Work", "standard"), Ok(()));
        assert_eq!(go("standard+Work", "standard+Shop"), Ok(()));
        assert_eq!(go("standard+Work", "guarded~0123456789abcdef"), Ok(()));
        for (from, to) in [
            ("standard+Work", "standard+Work"),
            ("guarded+Work", "standard+Work"),
            ("guarded~0123456789abcdef", "standard"),
            ("research_tor", "standard+Work"),
            ("banking+Bank", "guarded+Work"),
        ] {
            assert_eq!(go(from, to), Err(Refusal::Direction), "{from} {to}");
        }
        for from in PRESETS {
            for to in ["banking", "banking+Bank"] {
                assert_eq!(go(from.name, to), Err(Refusal::Banking));
            }
        }
    }

    #[test]
    fn public_web_addresses_pass() {
        for url in [
            "https://example.com/a?b=c#d",
            "http://example.com:8080/",
            "https://93.184.216.34/",
            "https://[2606:2800:220:1::1]/",
            "https://local.example.com/",
            "https://notlocalhost.com/",
            "https://mylan/",
            "https://100.63.0.1/",
            "https://172.32.0.1/",
        ] {
            assert_eq!(rule(url), Ok(()), "{url}");
        }
    }

    #[test]
    fn private_addresses_are_refused_however_they_are_written() {
        for host in [
            "localhost",
            "LOCALHOST.",
            "a.localhost",
            "127.0.0.1",
            "127.0.0.1.",
            "127.1",
            "2130706433",
            "0x7f.0.0.1",
            "0x7f000001",
            "0177.0.0.1",
            "0",
            "0.0.0.0",
            "10.0.0.1",
            "10.1",
            "0xa.0.0.1",
            "012.0.0.1",
            "167772161",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "192.168.257",
            "0xc0a80101",
            "169.254.169.254",
            "100.64.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "198.18.0.1",
            "[::1]",
            "[::]",
            "[::ffff:127.0.0.1]",
            "[::ffff:7f00:1]",
            "[::ffff:192.168.0.1]",
            "[::127.0.0.1]",
            "[64:ff9b::10.0.0.1]",
            "[2002:7f00:1::]",
            "[fe80::1]",
            "[fec0::1]",
            "[fc00::1]",
            "[fd12:3456::1]",
            "[ff02::1]",
            "printer.local",
            "db.internal",
            "router.home.arpa",
            "nas.lan",
            "localtest.me",
            "a.localtest.me",
            "lvh.me",
            "a.lvh.me",
            "10-0-0-1.nip.io",
            "127.0.0.1.nip.io",
            "127-0-0-1.sslip.io",
            "\u{ff11}\u{ff12}\u{ff17}.0.0.1",
            "\u{24db}ocalhost.localhost",
        ] {
            let result = rule(&format!("http://{host}/"));
            assert_eq!(result, Err(Refusal::PrivateAddress), "{host}");
        }
    }

    #[test]
    fn other_unsuitable_addresses_are_refused() {
        for (url, refusal) in [
            ("file:///C:/secret.txt", Refusal::Scheme),
            ("javascript:alert(1)", Refusal::Scheme),
            ("data:text/html,<script>x</script>", Refusal::Scheme),
            ("about:blank", Refusal::Scheme),
            ("chrome:allowcert", Refusal::Scheme),
            ("ftp://example.com/", Refusal::Scheme),
            ("https://user:pw@example.com/", Refusal::Credentials),
            ("https://user@example.com/", Refusal::Credentials),
            ("http://abc.onion/", Refusal::Onion),
            ("https://abc.onion./", Refusal::Onion),
            ("https://example.123/", Refusal::Address),
            ("https://exa mple.com/", Refusal::Address),
            ("https://example.com:99999/", Refusal::Address),
            ("", Refusal::Address),
        ] {
            assert_eq!(rule(url), Err(refusal), "{url}");
        }
    }

    #[test]
    fn links_of_other_programs_reach_only_the_standard_window() {
        let ask = |to: &str, url: &str| receive(open("link", to, url), &cell(to)).map(|_| ());
        for url in [
            "https://example.com/a?b#c",
            "http://localhost:3000/",
            "http://192.168.1.1/",
            "about:blank",
        ] {
            assert_eq!(ask("standard", url), Ok(()), "{url}");
            for to in ["guarded", "research_tor", "standard+Work"] {
                assert_eq!(ask(to, url), Err(Refusal::Direction), "{to} {url}");
            }
            assert_eq!(ask("banking", url), Err(Refusal::Banking));
            assert_eq!(ask("banking+Bank", url), Err(Refusal::Banking));
        }
        for (url, refusal) in [
            ("file:///C:/secret.txt", Refusal::Scheme),
            ("javascript:alert(1)", Refusal::Scheme),
            ("about:config", Refusal::Scheme),
            ("ms-settings:privacy", Refusal::Scheme),
            ("https://bank.example@evil.example/", Refusal::Credentials),
            ("http://abc.onion/", Refusal::Onion),
            ("https://EXAMPLE.com/", Refusal::Address),
            ("--content-process", Refusal::Address),
        ] {
            assert_eq!(ask("standard", url), Err(refusal), "{url}");
        }
        // The name of the sender is no Cell, so it opens no other door.
        assert!(Cell::parse(LINK).is_err());
    }

    #[test]
    fn a_link_reaches_an_open_window() {
        let dir = tempfile::tempdir().unwrap();
        let (standard, to) = (dir.path().join("standard"), cell("standard"));
        let url = Url::parse("https://example.com/").unwrap();
        let (arrived, arrivals) = channel();
        listen(&standard, to.clone(), move |a| {
            assert!(a.accept());
            arrived.send((a.from.is_none(), a.url.clone())).unwrap();
        })
        .unwrap();
        assert_eq!(send_link(&standard, &to, &url, None), Outcome::Accepted);
        assert_eq!(arrivals.recv().unwrap(), (true, url));
    }

    fn open(from: &str, to: &str, url: &str) -> Message {
        Message::Open {
            from: from.into(),
            to: to.into(),
            url: url.into(),
        }
    }

    #[test]
    fn the_receiver_checks_for_itself() {
        let own = cell("guarded");
        let ask = |from: &str, to: &str, url: &str| receive(open(from, to, url), &own).map(|_| ());
        assert_eq!(
            ask("guarded+Work", "guarded", "https://example.com/"),
            Ok(())
        );
        assert_eq!(ask("standard", "guarded", "https://example.com/"), Ok(()));
        for (from, to, url, refusal) in [
            (
                "standard",
                "strict",
                "https://example.com/",
                Refusal::WrongWindow,
            ),
            (
                "guarded",
                "guarded",
                "https://example.com/",
                Refusal::Direction,
            ),
            (
                "nobody",
                "guarded",
                "https://example.com/",
                Refusal::Direction,
            ),
            (
                r"guarded+..\x",
                "guarded",
                "https://example.com/",
                Refusal::Direction,
            ),
            (
                "standard",
                "guarded+Work",
                "https://example.com/",
                Refusal::WrongWindow,
            ),
            (
                "standard",
                "guarded",
                "http://127.0.0.1/",
                Refusal::PrivateAddress,
            ),
            ("standard", "guarded", "file:///C:/x", Refusal::Scheme),
            // Not in standard form.
            (
                "standard",
                "guarded",
                "https://EXAMPLE.com/",
                Refusal::Address,
            ),
            (
                "standard",
                "guarded",
                "https://exam\tple.com/",
                Refusal::Address,
            ),
        ] {
            assert_eq!(ask(from, to, url), Err(refusal), "{from} {to} {url}");
        }
        assert!(receive(Message::Accepted {}, &own).is_err());
        let banking = open("standard", "banking", "https://example.com/");
        assert_eq!(
            receive(banking, &cell("banking")).unwrap_err(),
            Refusal::Banking
        );
    }

    fn frame(body: &[u8]) -> Vec<u8> {
        [&(body.len() as u32).to_be_bytes(), body].concat()
    }

    #[test]
    fn messages_round_trip_and_damaged_ones_are_errors() {
        let read = |bytes: &[u8]| read_message(&mut &*bytes);
        for message in [
            open("standard", "guarded", "https://example.com/\u{e9}"),
            Message::Accepted {},
            Message::Refused {
                reason: Refusal::PrivateAddress,
            },
        ] {
            let mut bytes = Vec::new();
            write_message(&mut bytes, &message).unwrap();
            assert_eq!(read(&bytes).unwrap(), message);
            for end in 0..bytes.len() {
                assert!(read(&bytes[..end]).is_err(), "cut at {end}");
            }
        }
        for body in [
            &br#"{"type":"accepted"}"#[..],
            br#"{"v":1,"type":"accepted"}"#,
            br#"{"v":"2","type":"accepted"}"#,
            br#"{"v":2}"#,
            br#"{"v":2,"type":"shutdown"}"#,
            br#"{"v":2,"type":"accepted","extra":1}"#,
            br#"{"v":2,"type":"open","from":"standard","to":"guarded"}"#,
            br#"{"v":2,"type":"open","from":1,"to":"guarded","url":"https://a.b/"}"#,
            br#"{"v":2,"type":"refused","reason":"because"}"#,
            b"[]",
            b"null",
            b"not json",
            b"\xff\xfe",
        ] {
            assert!(read(&frame(body)).is_err(), "{body:?}");
        }
        assert!(read(&[0; 4]).is_err());
        assert!(read(&[0xff; 64]).is_err());
        assert!(read(&(MAX_FRAME as u32 + 1).to_be_bytes()).is_err());
        let long = open("standard", "guarded", &"x".repeat(MAX_FRAME));
        assert!(write_message(&mut Vec::new(), &long).is_err());
    }

    #[test]
    fn random_bytes_never_become_a_message() {
        let mut bytes = [0u8; 512];
        for _ in 0..2_000 {
            aws_lc_rs::rand::fill(&mut bytes).unwrap();
            assert!(read_message(&mut &bytes[..]).is_err());
            assert!(read_message(&mut &frame(&bytes[..64])[..]).is_err());
        }
    }

    #[test]
    fn a_window_can_be_reached_and_its_name_taken_only_once() {
        let dir = tempfile::tempdir().unwrap();
        let (guarded, url) = (dir.path().join("guarded"), "https://example.com/x");
        let url = Url::parse(url).unwrap();
        let (from, to) = (&cell("standard"), &cell("guarded"));
        assert!(matches!(
            send(&guarded, from, to, &url, None),
            Outcome::NotSent(_)
        ));
        let (arrived, arrivals) = channel();
        listen(&guarded, to.clone(), move |a| {
            // Refuses the first by dropping it, and accepts the others.
            if a.url.path() != "/drop" {
                assert!(a.accept());
                let from = a.from.as_ref().map(Cell::id);
                arrived.send((from, a.url.clone())).unwrap();
            }
        })
        .unwrap();
        assert!(listen(&guarded, to.clone(), |_| {}).is_err());
        let dropped = url.join("/drop").unwrap();
        assert_eq!(
            send(&guarded, from, to, &dropped, None),
            Outcome::Refused(Refusal::Unavailable)
        );
        for _ in 0..20 {
            assert_eq!(send(&guarded, from, to, &url, None), Outcome::Accepted);
            let from = Some("standard".into());
            assert_eq!(arrivals.recv().unwrap(), (from, url.clone()));
        }
    }
}
