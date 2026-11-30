//! The dedicated host's side of the Live datagram tunnel.
//!
//! Inject inbound packets through a local UDP bridge so Winsock's
//! native wait, receive timeouts and per-channel UDP buffering still apply.

use super::{
    Network, Op, Result as WsaResult, Socket, endpoint, lock, put_word, read, sockaddr, word,
    writable,
};
use crate::{host, qos, socket_wait::SocketWait, traffic};
use actor_net::{Packet, Record, WireError, budget::TICKS_PER_SECOND};
use live_proto::{
    Xuid,
    tunnel::{
        ACTOR_CHANNEL_HEADER, ACTOR_CHANNEL_OFFER, ACTOR_CHANNEL_VERSION, ACTOR_PICK_MACHINE,
        DATAGRAM_MAX, DATAGRAM_SILENCE, DATAGRAM_TOKEN, DatagramOffer, Frame, Kind, actor_pick_fits, datagram_token,
        decode, decode_datagram, encode, encode_datagram,
    },
};
use polling::Poller;
use runtime::Runtime;
use std::{
    collections::BTreeMap,
    io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket},
    sync::{
        Arc, Mutex, OnceLock, TryLockError,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread,
    time::Duration,
};
use timeline::host_clock::Instant;
use tungstenite::{
    Message, WebSocket, accept_hdr_with_config,
    handshake::server::{ErrorResponse, Request, Response},
    protocol::WebSocketConfig,
};

const MAX_PEERS: usize = 16;
const MAX_PAYLOAD: usize = 1264;
const MAX_PORT: u16 = 6;
const QOS_PORT: u16 = 2;
const WIRE_HEADER: usize = 8;
const BRIDGE_HEADER: usize = 4;
const OUTBOX_DEPTH: usize = 64;
const SEND_BURST: usize = 16;
const RATE_PER_SECOND: u128 = 240;
const RATE_BURST: u128 = 64;
// Bound one read of a partially buffered WebSocket frame. An empty read
// parks the worker on the socket and its outgoing queue until the next ping.
const READ_WINDOW: Duration = Duration::from_millis(4);
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
const PING_INTERVAL: Duration = Duration::from_secs(5);
const PONG_TIMEOUT: Duration = Duration::from_secs(15);
const HOST_IP: Ipv4Addr = Ipv4Addr::new(10, 77, 0, 1);

const MSG_PEEK: i32 = 2;
#[cfg(target_vendor = "apple")]
const MSG_DONTWAIT: i32 = 0x80;
#[cfg(not(target_vendor = "apple"))]
const MSG_DONTWAIT: i32 = 0x40;

fn peer_ip(id: u32) -> Ipv4Addr {
    let [high, low] = (id as u16).to_be_bytes();
    Ipv4Addr::new(10, 77, high, low)
}

fn address_id(ip: Ipv4Addr) -> Option<u32> {
    let [first, second, high, low] = ip.octets();
    (first == 10 && second == 77).then(|| u16::from_be_bytes([high, low]).into())
}

fn game_offset(port: u16) -> Option<u16> {
    port.checked_sub(1000).filter(|offset| *offset <= MAX_PORT)
}

fn channel_offset(port: u16, base: u16) -> Option<u16> {
    game_offset(port).or_else(|| port.checked_sub(base).filter(|offset| *offset <= MAX_PORT))
}

fn datagram_fits(port: u16, size: usize) -> bool {
    port <= MAX_PORT && size <= MAX_PAYLOAD
}

struct Rate {
    credit: u128,
    last: Instant,
}

impl Rate {
    const TOKEN: u128 = 1_000_000_000;

    fn new(now: Instant) -> Self {
        Self {
            credit: RATE_BURST * Self::TOKEN,
            last: now,
        }
    }

    fn take(&mut self, now: Instant) -> bool {
        let earned = now.saturating_duration_since(self.last).as_nanos() * RATE_PER_SECOND;
        self.last = self.last.max(now);
        self.credit = (self.credit + earned).min(RATE_BURST * Self::TOKEN);
        if self.credit < Self::TOKEN {
            return false;
        }
        self.credit -= Self::TOKEN;
        true
    }
}

struct Peer {
    out: SyncSender<Frame>,
    wake: Arc<Poller>,
    rate: Rate,
    actor: Option<ActorPeer>,
    udp: Option<PeerUdp>,
}

/// A peer's UDP path: the token its hello offered, and the source its last
/// valid datagram came from. The WebSocket carries the peer's datagrams
/// until the first one, and again after [`DATAGRAM_SILENCE`].
struct PeerUdp {
    token: [u8; DATAGRAM_TOKEN],
    source: Option<(SocketAddr, Instant)>,
    ingress: Rate,
}

impl PeerUdp {
    fn live(&self, now: Instant) -> Option<SocketAddr> {
        self.source
            .filter(|(_, heard)| now.saturating_duration_since(*heard) < DATAGRAM_SILENCE)
            .map(|(source, _)| source)
    }
}

struct ActorPeer {
    needs_key: bool,
    last_key: Option<u32>,
    /// The machine id this peer's first pick named: the roster players
    /// with it are the peer's, and no other peer may name it.
    machine: Option<[u8; ACTOR_PICK_MACHINE]>,
}

/// An upstream pick message a peer sent: the peer, the machine id it
/// speaks for and the message.
pub type ActorPick = (u32, [u8; ACTOR_PICK_MACHINE], Vec<u8>);

/// The most upstream picks held for the game thread between two ticks.
const PICK_QUEUE: usize = 32;

impl ActorPeer {
    fn key_requested(&self, tick: u32) -> bool {
        self.needs_key
            && self
                .last_key
                .is_none_or(|last| tick.wrapping_sub(last) >= TICKS_PER_SECOND)
    }
}

impl Peer {
    fn send(&mut self, id: u32, port: u16, payload: &[u8], now: Instant, udp: Option<&UdpSocket>) {
        if !self.rate.take(now) {
            return;
        }
        let frame = Frame {
            kind: Kind::Datagram,
            port,
            peer: id,
            payload: payload.to_vec(),
        };
        // QoS replies answer the client's WebSocket bridge; game channels
        // take the UDP path while it is live.
        if port != QOS_PORT
            && let (Some(socket), Some(path)) = (udp, &self.udp)
            && let Some(source) = path.live(now)
            && socket.send_to(&encode_datagram(&path.token, &frame), source).is_ok()
        {
            return;
        }
        self.enqueue(frame);
    }

    fn enqueue(&self, frame: Frame) -> bool {
        // A full queue drops frames, as a busy datagram link would.
        if self.out.try_send(frame).is_err() {
            return false;
        }
        let _ = self.wake.notify();
        true
    }
}

#[derive(Default)]
struct Peers {
    active: BTreeMap<u32, Peer>,
    last_id: u32,
    picks: Vec<ActorPick>,
    /// The host's UDP socket when it offers the datagram path.
    udp: Option<Arc<UdpSocket>>,
}

