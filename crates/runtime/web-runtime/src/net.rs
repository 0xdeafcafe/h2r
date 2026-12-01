//! The page's network transport (docs/runtime/web-runtime/web-runtime.md, "The
//! network"): what every Live client in the browser sends its bytes through
//! (`live_net::page::Transport`). HTTP is the worker's synchronous
//! `XMLHttpRequest`, answered whole inside the call; a WebSocket is the
//! worker's `WebSocket`, whose events the worker hands the runtime between
//! steps (`h2rt_net_event`) and which wait here, queued per socket, for
//! `try_recv`. Nothing blocks on the page's event loop.
//!
//! This module is std-only and tested on the host: the wire between the
//! module and the worker ([`encode_request`], [`decode_answer`]), the
//! socket table ([`Sockets`]) and the relay's ticket upgrade
//! ([`ticket_url`], [`ticket_of`]). The wasm32 side (`page`, feature
//! `services`) implements the transport over the `h2rt` imports
//! (`net_http`, `net_http_take`, `net_ws_open`, `net_ws_send`,
//! `net_ws_close`; `web/src/halo2/liveNet.ts` answers them) and installs it
//! with [`install`].
//!
//! The wire is little-endian: a string is a `u32` byte length and its UTF-8,
//! a byte block a `u32` length and its bytes.
//!
//! - A request: method, URL, a `u32` header count and each name and value,
//!   the timeout in milliseconds as a `u32` (0 for none), the body.
//! - An answer: a `u32` 1, then the status as a `u32`, the status text, the
//!   final URL, a `u32` header count and each name and value, the body; or a
//!   `u32` 0 and why the request did not reach the server.
//! - An event (`h2rt_net_event(id, kind, ptr, len)`): [`EVENT_OPEN`] with
//!   nothing, [`EVENT_BINARY`] or [`EVENT_TEXT`] with the message,
//!   [`EVENT_CLOSE`] with a `u16` close code (0 for none) and the reason's
//!   UTF-8, [`EVENT_ERROR`] with nothing (a close follows).

use std::collections::{HashMap, VecDeque};

pub const EVENT_OPEN: u32 = 0;
pub const EVENT_BINARY: u32 = 1;
pub const EVENT_TEXT: u32 = 2;
pub const EVENT_CLOSE: u32 = 3;
pub const EVENT_ERROR: u32 = 4;

/// `net_ws_send`'s message kinds: the event kinds of the same messages.
pub const SEND_BINARY: u32 = EVENT_BINARY;
pub const SEND_TEXT: u32 = EVENT_TEXT;

/// Messages a socket keeps before the oldest go: the relay's datagrams are
/// repeated by the co-op protocol, and a client that never reads should not
/// hold the worker's memory.
pub const INBOX: usize = 4096;
/// Messages a connecting socket keeps for when it opens.
pub const OUTBOX: usize = 256;

/// One WebSocket message, as the transport's (`live_net::page::Message`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    Binary(Vec<u8>),
    Text(String),
    /// The socket closed, with the close frame's code and reason if it had one.
    Close(Option<(u16, String)>),
}

/// The server's answer to one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub status_text: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_bytes(out: &mut Vec<u8>, b: &[u8]) {
    put_u32(out, b.len() as u32);
    out.extend_from_slice(b);
}

/// One request on the wire to `net_http`.
pub fn encode_request(method: &str, url: &str, headers: &[(String, String)], timeout_ms: u32, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(32 + url.len() + body.len());
    put_bytes(&mut out, method.as_bytes());
    put_bytes(&mut out, url.as_bytes());
    put_u32(&mut out, headers.len() as u32);
    for (name, value) in headers {
        put_bytes(&mut out, name.as_bytes());
        put_bytes(&mut out, value.as_bytes());
    }
    put_u32(&mut out, timeout_ms);
    put_bytes(&mut out, body);
    out
}

