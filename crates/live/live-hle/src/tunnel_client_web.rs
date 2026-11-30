//! Client end of a dedicated host tunnel, in the browser: not connected.
//!
//! The native client (tunnel_client.rs) holds the tunnel's WebSocket over
//! TCP and rustls with tungstenite, waits on it with `polling` and injects
//! datagrams through a loopback UDP socket. The browser has none of those:
//! its WebSocket is the page's (`live_net::page::websocket`), which delivers
//! whole messages between steps. Until the tunnel runs over that seam,
//! [`connect_tunnel`] reports [`live_net::NOT_CONNECTED`], so a join falls
//! back as it does when the tunnel host cannot be reached
//! (docs/runtime/web-runtime/wasm32-port.md, "Host services").

use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};

use live_proto::tunnel::MAX_PORT;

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

type Inject = Box<dyn Fn(&UdpSocket, u16, &[u8]) + Send + Sync>;

/// A tunnel connection: none is ever made in the browser.
#[derive(Clone, Debug)]
pub struct TunnelHandle {
    never: std::convert::Infallible,
}

impl TunnelHandle {
    pub fn host_ip(&self) -> Ipv4Addr {
        match self.never {}
    }

    pub fn peer_id(&self) -> u32 {
        match self.never {}
    }

    pub fn closed(&self) -> bool {
        match self.never {}
    }

    pub fn qos_base(&self) -> SocketAddrV4 {
        match self.never {}
    }

    pub(crate) fn same_connection(&self, _other: &Self) -> bool {
        match self.never {}
    }

    pub(crate) fn injector(&self) -> SocketAddrV4 {
        match self.never {}
    }

    pub(crate) fn on_datagram(&self, _inject: Inject) {
        match self.never {}
    }

    pub(crate) fn stop(&self) {
        match self.never {}
    }

    pub(crate) fn drain_actor_packets(&self) -> Vec<actor_net::Packet> {
        match self.never {}
    }

    pub(crate) fn actor_negotiated(&self) -> bool {
        match self.never {}
    }

    pub(crate) fn send_actor_pick(&self, _payload: Vec<u8>) -> bool {
        match self.never {}
    }

    pub(crate) fn request_actor_key(&self) -> bool {
        match self.never {}
    }

    pub(crate) fn send(&self, _port: u16, _payload: &[u8]) -> Result<usize, u32> {
        match self.never {}
    }
}

/// Opens a connection: in the browser, reports that there is no transport.
pub fn connect_tunnel(url: &str, _bearer: &str) -> Result<TunnelHandle, String> {
    Err(format!("tunnel {url}: {}", live_net::NOT_CONNECTED))
}

/// The region echo's round trip: none without a transport.
pub(crate) fn region_echo(_url: &str, _bearer: &str) -> Option<u16> {
    None
}