impl Peers {
    fn register(
        &mut self,
        now: Instant,
        wake: Arc<Poller>,
        actor_channel: bool,
    ) -> Option<(u32, Receiver<Frame>)> {
        let datagram = self.udp.is_some();
        if self.active.len() >= MAX_PEERS || self.last_id >= u32::from(u16::MAX - 1) {
            return None;
        }
        // .0.0 and .0.1 are reserved. Keep a closed peer's address out of
        // circulation for the rest of the lease, including queued packets.
        let id = (self.last_id + 1).max(2);
        self.last_id = id;
        let (out, incoming) = sync_channel(OUTBOX_DEPTH);
        self.active.insert(
            id,
            Peer {
                out,
                wake,
                rate: Rate::new(now),
                actor: actor_channel.then_some(ActorPeer {
                    needs_key: true,
                    last_key: None,
                    machine: None,
                }),
                udp: datagram.then(|| PeerUdp {
                    token: datagram_token(),
                    source: None,
                    ingress: Rate::new(now),
                }),
            },
        );
        Some((id, incoming))
    }

    fn send(&mut self, id: u32, port: u16, payload: &[u8], now: Instant) -> bool {
        let Some(peer) = self.active.get_mut(&id) else {
            return false;
        };
        peer.send(id, port, payload, now, self.udp.as_deref());
        true
    }

    fn broadcast(&mut self, port: u16, payload: &[u8], now: Instant) -> bool {
        for (&id, peer) in &mut self.active {
            peer.send(id, port, payload, now, self.udp.as_deref());
        }
        !self.active.is_empty()
    }

    /// The token peer `id`'s hello offers, when the host has a UDP path.
    fn datagram_token(&self, id: u32) -> Option<[u8; DATAGRAM_TOKEN]> {
        self.active.get(&id)?.udp.as_ref().map(|path| path.token)
    }

    /// A datagram that arrived on the UDP path from `source`: the peer its
    /// token names, if the frame is a well-formed client frame within that
    /// peer's ingress rate. The peer's source moves to `source`, so a NAT
    /// rebinding follows the newest valid datagram.
    fn receive_udp(&mut self, source: SocketAddr, bytes: &[u8], now: Instant) -> Option<(u32, Frame)> {
        let (token, frame) = decode_datagram(bytes).ok()?;
        if !valid_udp_frame(&frame) {
            return None;
        }
        let (&id, path) = self
            .active
            .iter_mut()
            .find_map(|(id, peer)| peer.udp.as_mut().filter(|p| p.token == token).map(|p| (id, p)))?;
        if !path.ingress.take(now) {
            return None;
        }
        path.source = Some((source, now));
        Some((id, frame))
    }

    fn actor_peers(&self, tick: u32) -> Vec<(u32, bool)> {
        self.active
            .iter()
            .filter_map(|(&id, peer)| {
                peer.actor
                    .as_ref()
                    .map(|actor| (id, actor.key_requested(tick)))
            })
            .collect()
    }

    fn request_actor_key(&mut self, id: u32) {
        if let Some(actor) = self.active.get_mut(&id).and_then(|peer| peer.actor.as_mut()) {
            actor.needs_key = true;
        }
    }

    /// Keeps an upstream pick of peer `id` for the game thread. Only a peer
    /// with the actor channel may send one; its first names its machine,
    /// which no other peer may claim and the peer may not change. A full
    /// queue drops the pick, as a busy link would.
    fn receive_pick(&mut self, id: u32, payload: &[u8]) -> bool {
        if !actor_pick_fits(payload) {
            return false;
        }
        let (machine, message) = payload.split_at(ACTOR_PICK_MACHINE);
        let machine: [u8; ACTOR_PICK_MACHINE] = machine.try_into().expect("split at the machine id");
        let taken = self
            .active
            .iter()
            .any(|(&other, peer)| other != id && peer.actor.as_ref().is_some_and(|a| a.machine == Some(machine)));
        let Some(actor) = self.active.get_mut(&id).and_then(|peer| peer.actor.as_mut()) else {
            return false;
        };
        if taken || actor.machine.is_some_and(|bound| bound != machine) {
            return false;
        }
        actor.machine = Some(machine);
        if self.picks.len() >= PICK_QUEUE {
            return false;
        }
        self.picks.push((id, machine, message.to_vec()));
        true
    }

    /// The picks received since the last call, oldest first, for peers
    /// still connected.
    fn take_picks(&mut self) -> Vec<ActorPick> {
        let mut picks = std::mem::take(&mut self.picks);
        picks.retain(|(id, ..)| self.active.contains_key(id));
        picks
    }

    fn send_actor(&mut self, id: u32, packet: &Packet) -> Result<bool, WireError> {
        let Some(peer) = self.active.get_mut(&id) else {
            return Ok(false);
        };
        let Some(actor) = &peer.actor else {
            return Ok(false);
        };
        let key = packet
            .records
            .iter()
            .any(|record| matches!(record, Record::Key { .. }));
        if actor.last_key.is_none() && !key {
            return Ok(false);
        }
        let sent = peer.enqueue(control(Kind::Actor, id, actor_net::encode(packet)?));
        if key && let Some(actor) = &mut peer.actor {
            actor.needs_key = !sent;
            if sent {
                actor.last_key = Some(packet.tick);
            }
        }
        Ok(sent)
    }

    fn source(&self, id: u32, base: u16, port: u16) -> Option<SocketAddrV4> {
        if port > MAX_PORT || !self.active.contains_key(&id) {
            return None;
        }
        Some(SocketAddrV4::new(peer_ip(id), base.checked_add(port)?))
    }

    fn contains_ip(&self, ip: Ipv4Addr) -> bool {
        address_id(ip).is_some_and(|id| self.active.contains_key(&id))
    }

    fn remove(&mut self, id: u32) {
        self.active.remove(&id);
    }
}

#[derive(Default)]
struct Channel {
    reader: Mutex<()>,
    // The OS sees the local bridge as the connected peer. XNet sees this one.
    destination: Mutex<Option<SocketAddrV4>>,
}

struct TunnelHost {
    address: SocketAddrV4,
    bridge: UdpSocket,
    bridge_address: SocketAddrV4,
    peers: Mutex<Peers>,
    channels: Mutex<BTreeMap<u32, Arc<Channel>>>,
    listeners: qos::Listeners,
    pings: qos::Pings,
    asked: qos::Asked,
    version: qos::Version,
    /// The address each hello offers for the UDP path; unspecified IPv4
    /// means the host of the client's tunnel URL.
    datagram: Option<SocketAddrV4>,
}

/// Where the host's UDP path listens, and what it advertises.
struct DatagramBind {
    listen: String,
    public: Option<SocketAddrV4>,
}

impl DatagramBind {
    /// `H2_TUNNEL_UDP_LISTEN` and `H2_TUNNEL_UDP_PUBLIC`
    /// (docs/runtime/switches.md).
    fn from_env() -> Option<Self> {
        let listen = std::env::var("H2_TUNNEL_UDP_LISTEN").ok()?;
        let public = std::env::var("H2_TUNNEL_UDP_PUBLIC").ok().map(|p| {
            p.parse()
                .unwrap_or_else(|_| panic!("H2_TUNNEL_UDP_PUBLIC is not an IPv4 address and port: {p}"))
        });
        Some(Self { listen, public })
    }
}

