//! Small questions to Windows: the time here, the user's way to write it, animations and
//! transparency, the address of this computer, and how much memory Aegis uses.
//!
//! Declared here because the features of `windows-sys` that have them would rebuild the engine.

use std::ffi::c_void;
use std::net::IpAddr;
use std::ptr::{null, null_mut};

use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, IDLE_PRIORITY_CLASS, MEMORY_PRIORITY_INFORMATION, MEMORY_PRIORITY_LOW,
    MEMORY_PRIORITY_NORMAL, NORMAL_PRIORITY_CLASS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    ProcessMemoryPriority, ProcessPowerThrottling, SetPriorityClass, SetProcessInformation,
};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SystemTime {
    year: u16,
    month: u16,
    weekday: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    id: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    file: [u16; 260],
}

#[repr(C)]
#[derive(Default)]
struct Memory {
    size: u32,
    faults: u32,
    peak_working_set: usize,
    working_set: usize,
    pools: [usize; 4],
    pagefile: usize,
    peak_pagefile: usize,
}

/// `SOCKADDR_INET` of Windows: the kind of address, a port, then the address itself.
#[repr(C, align(4))]
#[derive(Default)]
struct SocketAddress {
    family: u16,
    port: u16,
    v4_or_flow: [u8; 4],
    v6: [u8; 16],
    scope: u32,
}

#[link(name = "iphlpapi")]
unsafe extern "system" {
    fn GetBestRoute2(
        interface: *const u64,
        index: u32,
        from: *const SocketAddress,
        to: *const SocketAddress,
        sort: u32,
        route: *mut [u64; 16],
        ours: *mut SocketAddress,
    ) -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SystemParametersInfoW(action: u32, number: u32, answer: *mut i32, save: u32) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        root: isize,
        key: *const u16,
        name: *const u16,
        kinds: u32,
        kind: *mut u32,
        answer: *mut c_void,
        size: *mut u32,
    ) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FileTimeToSystemTime(time: *const u64, answer: *mut SystemTime) -> i32;
    fn SystemTimeToTzSpecificLocalTime(
        zone: *const c_void,
        time: *const SystemTime,
        answer: *mut SystemTime,
    ) -> i32;
    fn GetDateFormatEx(
        locale: *const u16,
        flags: u32,
        date: *const SystemTime,
        format: *const u16,
        text: *mut u16,
        size: i32,
        calendar: *const u16,
    ) -> i32;
    fn GetTimeFormatEx(
        locale: *const u16,
        flags: u32,
        time: *const SystemTime,
        format: *const u16,
        text: *mut u16,
        size: i32,
    ) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> *mut c_void;
    fn Process32FirstW(snapshot: *mut c_void, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: *mut c_void, entry: *mut ProcessEntry) -> i32;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn K32GetProcessMemoryInfo(process: *mut c_void, answer: *mut Memory, size: u32) -> i32;
}

/// The address of this computer that Windows would use on the way to `ip`. Sends nothing.
pub fn address_towards(ip: IpAddr) -> Option<IpAddr> {
    const V4: u16 = 2;
    const V6: u16 = 23;
    let mut to = SocketAddress::default();
    match ip {
        IpAddr::V4(ip) => (to.family, to.v4_or_flow) = (V4, ip.octets()),
        IpAddr::V6(ip) => (to.family, to.v6) = (V6, ip.octets()),
    }
    let (mut route, mut ours) = ([0; 16], SocketAddress::default());
    // SAFETY: Windows reads `to` and writes the two answers. A `MIB_IPFORWARD_ROW2` has 104
    // bytes, and `route` 128. What is null may be.
    let failed = unsafe { GetBestRoute2(null(), 0, null(), &to, 0, &mut route, &mut ours) };
    match ours.family {
        _ if failed != 0 => None,
        V4 => Some(ours.v4_or_flow.into()),
        V6 => Some(ours.v6.into()),
        _ => None,
    }
}

/// How far the wheel goes with each step, as the user chose it in Windows: letters to the side, and
/// lines up or down. `u32::MAX` means a whole page.
pub fn lines_each_step() -> (u32, u32) {
    const SPI_GETWHEELSCROLLLINES: u32 = 0x0068;
    const SPI_GETWHEELSCROLLCHARS: u32 = 0x006c;
    let read = |what| {
        let mut count = 3;
        // SAFETY: Windows writes one number to where the pointer leads.
        unsafe { SystemParametersInfoW(what, 0, &mut count, 0) };
        count.cast_unsigned()
    };
    (read(SPI_GETWHEELSCROLLCHARS), read(SPI_GETWHEELSCROLLLINES))
}

