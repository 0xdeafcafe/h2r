//! WebRTC peers: game traffic between a browser and another player's
//! console over a data channel (docs/live/live-hle/webrtc-peers.md).
//!
//! A browser has no UDP, so it reaches every peer it is not tunnelled to
//! over a link; a native console uses a link only for a browser peer (its
//! XNADDR says so, `live_proto::rtc::browser_xnaddr`). The joiner offers to
//! the session's host and the host answers, signalling through Live
//! ([`Signer`], `/v1/sessions/{id}/rtc`). Natively the peer is str0m on a
//! thread of its own (native.rs); in the browser it is the page's
//! `RTCPeerConnection` (page.rs).
//!
//! The title sees a link as UDP between XNet ports. A joiner knows the host
//! at the host's XNADDR endpoint (its base); the host knows each browser
//! peer at an address of [`rtc::PEER_NET`] it gives the link. A datagram to
//! base + n goes as a frame on channel n; a frame on channel n enters the
//! title's socket bound to `1000 + n` from the link's [`Injector`], which
//! the network shows as base + n (`network/rtc.rs`). QoS lookups ride
//! channel 2: the host answers them from its listeners, the joiner keeps
//! the newest answer per session.
//!
//! Nothing polls the inbox: while it hosts or has a link, a console holds a
//! notice socket to Live (`/v1/stream?only=rtc`, notices.rs) and reads a
//! session's inbox only when told a signal waits there, and once after the
//! socket (re)connects. Without that socket only a joiner whose link is
//! still opening reads, every second, for at most [`CONNECT_WAIT`].
//!
//! The same inbox tells a host of a player who could not have its map and
//! so did not join (refusals.rs).

// The page's peer: the browser's; compiled natively for its tests.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod page;
#[cfg(not(target_arch = "wasm32"))]
mod native;
mod notices;
pub(crate) mod refusals;
mod signal;
pub use refusals::{MemberRefusal, member_refusal};
pub use signal::Signer;

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    net::{Ipv4Addr, SocketAddrV4},
    sync::{Arc, Mutex, MutexGuard, Weak},
    time::Duration,
};

use live_proto::{
    Xuid,
    rtc::{self, Incoming, Outgoing, QOS_CHANNEL, Signal},
};
use timeline::host_clock::Instant;

/// How long a link has to open.
pub(crate) const CONNECT_WAIT: Duration = Duration::from_secs(30);
/// How often a round of signalling runs: the notice socket is drained and
/// the links' own signals sent (no request unless there is something).
const STEP: Duration = Duration::from_millis(50);
/// Without a notice socket, a joiner's opening link reads its inbox this
/// often; and a failed read is tried again after it.
const FALLBACK_READ: Duration = Duration::from_secs(1);
/// A joiner's link the title has not used for this long is closed (the
/// title probes every session a search lists).
const IDLE: Duration = Duration::from_secs(60);
/// Joiner links opening at once; past that a new one waits.
const OPENING_MAX: usize = 4;
/// A QoS answer this young answers a lookup at once.
const QOS_FRESH: Duration = Duration::from_secs(2);
/// A lookup goes over the link at most this often per session.
const QOS_ASK: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Connecting,
    Open,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The joiner: it offers.
    Offer,
    /// The session's host: it answers.
    Answer,
}

/// A frame from the peer, on the peer's own thread (native), with a way to
/// answer on the link.
pub(crate) type OnFrame = Box<dyn FnMut(&[u8], &mut dyn FnMut(Vec<u8>)) + Send>;

/// What a link carries datagrams over: the page's peer or str0m's.
pub(crate) trait Transport: Send {
    /// A signal from the remote peer.
    fn signal(&mut self, signal: Signal);
    /// This peer's signals for the remote, oldest first.
    fn signals(&mut self) -> Vec<Signal>;
    /// One frame to the peer; false when it was dropped (not open).
    fn send(&mut self, frame: &[u8]) -> bool;
    /// Frames the peer sent since the last call; a peer that hands them to
    /// its `OnFrame` itself returns none.
    fn received(&mut self) -> Vec<Vec<u8>>;
    fn phase(&mut self) -> Phase;
    fn close(&mut self);
}

/// Where a link's game datagrams come from, as the title's sockets see
/// them before the network shows them as the peer's.
pub struct Injector {
    addr: SocketAddrV4,
    #[cfg(not(any(target_arch = "wasm32", feature = "memory-sockets")))]
    socket: std::net::UdpSocket,
}

