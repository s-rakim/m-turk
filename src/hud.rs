//! The overlay: a small always-on-top glass panel you can reshape, resize and fade.

use crate::backdrop::Backdrop;
use crate::engine::{Shared, Status, MAX_WPM, MIN_WPM};
use crate::hotkeys::{self, Action, Bindings, Hotkeys};
use crate::target::{self, LockTarget, CAN_LOCK};
use crate::theme::{self, Outline};
use eframe::egui::{
    self, text::LayoutJob, Align, Align2, Color32, FontId, Layout, Pos2, Rect, RichText, Sense,
    Stroke, TextFormat, TextStyle, UiBuilder, Vec2, ViewportCommand,
};
use serde::{Deserialize, Serialize};
use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PREFS_KEY: &str = "scribe-prefs";
const PREFS_VERSION: u32 = 3;
const SETTINGS_SIZE: [f32; 2] = [390.0, 600.0];

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Rectangle,
    Rounded,
    Pill,
    Circle,
}

impl Shape {
    const ALL: [Shape; 4] = [Shape::Rectangle, Shape::Rounded, Shape::Pill, Shape::Circle];
    fn label(self) -> &'static str {
        match self {
            Shape::Rectangle => "Rectangle",
            Shape::Rounded => "Rounded",
            Shape::Pill => "Pill",
            Shape::Circle => "Circle",
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Prefs {
    /// Bumped when a default changes in a way old saved settings should pick up.
    /// Settings saved before this existed read as 0.
    #[serde(default)]
    pub version: Version,
    pub theme: theme::Mode,
    pub shape: Shape,
    pub radius: f32,
    pub panel_size: [f32; 2],
    pub pill_size: [f32; 2],
    pub circle_size: f32,
    pub opacity: f32,
    pub solid_on_hover: bool,
    pub glass_blur: bool,
    pub text_scale: f32,
    pub no_steal_focus: bool,
    pub wpm: u32,
    pub jitter: u32,
    pub punct_pause: u32,
    pub countdown: u32,
    pub hotkeys: Bindings,
    pub text: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            version: Version(PREFS_VERSION),
            theme: theme::Mode::System,
            shape: Shape::Rounded,
            radius: 20.0,
            panel_size: [370.0, 420.0],
            pill_size: [460.0, 50.0],
            circle_size: 140.0,
            opacity: 0.55,
            solid_on_hover: false,
            glass_blur: true,
            text_scale: 1.0,
            no_steal_focus: true,
            wpm: 60,
            jitter: 35,
            punct_pause: 250,
            countdown: 2,
            hotkeys: Bindings::new(),
            text: String::new(),
        }
    }
}

/// Its own type so a missing value defaults to 0, not to the current version.
#[derive(Serialize, Deserialize, Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Version(pub u32);

pub struct Hud {
    prefs: Prefs,
    shared: Arc<Shared>,
    hwnd: usize,
    hotkeys: Hotkeys,
    hotkey_events: Arc<Mutex<Vec<hotkeys::Event>>>,
    hotkey_problems: Vec<String>,
    /// Which hotkey is being recorded, if any.
    recording: Option<Action>,
    record_error: String,
    hidden: bool,
    editing: bool,
    show_settings: bool,
    last_size: Vec2,
    size_set_at: Instant,
    region_key: (Outline, i32, i32, i32),
    blur_on: bool,
    backdrop: Backdrop,
    snapshot: Option<(std::path::PathBuf, Instant)>,
    lock_wait_until: Option<Instant>,
    base_text: Vec<(TextStyle, f32)>,
    applied_scale: f32,
    scroll_acc: f32,
    logo: Option<egui::TextureHandle>,
    dark: bool,
    theme_checked: Instant,
}

pub fn run(profile: Option<std::path::PathBuf>, snapshot: Option<std::path::PathBuf>) -> eframe::Result {
    let options = eframe::NativeOptions {
        persistence_path: profile.map(|d| d.join("app.ron")),
        viewport: egui::ViewportBuilder::default()
            .with_title("Scribe")
            .with_inner_size([370.0, 420.0])
            .with_min_inner_size([60.0, 30.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_resizable(true)
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/scribe-256.png"))
                    .unwrap_or_default(),
            ),
        persist_window: true,
        ..Default::default()
    };
    eframe::run_native(
        "Scribe",
        options,
        Box::new(|cc| {
            let mut hud = Hud::new(cc);
            hud.snapshot = snapshot.map(|p| (p, Instant::now() + Duration::from_secs(3)));
            Ok(Box::new(hud))
        }),
    )
}

fn window_handle(cc: &eframe::CreationContext<'_>) -> usize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().map(|h| h.as_raw()) {
        #[cfg(windows)]
        Ok(RawWindowHandle::Win32(w)) => w.hwnd.get() as usize,
        Ok(RawWindowHandle::Xlib(x)) => x.window as usize,
        _ => 0,
    }
}

impl Hud {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut prefs: Prefs = cc
            .storage
            .and_then(|s| eframe::get_value(s, PREFS_KEY))
            .unwrap_or_default();
        if prefs.version.0 < PREFS_VERSION {
            // Older builds defaulted to a solid-on-hover square panel, which
            // hid both the glass and the rounded corners.
            prefs.solid_on_hover = false;
            if prefs.shape == Shape::Rectangle {
                prefs.shape = Shape::Rounded;
            }
            prefs.radius = prefs.radius.max(20.0);
            prefs.version = Version(PREFS_VERSION);
        }