/// Whether the user left "Animation effects" on in the settings of Windows.
pub fn animations() -> bool {
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    let mut on = 1;
    // SAFETY: this question writes one BOOL. If it fails, `on` stays as it is.
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on, 0) };
    on != 0
}

/// Whether the user left "Transparency effects" on in the settings of Windows.
pub fn transparency() -> bool {
    /// The part of the registry that belongs to the user, and a filter for numbers of 32 bits.
    const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const RRF_RT_REG_DWORD: u32 = 0x10;
    let key = windows_sys::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let name = windows_sys::w!("EnableTransparency");
    let (mut on, mut size) = (1_u32, 4_u32);
    // SAFETY: both names end with a zero, and the answer is one number, whose size is passed. If
    // it fails, `on` stays as it is.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut on).cast(),
            &mut size,
        )
    };
    on != 0
}

/// A moment on the clock of this computer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Local(SystemTime);

impl From<u64> for Local {
    /// Takes seconds since 1970.
    fn from(seconds: u64) -> Self {
        // Windows counts tenths of microseconds since 1601.
        let ticks = seconds
            .saturating_add(11_644_473_600)
            .saturating_mul(10_000_000);
        let (mut utc, mut local) = (SystemTime::default(), SystemTime::default());
        // SAFETY: a FILETIME is one 64 bit number on this processor, and both answers have
        // room for a SYSTEMTIME. Without a zone, Windows uses that of the computer.
        let known = unsafe {
            FileTimeToSystemTime(&ticks, &mut utc) != 0
                && SystemTimeToTzSpecificLocalTime(null(), &utc, &mut local) != 0
        };
        Self(if known { local } else { utc })
    }
}

impl Local {
    /// From 0 to 23.
    pub fn hour(self) -> u16 {
        self.0.hour
    }

    /// `2026-12-24 14:05`
    pub fn iso(self) -> String {
        format!("{} {}", self.iso_day(), self.iso_time())
    }

    fn iso_day(self) -> String {
        let t = self.0;
        format!("{:04}-{:02}-{:02}", t.year, t.month, t.day)
    }

    fn iso_time(self) -> String {
        format!("{:02}:{:02}", self.0.hour, self.0.minute)
    }

    /// The time of day, as Windows is set to write it.
    pub fn time(self, iso: bool) -> String {
        const NO_SECONDS: u32 = 2;
        let windows = || {
            // SAFETY: the buffer is passed with its size. A null locale is the user's own.
            text(|buffer, size| unsafe {
                GetTimeFormatEx(null(), NO_SECONDS, &self.0, null(), buffer, size)
            })
        };
        let own = if iso { None } else { windows() };
        own.unwrap_or_else(|| self.iso_time())
    }

    /// The day, as Windows is set to write it.
    pub fn day(self, iso: bool) -> String {
        const LONG: u32 = 2;
        let windows = || {
            // SAFETY: as above.
            text(|buffer, size| unsafe {
                GetDateFormatEx(null(), LONG, &self.0, null(), buffer, size, null())
            })
        };
        let own = if iso { None } else { windows() };
        own.unwrap_or_else(|| self.iso_day())
    }

    fn is_same_day(self, other: Self) -> bool {
        self.iso_day() == other.iso_day()
    }
}

fn text(ask: impl Fn(*mut u16, i32) -> i32) -> Option<String> {
    let mut buffer = [0u16; 100];
    let length = ask(buffer.as_mut_ptr(), buffer.len() as i32);
    // The length counts the zero at the end.
    let length = usize::try_from(length).ok()?.checked_sub(1)?;
    String::from_utf16(buffer.get(..length)?).ok()
}

/// "Today", "Yesterday", or the day.
pub fn day_name(time: u64, now: u64, iso: bool) -> String {
    let day = Local::from(time);
    if day.is_same_day(now.into()) {
        "Today".into()
    } else if day.is_same_day(now.saturating_sub(86_400).into()) {
        "Yesterday".into()
    } else {
        day.day(iso)
    }
}

/// Memory that is in use by this process, and by the ones it started for pages. The number
/// is that of processes.
pub struct Usage {
    pub own_bytes: u64,
    pub page_bytes: u64,
    pub page_processes: usize,
}

