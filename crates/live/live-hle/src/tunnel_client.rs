//! Client end of a dedicated host tunnel. The join worker performs the upgrade
//! and hello. A single I/O thread owns the WebSocket for the rest of the match.

use std::{
    collections::{HashMap, VecDeque},
    io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, ToSocketAddrs, UdpSocket},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, SyncSender, TrySendError, sync_channel},
    },
    time::Duration,
};
use timeline::host_clock::Instant;

use crate::socket_wait::SocketWait;
use actor_net::Packet;
use live_proto::tunnel::{
    self, ACTOR_CHANNEL_HEADER, ACTOR_CHANNEL_OFFER, ACTOR_CHANNEL_VERSION, DATAGRAM_MAX,
    DATAGRAM_PROBE_DOWN, DATAGRAM_PROBE_UP, DATAGRAM_SILENCE, DATAGRAM_TOKEN, DatagramOffer, Frame,
    Kind, MAX_PAYLOAD, MAX_PORT,
};
use polling::Poller;
use tungstenite::{
    Message, WebSocket,
    client::IntoClientRequest,
    handshake::client::Request,
    http::{HeaderValue, header::AUTHORIZATION},
    protocol::WebSocketConfig,
    stream::MaybeTlsStream,
};

// A WebSocket/TLS read can have a buffered partial frame. Bound that one
// read before waiting on TCP, the local QoS socket and the outbound queue.
const READ_WINDOW: Duration = Duration::from_millis(2);
const CONNECT_WAIT: Duration = Duration::from_secs(5);
const KEEPALIVE: Duration = Duration::from_secs(5);
const QUEUE: usize = 256;
// A stalled consumer can recover on a subsequent key.
const ACTOR_INBOX_DEPTH: usize = 32;
const ACTOR_PICK_DEPTH: usize = 8;

pub(crate) fn port_offset(base: SocketAddrV4, dest: SocketAddrV4) -> Option<u16> {
    if base.ip() != dest.ip() {
        return None;
    }
    dest.port()
        .checked_sub(base.port())
        .filter(|p| *p <= MAX_PORT)
}

/// Where the host's datagram enters a bound guest socket on this runtime.
pub(crate) fn channel_destination(
    config: &crate::NetworkConfig,
    bound: SocketAddrV4,
    offset: u16,
) -> Option<SocketAddrV4> {
    if offset > MAX_PORT || bound.port() != 1000 + offset {
        return None;
    }
    let mut dest = config.local(bound);
    if dest.ip().is_unspecified() {
        dest.set_ip(Ipv4Addr::LOCALHOST);
    }
    Some(dest)
}

#[derive(Clone, Copy)]
struct Hello {
    peer: u32,
    host: Ipv4Addr,
    actor_channel: bool,
    /// The host's offer of the UDP path, if it made one.
    datagram: Option<DatagramOffer>,
}

/// One session's UDP path to the host (docs/live/netcode-options.md, "The
/// datagram path"). Game datagrams take it while the host was heard on it
/// within [`DATAGRAM_SILENCE`]; the WebSocket carries them otherwise, and
/// always carries control, actor and QoS frames.
struct UdpPath {
    socket: UdpSocket,
    token: [u8; DATAGRAM_TOKEN],
    peer: u32,
    heard: Mutex<Option<Instant>>,
    ended: AtomicBool,
}

impl UdpPath {
    /// A socket connected to the offered address; an unspecified IPv4 is
    /// the tunnel URL's host.
    fn open(offer: DatagramOffer, peer: u32, url: &str) -> io::Result<Self> {
        let ip = if offer.ip.is_unspecified() { url_ipv4(url)? } else { offer.ip };
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        socket.connect(SocketAddrV4::new(ip, offer.port))?;
        socket.set_read_timeout(Some(DATAGRAM_PROBE_DOWN))?;
        Ok(Self {
            socket,
            token: offer.token,
            peer,
            heard: Mutex::new(None),
            ended: AtomicBool::new(false),
        })
    }

