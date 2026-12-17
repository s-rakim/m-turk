//! The overlay: a small always-on-top window you can reshape, resize and fade.

use crate::engine::{Shared, Status, MAX_WPM, MIN_WPM};
use crate::target::{self, LockTarget, CAN_LOCK};
use eframe::egui::{
    self, text::LayoutJob, Align, Align2, Color32, FontId, Layout, Pos2, Rect, RichText, Sense,
    Stroke, TextFormat, TextStyle, UiBuilder, Vec2, ViewportCommand,
};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use serde::{Deserialize, Serialize};
use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PREFS_KEY: &str = "scribe-prefs";
const SETTINGS_SIZE: [f32; 2] = [370.0, 560.0];
const ACCENT: Color32 = Color32::from_rgb(92, 170, 255);
const BG: [u8; 3] = [18, 20, 27];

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
    pub shape: Shape,
    pub radius: f32,
    pub panel_size: [f32; 2],
    pub pill_size: [f32; 2],
    pub circle_size: f32,
    pub opacity: f32,
    pub solid_on_hover: bool,
    pub text_scale: f32,
    pub no_steal_focus: bool,
    pub wpm: u32,
    pub jitter: u32,
    pub punct_pause: u32,
    pub countdown: u32,
    pub text: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            shape: Shape::Rounded,
            radius: 14.0,
            panel_size: [360.0, 400.0],
            pill_size: [430.0, 48.0],
            circle_size: 130.0,
            opacity: 0.92,
            solid_on_hover: true,
            text_scale: 1.0,
            no_steal_focus: true,
            wpm: 60,
            jitter: 35,
            punct_pause: 250,
            countdown: 2,
            text: String::new(),
        }
    }
}

enum Cmd {
    ToggleHidden,
}

pub struct Hud {
    prefs: Prefs,
    shared: Arc<Shared>,
    hwnd: usize,
    _hotkeys: Option<GlobalHotKeyManager>,
    cmds: Arc<Mutex<Vec<Cmd>>>,
    hidden: bool,
    editing: bool,
    show_settings: bool,
    last_size: Vec2,
    size_set_at: Instant,
    lock_wait_until: Option<Instant>,
    base_text: Vec<(TextStyle, f32)>,
    applied_scale: f32,
    scroll_acc: f32,
    logo: Option<egui::TextureHandle>,
}

