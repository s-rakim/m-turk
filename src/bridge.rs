//! Link to the Scribe helper extension in Chrome or Edge.
//!
//! Chrome ignores keystrokes posted to a window it doesn't consider active, so
//! for browser tabs Scribe hands each character to its extension instead. The
//! extension connects to this small WebSocket server on 127.0.0.1 and types
//! into the locked tab through the browser's own input pipeline, which works
//! while the browser sits behind other windows.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::{Message, WebSocket};

/// Each running Scribe takes the first free port from here; the extension
/// talks to all of them.
pub const PORT: u16 = 47321;
pub const PORTS: u16 = 8;
/// Fixed by the public key in extension/manifest.json.
pub const EXTENSION_ID: &str = "lbknpnbndmjohgacphimkchbkcoijhdb";

#[derive(Default)]
pub struct Bridge {
    /// The live connection: its number and the queue feeding it.
    outbox: Mutex<Option<(u64, Sender<String>)>>,
    conns: AtomicU64,
    pending: Mutex<HashMap<u64, Sender<Value>>>,
    next_id: AtomicU64,
    connected: AtomicBool,
    pub listening: AtomicBool,
    /// The port this Scribe ended up on.
    port: AtomicU16,
}

impl Bridge {
    pub fn start() -> Arc<Bridge> {
        Self::start_in(PORT, PORTS)
    }

    fn start_in(first: u16, count: u16) -> Arc<Bridge> {
        let bridge = Arc::new(Bridge::default());
        let b = Arc::clone(&bridge);
        thread::spawn(move || {
            let Some((port, listener)) =
                (first..first + count).find_map(|p| TcpListener::bind(("127.0.0.1", p)).ok().map(|l| (p, l)))
            else {
                return; // every port is taken by other Scribes
            };
            b.port.store(port, Relaxed);
            b.listening.store(true, Relaxed);
            // Tell the Scribes already running that we're here, so they get
            // the extension to look for us straight away.
            thread::spawn(move || {
                for other in (first..first + count).filter(|p| *p != port) {
                    poke(other);
                }
            });
            for stream in listener.incoming().flatten() {
                let b = Arc::clone(&b);
                thread::spawn(move || b.serve(stream));
            }
        });
        bridge
    }

    pub fn connected(&self) -> bool {
        self.connected.load(Relaxed)
    }

    fn serve(self: Arc<Self>, stream: TcpStream) {
        let mut poked = false;
        let origin_ok = |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
            let origin = req.headers().get("origin").and_then(|o| o.to_str().ok()).unwrap_or("");
            // Another Scribe saying hello. Programs send no Origin; web pages
            // always do, so a page can't pass for one.
            if req.uri().path() == "/poke" && req.headers().get("origin").is_none() {
                poked = true;
                return Ok(resp);
            }
            // Chrome, Brave and Vivaldi say chrome-extension://, Edge may say extension://.
            let ours = origin == format!("chrome-extension://{EXTENSION_ID}")
                || origin == format!("extension://{EXTENSION_ID}");
            if ours {
                Ok(resp)
            } else {
                let mut r = ErrorResponse::new(Some("not the Scribe extension".into()));
                *r.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
                Err(r)
            }
        };
        let _ = stream.set_nodelay(true);
        let Ok(mut ws) = tungstenite::accept_hdr(stream, origin_ok) else {
            return;
        };
        if poked {
            if let Some((_, out)) = self.outbox.lock().unwrap().as_ref() {
                let _ = out.send(json!({"type": "scan"}).to_string());
            }
            let _ = ws.close(None);
            let _ = ws.flush();
            return;
        }
        let _ = ws.get_mut().set_read_timeout(Some(Duration::from_millis(15)));