    fn live(&self, now: Instant) -> bool {
        self.heard
            .lock()
            .unwrap()
            .is_some_and(|heard| now.saturating_duration_since(heard) < DATAGRAM_SILENCE)
    }

    fn send(&self, frame: &Frame) -> io::Result<()> {
        self.socket
            .send(&tunnel::encode_datagram(&self.token, frame))
            .map(drop)
    }
}

/// A host datagram on the UDP path, if it is this session's: its token, its
/// peer, and a game datagram or an empty probe.
fn accept_udp(token: &[u8; DATAGRAM_TOKEN], peer: u32, bytes: &[u8]) -> Option<Frame> {
    let (got, frame) = tunnel::decode_datagram(bytes).ok()?;
    let fits = match frame.kind {
        Kind::Datagram => frame.port <= MAX_PORT && frame.payload.len() <= MAX_PAYLOAD,
        Kind::DatagramProbe => frame.port == 0 && frame.payload.is_empty(),
        _ => false,
    };
    (got == *token && frame.peer == peer && fits).then_some(frame)
}

/// The UDP path's reader and prober: it probes every
/// [`DATAGRAM_PROBE_DOWN`] until the host answers and every
/// [`DATAGRAM_PROBE_UP`] after, and delivers game datagrams as the
/// WebSocket's are delivered.
fn read_udp(path: &UdpPath, shared: &Shared, injector: &UdpSocket) {
    let probe = Frame {
        kind: Kind::DatagramProbe,
        port: 0,
        peer: 0,
        payload: Vec::new(),
    };
    let mut buf = [0; DATAGRAM_MAX + 1];
    let mut next_probe = Instant::now();
    while !path.ended.load(Ordering::Acquire) && !shared.stopping.load(Ordering::Acquire) {
        let now = Instant::now();
        if now >= next_probe {
            let _ = path.send(&probe);
            next_probe = now + if path.live(now) { DATAGRAM_PROBE_UP } else { DATAGRAM_PROBE_DOWN };
        }
        let len = match path.socket.recv(&mut buf) {
            Ok(len) => len,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                        | io::ErrorKind::ConnectionRefused
                        | io::ErrorKind::ConnectionReset
                ) =>
            {
                continue;
            }
            Err(_) => return,
        };
        let Some(frame) = buf.get(..len).filter(|_| len <= DATAGRAM_MAX).and_then(|b| accept_udp(&path.token, path.peer, b))
        else {
            continue;
        };
        *path.heard.lock().unwrap() = Some(Instant::now());
        // QoS replies return through the WebSocket's bridge, never here.
        if frame.kind == Kind::Datagram
            && frame.port != 2
            && let Some(deliver) = &*shared.inject.lock().unwrap()
        {
            deliver(injector, frame.port, &frame.payload);
        }
    }
}

/// The tunnel URL's host as an IPv4 address.
fn url_ipv4(url: &str) -> io::Result<Ipv4Addr> {
    let request = url
        .into_client_request()
        .map_err(|_| invalid("invalid tunnel URL"))?;
    let name = request
        .uri()
        .host()
        .ok_or_else(|| invalid("missing tunnel host"))?
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_owned();
    (name.as_str(), 0)
        .to_socket_addrs()?
        .find_map(|addr| match addr {
            SocketAddr::V4(v4) => Some(*v4.ip()),
            SocketAddr::V6(_) => None,
        })
        .ok_or_else(|| io::Error::other("the tunnel host has no IPv4 address for the datagram path"))
}

/// What a host datagram is injected through: the loopback UDP socket.
pub(crate) type Injector = UdpSocket;

type Inject = Box<dyn Fn(&Injector, u16, &[u8]) + Send + Sync>;

#[derive(Default)]
pub(crate) struct ActorInbox {
    packets: VecDeque<Packet>,
    key_requested: bool,
    /// Upstream pick payloads (machine id, then message) waiting for the
    /// worker to send them as [`Kind::ActorPick`] frames.
    picks: VecDeque<Vec<u8>>,
}