pub fn run() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Scribe")
            .with_inner_size([360.0, 400.0])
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
    eframe::run_native("Scribe", options, Box::new(|cc| Ok(Box::new(Hud::new(cc)))))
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
        let prefs: Prefs = cc
            .storage
            .and_then(|s| eframe::get_value(s, PREFS_KEY))
            .unwrap_or_default();

        let shared = Arc::new(Shared::default());
        shared.wpm.store(prefs.wpm, Relaxed);
        shared.jitter.store(prefs.jitter, Relaxed);
        shared.punct_pause.store(prefs.punct_pause, Relaxed);
        shared.countdown.store(prefs.countdown, Relaxed);

        let hwnd = window_handle(cc);
        shared.own_window.store(hwnd, Relaxed);
        target::set_no_activate(hwnd, prefs.no_steal_focus);

        let ctx = cc.egui_ctx.clone();
        {
            let ctx = ctx.clone();
            shared.set_repaint(move || ctx.request_repaint());
        }

        let cmds = Arc::new(Mutex::new(Vec::new()));
        let hotkeys = install_hotkeys(&shared, &cmds, &ctx);

        let base_text = egui::Style::default()
            .text_styles
            .iter()
            .map(|(k, f)| (k.clone(), f.size))
            .collect();

        Hud {
            prefs,
            shared,
            hwnd,
            _hotkeys: hotkeys,
            cmds,
            hidden: false,
            editing: false,
            show_settings: false,
            last_size: Vec2::ZERO,
            size_set_at: Instant::now(),
            lock_wait_until: None,
            base_text,
            applied_scale: 0.0,
            scroll_acc: 0.0,
            logo: load_logo(&cc.egui_ctx),
        }
    }

    fn running(&self) -> bool {
        self.shared.running.load(Relaxed)
    }

    fn locked(&self) -> Option<LockTarget> {
        self.shared.lock.lock().unwrap().clone()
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
        match target::capture_foreground(self.hwnd) {
            Some(t) => *self.shared.lock.lock().unwrap() = Some(t),
            None => {
                // The HUD itself has focus, so give the user a moment to click
                // the window they mean.
                self.lock_wait_until = Some(Instant::now() + Duration::from_secs(5));
                self.shared.set_message("Click the window you want to lock to…");
            }
        }
    }

    fn set_editing(&mut self, on: bool, ctx: Option<&egui::Context>) {
        self.editing = on;
        target::set_no_activate(self.hwnd, !on && self.prefs.no_steal_focus);
        if on {
            if let Some(ctx) = ctx {
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
        }
    }

    fn housekeeping(&mut self, ctx: &egui::Context) {
        let cmds: Vec<Cmd> = std::mem::take(&mut *self.cmds.lock().unwrap());
        for c in cmds {
            match c {
                Cmd::ToggleHidden => {
                    self.hidden = !self.hidden;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(!self.hidden));
                }
            }
        }
        if let Some(until) = self.lock_wait_until {
            if let Some(t) = target::capture_foreground(self.hwnd) {
                *self.shared.lock.lock().unwrap() = Some(t);
                self.lock_wait_until = None;
                self.shared.set_message("");
            } else if Instant::now() > until {
                self.lock_wait_until = None;
                self.shared.set_message("Lock cancelled: no other window was clicked.");
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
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

    // ------------------------------------------------------------------ UI bits

    fn status_text(&self) -> (String, Color32) {
        let s = &self.shared;
        let msg = s.message.lock().unwrap().clone();
        if !msg.is_empty() {
            return (msg, Color32::from_rgb(255, 170, 90));
        }
        let done = s.done.load(Relaxed);
        let total = s.total.load(Relaxed);
        let t = match s.status() {
            Status::Idle => {
                let n = self.prefs.text.chars().count();
                if n == 0 {
                    "Copy some text, then hit Paste".into()
                } else {
                    format!("{n} characters ready · F8 to start")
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
        (t, Color32::from_gray(190))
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
        if !self.running() {
            "▶"
        } else if self.shared.paused.load(Relaxed) {
            "▶"
        } else {
            "⏸"
        }
    }

    fn speed_buttons(&mut self, ui: &mut egui::Ui) {
        if ui.small_button("−").on_hover_text("Slower (Ctrl+Shift+Down)").clicked() {
            self.shared.nudge_wpm(-5);
        }
        ui.label(RichText::new(format!("{} wpm", self.shared.wpm.load(Relaxed))).monospace());
        if ui.small_button("+").on_hover_text("Faster (Ctrl+Shift+Up)").clicked() {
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
        let tip = match &locked {
            Some(t) => format!(
                "Locked to \"{}\". Scribe keeps typing there even when another window is in front. Click to unlock (Ctrl+Shift+L).",
                t.title
            ),
            None => "Lock to the window you're in now, so typing carries on in the background while you use other apps (Ctrl+Shift+L).".into(),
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
        if ui.button(if self.running() { "⏯ Pause / resume (F8)" } else { "▶ Start (F8)" }).clicked() {
            self.start_or_toggle();
            ui.close();
        }
        if ui.add_enabled(self.running(), egui::Button::new("⏹ Stop (F9)")).clicked() {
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
        ui.menu_button("Shape", |ui| {
            for s in Shape::ALL {
                if ui.radio_value(&mut self.prefs.shape, s, s.label()).clicked() {
                    ui.close();
                }
            }
        });
        ui.add(egui::Slider::new(&mut self.prefs.opacity, 0.15..=1.0).text("Opacity").show_value(false));
        if ui.button("⚙ Settings…").clicked() {
            self.show_settings = true;
            ui.close();
        }
        if ui.button("Hide (Ctrl+Shift+H brings it back)").clicked() {
            self.cmds.lock().unwrap().push(Cmd::ToggleHidden);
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
                let h = ui.text_style_height(&TextStyle::Body) * 1.3;
                ui.add(egui::Image::new((logo.id(), Vec2::splat(h))));
            }
            ui.label(RichText::new("Scribe").strong().color(ACCENT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("×").on_hover_text("Quit").clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                if ui.small_button("⚙").on_hover_text("Size, shape, opacity…").clicked() {
                    self.show_settings = true;
                }
                if ui.small_button("🔄").on_hover_text("Cycle shape").clicked() {
                    let i = Shape::ALL.iter().position(|s| *s == self.prefs.shape).unwrap_or(0);
                    self.prefs.shape = Shape::ALL[(i + 1) % Shape::ALL.len()];
                }
            });
        });
        ui.add_space(2.0);

        // Text
        let text_h = (ui.available_height() - 150.0 * self.prefs.text_scale).max(30.0);
        egui::Frame::new()
            .fill(Color32::from_black_alpha(90))
            .corner_radius(6.0)
            .inner_margin(6.0)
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
                            ui.weak("Copy text anywhere, then press 📋 Paste.");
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
            ui.label("Speed");
            let mut wpm = self.shared.wpm.load(Relaxed);
            if ui.small_button("−").clicked() {
                self.shared.nudge_wpm(-5);
                wpm = self.shared.wpm.load(Relaxed);
            }
            let r = ui.add(
                egui::Slider::new(&mut wpm, MIN_WPM..=MAX_WPM)
                    .logarithmic(true)
                    .suffix(" wpm"),
            );
            if r.changed() {
                self.shared.wpm.store(wpm, Relaxed);
            }
            if ui.small_button("+").clicked() {
                self.shared.nudge_wpm(5);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Human feel");
            let mut j = self.shared.jitter.load(Relaxed);
            if ui
                .add(egui::Slider::new(&mut j, 0..=100).suffix("%"))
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
            if ui.add(egui::Button::new(RichText::new(label).strong())).on_hover_text("F8").clicked() {
                self.start_or_toggle();
            }
            if ui.add_enabled(self.running(), egui::Button::new("⏹ Stop")).on_hover_text("F9").clicked() {
                self.shared.stop();
            }
            self.lock_button(ui, false);
        });

        let where_to = match self.locked() {
            Some(t) => format!("🔒 {}", if t.title.is_empty() { "(untitled window)".into() } else { t.title }),
            None => "Types into whichever window has focus".into(),
        };
        ui.add(egui::Label::new(RichText::new(where_to).small().weak()).truncate());

        let (status, color) = self.status_text();
        ui.add(egui::ProgressBar::new(self.progress()).desired_height(6.0).fill(ACCENT));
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
        job.append(a, 0.0, TextFormat::simple(font.clone(), ACCENT.gamma_multiply(0.7)));
        job.append(b, 0.0, TextFormat::simple(font, Color32::from_gray(225)));
        job
    }

    fn pill_ui(&mut self, ui: &mut egui::Ui) {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if ui.button(RichText::new(self.play_label()).strong()).on_hover_text("Start / pause (F8)").clicked() {
                self.start_or_toggle();
            }
            if ui.add_enabled(self.running(), egui::Button::new("⏹")).on_hover_text("Stop (F9)").clicked() {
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
                ui.add(
                    egui::ProgressBar::new(self.progress())
                        .desired_height(6.0)
                        .fill(ACCENT),
                )
                .on_hover_text(status);
            });
        });
    }

    fn circle_ui(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let c = rect.center();
        let r = rect.width().min(rect.height()) / 2.0 - 2.0;
        let painter = ui.painter().clone();

        // Progress ring
        painter.circle_stroke(c, r - 5.0, Stroke::new(4.0, Color32::from_white_alpha(25)));
        arc(&painter, c, r - 5.0, self.progress(), Stroke::new(4.0, ACCENT));

        // Play / pause
        let br = r * 0.42;
        let btn = Rect::from_center_size(c - Vec2::new(0.0, r * 0.08), Vec2::splat(br * 2.0));
        let resp = ui.interact(btn, ui.scope_id().with("play"), Sense::click());
        let fill = if resp.hovered() { ACCENT } else { ACCENT.gamma_multiply(0.8) };
        painter.circle_filled(btn.center(), br, fill);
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
            Color32::from_gray(210),
        );
        if self.locked().is_some() {
            painter.text(
                Pos2::new(c.x, c.y - r * 0.68),
                Align2::CENTER_CENTER,
                "🔒",
                FontId::proportional((r * 0.16).max(9.0)),
                Color32::from_gray(210),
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
        ui.horizontal(|ui| {
            ui.label(RichText::new("⚙ Settings").strong().color(ACCENT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Done").clicked() {
                    self.show_settings = false;
                }
            });
        });
        ui.separator();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("settings").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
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
                            ui.add(egui::Slider::new(&mut p.radius, 2.0..=40.0).suffix(" px"));
                            ui.end_row();
                        }
                        ui.label("Width");
                        ui.add(egui::Slider::new(&mut p.panel_size[0], 260.0..=1000.0).suffix(" px"));
                        ui.end_row();
                        ui.label("Height");
                        ui.add(egui::Slider::new(&mut p.panel_size[1], 260.0..=1000.0).suffix(" px"));
                        ui.end_row();
                    }
                    Shape::Pill => {
                        ui.label("Width");
                        ui.add(egui::Slider::new(&mut p.pill_size[0], 260.0..=900.0).suffix(" px"));
                        ui.end_row();
                        ui.label("Height");
                        ui.add(egui::Slider::new(&mut p.pill_size[1], 34.0..=90.0).suffix(" px"));
                        ui.end_row();
                    }
                    Shape::Circle => {
                        ui.label("Diameter");
                        ui.add(egui::Slider::new(&mut p.circle_size, 70.0..=320.0).suffix(" px"));
                        ui.end_row();
                    }
                }

                ui.label("Opacity");
                ui.add(egui::Slider::new(&mut p.opacity, 0.15..=1.0).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)));
                ui.end_row();
                ui.label("");
                ui.checkbox(&mut p.solid_on_hover, "Go solid when the mouse is over it");
                ui.end_row();
                ui.label("Text size");
                ui.add(egui::Slider::new(&mut p.text_scale, 0.7..=1.8).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)));
                ui.end_row();

                ui.separator();
                ui.separator();
                ui.end_row();

                let s = &self.shared;
                let mut wpm = s.wpm.load(Relaxed);
                ui.label("Speed");
                if ui.add(egui::Slider::new(&mut wpm, MIN_WPM..=MAX_WPM).logarithmic(true).suffix(" wpm")).changed() {
                    s.wpm.store(wpm, Relaxed);
                }
                ui.end_row();
                let mut j = s.jitter.load(Relaxed);
                ui.label("Human feel");
                if ui.add(egui::Slider::new(&mut j, 0..=100).suffix("%")).changed() {
                    s.jitter.store(j, Relaxed);
                }
                ui.end_row();
                let mut pp = s.punct_pause.load(Relaxed);
                ui.label("Pause after . ! ?");
                if ui.add(egui::Slider::new(&mut pp, 0..=1500).suffix(" ms")).changed() {
                    s.punct_pause.store(pp, Relaxed);
                }
                ui.end_row();
                let mut cd = s.countdown.load(Relaxed);
                ui.label("Countdown");
                if ui.add(egui::Slider::new(&mut cd, 0..=10).suffix(" s")).changed() {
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
                    target::set_no_activate(self.hwnd, nsf && !self.editing);
                }
                ui.end_row();
            });

            ui.add_space(8.0);
            ui.label(RichText::new("Hotkeys (work from any app)").strong());
            for (k, v) in [
                ("F8", "Start / pause / resume"),
                ("F9", "Stop"),
                ("Ctrl+Shift+↑ / ↓", "Faster / slower (5 wpm)"),
                ("Ctrl+Shift+L", "Lock / unlock to the window in front"),
                ("Ctrl+Shift+H", "Hide / show the HUD"),
            ] {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(k).monospace().color(ACCENT));
                    ui.label(v);
                });
            }
            ui.add_space(6.0);
            if ui.button("Quit Scribe").clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
        });
    }
}

