//! Look and feel: a white and blue light theme, and the "liquid glass" panel
//! (blurred backdrop from Windows, plus a glossy tint and rim drawn by us).

use eframe::egui::{
    self, emath::Numeric, epaint::Mesh, Color32, CornerRadius, FontDefinitions, Pos2, Rect, Response,
    Sense, Stroke, StrokeKind, Vec2,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::Relaxed};

static DARK: AtomicBool = AtomicBool::new(false);
static ACCENT: AtomicU8 = AtomicU8::new(0);
static TINT: AtomicU32 = AtomicU32::new(0xFF_FF_FF);

/// Two-colour gradients for sliders, progress and the Start button.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Accent {
    #[default]
    Aurora,
    Lagoon,
    Sunset,
    Orchid,
    Meadow,
    Graphite,
}

impl Accent {
    pub const ALL: [Accent; 6] =
        [Accent::Aurora, Accent::Lagoon, Accent::Sunset, Accent::Orchid, Accent::Meadow, Accent::Graphite];
    pub fn label(self) -> &'static str {
        match self {
            Accent::Aurora => "Aurora (blue to violet)",
            Accent::Lagoon => "Lagoon (blue to teal)",
            Accent::Sunset => "Sunset (rose to amber)",
            Accent::Orchid => "Orchid (violet to pink)",
            Accent::Meadow => "Meadow (green to lime)",
            Accent::Graphite => "Graphite (slate greys)",
        }
    }
    pub fn colors(self) -> (Color32, Color32) {
        let c = Color32::from_rgb;
        match self {
            Accent::Aurora => (c(0x00, 0x82, 0xC9), c(0x8B, 0x5C, 0xF6)),
            Accent::Lagoon => (c(0x00, 0x82, 0xC9), c(0x14, 0xB8, 0xA6)),
            Accent::Sunset => (c(0xF4, 0x3F, 0x5E), c(0xF5, 0x9E, 0x0B)),
            Accent::Orchid => (c(0x8B, 0x5C, 0xF6), c(0xEC, 0x48, 0x99)),
            Accent::Meadow => (c(0x10, 0xB9, 0x81), c(0x84, 0xCC, 0x16)),
            Accent::Graphite => {
                if is_dark() {
                    (c(0x94, 0xA3, 0xB8), c(0xE2, 0xE8, 0xF0))
                } else {
                    (c(0x33, 0x41, 0x55), c(0x94, 0xA3, 0xB8))
                }
            }
        }
    }
}

pub fn set_accent(a: Accent) {
    ACCENT.store(a as u8, Relaxed);
}
pub fn accent() -> (Color32, Color32) {
    Accent::ALL[ACCENT.load(Relaxed) as usize % Accent::ALL.len()].colors()
}
/// The accent gradient at `t` (0 = left end, 1 = right end).
pub fn accent_at(t: f32) -> Color32 {
    let (a, b) = accent();
    mix(a, b, t)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| lerp(x as f32, y as f32, t).round() as u8;
    Color32::from_rgba_unmultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
}

/// Glass colours offered in Settings; any other colour can be picked too.
pub const GLASS: [(&str, [u8; 3]); 6] = [
    ("Pearl", [255, 255, 255]),
    ("Sky", [0, 130, 201]),
    ("Lavender", [139, 92, 246]),
    ("Mint", [16, 185, 129]),
    ("Blush", [244, 63, 94]),
    ("Honey", [245, 158, 11]),
];

pub fn set_tint(c: [u8; 3]) {
    TINT.store(u32::from_be_bytes([0, c[0], c[1], c[2]]), Relaxed);
}
pub fn tint() -> [u8; 3] {
    let [_, r, g, b] = TINT.load(Relaxed).to_be_bytes();
    [r, g, b]
}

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
        v.selection.bg_fill = accent_at(0.5);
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
        // Labels aren't text-selectable, so dragging on them moves the HUD.
        style.interaction.selectable_labels = false;
    });
}

/// The main action button: white text on the accent gradient.
pub fn primary(ui: &mut egui::Ui, label: &str) -> Response {
    primary_sized(ui, label, Vec2::ZERO)
}

pub fn primary_sized(ui: &mut egui::Ui, label: &str, min_size: Vec2) -> Response {
    // Reserve a spot under the button, then paint the gradient there once we
    // know where the button landed.
    let under = ui.painter().add(egui::Shape::Noop);
    let resp = ui.add(
        egui::Button::new(egui::RichText::new(label.to_string()).color(Color32::WHITE).strong())
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0, Color32::from_white_alpha(if is_dark() { 50 } else { 90 })))
            .min_size(min_size),
    );
    let rect = resp.rect;
    let lift = if resp.is_pointer_button_down_on() { -0.12 } else if resp.hovered() { 0.10 } else { 0.0 };
    let mesh = gradient_mesh(rect, rect.height() / 2.0, (rect.left(), rect.right()), lift);
    ui.painter().set(under, egui::Shape::mesh(mesh));
    resp
}