impl ActorInbox {
    pub(crate) fn receive(&mut self, frame: &Frame) {
        if frame.kind != Kind::Actor || frame.port != 0 {
            return;
        }
        if let Ok(packet) = actor_net::decode(&frame.payload) {
            if self.packets.len() == ACTOR_INBOX_DEPTH {
                self.packets.pop_front();
            }
            self.packets.push_back(packet);
        }
    }

    pub(crate) fn drain(&mut self) -> Vec<Packet> {
        self.packets.drain(..).collect()
    }

    /// Queues an upstream pick payload; whether it fit.
    pub(crate) fn queue_pick(&mut self, payload: Vec<u8>) -> bool {
        if !tunnel::actor_pick_fits(&payload) || self.picks.len() >= ACTOR_PICK_DEPTH {
            return false;
        }
        self.picks.push_back(payload);
        true
    }

    /// The payloads to send, oldest first.
    pub(crate) fn take_picks(&mut self) -> Vec<Vec<u8>> {
        self.picks.drain(..).collect()
    }
}

struct Shared {
    hello: Mutex<Hello>,
    inject: Mutex<Option<Inject>>,
    actor: Mutex<Option<ActorInbox>>,
    udp: Mutex<Option<Arc<UdpPath>>>,
    stopping: AtomicBool,
    wake: Arc<Poller>,
    closed: AtomicBool,
}

struct Client {
    out: SyncSender<Frame>,
    shared: Arc<Shared>,
    injector: SocketAddrV4,
    qos_base: SocketAddrV4,
}

impl Drop for Client {
    fn drop(&mut self) {
        self.shared.stop();
    }
}

impl Shared {
    fn stop(&self) {
        self.stopping.store(true, Ordering::Release);
        let _ = self.wake.notify();
    }
}

/// The connection lives until its last handle is dropped, or the host ends it.
#[derive(Clone)]
pub struct TunnelHandle(Arc<Client>);

impl std::fmt::Debug for TunnelHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TunnelHandle")
            .field("host", &self.host_ip())
            .field("peer", &self.peer_id())
            .field("closed", &self.closed())
            .finish()
    }
}

impl TunnelHandle {
    pub fn host_ip(&self) -> Ipv4Addr {
        self.0.shared.hello.lock().unwrap().host
    }

    pub fn peer_id(&self) -> u32 {
        self.0.shared.hello.lock().unwrap().peer
    }

    pub fn closed(&self) -> bool {
        self.0.shared.closed.load(Ordering::Acquire)
            || self.0.shared.stopping.load(Ordering::Acquire)
    }

    /// Loopback base for the existing QoS lookup, including preflight before
    /// the join result reaches the HLE. The responder is at this base + 2.
    pub fn qos_base(&self) -> SocketAddrV4 {
        self.0.qos_base
    }