fn load_logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/scribe-light.png")).ok()?;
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

fn install_hotkeys(
    shared: &Arc<Shared>,
    cmds: &Arc<Mutex<Vec<Cmd>>>,
    ctx: &egui::Context,
) -> Option<GlobalHotKeyManager> {
    let manager = match GlobalHotKeyManager::new() {
        Ok(m) => m,
        Err(e) => {
            shared.set_message(format!("Hotkeys unavailable: {e}"));
            return None;
        }
    };
    let cs = Some(Modifiers::CONTROL | Modifiers::SHIFT);
    let start = HotKey::new(None, Code::F8);
    let stop = HotKey::new(None, Code::F9);
    let faster = HotKey::new(cs, Code::ArrowUp);
    let slower = HotKey::new(cs, Code::ArrowDown);
    let lock = HotKey::new(cs, Code::KeyL);
    let hide = HotKey::new(cs, Code::KeyH);

    let mut failed = Vec::new();
    for (name, hk) in [
        ("F8", start),
        ("F9", stop),
        ("Ctrl+Shift+Up", faster),
        ("Ctrl+Shift+Down", slower),
        ("Ctrl+Shift+L", lock),
        ("Ctrl+Shift+H", hide),
    ] {
        if manager.register(hk).is_err() {
            failed.push(name);
        }
    }
    if !failed.is_empty() {
        shared.set_message(format!("Another app already uses: {}", failed.join(", ")));
    }

    let (shared, cmds, ctx) = (Arc::clone(shared), Arc::clone(cmds), ctx.clone());
    GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
        if ev.state != HotKeyState::Pressed {
            return;
        }
        let id = ev.id;
        if id == start.id() {
            if !shared.running.load(Relaxed) {
                // The HUD keeps its own copy of the text; ask it to hand it over.
                shared.start_requested.store(true, Relaxed);
            } else {
                shared.toggle();
            }
        } else if id == stop.id() {
            shared.stop();
        } else if id == faster.id() {
            shared.nudge_wpm(5);
        } else if id == slower.id() {
            shared.nudge_wpm(-5);
        } else if id == lock.id() {
            if !shared.running.load(Relaxed) {
                let mut l = shared.lock.lock().unwrap();
                if l.is_some() {
                    *l = None;
                } else {
                    *l = target::capture_foreground(shared.own_window.load(Relaxed));
                }
            }
        } else if id == hide.id() {
            cmds.lock().unwrap().push(Cmd::ToggleHidden);
        }
        ctx.request_repaint();
    }));
    Some(manager)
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

        let hovered = ctx.input(|i| i.pointer.hover_pos().is_some());
        let opacity = if self.prefs.solid_on_hover && hovered { 1.0 } else { self.prefs.opacity };
        ui.set_opacity(opacity);

        let rect = ui.max_rect();
        let shape = self.current_shape();
        let fill = Color32::from_rgba_unmultiplied(BG[0], BG[1], BG[2], 238);
        let edge = Stroke::new(1.0, Color32::from_white_alpha(38));
        let painter = ui.painter().clone();
        match shape {
            Shape::Circle => {
                let r = rect.width().min(rect.height()) / 2.0 - 1.0;
                painter.circle(rect.center(), r, fill, edge);
            }
            _ => {
                let radius = match shape {
                    Shape::Rectangle => 0.0,
                    Shape::Rounded => self.prefs.radius,
                    _ => rect.height() / 2.0,
                };
                let r = rect.shrink(0.5);
                painter.rect(r, radius, fill, edge, egui::StrokeKind::Inside);
            }
        }

        // Empty space: drag to move, right-click for the menu.
        let bg = ui.interact(rect, ui.scope_id().with("bg"), Sense::click_and_drag());
        if bg.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        bg.context_menu(|ui| self.context_menu(ui));

        match shape {
            Shape::Circle => self.circle_ui(ui, rect),
            Shape::Pill => {
                let pad = Vec2::new((rect.height() * 0.35).max(10.0), 4.0);
                ui.scope_builder(UiBuilder::new().max_rect(rect.shrink2(pad)), |ui| self.pill_ui(ui));
            }
            _ => {
                let inner = rect.shrink(12.0);
                ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
                    if self.show_settings {
                        self.settings_ui(ui);
                    } else {
                        self.panel_ui(ui);
                    }
                });
                if !self.show_settings {
                    resize_grip(ui, rect);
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

fn resize_grip(ui: &mut egui::Ui, rect: Rect) {
    let size = 14.0;
    let grip = Rect::from_min_max(rect.max - Vec2::splat(size), rect.max);
    let resp = ui
        .interact(grip, ui.scope_id().with("grip"), Sense::drag())
        .on_hover_cursor(egui::CursorIcon::ResizeNwSe);
    if resp.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::BeginResize(egui::ResizeDirection::SouthEast));
    }
    let p = ui.painter();
    let col = Color32::from_white_alpha(70);
    for k in [4.0, 8.0, 12.0] {
        p.line_segment(
            [Pos2::new(rect.max.x - k, rect.max.y - 2.0), Pos2::new(rect.max.x - 2.0, rect.max.y - k)],
            Stroke::new(1.0, col),
        );
    }
}
