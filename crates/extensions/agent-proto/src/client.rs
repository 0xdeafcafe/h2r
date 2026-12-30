//! A blocking client: one connection, calls answered in order, events kept
//! for [`Client::next_event`].

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
#[cfg(any(unix, windows))]
use crate::local_socket::UnixStream;
use std::path::Path;
use std::time::Duration;
use timeline::host_clock::Instant;

use serde_json::Value;

use crate::{Endpoint, Event, Progress, Request, RpcError, ServerLine};

/// The connection under a [`Client`].
enum Conn {
    #[cfg(any(unix, windows))]
    Unix(UnixStream),
    Tcp(TcpStream),
}

impl Conn {
    fn try_clone(&self) -> std::io::Result<Conn> {
        Ok(match self {
            #[cfg(any(unix, windows))]
            Conn::Unix(s) => Conn::Unix(s.try_clone()?),
            Conn::Tcp(s) => Conn::Tcp(s.try_clone()?),
        })
    }

    fn set_read_timeout(&self, t: Option<Duration>) -> std::io::Result<()> {
        match self {
            #[cfg(any(unix, windows))]
            Conn::Unix(s) => s.set_read_timeout(t),
            Conn::Tcp(s) => s.set_read_timeout(t),
        }
    }
}

/// Wakes a blocking reader when its owner disconnects, including during a
/// subscription handshake or in the middle of a binary frame.
pub struct ConnectionShutdown(Conn);

impl ConnectionShutdown {
    pub fn shutdown(&self) -> std::io::Result<()> {
        match &self.0 {
            #[cfg(any(unix, windows))]
            Conn::Unix(s) => s.shutdown(Shutdown::Both),
            Conn::Tcp(s) => s.shutdown(Shutdown::Both),
        }
    }
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            #[cfg(any(unix, windows))]
            Conn::Unix(s) => s.read(buf),
            Conn::Tcp(s) => s.read(buf),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            #[cfg(any(unix, windows))]
            Conn::Unix(s) => s.write(buf),
            Conn::Tcp(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            #[cfg(any(unix, windows))]
            Conn::Unix(s) => s.flush(),
            Conn::Tcp(s) => s.flush(),
        }
    }
}

#[derive(Debug)]
pub enum CallError {
    Io(std::io::Error),
    /// The server sent something that isn't a response or an event.
    Protocol(String),
    Rpc(RpcError),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallError::Io(e) => write!(f, "{e}"),
            CallError::Protocol(e) => write!(f, "protocol: {e}"),
            CallError::Rpc(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for CallError {}

impl CallError {
    /// No answer within the read timeout ([`Client::set_timeout`]). The
    /// connection is still usable: a late reply is skipped by the next call.
    pub fn is_timeout(&self) -> bool {
        matches!(self, CallError::Io(e)
            if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut))
    }
}

impl From<std::io::Error> for CallError {
    fn from(e: std::io::Error) -> Self {
        CallError::Io(e)
    }
}

pub struct Client {
    out: Conn,
    lines: BufReader<Conn>,
    next_id: u64,
    events: VecDeque<Event>,
    /// The longest request line written ([`Client::limit_lines`]).
    max_line: Option<usize>,
    progress: Option<Told>,
}

/// Who is told what a slow call is doing.
type Told = Box<dyn FnMut(&Progress) + Send + Sync>;

fn connect_tcp(address: &str, timeout: Duration) -> std::io::Result<TcpStream> {
    use std::io::{Error, ErrorKind};
    let start = Instant::now();
    let mut last = Error::new(ErrorKind::AddrNotAvailable, "no TCP address resolved");
    for addr in address.to_socket_addrs()? {
        let remaining = timeout.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return Err(Error::new(ErrorKind::TimedOut, "TCP connect timed out"));
        }
        match TcpStream::connect_timeout(&addr, remaining) {
            Ok(socket) => return Ok(socket),
            Err(error) => last = error,
        }
    }
    Err(last)
}