    pub(crate) fn same_connection(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn injector(&self) -> SocketAddrV4 {
        self.0.injector
    }

    pub(crate) fn on_datagram(&self, inject: Inject) {
        *self.0.shared.inject.lock().unwrap() = Some(inject);
    }

    pub(crate) fn stop(&self) {
        self.0.shared.stop();
    }

    pub(crate) fn drain_actor_packets(&self) -> Vec<Packet> {
        if self.closed() {
            return Vec::new();
        }
        self.0
            .shared
            .actor
            .lock()
            .unwrap()
            .as_mut()
            .map_or_else(Vec::new, ActorInbox::drain)
    }

    /// Whether this connection negotiated the actor channel, so it carries
    /// upstream picks.
    pub(crate) fn actor_negotiated(&self) -> bool {
        !self.closed() && self.0.shared.actor.lock().unwrap().is_some()
    }

    /// Queues one upstream pick (the machine id, then the message) for the
    /// worker; false without the channel, with a malformed payload or with
    /// the queue full.
    pub(crate) fn send_actor_pick(&self, payload: Vec<u8>) -> bool {
        if self.closed() {
            return false;
        }
        let queued = self
            .0
            .shared
            .actor
            .lock()
            .unwrap()
            .as_mut()
            .is_some_and(|inbox| inbox.queue_pick(payload));
        if queued {
            let _ = self.0.shared.wake.notify();
        }
        queued
    }

    pub(crate) fn request_actor_key(&self) -> bool {
        if self.closed() {
            return false;
        }
        let mut actor = self.0.shared.actor.lock().unwrap();
        let Some(inbox) = actor.as_mut() else {
            return false;
        };
        inbox.key_requested = true;
        let _ = self.0.shared.wake.notify();
        true
    }

    pub(crate) fn send(&self, port: u16, payload: &[u8]) -> Result<usize, u32> {
        if self.closed() {
            return Err(10054);
        }
        if port > MAX_PORT {
            return Err(10022);
        }
        if payload.len() > MAX_PAYLOAD {
            return Err(10040); // WSAEMSGSIZE
        }
        let frame = Frame {
            kind: Kind::Datagram,
            port,
            peer: 0,
            payload: payload.to_vec(),
        };
        let udp = self.0.shared.udp.lock().unwrap().clone();
        if let Some(path) = udp
            && path.live(Instant::now())
            && path.send(&frame).is_ok()
        {
            return Ok(payload.len());
        }
        self.0
            .out
            .try_send(frame)
            .map_err(|e| match e {
                TrySendError::Full(_) => 10035u32,      // WSAEWOULDBLOCK
                TrySendError::Disconnected(_) => 10054, // WSAECONNRESET
            })?;
        let _ = self.0.shared.wake.notify();
        Ok(payload.len())
    }
}

/// Opens a connection on the caller's thread. Use the Live join worker, so
/// TCP, TLS and the host's hello never hold up a guest socket call.
pub fn connect_tunnel(url: &str, bearer: &str) -> Result<TunnelHandle, String> {
    connect(url, bearer).map_err(|e| e.to_string())
}

fn connect(url: &str, bearer: &str) -> io::Result<TunnelHandle> {
    let mut socket = open(url, bearer)?;
    let hello = handshake(&mut socket)?;
    let injector = Arc::new(loopback_socket()?);
    let injection_addr = local_addr(&injector)?;
    let qos = QosBridge::new()?;
    let qos_base = qos.base;
    let (out, rx) = sync_channel(QUEUE);
    let shared = Arc::new(Shared {
        hello: Mutex::new(hello),
        inject: Mutex::new(None),
        actor: Mutex::new(None),
        udp: Mutex::new(None),
        stopping: AtomicBool::new(false),
        wake: Arc::new(Poller::new()?),
        closed: AtomicBool::new(false),
    });
    let worker = shared.clone();
    let (url, bearer) = (url.to_owned(), bearer.to_owned());
    std::thread::Builder::new()
        .name("xnet-tunnel".into())
        .spawn(move || {
            let mut qos = qos;
            run_with_retry(
                socket,
                hello,
                || open(&url, &bearer),
                |socket, hello| {
                    *worker.hello.lock().unwrap() = hello;
                    let tcp = tcp(socket)?;
                    tcp.set_read_timeout(Some(READ_WINDOW))?;
                    let wait = SocketWait::new(worker.wake.clone(), Some(tcp), Some(&qos.socket))?;
                    *worker.actor.lock().unwrap() = hello.actor_channel.then(ActorInbox::default);
                    let udp = start_udp(hello, &url, &worker, &injector);
                    let result = run(socket, hello, &worker, &rx, &injector, &mut qos, wait);
                    *worker.actor.lock().unwrap() = None;
                    stop_udp(&worker, udp);
                    result
                },
                || worker.stopping.load(Ordering::Acquire),
            );
            worker.closed.store(true, Ordering::Release);
        })?;
    Ok(TunnelHandle(Arc::new(Client {
        out,
        shared,
        injector: injection_addr,
        qos_base,
    })))
}

type UdpSession = (Arc<UdpPath>, std::thread::JoinHandle<()>);

/// Opens the session's UDP path when the host offered one. A path that
/// cannot open leaves the session on the WebSocket alone.
fn start_udp(hello: Hello, url: &str, shared: &Arc<Shared>, injector: &Arc<UdpSocket>) -> Option<UdpSession> {
    let offer = hello.datagram?;
    let path = match UdpPath::open(offer, hello.peer, url) {
        Ok(path) => Arc::new(path),
        Err(error) => {
            eprintln!("live: tunnel datagram path unavailable, staying on the WebSocket: {error}");
            return None;
        }
    };
    let (reader, worker, injector) = (path.clone(), shared.clone(), injector.clone());
    let thread = std::thread::Builder::new()
        .name("xnet-tunnel-udp".into())
        .spawn(move || read_udp(&reader, &worker, &injector))
        .ok()?;
    *shared.udp.lock().unwrap() = Some(path.clone());
    Some((path, thread))
}

fn stop_udp(shared: &Shared, udp: Option<UdpSession>) {
    *shared.udp.lock().unwrap() = None;
    if let Some((path, thread)) = udp {
        path.ended.store(true, Ordering::Release);
        let _ = thread.join();
    }
}

fn loopback_socket() -> io::Result<UdpSocket> {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    socket.set_nonblocking(true)?;
    Ok(socket)
}

fn local_addr(socket: &UdpSocket) -> io::Result<SocketAddrV4> {
    match socket.local_addr()? {
        SocketAddr::V4(addr) => Ok(addr),
        SocketAddr::V6(_) => Err(io::Error::other("expected IPv4 loopback socket")),
    }
}

fn request(url: &str, bearer: &str) -> io::Result<Request> {
    let mut request = url
        .into_client_request()
        .map_err(|_| invalid("invalid tunnel URL"))?;
    let mut header = HeaderValue::try_from(format!("Bearer {bearer}"))
        .map_err(|_| invalid("invalid tunnel authorization header"))?;
    header.set_sensitive(true);
    request.headers_mut().insert(AUTHORIZATION, header);
    Ok(request)
}

type Ws = WebSocket<MaybeTlsStream<TcpStream>>;

fn open(url: &str, bearer: &str) -> io::Result<Ws> {
    open_with_timeouts(url, bearer, CONNECT_WAIT, CONNECT_WAIT, true)
}

/// Measure only the first application frame on a fresh authenticated upgrade.
pub(crate) fn region_echo(url: &str, bearer: &str) -> Option<u16> {
    use live_proto::matchmaking::REGION_ECHO;
    let mut socket = open_with_timeouts(
        url,
        bearer,
        Duration::from_millis(1000),
        Duration::from_millis(450),
        false,
    )
    .ok()?;
    let started = Instant::now();
    socket.send(Message::Text(REGION_ECHO.into())).ok()?;
    match socket.read().ok()? {
        Message::Text(text) if text.as_str() == REGION_ECHO => {
            Some(crate::qos::round_trip_ms(started.elapsed()))
        }
        _ => None,
    }
}

fn open_with_timeouts(
    url: &str,
    bearer: &str,
    connect_wait: Duration,
    read_wait: Duration,
    actor_channel: bool,
) -> io::Result<Ws> {
    let mut req = request(url, bearer)?;
    if actor_channel {
        req.headers_mut().insert(
            ACTOR_CHANNEL_HEADER,
            HeaderValue::from_static(ACTOR_CHANNEL_OFFER),
        );
    }
    let uri = req.uri();
    let default_port = match uri.scheme_str() {
        Some("ws") => 80,
        Some("wss") => 443,
        _ => return Err(invalid("expected ws or wss tunnel URL")),
    };
    let name = uri.host().ok_or_else(|| invalid("missing tunnel host"))?;
    let name = name.trim_start_matches('[').trim_end_matches(']');
    let addrs = (name, uri.port_u16().unwrap_or(default_port)).to_socket_addrs()?;
    let deadline = Instant::now() + connect_wait;
    let mut result = Err(io::Error::other("tunnel host has no address"));
    for addr in addrs {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        result = TcpStream::connect_timeout(&addr, left);
        if result.is_ok() {
            break;
        }
    }
    let stream = result?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(connect_wait))?;
    stream.set_write_timeout(Some(connect_wait))?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(tunnel::HEADER_LEN + MAX_PAYLOAD))
        .max_frame_size(Some(tunnel::HEADER_LEN + MAX_PAYLOAD));
    // A single upgrade to this URL. A redirect must never receive the bearer.
    let (socket, _) = tungstenite::client_tls_with_config(req, stream, Some(config), None)
        .map_err(|err| match err {
            tungstenite::handshake::HandshakeError::Failure(tungstenite::Error::Http(reply)) => {
                io::Error::other(format!(
                    "dedicated tunnel upgrade returned HTTP {}",
                    reply.status()
                ))
            }
            tungstenite::handshake::HandshakeError::Failure(tungstenite::Error::Io(err)) => err,
            _ => io::Error::other("dedicated tunnel upgrade failed"),
        })?;
    tcp(&socket)?.set_read_timeout(Some(read_wait))?;
    Ok(socket)
}

