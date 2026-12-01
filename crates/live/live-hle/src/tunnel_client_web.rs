//! Client end of a dedicated host tunnel, in the browser.
//!
//! The native client (tunnel_client.rs) holds the tunnel's WebSocket over
//! TCP and rustls with tungstenite, waits on it with `polling` and injects
//! datagrams through a loopback UDP socket. Here the WebSocket is the
//! page's (`live_net::page::websocket`, which buys a tunnel ticket with the
//! bearer: a browser's upgrade cannot carry it), the connection is a
//! [`PageTunnel`] that [`pump`] reads once a frame, and a datagram for the
//! guest goes straight into its in-memory socket (`host::deliver`, through
//! network/tunnel.rs). [`connect_tunnel`] returns while the hello is still
//! on its way; the join waits for it and for the host's QoS answer over
//! later checks (docs/runtime/web-runtime/web-runtime.md, "Game traffic").

use std::{
    net::{Ipv4Addr, SocketAddrV4},
    sync::{
        Arc, Mutex, MutexGuard, Weak,
        atomic::{AtomicU16, Ordering},
    },
};

use live_proto::tunnel::MAX_PORT;
use timeline::host_clock::Instant;

use crate::tunnel_page::{PageTunnel, Phase};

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

/// What a browser tunnel injects through: nothing (the in-memory sockets
/// take the datagram directly). The native client's is its loopback UDP
/// socket.
pub(crate) struct Injector;

type Inject = Box<dyn Fn(&Injector, u16, &[u8]) + Send + Sync>;

/// Each connection's own addresses: its datagrams' source before
/// network/tunnel.rs maps it to the host's, and the QoS base the join asks.
/// They are never on any wire.
const INJECTOR_IP: Ipv4Addr = Ipv4Addr::new(127, 77, 0, 1);
const QOS_IP: Ipv4Addr = Ipv4Addr::new(127, 77, 0, 2);
static NEXT_PORT: AtomicU16 = AtomicU16::new(40000);

struct Client {
    tunnel: Mutex<PageTunnel>,
    inject: Mutex<Option<Inject>>,
    injector: SocketAddrV4,
    qos_base: SocketAddrV4,
}

/// The live connections, for [`pump`] and [`qos_lookup`].
static TUNNELS: Mutex<Vec<Weak<Client>>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn live() -> Vec<Arc<Client>> {
    let mut tunnels = lock(&TUNNELS);
    tunnels.retain(|w| w.strong_count() > 0);
    tunnels.iter().filter_map(Weak::upgrade).collect()
}

/// The connection lives until its last handle is dropped, or the host ends it.
#[derive(Clone)]
pub struct TunnelHandle(Arc<Client>);

impl std::fmt::Debug for TunnelHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TunnelHandle")
            .field("phase", &lock(&self.0.tunnel).phase())
            .finish()
    }
}

impl TunnelHandle {
    /// The host's synthetic address; unspecified until its hello came.
    pub fn host_ip(&self) -> Ipv4Addr {
        match lock(&self.0.tunnel).phase() {
            Phase::Up { host, .. } => host,
            _ => Ipv4Addr::UNSPECIFIED,
        }
    }

    /// This connection's peer id; 0 until the host's hello came.
    pub fn peer_id(&self) -> u32 {
        match lock(&self.0.tunnel).phase() {
            Phase::Up { peer, .. } => peer,
            _ => 0,
        }
    }

    pub fn closed(&self) -> bool {
        lock(&self.0.tunnel).closed()
    }

    /// The address the join's QoS lookup asks ([`qos_lookup`] at + 2).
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
        *lock(&self.0.inject) = Some(inject);
    }

    pub(crate) fn stop(&self) {
        lock(&self.0.tunnel).stop();
    }

    pub(crate) fn drain_actor_packets(&self) -> Vec<actor_net::Packet> {
        Vec::new()
    }

    /// A browser never negotiates the actor channel (its upgrade cannot
    /// carry the offer header).
    pub(crate) fn actor_negotiated(&self) -> bool {
        false
    }

    pub(crate) fn send_actor_pick(&self, _payload: Vec<u8>) -> bool {
        false
    }

    pub(crate) fn request_actor_key(&self) -> bool {
        false
    }

    pub(crate) fn send(&self, port: u16, payload: &[u8]) -> Result<usize, u32> {
        lock(&self.0.tunnel).send(port, payload)
    }
}

/// Opens a connection through the page's WebSocket. It returns once the
/// socket is asked for, before the host's hello: [`TunnelHandle::peer_id`]
/// is nonzero once it came, [`TunnelHandle::closed`] says it never will.
pub fn connect_tunnel(url: &str, bearer: &str) -> Result<TunnelHandle, String> {
    let headers = [("Authorization".to_owned(), format!("Bearer {bearer}"))];
    let socket = live_net::page::websocket(url, &headers).map_err(|e| format!("tunnel {url}: {e}"))?;
    let port = NEXT_PORT.fetch_add(4, Ordering::Relaxed);
    let client = Arc::new(Client {
        tunnel: Mutex::new(PageTunnel::open(socket, Instant::now())),
        inject: Mutex::new(None),
        injector: SocketAddrV4::new(INJECTOR_IP, port),
        qos_base: SocketAddrV4::new(QOS_IP, port),
    });
    lock(&TUNNELS).push(Arc::downgrade(&client));
    Ok(TunnelHandle(client))
}

/// Once a frame ([`crate::Hle::tick`]): every connection takes what the
/// page received, and its game datagrams go to the guest's sockets. No
/// tunnel lock is held while they are delivered.
pub(crate) fn pump() {
    let now = Instant::now();
    for client in live() {
        let datagrams = lock(&client.tunnel).pump(now);
        if datagrams.is_empty() {
            continue;
        }
        if let Some(inject) = &*lock(&client.inject) {
            for (port, payload) in datagrams {
                inject(&Injector, port, &payload);
            }
        }
    }
}

/// A QoS lookup for the responder at `address` (+ 2): the connection whose
/// QoS base it is answers it ([`PageTunnel::qos`]); any other address has
/// no responder a browser can reach.
pub(crate) fn qos_lookup(address: SocketAddrV4, request: &[u8]) -> std::io::Result<Vec<u8>> {
    let client = live()
        .into_iter()
        .find(|c| c.qos_base == address)
        .ok_or(std::io::ErrorKind::Unsupported)?;
    let reply = lock(&client.tunnel).qos(request, Instant::now());
    reply
}

/// The region echo's round trip: not measured in the browser.
pub(crate) fn region_echo(_url: &str, _bearer: &str) -> Option<u16> {
    None
}
