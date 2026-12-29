//! Whether Windows starts it when the user signs in: a line in the user's own "Run" list, put there only when asked.

use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW};
use windows::core::{PCWSTR, w};

use crate::win::wide;

const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("Mine Context");

fn line() -> Option<Vec<u16>> {
    Some(wide(&format!("\"{}\"", std::env::current_exe().ok()?.display())))
}

/// On only if it is this very program: one moved elsewhere is put in anew.
pub fn is_on() -> bool {
    let mut buf = [0u16; 1024];
    let mut n = size_of_val(&buf) as u32;
    let read = unsafe { RegGetValueW(HKEY_CURRENT_USER, KEY, NAME, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut n)) };
    read.is_ok() && line().is_some_and(|l| buf[..(n as usize / 2).min(buf.len())] == l[..])
}

pub fn set(on: bool) {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, NAME);
        } else if let Some(l) = line() {
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, KEY, NAME, REG_SZ.0, Some(l.as_ptr().cast()), size_of_val(&l[..]) as u32);
        }
    }
}