impl TunnelHost {
    fn start(network: &Network, bind: &str, datagram: Option<DatagramBind>) -> io::Result<Arc<Self>> {
        let address = network.config.address;
        if address_id(*address.ip()).is_some() || !(1..=65529).contains(&address.port()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid XNet tunnel base",
            ));
        }
        let listener = TcpListener::bind(bind)?;
        let local = listener.local_addr()?;
        // Use the game IP for local delivery so a connected wildcard UDP
        // socket keeps receiving on the same interface as an unconnected one.
        let bridge = UdpSocket::bind((*address.ip(), 0))?;
        bridge.set_nonblocking(true)?;
        let SocketAddr::V4(bridge_address) = bridge.local_addr()? else {
            unreachable!("the bridge binds an IPv4 socket");
        };
        let udp = datagram
            .map(|d| -> io::Result<_> {
                let socket = UdpSocket::bind(&d.listen)?;
                let SocketAddr::V4(local) = socket.local_addr()? else {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "the UDP path is IPv4"));
                };
                Ok((Arc::new(socket), d.public.unwrap_or(local)))
            })
            .transpose()?;
        let peers = Peers {
            udp: udp.as_ref().map(|(socket, _)| socket.clone()),
            ..Peers::default()
        };
        let tunnel = Arc::new(Self {
            address,
            bridge,
            bridge_address,
            peers: Mutex::new(peers),
            channels: Mutex::default(),
            listeners: network.listeners.clone(),
            pings: network.pings.clone(),
            asked: network.asked.clone(),
            version: network.version.clone(),
            datagram: udp.as_ref().map(|(_, public)| *public),
        });
        let worker = tunnel.clone();
        thread::Builder::new()
            .name("h2-tunnel-listener".into())
            .spawn(move || worker.listen(listener))?;
        eprintln!("live: host tunnel listening on {local}");
        if let Some((socket, public)) = udp {
            let worker = tunnel.clone();
            thread::Builder::new()
                .name("h2-tunnel-udp".into())
                .spawn(move || worker.listen_udp(&socket))?;
            eprintln!("live: host tunnel datagram path on {public}");
        }
        Ok(tunnel)
    }

    /// The UDP path's one reader: every datagram names its peer by token.
    /// Probes are echoed to their source; game datagrams go to the bridge
    /// as the WebSocket's do.
    fn listen_udp(&self, socket: &UdpSocket) {
        let mut buf = [0; DATAGRAM_MAX + 1];
        loop {
            let (len, source) = match socket.recv_from(&mut buf) {
                Ok(got) => got,
                Err(error)
                    if matches!(error.kind(), io::ErrorKind::Interrupted | io::ErrorKind::ConnectionReset) =>
                {
                    continue;
                }
                Err(error) => {
                    eprintln!("live: host tunnel datagram path ended: {error}");
                    return;
                }
            };
            if len > DATAGRAM_MAX {
                continue;
            }
            let Some((id, frame)) = lock(&self.peers).receive_udp(source, &buf[..len], Instant::now()) else {
                continue;
            };
            match frame.kind {
                Kind::DatagramProbe => {
                    let token = lock(&self.peers).datagram_token(id);
                    if let Some(token) = token {
                        let echo = control(Kind::DatagramProbe, id, Vec::new());
                        let _ = socket.send_to(&encode_datagram(&token, &echo), source);
                    }
                }
                Kind::Datagram => self.deliver(id, &frame),
                _ => unreachable!("valid_udp_frame passes datagrams and probes only"),
            }
        }
    }

    fn listen(self: Arc<Self>, listener: TcpListener) {
        let mut connections: Vec<thread::JoinHandle<()>> = Vec::new();
        for stream in listener.incoming() {
            let stream = match stream {
                Ok(stream) => stream,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    eprintln!("live: host tunnel accept failed: {error}");
                    break;
                }
            };
            connections.retain(|connection| !connection.is_finished());
            if connections.len() >= MAX_PEERS {
                continue;
            }
            let tunnel = self.clone();
            match thread::Builder::new()
                .name("h2-tunnel-peer".into())
                .spawn(move || {
                    if let Err(error) = tunnel.serve(stream) {
                        eprintln!("live: host tunnel connection ended: {error}");
                    }
                }) {
                Ok(thread) => connections.push(thread),
                Err(error) => eprintln!("live: host tunnel could not start connection: {error}"),
            }
        }
    }

    fn serve(&self, stream: TcpStream) -> Result<(), Box<dyn std::error::Error>> {
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(HELLO_TIMEOUT))?;
        stream.set_write_timeout(Some(Duration::from_secs(1)))?;
        let limit = Some(WIRE_HEADER + MAX_PAYLOAD);
        let config = WebSocketConfig::default()
            .read_buffer_size(4096)
            .write_buffer_size(0)
            .max_write_buffer_size(4096)
            .max_frame_size(limit)
            .max_message_size(limit);
        use live_proto::matchmaking::{PACK_ECHO_PATH, REGION_ECHO};
        let mut xuid = None;
        let mut echo = false;
        let mut actor_channel = false;
        #[allow(clippy::result_large_err)]
        let on_request = |request: &Request, mut response: Response| -> Result<_, ErrorResponse> {
            if request.headers().contains_key("origin") {
                return Err(tungstenite::http::Response::builder()
                    .status(403)
                    .body(Some("private host tunnel".into()))
                    .expect("static response"));
            }
            if request.uri().path() == PACK_ECHO_PATH {
                echo = true;
                if request
                    .headers()
                    .get("sec-websocket-protocol")
                    .and_then(|h| h.to_str().ok())
                    == Some(REGION_ECHO)
                {
                    response
                        .headers_mut()
                        .insert("sec-websocket-protocol", REGION_ECHO.parse().unwrap());
                }
                return Ok(response);
            }
            actor_channel = request
                .headers()
                .get(ACTOR_CHANNEL_HEADER)
                .is_some_and(|offer| offer == ACTOR_CHANNEL_OFFER);
            xuid = request
                .headers()
                .get("x-h2-tunnel-peer")
                .and_then(|header| header.to_str().ok())
                .and_then(|value| Xuid::parse(value).ok());
            Ok(response)
        };
        let mut ws = accept_hdr_with_config(stream, on_request, Some(config))
            .map_err(|error| error.to_string())?;
        if echo {
            ws.get_mut().set_read_timeout(Some(Duration::from_secs(1)))?;
            if let Message::Text(text) = ws.read()?
                && text.as_str() == REGION_ECHO
            {
                ws.send(Message::Text(text))?;
            }
            return Ok(());
        }
        wait_for_hello(&mut ws)?;
        ws.get_ref().set_read_timeout(Some(READ_WINDOW))?;
        let wake = Arc::new(Poller::new()?);
        let wait = SocketWait::new(wake.clone(), Some(ws.get_ref()), None)?;
        let (id, out) = lock(&self.peers)
            .register(Instant::now(), wake, actor_channel)
            .ok_or("host tunnel is full")?;
        let peer = ConnectedPeer {
            tunnel: self,
            id,
            xuid,
        };
        eprintln!(
            "live: host tunnel joined peer {id} ({}, xuid {peer})",
            peer_ip(id)
        );
        let token = lock(&self.peers).datagram_token(id);
        let offer = self.datagram.zip(token).map(|(at, token)| DatagramOffer {
            ip: *at.ip(),
            port: at.port(),
            token,
        });
        write_frame(&mut ws, &hello(id, actor_channel, offer))?;
        self.exchange(&mut ws, id, out, wait)
    }

    fn exchange(
        &self,
        ws: &mut WebSocket<TcpStream>,
        id: u32,
        out: Receiver<Frame>,
        mut wait: SocketWait,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut ingress = Rate::new(Instant::now());
        let mut last_ping = Instant::now();
        let mut last_pong = last_ping;
        loop {
            let now = Instant::now();
            if now.duration_since(last_pong) >= PONG_TIMEOUT {
                return Err("tunnel pong timed out".into());
            }
            if now.duration_since(last_ping) >= PING_INTERVAL {
                ws.send(Message::Ping(Default::default()))?;
                last_ping = now;
            }
            let mut sent = 0;
            for frame in out.try_iter().take(SEND_BURST) {
                sent += 1;
                write_frame(ws, &frame)?;
            }
            match ws.read() {
                Ok(Message::Binary(bytes)) => {
                    let frame = decode(&bytes).map_err(|_| "invalid client tunnel frame")?;
                    if !valid_client_frame(&frame) {
                        return Err("invalid client tunnel frame".into());
                    }
                    match frame.kind {
                        Kind::Datagram if ingress.take(Instant::now()) => {
                            self.deliver(id, &frame);
                        }
                        Kind::Datagram => {}
                        Kind::ActorKeyRequest if ingress.take(Instant::now()) => {
                            lock(&self.peers).request_actor_key(id);
                        }
                        Kind::ActorKeyRequest => {}
                        Kind::ActorPick if ingress.take(Instant::now()) => {
                            lock(&self.peers).receive_pick(id, &frame.payload);
                        }
                        Kind::ActorPick => {}
                        Kind::Bye => {
                            lock(&self.peers).remove(id);
                            write_frame(ws, &control(Kind::Bye, id, Vec::new()))?;
                            let _ = ws.close(None);
                            return Ok(());
                        }
                        Kind::Hello => return Err("duplicate client tunnel hello".into()),
                        Kind::DatagramProbe => return Err("a datagram probe on the WebSocket".into()),
                        Kind::Actor => return Err("unexpected client actor packet".into()),
                    }
                }
                Ok(Message::Pong(_)) => last_pong = Instant::now(),
                Ok(Message::Ping(_)) => ws.flush()?,
                Ok(Message::Close(_)) => {
                    lock(&self.peers).remove(id);
                    let _ = ws.flush();
                    return Ok(());
                }
                Ok(_) => return Err("expected a binary tunnel frame".into()),
                Err(error) if pending(&error) => {
                    if sent < SEND_BURST {
                        let deadline = (last_ping + PING_INTERVAL).min(last_pong + PONG_TIMEOUT);
                        wait.wait(Some(deadline.saturating_duration_since(Instant::now())))?;
                    }
                }
                Err(tungstenite::Error::ConnectionClosed) => return Ok(()),
                Err(error) => return Err(error.into()),
            }
        }
    }

    fn deliver(&self, id: u32, frame: &Frame) {
        if frame.port == QOS_PORT
            && let Some(reply) = self.qos_reply(peer_ip(id), &frame.payload)
        {
            if let Some(payload) = reply {
                lock(&self.peers).send(id, QOS_PORT, &payload, Instant::now());
            }
            return;
        }

        // This tag lives only on the local UDP bridge. It identifies a
        // pending datagram even if its tunnel has closed before the game reads.
        let mut bytes = [0; BRIDGE_HEADER + MAX_PAYLOAD];
        bytes[..BRIDGE_HEADER].copy_from_slice(&id.to_le_bytes());
        let len = BRIDGE_HEADER + frame.payload.len();
        bytes[BRIDGE_HEADER..len].copy_from_slice(&frame.payload);
        let to = SocketAddrV4::new(*self.address.ip(), self.address.port() + frame.port);
        let _ = self.bridge.send_to(&bytes[..len], to);
    }

    /// Preserve the existing QoS response and key selection on port +2, with
    /// the same synthetic address as the peer's game channels.
    fn qos_reply(&self, ip: Ipv4Addr, input: &[u8]) -> Option<Option<Vec<u8>>> {
        if let Some(pong) = qos::answer_ping(input, ip, &self.pings) {
            return Some(Some(pong.to_vec()));
        }
        let lookup = qos::decode_lookup(input)?;
        Some(qos::answer_lookup(
            &self.listeners,
            &self.asked,
            ip,
            &lookup,
            self.version.get(),
        ))
    }

    fn recv_udp(
        &self,
        socket: &Socket,
        channel: &Channel,
        offset: u16,
        data: &mut [u8],
        flags: i32,
    ) -> io::Result<(usize, SocketAddrV4, usize)> {
        receive_with_bridge(
            self.bridge_address,
            data,
            flags,
            |data, flags| socket.host.recv(data, flags),
            |id| {
                let expected = *lock(&channel.destination);
                lock(&self.peers)
                    .source(id, self.address.port(), offset)
                    .filter(|source| expected.is_none_or(|to| to.ip() == source.ip()))
            },
        )
    }

    fn channel(&self, id: u32) -> Arc<Channel> {
        lock(&self.channels).entry(id).or_default().clone()
    }

    fn destination(&self, id: u32) -> Option<SocketAddrV4> {
        let channel = lock(&self.channels).get(&id)?.clone();
        
        *lock(&channel.destination)
    }

    fn reap_addresses(&self, network: &Network) {
        let mut state = lock(&network.state);
        let peers = lock(&self.peers);
        let keep = |ip: Ipv4Addr| address_id(ip).is_none() || peers.contains_ip(ip);
        state
            .peers
            .retain(|_, peer| endpoint(&peer.xna).is_ok_and(|address| keep(*address.ip())));
        state
            .traffic
            .retain(|(ip, _, _)| keep(Ipv4Addr::from(ip.to_le_bytes())));
    }
}

