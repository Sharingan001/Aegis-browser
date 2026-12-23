//! Added by Aegis (decision D-032): lets one side of a channel run in an AppContainer.
//!
//! Unchanged, each process opens the other to pass it handles. A sandboxed process that
//! can do that to the browser controls the browser. Here the browser does all the
//! passing: it puts handles into the page process, and fetches those a page sends.

use super::{MAX_FRAGMENT_SIZE, PIPE_BUFFER_SIZE, WinHandle};
use std::{
    collections::{HashMap, HashSet},
    ffi::c_void,
    mem, ptr,
    sync::{LazyLock, Mutex},
};
use windows::{
    core::{Error as WinError, HRESULT, PCSTR, PCWSTR, PWSTR},
    Win32::{
        Foundation::{
            GENERIC_READ, GENERIC_WRITE, ERROR_ACCESS_DENIED, HANDLE, HLOCAL, LocalFree,
            NTSTATUS,
        },
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                SDDL_REVISION_1,
            },
            FreeSid, GetTokenInformation,
            Isolation::DeriveAppContainerSidFromAppContainerName,
            TokenAppContainerSid, TokenIsAppContainer, PSECURITY_DESCRIPTOR, PSID,
            SECURITY_ATTRIBUTES, TOKEN_APPCONTAINER_INFORMATION, TOKEN_QUERY,
        },
        Storage::FileSystem::{
            FileNameInfo, GetFileInformationByHandleEx, FILE_FLAG_OVERLAPPED,
            PIPE_ACCESS_DUPLEX,
        },
        System::{
            Pipes::{
                CreateNamedPipeA, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
            },
            Threading::{
                GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_DUP_HANDLE,
                PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
    },
};

/// Whether this process is in an AppContainer. If Windows does not say, it counts as one,
/// which only takes abilities away.
pub(super) static SANDBOXED: LazyLock<bool> = LazyLock::new(|| unsafe {
    let mut inside = 1u32;
    let mut size = 0;
    let _ = token(GetCurrentProcess()).and_then(|token| {
        GetTokenInformation(
            token.as_raw(),
            TokenIsAppContainer,
            Some((&raw mut inside).cast()),
            4,
            &mut size,
        )
    });
    inside != 0
});

/// The AppContainers this process expects page processes in.
static PAGES: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

/// Handles this process has sent to itself and not yet received. Without this list, a page
/// could name any handle of the browser as its own.
static IN_FLIGHT: LazyLock<Mutex<HashSet<isize>>> = LazyLock::new(Default::default);

/// The process that now reads a pipe made here, by pipe name.
/// shortcut: entries stay until the browser closes, about 100 bytes each; remove them when
/// a page process ends if windows stay open for weeks.
static MOVED: LazyLock<Mutex<HashMap<String, u32>>> = LazyLock::new(Default::default);

fn refused() -> WinError {
    WinError::from_hresult(HRESULT::from_win32(ERROR_ACCESS_DENIED.0))
}

unsafe fn token(process: HANDLE) -> Result<WinHandle, WinError> {
    let mut token = HANDLE::default();
    OpenProcessToken(process, TOKEN_QUERY, &mut token)?;
    Ok(WinHandle::new(token))
}

