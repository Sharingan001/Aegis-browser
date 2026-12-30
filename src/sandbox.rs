//! Runs page code where it cannot reach the user's files, network or programs (D-032).
//!
//! For each group of pages, Servo starts this program again with the user's full rights.
//! That copy, the starter, runs no page code. It starts one more copy in a Windows
//! AppContainer without any permission, waits for it, and ends it if the browser is gone.
//! Until then it also plays the sound that the sandboxed copy sends it (D-052).

use std::ffi::{OsStr, c_void};
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::ExitCode;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_FAILED,
};
use windows_sys::Win32::Security::Isolation::DeriveAppContainerSidFromAppContainerName;
use windows_sys::Win32::Security::{
    FreeSid, GetTokenInformation, PSID, SID_AND_ATTRIBUTES, TOKEN_ALL_ACCESS, TOKEN_QUERY,
    TokenIsAppContainer,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
    GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList, OpenProcess, OpenProcessToken,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
    PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, PROCESS_INFORMATION, PROCESS_SYNCHRONIZE,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForMultipleObjects,
};

#[link(name = "ntdll")]
unsafe extern "system" {
    // Windows' documented way needs a registered profile for each AppContainer, which
    // stays in the registry and the user's folder after a crash.
    fn NtCreateLowBoxToken(
        token: *mut HANDLE,
        existing: HANDLE,
        access: u32,
        attributes: *const c_void,
        package: PSID,
        capability_count: u32,
        capabilities: *const SID_AND_ATTRIBUTES,
        handle_count: u32,
        handles: *const HANDLE,
    ) -> i32;
    fn NtQueryInformationProcess(
        process: HANDLE,
        class: u32,
        information: *mut c_void,
        length: u32,
        returned: *mut u32,
    ) -> i32;
}

/// What Windows does in the process of a page to make faults in the engine harder to use
/// (`PROCESS_CREATION_MITIGATION_POLICY_...` in winnt.h, Windows 10 1709 and later). Not here:
/// "no code made while running", because the script engine makes some; "only files signed by
/// Microsoft", because Aegis is not; and "no window system calls", because the decoders of
/// Windows need them.
const PROTECTIONS: [u64; 2] = [
    // Every library that can be moved lies where nobody can know it beforehand, also one that did
    // not ask for it. Windows chooses the place when the computer starts, not for each process.
    1 << 8
        // A damaged heap ends the process.
        | 1 << 12
        // Memory starts at a place that is hard to guess, out of a large room.
        | 1 << 16
        | 1 << 20
        // Other programs cannot bring in libraries through old doors of Windows.
        | 1 << 32
        // Windows itself reads no fonts of pages. The engine has a reader of its own.
        | 1 << 48
        // No libraries from other computers, or that a program with few rights has written.
        | 1 << 52
        | 1 << 56,
    // Other processes cannot train the processor's guesses (Spectre).
    1 << 16,
];

/// Whether this computer has the decoders of the store of Windows for VP9, AV1 and Dolby Digital.
pub fn has_store_decoders() -> [bool; 3] {
    crate::decoder::files_from_store().map(|file| !file.is_empty())
}

/// Does the work, if the engine started this process for pages. Call it first in `main`.
pub fn page_process(run_pages: fn(String)) -> Option<ExitCode> {
    let mut arguments = std::env::args().skip(1);
    let role = arguments.next()?;
    let result = match role.as_str() {
        "--content-process" => start(&arguments.next()?),
        "--sandboxed-pages" => {
            let token = arguments.next()?;
            let mut pipe = || arguments.next()?.parse::<usize>().ok();
            let (asks, sound) = (pipe()?, pipe()?);
            is_sandboxed().and_then(|inside| {
                if !inside {
                    return Err(io::Error::other("pages only run in the sandbox"));
                }
                // SAFETY: `start` made these two for this process, and nothing else uses them.
                let [asks, sound] =
                    [asks, sound].map(|p| unsafe { File::from_raw_handle(p as HANDLE) });
                let mut file = || arguments.next().unwrap_or_default();
                let _ = crate::decoder::STORE.set([file(), file(), file()]);
                crate::media::install(asks, sound);
                report_failures();
                run_pages(token);
                Ok(0)
            })
        }
        _ => return None,
    };
    Some(match result {
        Ok(0) => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("aegis: the page sandbox did not start: {e}");
            ExitCode::FAILURE
        }
    })
}