fn receive_with_bridge(
    bridge: SocketAddrV4,
    data: &mut [u8],
    mut flags: i32,
    mut read: impl FnMut(&mut [u8], i32) -> io::Result<(usize, SocketAddrV4)>,
    mut source: impl FnMut(u32) -> Option<SocketAddrV4>,
) -> io::Result<(usize, SocketAddrV4, usize)> {
    loop {
        let (len, from) = read(data, flags)?;
        if from != bridge {
            return Ok((len, from, 0));
        }
        if len >= BRIDGE_HEADER {
            let id = u32::from_le_bytes(data[..BRIDGE_HEADER].try_into().unwrap());
            if let Some(address) = source(id) {
                return Ok((len - BRIDGE_HEADER, address, BRIDGE_HEADER));
            }
        }
        if flags & MSG_PEEK != 0 {
            // The caller holds the channel's read lock. Discard the stale
            // packet and keep the next live datagram intact for a peek.
            read(data, (flags & !MSG_PEEK) | MSG_DONTWAIT)?;
        }
        // A stale packet may have woken select. Avoid blocking again if
        // the socket has no live datagram behind it.
        flags |= MSG_DONTWAIT;
    }
}

struct ConnectedPeer<'a> {
    tunnel: &'a TunnelHost,
    id: u32,
    xuid: Option<Xuid>,
}

impl std::fmt::Display for ConnectedPeer<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.xuid {
            Some(xuid) => write!(f, "{xuid}"),
            None => f.write_str("unknown"),
        }
    }
}

impl Drop for ConnectedPeer<'_> {
    fn drop(&mut self) {
        lock(&self.tunnel.peers).remove(self.id);
        let ip = peer_ip(self.id);
        lock(&self.tunnel.pings).remove(&ip);
        lock(&self.tunnel.asked).remove(&ip);
        eprintln!(
            "live: host tunnel left peer {} ({ip}, xuid {self})",
            self.id
        );
    }
}

fn control(kind: Kind, peer: u32, payload: Vec<u8>) -> Frame {
    Frame {
        kind,
        port: 0,
        peer,
        payload,
    }
}

