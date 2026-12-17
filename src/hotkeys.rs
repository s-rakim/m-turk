//! System-wide hotkeys, rebindable from the settings panel.

use crate::engine::Shared;
use eframe::egui;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::collections::{BTreeMap, HashMap};
use std::str::FromStr;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Action {
    StartPause,
    Stop,
    Faster,
    Slower,
    Lock,
    Hide,
}

impl Action {
    pub const ALL: [Action; 6] = [
        Action::StartPause,
        Action::Stop,
        Action::Faster,
        Action::Slower,
        Action::Lock,
        Action::Hide,
    ];

    /// Name used in the saved settings.
    pub fn id(self) -> &'static str {
        match self {
            Action::StartPause => "start_pause",
            Action::Stop => "stop",
            Action::Faster => "faster",
            Action::Slower => "slower",
            Action::Lock => "lock",
            Action::Hide => "hide",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::StartPause => "Start / pause / resume",
            Action::Stop => "Stop",
            Action::Faster => "Faster (+5 wpm)",
            Action::Slower => "Slower (−5 wpm)",
            Action::Lock => "Lock / unlock window",
            Action::Hide => "Hide / show HUD",
        }
    }

    pub fn default_keys(self) -> &'static str {
        match self {
            Action::StartPause => "F8",
            Action::Stop => "F9",
            Action::Faster => "control+shift+ArrowUp",
            Action::Slower => "control+shift+ArrowDown",
            Action::Lock => "control+shift+KeyL",
            Action::Hide => "control+shift+KeyH",
        }
    }
}

/// Saved bindings: action id -> key string. Missing entries use defaults.
pub type Bindings = BTreeMap<String, String>;

pub fn binding(b: &Bindings, a: Action) -> String {
    b.get(a.id()).cloned().unwrap_or_else(|| a.default_keys().to_string())
}