/// Reads the wire's fields in turn.
struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn u32(&mut self) -> Result<u32, String> {
        let (head, rest) = self.bytes.split_at_checked(4).ok_or("the page's answer is cut short")?;
        self.bytes = rest;
        Ok(u32::from_le_bytes(head.try_into().expect("four bytes")))
    }

    fn bytes(&mut self) -> Result<&'a [u8], String> {
        let len = self.u32()? as usize;
        let (head, rest) = self.bytes.split_at_checked(len).ok_or("the page's answer is cut short")?;
        self.bytes = rest;
        Ok(head)
    }

    fn string(&mut self) -> Result<String, String> {
        String::from_utf8(self.bytes()?.to_vec()).map_err(|_| "the page's answer is not UTF-8".to_owned())
    }
}

/// The answer `net_http_take` copied out. `Err` is a transport failure
/// (no network, refused, timed out, a malformed answer), never an HTTP
/// status.
pub fn decode_answer(bytes: &[u8]) -> Result<Answer, String> {
    let mut r = Reader { bytes };
    if r.u32()? != 1 {
        return Err(r.string()?);
    }
    let status = u16::try_from(r.u32()?).map_err(|_| "the page's status is out of range".to_owned())?;
    let status_text = r.string()?;
    let url = r.string()?;
    let count = r.u32()?;
    let mut headers = Vec::new();
    for _ in 0..count {
        headers.push((r.string()?, r.string()?));
    }
    let body = r.bytes()?.to_vec();
    Ok(Answer { status, status_text, url, headers, body })
}

/// One event the page hands the runtime for socket `id`, read off the wire.
pub fn decode_event(kind: u32, payload: &[u8]) -> Option<Event> {
    Some(match kind {
        EVENT_OPEN => Event::Open,
        EVENT_BINARY => Event::Message(Msg::Binary(payload.to_vec())),
        EVENT_TEXT => Event::Message(Msg::Text(String::from_utf8_lossy(payload).into_owned())),
        EVENT_CLOSE => {
            let frame = match payload {
                [lo, hi, reason @ ..] => {
                    let code = u16::from_le_bytes([*lo, *hi]);
                    (code != 0).then(|| (code, String::from_utf8_lossy(reason).into_owned()))
                }
                _ => None,
            };
            Event::Close(frame)
        }
        EVENT_ERROR => Event::Error,
        _ => return None,
    })
}

/// What the page reports about one socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Open,
    Message(Msg),
    Close(Option<(u16, String)>),
    /// The page's `error` event: the socket is failing; its close follows.
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Connecting,
    Open,
    /// Closed, with the close not yet taken by `try_recv`.
    Closing,
    Closed,
}

struct Slot {
    state: State,
    inbox: VecDeque<Msg>,
    /// Sends made before the socket opened, for when it does.
    outbox: VecDeque<Msg>,
    /// Messages dropped because the inbox was full.
    dropped: u64,
}

/// The page's open sockets: what each has received and not yet given out,
/// and what each was asked to send before it opened. The page's events go
/// in with [`Sockets::event`] between steps; the clients take them with
/// [`Sockets::try_recv`] during a step.
#[derive(Default)]
pub struct Sockets {
    next: u32,
    slots: HashMap<u32, Slot>,
}

/// What a send asks of the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sending {
    /// Send this now.
    Now(Msg),
    /// Kept until the socket opens.
    Queued,
}

impl Sockets {
    /// A new socket's id, connecting. Ids start at 1.
    pub fn open(&mut self) -> u32 {
        self.next = self.next.wrapping_add(1).max(1);
        while self.slots.contains_key(&self.next) {
            self.next = self.next.wrapping_add(1).max(1);
        }
        let id = self.next;
        self.slots.insert(
            id,
            Slot { state: State::Connecting, inbox: VecDeque::new(), outbox: VecDeque::new(), dropped: 0 },
        );
        id
    }

    /// Forget `id` (its owner dropped it).
    pub fn forget(&mut self, id: u32) {
        self.slots.remove(&id);
    }