pub fn usage() -> Usage {
    let own = std::process::id();
    let mut family = Vec::new();
    for (id, parent) in processes() {
        family.push((id, parent));
    }
    // A page has two processes: one that starts it, and the one in the sandbox.
    let children = |of: u32| family.iter().filter(move |(_, parent)| *parent == of);
    let pages: Vec<u32> = children(own)
        .flat_map(|(id, _)| std::iter::once(*id).chain(children(*id).map(|(id, _)| *id)))
        .collect();
    Usage {
        own_bytes: memory(own),
        page_bytes: pages.iter().map(|id| memory(*id)).sum(),
        page_processes: pages.len(),
    }
}

/// The processes of this program, each with the one that started it.
fn processes() -> Vec<(u32, u32)> {
    const PROCESSES: u32 = 2;
    let mut found = Vec::new();
    // SAFETY: the entry carries its size, and the snapshot is closed after its last use.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(PROCESSES, 0);
        if snapshot as isize == -1 {
            return found;
        }
        let mut entry: ProcessEntry = std::mem::zeroed();
        entry.size = size_of::<ProcessEntry>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            found.push((entry.id, entry.parent));
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    found
}

/// Zero when Windows does not tell.
fn memory(process: u32) -> u64 {
    const LIMITED_QUESTIONS: u32 = 0x1000;
    let mut answer = Memory::default();
    // SAFETY: the answer is passed with its size, and the handle is closed.
    unsafe {
        let handle = OpenProcess(LIMITED_QUESTIONS, 0, process);
        if !handle.is_null() {
            K32GetProcessMemoryInfo(handle, &mut answer, size_of::<Memory>() as u32);
            CloseHandle(handle);
        }
    }
    answer.working_set as u64
}

/// Tells Windows that nobody waits for this process, or that somebody does again. It then runs on the
/// slow, cool cores of the processor and after all others, and gives its memory away first. The Task
/// Manager shows it as "Efficiency mode".
pub fn less_power(less: bool) {
    let power = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        // Windows decides by itself if nothing is named here.
        ControlMask: if less {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        },
        StateMask: if less {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        },
    };
    let memory = MEMORY_PRIORITY_INFORMATION {
        MemoryPriority: if less {
            MEMORY_PRIORITY_LOW
        } else {
            MEMORY_PRIORITY_NORMAL
        },
    };
    let priority = if less {
        IDLE_PRIORITY_CLASS
    } else {
        NORMAL_PRIORITY_CLASS
    };
    // SAFETY: plain calls for this process, with values that outlive them. Older versions of Windows
    // refuse the first one, and then it runs as before.
    unsafe {
        let own = GetCurrentProcess();
        let power_size = size_of_val(&power) as u32;
        SetProcessInformation(
            own,
            ProcessPowerThrottling,
            (&raw const power).cast(),
            power_size,
        );
        let memory_size = size_of_val(&memory) as u32;
        SetProcessInformation(
            own,
            ProcessMemoryPriority,
            (&raw const memory).cast(),
            memory_size,
        );
        SetPriorityClass(own, priority);
    }
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_knows_its_own_addresses() {
        let own = |ip: &str| address_towards(ip.parse().unwrap());
        assert_eq!(own("127.0.0.1"), Some("127.0.0.1".parse().unwrap()));
        assert_eq!(own("::1"), Some("::1".parse().unwrap()));
        // The way to its address in the network ends here. Without a network there is none.
        if let Some(ours) = own("93.184.216.1") {
            assert_eq!(address_towards(ours), Some(ours));
        }
    }

    /// Asked for in `branding/aegis.manifest`. Windows before 2020 does not know it.
    #[test]
    fn the_newer_memory_manager_is_on() {
        unsafe extern "system" {
            fn GetProcessHeap() -> *const u32;
        }
        // SAFETY: Both kinds begin with more than this, and mark themselves at this place.
        let mark = unsafe { GetProcessHeap().add(4).read() };
        assert_eq!(mark, 0xddee_ddee);
    }

    #[test]
    fn days_have_names_and_times_are_written() {
        let now = now();
        assert_eq!(day_name(now, now, true), "Today");
        assert_eq!(day_name(now - 86_400, now, true), "Yesterday");
        let old = day_name(1_000_000_000, now, true);
        assert!(
            ["2001-09-08", "2001-09-09"].contains(&old.as_str()),
            "{old}"
        );
        assert!(day_name(1_000_000_000, now, false).contains("2001"));
        assert!(!Local::from(now).time(false).is_empty());
        assert_eq!(Local::from(now).iso().len(), 16);
    }

    #[test]
    fn this_process_uses_memory() {
        assert!(usage().own_bytes > 1 << 20);
    }
}
