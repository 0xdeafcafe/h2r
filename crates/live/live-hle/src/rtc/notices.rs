//! The notice socket: `/v1/stream?only=rtc`, held while this console hosts
//! a session or has a link (docs/live/live-hle/webrtc-peers.md). Live tells
//! it when a signal lands in one of its inboxes (`StreamMessage::Rtc`), so
//! the inbox is read only then; `caught_up` after each (re)connect asks for
//! one read of every inbox, for what came while the socket was down.
//!
//! The socket is a `live_net::page::WebSocket`: in the browser the page's,
//! natively [`NativeSocket`] (tungstenite on a thread of its own).

use std::time::Duration;

use live_net::page::{Message, WebSocket};
use live_proto::StreamMessage;
use timeline::host_clock::Instant;

use super::Signer;

/// A fresh `read` token goes this often (a token lasts 60 s).
const REAUTH: Duration = Duration::from_secs(40);
/// The first wait before reconnecting, doubled up to [`RETRY_MAX`].
const RETRY_MIN: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(30);

/// What the socket said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Notice {
    /// (Re)connected and let in: read every inbox once.
    Ready,
    /// A signal waits in `session`'s inbox, numbered `seq`.
    Signal { session: String, seq: u64 },
}

/// Opens a WebSocket to a URL without blocking.
pub(crate) type Open = fn(&str) -> Result<Box<dyn WebSocket>, String>;

pub(crate) struct Notices {
    socket: Option<Box<dyn WebSocket>>,
    open: Open,
    authed: Option<Instant>,
    ready: bool,
    retry_at: Option<Instant>,
    backoff: Duration,
}

impl Notices {
    pub(crate) fn new(open: Open) -> Self {
        Self {
            socket: None,
            open,
            authed: None,
            ready: false,
            retry_at: None,
            backoff: RETRY_MIN,
        }
    }

    /// Whether the socket is let in: notices come.
    pub(crate) fn ready(&self) -> bool {
        self.ready
    }

    /// Holds the socket while `signer` is given (closes it otherwise) and
    /// takes what it said.
    pub(crate) fn step(&mut self, signer: Option<&Signer>, now: Instant) -> Vec<Notice> {
        let Some(signer) = signer else {
            self.close();
            self.retry_at = None;
            self.backoff = RETRY_MIN;
            return Vec::new();
        };
        if self.socket.is_none() {
            if self.retry_at.is_some_and(|at| now < at) {
                return Vec::new();
            }
            match (self.open)(&signer.stream_url()) {
                Ok(socket) => {
                    self.socket = Some(socket);
                    self.authed = None;
                }
                Err(e) => {
                    eprintln!("live: rtc: no notice socket: {e}");
                    self.lost(now);
                    return Vec::new();
                }
            }
        }
        let mut out = Vec::new();
        let mut dropped = false;
        if let Some(socket) = self.socket.as_mut() {
            if self.authed.is_none_or(|at| now.saturating_duration_since(at) >= REAUTH) {
                dropped |= socket.send(Message::Text(signer.stream_auth())).is_err();
                self.authed = Some(now);
            }
            while !dropped {
                match socket.try_recv() {
                    Ok(Some(Message::Text(text))) => match serde_json::from_str(&text) {
                        Ok(StreamMessage::CaughtUp { .. }) => {
                            self.ready = true;
                            self.backoff = RETRY_MIN;
                            out.push(Notice::Ready);
                        }
                        Ok(StreamMessage::Rtc { session, seq }) => out.push(Notice::Signal { session, seq }),
                        _ => {}
                    },
                    Ok(Some(Message::Close(why))) => {
                        if let Some((code, reason)) = why {
                            eprintln!("live: rtc: notice socket closed ({code} {reason})");
                        }
                        dropped = true;
                    }
                    Ok(Some(Message::Binary(_))) => {}
                    Ok(None) => break,
                    Err(_) => dropped = true,
                }
            }
        }
        if dropped {
            self.lost(now);
        }
        out
    }

    fn lost(&mut self, now: Instant) {
        self.close();
        self.retry_at = Some(now + self.backoff);
        self.backoff = (self.backoff * 2).min(RETRY_MAX);
    }