    /// Whether `id` is still held.
    pub fn holds(&self, id: u32) -> bool {
        self.slots.contains_key(&id)
    }

    /// The page's event for `id`. On [`Event::Open`], the sends made while
    /// it connected, oldest first, for the page to send now. An event for a
    /// socket no one holds is dropped.
    pub fn event(&mut self, id: u32, event: Event) -> Vec<Msg> {
        let Some(slot) = self.slots.get_mut(&id) else {
            return Vec::new();
        };
        match event {
            Event::Open => {
                if slot.state == State::Connecting {
                    slot.state = State::Open;
                    return slot.outbox.drain(..).collect();
                }
            }
            Event::Message(m) => {
                if matches!(slot.state, State::Open | State::Connecting) {
                    if slot.inbox.len() >= INBOX {
                        slot.inbox.pop_front();
                        slot.dropped += 1;
                    }
                    slot.inbox.push_back(m);
                }
            }
            Event::Close(frame) => {
                if !matches!(slot.state, State::Closing | State::Closed) {
                    slot.state = State::Closing;
                    slot.outbox.clear();
                    slot.inbox.push_back(Msg::Close(frame));
                }
            }
            Event::Error => {}
        }
        Vec::new()
    }

    /// Ask to send `m` on `id`.
    pub fn send(&mut self, id: u32, m: Msg) -> Result<Sending, String> {
        let slot = self.slots.get_mut(&id).ok_or("the socket is gone")?;
        match slot.state {
            State::Open => Ok(Sending::Now(m)),
            State::Connecting if slot.outbox.len() < OUTBOX => {
                slot.outbox.push_back(m);
                Ok(Sending::Queued)
            }
            State::Connecting => Err("the socket has not opened and holds too many sends".to_owned()),
            State::Closing | State::Closed => Err("the socket is closed".to_owned()),
        }
    }

    /// The oldest message received and not yet taken. The close comes
    /// last, once; after it every call is an error.
    pub fn try_recv(&mut self, id: u32) -> Result<Option<Msg>, String> {
        let slot = self.slots.get_mut(&id).ok_or("the socket is gone")?;
        if slot.state == State::Closed {
            return Err("the socket is closed".to_owned());
        }
        let m = slot.inbox.pop_front();
        if matches!(m, Some(Msg::Close(_))) {
            slot.state = State::Closed;
            slot.inbox.clear();
        }
        Ok(m)
    }

    /// Close `id` from this side: later sends fail, and nothing more is
    /// received.
    pub fn close(&mut self, id: u32) {
        if let Some(slot) = self.slots.get_mut(&id) {
            slot.state = State::Closed;
            slot.inbox.clear();
            slot.outbox.clear();
        }
    }

    /// Messages `id` dropped because no one read them.
    pub fn dropped(&self, id: u32) -> u64 {
        self.slots.get(&id).map_or(0, |s| s.dropped)
    }
}

/// The ticket route for a WebSocket URL that takes one: the co-op relay
/// (`wss://host/v1/sessions/<id>/relay` to
/// `https://host/v1/sessions/<id>/relay/ticket`) and a dedicated host's
/// tunnel (`wss://host/v1/hosts/<lease>/tunnel` to
/// `https://host/v1/hosts/<lease>/tunnel/ticket`), or `None` for any other
/// URL. A browser's WebSocket cannot send an `Authorization` header, so the
/// transport spends the bearer on the ticket route and opens the socket with
/// the ticket (docs/live/live-worker/live-worker.md, "The co-op relay";
/// docs/live/live-server/dedicated-host/dedicated-host-ops.md, "Tunnel tickets").
pub fn ticket_url(ws_url: &str) -> Option<String> {
    let (scheme, rest) = ws_url.split_once("://")?;
    let http = match scheme.to_ascii_lowercase().as_str() {
        "wss" => "https",
        "ws" => "http",
        _ => return None,
    };
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let path = &rest[rest.find('/')?..];
    let segments: Vec<&str> = path.trim_end_matches('/').split('/').collect();
    match segments.as_slice() {
        ["", "v1", "sessions", id, "relay"] | ["", "v1", "hosts", id, "tunnel"] if !id.is_empty() => {
            Some(format!("{http}://{}/ticket", rest.trim_end_matches('/')))
        }
        _ => None,
    }
}