impl Injector {
    #[cfg(not(any(target_arch = "wasm32", feature = "memory-sockets")))]
    fn new(_n: u16) -> io::Result<Self> {
        let socket = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        let addr = match socket.local_addr()? {
            std::net::SocketAddr::V4(a) => a,
            _ => return Err(io::ErrorKind::AddrNotAvailable.into()),
        };
        Ok(Self { addr, socket })
    }

    /// In memory a link's source is an address no socket has.
    #[cfg(any(target_arch = "wasm32", feature = "memory-sockets"))]
    fn new(n: u16) -> io::Result<Self> {
        let [hi, lo] = n.to_be_bytes();
        Ok(Self { addr: SocketAddrV4::new(Ipv4Addr::new(127, 78, hi, lo), 40000) })
    }

    pub fn addr(&self) -> SocketAddrV4 {
        self.addr
    }

    /// Puts `payload` on the title's socket at `dest`. Over OS sockets it
    /// goes as UDP, so `select` and blocking reads wake on it.
    pub fn inject(&self, dest: SocketAddrV4, payload: &[u8]) {
        #[cfg(not(any(target_arch = "wasm32", feature = "memory-sockets")))]
        let _ = self.socket.send_to(payload, dest);
        #[cfg(any(target_arch = "wasm32", feature = "memory-sockets"))]
        crate::host::deliver(dest.port(), payload, self.addr);
    }
}

/// Where a peer's game datagram (channel, payload) goes: the network's
/// delivery into the title's sockets.
pub type Deliver = Arc<dyn Fn(&Injector, u8, &[u8]) + Send + Sync>;
/// A QoS lookup from the peer at this address, answered as this console's
/// responder would; None for a session it does not listen for.
pub type AnswerQos = Arc<dyn Fn(Ipv4Addr, &[u8]) -> Option<Vec<u8>> + Send + Sync>;

/// The ICE setup: STUN servers and, natively, the host addresses offered
/// as candidates.
#[derive(Debug, Clone)]
pub struct Options {
    pub stun: Vec<String>,
    pub host_ips: Vec<Ipv4Addr>,
}

impl Default for Options {
    fn default() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let host_ips = vec![*crate::config::lan_address().ip()];
        #[cfg(target_arch = "wasm32")]
        let host_ips = Vec::new();
        Self {
            stun: rtc::STUN_SERVERS.iter().map(|s| (*s).to_owned()).collect(),
            host_ips,
        }
    }
}

struct Link {
    id: String,
    session: String,
    /// The remote account; None for the session's host (a joiner's link).
    peer: Option<Xuid>,
    role: Role,
    /// The address the title knows the peer by (its XNet base), and the
    /// other endpoints of its XNADDR.
    base: SocketAddrV4,
    also: Vec<SocketAddrV4>,
    injector: Arc<Injector>,
    transport: Box<dyn Transport>,
    opened: Instant,
    used: Instant,
    said: Phase,
}

impl Link {
    fn offset(&self, dest: SocketAddrV4) -> Option<u8> {
        std::iter::once(&self.base)
            .chain(&self.also)
            .find_map(|b| port_offset(*b, dest))
    }
}

fn port_offset(base: SocketAddrV4, dest: SocketAddrV4) -> Option<u8> {
    if base.ip() != dest.ip() {
        return None;
    }
    dest.port()
        .checked_sub(base.port())
        .filter(|p| *p <= rtc::MAX_CHANNEL as u16)
        .map(|p| p as u8)
}

#[derive(Default)]
struct Qos {
    /// Lookups sent and not answered: nonce to session.
    asked: BTreeMap<[u8; 8], ([u8; 8], Instant)>,
    /// The newest answer per session.
    answers: BTreeMap<[u8; 8], (Vec<u8>, Instant)>,
}

#[derive(Default)]
struct Inner {
    links: Vec<Link>,
    signer: Option<Signer>,
    hosted: Option<String>,
    /// Per session, the last signal read.
    cursors: BTreeMap<String, u64>,
    /// Sessions whose inbox is to be read (a notice, or a reconnect).
    wanted: BTreeSet<String>,
    /// When the next read may go (after a failed one, or without notices).
    read_at: Option<Instant>,
    notices: Option<notices::Notices>,
    next_peer: u16,
    last_step: Option<Instant>,
    qos: Qos,
    /// Signals sent and inbox reads, for the tests.
    sent: u64,
    reads: u64,
}