    fn close(&mut self) {
        if let Some(mut socket) = self.socket.take() {
            socket.close();
        }
        self.ready = false;
        self.authed = None;
    }
}

impl Drop for Notices {
    fn drop(&mut self) {
        self.close();
    }
}

/// The browser's notice socket: the page's.
#[cfg(target_arch = "wasm32")]
pub(crate) fn open(url: &str) -> Result<Box<dyn WebSocket>, String> {
    live_net::page::websocket(url, &[])
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use native::open;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    //! A WebSocket on a thread of its own: it connects, sends what is
    //! queued, and queues what arrives, so a step never blocks on it.

    use std::{
        net::{TcpStream, ToSocketAddrs},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc::{Receiver, Sender, TryRecvError, channel},
        },
        time::Duration,
    };

    use live_net::page::{Message, WebSocket};
    use tungstenite::{Message as Ws, stream::MaybeTlsStream};

    const CONNECT_WAIT: Duration = Duration::from_secs(10);
    /// How long one read waits before the thread sends what is queued.
    const READ_WINDOW: Duration = Duration::from_millis(50);

    pub(crate) struct NativeSocket {
        out: Sender<Message>,
        inbox: Receiver<Message>,
        stop: Arc<AtomicBool>,
    }

    pub(crate) fn open(url: &str) -> Result<Box<dyn WebSocket>, String> {
        let (out, outbox) = channel();
        let (deliver, inbox) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (url, stopped) = (url.to_owned(), stop.clone());
        std::thread::Builder::new()
            .name("live-rtc-notices".into())
            .spawn(move || {
                let why = match run(&url, &outbox, &deliver, &stopped) {
                    Ok(()) => None,
                    Err(e) => Some((1006, e)),
                };
                let _ = deliver.send(Message::Close(why));
            })
            .map_err(|e| e.to_string())?;
        Ok(Box::new(NativeSocket { out, inbox, stop }))
    }

    fn run(url: &str, outbox: &Receiver<Message>, deliver: &Sender<Message>, stop: &AtomicBool) -> Result<(), String> {
        let uri: tungstenite::http::Uri = url.parse().map_err(|_| "a bad notice URL".to_owned())?;
        let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("wss") { 443 } else { 80 });
        let host = uri.host().ok_or("no host")?.trim_start_matches('[').trim_end_matches(']');
        let addr = (host, port)
            .to_socket_addrs()
            .map_err(|e| e.to_string())?
            .next()
            .ok_or("no address")?;
        let tcp = TcpStream::connect_timeout(&addr, CONNECT_WAIT).map_err(|e| e.to_string())?;
        tcp.set_read_timeout(Some(CONNECT_WAIT)).map_err(|e| e.to_string())?;
        tcp.set_write_timeout(Some(CONNECT_WAIT)).map_err(|e| e.to_string())?;
        let (mut ws, _) = tungstenite::client_tls_with_config(url, tcp, None, None).map_err(|e| e.to_string())?;
        let tcp = match ws.get_ref() {
            MaybeTlsStream::Plain(tcp) => tcp,
            MaybeTlsStream::Rustls(tls) => &tls.sock,
            _ => return Err("an unsupported TLS stream".into()),
        };
        tcp.set_read_timeout(Some(READ_WINDOW)).map_err(|e| e.to_string())?;
        loop {
            if stop.load(Ordering::Acquire) {
                let _ = ws.close(None);
                let _ = ws.flush();
                return Ok(());
            }
            loop {
                match outbox.try_recv() {
                    Ok(Message::Text(t)) => ws.send(Ws::text(t)).map_err(|e| e.to_string())?,
                    Ok(Message::Binary(b)) => ws.send(Ws::binary(b)).map_err(|e| e.to_string())?,
                    Ok(Message::Close(_)) | Err(TryRecvError::Disconnected) => {
                        let _ = ws.close(None);
                        let _ = ws.flush();
                        return Ok(());
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
            match ws.read() {
                Ok(Ws::Text(t)) => {
                    if deliver.send(Message::Text(t.as_str().to_owned())).is_err() {
                        return Ok(());
                    }
                }
                Ok(Ws::Close(frame)) => {
                    return Err(frame.map_or_else(|| "closed".to_owned(), |f| format!("{} {}", u16::from(f.code), f.reason)));
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(e))
                    if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(e) => return Err(e.to_string()),
            }
        }
    }

    impl WebSocket for NativeSocket {
        fn send(&mut self, message: Message) -> Result<(), String> {
            self.out.send(message).map_err(|_| "the notice socket closed".to_owned())
        }

        fn try_recv(&mut self) -> Result<Option<Message>, String> {
            match self.inbox.try_recv() {
                Ok(m) => Ok(Some(m)),
                Err(TryRecvError::Empty) => Ok(None),
                Err(TryRecvError::Disconnected) => Ok(Some(Message::Close(None))),
            }
        }

        fn close(&mut self) {
            self.stop.store(true, Ordering::Release);
        }
    }

    impl Drop for NativeSocket {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::VecDeque,
        sync::{Arc, Mutex},
    };

    /// A stand-in socket: what the test queues arrives; what is sent is kept.
    #[derive(Default)]
    struct Wire {
        arriving: VecDeque<Message>,
        sent: Vec<Message>,
        opened: u32,
    }

    static WIRE: Mutex<Option<Arc<Mutex<Wire>>>> = Mutex::new(None);

    struct Fake(Arc<Mutex<Wire>>);

    impl WebSocket for Fake {
        fn send(&mut self, m: Message) -> Result<(), String> {
            self.0.lock().unwrap().sent.push(m);
            Ok(())
        }
        fn try_recv(&mut self) -> Result<Option<Message>, String> {
            Ok(self.0.lock().unwrap().arriving.pop_front())
        }
        fn close(&mut self) {}
    }

    fn fake(_url: &str) -> Result<Box<dyn WebSocket>, String> {
        let wire = WIRE.lock().unwrap().clone().unwrap();
        wire.lock().unwrap().opened += 1;
        Ok(Box::new(Fake(wire)))
    }

    fn signer() -> Signer {
        Signer::new(
            "https://live.example/v1",
            "live.example",
            live_proto::Xuid(7),
            Arc::new(live_proto::sign::KeyPair::generate()),
        )
    }

    #[test]
    fn the_socket_authenticates_reports_and_reconnects_after_a_close() {
        let wire = Arc::new(Mutex::new(Wire::default()));
        *WIRE.lock().unwrap() = Some(wire.clone());
        let signer = signer();
        assert_eq!(signer.stream_url(), "wss://live.example/v1/stream?only=rtc");
        let mut n = Notices::new(fake);
        let t0 = Instant::now();
        assert!(n.step(Some(&signer), t0).is_empty());
        assert_eq!(wire.lock().unwrap().opened, 1);
        assert!(matches!(&wire.lock().unwrap().sent[0], Message::Text(t) if t.contains("\"auth\"")));
        wire.lock().unwrap().arriving.extend([
            Message::Text(r#"{"kind":"caught_up","position":3}"#.into()),
            Message::Text(r#"{"kind":"rtc","session":"s1","seq":4}"#.into()),
        ]);
        let said = n.step(Some(&signer), t0);
        assert_eq!(said, [Notice::Ready, Notice::Signal { session: "s1".into(), seq: 4 }]);
        assert!(n.ready());
        // A fresh token before the last runs out.
        n.step(Some(&signer), t0 + REAUTH);
        assert_eq!(wire.lock().unwrap().sent.len(), 2);
        // Closed: not ready, and it waits before opening again.
        wire.lock().unwrap().arriving.push_back(Message::Close(None));
        n.step(Some(&signer), t0 + REAUTH);
        assert!(!n.ready());
        n.step(Some(&signer), t0 + REAUTH);
        assert_eq!(wire.lock().unwrap().opened, 1);
        n.step(Some(&signer), t0 + REAUTH + RETRY_MIN);
        assert_eq!(wire.lock().unwrap().opened, 2);
        // No signer, no socket.
        n.step(None, t0 + REAUTH + RETRY_MIN);
        assert!(!n.ready());
    }
}
