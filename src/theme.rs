//! Look and feel: a white and blue light theme, and the "liquid glass" panel
//! (blurred backdrop from Windows, plus a glossy tint and rim drawn by us).

use eframe::egui::{
    self, epaint::Mesh, Color32, CornerRadius, FontDefinitions, Pos2, Rect, Stroke, Vec2,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static DARK: AtomicBool = AtomicBool::new(false);

pub fn is_dark() -> bool {
    DARK.load(Relaxed)
}

fn pick(light: Color32, dark: Color32) -> Color32 {
    if is_dark() {
        dark
    } else {
        light
    }
}

pub fn blue() -> Color32 {
    pick(Color32::from_rgb(0x00, 0x82, 0xC9), Color32::from_rgb(0x2F, 0xA4, 0xE7))
}
pub fn blue_dark() -> Color32 {
    pick(Color32::from_rgb(0x00, 0x6A, 0xA3), Color32::from_rgb(0x7C, 0xC4, 0xF0))
}
fn blue_tint() -> Color32 {
    pick(Color32::from_rgb(0xE5, 0xF2, 0xFA), Color32::from_rgba_unmultiplied(0x2F, 0xA4, 0xE7, 60))
}
pub fn text() -> Color32 {
    pick(Color32::from_rgb(0x22, 0x22, 0x22), Color32::from_rgb(0xEC, 0xEF, 0xF4))
}
pub fn muted() -> Color32 {
    pick(Color32::from_rgb(0x5E, 0x63, 0x6B), Color32::from_rgb(0xA3, 0xAB, 0xB8))
}
pub fn warn() -> Color32 {
    pick(Color32::from_rgb(0xB8, 0x6E, 0x00), Color32::from_rgb(0xF0, 0xB4, 0x4C))
}
/// Background of inset areas such as the text box.
pub fn field_fill() -> Color32 {
    pick(Color32::from_white_alpha(150), Color32::from_black_alpha(70))
}
pub fn field_stroke() -> Color32 {
    pick(Color32::from_black_alpha(18), Color32::from_white_alpha(22))
}
pub fn track() -> Color32 {
    pick(Color32::from_black_alpha(22), Color32::from_white_alpha(30))
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    System,
    Light,
    Dark,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::System, Mode::Light, Mode::Dark];
    pub fn label(self) -> &'static str {
        match self {
            Mode::System => "Match Windows",
            Mode::Light => "Light",
            Mode::Dark => "Dark",
        }
    }
    pub fn resolve(self) -> bool {
        match self {
            Mode::Light => false,
            Mode::Dark => true,
            Mode::System => system_prefers_dark(),
        }
    }
}

/// Windows' "app mode" setting (Settings > Personalization > Colors).
#[cfg(windows)]
pub fn system_prefers_dark() -> bool {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let key: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0".encode_utf16().collect();
    let val: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
    let mut data: u32 = 1;
    let mut size = 4u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut data as *mut u32 as *mut std::ffi::c_void,
            &mut size,
        )
    };
    r == 0 && data == 0
}

#[cfg(not(windows))]
pub fn system_prefers_dark() -> bool {
    false
}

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