fn tcp(socket: &Ws) -> io::Result<&TcpStream> {
    match socket.get_ref() {
        MaybeTlsStream::Plain(tcp) => Ok(tcp),
        MaybeTlsStream::Rustls(tls) => Ok(&tls.sock),
        _ => Err(io::Error::other("unsupported tunnel TLS backend")),
    }
}

trait Wire {
    fn send(&mut self, message: Message) -> io::Result<()>;
    fn read(&mut self) -> io::Result<Option<Message>>;
    fn close(&mut self);
    fn read_timeout(&self, _timeout: Duration) -> io::Result<()> {
        Ok(())
    }
}

fn ws_error(err: tungstenite::Error) -> io::Error {
    match err {
        tungstenite::Error::Io(err) => err,
        tungstenite::Error::ConnectionClosed
        | tungstenite::Error::AlreadyClosed
        | tungstenite::Error::Protocol(
            tungstenite::error::ProtocolError::ResetWithoutClosingHandshake,
        ) => io::ErrorKind::UnexpectedEof.into(),
        _ => invalid("invalid WebSocket message"),
    }
}

impl Wire for Ws {
    fn read_timeout(&self, timeout: Duration) -> io::Result<()> {
        tcp(self)?.set_read_timeout(Some(timeout))
    }

    fn send(&mut self, message: Message) -> io::Result<()> {
        WebSocket::send(self, message).map_err(ws_error)
    }

