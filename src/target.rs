//! Window plumbing. Locked mode posts characters straight into one window's
//! message queue, so that window gets the text even while something else
//! (a movie, a game) is in front. Windows only; elsewhere these are stubs and
//! Scribe falls back to typing into the focused window.

#[derive(Clone, Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct LockTarget {
    /// Top-level window
    pub window: usize,
    /// The control inside it that had keyboard focus when we locked
    pub focus: usize,
    pub title: String,
}

#[cfg(windows)]
mod imp {
    use super::LockTarget;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RETURN, VK_RWIN, VK_TAB,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetAncestor, GetForegroundWindow, GetGUIThreadInfo, GetWindowLongPtrW, GetWindowTextW,
        GetWindowThreadProcessId, IsWindow, PostMessageW, SetWindowLongPtrW, SetWindowPos,
        GA_ROOT, GUITHREADINFO, GWL_EXSTYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, SWP_NOZORDER, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WS_EX_NOACTIVATE,
    };

    fn h(v: usize) -> *mut c_void {
        v as *mut c_void
    }

    fn root(hwnd: usize) -> usize {
        if hwnd == 0 {
            return 0;
        }
        unsafe { GetAncestor(h(hwnd), GA_ROOT) as usize }
    }

    pub fn window_title(hwnd: usize) -> String {
        let mut buf = [0u16; 256];
        let n = unsafe { GetWindowTextW(h(hwnd), buf.as_mut_ptr(), buf.len() as i32) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    /// Lock onto whatever window is in front right now (not our own HUD).
    pub fn capture_foreground(own: usize) -> Option<LockTarget> {
        let fg = unsafe { GetForegroundWindow() } as usize;
        if fg == 0 || root(fg) == root(own) {
            return None;
        }
        Some(LockTarget { window: fg, focus: focus_of(fg), title: window_title(fg) })
    }

    fn focus_of(window: usize) -> usize {
        let tid = unsafe { GetWindowThreadProcessId(h(window), std::ptr::null_mut()) };
        let mut gti: GUITHREADINFO = unsafe { zeroed() };
        gti.cbSize = size_of::<GUITHREADINFO>() as u32;
        if unsafe { GetGUIThreadInfo(tid, &mut gti) } != 0 && !gti.hwndFocus.is_null() {
            gti.hwndFocus as usize
        } else {
            window
        }
    }

    /// False once the locked window is gone. If only the inner control was
    /// replaced (browsers do this on navigation), re-find it.
    pub fn refresh(t: &mut LockTarget) -> bool {
        if unsafe { IsWindow(h(t.window)) } == 0 {
            return false;
        }
        if unsafe { IsWindow(h(t.focus)) } == 0 {
            t.focus = focus_of(t.window);
        }
        true
    }

    fn post(hwnd: usize, msg: u32, w: usize, l: isize) -> Result<(), String> {
        if unsafe { PostMessageW(h(hwnd), msg, w, l) } == 0 {
            Err(std::io::Error::last_os_error().to_string())
        } else {
            Ok(())
        }
    }

    fn post_key(hwnd: usize, vk: u16, scan: u32, ch: u16) -> Result<(), String> {
        let down = (1 | (scan << 16)) as isize;
        let up = (1 | (scan << 16) | 0xC000_0000) as i32 as isize;
        post(hwnd, WM_KEYDOWN, vk as usize, down)?;
        post(hwnd, WM_CHAR, ch as usize, down)?;
        post(hwnd, WM_KEYUP, vk as usize, up)
    }

    pub fn post_char(t: &LockTarget, c: char) -> Result<(), String> {
        match c {
            '\r' => Ok(()),
            '\n' => post_key(t.focus, VK_RETURN, 0x1C, 13),
            '\t' => post_key(t.focus, VK_TAB, 0x0F, 9),
            _ => {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units) {
                    post(t.focus, WM_CHAR, *u as usize, 1)?;
                }
                Ok(())
            }
        }
    }

    /// Ctrl, Alt or Win held: typing now would fire shortcuts instead of text.
    pub fn modifiers_held() -> bool {
        [VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
            .iter()
            .any(|&vk| unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000 != 0)
    }

    pub fn is_foreground(own: usize) -> bool {
        own != 0 && root(unsafe { GetForegroundWindow() } as usize) == root(own)
    }

    /// Clicking a no-activate window doesn't pull focus away from the app
    /// you're typing in, which is the whole point of the overlay.
    pub fn set_no_activate(hwnd: usize, on: bool) {
        if hwnd == 0 {
            return;
        }
        unsafe {
            let ex = GetWindowLongPtrW(h(hwnd), GWL_EXSTYLE);
            let bit = WS_EX_NOACTIVATE as isize;
            let next = if on { ex | bit } else { ex & !bit };
            if next != ex {
                SetWindowLongPtrW(h(hwnd), GWL_EXSTYLE, next);
                SetWindowPos(
                    h(hwnd),
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }

    pub fn attach_parent_console() {
        unsafe {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::LockTarget;

    pub fn capture_foreground(_own: usize) -> Option<LockTarget> {
        None
    }
    pub fn refresh(_t: &mut LockTarget) -> bool {
        false
    }
    pub fn post_char(_t: &LockTarget, _c: char) -> Result<(), String> {
        Err("locking to a window is Windows-only".into())
    }
    pub fn modifiers_held() -> bool {
        false
    }
    pub fn is_foreground(_own: usize) -> bool {
        false
    }
    pub fn set_no_activate(_hwnd: usize, _on: bool) {}
    pub fn attach_parent_console() {}
}

pub use imp::*;

/// Whether this build can lock onto a background window.
pub const CAN_LOCK: bool = cfg!(windows);