/// The engine hears of a page that failed only if its thread logs an error. Otherwise the user sees
/// an empty page and no reason (D-072).
fn report_failures() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |failure| {
        usual(failure);
        log::error!("{failure}");
    }));
}

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn own_token(access: u32) -> io::Result<OwnedHandle> {
    let mut token = null_mut();
    // SAFETY: on success the token is a new handle that nothing else owns.
    unsafe {
        check(OpenProcessToken(GetCurrentProcess(), access, &mut token))?;
        Ok(OwnedHandle::from_raw_handle(token))
    }
}

fn is_sandboxed() -> io::Result<bool> {
    let token = own_token(TOKEN_QUERY)?;
    let (mut inside, mut size) = (0u32, 0);
    // SAFETY: `inside` has the four bytes this question asks for.
    check(unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenIsAppContainer,
            (&raw mut inside).cast(),
            4,
            &mut size,
        )
    })?;
    Ok(inside != 0)
}

/// The user's rights, reduced to an AppContainer that no other process shares.
fn sandboxed_token(id: &str) -> io::Result<OwnedHandle> {
    // `vendor/ipc-channel` lets this name, and no other, open the pipe to the browser.
    let name = wide(format!("Aegis.Page.{id}"));
    let own = own_token(TOKEN_ALL_ACCESS)?;
    let (mut package, mut token) = (null_mut(), null_mut());
    // SAFETY: the name ends in zero, and the SID is freed after its last use.
    unsafe {
        let failed = DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut package);
        if failed != 0 {
            return Err(io::Error::from_raw_os_error(failed));
        }
        let status = NtCreateLowBoxToken(
            &mut token,
            own.as_raw_handle(),
            TOKEN_ALL_ACCESS,
            null(),
            package,
            0,
            null(),
            0,
            null(),
        );
        FreeSid(package);
        if status < 0 {
            return Err(io::Error::other(format!("no sandbox token ({status:#x})")));
        }
        Ok(OwnedHandle::from_raw_handle(token))
    }
}

/// One process, no access to other programs' windows or the clipboard, gone with this handle.
fn job() -> io::Result<OwnedHandle> {
    const EVERY_UI_RESTRICTION: u32 = 0xff;
    // SAFETY: both structures are plain numbers, passed with their own size.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(job);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        check(SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        ))?;
        let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
            UIRestrictionsClass: EVERY_UI_RESTRICTION,
        };
        check(SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectBasicUIRestrictions,
            (&raw const ui).cast(),
            size_of_val(&ui) as u32,
        ))?;
        Ok(job)
    }
}

/// A pipe whose first end reads what the second one writes. `inherited` picks the end for the page.
fn pipe(inherited: usize) -> io::Result<[File; 2]> {
    let (mut read, mut write) = (null_mut(), null_mut());
    // SAFETY: on success both are new handles that nothing else owns.
    let ends = unsafe {
        check(CreatePipe(&mut read, &mut write, null(), 0))?;
        [File::from_raw_handle(read), File::from_raw_handle(write)]
    };
    // SAFETY: the handle is open.
    check(unsafe {
        SetHandleInformation(
            ends[inherited].as_raw_handle(),
            HANDLE_FLAG_INHERIT,
            HANDLE_FLAG_INHERIT,
        )
    })?;
    Ok(ends)
}