/// `url` with the ticket as its `ticket` query parameter. A ticket is a
/// compact JWS (base64url and dots), so it needs no escaping; anything
/// else is refused.
pub fn with_ticket(url: &str, ticket: &str) -> Result<String, String> {
    if ticket.is_empty() || !ticket.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')) {
        return Err("the relay's ticket is not a compact JWS".to_owned());
    }
    let (base, fragment) = match url.split_once('#') {
        Some((b, f)) => (b, Some(f)),
        None => (url, None),
    };
    let sep = if base.contains('?') { '&' } else { '?' };
    let mut out = format!("{base}{sep}ticket={ticket}");
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    Ok(out)
}

/// The `ticket` of the ticket route's JSON answer (`{"ticket": "...",
/// "exp": ...}`).
pub fn ticket_of(body: &[u8]) -> Result<String, String> {
    let text = std::str::from_utf8(body).map_err(|_| "the relay's ticket answer is not UTF-8".to_owned())?;
    let bad = || "the relay's ticket answer has no ticket".to_owned();
    let at = text.find("\"ticket\"").ok_or_else(bad)? + "\"ticket\"".len();
    let rest = text[at..].trim_start().strip_prefix(':').ok_or_else(bad)?.trim_start();
    let rest = rest.strip_prefix('"').ok_or_else(bad)?;
    let end = rest.find('"').ok_or_else(bad)?;
    let ticket = &rest[..end];
    if ticket.contains('\\') {
        return Err(bad());
    }
    Ok(ticket.to_owned())
}

/// The bearer of an `authorization` header among `headers`.
pub fn authorization(headers: &[(String, String)]) -> Option<&str> {
    headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("authorization"))
        .map(|(_, v)| v.as_str())
}

#[cfg(all(feature = "services", target_arch = "wasm32", target_os = "unknown"))]
pub use page::install;

/// The transport over the `h2rt` imports (wasm32, feature `services`).
#[cfg(all(feature = "services", target_arch = "wasm32", target_os = "unknown"))]
mod page {
    use std::sync::Mutex;

    use live_net::page::{HttpRequest, HttpResponse, Message, Transport, WebSocket};

    use super::{Event, Msg, Sending, Sockets, decode_answer, decode_event, encode_request};
    use crate::host;

    static SOCKETS: Mutex<Option<Sockets>> = Mutex::new(None);

    fn sockets<T>(f: impl FnOnce(&mut Sockets) -> T) -> T {
        let mut s = SOCKETS.lock().unwrap_or_else(|e| e.into_inner());
        f(s.get_or_insert_with(Sockets::default))
    }

    /// Install the page's transport for every Live client. Once a process;
    /// later calls do nothing.
    pub fn install() {
        let _ = live_net::page::set_transport(Box::new(PageTransport));
    }

    fn msg_in(m: Message) -> Msg {
        match m {
            Message::Binary(b) => Msg::Binary(b),
            Message::Text(t) => Msg::Text(t),
            Message::Close(f) => Msg::Close(f),
        }
    }

    fn msg_out(m: Msg) -> Message {
        match m {
            Msg::Binary(b) => Message::Binary(b),
            Msg::Text(t) => Message::Text(t),
            Msg::Close(f) => Message::Close(f),
        }
    }

    /// Hand `m` to the page's socket `id`.
    fn page_send(id: u32, m: &Msg) -> Result<(), String> {
        let (kind, bytes) = match m {
            Msg::Binary(b) => (super::SEND_BINARY, b.as_slice()),
            Msg::Text(t) => (super::SEND_TEXT, t.as_bytes()),
            Msg::Close(_) => {
                // SAFETY: a plain call.
                unsafe { host::net_ws_close(id) };
                return Ok(());
            }
        };
        // SAFETY: `bytes` is readable for the call.
        match unsafe { host::net_ws_send(id, kind, bytes.as_ptr(), bytes.len() as u32) } {
            0 => Ok(()),
            _ => Err("the page's socket refused the message".to_owned()),
        }
    }

