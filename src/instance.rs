//! Several Scribe windows can run side by side, each locked to its own
//! document or browser tab. The first one keeps the global hotkeys and the
//! usual settings file; the others are numbered and keep their own settings.

use std::path::PathBuf;

#[cfg_attr(not(windows), allow(dead_code))]
pub const MAX: u32 = 8;

/// Take the lowest free number, 1 for the first Scribe running.
pub fn claim() -> u32 {
    imp::claim()
}

/// Where window `n` keeps its settings. Window 1 uses eframe's usual file.
/// A window opened for the first time starts from window 1's look, size and
/// speed, without its text or name. Returns the path and whether it was just made.
pub fn settings_path(n: u32) -> (Option<PathBuf>, bool) {
    if n <= 1 {
        return (None, false);
    }
    let Some(base) = eframe::storage_dir("Scribe") else {
        return (None, false);
    };
    let dir = base.join(format!("window-{n}"));
    let file = dir.join("app.ron");
    let fresh = !file.exists();
    if fresh {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::copy(base.join("app.ron"), &file);
    }
    (Some(file), fresh)
}

/// Start another copy of this program.
pub fn open_another() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(exe).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// The name a window goes by until you give it one.
pub fn name(n: u32) -> String {
    format!("Scribe {n}")
}

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    pub fn claim() -> u32 {
        for n in 1..=super::MAX {
            let name: Vec<u16> = format!("Local\\scribe-window-{n}\0").encode_utf16().collect();
            let h = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
            if h.is_null() {
                continue;
            }
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                unsafe { CloseHandle(h) };
                continue;
            }
            // The handle stays open until we exit, which frees the number.
            return n;
        }
        super::MAX + 1
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn claim() -> u32 {
        1
    }
}
