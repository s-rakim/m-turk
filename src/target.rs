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
    /// Set when the window is a browser and the extension gave us a tab.
    pub tab: Option<i64>,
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
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, EnumWindows, GetClassNameW, GetCursorPos, GetWindowRect, IsWindowVisible,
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
        Some(LockTarget { window: fg, focus: focus_of(fg), title: window_title(fg), tab: None })
    }

    /// Chrome, Edge, Brave and friends: they ignore posted keystrokes while in
    /// the background, so they go through the extension instead.
    pub fn is_chromium_browser(hwnd: usize) -> bool {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        if !class_name(hwnd).starts_with("Chrome_WidgetWin") {
            return false;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(h(hwnd), &mut pid) };
        let proc = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if proc.is_null() {
            return false;
        }
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(proc, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) } != 0;
        unsafe { CloseHandle(proc) };
        if !ok {
            return false;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
        let exe = path.rsplit('\\').next().unwrap_or("");
        matches!(exe, "chrome.exe" | "msedge.exe" | "brave.exe" | "vivaldi.exe" | "opera.exe" | "chromium.exe")
    }

    /// A lock target for a window that may not be in front right now.
    pub fn capture_window(hwnd: usize) -> Option<LockTarget> {
        if hwnd == 0 || unsafe { IsWindow(h(hwnd)) } == 0 {
            return None;
        }
        Some(LockTarget { window: hwnd, focus: focus_of(hwnd), title: window_title(hwnd), tab: None })
    }

    fn focus_of(window: usize) -> usize {
        let tid = unsafe { GetWindowThreadProcessId(h(window), std::ptr::null_mut()) };
        let mut gti: GUITHREADINFO = unsafe { zeroed() };
        gti.cbSize = size_of::<GUITHREADINFO>() as u32;
        if unsafe { GetGUIThreadInfo(tid, &mut gti) } != 0 && !gti.hwndFocus.is_null() {
            gti.hwndFocus as usize
        } else {
            text_child(window).unwrap_or(window)
        }
    }

    fn class_name(hwnd: usize) -> String {
        let mut buf = [0u16; 128];
        let n = unsafe { GetClassNameW(h(hwnd), buf.as_mut_ptr(), buf.len() as i32) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    /// The text box inside a window we never saw focused (Notepad, Word, plain
    /// edit controls), for when the app won't tell us which control has focus.
    fn text_child(window: usize) -> Option<usize> {
        const KNOWN: [&str; 5] = ["RichEditD2DPT", "RICHEDIT50W", "Edit", "_WwG", "Scintilla"];
        unsafe extern "system" fn visit(child: HWND, found: LPARAM) -> BOOL {
            let out = unsafe { &mut *(found as *mut usize) };
            let class = class_name(child as usize);
            if KNOWN.contains(&class.as_str()) || class.to_lowercase().contains("edit") {
                *out = child as usize;
                return 0;
            }
            1
        }
        let mut found: usize = 0;
        unsafe { EnumChildWindows(h(window), Some(visit), &mut found as *mut usize as LPARAM) };
        (found != 0).then_some(found)
    }

    /// Lock onto the first visible window whose title contains `needle`.
    pub fn find_window(needle: &str) -> Option<LockTarget> {
        struct Search {
            needle: String,
            hit: usize,
        }
        unsafe extern "system" fn visit(w: HWND, data: LPARAM) -> BOOL {
            let s = unsafe { &mut *(data as *mut Search) };
            if unsafe { IsWindowVisible(w) } != 0
                && window_title(w as usize).to_lowercase().contains(&s.needle)
            {
                s.hit = w as usize;
                return 0;
            }
            1
        }
        let mut s = Search { needle: needle.to_lowercase(), hit: 0 };
        unsafe { EnumWindows(Some(visit), &mut s as *mut Search as LPARAM) };
        (s.hit != 0).then(|| LockTarget {
            window: s.hit,
            focus: focus_of(s.hit),
            title: window_title(s.hit),
            tab: None,
        })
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

    /// Enter and Tab go in as a key press. The app's own message loop turns
    /// the key-down into the matching character, so posting WM_CHAR as well
    /// would type it twice.
    fn post_key(hwnd: usize, vk: u16, scan: u32) -> Result<(), String> {
        let down = (1 | (scan << 16)) as isize;
        let up = (1 | (scan << 16) | 0xC000_0000) as i32 as isize;
        post(hwnd, WM_KEYDOWN, vk as usize, down)?;
        post(hwnd, WM_KEYUP, vk as usize, up)
    }

    pub fn post_char(t: &LockTarget, c: char) -> Result<(), String> {
        match c {
            '\r' => Ok(()),
            '\n' => post_key(t.focus, VK_RETURN, 0x1C),
            '\t' => post_key(t.focus, VK_TAB, 0x0F),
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

    /// The mouse pointer in screen pixels.
    pub fn cursor_pos() -> Option<(i32, i32)> {
        let mut p = POINT { x: 0, y: 0 };
        (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x, p.y))
    }

    /// A window's top-left corner in screen pixels.
    pub fn window_pos(hwnd: usize) -> Option<(i32, i32)> {
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        (unsafe { GetWindowRect(h(hwnd), &mut r) } != 0).then_some((r.left, r.top))
    }

    /// Move a window without activating it or changing its size or stacking.
    pub fn move_window(hwnd: usize, x: i32, y: i32) {
        unsafe {
            SetWindowPos(h(hwnd), std::ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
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
    pub fn capture_window(_hwnd: usize) -> Option<LockTarget> {
        None
    }
    pub fn is_chromium_browser(_hwnd: usize) -> bool {
        false
    }
    pub fn find_window(_needle: &str) -> Option<LockTarget> {
        None
    }
    pub fn post_char(_t: &LockTarget, _c: char) -> Result<(), String> {
        Err("locking to a window is Windows-only".into())
    }
    pub fn modifiers_held() -> bool {
        false
    }
    pub fn cursor_pos() -> Option<(i32, i32)> {
        None
    }
    pub fn window_pos(_hwnd: usize) -> Option<(i32, i32)> {
        None
    }
    pub fn move_window(_hwnd: usize, _x: i32, _y: i32) {}
    pub fn is_foreground(_own: usize) -> bool {
        false
    }
    pub fn set_no_activate(_hwnd: usize, _on: bool) {}
    pub fn attach_parent_console() {}
}

pub use imp::*;

/// Whether this build can lock onto a background window.
pub const CAN_LOCK: bool = cfg!(windows);