    fn read(&mut self) -> io::Result<Option<Message>> {
        match WebSocket::read(self) {
            Ok(message) => {
                // tungstenite queued the pong / close response during read.
                if matches!(message, Message::Ping(_) | Message::Close(_)) {
                    self.flush().map_err(ws_error)?;
                }
                Ok(Some(message))
            }
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                Ok(None)
            }
            Err(e) => Err(ws_error(e)),
        }
    }

    fn close(&mut self) {
        let _ = WebSocket::close(self, None);
        let _ = self.flush();
    }
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn client_control(kind: Kind) -> Message {
    Message::binary(tunnel::encode(&Frame {
        kind,
        port: 0,
        peer: 0,
        payload: vec![],
    }))
}

fn handshake(socket: &mut impl Wire) -> io::Result<Hello> {
    socket.send(client_control(Kind::Hello))?;
    let until = Instant::now() + CONNECT_WAIT;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        socket.read_timeout(left)?;
        match socket.read()? {
            None | Some(Message::Ping(_) | Message::Pong(_)) => continue,
            Some(Message::Binary(bytes)) => {
                let frame =
                    tunnel::decode(&bytes).map_err(|_| invalid("malformed tunnel hello"))?;
                if frame.kind == Kind::Hello
                    && frame.port == 0
                    && frame.peer != 0
                    && let Some(hello) = parse_hello(frame.peer, &frame.payload)
                {
                    return Ok(hello);
                }
            }
            _ => {}
        }
        return Err(invalid(
            "expected host hello with assigned peer and synthetic IPv4",
        ));
    }
}