    struct PageTransport;

    fn fetch(method: &str, url: &str, headers: &[(String, String)], timeout_ms: u32, body: &[u8]) -> Result<super::Answer, String> {
        let request = encode_request(method, url, headers, timeout_ms, body);
        // SAFETY: `request` is readable for the call.
        let len = unsafe { host::net_http(request.as_ptr(), request.len() as u32) };
        let mut answer = vec![0u8; len as usize];
        // SAFETY: `answer` is writable for `len` bytes.
        unsafe { host::net_http_take(answer.as_mut_ptr(), len) };
        decode_answer(&answer)
    }

    impl Transport for PageTransport {
        fn http(&self, request: &HttpRequest<'_>) -> Result<HttpResponse, String> {
            let timeout = request
                .timeout
                .map_or(0, |t| u32::try_from(t.as_millis()).unwrap_or(u32::MAX).max(1));
            let a = fetch(request.method, request.url, request.headers, timeout, request.body)?;
            Ok(HttpResponse { status: a.status, status_text: a.status_text, url: a.url, headers: a.headers, body: a.body })
        }

        fn websocket(&self, url: &str, headers: &[(String, String)]) -> Result<Box<dyn WebSocket>, String> {
            // The bearer cannot travel on a browser's upgrade: the relay
            // takes a ticket the bearer buys first.
            let url = match super::authorization(headers) {
                None => url.to_owned(),
                Some(bearer) => {
                    let route = super::ticket_url(url)
                        .ok_or_else(|| format!("{url}: a browser's WebSocket cannot send an Authorization header"))?;
                    let auth = [("Authorization".to_owned(), bearer.to_owned())];
                    let a = fetch("POST", &route, &auth, 10_000, &[])?;
                    if a.status >= 400 {
                        return Err(format!("{route}: status {} {}", a.status, String::from_utf8_lossy(&a.body)));
                    }
                    super::with_ticket(url, &super::ticket_of(&a.body)?)?
                }
            };
            let id = sockets(Sockets::open);
            // SAFETY: `url` is readable for the call.
            if unsafe { host::net_ws_open(id, url.as_ptr(), url.len() as u32) } != 0 {
                sockets(|s| s.forget(id));
                return Err(format!("{url}: the page could not open a WebSocket"));
            }
            Ok(Box::new(PageSocket { id }))
        }

        fn rtc(&self, config: &str) -> Result<Box<dyn WebSocket>, String> {
            let id = sockets(Sockets::open);
            // SAFETY: `config` is readable for the call.
            if unsafe { host::net_rtc_open(id, config.as_ptr(), config.len() as u32) } != 0 {
                sockets(|s| s.forget(id));
                return Err("the page could not open a WebRTC link".to_owned());
            }
            Ok(Box::new(PageSocket { id }))
        }
    }

    /// One of the page's WebSockets, by its id in [`SOCKETS`].
    struct PageSocket {
        id: u32,
    }

    impl WebSocket for PageSocket {
        fn send(&mut self, message: Message) -> Result<(), String> {
            match sockets(|s| s.send(self.id, msg_in(message)))? {
                Sending::Now(m) => page_send(self.id, &m),
                Sending::Queued => Ok(()),
            }
        }

        fn try_recv(&mut self) -> Result<Option<Message>, String> {
            sockets(|s| s.try_recv(self.id)).map(|m| m.map(msg_out))
        }

        fn close(&mut self) {
            sockets(|s| s.close(self.id));
            // SAFETY: a plain call.
            unsafe { host::net_ws_close(self.id) };
        }
    }

    impl Drop for PageSocket {
        fn drop(&mut self) {
            self.close();
            sockets(|s| s.forget(self.id));
        }
    }