/// The host's hello: the host's synthetic IPv4, the actor channel's
/// version when negotiated, then the UDP path's offer when the host has one.
fn hello(peer: u32, actor_channel: bool, datagram: Option<DatagramOffer>) -> Frame {
    let mut payload = HOST_IP.octets().to_vec();
    if actor_channel {
        payload.push(ACTOR_CHANNEL_VERSION);
    }
    if let Some(offer) = datagram {
        payload.extend_from_slice(&offer.encode());
    }
    control(Kind::Hello, peer, payload)
}

/// A client frame on the UDP path: a game datagram or an empty probe, peer 0.
fn valid_udp_frame(frame: &Frame) -> bool {
    frame.peer == 0
        && match frame.kind {
            Kind::Datagram => datagram_fits(frame.port, frame.payload.len()),
            Kind::DatagramProbe => frame.port == 0 && frame.payload.is_empty(),
            _ => false,
        }
}

fn valid_client_frame(frame: &Frame) -> bool {
    frame.peer == 0
        && match frame.kind {
            Kind::Datagram => datagram_fits(frame.port, frame.payload.len()),
            Kind::Hello | Kind::Bye | Kind::ActorKeyRequest => {
                frame.port == 0 && frame.payload.is_empty()
            }
            Kind::ActorPick => frame.port == 0 && actor_pick_fits(&frame.payload),
            Kind::Actor | Kind::DatagramProbe => false,
        }
}

fn wait_for_hello(ws: &mut WebSocket<TcpStream>) -> Result<(), Box<dyn std::error::Error>> {
    let deadline = Instant::now() + HELLO_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("client tunnel hello timed out".into());
        }
        ws.get_ref().set_read_timeout(Some(remaining))?;
        match ws.read() {
            Ok(Message::Binary(bytes)) => {
                let frame = decode(&bytes).map_err(|_| "invalid client tunnel hello")?;
                if matches!(frame.kind, Kind::Hello) && valid_client_frame(&frame) {
                    return Ok(());
                }
                return Err("expected client tunnel hello".into());
            }
            Ok(Message::Ping(_)) => ws.flush()?,
            Ok(Message::Pong(_)) => {}
            Ok(_) => return Err("expected client tunnel hello".into()),
            Err(error) if pending(&error) => {}
            Err(error) => return Err(error.into()),
        }
    }
}

fn write_frame(
    ws: &mut WebSocket<TcpStream>,
    frame: &Frame,
) -> Result<(), Box<dyn std::error::Error>> {
    ws.send(Message::binary(encode(frame))).map_err(Into::into)
}

fn pending(error: &tungstenite::Error) -> bool {
    matches!(error, tungstenite::Error::Io(error)
        if matches!(error.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock))
}

// A dedicated process owns one XNet configuration and one lease. Initialize
// lazily at the first XNet call and keep the listener for the lease's lifetime.
static HOST: OnceLock<Option<Arc<TunnelHost>>> = OnceLock::new();

fn enabled(network: &Network) -> Option<&'static TunnelHost> {
    let tunnel = HOST.get_or_init(|| {
        let bind = std::env::var("H2_TUNNEL_LISTEN").ok()?;
        match TunnelHost::start(network, &bind, DatagramBind::from_env()) {
            Ok(tunnel) => Some(tunnel),
            Err(error) => {
                eprintln!("live: cannot start host tunnel at {bind}: {error}");
                None
            }
        }
    });
    tunnel
        .as_deref()
        .filter(|tunnel| tunnel.address == network.config.address)
}

impl crate::Hle {
    fn actor_host_tunnel(&self) -> Option<&'static TunnelHost> {
        HOST.get()?
            .as_deref()
            .filter(|tunnel| tunnel.address == self.network.config.address)
    }

    /// Actor-capable tunnel peer IDs and whether each needs a key at this tick.
    /// IDs are unique to a connection within the lease.
    pub fn actor_tunnel_peers(&self, tick: u32) -> Vec<(u32, bool)> {
        self.actor_host_tunnel()
            .map_or_else(Vec::new, |tunnel| lock(&tunnel.peers).actor_peers(tick))
    }

    /// The upstream picks the actor-capable peers sent since the last
    /// call: the peer, the machine id it speaks for and the message. A
    /// peer's first pick binds its machine id; one for another peer's
    /// machine, or a changed one, is dropped.
    pub fn take_actor_tunnel_picks(&self) -> Vec<ActorPick> {
        self.actor_host_tunnel()
            .map_or_else(Vec::new, |tunnel| lock(&tunnel.peers).take_picks())
    }

    /// Queue an actor packet for one peer. A missing peer or a full queue
    /// returns false. The scheduler charges the encoded payload separately.
    pub fn send_actor_tunnel_packet(&self, peer: u32, packet: &Packet) -> Result<bool, WireError> {
        let Some(tunnel) = self.actor_host_tunnel() else {
            return Ok(false);
        };
        lock(&tunnel.peers).send_actor(peer, packet)
    }
}

/// One Winsock dispatch hook. Operations that need no tunnel work continue
/// down XNet's ordinary path, including select's native fd wait.
pub(super) fn dispatch(
    network: &Network,
    op: Op,
    a: &[u32],
    rt: &Runtime,
) -> Option<WsaResult<u32>> {
    let tunnel = enabled(network)?;
    match op {
        Op::Send | Op::SendTo => send(tunnel, network, op, a, rt).transpose(),
        Op::Recv | Op::RecvFrom => recv(tunnel, network, op, a, rt).transpose(),
        Op::Ioctl if a[1] == 0x4004667f => available(tunnel, network, a, rt).transpose(),
        Op::ConnectSocket => connect(tunnel, network, a, rt).transpose(),
        Op::Socket => {
            let state = lock(&network.state);
            lock(&tunnel.channels).retain(|id, _| state.sockets.contains_key(id));
            None
        }
        Op::Close => {
            lock(&tunnel.channels).remove(&a[0]);
            None
        }
        Op::XnToIn | Op::InToXn | Op::ConnectAddress | Op::ConnectStatus => {
            tunnel.reap_addresses(network);
            if op == Op::XnToIn {
                return reject_closed_address(tunnel, a, rt).transpose();
            }
            None
        }
        _ => None,
    }
}

fn reject_closed_address(tunnel: &TunnelHost, a: &[u32], rt: &Runtime) -> WsaResult<Option<u32>> {
    let xna = read(rt, a[0], 36)?.try_into().unwrap();
    let address = endpoint(&xna)?;
    if address_id(*address.ip()).is_some() && !lock(&tunnel.peers).contains_ip(*address.ip()) {
        return Err(10065);
    }
    Ok(None)
}

fn connect(
    tunnel: &TunnelHost,
    network: &Network,
    a: &[u32],
    rt: &Runtime,
) -> WsaResult<Option<u32>> {
    let socket = network.socket(a[0])?;
    if !socket.host.datagram {
        return Ok(None);
    }
    let guest = sockaddr(rt, a[1], a[2])?;
    let target = network.target(guest);
    let peer = address_id(*target.ip());
    let prior = tunnel.destination(a[0]);
    if peer.is_none() && prior.is_none() {
        return Ok(None);
    }
    if let Some(peer) = peer {
        if !lock(&tunnel.peers).active.contains_key(&peer) {
            return Err(10065);
        }
        channel_offset(guest.port(), tunnel.address.port()).ok_or(10049u32)?;
        super::host(socket.host.connect(tunnel.bridge_address))?;
        *lock(&tunnel.channel(a[0]).destination) =
            Some(SocketAddrV4::new(*target.ip(), guest.port()));
    } else {
        super::host(socket.host.connect(target))?;
        *lock(&tunnel.channel(a[0]).destination) = None;
    }
    Ok(Some(0))
}