/// The host's hello payload: `10.77.x.y`, then the actor channel's
/// version if negotiated, then the UDP path's offer if made.
fn parse_hello(peer: u32, payload: &[u8]) -> Option<Hello> {
    let [10, 77, x, y, rest @ ..] = payload else {
        return None;
    };
    let (actor_channel, rest) = match rest {
        [ACTOR_CHANNEL_VERSION, rest @ ..] => (true, rest),
        rest => (false, rest),
    };
    let datagram = match rest {
        [] => None,
        offer => Some(DatagramOffer::decode(offer)?),
    };
    Some(Hello {
        peer,
        host: Ipv4Addr::new(10, 77, *x, *y),
        actor_channel,
        datagram,
    })
}

enum Incoming {
    Datagram(Frame),
    Actor(Frame),
    Bye,
    Control,
}

fn incoming(hello: Hello, message: Message) -> io::Result<Incoming> {
    match message {
        Message::Binary(bytes) => {
            let frame = tunnel::decode(&bytes).map_err(|_| invalid("malformed tunnel frame"))?;
            if frame.peer != hello.peer {
                return Err(invalid("tunnel peer mismatch"));
            }
            match frame.kind {
                Kind::Datagram => Ok(Incoming::Datagram(frame)),
                Kind::Actor if hello.actor_channel => Ok(Incoming::Actor(frame)),
                Kind::Actor => Ok(Incoming::Control),
                Kind::Bye if frame.port == 0 && frame.payload.is_empty() => Ok(Incoming::Bye),
                _ => Err(invalid("unexpected tunnel control frame")),
            }
        }
        Message::Close(None) => Err(io::ErrorKind::UnexpectedEof.into()),
        Message::Close(Some(reason)) => match u16::from(reason.code) {
            1001 | 1011 | 1012 | 1013 => Err(io::ErrorKind::ConnectionAborted.into()),
            _ => Ok(Incoming::Bye),
        },
        Message::Ping(_) | Message::Pong(_) => Ok(Incoming::Control),
        _ => Err(invalid("expected binary tunnel frame")),
    }
}

fn run_with_retry<W: Wire>(
    mut socket: W,
    hello: Hello,
    open: impl FnOnce() -> io::Result<W>,
    mut session: impl FnMut(&mut W, Hello) -> io::Result<()>,
    stopping: impl Fn() -> bool,
) {
    if let Err(e) = session(&mut socket, hello)
        && e.kind() != io::ErrorKind::InvalidData
        && !stopping()
    {
        drop(socket);
        if let Ok(mut fresh) = open()
            && let Ok(next) = handshake(&mut fresh)
            && next.host == hello.host
        {
            let _ = session(&mut fresh, next);
        }
    }
}

struct Keepalive {
    next_ping: Instant,
    last_seen: Instant,
}

impl Keepalive {
    fn new(now: Instant) -> Self {
        Self {
            next_ping: now + KEEPALIVE,
            last_seen: now,
        }
    }

    fn heard(&mut self, now: Instant) {
        self.last_seen = now;
    }

    fn tick(&mut self, socket: &mut impl Wire, now: Instant) -> io::Result<()> {
        if now.duration_since(self.last_seen) >= KEEPALIVE * 3 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if now >= self.next_ping {
            socket.send(Message::Ping(Default::default()))?;
            self.next_ping = now + KEEPALIVE;
        }
        Ok(())
    }
}

