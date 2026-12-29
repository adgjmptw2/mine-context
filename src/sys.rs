//! Asking Windows about programs and their windows.

use std::collections::HashMap;

use windows::Win32::Foundation::{CloseHandle, FILETIME, HWND, LPARAM, RECT, SYSTEMTIME, WAIT_TIMEOUT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject};
use windows::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongW, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, MONITORINFOF_PRIMARY, WS_EX_TOOLWINDOW};
use windows::core::{BOOL, PWSTR};

use crate::dock::{Rect, Screen};

/// When program `pid` was started (FILETIME), if it still runs.
pub fn started(pid: u32) -> Option<u64> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid).ok()?;
        let (mut from, mut a, mut b, mut c) = <(FILETIME, FILETIME, FILETIME, FILETIME)>::default();
        let known = GetProcessTimes(h, &mut from, &mut a, &mut b, &mut c).is_ok();
        // Ended, but somebody still holds on to it.
        let runs = WaitForSingleObject(h, 0) == WAIT_TIMEOUT;
        let _ = CloseHandle(h);
        (known && runs).then_some((from.dwHighDateTime as u64) << 32 | from.dwLowDateTime as u64)
    }
}

/// Its file's name, in small letters. One that was renamed while it runs (a new version put in its place) has the new
/// name.
fn exe(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let known = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(h);
        let path = known.then(|| String::from_utf16_lossy(&buf[..n as usize]))?;
        Some(path.rsplit(['\\', '/']).next()?.to_lowercase())
    }
}

/// Whether a window is a program's own (not a menu, a hint or a box that belongs to another).
fn is_main(w: HWND) -> bool {
    unsafe {
        IsWindowVisible(w).as_bool()
            && GetWindow(w, GW_OWNER).is_err()
            && GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0
            && GetWindowTextLengthW(w) > 0
    }
}

pub fn pid_of(w: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(w, Some(&mut pid)) };
    pid
}

/// All programs' windows, the front one first.
fn windows() -> Vec<HWND> {
    unsafe extern "system" fn each(w: HWND, to: LPARAM) -> BOOL {
        if is_main(w) {
            unsafe { (*(to.0 as *mut Vec<HWND>)).push(w) };
        }
        true.into()
    }
    let mut all = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&raw mut all as isize));
    }
    all
}

/// Whether it may be a Claude Code, where its note does not say when it was started.
pub fn like_claude(pid: u32) -> bool {
    exe(pid).is_some_and(|n| ["claude", "node", "bun"].iter().any(|k| n.starts_with(k)))
}

/// The window a program (started then) runs in: that of the nearest one above it that has any. Explorer is above all
/// that was started from the desktop, and its windows are folders.
pub fn window_above(pid: u32, since: u64) -> Option<HWND> {
    let mut parents = HashMap::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        while more {
            parents.insert(e.th32ProcessID, e.th32ParentProcessID);
            more = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    let mut own: HashMap<u32, HWND> = HashMap::new();
    for w in windows() {
        own.entry(pid_of(w)).or_insert(w);
    }
    let (mut at, mut from) = (pid, started(pid).filter(|s| since == 0 || *s == since)?);
    for _ in 0..16 {
        if let Some(w) = own.get(&at) {
            return Some(*w);
        }
        at = *parents.get(&at)?;
        // Started later than its child: another program that got the number of the one that is gone.
        let began = started(at)?;
        if began > from || exe(at)? == "explorer.exe" {
            return None;
        }
        from = began;
    }
    None
}

/// In ms since 1970.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// When this day began here (ms since 1970).
pub fn midnight() -> u64 {
    let (mut utc, mut at) = (SYSTEMTIME::default(), FILETIME::default());
    unsafe {
        let now = GetLocalTime();
        let day = SYSTEMTIME { wYear: now.wYear, wMonth: now.wMonth, wDay: now.wDay, ..Default::default() };
        if TzSpecificLocalTimeToSystemTime(None, &day, &mut utc).is_err() || SystemTimeToFileTime(&utc, &mut at).is_err() {
            return 0;
        }
    }
    // Counted from 1601, in tenths of a microsecond.
    (((at.dwHighDateTime as u64) << 32 | at.dwLowDateTime as u64) / 10_000).saturating_sub(11_644_473_600_000)
}

/// On another virtual desktop.
pub fn cloaked(w: HWND) -> bool {
    let mut v = 0u32;
    unsafe { DwmGetWindowAttribute(w, DWMWA_CLOAKED, (&raw mut v).cast(), 4).is_ok() && v != 0 }
}

/// The first one first.
pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, to: LPARAM) -> BOOL {
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if unsafe { GetMonitorInfoW(m, &mut i) }.as_bool() {
            let of = |r: RECT| Rect::new(r.left, r.top, r.right, r.bottom);
            let (mut x, mut y) = (96, 96);
            let _ = unsafe { GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
            let s = Screen { all: of(i.rcMonitor), work: of(i.rcWork), scale: x.max(96) as f32 / 96. };
            let all = unsafe { &mut *(to.0 as *mut Vec<Screen>) };
            if i.dwFlags & MONITORINFOF_PRIMARY != 0 { all.insert(0, s) } else { all.push(s) }
        }
        true.into()
    }
    let mut all: Vec<Screen> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut all as isize));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_program_runs_and_one_that_ended_does_not() {
        assert!(started(std::process::id()).is_some_and(|t| t > 130_000_000_000_000_000));
        let mut c = std::process::Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
        c.wait().unwrap();
        // Still held on to by `c`.
        assert_eq!(started(c.id()), None);
    }

    #[test]
    fn today_began_less_than_a_day_and_an_hour_ago() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        // An hour more, where the clock was put back that night.
        assert!(midnight() <= now && now - midnight() < 25 * 3_600_000 && midnight() % 900_000 == 0, "{}", midnight());
    }
}
