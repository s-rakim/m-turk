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
    /// Colour mixed into the glass.
    pub glass_tint: [u8; 3],
    /// Gradient for sliders, progress and the Start button.
    pub accent: theme::Accent,
    pub text_scale: f32,
    pub no_steal_focus: bool,
    /// Hide in the system tray while typing into a locked window.
    pub tuck_away: bool,
    pub wpm: u32,
    pub jitter: u32,
    pub punct_pause: u32,
    pub countdown: u32,
    pub hotkeys: Bindings,
    pub text: String,
    /// What this window is called; empty means "Scribe 1", "Scribe 2"…
    pub session_name: String,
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
            glass_tint: theme::GLASS[0].1,
            accent: theme::Accent::Aurora,
            text_scale: 1.0,
            no_steal_focus: true,
            tuck_away: true,
            wpm: 60,
            jitter: 35,
            punct_pause: 250,
            countdown: 2,
            hotkeys: Bindings::new(),
            text: String::new(),
            session_name: String::new(),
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
    accent_applied: theme::Accent,
    /// 1 for the first Scribe window, 2+ for the others.
    instance: u32,
    /// Just opened for the first time: step aside from window 1.
    offset_pending: bool,
    tray: Option<crate::tray::Tray>,
    was_running: bool,
    /// Typing a new name for this window.
    renaming: bool,
    title_applied: String,
    /// While dragging the HUD: where the pointer and the window started.
    drag: Option<((i32, i32), (i32, i32))>,
}

