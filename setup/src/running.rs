//! Finds the windows and processes of the installed Aegis, so that nobody has to look for them.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, TRUE, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows::core::{BOOL, PWSTR};

/// An Aegis without a window has saved everything long before.
const HANGS: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });

/// Asks every window of a program to close.
pub struct Closing {
    program: PathBuf,
    asked: HashSet<isize>,
    /// Since when it runs without any window.
    hidden: Option<Instant>,
}

impl Closing {
    pub fn new(program: &Path) -> Self {
        Self {
            program: fs::canonicalize(program).unwrap_or(program.into()),
            asked: HashSet::new(),
            hidden: None,
        }
    }

    /// Asks each window once, as the X does. It may still ask the user about a download. What
    /// hangs without a window is ended, because nobody could close it.
    pub fn go_on(&mut self) {
        let windows = self.windows();
        for window in &windows {
            if self.asked.insert(window.0 as isize) {
                // SAFETY: a message without data.
                let _ = unsafe { PostMessageW(Some(*window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
        }
        if !windows.is_empty() {
            self.hidden = None;
        } else if self.hidden.get_or_insert_with(Instant::now).elapsed() > HANGS {
            self.hidden = None;
            for process in processes() {
                if self.is_program(process) {
                    end(process);
                }
            }
        }
    }

    /// The windows of the program that somebody can see.
    pub fn windows(&self) -> Vec<HWND> {
        let mut all: Vec<HWND> = Vec::new();
        // SAFETY: Windows calls `collect` only during this call, with the list above.
        let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut all as isize)) };
        all.retain(|window| {
            let mut process = 0;
            // SAFETY: only asks. The window may be gone already.
            let visible = unsafe {
                GetWindowThreadProcessId(*window, Some(&mut process));
                IsWindowVisible(*window).as_bool()
            };
            visible && self.is_program(process)
        });
        all
    }

    fn is_program(&self, process: u32) -> bool {
        program_of(process)
            .and_then(|found| fs::canonicalize(found).ok())
            .is_some_and(|found| found == self.program)
    }
}

extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `windows` passes its list, which nothing else uses meanwhile.
    unsafe { (*(list.0 as *mut Vec<HWND>)).push(window) };
    TRUE
}

fn program_of(process: u32) -> Option<PathBuf> {
    let mut path = [0; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the buffer and its length outlive the call, and the handle is closed once.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let path = PWSTR(path.as_mut_ptr());
        let found = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, path, &mut length);
        let _ = CloseHandle(handle);
        found.ok()?;
    }
    Some(String::from_utf16(&path[..length as usize]).ok()?.into())
}

fn processes() -> Vec<u32> {
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut all = Vec::new();
    // SAFETY: the entry has the size that it names, and the handle is closed once.
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return all;
        };
        let mut next = Process32FirstW(list, &mut entry);
        while next.is_ok() {
            all.push(entry.th32ProcessID);
            next = Process32NextW(list, &mut entry);
        }
        let _ = CloseHandle(list);
    }
    all
}

fn end(process: u32) {
    // SAFETY: the handle is closed once. A process that is gone already gives none.
    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_TERMINATE, false, process) {
            let _ = TerminateProcess(handle, 1);
            let _ = CloseHandle(handle);
        }
    }
}
