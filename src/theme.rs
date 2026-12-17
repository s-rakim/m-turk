//! Look and feel: a white and blue light theme, and the "liquid glass" panel
//! (blurred backdrop from Windows, plus a glossy tint and rim drawn by us).

use eframe::egui::{
    self, epaint::Mesh, Color32, CornerRadius, FontDefinitions, Pos2, Rect, Stroke, Vec2,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
pub const BLUE: Color32 = Color32::from_rgb(0x00, 0x82, 0xC9);
pub const BLUE_DARK: Color32 = Color32::from_rgb(0x00, 0x6A, 0xA3);
pub const BLUE_TINT: Color32 = Color32::from_rgb(0xE5, 0xF2, 0xFA);
pub const TEXT: Color32 = Color32::from_rgb(0x22, 0x22, 0x22);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x5E, 0x63, 0x6B);
pub const BORDER: Color32 = Color32::from_rgb(0xD5, 0xDB, 0xE1);
pub const WARN: Color32 = Color32::from_rgb(0xB8, 0x6E, 0x00);

/// Use the system UI font on Windows when it's there; egui's bundled fonts
/// stay as the fallback (and supply the icons).
pub fn install_fonts(ctx: &egui::Context) {
    #[allow(unused_mut)]
    let mut fonts = FontDefinitions::default();
    #[cfg(windows)]
    {
        use eframe::egui::FontData;
        use std::sync::Arc;
        let dir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
        if let Ok(bytes) = std::fs::read(format!(r"{dir}\Fonts\segoeui.ttf")) {
            fonts.font_data.insert("segoe".into(), Arc::new(FontData::from_owned(bytes)));
            if let Some(f) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                f.insert(0, "segoe".into());
            }
        }
    }
    ctx.set_fonts(fonts);
}

pub fn apply_visuals(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        let mut v = egui::Visuals::light();
        let pill = CornerRadius::same(255);

        v.override_text_color = None;
        v.hyperlink_color = BLUE;
        v.faint_bg_color = Color32::from_white_alpha(120);
        v.extreme_bg_color = Color32::from_white_alpha(170);
        v.text_edit_bg_color = Some(Color32::from_white_alpha(190));
        v.warn_fg_color = WARN;
        v.window_fill = Color32::from_rgb(0xF7, 0xF9, 0xFB);
        v.panel_fill = Color32::TRANSPARENT;
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius = CornerRadius::same(12);
        v.selection.bg_fill = BLUE;
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);

        let w = &mut v.widgets;
        w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        w.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_black_alpha(28));
        w.noninteractive.corner_radius = CornerRadius::same(10);

        w.inactive.weak_bg_fill = Color32::from_white_alpha(185);
        w.inactive.bg_fill = Color32::from_rgb(0xDD, 0xE4, 0xEA);
        w.inactive.bg_stroke = Stroke::new(1.0, Color32::from_black_alpha(22));
        w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        w.inactive.corner_radius = pill;

        w.hovered.weak_bg_fill = BLUE_TINT;
        w.hovered.bg_fill = BLUE_TINT;
        w.hovered.bg_stroke = Stroke::new(1.0, BLUE);
        w.hovered.fg_stroke = Stroke::new(1.5, BLUE_DARK);
        w.hovered.corner_radius = pill;
        w.hovered.expansion = 0.0;

        w.active.weak_bg_fill = Color32::from_rgb(0xCC, 0xE6, 0xF4);
        w.active.bg_fill = BLUE;
        w.active.bg_stroke = Stroke::new(1.0, BLUE_DARK);
        w.active.fg_stroke = Stroke::new(1.5, BLUE_DARK);
        w.active.corner_radius = pill;
        w.active.expansion = 0.0;

        w.open.weak_bg_fill = BLUE_TINT;
        w.open.corner_radius = pill;

        style.visuals = v;
        style.spacing.button_padding = Vec2::new(10.0, 4.0);
        style.spacing.item_spacing = Vec2::new(8.0, 7.0);
        style.spacing.slider_rail_height = 5.0;
    });
}

/// A primary (filled blue) button.
pub fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text.to_string()).color(Color32::WHITE).strong())
        .fill(BLUE)
        .stroke(Stroke::new(1.0, BLUE_DARK))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Outline {
    Rect { radius: f32 },
    Ellipse,
}