pub fn run(
    settings: Option<std::path::PathBuf>,
    instance: u32,
    fresh: bool,
    snapshot: Option<std::path::PathBuf>,
) -> eframe::Result {
    let options = eframe::NativeOptions {
        persistence_path: settings,
        viewport: egui::ViewportBuilder::default()
            .with_title(crate::instance::name(instance))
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
            let mut hud = Hud::new(cc, instance, fresh);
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
    fn new(cc: &eframe::CreationContext<'_>, instance: u32, fresh: bool) -> Self {
        let mut prefs: Prefs = cc
            .storage
            .and_then(|s| eframe::get_value(s, PREFS_KEY))
            .unwrap_or_default();
        if fresh {
            // A new window starts with window 1's look but not its text or name.
            prefs.text.clear();
            prefs.session_name.clear();
        }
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
        theme::set_accent(prefs.accent);
        theme::set_tint(prefs.glass_tint);
        let prefs_accent = prefs.accent;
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
        // Global hotkeys can only belong to one program, so they stay with
        // the first Scribe window.
        let hotkey_problems = if instance == 1 { hotkeys.apply(&prefs.hotkeys) } else { Vec::new() };

        let tray = {
            let events = Arc::clone(&hotkey_events);
            let ctx = ctx.clone();
            let name = match prefs.session_name.trim() {
                "" => crate::instance::name(instance),
                n => n.to_string(),
            };
            crate::tray::Tray::new(&name, move || {
                events.lock().unwrap().push(hotkeys::Event::ToggleHidden);
                ctx.request_repaint();
            })
        };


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
            accent_applied: prefs_accent,
            instance,
            offset_pending: fresh,
            tray,
            was_running: false,
            renaming: false,
            title_applied: String::new(),
            drag: None,
        }
    }

    fn session_name(&self) -> String {
        match self.prefs.session_name.trim() {
            "" => crate::instance::name(self.instance),
            n => n.to_string(),
        }
    }

    fn set_renaming(&mut self, on: bool, ctx: &egui::Context) {
        if self.renaming != on {
            self.renaming = on;
            self.refresh_focus_mode(Some(ctx));
        }
    }

    fn apply_hotkeys(&mut self) {
        self.hotkey_problems = if self.instance == 1 { self.hotkeys.apply(&self.prefs.hotkeys) } else { Vec::new() };
    }

    fn running(&self) -> bool {
        self.shared.running.load(Relaxed)
    }

    fn open_another(&self) {
        if let Err(e) = crate::instance::open_another() {
            self.shared.set_message(format!("Couldn't open another window: {e}"));
        }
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
        self.editing || self.recording.is_some() || self.renaming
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
        self.apply_hotkeys();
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

    /// Get out of the way once locked typing starts, keep the tray tooltip
    /// current, and step a brand-new window aside so it doesn't sit exactly
    /// on top of window 1.
    fn tuck_and_tray(&mut self, ctx: &egui::Context) {
        let running = self.running();
        if running && !self.was_running && self.prefs.tuck_away && self.tray.is_some() && self.locked().is_some() && !self.hidden {
            self.hidden = true;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        self.was_running = running;

        if self.tray.is_some() {
            let (status, _) = self.status_text();
            let name = self.session_name();
            let tip = match self.locked() {
                Some(t) if running => format!("{name}: {status} into {}", t.title),
                _ => format!("{name}: {status}"),
            };
            if let Some(tray) = &mut self.tray {
                tray.set_tip(&tip);
            }
        }

        let title = self.session_name();
        if title != self.title_applied {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title_applied = title;
        }

        if self.offset_pending {
            if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
                self.offset_pending = false;
                let step = 36.0 * (self.instance.saturating_sub(1)) as f32;
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(r.min + Vec2::splat(step)));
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
        theme::set_tint(self.prefs.glass_tint);
        if self.prefs.accent != self.accent_applied {
            self.accent_applied = self.prefs.accent;
            theme::set_accent(self.prefs.accent);
            theme::apply_visuals(ctx, self.dark);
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
        if ui.button("➕ Open another Scribe window").clicked() {
            self.open_another();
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
        ui.horizontal(|ui| {
            theme::rail(ui, &mut self.prefs.opacity, 0.15..=1.0, false);
            ui.label("Opacity");
        });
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
            let size = ui.text_style_height(&TextStyle::Body) * 1.1;
            if self.renaming {
                let hint = crate::instance::name(self.instance);
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.prefs.session_name)
                        .hint_text(hint)
                        .font(FontId::proportional(size))
                        .char_limit(40)
                        .desired_width(150.0),
                );
                if !r.has_focus() && !r.lost_focus() {
                    r.request_focus();
                }
                if r.lost_focus() {
                    self.set_renaming(false, &ctx);
                }
            } else {
                let r = ui
                    .add(egui::Label::new(RichText::new(self.session_name()).strong().size(size).color(theme::text())).sense(Sense::click()))
                    .on_hover_text("Click to rename this window");
                if r.clicked() {
                    self.set_renaming(true, &ctx);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("×").on_hover_text("Quit").clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                if ui.small_button("⚙").on_hover_text("Size, shape, glass, theme, hotkeys…").clicked() {
                    self.show_settings = true;
                }
                if ui.small_button("+").on_hover_text("Open another Scribe window, to type into a second document at the same time").clicked() {
                    self.open_another();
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
            let r = slider(ui, &mut wpm, MIN_WPM..=MAX_WPM, true, |d| d.suffix(" wpm"));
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
            if slider(ui, &mut j, 0..=100, false, |d| d.suffix("%"))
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
            if theme::primary(ui, label).on_hover_text(self.keys(Action::StartPause)).clicked() {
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
        theme::progress(ui, self.progress(), 5.0);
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
            if theme::primary(ui, &self.play_label()).on_hover_text(tip).clicked() {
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
                theme::progress(ui, self.progress(), 5.0).on_hover_text(status);
            });
        });
    }

    fn circle_ui(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let c = rect.center();
        let r = rect.width().min(rect.height()) / 2.0 - 2.0;
        let painter = ui.painter().clone();

        // Progress ring
        painter.circle_stroke(c, r - 7.0, Stroke::new(4.0, theme::track()));
        arc(&painter, c, r - 7.0, self.progress(), 4.0);

        // Play / pause
        let br = r * 0.40;
        let btn = Rect::from_center_size(c - Vec2::new(0.0, r * 0.08), Vec2::splat(br * 2.0));
        let resp = ui.interact(btn, ui.scope_id().with("play"), Sense::click());
        let lift = if resp.hovered() { 0.10 } else { 0.0 };
        painter.circle_filled(btn.center() + Vec2::new(0.0, 1.5), br, Color32::from_black_alpha(25));
        painter.add(theme::gradient_mesh(btn, br, (btn.left(), btn.right()), lift));
        painter.circle_stroke(btn.center(), br - 1.0, Stroke::new(1.0, Color32::from_white_alpha(90)));
        painter.text(
            btn.center(),
            Align2::CENTER_CENTER,
            self.play_label(),
            FontId::proportional(br * 0.9),
            Color32::WHITE,
        );
        let (status, _) = self.status_text();
        let name = self.session_name();
        if resp.on_hover_text(format!("{name}: {status}\nScroll to change speed · right-click for more")).clicked() {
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

        // Two small buttons low on either side: settings, and back to the
        // full panel.
        let size = (r * 0.26).max(18.0);
        let ctx = ui.ctx().clone();
        for (dx, icon, tip, id) in [
            (-1.0, "⚙", "Settings (shape, size, glass…)", "circle-settings"),
            (1.0, "🗖", "Back to the full panel", "circle-panel"),
        ] {
            let at = Pos2::new(c.x + dx * r * 0.60, c.y + r * 0.40);
            let hit = Rect::from_center_size(at, Vec2::splat(size));
            let b = ui.interact(hit, ui.scope_id().with(id), Sense::click());
            let fill = if b.hovered() { theme::accent_at(if dx < 0.0 { 0.0 } else { 1.0 }) } else { theme::field_fill() };
            let ink = if b.hovered() { Color32::WHITE } else { theme::text() };
            painter.circle_filled(at, size / 2.0, fill);
            painter.circle_stroke(at, size / 2.0, Stroke::new(1.0, theme::field_stroke()));
            painter.text(at, Align2::CENTER_CENTER, icon, FontId::proportional(size * 0.62), ink);
            if b.on_hover_text(tip).clicked() {
                if dx < 0.0 {
                    self.show_settings = true;
                } else {
                    self.prefs.shape = Shape::Rounded;
                }
                ctx.request_repaint();
            }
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
                if theme::primary(ui, "Done").clicked() {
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
                ui.label("Name");
                let hint = crate::instance::name(self.instance);
                let r = ui
                    .add(egui::TextEdit::singleline(&mut self.prefs.session_name).hint_text(hint).char_limit(40).desired_width(170.0))
                    .on_hover_text("Shows at the top of the HUD, on the window and in the tray, so you can tell Scribes apart.");
                if r.clicked() || r.gained_focus() {
                    self.set_renaming(true, &ctx);
                }
                if r.lost_focus() {
                    self.set_renaming(false, &ctx);
                }
                ui.end_row();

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
                            slider(ui, &mut p.radius, 4.0..=48.0, false, |d| d.suffix(" px").max_decimals(0));
                            ui.end_row();
                        }
                        ui.label("Width");
                        slider(ui, &mut p.panel_size[0], 260.0..=1000.0, false, |d| d.suffix(" px").max_decimals(0));
                        ui.end_row();
                        ui.label("Height");
                        slider(ui, &mut p.panel_size[1], 260.0..=1000.0, false, |d| d.suffix(" px").max_decimals(0));
                        ui.end_row();
                    }
                    Shape::Pill => {
                        ui.label("Width");
                        slider(ui, &mut p.pill_size[0], 280.0..=900.0, false, |d| d.suffix(" px").max_decimals(0));
                        ui.end_row();
                        ui.label("Height");
                        slider(ui, &mut p.pill_size[1], 36.0..=90.0, false, |d| d.suffix(" px").max_decimals(0));
                        ui.end_row();
                    }
                    Shape::Circle => {
                        ui.label("Diameter");
                        slider(ui, &mut p.circle_size, 80.0..=320.0, false, |d| d.suffix(" px").max_decimals(0));
                        ui.end_row();
                    }
                }

                ui.label("Opacity");
                slider(ui, &mut p.opacity, 0.15..=1.0, false, percent);
                ui.end_row();

                ui.label("Glass colour");
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (name, c) in theme::GLASS {
                        let color = Color32::from_rgb(c[0], c[1], c[2]);
                        if swatch(ui, color, p.glass_tint == c, name).clicked() {
                            p.glass_tint = c;
                        }
                    }
                    let preset = theme::GLASS.iter().any(|(_, c)| *c == p.glass_tint);
                    ui.add_space(4.0);
                    ui.color_edit_button_srgb(&mut p.glass_tint).on_hover_text(if preset {
                        "Pick any colour"
                    } else {
                        "Your own colour"
                    });
                });
                ui.end_row();

                ui.label("Accent");
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for a in theme::Accent::ALL {
                        if accent_chip(ui, a, p.accent == a).clicked() {
                            p.accent = a;
                        }
                    }
                });
                ui.end_row();

                ui.label("Glass");
                ui.vertical(|ui| {
                    ui.checkbox(&mut p.glass_blur, "Frost what's behind the HUD")
                        .on_hover_text("Windows only. While this is on, screenshots and screen recordings leave the HUD out.");
                    ui.checkbox(&mut p.solid_on_hover, "Go solid when the mouse is over it");
                });
                ui.end_row();
                ui.label("Text size");
                slider(ui, &mut p.text_scale, 0.7..=1.8, false, percent);
                ui.end_row();
            });

            section(ui, "Typing");
            egui::Grid::new("typing").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                let s = &self.shared;
                let mut wpm = s.wpm.load(Relaxed);
                ui.label("Speed");
                if slider(ui, &mut wpm, MIN_WPM..=MAX_WPM, true, |d| d.suffix(" wpm")).changed() {
                    s.wpm.store(wpm, Relaxed);
                }
                ui.end_row();
                let mut j = s.jitter.load(Relaxed);
                ui.label("Human feel");
                if slider(ui, &mut j, 0..=100, false, |d| d.suffix("%")).changed() {
                    s.jitter.store(j, Relaxed);
                }
                ui.end_row();
                let mut pp = s.punct_pause.load(Relaxed);
                ui.label("Pause after . ! ?");
                if slider(ui, &mut pp, 0..=1500, false, |d| d.suffix(" ms")).changed() {
                    s.punct_pause.store(pp, Relaxed);
                }
                ui.end_row();
                let mut cd = s.countdown.load(Relaxed);
                ui.label("Countdown");
                if slider(ui, &mut cd, 0..=10, false, |d| d.suffix(" s")).changed() {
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

                ui.label("Background");
                let mut tuck = self.prefs.tuck_away;
                if ui
                    .checkbox(&mut tuck, "Tuck into the tray while typing into a locked window")
                    .on_hover_text("The HUD hides as soon as locked typing starts. Click the blue quill in the taskbar corner to bring it back.")
                    .changed()
                {
                    self.prefs.tuck_away = tuck;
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
            if self.instance > 1 {
                ui.label(
                    RichText::new("Hotkeys belong to the first Scribe window. Use the buttons here, or its hotkeys for it.")
                        .small()
                        .color(theme::muted()),
                );
                ui.add_space(10.0);
                if ui.button("Close this window").clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                return;
            }
            ui.label(RichText::new("They work from any app. Click one, then press the new keys. Esc cancels.").small().color(theme::muted()));
            ui.add_space(4.0);
            egui::Grid::new("hotkeys").num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
                for a in Action::ALL {
                    ui.label(a.label());
                    let recording = self.recording == Some(a);
                    let text = if recording { "Press keys…".to_string() } else { self.keys(a) };
                    let clicked = if recording {
                        theme::primary_sized(ui, &text, Vec2::new(140.0, 0.0)).clicked()
                    } else {
                        ui.add(
                            egui::Button::new(RichText::new(text).monospace().color(theme::blue_dark()))
                                .min_size(Vec2::new(140.0, 0.0)),
                        )
                        .clicked()
                    };
                    if clicked {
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
                        self.apply_hotkeys();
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

/// Progress around the circle, shading through the accent as it goes.
fn arc(painter: &egui::Painter, c: Pos2, r: f32, frac: f32, width: f32) {
    let frac = frac.clamp(0.0, 1.0);
    if frac <= 0.0 {
        return;
    }
    let n = ((96.0 * frac).ceil() as usize).max(2);
    let at = |i: usize| {
        let a = -FRAC_PI_2 + TAU * frac * (i as f32 / n as f32);
        c + r * Vec2::new(a.cos(), a.sin())
    };
    for i in 0..n {
        let t = frac * (i as f32 + 0.5) / n as f32;
        painter.line_segment([at(i), at(i + 1)], Stroke::new(width, theme::accent_at(t)));
    }
    painter.circle_filled(at(0), width / 2.0, theme::accent_at(0.0));
    painter.circle_filled(at(n), width / 2.0, theme::accent_at(frac));
}

/// Gradient rail plus an editable number box, in place of egui's slider.
fn slider<N: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    log: bool,
    number: impl FnOnce(egui::DragValue<'_>) -> egui::DragValue<'_>,
) -> egui::Response {
    ui.horizontal(|ui| {
        let mut r = theme::rail(ui, value, range.clone(), log);
        let speed = if log { 0.5 } else { (range.end().to_f64() - range.start().to_f64()) / 300.0 };
        r |= ui.add(number(egui::DragValue::new(value).range(range).speed(speed)));
        r
    })
    .inner
}

/// Number box text for a 0..1 value shown as a percentage.
fn percent(d: egui::DragValue<'_>) -> egui::DragValue<'_> {
    d.custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
        .custom_parser(|t| t.trim().trim_end_matches('%').trim().parse::<f64>().ok().map(|v| v / 100.0))
}

/// A round colour button for the glass colour row.
fn swatch(ui: &mut egui::Ui, color: Color32, selected: bool, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    let c = rect.center();
    let p = ui.painter();
    p.circle_filled(c, 9.0, color);
    p.circle_stroke(c, 9.0, Stroke::new(1.0, Color32::from_black_alpha(45)));
    if selected || resp.hovered() {
        let ring = if selected { theme::accent_at(0.5) } else { theme::muted() };
        p.circle_stroke(c, 11.0, Stroke::new(if selected { 2.0 } else { 1.0 }, ring));
    }
    resp.on_hover_text(tip)
}

/// A pill showing an accent gradient.
fn accent_chip(ui: &mut egui::Ui, accent: theme::Accent, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(40.0, 18.0), Sense::click());
    let (a, b) = accent.colors();
    let pts = theme::outline(rect, Outline::Rect { radius: 9.0 });
    let mut mesh = egui::epaint::Mesh::default();
    let col = |q: Pos2| theme::mix(a, b, (q.x - rect.left()) / rect.width());
    mesh.colored_vertex(rect.center(), col(rect.center()));
    for q in &pts {
        mesh.colored_vertex(*q, col(*q));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    let p = ui.painter();
    p.add(mesh);
    if selected || resp.hovered() {
        let ring = if selected { theme::text() } else { theme::muted() };
        p.rect_stroke(rect.expand(2.5), 11, Stroke::new(if selected { 2.0 } else { 1.0 }, ring), egui::StrokeKind::Outside);
    }
    resp.on_hover_text(accent.label())
}

impl eframe::App for Hud {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.housekeeping(ctx);
        self.tuck_and_tray(ctx);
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
            // egui's own window drag only works while the window has keyboard
            // focus, and the HUD normally never takes it. So move it by hand.
            match (target::cursor_pos(), target::window_pos(self.hwnd)) {
                (Some(c), Some(w)) => self.drag = Some((c, w)),
                _ => ctx.send_viewport_cmd(ViewportCommand::StartDrag),
            }
        }
        if let Some((c0, w0)) = self.drag {
            if ctx.input(|i| i.pointer.primary_down()) {
                // The four-way arrows only while it's actually moving.
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                if let Some(c) = target::cursor_pos() {
                    target::move_window(self.hwnd, w0.0 + c.0 - c0.0, w0.1 + c.1 - c0.1);
                }
                ctx.request_repaint();
            } else {
                self.drag = None;
            }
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