fn send(
    tunnel: &TunnelHost,
    network: &Network,
    op: Op,
    a: &[u32],
    rt: &Runtime,
) -> WsaResult<Option<u32>> {
    let (ip, port) = if op == Op::SendTo {
        let guest = sockaddr(rt, a[4], a[5])?;
        let ip = if guest.ip().is_broadcast() {
            *guest.ip()
        } else {
            *network.target(guest).ip()
        };
        (ip, guest.port())
    } else if let Some(target) = tunnel.destination(a[0]) {
        (*target.ip(), target.port())
    } else {
        return Ok(None);
    };
    let peer = address_id(ip);
    let broadcast = ip.is_broadcast();
    if peer.is_none() && !broadcast {
        return Ok(None);
    }
    let socket = network.socket(a[0])?;
    if !socket.host.datagram {
        return Ok(None);
    }
    if (a[2] as i32) < 0 {
        return Err(10022);
    }
    if a[3] & !7 != 0 {
        return Err(10045);
    }
    let offset = channel_offset(port, tunnel.address.port());
    if broadcast && (offset.is_none() || a[2] as usize > MAX_PAYLOAD) {
        return Ok(None);
    }
    let offset = offset.ok_or(10049u32)?;
    if !datagram_fits(offset, a[2] as usize) {
        return Err(10040);
    }
    let data = read(rt, a[1], a[2] as usize)?;
    let now = Instant::now();
    if let Some(peer) = peer {
        if !lock(&tunnel.peers).send(peer, offset, &data, now) {
            return Err(10065);
        }
    } else {
        if super::host(socket.host.get_option(host::OptionName::Broadcast))? == 0 {
            return Err(10013);
        }
        if !lock(&tunnel.peers).broadcast(offset, &data, now) {
            return Ok(None);
        }
        for dest in network.config.broadcasts(port) {
            let _ = socket.host.send(&data, Some(dest), a[3] as i32);
        }
    }
    traffic::sent(data.len());
    Ok(Some(data.len() as u32))
}

fn recv(
    tunnel: &TunnelHost,
    network: &Network,
    op: Op,
    a: &[u32],
    rt: &Runtime,
) -> WsaResult<Option<u32>> {
    let socket = network.socket(a[0])?;
    let Some(offset) = bound_offset(&socket) else {
        return Ok(None);
    };
    if (a[2] as i32) < 0 || a[2] > 16 * 1024 * 1024 {
        return Err(10022);
    }
    if a[3] & !3 != 0 {
        return Err(10045);
    }
    writable(rt, a[1], a[2] as usize)?;
    let source = op == Op::RecvFrom && a[4] != 0;
    if source {
        if (word(rt, a[5])? as i32) < 16 {
            return Err(10014);
        }
        writable(rt, a[5], 4)?;
        writable(rt, a[4], 16)?;
    }
    let mut data = traffic::take_buffer();
    let channel = tunnel.channel(a[0]);
    let got = {
        let _read = lock(&channel.reader);
        tunnel.recv_udp(&socket, &channel, offset, &mut data, a[3] as i32)
    };
    let start = got.as_ref().map_or(0, |&(_, _, start)| start);
    let result = network.received(
        got.map(|(n, from, _)| (n, from)),
        &data[start..],
        &socket,
        a,
        rt,
        source,
    );
    traffic::give_buffer(data);
    result.map(Some)
}

fn available(
    tunnel: &TunnelHost,
    network: &Network,
    a: &[u32],
    rt: &Runtime,
) -> WsaResult<Option<u32>> {
    let socket = network.socket(a[0])?;
    let Some(offset) = bound_offset(&socket) else {
        return Ok(None);
    };
    writable(rt, a[2], 4)?;
    let channel = tunnel.channel(a[0]);
    let _read = match channel.reader.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(error)) => error.into_inner(),
        Err(TryLockError::WouldBlock) => {
            put_word(rt, a[2], 0)?;
            return Ok(Some(0));
        }
    };
    let mut data = traffic::take_buffer();
    let size = tunnel.recv_udp(
        &socket,
        &channel,
        offset,
        &mut data,
        MSG_PEEK | MSG_DONTWAIT,
    );
    traffic::give_buffer(data);
    let size = match size {
        Ok((size, _, _)) => size as u32,
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => 0,
        Err(error) => return Err(host::wsa(&error)),
    };
    put_word(rt, a[2], size)?;
    Ok(Some(0))
}

fn bound_offset(socket: &Socket) -> Option<u16> {
    if !socket.host.datagram {
        return None;
    }
    game_offset(lock(&socket.bound).map_or(0, |a| a.port()))
}

