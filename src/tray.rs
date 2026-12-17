//! The quill in the notification area. Click it to show or hide the HUD,
//! which is how you get Scribe back after it tucks itself away.

#[cfg(windows)]
mod imp {
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

    pub struct Tray {
        icon: TrayIcon,
        tip: String,
    }

    impl Tray {
        pub fn new(tip: &str, on_click: impl Fn() + Send + Sync + 'static) -> Option<Tray> {
            let png = image::load_from_memory(include_bytes!("../assets/scribe-64.png")).ok()?.to_rgba8();
            let (w, h) = png.dimensions();
            let mut px = png.into_raw();
            // The quill in blue, so it shows on light and dark taskbars alike.
            for p in px.chunks_exact_mut(4) {
                p[0] = 0x00;
                p[1] = 0x82;
                p[2] = 0xC9;
            }
            let icon = Icon::from_rgba(px, w, h).ok()?;
            TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                    on_click();
                }
            }));
            let icon = TrayIconBuilder::new().with_icon(icon).with_tooltip(tip).build().ok()?;
            Some(Tray { icon, tip: tip.to_string() })
        }

        pub fn set_tip(&mut self, tip: &str) {
            // Windows cuts tooltips at 127 characters.
            let tip: String = tip.chars().take(120).collect();
            if tip != self.tip {
                let _ = self.icon.set_tooltip(Some(&tip));
                self.tip = tip;
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub struct Tray;
    impl Tray {
        pub fn new(_tip: &str, _on_click: impl Fn() + Send + Sync + 'static) -> Option<Tray> {
            None
        }
        pub fn set_tip(&mut self, _tip: &str) {}
    }
}

pub use imp::Tray;