unsafe fn text(sid: PSID) -> Result<String, WinError> {
    let mut wide = PWSTR::null();
    ConvertSidToStringSidW(sid, &mut wide)?;
    let text = wide.to_string();
    LocalFree(Some(HLOCAL(wide.0.cast())));
    text.map_err(|_| refused())
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Makes the pipe through which one page process, and nothing else in a sandbox, reports.
pub(super) fn page_pipe(name: PCSTR, id: &str) -> Result<HANDLE, WinError> {
    unsafe {
        let container = wide(&format!("Aegis.Page.{id}"));
        let sid = DeriveAppContainerSidFromAppContainerName(PCWSTR(container.as_ptr()))?;
        let page = text(sid);
        FreeSid(sid);
        let page = page?;
        let rules = wide(&format!(
            "D:(A;;GA;;;OW)(A;;GRGW;;;{page})S:(ML;;NW;;;LW)"
        ));
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(rules.as_ptr()),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let pipe = CreateNamedPipeA(
            name,
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            0,
            PIPE_BUFFER_SIZE as u32,
            0,
            Some(&attributes),
        );
        LocalFree(Some(HLOCAL(descriptor.0)));
        PAGES.lock().unwrap().insert(page);
        pipe
    }
}

/// Opens a process to pass handles, but only one of this browser's sandboxed pages.
pub(super) fn open_page(id: u32) -> Result<WinHandle, WinError> {
    unsafe {
        let access = PROCESS_DUP_HANDLE | PROCESS_QUERY_LIMITED_INFORMATION;
        let process = WinHandle::new(OpenProcess(access, false, id)?);
        let token = token(process.as_raw())?;
        // Room for the structure and the longest possible SID, aligned for pointers.
        let mut info = [0usize; 16];
        let mut size = 0;
        GetTokenInformation(
            token.as_raw(),
            TokenAppContainerSid,
            Some(info.as_mut_ptr().cast()),
            mem::size_of_val(&info) as u32,
            &mut size,
        )?;
        let sid = (*info.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>()).TokenAppContainer;
        if sid.0.is_null() || !PAGES.lock().unwrap().contains(&text(sid)?) {
            return Err(refused());
        }
        Ok(process)
    }
}

pub(super) fn sent_to_self(handle: isize) {
    if !*SANDBOXED {
        IN_FLIGHT.lock().unwrap().insert(handle);
    }
}

/// Accepts handles that a message says are already in this process.
pub(super) fn claim(handles: impl Iterator<Item = isize>) -> Result<(), WinError> {
    // Only the browser can put handles into a page process, so a page needs no list.
    if *SANDBOXED {
        return Ok(());
    }
    let mut in_flight = IN_FLIGHT.lock().unwrap();
    for handle in handles {
        if !in_flight.remove(&handle) {
            return Err(refused());
        }
    }
    Ok(())
}

/// The name of a pipe made by `make_pipe_name`. Pipes made in a sandbox have none.
fn pipe_name(pipe: &WinHandle) -> Option<String> {
    let mut info = [0u32; 64];
    unsafe {
        GetFileInformationByHandleEx(
            pipe.as_raw(),
            FileNameInfo,
            info.as_mut_ptr().cast(),
            mem::size_of_val(&info) as u32,
        )
        .ok()?;
        let units = (info[0] as usize / 2).min((info.len() - 1) * 2);
        let name = std::slice::from_raw_parts(info.as_ptr().add(1).cast::<u16>(), units);
        let name = String::from_utf16(name).ok()?;
        name.contains("rust-ipc-").then_some(name)
    }
}

pub(super) fn moved(receiver: &WinHandle, to: u32) {
    if let Some(name) = pipe_name(receiver) {
        MOVED.lock().unwrap().insert(name, to);
    }
}

pub(super) fn reader_of(sender: &WinHandle) -> Option<u32> {
    MOVED.lock().unwrap().get(&pipe_name(sender)?).copied()
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum: u16,
    buffer: *const u16,
}

#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root: HANDLE,
    name: *const UnicodeString,
    attributes: u32,
    descriptor: *const c_void,
    quality: *const c_void,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtOpenFile(
        handle: *mut HANDLE,
        access: u32,
        attributes: *const ObjectAttributes,
        status: *mut [usize; 2],
        share: u32,
        options: u32,
    ) -> NTSTATUS;
    fn NtCreateNamedPipeFile(
        handle: *mut HANDLE,
        access: u32,
        attributes: *const ObjectAttributes,
        status: *mut [usize; 2],
        share: u32,
        disposition: u32,
        options: u32,
        pipe_type: u32,
        read_mode: u32,
        completion_mode: u32,
        instances: u32,
        inbound: u32,
        outbound: u32,
        timeout: *const i64,
    ) -> NTSTATUS;
}

/// A pipe without a name, as (reading end, writing end). An AppContainer may not make
/// named ones. This is what Windows' `CreatePipe` does, but with overlapped reading.
pub(super) fn unnamed_pipe() -> Result<(WinHandle, WinHandle), WinError> {
    const _: () = assert!(PIPE_BUFFER_SIZE > MAX_FRAGMENT_SIZE);
    const SYNCHRONIZE: u32 = 0x10_0000;
    const SHARE_BOTH: u32 = 3;
    const CREATE: u32 = 2;
    const SYNCHRONOUS: u32 = 0x20;
    const NOT_A_FOLDER: u32 = 0x40;
    const CASE_INSENSITIVE: u32 = 0x40;
    let access = GENERIC_READ.0 | GENERIC_WRITE.0 | SYNCHRONIZE;
    let device: Vec<u16> = r"\Device\NamedPipe\".encode_utf16().collect();
    let name = |text: &[u16]| UnicodeString {
        length: mem::size_of_val(text) as u16,
        maximum: mem::size_of_val(text) as u16,
        buffer: text.as_ptr(),
    };
    let (device, none) = (name(&device), name(&[]));
    let object = |root, name: &UnicodeString| ObjectAttributes {
        length: mem::size_of::<ObjectAttributes>() as u32,
        root,
        name,
        attributes: CASE_INSENSITIVE,
        descriptor: ptr::null(),
        quality: ptr::null(),
    };
    let mut status = [0; 2];
    unsafe {
        let mut root = HANDLE::default();
        NtOpenFile(
            &mut root,
            GENERIC_READ.0 | SYNCHRONIZE,
            &object(HANDLE::default(), &device),
            &mut status,
            SHARE_BOTH,
            SYNCHRONOUS,
        )
        .ok()?;
        let root = WinHandle::new(root);
        let mut reader = HANDLE::default();
        NtCreateNamedPipeFile(
            &mut reader,
            access,
            &object(root.as_raw(), &none),
            &mut status,
            SHARE_BOTH,
            CREATE,
            0,
            0,
            0,
            0,
            1,
            PIPE_BUFFER_SIZE as u32,
            0,
            &-500_000,
        )
        .ok()?;
        let reader = WinHandle::new(reader);
        let mut writer = HANDLE::default();
        NtOpenFile(
            &mut writer,
            access,
            &object(reader.as_raw(), &none),
            &mut status,
            SHARE_BOTH,
            SYNCHRONOUS | NOT_A_FOLDER,
        )
        .ok()?;
        Ok((reader, WinHandle::new(writer)))
    }
}