/// A rounded rect filled left to right with the accent gradient. `span` is
/// the stretch of x the whole gradient covers; `lift` brightens (+) or
/// darkens (-) it a touch for hover and press.
pub fn gradient_mesh(rect: Rect, radius: f32, span: (f32, f32), lift: f32) -> Mesh {
    let shade = |c: Color32| {
        if lift >= 0.0 {
            mix(c, Color32::WHITE, lift)
        } else {
            mix(c, Color32::BLACK, -lift)
        }
    };
    let col = |p: Pos2| shade(accent_at((p.x - span.0) / (span.1 - span.0).max(1.0)));
    let pts = outline(rect, Outline::Rect { radius });
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.center(), col(rect.center()));
    for p in &pts {
        mesh.colored_vertex(*p, col(*p));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    mesh
}

/// A thin progress bar with the accent gradient.
pub fn progress(ui: &mut egui::Ui, frac: f32, height: f32) -> Response {
    let width = ui.available_width().max(24.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let r = height / 2.0;
    ui.painter().rect_filled(rect, CornerRadius::same(r as u8), track());
    let frac = frac.clamp(0.0, 1.0);
    if frac > 0.0 {
        let fill = Rect::from_min_size(rect.min, Vec2::new((rect.width() * frac).max(height), height));
        ui.painter().add(gradient_mesh(fill, r, (rect.left(), rect.right()), 0.0));
    }
    resp
}

/// A slider rail with a gradient fill and a white knob. Pair it with a
/// DragValue for the number (see `hud::slider`).
pub fn rail<N: Numeric>(ui: &mut egui::Ui, value: &mut N, range: RangeInclusive<N>, log: bool) -> Response {
    let size = Vec2::new(ui.spacing().slider_width, ui.spacing().interact_size.y);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let (lo, hi) = (range.start().to_f64(), range.end().to_f64());
    let log = log && lo > 0.0 && hi > lo;
    let to_t = |v: f64| {
        if hi <= lo {
            0.0
        } else if log {
            (v.ln() - lo.ln()) / (hi.ln() - lo.ln())
        } else {
            (v - lo) / (hi - lo)
        }
    };
    let from_t = |t: f64| if log { (lo.ln() + t * (hi.ln() - lo.ln())).exp() } else { lo + t * (hi - lo) };

    let knob = Vec2::new(14.0, (size.y - 2.0).min(20.0));
    let (x0, x1) = (rect.left() + knob.x / 2.0, rect.right() - knob.x / 2.0);
    if let Some(p) = resp.interact_pointer_pos() {
        let t = ((p.x - x0) / (x1 - x0).max(1.0)).clamp(0.0, 1.0) as f64;
        let mut v = from_t(t).clamp(lo, hi);
        if N::INTEGRAL {
            v = v.round();
        }
        if v != value.to_f64() {
            *value = N::from_f64(v);
            resp.mark_changed();
        }
    }

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let t = to_t(value.to_f64()).clamp(0.0, 1.0) as f32;
        let kx = lerp(x0, x1, t);
        let h = ui.spacing().slider_rail_height.max(4.0);
        let cy = rect.center().y;
        let track_rect = Rect::from_min_max(Pos2::new(rect.left(), cy - h / 2.0), Pos2::new(rect.right(), cy + h / 2.0));
        painter.rect_filled(track_rect, CornerRadius::same((h / 2.0) as u8), track());
        let fill = Rect::from_min_max(track_rect.min, Pos2::new(kx.max(track_rect.left() + h), track_rect.max.y));
        painter.add(gradient_mesh(fill, h / 2.0, (track_rect.left(), track_rect.right()), 0.0));

        let k = Rect::from_center_size(Pos2::new(kx, cy), knob);
        let kr = CornerRadius::same((knob.x / 2.0) as u8);
        painter.rect_filled(k.translate(Vec2::new(0.0, 1.0)), kr, Color32::from_black_alpha(35));
        let ring = if resp.hovered() || resp.dragged() {
            Stroke::new(1.5, accent_at(t))
        } else {
            Stroke::new(1.0, Color32::from_black_alpha(if is_dark() { 90 } else { 45 }))
        };
        painter.rect(k, kr, Color32::WHITE, ring, StrokeKind::Inside);
    }
    resp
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
    let base = if dark { lerp(0.22, 0.90, clarity) } else { lerp(0.20, 0.90, clarity) };
    let [tr, tg, tb] = tint().map(|v| v as f32);
    let toward = |c: [f32; 3], t: f32| [lerp(c[0], tr, t), lerp(c[1], tg, t), lerp(c[2], tb, t)];
    let (top_rgb, bottom_rgb) = if dark {
        (toward([46.0, 52.0, 64.0], 0.20), toward([14.0, 18.0, 26.0], 0.16))
    } else {
        (toward([255.0; 3], 0.08), toward([255.0; 3], 0.24))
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
