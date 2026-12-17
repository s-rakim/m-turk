//! The frosted part of the glass. Windows 10 can't blur behind a window with
//! a custom shape, so Scribe does it itself: it grabs the bit of screen under
//! the HUD (Windows leaves the HUD itself out of that picture), shrinks and
//! blurs it, and paints it inside the HUD's outline a dozen times a second.

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::time::{Duration, Instant};

/// How much smaller than the window the captured picture is. Shrinking does
/// most of the blurring for free.
const SCALE: i32 = 6;
const FRAME: Duration = Duration::from_millis(80);

pub struct Backdrop {
    texture: Option<TextureHandle>,
    last: Option<Instant>,
    excluded: bool,
}

impl Backdrop {
    pub fn new() -> Self {
        Backdrop { texture: None, last: None, excluded: false }
    }

    /// Turn the effect on or off for this window. Returns false if this
    /// version of Windows can't keep the HUD out of its own capture.
    pub fn enable(&mut self, hwnd: usize, on: bool) -> bool {
        if on == self.excluded {
            return true;
        }
        let ok = imp::exclude_from_capture(hwnd, on);
        if ok {
            self.excluded = on;
        }
        if !on {
            self.texture = None;
        }
        ok || !on
    }

    /// The blurred picture to draw, refreshed when it's due.
    pub fn texture(&mut self, ctx: &egui::Context, hwnd: usize) -> Option<&TextureHandle> {
        if !self.excluded {
            return None;
        }
        let due = self.last.is_none_or(|t| t.elapsed() >= FRAME);
        if due {
            self.last = Some(Instant::now());
            if let Some((w, h, mut rgba)) = imp::capture_under(hwnd, SCALE) {
                blur(&mut rgba, w, h, 2);
                blur(&mut rgba, w, h, 2);
                vibrancy(&mut rgba, crate::theme::is_dark());
                let img = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                match &mut self.texture {
                    Some(t) => t.set(img, TextureOptions::LINEAR),
                    None => self.texture = Some(ctx.load_texture("scribe-backdrop", img, TextureOptions::LINEAR)),
                }
            }
        }
        ctx.request_repaint_after(FRAME);
        self.texture.as_ref()
    }
}

/// Livelier colour and a lift toward white (light theme) or black (dark),
/// so the frost reads as bright glass rather than a grey smear.
fn vibrancy(px: &mut [u8], dark: bool) {
    const SATURATE: f32 = 1.35;
    for p in px.chunks_exact_mut(4) {
        let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
        let l = 0.299 * r + 0.587 * g + 0.114 * b;
        for (i, c) in [r, g, b].into_iter().enumerate() {
            let v = l + (c - l) * SATURATE;
            let v = if dark { v * 0.62 } else { v * 0.66 + 255.0 * 0.34 };
            p[i] = v.clamp(0.0, 255.0) as u8;
        }
    }
}

/// Box blur, horizontal then vertical, in place.
fn blur(px: &mut [u8], w: usize, h: usize, r: usize) {
    if w == 0 || h == 0 {
        return;
    }
    let mut tmp = px.to_vec();
    let pass = |src: &[u8], dst: &mut [u8], len: usize, lines: usize, at: &dyn Fn(usize, usize) -> usize| {
        for line in 0..lines {
            for i in 0..len {
                let lo = i.saturating_sub(r);
                let hi = (i + r).min(len - 1);
                let n = (hi - lo + 1) as u32;
                let mut acc = [0u32; 3];
                for j in lo..=hi {
                    let o = at(line, j);
                    acc[0] += src[o] as u32;
                    acc[1] += src[o + 1] as u32;
                    acc[2] += src[o + 2] as u32;
                }
                let o = at(line, i);
                dst[o] = (acc[0] / n) as u8;
                dst[o + 1] = (acc[1] / n) as u8;
                dst[o + 2] = (acc[2] / n) as u8;
                dst[o + 3] = 255;
            }
        }
    };
    pass(px, &mut tmp, w, h, &|y, x| (y * w + x) * 4);
    pass(&tmp, px, h, w, &|x, y| (y * w + x) * 4);
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
        GetDC, GetDIBits, ReleaseDC, SelectObject, SetBrushOrgEx, SetStretchBltMode, StretchBlt,
        BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HALFTONE, SRCCOPY,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClientRect, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    };

    pub fn exclude_from_capture(hwnd: usize, on: bool) -> bool {
        if hwnd == 0 {
            return false;
        }
        let mode = if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
        unsafe { SetWindowDisplayAffinity(hwnd as *mut c_void, mode) != 0 }
    }

    /// The screen under the window's client area, shrunk by `scale`, as RGBA.
    pub fn capture_under(hwnd: usize, scale: i32) -> Option<(usize, usize, Vec<u8>)> {
        unsafe {
            let h = hwnd as *mut c_void;
            let mut rc: RECT = zeroed();
            if GetClientRect(h, &mut rc) == 0 {
                return None;
            }
            let (w, ht) = (rc.right - rc.left, rc.bottom - rc.top);
            if w <= 0 || ht <= 0 {
                return None;
            }
            let mut origin = POINT { x: 0, y: 0 };
            ClientToScreen(h, &mut origin);
            let (sw, sh) = ((w / scale).max(1), (ht / scale).max(1));

            let screen = GetDC(std::ptr::null_mut());
            let mem = CreateCompatibleDC(screen);
            let bmp = CreateCompatibleBitmap(screen, sw, sh);
            let old = SelectObject(mem, bmp);
            SetStretchBltMode(mem, HALFTONE);
            SetBrushOrgEx(mem, 0, 0, std::ptr::null_mut());
            let ok = StretchBlt(mem, 0, 0, sw, sh, screen, origin.x, origin.y, w, ht, SRCCOPY) != 0;

            let mut bmi: BITMAPINFO = zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: sw,
                biHeight: -sh, // top-down rows
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..zeroed()
            };
            let mut px = vec![0u8; (sw * sh * 4) as usize];
            let rows = if ok {
                GetDIBits(mem, bmp, 0, sh as u32, px.as_mut_ptr() as *mut c_void, &mut bmi, DIB_RGB_COLORS)
            } else {
                0
            };

            SelectObject(mem, old);
            DeleteObject(bmp);
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), screen);

            if rows == 0 {
                return None;
            }
            for p in px.chunks_exact_mut(4) {
                p.swap(0, 2); // BGRA -> RGBA
                p[3] = 255;
            }
            Some((sw as usize, sh as usize, px))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn exclude_from_capture(_hwnd: usize, _on: bool) -> bool {
        false
    }
    pub fn capture_under(_hwnd: usize, _scale: i32) -> Option<(usize, usize, Vec<u8>)> {
        None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn blur_keeps_flat_colour_flat() {
        let mut px = [10u8, 20, 30, 255].repeat(16 * 9);
        super::blur(&mut px, 16, 9, 2);
        assert!(px.chunks(4).all(|p| p == [10, 20, 30, 255]));
    }
}
