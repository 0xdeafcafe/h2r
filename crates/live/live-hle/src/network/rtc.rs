//! The title's datagrams to and from WebRTC peers (crate::rtc,
//! docs/live/live-hle/webrtc-peers.md): which peers go over a link, the
//! links' delivery into the bound guest sockets, and the QoS answers a host
//! gives over them.

use super::{Network, Result, Socket, endpoints, hex, host, lock};
use crate::{qos, rtc::Links};
use std::{
    net::{Ipv4Addr, SocketAddrV4},
    sync::Arc,
};

/// Whether this console has no UDP of its own (the browser's sockets).
pub(super) const NO_UDP: bool = cfg!(any(target_arch = "wasm32", feature = "memory-sockets"));

impl Network {
    /// The links of a new network: their datagrams enter the guest socket
    /// bound to `1000 + channel` (as a tunnel's do), and a peer's QoS lookup
    /// is answered from this console's listeners.
    pub(super) fn rtc_links(
        state: &Arc<std::sync::Mutex<super::State>>,
        config: &crate::NetworkConfig,
        listeners: &qos::Listeners,
        asked: &qos::Asked,
        version: &qos::Version,
    ) -> Arc<Links> {
        let links = Links::new(crate::rtc::Options::default());
        let weak = Arc::downgrade(state);
        let config = config.clone();
        links.set_deliver(Arc::new(move |injector, channel, payload| {
            let Some(state) = weak.upgrade() else { return };
            let dest = {
                let state = lock(&state);
                state
                    .sockets
                    .values()
                    .filter(|s| s.host.datagram)
                    .find_map(|s| {
                        let bound = (*lock(&s.bound))?;
                        crate::tunnel_client::channel_destination(&config, bound, u16::from(channel))
                    })
            };
            if let Some(dest) = dest {
                injector.inject(dest, payload);
            }
        }));
        let (listeners, asked, version) = (listeners.clone(), asked.clone(), version.clone());
        links.set_answer_qos(Arc::new(move |from: Ipv4Addr, request: &[u8]| {
            let lookup = qos::decode_lookup(request)?;
            qos::answer_lookup(&listeners, &asked, from, &lookup, version.get())
        }));
        links
    }

    /// Whether the title's traffic to the peer of `xna` goes over a link:
    /// always from a console with no UDP, else only to a browser. Never to
    /// a host this console is tunnelled to, nor to a peer of a host's own
    /// links (those are links already).
    fn rtc_peer(&self, xna: &[u8; 36]) -> bool {
        let Ok(first) = super::endpoint(xna) else { return false };
        if live_proto::rtc::peer_ip(*first.ip()) {
            return false;
        }
        if lock(&self.state)
            .tunnel
            .as_ref()
            .is_some_and(|t| t.advertised() == first)
        {
            return false;
        }
        NO_UDP || live_proto::rtc::browser_xnaddr(xna)
    }

    /// Opens a joiner's link to the host of `xna` for session `kid`, when
    /// its traffic goes over one.
    pub(super) fn rtc_join(&self, xna: &[u8; 36], kid: &[u8; 8]) {
        if self.rtc_peer(xna)
            && !self.hosts_registered_key(&[*kid])
            && !self.rtc.hosts(&hex(kid))
            && let Ok(order) = endpoints(xna)
        {
            self.rtc.join(&hex(kid), &order);
        }
    }

    /// A link's datagram, from its injector: shown as the peer's base +
    /// `offset`.
    pub(super) fn rtc_source(&self, sender: SocketAddrV4, offset: u16) -> SocketAddrV4 {
        self.rtc.source(sender, offset).unwrap_or(sender)
    }

    /// A send to a link's peer: None when `dest` is no link's.
    pub(super) fn rtc_send(&self, socket: &Socket, data: &[u8], dest: SocketAddrV4, flags: i32) -> Option<Result<usize>> {
        if !socket.host.datagram {
            return None;
        }
        if socket.send_shutdown.load(std::sync::atomic::Ordering::Acquire) {
            return self.rtc.injector_for(dest).map(|_| Err(10058)); // WSAESHUTDOWN
        }
        if flags & 1 != 0 {
            return self.rtc.injector_for(dest).map(|_| Err(10045));
        }
        self.rtc.send_to(dest, data)
    }

    /// A datagram socket connected to a link's peer is connected to the
    /// link's injector, so it reads the peer's datagrams; its sends go to
    /// the peer. None when `dest` is no link's.
    pub(super) fn rtc_connect(&self, socket: &Socket, dest: SocketAddrV4) -> Option<Result<()>> {
        if !socket.host.datagram {
            return None;
        }
        let injector = self.rtc.injector_for(dest)?;
        Some(host(socket.host.connect(injector)).map(|()| {
            *lock(&socket.rtc_connection) = Some(dest);
        }))
    }

    /// The peer a socket connected over a link sends to.
    pub(super) fn rtc_connected(&self, socket: &Socket) -> Option<SocketAddrV4> {
        *lock(&socket.rtc_connection)
    }
}