/// Points around the HUD's outline, clockwise from the top-left.
pub fn outline(rect: Rect, kind: Outline) -> Vec<Pos2> {
    match kind {
        Outline::Ellipse => {
            let c = rect.center();
            let r = rect.width().min(rect.height()) / 2.0;
            (0..96)
                .map(|i| {
                    let a = -PI + TAU * i as f32 / 96.0;
                    c + r * Vec2::new(a.cos(), a.sin())
                })
                .collect()
        }
        Outline::Rect { radius } => {
            let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
            if r < 0.5 {
                return vec![rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
            }
            let steps = ((r / 2.0).ceil() as usize).clamp(4, 24);
            let corners = [
                (Pos2::new(rect.left() + r, rect.top() + r), PI),
                (Pos2::new(rect.right() - r, rect.top() + r), PI + FRAC_PI_2),
                (Pos2::new(rect.right() - r, rect.bottom() - r), 0.0),
                (Pos2::new(rect.left() + r, rect.bottom() - r), FRAC_PI_2),
            ];
            let mut pts = Vec::with_capacity(4 * (steps + 1));
            for (c, start) in corners {
                for i in 0..=steps {
                    let a = start + FRAC_PI_2 * i as f32 / steps as f32;
                    pts.push(c + r * Vec2::new(a.cos(), a.sin()));
                }
            }
            pts
        }
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn white(alpha: f32) -> Color32 {
    Color32::from_white_alpha((alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

/// The glass itself. `clarity` is the opacity setting: low = see-through,
/// high = frosted white.
pub fn paint_glass(painter: &egui::Painter, rect: Rect, kind: Outline, clarity: f32) {
    let pts = outline(rect, kind);
    let center = rect.center();
    let (top, bottom) = (rect.top(), rect.bottom());
    let h = (bottom - top).max(1.0);

    let base = lerp(0.18, 0.88, clarity);
    // Brighter towards the top, like light catching curved glass, and a
    // faint cool tint lower down that gives the glass some body.
    let tint = |p: Pos2| {
        let t = ((p.y - top) / h).clamp(0.0, 1.0);
        let sheen = (1.0 - t).powf(2.2) * 0.28;
        let a = (base + sheen).clamp(0.0, 1.0);
        let r = lerp(255.0, 226.0, t * t) as u8;
        let g = lerp(255.0, 239.0, t * t) as u8;
        let b = lerp(255.0, 250.0, t * t) as u8;
        Color32::from_rgba_unmultiplied(r, g, b, (a * 255.0) as u8)
    };

    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, tint(center));
    for p in &pts {
        mesh.colored_vertex(*p, tint(*p));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    painter.add(egui::Shape::mesh(mesh));

    // Rims: a dark hairline outside, a bright highlight just inside that
    // fades from the top edge to the bottom.
    let ring = |pts: &[Pos2], color_at: &dyn Fn(Pos2) -> Color32, width: f32| {
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            let mid = Pos2::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
            painter.line_segment([a, b], Stroke::new(width, color_at(mid)));
        }
    };
    let outer = outline(rect.shrink(0.5), kind);
    ring(&outer, &|_| Color32::from_black_alpha(40), 1.0);
    let inner = outline(rect.shrink(1.6), shrink_kind(kind, 1.1));
    ring(
        &inner,
        &|p| {
            let t = (p.y - top) / h;
            white(lerp(0.95, 0.30, t))
        },
        1.3,
    );
}

fn shrink_kind(kind: Outline, by: f32) -> Outline {
    match kind {
        Outline::Rect { radius } => Outline::Rect { radius: (radius - by).max(0.0) },
        k => k,
    }
}

/// Region and backdrop plumbing for the real window (Windows only).
#[cfg(windows)]
pub mod native {
    use super::Outline;
    use std::ffi::c_void;
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        CreateEllipticRgn, CreateRectRgn, CreateRoundRectRgn, SetWindowRgn,
    };

    /// Clip the window to the HUD's shape so the blur, clicks and Windows'
    /// own corner rounding all follow it. Sizes are physical pixels.
    pub fn set_shape(hwnd: usize, kind: Outline, w: i32, h: i32, radius_px: i32) {
        if hwnd == 0 || w <= 0 || h <= 0 {
            return;
        }
        let hwnd = hwnd as *mut c_void;
        unsafe {
            let pref: i32 = DWMWCP_DONOTROUND;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                &pref as *const i32 as *const c_void,
                4,
            );
            let rgn = match kind {
                Outline::Ellipse => {
                    let d = w.min(h);
                    CreateEllipticRgn(0, 0, d + 1, d + 1)
                }
                Outline::Rect { .. } if radius_px <= 0 => CreateRectRgn(0, 0, w, h),
                Outline::Rect { .. } => {
                    let d = (radius_px * 2).min(w).min(h);
                    CreateRoundRectRgn(0, 0, w + 1, h + 1, d, d)
                }
            };
            SetWindowRgn(hwnd, rgn, 1);
        }
    }
}

#[cfg(not(windows))]
pub mod native {
    use super::Outline;
    pub fn set_shape(_hwnd: usize, _kind: Outline, _w: i32, _h: i32, _radius_px: i32) {}
}

#[cfg(windows)]
fn windows_build() -> u32 {
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    let mut v: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
    v.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
    if unsafe { RtlGetVersion(&mut v) } == 0 {
        v.dwBuildNumber
    } else {
        0
    }
}

/// Turn the Windows blur behind the HUD on or off.
pub fn set_backdrop_blur(hwnd: usize, on: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
        use std::num::NonZeroIsize;
        struct H(usize);
        impl HasWindowHandle for H {
            fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
                let nz = NonZeroIsize::new(self.0 as isize).ok_or(HandleError::Unavailable)?;
                let raw = RawWindowHandle::Win32(Win32WindowHandle::new(nz));
                Ok(unsafe { WindowHandle::borrow_raw(raw) })
            }
        }
        if hwnd == 0 {
            return Err("no window".into());
        }
        if on {
            // Acrylic is the nicer frost, but on Windows 10 it stutters while
            // the window is dragged, so there we use the plain blur.
            let tint = Some((240, 246, 252, 60));
            if windows_build() >= 22621 {
                window_vibrancy::apply_acrylic(H(hwnd), tint)
                    .or_else(|_| window_vibrancy::apply_blur(H(hwnd), tint))
                    .map_err(|e| e.to_string())
            } else {
                window_vibrancy::apply_blur(H(hwnd), tint).map_err(|e| e.to_string())
            }
        } else {
            let _ = window_vibrancy::clear_acrylic(H(hwnd));
            let _ = window_vibrancy::clear_blur(H(hwnd));
            Ok(())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, on);
        Err("background blur needs Windows".into())
    }
}
