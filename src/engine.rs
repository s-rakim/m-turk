//! The typing loop. Runs on its own thread and reads its knobs (speed, pause,
//! stop) from shared atomics, so the HUD and the hotkeys can change them live.

use crate::bridge::Bridge;
use crate::target::{self, LockTarget};
use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const MIN_WPM: u32 = 5;
pub const MAX_WPM: u32 = 600;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Idle = 0,
    Countdown = 1,
    Typing = 2,
    Paused = 3,
    Done = 4,
    Stopped = 5,
    Failed = 6,
    /// Foreground mode only: waiting because the HUD itself has focus or a
    /// modifier key is held down.
    Waiting = 7,
}

impl Status {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Status::Countdown,
            2 => Status::Typing,
            3 => Status::Paused,
            4 => Status::Done,
            5 => Status::Stopped,
            6 => Status::Failed,
            7 => Status::Waiting,
            _ => Status::Idle,
        }
    }
}

type Repaint = Box<dyn Fn() + Send + Sync>;

/// Everything the UI, the hotkeys and the worker thread share.
pub struct Shared {
    pub wpm: AtomicU32,
    /// 0..=100, how uneven the gaps between keys are
    pub jitter: AtomicU32,
    /// extra ms after . ! ? and newlines
    pub punct_pause: AtomicU32,
    pub countdown: AtomicU32,

    status: AtomicU8,
    pub running: AtomicBool,
    pub paused: AtomicBool,
    pub stop: AtomicBool,
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    pub countdown_left: AtomicU32,

    pub text: Mutex<String>,
    pub lock: Mutex<Option<LockTarget>>,
    pub message: Mutex<String>,
    /// The HUD's own window, so foreground mode never types into itself.
    pub own_window: AtomicUsize,
    /// Set by the F8 hotkey; the HUD hands over its text and starts.
    pub start_requested: AtomicBool,
    /// The last window other than the HUD that was in front, so Lock still
    /// picks the right one after you clicked the HUD.
    pub last_foreign: Mutex<Option<LockTarget>>,
    /// Connection to the browser extension, when the HUD is running.
    pub bridge: OnceLock<Arc<Bridge>>,
    repaint: Mutex<Option<Repaint>>,
}

impl Default for Shared {
    fn default() -> Self {
        Shared {
            wpm: AtomicU32::new(60),
            jitter: AtomicU32::new(35),
            punct_pause: AtomicU32::new(250),
            countdown: AtomicU32::new(2),
            status: AtomicU8::new(Status::Idle as u8),
            running: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            done: AtomicUsize::new(0),
            total: AtomicUsize::new(0),
            countdown_left: AtomicU32::new(0),
            text: Mutex::new(String::new()),
            lock: Mutex::new(None),
            message: Mutex::new(String::new()),
            own_window: AtomicUsize::new(0),
            start_requested: AtomicBool::new(false),
            last_foreign: Mutex::new(None),
            bridge: OnceLock::new(),
            repaint: Mutex::new(None),
        }
    }
}

impl Shared {
    pub fn status(&self) -> Status {
        Status::from_u8(self.status.load(Relaxed))
    }
    fn set_status(&self, s: Status) {
        self.status.store(s as u8, Relaxed);
        self.poke();
    }
    pub fn set_repaint(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.repaint.lock().unwrap() = Some(Box::new(f));
    }
    fn poke(&self) {
        if let Some(f) = self.repaint.lock().unwrap().as_ref() {
            f();
        }
    }
    pub fn set_message(&self, m: impl Into<String>) {
        *self.message.lock().unwrap() = m.into();
        self.poke();
    }
    pub fn nudge_wpm(&self, delta: i32) {
        let cur = self.wpm.load(Relaxed) as i32;
        let next = (cur + delta).clamp(MIN_WPM as i32, MAX_WPM as i32) as u32;
        self.wpm.store(next, Relaxed);
        self.poke();
    }

    /// Start if idle, otherwise flip pause.
    pub fn toggle(self: &Arc<Self>) {
        if self.running.load(Relaxed) {
            let p = !self.paused.load(Relaxed);
            self.paused.store(p, Relaxed);
            self.poke();
        } else {
            self.start();
        }
    }

    pub fn start(self: &Arc<Self>) {
        if self.running.swap(true, Relaxed) {
            return;
        }
        let me = Arc::clone(self);
        thread::spawn(move || {
            let end = run(&me);
            me.running.store(false, Relaxed);
            me.paused.store(false, Relaxed);
            me.set_status(end);
        });
    }