    /// The page's event for its socket `id` (`kind` and payload as the
    /// module's wire, `super`): between steps, from the socket's handlers.
    /// Returns 0, or 1 for a kind the runtime does not know.
    ///
    /// # Safety
    /// `ptr..ptr+len` is readable (or `len` is 0).
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2rt_net_event(id: u32, kind: u32, ptr: *const u8, len: u32) -> u32 {
        let payload: &[u8] = if len == 0 {
            &[]
        } else {
            // SAFETY: the caller's contract.
            unsafe { std::slice::from_raw_parts(ptr, len as usize) }
        };
        let Some(event) = decode_event(kind, payload) else {
            return 1;
        };
        let flush = sockets(|s| s.event(id, event));
        for m in flush {
            if page_send(id, &m).is_err() {
                sockets(|s| s.event(id, Event::Close(None)));
                break;
            }
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_goes_on_the_wire_field_by_field() {
        let headers = vec![("Accept".to_owned(), "application/json".to_owned())];
        let wire = encode_request("POST", "https://l/v1", &headers, 2500, b"hi");
        // The fixed vector `web/test/halo2/liveNet.test.ts` decodes.
        let mut want = Vec::new();
        for field in [b"POST".as_slice(), b"https://l/v1"] {
            want.extend_from_slice(&(field.len() as u32).to_le_bytes());
            want.extend_from_slice(field);
        }
        want.extend_from_slice(&1u32.to_le_bytes());
        for field in [b"Accept".as_slice(), b"application/json"] {
            want.extend_from_slice(&(field.len() as u32).to_le_bytes());
            want.extend_from_slice(field);
        }
        want.extend_from_slice(&2500u32.to_le_bytes());
        want.extend_from_slice(&2u32.to_le_bytes());
        want.extend_from_slice(b"hi");
        assert_eq!(wire, want);
    }

    fn answer_wire(status: u32, text: &str, url: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        put_u32(&mut out, 1);
        put_u32(&mut out, status);
        put_bytes(&mut out, text.as_bytes());
        put_bytes(&mut out, url.as_bytes());
        put_u32(&mut out, headers.len() as u32);
        for (n, v) in headers {
            put_bytes(&mut out, n.as_bytes());
            put_bytes(&mut out, v.as_bytes());
        }
        put_bytes(&mut out, body);
        out
    }

    #[test]
    fn an_answer_comes_back_whole_whatever_its_status() {
        let wire = answer_wire(404, "Not Found", "https://l/v1/x", &[("content-type", "application/json")], b"{}");
        let a = decode_answer(&wire).unwrap();
        assert_eq!(a.status, 404);
        assert_eq!(a.status_text, "Not Found");
        assert_eq!(a.url, "https://l/v1/x");
        assert_eq!(a.headers, vec![("content-type".to_owned(), "application/json".to_owned())]);
        assert_eq!(a.body, b"{}");
    }

    #[test]
    fn a_failed_request_is_a_transport_error_and_a_cut_answer_too() {
        let mut wire = Vec::new();
        put_u32(&mut wire, 0);
        put_bytes(&mut wire, b"network error");
        assert_eq!(decode_answer(&wire).unwrap_err(), "network error");
        let whole = answer_wire(200, "OK", "u", &[], b"body");
        assert!(decode_answer(&whole[..whole.len() - 1]).is_err());
        assert!(decode_answer(&[]).is_err());
        let mut huge = Vec::new();
        put_u32(&mut huge, 1);
        put_u32(&mut huge, 70_000);
        assert!(decode_answer(&huge).is_err(), "a status past u16");
    }

    #[test]
    fn events_decode_by_kind() {
        assert_eq!(decode_event(EVENT_OPEN, &[]), Some(Event::Open));
        assert_eq!(decode_event(EVENT_BINARY, &[1, 2]), Some(Event::Message(Msg::Binary(vec![1, 2]))));
        assert_eq!(decode_event(EVENT_TEXT, b"{}"), Some(Event::Message(Msg::Text("{}".into()))));
        let mut close = 4409u16.to_le_bytes().to_vec();
        close.extend_from_slice(b"replaced");
        assert_eq!(decode_event(EVENT_CLOSE, &close), Some(Event::Close(Some((4409, "replaced".into())))));
        assert_eq!(decode_event(EVENT_CLOSE, &[0, 0]), Some(Event::Close(None)));
        assert_eq!(decode_event(EVENT_CLOSE, &[]), Some(Event::Close(None)));
        assert_eq!(decode_event(EVENT_ERROR, &[]), Some(Event::Error));
        assert_eq!(decode_event(9, &[]), None);
    }

    #[test]
    fn sends_wait_for_the_open_then_go_in_order() {
        let mut s = Sockets::default();
        let id = s.open();
        assert_eq!(s.send(id, Msg::Binary(vec![1])), Ok(Sending::Queued));
        assert_eq!(s.send(id, Msg::Text("two".into())), Ok(Sending::Queued));
        assert_eq!(s.try_recv(id), Ok(None), "nothing yet, and no block");
        assert_eq!(s.event(id, Event::Open), vec![Msg::Binary(vec![1]), Msg::Text("two".into())]);
        assert_eq!(s.event(id, Event::Open), vec![], "a second open sends nothing again");
        assert_eq!(s.send(id, Msg::Binary(vec![3])), Ok(Sending::Now(Msg::Binary(vec![3]))));
    }

    #[test]
    fn a_connecting_socket_holds_only_so_many_sends() {
        let mut s = Sockets::default();
        let id = s.open();
        for _ in 0..OUTBOX {
            assert_eq!(s.send(id, Msg::Binary(vec![0])), Ok(Sending::Queued));
        }
        assert!(s.send(id, Msg::Binary(vec![0])).is_err());
    }

    #[test]
    fn messages_queue_between_steps_and_come_out_oldest_first() {
        let mut s = Sockets::default();
        let id = s.open();
        s.event(id, Event::Open);
        // Between two steps the page delivers three messages.
        s.event(id, Event::Message(Msg::Binary(vec![1])));
        s.event(id, Event::Message(Msg::Text("peer".into())));
        s.event(id, Event::Message(Msg::Binary(vec![2])));
        // The next step takes them in order, then finds none.
        assert_eq!(s.try_recv(id), Ok(Some(Msg::Binary(vec![1]))));
        assert_eq!(s.try_recv(id), Ok(Some(Msg::Text("peer".into()))));
        assert_eq!(s.try_recv(id), Ok(Some(Msg::Binary(vec![2]))));
        assert_eq!(s.try_recv(id), Ok(None));
    }

    #[test]
    fn a_full_inbox_drops_its_oldest() {
        let mut s = Sockets::default();
        let id = s.open();
        s.event(id, Event::Open);
        for i in 0..INBOX + 2 {
            s.event(id, Event::Message(Msg::Binary((i as u32).to_le_bytes().to_vec())));
        }
        assert_eq!(s.dropped(id), 2);
        assert_eq!(s.try_recv(id), Ok(Some(Msg::Binary(2u32.to_le_bytes().to_vec()))));
    }

    #[test]
    fn the_close_comes_after_what_arrived_before_it_once() {
        let mut s = Sockets::default();
        let id = s.open();
        s.event(id, Event::Open);
        s.event(id, Event::Message(Msg::Binary(vec![9])));
        s.event(id, Event::Error);
        s.event(id, Event::Close(Some((4403, "not a member".into()))));
        s.event(id, Event::Message(Msg::Binary(vec![10])));
        s.event(id, Event::Close(None));
        assert!(s.send(id, Msg::Binary(vec![1])).is_err(), "no sends after the close");
        assert_eq!(s.try_recv(id), Ok(Some(Msg::Binary(vec![9]))));
        assert_eq!(s.try_recv(id), Ok(Some(Msg::Close(Some((4403, "not a member".into()))))));
        assert!(s.try_recv(id).is_err(), "closed for good");
    }

    #[test]
    fn a_close_before_the_open_drops_the_waiting_sends() {
        let mut s = Sockets::default();
        let id = s.open();
        s.send(id, Msg::Binary(vec![1])).unwrap();
        s.event(id, Event::Close(Some((1006, String::new()))));
        assert_eq!(s.event(id, Event::Open), vec![]);
        assert_eq!(s.try_recv(id), Ok(Some(Msg::Close(Some((1006, String::new()))))));
    }

    #[test]
    fn closing_from_this_side_ends_both_ways_and_forgetting_frees_the_id() {
        let mut s = Sockets::default();
        let a = s.open();
        let b = s.open();
        assert_ne!(a, b);
        s.event(a, Event::Open);
        s.event(a, Event::Message(Msg::Binary(vec![1])));
        s.close(a);
        assert!(s.try_recv(a).is_err());
        assert!(s.send(a, Msg::Binary(vec![1])).is_err());
        s.forget(a);
        assert!(!s.holds(a));
        assert_eq!(s.event(a, Event::Message(Msg::Binary(vec![2]))), vec![], "a late event for a gone socket");
        assert!(s.holds(b));
    }

    #[test]
    fn the_relay_and_host_tunnel_urls_have_ticket_routes_and_nothing_else_does() {
        assert_eq!(
            ticket_url("wss://live.example/v1/sessions/abc/relay").as_deref(),
            Some("https://live.example/v1/sessions/abc/relay/ticket")
        );
        assert_eq!(
            ticket_url("ws://127.0.0.1:8080/v1/sessions/abc/relay?x=1").as_deref(),
            Some("http://127.0.0.1:8080/v1/sessions/abc/relay/ticket")
        );
        assert_eq!(
            ticket_url("wss://live.example/v1/hosts/hl-l/tunnel").as_deref(),
            Some("https://live.example/v1/hosts/hl-l/tunnel/ticket")
        );
        assert_eq!(ticket_url("wss://live.example/v1/hosts//tunnel"), None);
        assert_eq!(ticket_url("wss://live.example/v1/hosts/regions/weur/echo"), None);
        assert_eq!(ticket_url("wss://live.example/v1/ingest"), None);
        assert_eq!(ticket_url("wss://live.example/v1/sessions//relay"), None);
        assert_eq!(ticket_url("https://live.example/v1/sessions/abc/relay"), None);
    }

    #[test]
    fn the_ticket_joins_the_url_and_must_be_a_compact_jws() {
        assert_eq!(
            with_ticket("wss://l/v1/sessions/a/relay", "aa.bb-_.cc").unwrap(),
            "wss://l/v1/sessions/a/relay?ticket=aa.bb-_.cc"
        );
        assert_eq!(with_ticket("wss://l/r?x=1#f", "t.t.t").unwrap(), "wss://l/r?x=1&ticket=t.t.t#f");
        assert!(with_ticket("wss://l/r", "a&b=c").is_err());
        assert!(with_ticket("wss://l/r", "").is_err());
    }

    #[test]
    fn the_ticket_answer_gives_its_ticket() {
        assert_eq!(ticket_of(br#"{"ticket":"a.b.c","exp":17}"#).unwrap(), "a.b.c");
        assert_eq!(ticket_of(br#"{ "exp": 1, "ticket" : "x.y.z" }"#).unwrap(), "x.y.z");
        assert!(ticket_of(br#"{"exp":1}"#).is_err());
        assert!(ticket_of(br#"{"ticket":7}"#).is_err());
        assert!(ticket_of(br#"{"ticket":"a\"b"}"#).is_err());
    }

    #[test]
    fn the_authorization_header_is_found_by_any_case() {
        let h = vec![("x".to_owned(), "1".to_owned()), ("Authorization".to_owned(), "Bearer t".to_owned())];
        assert_eq!(authorization(&h), Some("Bearer t"));
        assert_eq!(authorization(&[]), None);
    }
}