        theme::install_fonts(&cc.egui_ctx);
        let dark = prefs.theme.resolve();
        theme::apply_visuals(&cc.egui_ctx, dark);

        let shared = Arc::new(Shared::default());
        shared.wpm.store(prefs.wpm, Relaxed);
        shared.jitter.store(prefs.jitter, Relaxed);
        shared.punct_pause.store(prefs.punct_pause, Relaxed);
        shared.countdown.store(prefs.countdown, Relaxed);

        let hwnd = window_handle(cc);
        shared.own_window.store(hwnd, Relaxed);
        shared.watch_foreground();
        let _ = shared.bridge.set(crate::bridge::Bridge::start());
        target::set_no_activate(hwnd, prefs.no_steal_focus);

        let ctx = cc.egui_ctx.clone();
        {
            let ctx = ctx.clone();
            shared.set_repaint(move || ctx.request_repaint());
        }

        let hotkey_events = Arc::new(Mutex::new(Vec::new()));
        let mut hotkeys = Hotkeys::new(&shared, &hotkey_events, &ctx);
        let hotkey_problems = hotkeys.apply(&prefs.hotkeys);


        let base_text = egui::Style::default()
            .text_styles
            .iter()
            .map(|(k, f)| (k.clone(), f.size))
            .collect();