    /// What Lock should grab right now: the window in front, or if that's
    /// the HUD itself, the window that was in front just before. `Ok(None)`
    /// means there's nothing to lock onto yet.
    pub fn lock_candidate(&self) -> Result<Option<LockTarget>, String> {
        let own = self.own_window.load(Relaxed);
        let found = target::capture_foreground(own).or_else(|| {
            let last = self.last_foreign.lock().unwrap().clone()?;
            target::capture_window(last.window)
        });
        match found {
            Some(t) => self.prepare_lock(t).map(Some),
            None => Ok(None),
        }
    }

    /// Browsers need their tab from the extension; other windows lock as is.
    pub fn prepare_lock(&self, mut t: LockTarget) -> Result<LockTarget, String> {
        if !target::is_chromium_browser(t.window) {
            return Ok(t);
        }
        let bridge = self.bridge.get().filter(|b| b.connected()).ok_or_else(|| {
            "Browsers only take background typing through the Scribe extension. Load it once (see the README), then lock again.".to_string()
        })?;
        let (tab, title) = bridge.active_tab(&t.title)?;
        t.tab = Some(tab);
        t.title = format!("{title} (browser tab)");
        Ok(t)
    }

    /// Keep `last_foreign` up to date in the background.
    pub fn watch_foreground(self: &Arc<Self>) {
        let me = Arc::clone(self);
        thread::spawn(move || loop {
            let own = me.own_window.load(Relaxed);
            if let Some(t) = target::capture_foreground(own) {
                *me.last_foreign.lock().unwrap() = Some(t);
            }
            thread::sleep(Duration::from_millis(150));
        });
    }

    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
        self.paused.store(false, Relaxed);
        self.poke();
    }
}

/// Where keystrokes go.
enum Output {
    /// Real keyboard events to whatever window has focus.
    Foreground(Enigo),
    /// Characters posted straight to one window, focused or not.
    Locked(LockTarget),
    /// A browser tab, typed into by the extension.
    Tab(Arc<Bridge>, i64),
}

/// Lets go of a browser tab when typing ends, however it ends.
struct ReleaseTab(Option<(Arc<Bridge>, i64)>);
impl Drop for ReleaseTab {
    fn drop(&mut self) {
        if let Some((b, tab)) = self.0.take() {
            b.release(tab);
        }
    }
}

impl Output {
    fn send(&mut self, c: char) -> Result<(), String> {
        match self {
            Output::Foreground(enigo) => {
                let r = match c {
                    '\n' => enigo.key(Key::Return, Direction::Click),
                    '\t' => enigo.key(Key::Tab, Direction::Click),
                    '\r' => Ok(()),
                    _ => {
                        let mut buf = [0u8; 4];
                        enigo.text(c.encode_utf8(&mut buf))
                    }
                };
                r.map_err(|e| e.to_string())
            }
            Output::Locked(t) => target::post_char(t, c),
            Output::Tab(_, _) if c == '\r' => Ok(()),
            Output::Tab(b, tab) => b.type_text(*tab, c.encode_utf8(&mut [0u8; 4])),
        }
    }
}

/// Tiny xorshift so the timing noise needs no extra dependency.
pub struct Rng(u64);
impl Rng {
    pub fn new() -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        Rng(seed | 1)
    }
    pub fn next_f64(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }
}

pub fn base_delay_ms(wpm: f64) -> f64 {
    60_000.0 / (wpm.clamp(1.0, MAX_WPM as f64) * 5.0)
}

/// How long to wait after typing `c`.
pub fn char_delay(c: char, wpm: u32, jitter: u32, punct_pause: u32, rng: &mut Rng) -> Duration {
    let j = (jitter.min(100) as f64) / 100.0;
    let spread = (rng.next_f64() * 2.0 - 1.0) * j;
    let mut ms = base_delay_ms(wpm as f64) * (1.0 + spread);
    match c {
        ' ' => ms *= 1.15,
        '.' | '!' | '?' | '\n' => ms += punct_pause as f64,
        ',' | ';' | ':' => ms += punct_pause as f64 * 0.4,
        _ => {}
    }
    Duration::from_micros((ms.max(1.0) * 1000.0) as u64)
}

/// Sleep in small slices so stop takes effect quickly. Returns false if stopped.
fn nap(shared: &Shared, total: Duration) -> bool {
    let end = Instant::now() + total;
    loop {
        if shared.stop.load(Relaxed) {
            return false;
        }
        let now = Instant::now();
        if now >= end {
            return true;
        }
        thread::sleep((end - now).min(Duration::from_millis(20)));
    }
}

