//! The relay path in the browser: co-op datagrams through the Live server
//! over the page's WebSocket (`live_net::page`), with the same messages as
//! the native relay (relay.rs): the upgrade carries a `sessions.relay`
//! bearer, every binary message is one datagram and text messages are the
//! server's notes. The page delivers messages between steps, so `recv`
//! takes what has arrived and never blocks; there is no socket thread.
//! Without the page's transport, [`RelayLink::connect`] reports
//! [`live_net::NOT_CONNECTED`] (docs/runtime/web-runtime/wasm32-port.md, "Host services").

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use live_net::page::{self, Message, WebSocket};

use crate::link::Link;

pub struct RelayLink {
    socket: Box<dyn WebSocket>,
    closed: AtomicBool,
    notes: Mutex<Vec<String>>,
}

impl RelayLink {
    /// Connects to `url` (`wss://host/v1/sessions/<id>/relay`) and
    /// authenticates the upgrade with `token`.
    pub fn connect(url: &str, token: &str) -> Result<RelayLink, String> {
        let headers = [("authorization".to_owned(), format!("Bearer {token}"))];
        let socket = page::websocket(url, &headers).map_err(|e| format!("relay {url}: {e}"))?;
        Ok(RelayLink {
            socket,
            closed: AtomicBool::new(false),
            notes: Mutex::new(Vec::new()),
        })
    }

    /// The server closed the socket (a refused token, the session ended, a
    /// broken rule) or the connection dropped.
    pub fn closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }

    /// The text messages the server has sent (`{"kind":"peer",...}`, and the
    /// close reason), oldest first.
    pub fn take_notes(&self) -> Vec<String> {
        std::mem::take(&mut *self.notes.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn note(&self, note: String) {
        self.notes.lock().unwrap_or_else(|e| e.into_inner()).push(note);
    }

    fn close_with(&mut self, note: String) {
        self.note(note);
        self.closed.store(true, Ordering::Relaxed);
        self.socket.close();
    }
}

impl Link for RelayLink {
    fn send(&mut self, datagram: &[u8]) {
        if self.closed() {
            return;
        }
        if let Err(e) = self.socket.send(Message::Binary(datagram.to_vec())) {
            self.close_with(format!("closed: {e}"));
        }
    }

    fn recv(&mut self) -> Option<Vec<u8>> {
        while !self.closed() {
            match self.socket.try_recv() {
                Ok(Some(Message::Binary(d))) => return Some(d),
                Ok(Some(Message::Text(t))) => self.note(t),
                Ok(Some(Message::Close(frame))) => self.close_with(match frame {
                    Some((code, reason)) => format!("closed: {code} {reason}"),
                    None => "closed".into(),
                }),
                Ok(None) => return None,
                Err(e) => self.close_with(format!("closed: {e}")),
            }
        }
        None
    }
}