        Hud {
            prefs,
            shared,
            hwnd,
            hotkeys,
            hotkey_events,
            hotkey_problems,
            recording: None,
            record_error: String::new(),
            hidden: false,
            editing: false,
            show_settings: false,
            last_size: Vec2::ZERO,
            size_set_at: Instant::now(),
            region_key: (Outline::Ellipse, 0, 0, 0),
            blur_on: false,
            backdrop: Backdrop::new(),
            snapshot: None,
            lock_wait_until: None,
            base_text,
            applied_scale: 0.0,
            scroll_acc: 0.0,
            logo: load_logo(&cc.egui_ctx),
            dark,
            theme_checked: Instant::now(),
        }
    }

    fn running(&self) -> bool {
        self.shared.running.load(Relaxed)
    }

    fn locked(&self) -> Option<LockTarget> {
        self.shared.lock.lock().unwrap().clone()
    }

    fn keys(&self, a: Action) -> String {
        hotkeys::pretty(&hotkeys::binding(&self.prefs.hotkeys, a))
    }

    fn start_or_toggle(&mut self) {
        if self.editing {
            self.set_editing(false, None);
        }
        if !self.running() {
            *self.shared.text.lock().unwrap() = self.prefs.text.clone();
        }
        self.shared.toggle();
    }

    fn paste(&mut self) {
        match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
            Ok(t) if !t.is_empty() => {
                self.prefs.text = t;
                self.shared.set_message("");
            }
            Ok(_) => self.shared.set_message("Clipboard has no text."),
            Err(e) => self.shared.set_message(format!("Couldn't read clipboard: {e}")),
        }
    }

    fn toggle_lock(&mut self) {
        if self.running() {
            return;
        }
        if self.shared.lock.lock().unwrap().take().is_some() {
            self.shared.set_message("");
            return;
        }
        match self.shared.lock_candidate() {
            Ok(Some(t)) => {
                *self.shared.lock.lock().unwrap() = Some(t);
                self.shared.set_message("");
            }
            Err(e) => self.shared.set_message(e),
            Ok(None) => {
                // The HUD itself has focus, so give the user a moment to click
                // the window they mean.
                self.lock_wait_until = Some(Instant::now() + Duration::from_secs(5));
                self.shared.set_message("Click the window you want to lock to…");
            }
        }
    }

    /// Text editing and hotkey recording need real keyboard focus.
    fn want_keyboard(&self) -> bool {
        self.editing || self.recording.is_some()
    }

    fn refresh_focus_mode(&self, ctx: Option<&egui::Context>) {
        let kb = self.want_keyboard();
        target::set_no_activate(self.hwnd, !kb && self.prefs.no_steal_focus);
        if kb {
            if let Some(ctx) = ctx {
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
        }
    }

    fn set_editing(&mut self, on: bool, ctx: Option<&egui::Context>) {
        self.editing = on;
        self.refresh_focus_mode(ctx);
    }

    fn start_recording(&mut self, a: Action, ctx: &egui::Context) {
        self.recording = Some(a);
        self.record_error.clear();
        // Free every combo so the keys reach us instead of firing actions.
        self.hotkeys.suspend();
        self.refresh_focus_mode(Some(ctx));
    }

    fn finish_recording(&mut self, new: Option<(Action, String)>) {
        if let Some((a, keys)) = new {
            self.prefs.hotkeys.insert(a.id().to_string(), keys);
        }
        self.recording = None;
        self.hotkey_problems = self.hotkeys.apply(&self.prefs.hotkeys);
        self.refresh_focus_mode(None);
    }

    fn record_keys(&mut self, ctx: &egui::Context) {
        let Some(action) = self.recording else { return };
        let presses: Vec<(egui::Key, egui::Modifiers)> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key { key, pressed: true, modifiers, repeat: false, .. } => {
                        Some((*key, *modifiers))
                    }
                    _ => None,
                })
                .collect()
        });
        for (key, m) in presses {
            if key == egui::Key::Escape && !m.any() {
                self.finish_recording(None);
                return;
            }
            match hotkeys::from_press(key, m) {
                Ok(keys) => {
                    self.finish_recording(Some((action, keys)));
                    return;
                }
                Err(e) => self.record_error = e,
            }
        }
    }

    fn housekeeping(&mut self, ctx: &egui::Context) {
        let events: Vec<hotkeys::Event> = std::mem::take(&mut *self.hotkey_events.lock().unwrap());
        for e in events {
            match e {
                hotkeys::Event::ToggleHidden => {
                    self.hidden = !self.hidden;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(!self.hidden));
                }
            }
        }
        if let Some(until) = self.lock_wait_until {
            if let Some(t) = target::capture_foreground(self.hwnd) {
                self.lock_wait_until = None;
                match self.shared.prepare_lock(t) {
                    Ok(t) => {
                        *self.shared.lock.lock().unwrap() = Some(t);
                        self.shared.set_message("");
                    }
                    Err(e) => self.shared.set_message(e),
                }
            } else if Instant::now() > until {
                self.lock_wait_until = None;
                self.shared.set_message("Lock cancelled: no other window was clicked.");
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        if self.theme_checked.elapsed() > Duration::from_secs(2) || self.prefs.theme != theme::Mode::System {
            self.theme_checked = Instant::now();
            let dark = self.prefs.theme.resolve();
            if dark != self.dark {
                self.dark = dark;
                theme::apply_visuals(ctx, dark);
            }
        }
        let want_blur = self.prefs.glass_blur;
        if want_blur != self.blur_on {
            let ok = self.backdrop.enable(self.hwnd, want_blur);
            self.blur_on = want_blur && ok;
            if want_blur && !ok {
                self.prefs.glass_blur = false;
                if cfg!(windows) {
                    self.shared.set_message("Background blur isn't available on this system.");
                }
            }
        }
    }

    fn apply_text_scale(&mut self, ctx: &egui::Context) {
        if (self.applied_scale - self.prefs.text_scale).abs() < f32::EPSILON {
            return;
        }
        let scale = self.prefs.text_scale;
        let base = self.base_text.clone();
        ctx.all_styles_mut(|s| {
            for (k, size) in &base {
                if let Some(f) = s.text_styles.get_mut(k) {
                    f.size = size * scale;
                }
            }
        });
        self.applied_scale = scale;
    }

    fn current_shape(&self) -> Shape {
        if self.show_settings {
            Shape::Rounded
        } else {
            self.prefs.shape
        }
    }

    fn outline_kind(&self, rect: Rect) -> Outline {
        match self.current_shape() {
            Shape::Rectangle => Outline::Rect { radius: 0.0 },
            Shape::Rounded => Outline::Rect { radius: self.prefs.radius },
            Shape::Pill => Outline::Rect { radius: rect.height() / 2.0 },
            Shape::Circle => Outline::Ellipse,
        }
    }

    fn wanted_size(&self) -> Vec2 {
        if self.show_settings {
            return SETTINGS_SIZE.into();
        }
        match self.prefs.shape {
            Shape::Rectangle | Shape::Rounded => self.prefs.panel_size.into(),
            Shape::Pill => self.prefs.pill_size.into(),
            Shape::Circle => Vec2::splat(self.prefs.circle_size),
        }
    }

    /// Push our size to the window, or adopt the size the user dragged it to.
    fn sync_size(&mut self, ctx: &egui::Context) {
        let want = self.wanted_size();
        if (want - self.last_size).length() > 0.5 {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(want));
            self.last_size = want;
            self.size_set_at = Instant::now();
            return;
        }
        if self.size_set_at.elapsed() < Duration::from_millis(400) || self.show_settings {
            return;
        }
        let Some(actual) = ctx.input(|i| i.viewport().inner_rect.map(|r| r.size())) else {
            return;
        };
        if (actual - self.last_size).length() > 1.5 {
            match self.prefs.shape {
                Shape::Rectangle | Shape::Rounded => self.prefs.panel_size = actual.into(),
                Shape::Pill => self.prefs.pill_size = actual.into(),
                Shape::Circle => self.prefs.circle_size = actual.x.min(actual.y),
            }
            self.last_size = self.wanted_size();
            if self.prefs.shape == Shape::Circle {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(self.last_size));
                self.size_set_at = Instant::now();
            }
        }
    }

    /// Clip the real window to the drawn shape (Windows), so the blur and
    /// mouse clicks stop at the glass edge.
    fn sync_region(&mut self, ctx: &egui::Context, rect: Rect) {
        let ppp = ctx.pixels_per_point();
        let kind = self.outline_kind(rect);
        let w = (rect.width() * ppp).round() as i32;
        let h = (rect.height() * ppp).round() as i32;
        let r = match kind {
            Outline::Rect { radius } => (radius * ppp).round() as i32,
            Outline::Ellipse => 0,
        };
        let key = (kind, w, h, r);
        if key != self.region_key {
            theme::native::set_shape(self.hwnd, kind, w, h, r);
            self.region_key = key;
        }
    }

    // ------------------------------------------------------------------ UI bits

    fn status_text(&self) -> (String, Color32) {
        let s = &self.shared;
        let msg = s.message.lock().unwrap().clone();
        if !msg.is_empty() {
            return (msg, theme::warn());
        }
        let done = s.done.load(Relaxed);
        let total = s.total.load(Relaxed);
        let t = match s.status() {
            Status::Idle => {
                let n = self.prefs.text.chars().count();
                if n == 0 {
                    "Copy some text, then hit Paste".into()
                } else {
                    format!("{n} characters ready · {} to start", self.keys(Action::StartPause))
                }
            }
            Status::Countdown => format!("Starting in {}…", s.countdown_left.load(Relaxed)),
            Status::Typing => format!("Typing {done} / {total}"),
            Status::Paused => format!("Paused at {done} / {total}"),
            Status::Waiting => "Waiting: click into the window to type in".into(),
            Status::Done => format!("Done · {total} characters"),
            Status::Stopped => format!("Stopped at {done} / {total}"),
            Status::Failed => "Failed".into(),
        };
        (t, theme::muted())
    }

    fn progress(&self) -> f32 {
        let total = self.shared.total.load(Relaxed);
        if total == 0 {
            0.0
        } else {
            self.shared.done.load(Relaxed) as f32 / total as f32
        }
    }

    fn play_label(&self) -> &'static str {
        if self.running() && !self.shared.paused.load(Relaxed) {
            "⏸"
        } else {
            "▶"
        }
    }

    fn speed_buttons(&mut self, ui: &mut egui::Ui) {
        let slower = format!("Slower ({})", self.keys(Action::Slower));
        let faster = format!("Faster ({})", self.keys(Action::Faster));
        if ui.small_button("−").on_hover_text(slower).clicked() {
            self.shared.nudge_wpm(-5);
        }
        ui.label(RichText::new(format!("{} wpm", self.shared.wpm.load(Relaxed))).monospace().color(theme::text()));
        if ui.small_button("+").on_hover_text(faster).clicked() {
            self.shared.nudge_wpm(5);
        }
    }

    fn lock_button(&mut self, ui: &mut egui::Ui, small: bool) {
        if !CAN_LOCK {
            return;
        }
        let locked = self.locked();
        let label = match (&locked, small) {
            (Some(_), true) => "🔒".to_string(),
            (None, true) => "🔓".to_string(),
            (Some(_), false) => "🔒 Unlock".to_string(),
            (None, false) => "🔓 Lock to window".to_string(),
        };
        let key = self.keys(Action::Lock);
        let tip = match &locked {
            Some(t) => format!(
                "Locked to \"{}\". Scribe keeps typing there even when another window is in front. Click to unlock ({key}).",
                t.title
            ),
            None => format!("Lock to the window you're in now, so typing carries on in the background while you use other apps ({key})."),
        };
        let b = ui.add_enabled(!self.running(), egui::Button::new(label).selected(locked.is_some()));
        if b.on_hover_text(tip).clicked() {
            self.toggle_lock();
        }
    }

    fn context_menu(&mut self, ui: &mut egui::Ui) {
        if ui.button("📋 Paste from clipboard").clicked() {
            self.paste();
            ui.close();
        }
        let start_key = self.keys(Action::StartPause);
        let label = if self.running() {
            format!("⏯ Pause / resume ({start_key})")
        } else {
            format!("▶ Start ({start_key})")
        };
        if ui.button(label).clicked() {
            self.start_or_toggle();
            ui.close();
        }
        let stop = format!("⏹ Stop ({})", self.keys(Action::Stop));
        if ui.add_enabled(self.running(), egui::Button::new(stop)).clicked() {
            self.shared.stop();
            ui.close();
        }
        if CAN_LOCK {
            let txt = if self.locked().is_some() { "🔒 Unlock window" } else { "🔓 Lock to window" };
            if ui.add_enabled(!self.running(), egui::Button::new(txt)).clicked() {
                self.toggle_lock();
                ui.close();
            }
        }
        ui.separator();
        ui.menu_button("Theme", |ui| {
            for m in theme::Mode::ALL {
                if ui.radio_value(&mut self.prefs.theme, m, m.label()).clicked() {
                    ui.close();
                }
            }
        });
        ui.menu_button("Shape", |ui| {
            for s in Shape::ALL {
                if ui.radio_value(&mut self.prefs.shape, s, s.label()).clicked() {
                    ui.close();
                }
            }
        });
        ui.add(
            egui::Slider::new(&mut self.prefs.opacity, 0.15..=1.0)
                .text("Opacity")
                .show_value(false)
                .trailing_fill(true),
        );
        if ui.button("⚙ Settings…").clicked() {
            self.show_settings = true;
            ui.close();
        }
        let hide = format!("Hide ({} brings it back)", self.keys(Action::Hide));
        if ui.button(hide).clicked() {
            self.hotkey_events.lock().unwrap().push(hotkeys::Event::ToggleHidden);
            ui.close();
        }
        ui.separator();
        if ui.button("Quit").clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn panel_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // Header
        ui.horizontal(|ui| {
            if let Some(logo) = &self.logo {
                let h = ui.text_style_height(&TextStyle::Body) * 1.35;
                ui.add(egui::Image::new((logo.id(), Vec2::splat(h))));
            }
            ui.label(RichText::new("Scribe").strong().size(ui.text_style_height(&TextStyle::Body) * 1.1).color(theme::text()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("×").on_hover_text("Quit").clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                if ui.small_button("⚙").on_hover_text("Size, shape, glass, theme, hotkeys…").clicked() {
                    self.show_settings = true;
                }
                let (icon, next) = if self.dark { ("☀", theme::Mode::Light) } else { ("🌙", theme::Mode::Dark) };
                if ui.small_button(icon).on_hover_text("Switch light / dark").clicked() {
                    self.prefs.theme = next;
                }
            });
        });
        ui.add_space(2.0);

        // Text
        let text_h = (ui.available_height() - 182.0 * self.prefs.text_scale).max(30.0);
        egui::Frame::new()
            .fill(theme::field_fill())
            .stroke(Stroke::new(1.0, theme::field_stroke()))
            .corner_radius(12.0)
            .inner_margin(8.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(text_h)
                    .min_scrolled_height(text_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.editing {
                            ui.add(
                                egui::TextEdit::multiline(&mut self.prefs.text)
                                    .desired_width(f32::INFINITY)
                                    .frame(egui::Frame::NONE)
                                    .hint_text("Paste or type here"),
                            );
                        } else if self.prefs.text.is_empty() {
                            ui.label(RichText::new("Copy text anywhere, then press 📋 Paste.").color(theme::muted()));
                        } else {
                            ui.label(self.preview_job(ui));
                        }
                    });
            });

        ui.horizontal(|ui| {
            if ui.button("📋 Paste").on_hover_text("Replace the text with your clipboard").clicked() {
                self.paste();
            }
            let edit_label = if self.editing { "✔ Done" } else { "✏ Edit" };
            if ui.add_enabled(!self.running(), egui::Button::new(edit_label)).clicked() {
                let on = !self.editing;
                self.set_editing(on, Some(&ctx));
            }
            if ui.add_enabled(!self.running(), egui::Button::new("🗑")).on_hover_text("Clear").clicked() {
                self.prefs.text.clear();
            }
        });

        // Speed
        ui.horizontal(|ui| {
            ui.label(RichText::new("Speed").color(theme::text()));
            let mut wpm = self.shared.wpm.load(Relaxed);
            if ui.small_button("−").on_hover_text(self.keys(Action::Slower)).clicked() {
                self.shared.nudge_wpm(-5);
                wpm = self.shared.wpm.load(Relaxed);
            }
            let r = ui.add(
                egui::Slider::new(&mut wpm, MIN_WPM..=MAX_WPM)
                    .logarithmic(true)
                    .trailing_fill(true)
                    .suffix(" wpm"),
            );
            if r.changed() {
                self.shared.wpm.store(wpm, Relaxed);
            }
            if ui.small_button("+").on_hover_text(self.keys(Action::Faster)).clicked() {
                self.shared.nudge_wpm(5);
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Human feel").color(theme::text()));
            let mut j = self.shared.jitter.load(Relaxed);
            if ui
                .add(egui::Slider::new(&mut j, 0..=100).suffix("%").trailing_fill(true))
                .on_hover_text("0% = every key on an exact beat. Higher = uneven, like a person.")
                .changed()
            {
                self.shared.jitter.store(j, Relaxed);
            }
        });

        // Controls
        ui.horizontal(|ui| {
            let label = match (self.running(), self.shared.paused.load(Relaxed)) {
                (false, _) => "▶ Start",
                (true, true) => "▶ Resume",
                (true, false) => "⏸ Pause",
            };
            if ui.add(theme::primary(label)).on_hover_text(self.keys(Action::StartPause)).clicked() {
                self.start_or_toggle();
            }
            if ui
                .add_enabled(self.running(), egui::Button::new("⏹ Stop"))
                .on_hover_text(self.keys(Action::Stop))
                .clicked()
            {
                self.shared.stop();
            }
            self.lock_button(ui, false);
        });

        let where_to = match self.locked() {
            Some(t) => format!("🔒 {}", if t.title.is_empty() { "(untitled window)".into() } else { t.title }),
            None => "Types into whichever window has focus".into(),
        };
        ui.add(egui::Label::new(RichText::new(where_to).small().color(theme::muted())).truncate());

        let (status, color) = self.status_text();
        ui.add(egui::ProgressBar::new(self.progress()).desired_height(5.0).fill(theme::blue()));
        ui.add(egui::Label::new(RichText::new(status).small().color(color)).truncate());
    }

    fn preview_job(&self, ui: &egui::Ui) -> LayoutJob {
        let font = TextStyle::Body.resolve(ui.style());
        let done = if self.running() || matches!(self.shared.status(), Status::Stopped | Status::Done) {
            self.shared.done.load(Relaxed)
        } else {
            0
        };
        let split = self
            .prefs
            .text
            .char_indices()
            .nth(done)
            .map(|(i, _)| i)
            .unwrap_or(self.prefs.text.len());
        let (a, b) = self.prefs.text.split_at(split);
        let mut job = LayoutJob::default();
        job.append(a, 0.0, TextFormat::simple(font.clone(), theme::blue()));
        job.append(b, 0.0, TextFormat::simple(font, theme::text()));
        job
    }

    fn pill_ui(&mut self, ui: &mut egui::Ui) {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let tip = format!("Start / pause ({})", self.keys(Action::StartPause));
            if ui.add(theme::primary(self.play_label())).on_hover_text(tip).clicked() {
                self.start_or_toggle();
            }
            let stop = format!("Stop ({})", self.keys(Action::Stop));
            if ui.add_enabled(self.running(), egui::Button::new("⏹")).on_hover_text(stop).clicked() {
                self.shared.stop();
            }
            if ui.button("📋").on_hover_text("Paste from clipboard").clicked() {
                self.paste();
            }
            self.speed_buttons(ui);
            self.lock_button(ui, true);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("⚙").clicked() {
                    self.show_settings = true;
                }
                let (status, _) = self.status_text();
                ui.add(egui::ProgressBar::new(self.progress()).desired_height(5.0).fill(theme::blue()))
                    .on_hover_text(status);
            });
        });
    }

    fn circle_ui(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let c = rect.center();
        let r = rect.width().min(rect.height()) / 2.0 - 2.0;
        let painter = ui.painter().clone();

        // Progress ring
        painter.circle_stroke(c, r - 7.0, Stroke::new(4.0, theme::track()));
        arc(&painter, c, r - 7.0, self.progress(), Stroke::new(4.0, theme::blue()));

        // Play / pause
        let br = r * 0.40;
        let btn = Rect::from_center_size(c - Vec2::new(0.0, r * 0.08), Vec2::splat(br * 2.0));
        let resp = ui.interact(btn, ui.scope_id().with("play"), Sense::click());
        let fill = if resp.hovered() { theme::blue_dark() } else { theme::blue() };
        painter.circle_filled(btn.center() + Vec2::new(0.0, 1.5), br, Color32::from_black_alpha(25));
        painter.circle_filled(btn.center(), br, fill);
        painter.circle_stroke(btn.center(), br - 1.0, Stroke::new(1.0, Color32::from_white_alpha(90)));
        painter.text(
            btn.center(),
            Align2::CENTER_CENTER,
            self.play_label(),
            FontId::proportional(br * 0.9),
            Color32::WHITE,
        );
        let (status, _) = self.status_text();
        if resp.on_hover_text(format!("{status}\nScroll to change speed · right-click for more")).clicked() {
            self.start_or_toggle();
        }

        painter.text(
            Pos2::new(c.x, c.y + r * 0.58),
            Align2::CENTER_CENTER,
            format!("{} wpm", self.shared.wpm.load(Relaxed)),
            FontId::monospace((r * 0.16).max(9.0)),
            theme::text(),
        );
        if self.locked().is_some() {
            painter.text(
                Pos2::new(c.x, c.y - r * 0.66),
                Align2::CENTER_CENTER,
                "🔒",
                FontId::proportional((r * 0.16).max(9.0)),
                theme::text(),
            );
        }

        // Scroll wheel over the bubble changes speed.
        if ui.rect_contains_pointer(rect) {
            self.scroll_acc += ui.input(|i| i.smooth_scroll_delta.y);
            while self.scroll_acc >= 30.0 {
                self.shared.nudge_wpm(5);
                self.scroll_acc -= 30.0;
            }
            while self.scroll_acc <= -30.0 {
                self.shared.nudge_wpm(-5);
                self.scroll_acc += 30.0;
            }
        }
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Settings").strong().size(ui.text_style_height(&TextStyle::Body) * 1.15).color(theme::text()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(theme::primary("Done")).clicked() {
                    if self.recording.is_some() {
                        self.finish_recording(None);
                    }
                    self.show_settings = false;
                }
            });
        });
        ui.add_space(4.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            section(ui, "Look");
            egui::Grid::new("look").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("Theme");
                ui.horizontal_wrapped(|ui| {
                    for m in theme::Mode::ALL {
                        ui.selectable_value(&mut self.prefs.theme, m, m.label());
                    }
                });
                ui.end_row();

                ui.label("Shape");
                ui.horizontal_wrapped(|ui| {
                    for s in Shape::ALL {
                        ui.selectable_value(&mut self.prefs.shape, s, s.label());
                    }
                });
                ui.end_row();

                let p = &mut self.prefs;
                match p.shape {
                    Shape::Rectangle | Shape::Rounded => {
                        if p.shape == Shape::Rounded {
                            ui.label("Corner radius");
                            ui.add(egui::Slider::new(&mut p.radius, 4.0..=48.0).suffix(" px").trailing_fill(true));
                            ui.end_row();
                        }
                        ui.label("Width");
                        ui.add(egui::Slider::new(&mut p.panel_size[0], 260.0..=1000.0).suffix(" px").trailing_fill(true));
                        ui.end_row();
                        ui.label("Height");
                        ui.add(egui::Slider::new(&mut p.panel_size[1], 260.0..=1000.0).suffix(" px").trailing_fill(true));
                        ui.end_row();
                    }
                    Shape::Pill => {
                        ui.label("Width");
                        ui.add(egui::Slider::new(&mut p.pill_size[0], 280.0..=900.0).suffix(" px").trailing_fill(true));
                        ui.end_row();
                        ui.label("Height");
                        ui.add(egui::Slider::new(&mut p.pill_size[1], 36.0..=90.0).suffix(" px").trailing_fill(true));
                        ui.end_row();
                    }
                    Shape::Circle => {
                        ui.label("Diameter");
                        ui.add(egui::Slider::new(&mut p.circle_size, 80.0..=320.0).suffix(" px").trailing_fill(true));
                        ui.end_row();
                    }
                }

                ui.label("Opacity");
                ui.add(
                    egui::Slider::new(&mut p.opacity, 0.15..=1.0)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                        .trailing_fill(true),
                );
                ui.end_row();
                ui.label("Glass");
                ui.vertical(|ui| {
                    ui.checkbox(&mut p.glass_blur, "Frost what's behind the HUD")
                        .on_hover_text("Windows only. While this is on, screenshots and screen recordings leave the HUD out.");
                    ui.checkbox(&mut p.solid_on_hover, "Go solid when the mouse is over it");
                });
                ui.end_row();
                ui.label("Text size");
                ui.add(
                    egui::Slider::new(&mut p.text_scale, 0.7..=1.8)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                        .trailing_fill(true),
                );
                ui.end_row();
            });

            section(ui, "Typing");
            egui::Grid::new("typing").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                let s = &self.shared;
                let mut wpm = s.wpm.load(Relaxed);
                ui.label("Speed");
                if ui
                    .add(egui::Slider::new(&mut wpm, MIN_WPM..=MAX_WPM).logarithmic(true).suffix(" wpm").trailing_fill(true))
                    .changed()
                {
                    s.wpm.store(wpm, Relaxed);
                }
                ui.end_row();
                let mut j = s.jitter.load(Relaxed);
                ui.label("Human feel");
                if ui.add(egui::Slider::new(&mut j, 0..=100).suffix("%").trailing_fill(true)).changed() {
                    s.jitter.store(j, Relaxed);
                }
                ui.end_row();
                let mut pp = s.punct_pause.load(Relaxed);
                ui.label("Pause after . ! ?");
                if ui.add(egui::Slider::new(&mut pp, 0..=1500).suffix(" ms").trailing_fill(true)).changed() {
                    s.punct_pause.store(pp, Relaxed);
                }
                ui.end_row();
                let mut cd = s.countdown.load(Relaxed);
                ui.label("Countdown");
                if ui.add(egui::Slider::new(&mut cd, 0..=10).suffix(" s").trailing_fill(true)).changed() {
                    s.countdown.store(cd, Relaxed);
                }
                ui.end_row();

                ui.label("Focus");
                let mut nsf = self.prefs.no_steal_focus;
                if ui
                    .checkbox(&mut nsf, "Clicking the HUD doesn't steal focus")
                    .on_hover_text("Keeps your cursor in the app you're typing into when you press HUD buttons.")
                    .changed()
                {
                    self.prefs.no_steal_focus = nsf;
                    self.refresh_focus_mode(None);
                }
                ui.end_row();

                if target::CAN_LOCK {
                    ui.label("Browser");
                    let helper = s.bridge.get().map(|b| (b.listening.load(Relaxed), b.connected()));
                    let (text, color) = match helper {
                        Some((_, true)) => ("Helper extension connected", theme::blue()),
                        Some((false, _)) => ("Another Scribe is talking to the browser", theme::warn()),
                        _ => ("Helper extension not loaded", theme::muted()),
                    };
                    ui.label(RichText::new(text).color(color)).on_hover_text(
                        "Lock onto a Chrome or Edge tab needs the small helper in the chrome-extension folder. \
                         Load it once from chrome://extensions (Developer mode > Load unpacked).",
                    );
                    ui.end_row();
                }
            });

            section(ui, "Hotkeys");
            ui.label(RichText::new("They work from any app. Click one, then press the new keys. Esc cancels.").small().color(theme::muted()));
            ui.add_space(4.0);
            egui::Grid::new("hotkeys").num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
                for a in Action::ALL {
                    ui.label(a.label());
                    let recording = self.recording == Some(a);
                    let text = if recording { "Press keys…".to_string() } else { self.keys(a) };
                    let btn = if recording {
                        theme::primary(&text)
                    } else {
                        egui::Button::new(RichText::new(text).monospace().color(theme::blue_dark()))
                    };
                    if ui.add(btn.min_size(Vec2::new(140.0, 0.0))).clicked() {
                        if recording {
                            self.finish_recording(None);
                        } else {
                            self.start_recording(a, &ctx);
                        }
                    }
                    let is_default = hotkeys::binding(&self.prefs.hotkeys, a) == a.default_keys();
                    if ui
                        .add_enabled(!is_default && self.recording.is_none(), egui::Button::new("↺").small())
                        .on_hover_text(format!("Back to {}", hotkeys::pretty(a.default_keys())))
                        .clicked()
                    {
                        self.prefs.hotkeys.remove(a.id());
                        self.hotkey_problems = self.hotkeys.apply(&self.prefs.hotkeys);
                    }
                    ui.end_row();
                }
            });
            if !self.record_error.is_empty() && self.recording.is_some() {
                ui.label(RichText::new(&self.record_error).small().color(theme::warn()));
            }
            for p in &self.hotkey_problems {
                ui.label(RichText::new(format!("⚠ {p}")).small().color(theme::warn()));
            }

            ui.add_space(10.0);
            if ui.button("Quit Scribe").clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        });
    }
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(title).strong().color(theme::blue_dark()));
    ui.add_space(2.0);
}