fn run(
    socket: &mut impl Wire,
    hello: Hello,
    shared: &Shared,
    out: &Receiver<Frame>,
    injector: &UdpSocket,
    qos: &mut QosBridge,
    mut wait: SocketWait,
) -> io::Result<()> {
    let mut keepalive = Keepalive::new(Instant::now());
    while !shared.stopping.load(Ordering::Acquire) {
        // Bound each turn so continuous game traffic cannot starve receives.
        let mut sent = 0;
        for frame in out.try_iter().take(32) {
            sent += 1;
            socket.send(Message::binary(tunnel::encode(&frame)))?;
        }
        let key_requested = shared
            .actor
            .lock()
            .unwrap()
            .as_mut()
            .is_some_and(|inbox| std::mem::take(&mut inbox.key_requested));
        if key_requested {
            socket.send(client_control(Kind::ActorKeyRequest))?;
        }
        let picks = shared
            .actor
            .lock()
            .unwrap()
            .as_mut()
            .map_or_else(Vec::new, ActorInbox::take_picks);
        for payload in picks {
            socket.send(Message::binary(tunnel::encode(&Frame {
                kind: Kind::ActorPick,
                port: 0,
                peer: 0,
                payload,
            })))?;
        }
        qos.poll(socket)?;
        keepalive.tick(socket, Instant::now())?;
        if let Some(msg) = socket.read()? {
            keepalive.heard(Instant::now());
            match incoming(hello, msg)? {
                Incoming::Control => {}
                Incoming::Bye => {
                    socket.close();
                    return Ok(());
                }
                Incoming::Actor(frame) => {
                    if let Some(inbox) = shared.actor.lock().unwrap().as_mut() {
                        inbox.receive(&frame);
                    }
                }
                Incoming::Datagram(f) => {
                    if f.port == 2 && qos.reply(&f.payload) {
                        continue;
                    }
                    if let Some(deliver) = &*shared.inject.lock().unwrap() {
                        deliver(injector, f.port, &f.payload);
                    }
                }
            }
        } else if sent < 32 {
            let deadline = keepalive.next_ping.min(keepalive.last_seen + KEEPALIVE * 3);
            wait.wait(Some(deadline.saturating_duration_since(Instant::now())))?;
        }
    }
    let result = socket.send(client_control(Kind::Bye));
    socket.close();
    result
}

// The existing title QoS lookup uses an ephemeral UDP socket for each probe.
// Forward its known request on +2; concurrent replies return to the probe
// with the matching nonce, even when replies arrive out of order.
struct QosBridge {
    socket: UdpSocket,
    base: SocketAddrV4,
    pending: HashMap<[u8; 8], (SocketAddr, Instant)>,
}

impl QosBridge {
    fn new() -> io::Result<Self> {
        let socket = loopback_socket()?;
        let mut base = local_addr(&socket)?;
        base.set_port(
            base.port()
                .checked_sub(2)
                .ok_or_else(|| invalid("invalid local QoS port"))?,
        );
        Ok(Self {
            socket,
            base,
            pending: HashMap::new(),
        })
    }

    fn poll(&mut self, wire: &mut impl Wire) -> io::Result<()> {
        // One byte past the valid size detects an oversized request.
        let mut buf = [0; crate::qos::LOOKUP_REQUEST_LEN + 1];
        match self.socket.recv_from(&mut buf) {
            Ok((len, addr)) if addr.ip().is_loopback() => {
                if let Some(lookup) = crate::qos::decode_lookup(&buf[..len]) {
                    self.pending.retain(|_, (_, at)| at.elapsed() < CONNECT_WAIT);
                    if self.pending.len() < 64 {
                        self.pending.insert(lookup.nonce, (addr, Instant::now()));
                        wire.send(Message::binary(tunnel::encode(&Frame {
                            kind: Kind::Datagram,
                            port: 2,
                            peer: 0,
                            payload: buf[..len].to_vec(),
                        })))?;
                    }
                }
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e),
        }
        Ok(())
    }

    fn reply(&mut self, payload: &[u8]) -> bool {
        let Some(nonce) = crate::qos::reply_nonce(payload) else {
            return false;
        };
        if let Some((addr, at)) = self.pending.remove(&nonce) {
            if at.elapsed() < CONNECT_WAIT {
                let _ = self.socket.send_to(payload, addr);
            }
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests;