/// A console's WebRTC links.
pub struct Links {
    inner: Mutex<Inner>,
    options: Options,
    deliver: Mutex<Option<Deliver>>,
    answer_qos: Mutex<Option<AnswerQos>>,
    me: Weak<Links>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The signed-in account, set by the Live client at sign-in.
static SIGNER: Mutex<Option<Signer>> = Mutex::new(None);
/// The session this console hosts and advertises.
static HOSTED: Mutex<Option<String>> = Mutex::new(None);
/// Every console's links, for the QoS lookup and the browser's tick.
static ALL: Mutex<Vec<Weak<Links>>> = Mutex::new(Vec::new());

/// The account that signals for every console in this process; None at
/// sign-out.
pub(crate) fn set_signer(signer: Option<Signer>) {
    *lock(&SIGNER) = signer;
}

/// The session this process's console hosts, whose offers it answers.
pub(crate) fn set_hosted(session: Option<String>) {
    *lock(&HOSTED) = session;
}

fn all() -> Vec<Arc<Links>> {
    let mut all = lock(&ALL);
    all.retain(|w| w.strong_count() > 0);
    all.iter().filter_map(Weak::upgrade).collect()
}

/// Once a frame in the browser ([`crate::Hle::tick`]): each console's
/// links take what the page received, and a round of signalling runs when
/// due (the notice socket drained; an inbox read only when it said so).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn tick() {
    for links in all() {
        links.pump();
        if links.due(Instant::now()) {
            links.step();
        }
    }
}