/// "control+shift+ArrowUp" -> "Ctrl+Shift+↑"
pub fn pretty(keys: &str) -> String {
    keys.split('+')
        .map(|t| {
            let t = t.trim();
            match t.to_ascii_lowercase().as_str() {
                "control" | "ctrl" => "Ctrl".to_string(),
                "shift" => "Shift".into(),
                "alt" | "option" => "Alt".into(),
                "meta" | "super" | "cmd" | "command" => "Win".into(),
                "arrowup" | "up" => "↑".into(),
                "arrowdown" | "down" => "↓".into(),
                "arrowleft" | "left" => "←".into(),
                "arrowright" | "right" => "→".into(),
                _ => {
                    if let Some(rest) = t.strip_prefix("Key") {
                        rest.to_string()
                    } else if let Some(rest) = t.strip_prefix("Digit") {
                        rest.to_string()
                    } else {
                        t.to_string()
                    }
                }
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// Turn a key press seen by the HUD into a binding string, or explain why not.
pub fn from_press(key: egui::Key, m: egui::Modifiers) -> Result<String, String> {
    let name = match key {
        egui::Key::Num0 => "Digit0".to_string(),
        egui::Key::Num1 => "Digit1".into(),
        egui::Key::Num2 => "Digit2".into(),
        egui::Key::Num3 => "Digit3".into(),
        egui::Key::Num4 => "Digit4".into(),
        egui::Key::Num5 => "Digit5".into(),
        egui::Key::Num6 => "Digit6".into(),
        egui::Key::Num7 => "Digit7".into(),
        egui::Key::Num8 => "Digit8".into(),
        egui::Key::Num9 => "Digit9".into(),
        egui::Key::Equals | egui::Key::Plus => "Equal".into(),
        egui::Key::OpenBracket => "BracketLeft".into(),
        egui::Key::CloseBracket => "BracketRight".into(),
        egui::Key::Backtick => "Backquote".into(),
        k => {
            let dbg = format!("{k:?}");
            if dbg.len() == 1 && dbg.chars().all(|c| c.is_ascii_alphabetic()) {
                format!("Key{dbg}")
            } else {
                dbg
            }
        }
    };
    let is_fkey = name.len() >= 2
        && name.starts_with('F')
        && name[1..].chars().all(|c| c.is_ascii_digit());
    let has_mods = m.ctrl || m.alt || m.command && !cfg!(target_os = "macos");
    if !is_fkey && !has_mods {
        return Err("Add Ctrl or Alt, otherwise that key would stop working everywhere else.".into());
    }
    let mut s = String::new();
    if m.shift {
        s.push_str("shift+");
    }
    if m.ctrl || (m.command && !cfg!(target_os = "macos")) {
        s.push_str("control+");
    }
    if m.alt {
        s.push_str("alt+");
    }
    s.push_str(&name);
    HotKey::from_str(&s).map_err(|_| format!("Scribe can't use {} as a hotkey.", pretty(&s)))?;
    Ok(s)
}

pub struct Hotkeys {
    manager: Option<GlobalHotKeyManager>,
    registered: Vec<HotKey>,
    map: Arc<Mutex<HashMap<u32, Action>>>,
}

pub enum Event {
    ToggleHidden,
}

impl Hotkeys {
    /// `events` receives what the HUD itself has to do (hiding the window).
    pub fn new(shared: &Arc<Shared>, events: &Arc<Mutex<Vec<Event>>>, ctx: &egui::Context) -> Self {
        let map: Arc<Mutex<HashMap<u32, Action>>> = Arc::default();
        let manager = match GlobalHotKeyManager::new() {
            Ok(m) => Some(m),
            Err(e) => {
                shared.set_message(format!("Hotkeys unavailable: {e}"));
                None
            }
        };
        let (shared, events, ctx, lookup) =
            (Arc::clone(shared), Arc::clone(events), ctx.clone(), Arc::clone(&map));
        GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
            if ev.state != HotKeyState::Pressed {
                return;
            }
            let Some(action) = lookup.lock().unwrap().get(&ev.id).copied() else {
                return;
            };
            match action {
                Action::StartPause => {
                    if shared.running.load(Relaxed) {
                        shared.toggle();
                    } else {
                        // The HUD owns the text; it picks this up and starts.
                        shared.start_requested.store(true, Relaxed);
                    }
                }
                Action::Stop => shared.stop(),
                Action::Faster => shared.nudge_wpm(5),
                Action::Slower => shared.nudge_wpm(-5),
                Action::Lock => {
                    if !shared.running.load(Relaxed) {
                        let was_locked = shared.lock.lock().unwrap().take().is_some();
                        if !was_locked {
                            match shared.lock_candidate() {
                                Ok(t) => *shared.lock.lock().unwrap() = t,
                                Err(e) => shared.set_message(e),
                            }
                        }
                    }
                }
                Action::Hide => events.lock().unwrap().push(Event::ToggleHidden),
            }
            ctx.request_repaint();
        }));
        Hotkeys { manager, registered: Vec::new(), map }
    }

    /// Drop every registration, e.g. while the user records a new combo.
    pub fn suspend(&mut self) {
        if let Some(m) = &self.manager {
            for hk in self.registered.drain(..) {
                let _ = m.unregister(hk);
            }
        }
        self.map.lock().unwrap().clear();
    }

    /// Register the given bindings. Returns problems worth showing the user.
    pub fn apply(&mut self, b: &Bindings) -> Vec<String> {
        self.suspend();
        let Some(m) = &self.manager else {
            return vec!["Hotkeys are unavailable on this system.".into()];
        };
        let mut problems = Vec::new();
        let mut seen: HashMap<u32, Action> = HashMap::new();
        for a in Action::ALL {
            let keys = binding(b, a);
            let hk = match HotKey::from_str(&keys) {
                Ok(h) => h,
                Err(_) => {
                    problems.push(format!("{}: can't read \"{keys}\"", a.label()));
                    continue;
                }
            };
            if let Some(other) = seen.get(&hk.id()) {
                problems.push(format!("{} is set for both {} and {}", pretty(&keys), other.label(), a.label()));
                continue;
            }
            if m.register(hk).is_err() {
                problems.push(format!("{} is already used by another app", pretty(&keys)));
                continue;
            }
            seen.insert(hk.id(), a);
            self.registered.push(hk);
        }
        *self.map.lock().unwrap() = seen;
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_parse() {
        for a in Action::ALL {
            assert!(HotKey::from_str(a.default_keys()).is_ok(), "{a:?}");
        }
    }

    #[test]
    fn pretty_names() {
        assert_eq!(pretty("control+shift+ArrowUp"), "Ctrl+Shift+↑");
        assert_eq!(pretty("control+shift+KeyL"), "Ctrl+Shift+L");
        assert_eq!(pretty("F8"), "F8");
    }

    #[test]
    fn press_to_binding() {
        let cs = egui::Modifiers { ctrl: true, shift: true, ..Default::default() };
        assert_eq!(from_press(egui::Key::K, cs).unwrap(), "shift+control+KeyK");
        assert_eq!(from_press(egui::Key::F7, egui::Modifiers::NONE).unwrap(), "F7");
        assert!(from_press(egui::Key::A, egui::Modifiers::NONE).is_err());
        assert_eq!(from_press(egui::Key::Num5, cs).unwrap(), "shift+control+Digit5");
    }
}