        let (tx, rx) = mpsc::channel::<String>();
        let me = self.conns.fetch_add(1, Relaxed) + 1;
        *self.outbox.lock().unwrap() = Some((me, tx));
        self.connected.store(true, Relaxed);
        self.pump(&mut ws, rx);
        {
            // A second browser may have connected since; only clear our own slot.
            let mut slot = self.outbox.lock().unwrap();
            if slot.as_ref().map(|(n, _)| *n) == Some(me) {
                *slot = None;
                self.connected.store(false, Relaxed);
            }
        }
        // Anyone still waiting gets an error instead of hanging.
        for (_, waiter) in self.pending.lock().unwrap().drain() {
            let _ = waiter.send(json!({"ok": false, "error": "extension disconnected"}));
        }
    }

    fn pump(&self, ws: &mut WebSocket<TcpStream>, rx: Receiver<String>) {
        loop {
            while let Ok(out) = rx.try_recv() {
                if ws.send(Message::text(out)).is_err() {
                    return;
                }
            }
            match ws.read() {
                Ok(Message::Text(t)) => {
                    if let Ok(v) = serde_json::from_str::<Value>(t.as_str()) {
                        if let Some(id) = v.get("id").and_then(Value::as_u64) {
                            if let Some(waiter) = self.pending.lock().unwrap().remove(&id) {
                                let _ = waiter.send(v);
                            }
                        }
                    }
                }
                Ok(Message::Close(_)) => return,
                Ok(_) => {}
                Err(tungstenite::Error::Io(e))
                    if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(_) => return,
            }
        }
    }

    #[cfg(test)]
    fn port(&self) -> u16 {
        self.port.load(Relaxed)
    }

    /// Send a request and wait for the extension's answer.
    pub fn request(&self, mut msg: Value, timeout: Duration) -> Result<Value, String> {
        let outbox = self
            .outbox
            .lock()
            .unwrap()
            .as_ref()
            .map(|(_, tx)| tx.clone())
            .ok_or_else(|| "The Scribe extension isn't connected.".to_string())?;
        let id = self.next_id.fetch_add(1, Relaxed) + 1;
        msg["id"] = json!(id);
        let (tx, rx) = mpsc::channel();
        self.pending.lock().unwrap().insert(id, tx);
        if outbox.send(msg.to_string()).is_err() {
            self.pending.lock().unwrap().remove(&id);
            return Err("The Scribe extension isn't connected.".into());
        }
        let reply = rx.recv_timeout(timeout).map_err(|_| {
            self.pending.lock().unwrap().remove(&id);
            "The browser didn't answer in time.".to_string()
        })?;
        if reply.get("ok").and_then(Value::as_bool) == Some(true) {
            Ok(reply)
        } else {
            Err(reply
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("the browser refused")
                .to_string())
        }
    }

    /// The tab showing in the browser window whose title is `window_title`,
    /// or failing that, in the browser window you used last.
    pub fn active_tab(&self, window_title: &str) -> Result<(i64, String), String> {
        let r = self.request(
            json!({"type": "active-tab", "hint": window_title}),
            Duration::from_millis(1500),
        )?;
        let tab = r.get("tabId").and_then(Value::as_i64).ok_or("no tab id")?;
        let title = r.get("title").and_then(Value::as_str).unwrap_or("").to_string();
        Ok((tab, title))
    }

    pub fn type_text(&self, tab: i64, text: &str) -> Result<(), String> {
        self.request(json!({"type": "type", "tabId": tab, "text": text}), Duration::from_secs(4))
            .map(|_| ())
    }

    /// Let go of the tab (removes the browser's "being debugged" bar).
    pub fn release(&self, tab: i64) {
        let _ = self.request(json!({"type": "release", "tabId": tab}), Duration::from_millis(800));
    }
}

/// Knock on another Scribe's port.
fn poke(port: u16) {
    use tungstenite::client::IntoClientRequest;
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(200)) else {
        return;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let Ok(req) = format!("ws://127.0.0.1:{port}/poke").into_client_request() else {
        return;
    };
    if let Ok((mut ws, _)) = tungstenite::client(req, stream) {
        let _ = ws.close(None);
        let _ = ws.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tungstenite::client::IntoClientRequest;

    fn dial(port: u16, origin: &str) -> tungstenite::Result<WebSocket<TcpStream>> {
        let mut req = format!("ws://127.0.0.1:{port}").into_client_request().unwrap();
        req.headers_mut().insert("Origin", origin.parse().unwrap());
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        tungstenite::client(req, stream).map(|(ws, _)| ws).map_err(|e| match e {
            tungstenite::HandshakeError::Failure(e) => e,
            _ => tungstenite::Error::ConnectionClosed,
        })
    }

    fn wait(what: impl Fn() -> bool) {
        for _ in 0..200 {
            if what() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out");
    }

    #[test]
    fn several_scribes_share_the_range() {
        let a = Bridge::start_in(47380, 3);
        wait(|| a.listening.load(Relaxed));
        let mut ext = dial(a.port(), &format!("chrome-extension://{EXTENSION_ID}")).unwrap();
        wait(|| a.connected());

        // A second Scribe takes the next port and tells the first, which asks
        // the extension to look around.
        let b = Bridge::start_in(47380, 3);
        wait(|| b.listening.load(Relaxed));
        assert_ne!(a.port(), b.port());
        let msg = ext.read().unwrap();
        let v: Value = serde_json::from_str(msg.to_text().unwrap()).unwrap();
        assert_eq!(v["type"], "scan");
    }

    #[test]
    fn talks_only_to_the_extension() {
        let port = 47399;
        let b = Bridge::start_in(port, 1);
        wait(|| b.listening.load(Relaxed));

        assert!(dial(port, "https://example.com").is_err(), "a web page must be turned away");
        assert!(!b.connected());
        assert!(b.active_tab("").is_err());

        let mut ext = dial(port, &format!("chrome-extension://{EXTENSION_ID}")).unwrap();
        wait(|| b.connected());
        let fake = thread::spawn(move || {
            for _ in 0..2 {
                let msg = ext.read().unwrap();
                let req: Value = serde_json::from_str(msg.to_text().unwrap()).unwrap();
                let reply = match req["type"].as_str().unwrap() {
                    "active-tab" => json!({"id": req["id"], "ok": true, "tabId": 7, "title": "Essay"}),
                    _ => json!({"id": req["id"], "ok": false, "error": "tab closed"}),
                };
                ext.send(Message::text(reply.to_string())).unwrap();
            }
        });
        assert_eq!(b.active_tab("Essay - Google Chrome").unwrap(), (7, "Essay".to_string()));
        assert_eq!(b.type_text(7, "a").unwrap_err(), "tab closed");
        fake.join().unwrap();
    }
}