impl Client {
    /// Connects to a Unix socket at `path`, or to TCP when `path` reads
    /// `tcp://HOST:PORT` ([`Endpoint::parse`]).
    pub fn connect(path: &Path) -> std::io::Result<Client> {
        Self::connect_to(&Endpoint::from(path.to_path_buf()))
    }

    pub fn connect_to(endpoint: &Endpoint) -> std::io::Result<Client> {
        Self::connect_with_timeout(endpoint, None)
    }

    /// Connect with a time budget across the resolved TCP addresses.
    /// Unix sockets keep their normal local connect behavior.
    pub fn connect_with_timeout(
        endpoint: &Endpoint,
        timeout: Option<Duration>,
    ) -> std::io::Result<Client> {
        let s = match endpoint {
            #[cfg(any(unix, windows))]
            Endpoint::Unix(p) => Conn::Unix(crate::local_socket::connect(p)?),
            #[cfg(not(any(unix, windows)))]
            Endpoint::Unix(p) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    format!("{}: no Unix sockets here; use tcp://HOST:PORT", p.display()),
                ));
            }
            Endpoint::Lab { .. } => return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "lab endpoints require the Studio relay",
            )),
            Endpoint::Tcp(a) => {
                let s = match timeout {
                    None => TcpStream::connect(a.as_str())?,
                    Some(timeout) => connect_tcp(a, timeout)?,
                };
                s.set_nodelay(true)?;
                Conn::Tcp(s)
            }
        };
        Self::from_conn(s)
    }

    /// Use an already connected local stream, such as a relay's.
    #[cfg(any(unix, windows))]
    pub fn from_unix_stream(stream: UnixStream) -> std::io::Result<Client> {
        Self::from_conn(Conn::Unix(stream))
    }

    fn from_conn(s: Conn) -> std::io::Result<Client> {
        Ok(Client {
            out: s.try_clone()?,
            lines: BufReader::new(s),
            next_id: 0,
            events: VecDeque::new(),
            max_line: None,
            progress: None,
        })
    }

    /// Asks for word of what a call that takes long is doing: `told` gets
    /// each, and [`Self::set_timeout`]'s time starts again from it. A server
    /// that sends none is as before.
    pub fn on_progress(&mut self, told: impl FnMut(&Progress) + Send + Sync + 'static) {
        self.progress = Some(Box::new(told));
    }

    /// No answer within `t` is an I/O error (`None`: wait forever).
    pub fn set_timeout(&self, t: Option<Duration>) -> std::io::Result<()> {
        self.lines.get_ref().set_read_timeout(t)
    }

    pub fn shutdown_handle(&self) -> std::io::Result<ConnectionShutdown> {
        self.out.try_clone().map(ConnectionShutdown)
    }

    /// After the live subscription's JSON reply the same socket carries
    /// binary frames. Keep any bytes read ahead with the response line.
    pub fn into_live_reader(self) -> impl Read + Send {
        self.lines
    }

    /// Refuse a call whose request line, newline included, is longer than
    /// `max` bytes: it is not written, and the call fails alone with
    /// `INVALID_REQUEST` (`data.line_bytes`, `data.limit`). A game closes
    /// the connection on a line over [`crate::MAX_REQUEST_LINE`], so its
    /// clients set that.
    pub fn limit_lines(&mut self, max: usize) {
        self.max_line = Some(max);
    }

    /// Sends a request and waits for its response; events that arrive
    /// first are kept.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, CallError> {
        self.next_id += 1;
        let id = self.next_id;
        let request = Request { progress: self.progress.is_some(), ..Request::new(id, method, params) };
        let line = serde_json::to_string(&request)
            .map_err(|e| CallError::Protocol(e.to_string()))?;
        if let Some(max) = self.max_line
            && line.len() + 1 > max
        {
            return Err(CallError::Rpc(too_long(method, line.len() + 1, max)));
        }
        self.out.write_all(line.as_bytes())?;
        self.out.write_all(b"\n")?;
        loop {
            match self.read()? {
                ServerLine::Notification(n) => self.events.push_back(n.params),
                ServerLine::Response(r) if r.id == id => {
                    return match (r.result, r.error) {
                        (_, Some(e)) => Err(CallError::Rpc(e)),
                        (Some(v), None) => Ok(v),
                        (None, None) => Ok(Value::Null),
                    };
                }
                ServerLine::Response(r) => {
                    // A parse error has a null id: it answers what we sent.
                    if let (Value::Null, Some(e)) = (&r.id, r.error) {
                        return Err(CallError::Rpc(e));
                    }
                    // A late reply to an earlier call that timed out.
                    if r.id.as_u64().is_some_and(|old| old < id) {
                        continue;
                    }
                    return Err(CallError::Protocol(format!(
                        "response to {} while waiting for {id}",
                        r.id
                    )));
                }
            }
        }
    }

    /// The next event (kept from earlier calls first).
    pub fn next_event(&mut self) -> Result<Event, CallError> {
        if let Some(e) = self.events.pop_front() {
            return Ok(e);
        }
        match self.read()? {
            ServerLine::Notification(n) => Ok(n.params),
            ServerLine::Response(r) => {
                Err(CallError::Protocol(format!("unexpected response {}", r.id)))
            }
        }
    }

    fn read(&mut self) -> Result<ServerLine, CallError> {
        loop {
            let mut line = String::new();
            if self.lines.read_line(&mut line)? == 0 {
                return Err(CallError::Io(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "the game closed the connection",
                )));
            }
            if let Some(told) = &mut self.progress
                && let Some(progress) = Progress::of_line(&line)
            {
                told(&progress);
                continue;
            }
            return serde_json::from_str(&line).map_err(|e| CallError::Protocol(format!("{e}: {line}")));
        }
    }
}

