// Release builds on Windows open no console window behind the HUD.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod backdrop;
mod bridge;
mod engine;
mod hotkeys;
mod hud;
mod instance;
mod target;
mod theme;
mod tray;

use clap::Parser;
use engine::{Shared, Status};
use std::io::{Read, Write};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;

/// Types text one key at a time. Run with no options for the overlay HUD.
#[derive(Parser, Debug)]
#[command(name = "scribe", version)]
struct Args {
    /// Type whatever text is on the clipboard
    #[arg(long, conflicts_with_all = ["file", "stdin"])]
    clipboard: bool,

    /// Type the contents of this file
    #[arg(short, long, conflicts_with = "stdin")]
    file: Option<String>,

    /// Type text piped in on stdin
    #[arg(long)]
    stdin: bool,

    /// Lock onto the window whose title contains this text and type into it
    /// in the background (Windows only)
    #[arg(long, value_name = "TITLE")]
    window: Option<String>,

    /// Words per minute (5 characters = 1 word)
    #[arg(short, long, default_value_t = 60)]
    wpm: u32,

    /// How uneven the gaps between keys are, 0-100
    #[arg(short, long, default_value_t = 35)]
    jitter: u32,

    /// Seconds to wait first, so you can click into the target
    #[arg(short, long, default_value_t = 3)]
    countdown: u32,

    /// Keep the HUD's settings in this folder instead of the usual one
    #[arg(long, value_name = "DIR", hide = true)]
    profile: Option<std::path::PathBuf>,

    /// Save a picture of the HUD's first few seconds to this PNG (for testing)
    #[arg(long, value_name = "PNG", hide = true)]
    snapshot: Option<std::path::PathBuf>,

    /// Extra milliseconds after . ! ? and newlines
    #[arg(long, default_value_t = 250)]
    punct_pause: u32,
}

fn main() {
    if std::env::args_os().len() > 1 {
        target::attach_parent_console();
    }
    let args = Args::parse();

    if args.clipboard || args.file.is_some() || args.stdin {
        std::process::exit(run_cli(&args));
    }

    let number = instance::claim();
    let (settings, fresh) = match &args.profile {
        Some(dir) => (Some(dir.join("app.ron")), false),
        None => instance::settings_path(number),
    };
    if let Err(e) = hud::run(settings, number, fresh, args.snapshot.clone()) {
        eprintln!("scribe: couldn't open the HUD: {e}");
        std::process::exit(1);
    }
}

fn run_cli(args: &Args) -> i32 {
    let text = if args.clipboard {
        match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("scribe: couldn't read the clipboard: {e}");
                return 1;
            }
        }
    } else if let Some(path) = &args.file {
        match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("scribe: couldn't read {path}: {e}");
                return 1;
            }
        }
    } else {
        let mut s = String::new();
        if let Err(e) = std::io::stdin().read_to_string(&mut s) {
            eprintln!("scribe: couldn't read stdin: {e}");
            return 1;
        }
        s
    };

    let shared = Arc::new(Shared::default());
    shared.wpm.store(args.wpm.clamp(engine::MIN_WPM, engine::MAX_WPM), Relaxed);
    shared.jitter.store(args.jitter.min(100), Relaxed);
    shared.countdown.store(args.countdown, Relaxed);
    shared.punct_pause.store(args.punct_pause, Relaxed);
    *shared.text.lock().unwrap() = text;

    if let Some(title) = &args.window {
        match target::find_window(title) {
            Some(mut t) => {
                if target::is_chromium_browser(t.window) {
                    // Browser tabs go through the helper extension.
                    let bridge = shared.bridge.get_or_init(bridge::Bridge::start).clone();
                    eprintln!("waiting for the Scribe extension in your browser...");
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(40);
                    while !bridge.connected() && std::time::Instant::now() < deadline {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                    match shared.prepare_lock(t) {
                        Ok(tab) => t = tab,
                        Err(e) => {
                            eprintln!("scribe: {e}");
                            return 1;
                        }
                    }
                }
                eprintln!("locked to \"{}\"", t.title);
                *shared.lock.lock().unwrap() = Some(t);
            }
            None => {
                eprintln!("scribe: no open window has \"{title}\" in its title");
                return 1;
            }
        }
    }

    {
        let s = Arc::clone(&shared);
        shared.set_repaint(move || {
            let mut err = std::io::stderr().lock();
            match s.status() {
                Status::Countdown => {
                    let _ = write!(err, "\rstarting in {}… ", s.countdown_left.load(Relaxed));
                }
                Status::Typing => {
                    let _ = write!(err, "\r{}/{}        ", s.done.load(Relaxed), s.total.load(Relaxed));
                }
                _ => {}
            }
        });
    }

    let status = engine::run_blocking(&shared);
    eprintln!();
    let msg = shared.message.lock().unwrap().clone();
    if !msg.is_empty() {
        eprintln!("scribe: {msg}");
    }
    match status {
        Status::Done => 0,
        _ => 1,
    }
}
