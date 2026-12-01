//! The page's network transport: what the browser's build of every Live
//! client sends its bytes through. The page (the game worker) implements
//! [`Transport`] over its fetch and WebSocket and installs it once with
//! [`set_transport`]; [`crate::http`] and the clients' WebSocket paths call
//! it. Nothing here blocks on the page's event loop: a request is answered
//! whole (a worker can make a synchronous request), and a socket queues what
//! arrives between steps for [`WebSocket::try_recv`].
//!
//! Before a transport is installed every request and socket answers
//! [`crate::NOT_CONNECTED`].

use std::sync::OnceLock;
use std::time::Duration;

/// One HTTP request, as the client built it.
pub struct HttpRequest<'a> {
    pub method: &'a str,
    /// The full URL, query included.
    pub url: &'a str,
    /// Header names and values in the order they were set.
    pub headers: &'a [(String, String)],
    pub body: &'a [u8],
    /// The most the whole request may take, if the client set a limit.
    pub timeout: Option<Duration>,
    /// Redirects the request may follow; 0 is the fetch's `redirect: "manual"`.
    pub redirects: u32,
}

/// The server's answer, whatever its status.
pub struct HttpResponse {
    pub status: u16,
    pub status_text: String,
    /// The URL that answered (after any redirect followed).
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// One WebSocket message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Binary(Vec<u8>),
    Text(String),
    /// The socket closed, with the close frame's code and reason if it had one.
    Close(Option<(u16, String)>),
}

/// An open WebSocket the page holds.
pub trait WebSocket: Send {
    /// Queue `message` for sending.
    fn send(&mut self, message: Message) -> Result<(), String>;
    /// The oldest message received and not yet taken, if any; never blocks.
    fn try_recv(&mut self) -> Result<Option<Message>, String>;
    /// Close the socket; later sends fail.
    fn close(&mut self);
}

/// The page's fetch and WebSocket.
pub trait Transport: Send + Sync {
    /// Send `request` and wait for the whole answer. `Err` is a transport
    /// failure (no network, refused, timed out), never an HTTP status.
    fn http(&self, request: &HttpRequest<'_>) -> Result<HttpResponse, String>;
    /// Open a WebSocket to `url` (`ws:` or `wss:`) with these request
    /// headers. A browser's WebSocket cannot set headers itself: the page
    /// says how they travel (an `authorization` header as a subprotocol, or
    /// through a ticket the page fetches first).
    fn websocket(&self, url: &str, headers: &[(String, String)]) -> Result<Box<dyn WebSocket>, String>;
    /// Open a WebRTC link through the page's `RTCPeerConnection`, with
    /// `config` its JSON (`{"role": "offer"|"answer", "ice": [urls]}`). It
    /// reads and writes as a socket: a text is one signalling message (the
    /// peer's going in, the page's own coming out, and the page's
    /// `{"kind":"open"}` and `{"kind":"closed"}`), a binary is one datagram
    /// frame (docs/live/live-hle/webrtc-peers.md). A page without one refuses.
    fn rtc(&self, config: &str) -> Result<Box<dyn WebSocket>, String> {
        let _ = config;
        Err("this page has no WebRTC".to_owned())
    }
}

static TRANSPORT: OnceLock<Box<dyn Transport>> = OnceLock::new();

/// Install the page's transport. `false` when one is already installed.
pub fn set_transport(transport: Box<dyn Transport>) -> bool {
    TRANSPORT.set(transport).is_ok()
}

/// The installed transport, if the page has supplied one.
pub fn transport() -> Option<&'static dyn Transport> {
    TRANSPORT.get().map(|t| &**t)
}

/// Open a WebRTC link through the page ([`Transport::rtc`]), or
/// [`crate::NOT_CONNECTED`].
pub fn rtc(config: &str) -> Result<Box<dyn WebSocket>, String> {
    transport()
        .ok_or_else(|| crate::NOT_CONNECTED.to_owned())?
        .rtc(config)
}

/// Open a WebSocket through the page, or [`crate::NOT_CONNECTED`].
pub fn websocket(url: &str, headers: &[(String, String)]) -> Result<Box<dyn WebSocket>, String> {
    transport()
        .ok_or_else(|| crate::NOT_CONNECTED.to_owned())?
        .websocket(url, headers)
}
