//! Mine Context: how full the context of each open Claude Code conversation is, and over it how fast the AIs answer, how
//! this PC does and how full their rules are, in a small window of its own.
//!
//! `--data=<folder>`: where its settings are (its own window, next to another one's). `--user=<folder>`: whose
//! conversations (a folder with `.claude`, `.codex` and so on in it). Both are for tests.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod bases;
mod claude;
mod counts;
mod dock;
mod follow;
mod homes;
mod keep;
mod look;
mod pc;
mod rules;
mod sql;
mod start_up;
mod sys;
mod top;
mod watch;
mod win;

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, LPARAM, WPARAM};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowW, MB_ICONERROR, MessageBoxW, PostMessageW};
use windows::core::{PCWSTR, w};

use homes::{Homes, Named, homes};

fn arg(name: &str) -> Option<PathBuf> {
    std::env::args().find_map(|a| a.strip_prefix(&format!("--{name}=")).map(PathBuf::from)).filter(|p| p.is_absolute())
}

fn main() {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
    let (given, whose) = (arg("data"), arg("user"));
    let class = given.as_deref().map_or("MineContext".into(), |d| format!("MineContext-{:x}", key(d)));
    // One for each settings folder: started again, the one that runs comes to the front.
    let name = win::wide(&format!("Local\\{class}"));
    unsafe {
        let one = CreateMutexW(None, false, PCWSTR(name.as_ptr()));
        if one.is_ok() && GetLastError() == ERROR_ALREADY_EXISTS {
            let class = win::wide(&class);
            if let Ok(w) = FindWindowW(PCWSTR(class.as_ptr()), None) {
                let _ = AllowSetForegroundWindow(sys::pid_of(w));
                let _ = PostMessageW(Some(w), win::COME, WPARAM(0), LPARAM(0));
            }
            return;
        }
    }
    let all = move || match (&whose, env("USERPROFILE")) {
        (Some(u), _) => homes(u, Named::default()),
        (None, Some(u)) => homes(&u, Named { claude: env("CLAUDE_CONFIG_DIR"), codex: env("CODEX_HOME"), headroom: env("HEADROOM_HOME"), local: env("LOCALAPPDATA"), share: env("XDG_DATA_HOME") }),
        (None, None) => Homes::default(),
    };
    let data = given.or_else(|| env("LOCALAPPDATA").map(|d| d.join("Mine Context"))).unwrap_or_else(|| std::env::temp_dir().join("Mine Context"));
    if let Err(e) = win::run(&class, data, all) {
        let text = win::wide(&format!("창을 열지 못했어요.\n{e}"));
        unsafe { MessageBoxW(None, PCWSTR(text.as_ptr()), w!("Mine Context"), MB_ICONERROR) };
    }
}

fn key(p: &Path) -> u64 {
    p.to_string_lossy().to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}