#[cfg(test)]
#[path = "tunnel_host/actor_tests.rs"]
mod actor_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::VecDeque, sync::mpsc::TryRecvError};

    const BASE: u16 = 31000;

    fn register(peers: &mut Peers, now: Instant) -> Option<(u32, Receiver<Frame>)> {
        peers.register(now, Arc::new(Poller::new().unwrap()), false)
    }

    #[test]
    fn hello_and_bye_use_the_contract_wire() {
        assert_eq!(
            encode(&hello(0x0102, false, None)),
            [1, 1, 0, 0, 2, 1, 0, 0, 10, 77, 0, 1],
        );
        assert_eq!(
            encode(&control(Kind::Bye, 0x0102, Vec::new())),
            [1, 2, 0, 0, 2, 1, 0, 0],
        );
        assert_eq!(
            encode(&hello(0x0102, true, None)),
            [1, 1, 0, 0, 2, 1, 0, 0, 10, 77, 0, 1, ACTOR_CHANNEL_VERSION],
        );
        let request = control(Kind::ActorKeyRequest, 0, Vec::new());
        assert_eq!(encode(&request), [1, 4, 0, 0, 0, 0, 0, 0]);
        assert!(valid_client_frame(&request));
        assert!(!valid_client_frame(&control(Kind::ActorKeyRequest, 0, vec![1])));
        assert!(!valid_client_frame(&control(Kind::Actor, 0, Vec::new())));
        let pick = control(Kind::ActorPick, 0, vec![2, 0, 0, 0, 0, 9, 3, 0, 1]);
        assert_eq!(encode(&pick), [1, 5, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 9, 3, 0, 1]);
        assert!(valid_client_frame(&pick));
        assert!(!valid_client_frame(&control(Kind::ActorPick, 0, vec![2, 0, 0, 0, 0, 9])));
        assert!(!valid_client_frame(&control(Kind::ActorPick, 3, vec![2, 0, 0, 0, 0, 9, 3])));
        assert!(!valid_client_frame(&control(Kind::ActorPick, 2, vec![2, 0, 0, 0, 0, 9, 3])));

        let client_hello = decode(&[1, 1, 0, 0, 0, 0, 0, 0]).unwrap();
        assert!(matches!(client_hello.kind, Kind::Hello));
        assert!(valid_client_frame(&client_hello));
        assert!(!valid_client_frame(&hello(0x0102, false, None)));
        assert!(!valid_client_frame(&control(Kind::Hello, 0, vec![1])));
        assert!(!valid_client_frame(&control(Kind::Bye, 0x0102, Vec::new())));
        assert!(valid_client_frame(&control(Kind::Bye, 0, Vec::new())));
    }

    #[test]
    fn regional_echo_accepts_one_text_frame_and_never_registers_a_game_peer() {
        use live_proto::matchmaking::{PACK_ECHO_PATH, REGION_ECHO};
        use tungstenite::client::IntoClientRequest;

        let bridge = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let SocketAddr::V4(bridge_address) = bridge.local_addr().unwrap() else { unreachable!() };
        let host = TunnelHost {
            address: SocketAddrV4::new(Ipv4Addr::LOCALHOST, BASE),
            bridge, bridge_address, peers: Mutex::default(), channels: Mutex::default(),
            listeners: Default::default(), pings: Default::default(), asked: Default::default(),
            version: Default::default(), datagram: None,
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        thread::scope(|scope| {
            let server = scope.spawn(|| {
                let (stream, _) = listener.accept().unwrap();
                assert!(host.serve(stream).is_err());
                for _ in 0..2 {
                    let (stream, _) = listener.accept().unwrap();
                    host.serve(stream).unwrap();
                }
            });
            let addr = listener.local_addr().unwrap();
            let mut browser = format!("ws://{addr}{PACK_ECHO_PATH}")
                .into_client_request()
                .unwrap();
            browser
                .headers_mut()
                .insert("origin", "https://example.test".parse().unwrap());
            let denied = tungstenite::client(browser, TcpStream::connect(addr).unwrap());
            assert!(matches!(denied, Err(tungstenite::HandshakeError::Failure(
                tungstenite::Error::Http(response))) if response.status().as_u16() == 403));
            for text_frame in [true, false] {
                let mut req = format!("ws://{addr}{PACK_ECHO_PATH}").into_client_request().unwrap();
                req.headers_mut().insert("sec-websocket-protocol", REGION_ECHO.parse().unwrap());
                let stream = TcpStream::connect(addr).unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let (mut client, response) = tungstenite::client(req, stream).unwrap();
                assert_eq!(response.headers()["sec-websocket-protocol"], REGION_ECHO);
                if text_frame {
                    client.send(Message::Text(REGION_ECHO.into())).unwrap();
                    assert_eq!(client.read().unwrap(), Message::Text(REGION_ECHO.into()));
                } else {
                    client.send(Message::Binary(encode(&control(Kind::Hello, 0, vec![])).into())).unwrap();
                    assert!(client.read().is_err());
                }
            }
            server.join().unwrap();
        });
        assert_eq!(lock(&host.peers).last_id, 0);
    }

    #[test]
    fn maps_each_peer_to_all_seven_xnet_channels() {
        let mut peers = Peers::default();
        let now = Instant::now();
        let (first, _) = register(&mut peers, now).unwrap();
        let (second, _) = register(&mut peers, now).unwrap();
        let first_ip = Ipv4Addr::new(10, 77, 0, 2);
        let second_ip = Ipv4Addr::new(10, 77, 0, 3);
        assert_eq!(address_id(first_ip), Some(first));
        assert_eq!(address_id(second_ip), Some(second));

        for (id, ip) in [(first, first_ip), (second, second_ip)] {
            for port in 0..=MAX_PORT {
                assert_eq!(
                    peers.source(id, BASE, port),
                    Some(SocketAddrV4::new(ip, BASE + port))
                );
                assert_eq!(channel_offset(1000 + port, BASE), Some(port));
                assert_eq!(channel_offset(BASE + port, BASE), Some(port));
            }
            assert_eq!(peers.source(id, BASE, MAX_PORT + 1), None);
        }
        assert!(!peers.contains_ip(HOST_IP));
        assert_eq!(channel_offset(BASE + MAX_PORT + 1, BASE), None);
    }

    #[test]
    fn addressable_unicast_and_discovery_fan_out_with_recipient_ids() {
        let mut peers = Peers::default();
        let now = Instant::now();
        let (first, first_rx) = register(&mut peers, now).unwrap();
        let (second, second_rx) = register(&mut peers, now).unwrap();

        assert!(peers.send(second, 6, b"game", now));
        assert!(matches!(first_rx.try_recv(), Err(TryRecvError::Empty)));
        let frame = second_rx.try_recv().unwrap();
        assert!(matches!(frame.kind, Kind::Datagram));
        assert_eq!(
            (frame.peer, frame.port, frame.payload.as_slice()),
            (second, 6, &b"game"[..])
        );

        assert!(peers.broadcast(5, b"discovery", now));
        for (id, rx) in [(first, first_rx), (second, second_rx)] {
            let frame = rx.try_recv().unwrap();
            assert!(matches!(frame.kind, Kind::Datagram));
            assert_eq!(
                (frame.peer, frame.port, frame.payload.as_slice()),
                (id, 5, &b"discovery"[..])
            );
        }
    }

    #[test]
    fn frame_size_channel_rate_and_outbox_are_bounded() {
        let mut datagram = Frame {
            kind: Kind::Datagram,
            port: MAX_PORT,
            peer: 0,
            payload: vec![0; MAX_PAYLOAD],
        };
        assert!(valid_client_frame(&datagram));
        assert!(valid_client_frame(&decode(&encode(&datagram)).unwrap()));
        datagram.peer = 2;
        assert!(!valid_client_frame(&datagram));
        datagram.peer = 0;
        datagram.port += 1;
        assert!(!valid_client_frame(&datagram));
        datagram.port = MAX_PORT;
        datagram.payload.push(0);
        assert!(!valid_client_frame(&datagram));

        let mut peers = Peers::default();
        let now = Instant::now();
        let (first, first_rx) = register(&mut peers, now).unwrap();
        let (second, second_rx) = register(&mut peers, now).unwrap();
        for _ in 0..RATE_BURST + 1 {
            assert!(peers.send(first, 0, b"game", now));
        }
        assert_eq!(first_rx.try_iter().count(), RATE_BURST as usize);
        assert!(peers.send(first, 0, b"rate limited", now));
        assert!(matches!(first_rx.try_recv(), Err(TryRecvError::Empty)));
        assert!(peers.send(second, 0, b"other peer", now));
        assert_eq!(
            second_rx.try_recv().unwrap().payload.as_slice(),
            b"other peer"
        );

        // Refill the first peer's bucket twice without draining its queue.
        for second in [1, 2] {
            let at = now + Duration::from_secs(second);
            for _ in 0..RATE_BURST {
                assert!(peers.send(first, 0, b"queue", at));
            }
        }
        assert_eq!(first_rx.try_iter().count(), OUTBOX_DEPTH);
        let at = now + Duration::from_secs(3);
        assert!(peers.send(first, 0, b"resumed", at));
        assert_eq!(first_rx.try_recv().unwrap().payload.as_slice(), b"resumed");
    }

    #[test]
    fn removing_a_peer_frees_a_slot_and_retires_its_address() {
        let mut peers = Peers::default();
        let now = Instant::now();
        let slots: Vec<_> = (0..MAX_PEERS)
            .map(|_| register(&mut peers, now).unwrap())
            .collect();
        assert!(register(&mut peers, now).is_none());

        let (old, old_rx) = &slots[0];
        let old_ip = peer_ip(*old);
        peers.remove(*old);
        let (replacement, _) = register(&mut peers, now).unwrap();
        assert_ne!(*old, replacement);
        assert!(!peers.contains_ip(old_ip));
        assert_eq!(peers.source(*old, BASE, 5), None);
        assert!(!peers.send(*old, 5, b"gone", now));
        assert!(peers.broadcast(5, b"remaining", now));
        assert!(matches!(old_rx.try_recv(), Err(TryRecvError::Disconnected)));
        assert_eq!(
            slots[1].1.try_recv().unwrap().payload.as_slice(),
            b"remaining"
        );
    }

    #[test]
    fn stale_ingress_is_skipped_without_another_blocking_wait() {
        let mut peers = Peers::default();
        let (old, _) = register(&mut peers, Instant::now()).unwrap();
        peers.remove(old);
        let bridge = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 43210);
        let mut flags_seen = Vec::new();
        let result = receive_with_bridge(
            bridge,
            &mut [0; 8],
            0,
            |buffer, flags| {
                flags_seen.push(flags);
                if flags_seen.len() == 1 {
                    buffer[..4].copy_from_slice(&old.to_le_bytes());
                    Ok((4, bridge))
                } else {
                    Err(io::ErrorKind::WouldBlock.into())
                }
            },
            |id| peers.source(id, BASE, 5),
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert_eq!(flags_seen, [0, MSG_DONTWAIT]);
    }

    #[test]
    fn peek_discards_stale_ingress_and_leaves_the_live_datagram_queued() {
        let mut peers = Peers::default();
        let now = Instant::now();
        let (old, _) = register(&mut peers, now).unwrap();
        let (current, _) = register(&mut peers, now).unwrap();
        peers.remove(old);
        let bridge = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 43210);
        let packet = |id: u32, byte: u8| [id.to_le_bytes().as_slice(), &[byte]].concat();
        let mut input = VecDeque::from([packet(old, 1), packet(current, 2)]);
        let mut data = [0; 8];
        let result = receive_with_bridge(
            bridge,
            &mut data,
            MSG_PEEK,
            |buffer, flags| {
                let packet = input.front().unwrap();
                let len = packet.len();
                buffer[..len].copy_from_slice(packet);
                if flags & MSG_PEEK == 0 {
                    input.pop_front();
                }
                Ok((len, bridge))
            },
            |id| peers.source(id, BASE, 6),
        )
        .unwrap();
        assert_eq!(
            result,
            (
                1,
                SocketAddrV4::new(peer_ip(current), BASE + 6),
                BRIDGE_HEADER
            )
        );
        assert_eq!(data[BRIDGE_HEADER], 2);
        assert_eq!(input, VecDeque::from([packet(current, 2)]));
    }

    fn udp_peers() -> (Peers, UdpSocket) {
        let host = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let peers = Peers {
            udp: Some(Arc::new(host.try_clone().unwrap())),
            ..Peers::default()
        };
        (peers, host)
    }

    #[test]
    fn the_hello_offers_the_udp_path_after_the_actor_version() {
        let offer = DatagramOffer {
            ip: Ipv4Addr::UNSPECIFIED,
            port: 31200,
            token: [9; DATAGRAM_TOKEN],
        };
        let frame = hello(0x0102, true, Some(offer));
        assert_eq!(&frame.payload[..5], &[10, 77, 0, 1, ACTOR_CHANNEL_VERSION]);
        assert_eq!(DatagramOffer::decode(&frame.payload[5..]), Some(offer));
        let plain = hello(0x0102, false, Some(offer));
        assert_eq!(DatagramOffer::decode(&plain.payload[4..]), Some(offer));
    }

    #[test]
    fn a_host_without_the_udp_path_offers_no_token() {
        let mut peers = Peers::default();
        let (id, _) = register(&mut peers, Instant::now()).unwrap();
        assert_eq!(peers.datagram_token(id), None);
    }

    #[test]
    fn udp_datagrams_name_their_peer_by_token_and_move_its_source() {
        let (mut peers, _host) = udp_peers();
        let now = Instant::now();
        let (first, _) = register(&mut peers, now).unwrap();
        let (second, _) = register(&mut peers, now).unwrap();
        let (a, b) = (peers.datagram_token(first).unwrap(), peers.datagram_token(second).unwrap());
        assert_ne!(a, b);
        let from: SocketAddr = "127.0.0.1:40001".parse().unwrap();
        let datagram = Frame {
            kind: Kind::Datagram,
            port: 1,
            peer: 0,
            payload: vec![5],
        };
        let (id, frame) = peers.receive_udp(from, &encode_datagram(&b, &datagram), now).unwrap();
        assert_eq!((id, frame), (second, datagram.clone()));
        assert_eq!(peers.active[&second].udp.as_ref().unwrap().live(now), Some(from));
        assert_eq!(peers.active[&first].udp.as_ref().unwrap().live(now), None);
        // A rebinding moves the source to the newest valid datagram.
        let moved: SocketAddr = "127.0.0.1:40002".parse().unwrap();
        peers.receive_udp(moved, &encode_datagram(&b, &datagram), now).unwrap();
        assert_eq!(peers.active[&second].udp.as_ref().unwrap().live(now), Some(moved));
        // A wrong token, a host-side peer id, a control kind or an
        // oversized port are nobody's.
        assert!(peers.receive_udp(from, &encode_datagram(&[0; DATAGRAM_TOKEN], &datagram), now).is_none());
        let named = Frame { peer: second, ..datagram.clone() };
        assert!(peers.receive_udp(from, &encode_datagram(&b, &named), now).is_none());
        let probe_with_payload = Frame {
            kind: Kind::DatagramProbe,
            port: 0,
            peer: 0,
            payload: vec![1],
        };
        assert!(peers.receive_udp(from, &encode_datagram(&b, &probe_with_payload), now).is_none());
        let far = Frame { port: MAX_PORT + 1, ..datagram };
        assert!(peers.receive_udp(from, &encode_datagram(&b, &far), now).is_none());
    }

    #[test]
    fn a_live_udp_path_carries_game_datagrams_and_the_websocket_carries_the_rest() {
        let (mut peers, _host) = udp_peers();
        let client = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let now = Instant::now();
        let (id, out) = register(&mut peers, now).unwrap();
        let token = peers.datagram_token(id).unwrap();
        // Before any client datagram the WebSocket carries everything.
        assert!(peers.send(id, 1, &[1], now));
        assert_eq!(out.try_recv().unwrap().payload, vec![1]);
        let probe = control(Kind::DatagramProbe, 0, Vec::new());
        peers
            .receive_udp(client.local_addr().unwrap(), &encode_datagram(&token, &probe), now)
            .unwrap();
        assert!(peers.send(id, 1, &[2], now));
        assert_eq!(out.try_recv(), Err(TryRecvError::Empty));
        let mut buf = [0; DATAGRAM_MAX];
        let len = client.recv(&mut buf).unwrap();
        let (got, frame) = decode_datagram(&buf[..len]).unwrap();
        assert_eq!(got, token);
        assert_eq!((frame.kind, frame.port, frame.peer, frame.payload), (Kind::Datagram, 1, id, vec![2]));
        // QoS replies stay on the WebSocket, which bridges them locally.
        assert!(peers.send(id, QOS_PORT, &[3], now));
        assert_eq!(out.try_recv().unwrap().payload, vec![3]);
        // Silence past the limit sends the peer back to the WebSocket.
        let later = now + DATAGRAM_SILENCE;
        assert!(peers.send(id, 1, &[4], later));
        assert_eq!(out.try_recv().unwrap().payload, vec![4]);
    }

    #[test]
    fn a_probe_never_travels_the_websocket() {
        assert!(!valid_client_frame(&control(Kind::DatagramProbe, 0, Vec::new())));
        assert!(valid_udp_frame(&control(Kind::DatagramProbe, 0, Vec::new())));
        assert!(!valid_udp_frame(&control(Kind::Hello, 0, Vec::new())));
    }
}