/// The refusal of a request line over a client's limit
/// ([`Client::limit_lines`]).
fn too_long(method: &str, bytes: usize, limit: usize) -> RpcError {
    let mut e = RpcError::new(
        crate::code::INVALID_REQUEST,
        format!(
            "{method}: the request is {bytes} bytes, over the game's {limit}-byte line limit; not sent (a longer line closes the connection)"
        ),
    );
    e.data = Some(serde_json::json!({"line_bytes": bytes, "limit": limit}));
    e
}

#[cfg(all(test, unix))]
mod slow_reply_tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;

    /// A call that times out keeps the connection; its late reply is skipped
    /// by the next call, which gets its own answer.
    #[test]
    fn a_slow_reply_fails_one_call_and_the_next_call_skips_it() {
        let dir = std::env::temp_dir().join(format!("slow-reply-{}", timeline::process_id()));
        let _ = std::fs::remove_file(&dir);
        let listener = UnixListener::bind(&dir).unwrap();
        let server = std::thread::spawn(move || {
            let (s, _) = listener.accept().unwrap();
            let mut out = s.try_clone().unwrap();
            let mut lines = BufReader::new(s);
            let mut line = String::new();
            lines.read_line(&mut line).unwrap(); // id 1: answered late
            line.clear();
            lines.read_line(&mut line).unwrap(); // id 2
            out.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":\"late\"}\n").unwrap();
            out.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":\"two\"}\n").unwrap();
        });
        let mut c = Client::connect(&dir).unwrap();
        c.set_timeout(Some(Duration::from_millis(100))).unwrap();
        let first = c.call("one", Value::Null).unwrap_err();
        assert!(first.is_timeout(), "{first}");
        assert_eq!(c.call("two", Value::Null).unwrap(), Value::from("two"));
        server.join().unwrap();
        let _ = std::fs::remove_file(&dir);
    }

    /// Word of what a slow call is doing starts the time again, so the call
    /// lives past the timeout. One that did not ask sends no flag.
    #[test]
    fn word_of_a_slow_call_keeps_it_waiting() {
        let dir = std::env::temp_dir().join(format!("told-reply-{}", timeline::process_id()));
        let _ = std::fs::remove_file(&dir);
        let listener = UnixListener::bind(&dir).unwrap();
        let server = std::thread::spawn(move || {
            let (s, _) = listener.accept().unwrap();
            let mut out = s.try_clone().unwrap();
            let mut lines = BufReader::new(s);
            let [mut plain, mut asked] = [String::new(), String::new()];
            lines.read_line(&mut plain).unwrap();
            out.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":\"progress\"}\n").unwrap();
            lines.read_line(&mut asked).unwrap();
            for n in 0..6 {
                std::thread::sleep(Duration::from_millis(100));
                writeln!(out, "{}", Progress::new(Value::from(2), "reading the model", n).line()).unwrap();
            }
            out.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":\"drawn\"}\n").unwrap();
            [plain, asked]
        });
        let mut c = Client::connect(&dir).unwrap();
        assert_eq!(c.call("one", Value::Null).unwrap(), Value::from("progress"));
        c.set_timeout(Some(Duration::from_millis(400))).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        c.on_progress(move |p| tx.send(p.clone()).unwrap());
        assert_eq!(c.call("two", Value::Null).unwrap(), Value::from("drawn"));
        let told: Vec<Progress> = rx.try_iter().collect();
        assert_eq!(told.len(), 6);
        assert_eq!(told[5], Progress::new(Value::from(2), "reading the model", 5));
        let [plain, asked] = server.join().unwrap();
        assert!(!plain.contains("progress") && asked.contains("\"progress\":true"), "{plain}{asked}");
        let _ = std::fs::remove_file(&dir);
    }

    /// A request over the limit is refused before it is written: the call
    /// fails alone and the connection carries the next one.
    #[test]
    fn a_request_over_the_line_limit_is_not_written_and_the_connection_stays() {
        let dir = std::env::temp_dir().join(format!("long-line-{}", timeline::process_id()));
        let _ = std::fs::remove_file(&dir);
        let listener = UnixListener::bind(&dir).unwrap();
        let server = std::thread::spawn(move || {
            let (s, _) = listener.accept().unwrap();
            let mut out = s.try_clone().unwrap();
            let mut lines = BufReader::new(s);
            let mut line = String::new();
            lines.read_line(&mut line).unwrap();
            out.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":\"small\"}\n").unwrap();
            line
        });
        let mut c = Client::connect(&dir).unwrap();
        c.limit_lines(256);
        let big = Value::from("x".repeat(300));
        assert!(crate::request_line_len("big", &big) > 256);
        let refused = c.call("big", big).unwrap_err();
        let CallError::Rpc(e) = &refused else { panic!("not a refusal: {refused}") };
        assert_eq!(e.code, crate::code::INVALID_REQUEST);
        assert_eq!(e.data.as_ref().unwrap()["limit"], 256);
        assert_eq!(c.call("small", Value::Null).unwrap(), Value::from("small"));
        let seen = server.join().unwrap();
        assert!(seen.contains("\"small\""), "only the small call was written: {seen}");
        let _ = std::fs::remove_file(&dir);
    }

    /// The measured length is the line the client writes, newline included,
    /// at the widest id.
    #[test]
    fn the_measured_line_is_never_shorter_than_the_written_one() {
        let params = serde_json::json!({"marks": [{"rev": 7, "geometry": {"fills": [[1.5, 2.25, 3.0]]}}], "ttl_ms": 1500});
        let written = serde_json::to_string(&Request::new(1, "editor.marks", params.clone())).unwrap().len() + 1;
        let widest = serde_json::to_string(&Request::new(u64::MAX, "editor.marks", params.clone())).unwrap().len() + 1;
        assert!(written <= crate::request_line_len("editor.marks", &params));
        assert_eq!(widest, crate::request_line_len("editor.marks", &params));
        assert_eq!(crate::request_line_len("session.status", &Value::Null), serde_json::to_string(&Request::new(u64::MAX, "session.status", Value::Null)).unwrap().len() + 1);
    }
}