fn run(shared: &Shared) -> Status {
    shared.stop.store(false, Relaxed);
    shared.paused.store(false, Relaxed);
    shared.done.store(0, Relaxed);
    shared.set_message("");

    let chars: Vec<char> = shared.text.lock().unwrap().chars().collect();
    shared.total.store(chars.len(), Relaxed);
    if chars.is_empty() {
        shared.set_message("Nothing to type. Paste some text first.");
        return Status::Idle;
    }

    let lock = shared.lock.lock().unwrap().clone();
    let mut _release = ReleaseTab(None);
    let mut out = match lock {
        Some(LockTarget { tab: Some(tab), .. }) => match shared.bridge.get() {
            Some(b) if b.connected() => {
                _release = ReleaseTab(Some((Arc::clone(b), tab)));
                Output::Tab(Arc::clone(b), tab)
            }
            _ => {
                shared.set_message("The Scribe extension isn't connected, so the browser tab can't be reached.");
                return Status::Failed;
            }
        },
        Some(t) => Output::Locked(t),
        None => match Enigo::new(&Settings::default()) {
            Ok(e) => Output::Foreground(e),
            Err(e) => {
                shared.set_message(format!("Keyboard unavailable: {e}"));
                return Status::Failed;
            }
        },
    };
    let foreground = matches!(out, Output::Foreground(_));

    let cd = shared.countdown.load(Relaxed);
    shared.set_status(Status::Countdown);
    for s in (1..=cd).rev() {
        shared.countdown_left.store(s, Relaxed);
        shared.poke();
        if !nap(shared, Duration::from_secs(1)) {
            return Status::Stopped;
        }
    }
    shared.countdown_left.store(0, Relaxed);

    let mut rng = Rng::new();
    let own = shared.own_window.load(Relaxed);
    shared.set_status(Status::Typing);

    for (i, &c) in chars.iter().enumerate() {
        // Pause, plus the foreground-mode safety waits.
        loop {
            if shared.stop.load(Relaxed) {
                return Status::Stopped;
            }
            let paused = shared.paused.load(Relaxed);
            let blocked = foreground && (target::modifiers_held() || target::is_foreground(own));
            let want = if paused {
                Status::Paused
            } else if blocked {
                Status::Waiting
            } else {
                Status::Typing
            };
            if shared.status() != want {
                shared.set_status(want);
            }
            if want == Status::Typing {
                break;
            }
            thread::sleep(Duration::from_millis(30));
        }

        if let Output::Locked(t) = &mut out {
            if !target::refresh(t) {
                shared.set_message("The locked window was closed.");
                return Status::Failed;
            }
        }
        if let Err(e) = out.send(c) {
            shared.set_message(format!("Couldn't type {c:?}: {e}"));
            if matches!(out, Output::Tab(..)) {
                return Status::Failed;
            }
        }
        shared.done.store(i + 1, Relaxed);
        shared.poke();

        let d = char_delay(
            c,
            shared.wpm.load(Relaxed),
            shared.jitter.load(Relaxed),
            shared.punct_pause.load(Relaxed),
            &mut rng,
        );
        if !nap(shared, d) {
            return Status::Stopped;
        }
    }
    Status::Done
}

/// Blocking run for the command line.
pub fn run_blocking(shared: &Arc<Shared>) -> Status {
    shared.running.store(true, Relaxed);
    let s = run(shared);
    shared.running.store(false, Relaxed);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sixty_wpm_is_200ms_per_char() {
        assert!((base_delay_ms(60.0) - 200.0).abs() < 1e-9);
    }

    #[test]
    fn zero_jitter_is_exact() {
        let mut rng = Rng::new();
        assert_eq!(char_delay('a', 60, 0, 0, &mut rng), Duration::from_millis(200));
    }

    #[test]
    fn sentence_end_pauses_longer() {
        let mut rng = Rng::new();
        let a = char_delay('a', 60, 0, 300, &mut rng);
        let dot = char_delay('.', 60, 0, 300, &mut rng);
        assert_eq!(dot - a, Duration::from_millis(300));
    }

    #[test]
    fn jitter_stays_in_bounds() {
        let mut rng = Rng::new();
        for _ in 0..5_000 {
            let d = char_delay('a', 60, 50, 0, &mut rng).as_secs_f64() * 1000.0;
            assert!((100.0..=300.0).contains(&d), "{d}");
        }
    }

    #[test]
    fn wpm_nudge_clamps() {
        let s = Shared::default();
        s.nudge_wpm(-1000);
        assert_eq!(s.wpm.load(Relaxed), MIN_WPM);
        s.nudge_wpm(10_000);
        assert_eq!(s.wpm.load(Relaxed), MAX_WPM);
    }

    #[test]
    fn empty_text_does_not_type() {
        let s = Arc::new(Shared::default());
        assert_eq!(run_blocking(&s), Status::Idle);
    }
}