/// A joiner's QoS lookup of the host at `address`, if a link reaches it:
/// the newest answer, else WouldBlock (natively after up to `wait`).
pub(crate) fn qos_lookup(address: SocketAddrV4, request: &[u8], wait: Duration) -> Option<io::Result<Vec<u8>>> {
    let links = all().into_iter().find(|l| l.reaches(address))?;
    let started = Instant::now();
    loop {
        let reply = links.qos_lookup(address, request)?;
        let waiting = matches!(&reply, Err(e) if e.kind() == io::ErrorKind::WouldBlock);
        // A browser step never waits: a later lookup takes the answer.
        if !waiting || cfg!(target_arch = "wasm32") || started.elapsed() >= wait {
            return Some(reply);
        }
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl Links {
    pub fn new(options: Options) -> Arc<Self> {
        let links = Arc::new_cyclic(|me| Self {
            inner: Mutex::new(Inner {
                next_peer: 1,
                notices: Some(notices::Notices::new(notices::open)),
                ..Inner::default()
            }),
            options,
            deliver: Mutex::new(None),
            answer_qos: Mutex::new(None),
            me: me.clone(),
        });
        lock(&ALL).push(Arc::downgrade(&links));
        #[cfg(not(target_arch = "wasm32"))]
        {
            let weak = Arc::downgrade(&links);
            let _ = std::thread::Builder::new()
                .name("live-rtc-signal".into())
                .spawn(move || {
                    loop {
                        std::thread::sleep(Duration::from_millis(50));
                        let Some(links) = weak.upgrade() else { return };
                        if links.due(Instant::now()) {
                            links.step();
                        }
                    }
                });
        }
        links
    }

    pub fn set_deliver(&self, deliver: Deliver) {
        *lock(&self.deliver) = Some(deliver);
    }

    pub fn set_answer_qos(&self, answer: AnswerQos) {
        *lock(&self.answer_qos) = Some(answer);
    }

    /// This console's own account, in place of the process's.
    pub fn set_signer(&self, signer: Option<Signer>) {
        lock(&self.inner).signer = signer;
    }

    /// The session this console hosts, in place of the process's.
    pub fn set_hosted(&self, session: Option<String>) {
        lock(&self.inner).hosted = session;
    }

    /// Whether this console hosts `session` (it answers there; it never
    /// offers to itself).
    pub fn hosts(&self, session: &str) -> bool {
        let inner = lock(&self.inner);
        self.hosted(&inner).as_deref() == Some(session)
    }

    fn signer(&self, inner: &Inner) -> Option<Signer> {
        inner.signer.clone().or_else(|| lock(&SIGNER).clone())
    }

    fn hosted(&self, inner: &Inner) -> Option<String> {
        inner.hosted.clone().or_else(|| lock(&HOSTED).clone())
    }

    /// Opens (or keeps) a joiner's link to the host of `session`, reached
    /// at `endpoints` (its XNADDR's, first the base). False without an
    /// account to signal with, or with too many links opening.
    pub fn join(&self, session: &str, endpoints: &[SocketAddrV4]) -> bool {
        let Some((&base, also)) = endpoints.split_first() else { return false };
        let mut inner = lock(&self.inner);
        if inner
            .links
            .iter()
            .any(|l| l.role == Role::Offer && (l.base == base || l.session == session))
        {
            return true;
        }
        if self.signer(&inner).is_none() || !live_proto::session::valid_id(session) {
            return false;
        }
        let opening = inner
            .links
            .iter_mut()
            .filter_map(|l| (l.transport.phase() == Phase::Connecting).then_some(()))
            .count();
        if opening >= OPENING_MAX {
            return false;
        }
        let n = inner.next_peer;
        inner.next_peer = inner.next_peer.wrapping_add(1).max(1);
        let id = link_id();
        match self.open_link(n, id, session, None, Role::Offer, base, also.to_vec()) {
            Ok(link) => {
                eprintln!("live: rtc: offering link {} to the host of session {session} at {base}", link.id);
                inner.links.push(link);
                inner.last_step = None;
                true
            }
            Err(e) => {
                eprintln!("live: rtc: no link to the host of session {session}: {e}");
                false
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn open_link(
        &self,
        n: u16,
        id: String,
        session: &str,
        peer: Option<Xuid>,
        role: Role,
        base: SocketAddrV4,
        also: Vec<SocketAddrV4>,
    ) -> Result<Link, String> {
        let injector = Arc::new(Injector::new(n).map_err(|e| e.to_string())?);
        let weak = self.me.clone();
        let inj = injector.clone();
        let on_frame: OnFrame = Box::new(move |frame, reply| {
            if let Some(links) = weak.upgrade() {
                links.arrived(role, *base.ip(), &inj, frame, reply);
            }
        });
        let transport = self.transport(role, on_frame)?;
        let now = Instant::now();
        Ok(Link {
            id,
            session: session.to_owned(),
            peer,
            role,
            base,
            also,
            injector,
            transport,
            opened: now,
            used: now,
            said: Phase::Connecting,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn transport(&self, role: Role, on_frame: OnFrame) -> Result<Box<dyn Transport>, String> {
        native::spawn(role, &self.options.host_ips, &self.options.stun, on_frame)
            .map(|p| Box::new(p) as Box<dyn Transport>)
            .map_err(|e| e.to_string())
    }

    #[cfg(target_arch = "wasm32")]
    fn transport(&self, role: Role, on_frame: OnFrame) -> Result<Box<dyn Transport>, String> {
        drop(on_frame);
        page::PagePeer::open(role, &self.options.stun).map(|p| Box::new(p) as Box<dyn Transport>)
    }

    /// One frame from a peer: a QoS lookup or answer on channel 2, else a
    /// game datagram for the title.
    fn arrived(&self, role: Role, from: Ipv4Addr, injector: &Injector, frame: &[u8], reply: &mut dyn FnMut(Vec<u8>)) {
        let Some((channel, payload)) = rtc::decode_frame(frame) else { return };
        if channel == QOS_CHANNEL {
            match role {
                Role::Answer => {
                    let answer = lock(&self.answer_qos).clone();
                    if let Some(answer) = answer
                        && let Some(reply_bytes) = answer(from, payload)
                        && let Some(f) = rtc::encode_frame(QOS_CHANNEL, &reply_bytes)
                    {
                        reply(f);
                    }
                }
                Role::Offer => self.qos_answered(payload),
            }
            return;
        }
        let deliver = lock(&self.deliver).clone();
        if let Some(deliver) = deliver {
            deliver(injector, channel, payload);
        }
    }

    fn qos_answered(&self, payload: &[u8]) {
        let Some(nonce) = crate::qos::reply_nonce(payload) else { return };
        let mut inner = lock(&self.inner);
        if let Some((kid, _)) = inner.qos.asked.remove(&nonce) {
            inner.qos.answers.insert(kid, (payload.to_vec(), Instant::now()));
        }
    }

    /// Whether a joiner's link reaches the host at `base`.
    pub fn reaches(&self, base: SocketAddrV4) -> bool {
        lock(&self.inner)
            .links
            .iter()
            .any(|l| l.role == Role::Offer && (l.base == base || l.also.contains(&base)))
    }

    /// A joiner's QoS lookup over its link to `address` (see [`qos_lookup`]).
    fn qos_lookup(&self, address: SocketAddrV4, request: &[u8]) -> Option<io::Result<Vec<u8>>> {
        let now = Instant::now();
        let Some(lookup) = crate::qos::decode_lookup(request) else {
            return Some(Err(io::ErrorKind::InvalidInput.into()));
        };
        let mut inner = lock(&self.inner);
        let inner = &mut *inner;
        let link = inner
            .links
            .iter_mut()
            .find(|l| l.role == Role::Offer && (l.base == address || l.also.contains(&address)))?;
        link.used = now;
        let phase = link.transport.phase();
        let qos = &mut inner.qos;
        qos.asked.retain(|_, (_, at)| now.saturating_duration_since(*at) < CONNECT_WAIT);
        let asked_lately = qos
            .asked
            .values()
            .any(|(k, at)| *k == lookup.kid && now.saturating_duration_since(*at) < QOS_ASK);
        if phase == Phase::Open
            && !asked_lately
            && qos.asked.len() < 64
            && let Some(frame) = rtc::encode_frame(QOS_CHANNEL, request)
            && link.transport.send(&frame)
        {
            qos.asked.insert(lookup.nonce, (lookup.kid, now));
        }
        Some(match qos.answers.get(&lookup.kid) {
            Some((reply, at)) if now.saturating_duration_since(*at) < QOS_FRESH => {
                let mut reply = reply.clone();
                reply[8..16].copy_from_slice(&lookup.nonce);
                Ok(reply)
            }
            _ if phase == Phase::Closed => Err(io::ErrorKind::ConnectionReset.into()),
            _ => Err(io::ErrorKind::WouldBlock.into()),
        })
    }

    /// A datagram from the title to `dest`: None when no link reaches it,
    /// else what the send answers (a datagram before the link is open is
    /// dropped, as UDP may drop it).
    pub fn send_to(&self, dest: SocketAddrV4, payload: &[u8]) -> Option<Result<usize, u32>> {
        let mut inner = lock(&self.inner);
        let (link, offset) = inner
            .links
            .iter_mut()
            .find_map(|l| l.offset(dest).map(|o| (l, o)))?;
        if payload.len() > rtc::MAX_PAYLOAD {
            return Some(Err(10040)); // WSAEMSGSIZE
        }
        if link.transport.phase() == Phase::Closed {
            return Some(Err(10054)); // WSAECONNRESET
        }
        link.used = Instant::now();
        if let Some(frame) = rtc::encode_frame(offset, payload) {
            link.transport.send(&frame);
        }
        Some(Ok(payload.len()))
    }

    /// The address a link's datagram shows the title in place of its
    /// injector's: the peer's base + `offset`.
    pub fn source(&self, sender: SocketAddrV4, offset: u16) -> Option<SocketAddrV4> {
        lock(&self.inner)
            .links
            .iter()
            .find(|l| l.injector.addr() == sender)
            .map(|l| SocketAddrV4::new(*l.base.ip(), l.base.port() + offset))
    }

    /// The injector a link to `dest` delivers from (a socket the title
    /// connects to `dest` is connected to it instead).
    pub fn injector_for(&self, dest: SocketAddrV4) -> Option<SocketAddrV4> {
        lock(&self.inner)
            .links
            .iter()
            .find(|l| l.offset(dest).is_some())
            .map(|l| l.injector.addr())
    }

    /// The phase of the link that reaches `base`, if any.
    pub fn phase(&self, base: SocketAddrV4) -> Option<Phase> {
        lock(&self.inner)
            .links
            .iter_mut()
            .find(|l| l.base == base || l.also.contains(&base))
            .map(|l| l.transport.phase())
    }

    /// The bases of the links open now.
    pub fn open_bases(&self) -> Vec<SocketAddrV4> {
        lock(&self.inner)
            .links
            .iter_mut()
            .filter_map(|l| (l.transport.phase() == Phase::Open).then_some(l.base))
            .collect()
    }

    /// Ends every link of `session` (the title left it).
    pub fn close_session(&self, session: &str) {
        let mut inner = lock(&self.inner);
        for l in inner.links.iter_mut().filter(|l| l.session == session) {
            l.transport.close();
        }
    }

    /// Ends every link.
    pub fn clear(&self) {
        let mut inner = lock(&self.inner);
        for l in &mut inner.links {
            l.transport.close();
        }
        inner.links.clear();
    }

    /// Takes the page's received frames (the browser's links; a native
    /// link delivers on its own thread).
    pub fn pump(&self) {
        let mut arrivals = Vec::new();
        {
            let mut inner = lock(&self.inner);
            for l in &mut inner.links {
                let frames = l.transport.received();
                if !frames.is_empty() {
                    arrivals.push((l.id.clone(), l.role, *l.base.ip(), l.injector.clone(), frames));
                }
            }
        }
        for (id, role, from, injector, frames) in arrivals {
            let mut replies = Vec::new();
            for frame in frames {
                self.arrived(role, from, &injector, &frame, &mut |r| replies.push(r));
            }
            if !replies.is_empty() {
                let mut inner = lock(&self.inner);
                if let Some(l) = inner.links.iter_mut().find(|l| l.id == id) {
                    for r in replies {
                        l.transport.send(&r);
                    }
                }
            }
        }
    }

    /// Whether a round of signalling is due ([`STEP`]).
    fn due(&self, now: Instant) -> bool {
        lock(&self.inner)
            .last_step
            .is_none_or(|at| now.saturating_duration_since(at) >= STEP)
    }

    /// One round of signalling: keeps the notice socket while there is a
    /// hosted session or a link, reads the inboxes it named (or, without
    /// it, an opening joiner's), hands each signal to its link or opens an
    /// answering link for a new offer, sends every link's own signals, and
    /// drops links that closed or never opened. Blocks on Live only for a
    /// read or a send.
    pub fn step(&self) {
        let now = Instant::now();
        let (signer, reads, hosted) = {
            let mut inner = lock(&self.inner);
            let inner = &mut *inner;
            inner.last_step = Some(now);
            let signer = self.signer(inner);
            let hosted = self.hosted(inner);
            let mut sessions: BTreeSet<String> = inner.links.iter().map(|l| l.session.clone()).collect();
            sessions.extend(hosted.clone());
            let listen = signer.as_ref().filter(|_| !sessions.is_empty());
            let said = inner.notices.as_mut().map(|n| n.step(listen, now)).unwrap_or_default();
            for notice in said {
                match notice {
                    notices::Notice::Ready => inner.wanted.extend(sessions.iter().cloned()),
                    notices::Notice::Signal { session, seq } => {
                        if sessions.contains(&session) && inner.cursors.get(&session).is_none_or(|c| seq > *c) {
                            inner.wanted.insert(session);
                        }
                    }
                }
            }
            inner.wanted.retain(|s| sessions.contains(s));
            let listening = inner.notices.as_ref().is_some_and(notices::Notices::ready);
            let read_due = inner.read_at.is_none_or(|at| now >= at);
            if !listening && read_due {
                // No notices: only a joiner still waiting for its answer reads.
                for l in inner.links.iter_mut() {
                    if l.role == Role::Offer && l.transport.phase() == Phase::Connecting {
                        inner.wanted.insert(l.session.clone());
                    }
                }
                if !inner.wanted.is_empty() {
                    inner.read_at = Some(now + FALLBACK_READ);
                }
            }
            let reads = if read_due && signer.is_some() {
                std::mem::take(&mut inner.wanted)
            } else {
                BTreeSet::new()
            };
            let Some(signer) = signer else { return };
            (signer, reads, hosted)
        };
        for session in &reads {
            let after = {
                let mut inner = lock(&self.inner);
                inner.reads += 1;
                inner.cursors.get(session).copied().unwrap_or(0)
            };
            match signer.read(session, after) {
                Ok(inbox) => {
                    {
                        let mut inner = lock(&self.inner);
                        let cursor = inner.cursors.entry(session.clone()).or_insert(0);
                        *cursor = (*cursor).max(inbox.last);
                    }
                    for incoming in inbox.signals {
                        self.incoming(&signer, session, hosted.as_deref() == Some(session.as_str()), incoming);
                    }
                }
                Err(e) => {
                    eprintln!("live: rtc: the inbox of session {session} was not read: {e}");
                    let mut inner = lock(&self.inner);
                    inner.wanted.insert(session.clone());
                    inner.read_at = Some(Instant::now() + FALLBACK_READ);
                }
            }
        }
        let outgoing: Vec<(String, Outgoing)> = {
            let mut inner = lock(&self.inner);
            inner
                .links
                .iter_mut()
                .flat_map(|l| {
                    let (session, to, id) = (l.session.clone(), l.peer, l.id.clone());
                    l.transport.signals().into_iter().map(move |signal| {
                        (session.clone(), Outgoing { to, link: id.clone(), signal })
                    })
                })
                .collect()
        };
        for (session, out) in outgoing {
            match signer.send(&session, &out) {
                Ok(()) => lock(&self.inner).sent += 1,
                Err(e) => eprintln!("live: rtc: a signal for link {} was not sent: {e}", out.link),
            }
        }
        self.sweep();
    }

    fn incoming(&self, signer: &Signer, session: &str, hosted: bool, incoming: Incoming) {
        let mut inner = lock(&self.inner);
        if let Signal::Refused { map_id, code } = incoming.signal {
            drop(inner);
            if hosted {
                refusals::hear(signer, incoming.from, map_id, code);
            }
            return;
        }
        if let Some(l) = inner
            .links
            .iter_mut()
            .find(|l| l.session == session && l.id == incoming.link)
        {
            if l.peer.is_some_and(|p| p != incoming.from) {
                return;
            }
            if incoming.signal == Signal::Bye {
                l.transport.close();
            } else {
                l.transport.signal(incoming.signal);
            }
            return;
        }
        let Signal::Offer { .. } = incoming.signal else { return };
        if !hosted || !rtc::valid_link(&incoming.link) {
            return;
        }
        let n = inner.next_peer;
        inner.next_peer = inner.next_peer.wrapping_add(1).max(1);
        let [hi, lo] = n.to_be_bytes();
        let base = SocketAddrV4::new(
            Ipv4Addr::new(rtc::PEER_NET[0], rtc::PEER_NET[1], hi, lo),
            3074,
        );
        match self.open_link(n, incoming.link.clone(), session, Some(incoming.from), Role::Answer, base, Vec::new()) {
            Ok(mut link) => {
                eprintln!(
                    "live: rtc: answering link {} from {} in session {session}, as {base}",
                    link.id, incoming.from
                );
                link.transport.signal(incoming.signal);
                inner.links.push(link);
                inner.last_step = None;
            }
            Err(e) => eprintln!("live: rtc: an offer from {} was not answered: {e}", incoming.from),
        }
    }

    fn sweep(&self) {
        let now = Instant::now();
        let mut inner = lock(&self.inner);
        for l in &mut inner.links {
            let phase = l.transport.phase();
            if phase == Phase::Connecting && now.saturating_duration_since(l.opened) > CONNECT_WAIT {
                l.transport.close();
            }
            if l.role == Role::Offer && phase == Phase::Open && now.saturating_duration_since(l.used) > IDLE {
                l.transport.close();
            }
            let phase = l.transport.phase();
            if phase != l.said {
                eprintln!("live: rtc: link {} (session {}, {}) is {phase:?}", l.id, l.session, l.base);
                l.said = phase;
            }
        }
        inner.links.retain_mut(|l| l.transport.phase() != Phase::Closed);
    }

    /// Signals this console sent (for the tests).
    pub fn signals_sent(&self) -> u64 {
        lock(&self.inner).sent
    }

    /// Inbox reads this console made (for the tests).
    pub fn inbox_reads(&self) -> u64 {
        lock(&self.inner).reads
    }

    /// Whether the notice socket is let in (for the tests).
    pub fn listening(&self) -> bool {
        lock(&self.inner).notices.as_ref().is_some_and(notices::Notices::ready)
    }
}

impl Drop for Links {
    fn drop(&mut self) {
        let inner = self.inner.get_mut().unwrap_or_else(|e| e.into_inner());
        for l in &mut inner.links {
            l.transport.close();
        }
    }
}

/// A new link's id: 16 random hex digits.
fn link_id() -> String {
    crate::network::random(8)
        .map(|b| live_proto::sign::hex(&b))
        .unwrap_or_else(|_| format!("{:016x}", Instant::now().elapsed().as_nanos()))
}

#[cfg(test)]
mod tests;