/// The process that started this one: the browser.
fn browser() -> io::Result<OwnedHandle> {
    let mut information = [0usize; 6];
    // SAFETY: class 0 fills six pointer-sized fields; the last is the parent's id.
    unsafe {
        let status = NtQueryInformationProcess(
            GetCurrentProcess(),
            0,
            information.as_mut_ptr().cast(),
            size_of_val(&information) as u32,
            null_mut(),
        );
        if status < 0 {
            return Err(io::Error::other(format!("no parent process ({status:#x})")));
        }
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, information[5] as u32);
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(OwnedHandle::from_raw_handle(handle))
    }
}

/// Starts the sandboxed copy and returns its exit code when it, or the browser, ends.
fn start(id: &str) -> io::Result<u32> {
    let browser = browser()?;
    let token = sandboxed_token(id)?;
    let job = job()?;
    let program = std::env::current_exe()?;
    let ([page_asks, asks], [sound, page_sound]) = (pipe(0)?, pipe(1)?);
    let for_page = [page_asks.as_raw_handle(), page_sound.as_raw_handle()];
    let [vp9, av1, dolby] = crate::decoder::files_from_store();
    let mut command = wide(format!(
        "\"{}\" --sandboxed-pages {id} {} {} \"{vp9}\" \"{av1}\" \"{dolby}\"",
        program.display(),
        for_page[0] as usize,
        for_page[1] as usize
    ));
    // The rest of the environment holds the user's name and folders.
    let root = std::env::var_os("SystemRoot").ok_or(io::Error::other("SystemRoot is not set"))?;
    let mut environment = wide("SystemRoot=");
    environment.pop();
    environment.extend(wide(&root));
    environment.push(0);

    let mut size = 0;
    let job_handle = job.as_raw_handle();
    // SAFETY: the list lives in `space`, which has the size Windows asked for. It, the job
    // handle, and all strings outlive the call that uses them.
    let page = unsafe {
        InitializeProcThreadAttributeList(null_mut(), 3, 0, &mut size);
        let mut space = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list = space.as_mut_ptr().cast();
        check(InitializeProcThreadAttributeList(list, 3, 0, &mut size))?;
        check(UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
            (&raw const job_handle).cast(),
            size_of::<HANDLE>(),
            null_mut(),
            null(),
        ))?;
        // The page gets these two handles and no other.
        check(UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            for_page.as_ptr().cast(),
            size_of_val(&for_page),
            null_mut(),
            null(),
        ))?;
        // Without them no page starts.
        check(UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY as usize,
            PROTECTIONS.as_ptr().cast(),
            size_of_val(&PROTECTIONS),
            null_mut(),
            null(),
        ))?;
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of_val(&startup) as u32;
        // Without any of its own, or it would take the numbers of ours for something else.
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.lpAttributeList = list;
        let mut process = PROCESS_INFORMATION::default();
        let started = check(CreateProcessAsUserW(
            token.as_raw_handle(),
            wide(&program).as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
            environment.as_ptr().cast(),
            wide(&root).as_ptr(),
            &startup.StartupInfo,
            &mut process,
        ));
        DeleteProcThreadAttributeList(list);
        started?;
        drop(OwnedHandle::from_raw_handle(process.hThread));
        OwnedHandle::from_raw_handle(process.hProcess)
    };

    // Only the page may hold its ends, so that both sides see when the other one is gone.
    drop((page_asks, page_sound));
    std::thread::spawn(move || crate::speaker::serve(asks, sound));

    let either = [page.as_raw_handle(), browser.as_raw_handle()];
    let mut code = 0;
    // SAFETY: both handles are open until the end of this function.
    unsafe {
        if WaitForMultipleObjects(2, either.as_ptr(), 0, INFINITE) == WAIT_FAILED {
            return Err(io::Error::last_os_error());
        }
        check(GetExitCodeProcess(page.as_raw_handle(), &mut code))?;
    }
    Ok(code)
}