pub fn apply_visuals(ctx: &egui::Context, dark: bool) {
    DARK.store(dark, Relaxed);
    ctx.all_styles_mut(|style| {
        let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        let pill = CornerRadius::same(255);
        let (glass_fill, glass_line) = if dark {
            (Color32::from_white_alpha(26), Color32::from_white_alpha(30))
        } else {
            (Color32::from_white_alpha(185), Color32::from_black_alpha(22))
        };

        v.override_text_color = None;
        v.hyperlink_color = blue();
        v.faint_bg_color = pick(Color32::from_white_alpha(120), Color32::from_white_alpha(10));
        v.extreme_bg_color = pick(Color32::from_white_alpha(170), Color32::from_black_alpha(90));
        v.text_edit_bg_color = Some(field_fill());
        v.warn_fg_color = warn();
        v.window_fill = pick(Color32::from_rgb(0xF7, 0xF9, 0xFB), Color32::from_rgb(0x1C, 0x21, 0x2A));
        v.panel_fill = Color32::TRANSPARENT;
        v.window_stroke = Stroke::new(1.0, pick(Color32::from_rgb(0xD5, 0xDB, 0xE1), Color32::from_white_alpha(30)));
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius = CornerRadius::same(12);
        v.selection.bg_fill = blue();
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);

        let w = &mut v.widgets;
        w.noninteractive.fg_stroke = Stroke::new(1.0, text());
        w.noninteractive.bg_stroke = Stroke::new(1.0, field_stroke());
        w.noninteractive.corner_radius = CornerRadius::same(10);

        w.inactive.weak_bg_fill = glass_fill;
        w.inactive.bg_fill = pick(Color32::from_rgb(0xDD, 0xE4, 0xEA), Color32::from_white_alpha(40));
        w.inactive.bg_stroke = Stroke::new(1.0, glass_line);
        w.inactive.fg_stroke = Stroke::new(1.0, text());
        w.inactive.corner_radius = pill;

        w.hovered.weak_bg_fill = blue_tint();
        w.hovered.bg_fill = blue_tint();
        w.hovered.bg_stroke = Stroke::new(1.0, blue());
        w.hovered.fg_stroke = Stroke::new(1.5, blue_dark());
        w.hovered.corner_radius = pill;
        w.hovered.expansion = 0.0;

        w.active.weak_bg_fill = pick(Color32::from_rgb(0xCC, 0xE6, 0xF4), Color32::from_rgba_unmultiplied(0x2F, 0xA4, 0xE7, 90));
        w.active.bg_fill = blue();
        w.active.bg_stroke = Stroke::new(1.0, blue_dark());
        w.active.fg_stroke = Stroke::new(1.5, blue_dark());
        w.active.corner_radius = pill;
        w.active.expansion = 0.0;

        w.open.weak_bg_fill = blue_tint();
        w.open.corner_radius = pill;

        style.visuals = v;
        style.spacing.button_padding = Vec2::new(10.0, 4.0);
        style.spacing.item_spacing = Vec2::new(8.0, 7.0);
        style.spacing.slider_rail_height = 5.0;
    });
}

/// A primary (filled blue) button.
pub fn primary(label: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(label.to_string()).color(Color32::WHITE).strong())
        .fill(pick(Color32::from_rgb(0x00, 0x82, 0xC9), Color32::from_rgb(0x00, 0x82, 0xC9)))
        .stroke(Stroke::new(1.0, pick(Color32::from_rgb(0x00, 0x6A, 0xA3), Color32::from_white_alpha(60))))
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

    let dark = is_dark();
    let base = if dark { lerp(0.22, 0.90, clarity) } else { lerp(0.14, 0.88, clarity) };
    let (top_rgb, bottom_rgb) = if dark {
        ([46.0, 52.0, 64.0], [14.0, 18.0, 26.0])
    } else {
        ([255.0, 255.0, 255.0], [226.0, 239.0, 250.0])
    };
    // Brighter towards the top, like light catching curved glass, and a
    // deeper tint lower down that gives the glass some body.
    let tint = |p: Pos2| {
        let t = ((p.y - top) / h).clamp(0.0, 1.0);
        let sheen = (1.0 - t).powf(2.2) * if dark { 0.10 } else { 0.28 };
        let a = (base + sheen).clamp(0.0, 1.0);
        let k = t * t;
        Color32::from_rgba_unmultiplied(
            lerp(top_rgb[0], bottom_rgb[0], k) as u8,
            lerp(top_rgb[1], bottom_rgb[1], k) as u8,
            lerp(top_rgb[2], bottom_rgb[2], k) as u8,
            (a * 255.0) as u8,
        )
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
    let hair = if dark { Color32::from_black_alpha(110) } else { Color32::from_black_alpha(40) };
    ring(&outer, &|_| hair, 1.0);
    let inner = outline(rect.shrink(1.6), shrink_kind(kind, 1.1));
    ring(
        &inner,
        &|p| {
            let t = (p.y - top) / h;
            if dark {
                white(lerp(0.42, 0.08, t))
            } else {
                white(lerp(0.95, 0.30, t))
            }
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

/// Draw the blurred screen picture inside the HUD's outline.
pub fn paint_backdrop(painter: &egui::Painter, rect: Rect, kind: Outline, texture: egui::TextureId) {
    let pts = outline(rect, kind);
    let uv = |p: Pos2| {
        Pos2::new(
            ((p.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0),
            ((p.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0),
        )
    };
    let mut mesh = Mesh::with_texture(texture);
    let c = rect.center();
    mesh.vertices.push(egui::epaint::Vertex { pos: c, uv: uv(c), color: Color32::WHITE });
    for p in &pts {
        mesh.vertices.push(egui::epaint::Vertex { pos: *p, uv: uv(*p), color: Color32::WHITE });
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    painter.add(egui::Shape::mesh(mesh));
}