fn load_logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/scribe-64.png")).ok()?;
    let img = egui::ColorImage::from_rgba_unmultiplied(
        [icon.width as usize, icon.height as usize],
        &icon.rgba,
    );
    Some(ctx.load_texture("scribe-logo", img, egui::TextureOptions::LINEAR))
}

fn arc(painter: &egui::Painter, c: Pos2, r: f32, frac: f32, stroke: Stroke) {
    let frac = frac.clamp(0.0, 1.0);
    if frac <= 0.0 {
        return;
    }
    let n = ((96.0 * frac).ceil() as usize).max(2);
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = -FRAC_PI_2 + TAU * frac * (i as f32 / n as f32);
            c + r * Vec2::new(a.cos(), a.sin())
        })
        .collect();
    painter.add(egui::Shape::line(pts, stroke));
}

impl eframe::App for Hud {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.housekeeping(ctx);
        if self.shared.start_requested.swap(false, Relaxed) {
            self.start_or_toggle();
        }
        // Mirror live values so they're saved on exit.
        self.prefs.wpm = self.shared.wpm.load(Relaxed);
        self.prefs.jitter = self.shared.jitter.load(Relaxed);
        self.prefs.punct_pause = self.shared.punct_pause.load(Relaxed);
        self.prefs.countdown = self.shared.countdown.load(Relaxed);
        if self.running() || self.shared.status() == Status::Countdown {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.apply_text_scale(&ctx);
        self.sync_size(&ctx);
        self.record_keys(&ctx);

        // Windows resets extended window styles whenever the window's state
        // changes, so put "don't take focus" back each frame.
        target::set_no_activate(self.hwnd, !self.want_keyboard() && self.prefs.no_steal_focus);

        let rect = ui.max_rect();
        self.sync_region(&ctx, rect);

        let hovered = ctx.input(|i| i.pointer.hover_pos().is_some());
        let opacity = if self.prefs.solid_on_hover && hovered && !self.show_settings {
            1.0
        } else {
            self.prefs.opacity
        };

        let kind = self.outline_kind(rect);
        let painter = ui.painter().clone();
        if self.blur_on {
            if let Some(tex) = self.backdrop.texture(&ctx, self.hwnd) {
                theme::paint_backdrop(&painter, rect, kind, tex.id());
            }
        }
        theme::paint_glass(&painter, rect, kind, opacity);

        if let Some((path, at)) = self.snapshot.clone() {
            if Instant::now() >= at {
                self.snapshot = None;
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                    let [w, h] = img.resolution();
                    let bytes: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                    if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                        let _ = buf.save(&path);
                    }
                })));
            } else {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
        // Content fades less than the glass so text stays readable.
        ui.set_opacity(0.72 + 0.28 * opacity);

        // Empty space: drag to move, right-click for the menu.
        let bg = ui.interact(rect, ui.scope_id().with("bg"), Sense::click_and_drag());
        if bg.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        bg.context_menu(|ui| self.context_menu(ui));

        match self.current_shape() {
            Shape::Circle => self.circle_ui(ui, rect),
            Shape::Pill => {
                let pad = Vec2::new((rect.height() * 0.3).max(10.0), 4.0);
                ui.scope_builder(UiBuilder::new().max_rect(rect.shrink2(pad)), |ui| self.pill_ui(ui));
            }
            _ => {
                let pad = 14.0 + (self.prefs.radius * 0.25).min(8.0);
                let inner = rect.shrink(pad);
                ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
                    if self.show_settings {
                        self.settings_ui(ui);
                    } else {
                        self.panel_ui(ui);
                    }
                });
                if !self.show_settings {
                    resize_grip(ui, rect, self.current_shape() == Shape::Rounded, self.prefs.radius);
                }
            }
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, PREFS_KEY, &self.prefs);
    }

    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shared.stop();
    }
}

fn resize_grip(ui: &mut egui::Ui, rect: Rect, rounded: bool, radius: f32) {
    // Sit inside the curve on rounded corners.
    let inset = if rounded { radius * 0.29 } else { 0.0 };
    let corner = rect.max - Vec2::splat(inset + 3.0);
    let size = 16.0;
    let grip = Rect::from_min_max(corner - Vec2::splat(size), corner);
    let resp = ui
        .interact(grip, ui.scope_id().with("grip"), Sense::drag())
        .on_hover_cursor(egui::CursorIcon::ResizeNwSe);
    if resp.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::BeginResize(egui::ResizeDirection::SouthEast));
    }
    let p = ui.painter();
    let col = if theme::is_dark() { Color32::from_white_alpha(70) } else { Color32::from_black_alpha(60) };
    for k in [4.0, 8.0, 12.0] {
        p.line_segment(
            [Pos2::new(corner.x - k, corner.y), Pos2::new(corner.x, corner.y - k)],
            Stroke::new(1.2, col),
        );
    }
}
