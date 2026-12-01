//! A dedicated host tunnel over the page's WebSocket (the browser's
//! client end; tunnel_client_web.rs holds it as a `TunnelHandle`). The
//! native client (tunnel_client.rs) owns its socket on a thread and blocks;
//! here nothing blocks and nothing arrives while a step runs: the page
//! queues what the socket received, and [`PageTunnel::pump`] takes it once
//! a frame ([`crate::Hle::tick`]). So the handshake, the QoS lookup and the
//! datagrams all finish over later frames
//! (docs/runtime/web-runtime/web-runtime.md, "Game traffic").
//!
//! The wire is the native one (live_proto::tunnel, docs/live/live-server/dedicated-host/dedicated-host-ops.md,
//! "Host tunnel") with two differences a browser forces: it never offers
//! the actor channel (its upgrade cannot carry the header), so the match
//! uses retail replication, and it never takes the datagram path (it has
//! no UDP); every frame rides the WebSocket.

use std::{
    collections::BTreeMap,
    io,
    net::Ipv4Addr,
    time::Duration,
};

use live_net::page::{Message, WebSocket};
use live_proto::tunnel::{self, Frame, Kind, MAX_PAYLOAD, MAX_PORT};
use timeline::host_clock::Instant;

/// How long the host has to answer the hello.
pub(crate) const CONNECT_WAIT: Duration = Duration::from_secs(5);
/// A QoS answer this young answers a lookup at once.
pub(crate) const QOS_FRESH: Duration = Duration::from_secs(2);
/// A lookup is asked again over the tunnel at most this often.
const QOS_ASK: Duration = Duration::from_millis(250);
/// The tunnel's QoS channel (the host's responder at its XNet base + 2).
const QOS_PORT: u16 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    /// The hello went (or waits for the socket to open); no answer yet.
    Connecting,
    /// The host answered: this connection's peer id and synthetic address.
    Up { peer: u32, host: Ipv4Addr },
    Closed,
}

#[derive(Default)]
struct Qos {
    /// Lookups asked over the tunnel and not answered: nonce to session.
    asked: BTreeMap<[u8; 8], ([u8; 8], Instant)>,
    /// The newest answer per session, and when it came.
    answers: BTreeMap<[u8; 8], (Vec<u8>, Instant)>,
}

pub(crate) struct PageTunnel {
    socket: Box<dyn WebSocket>,
    phase: Phase,
    opened: Instant,
    qos: Qos,
}

impl PageTunnel {
    /// Sends the hello on a freshly opened socket. The page holds it until
    /// the socket opens.
    pub fn open(mut socket: Box<dyn WebSocket>, now: Instant) -> Self {
        let phase = match socket.send(Message::Binary(control(Kind::Hello))) {
            Ok(()) => Phase::Connecting,
            Err(_) => Phase::Closed,
        };
        Self { socket, phase, opened: now, qos: Qos::default() }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn closed(&self) -> bool {
        self.phase == Phase::Closed
    }

    fn close(&mut self) {
        if self.phase != Phase::Closed {
            self.phase = Phase::Closed;
            self.socket.close();
        }
    }

    /// Takes what the page received since the last pump: the hello, QoS
    /// answers, and the game datagrams to deliver (`(port offset, payload)`,
    /// oldest first). A malformed or foreign frame ends the connection, as
    /// the native client's does.
    pub fn pump(&mut self, now: Instant) -> Vec<(u16, Vec<u8>)> {
        let mut out = Vec::new();
        while self.phase != Phase::Closed {
            let message = match self.socket.try_recv() {
                Ok(Some(message)) => message,
                Ok(None) => break,
                Err(_) => {
                    self.close();
                    break;
                }
            };
            match message {
                Message::Binary(bytes) => {
                    if self.frame(&bytes, now, &mut out).is_err() {
                        self.close();
                    }
                }
                Message::Text(_) => {}
                Message::Close(_) => self.close(),
            }
        }
        if self.phase == Phase::Connecting && now.saturating_duration_since(self.opened) >= CONNECT_WAIT {
            self.close();
        }
        out
    }

    fn frame(&mut self, bytes: &[u8], now: Instant, out: &mut Vec<(u16, Vec<u8>)>) -> Result<(), ()> {
        let frame = tunnel::decode(bytes).map_err(drop)?;
        match self.phase {
            Phase::Connecting => {
                // The host's hello: `10.77.x.y`, then an actor channel
                // version or a datagram offer this client never asked for
                // and ignores.
                match (frame.kind, frame.port, frame.peer, frame.payload.as_slice()) {
                    (Kind::Hello, 0, peer, [10, 77, x, y, ..]) if peer != 0 => {
                        self.phase = Phase::Up { peer, host: Ipv4Addr::new(10, 77, *x, *y) };
                        Ok(())
                    }
                    _ => Err(()),
                }
            }
            Phase::Up { peer, .. } => {
                if frame.peer != peer {
                    return Err(());
                }
                match frame.kind {
                    Kind::Datagram if frame.port == QOS_PORT && self.answer(&frame.payload, now) => Ok(()),
                    Kind::Datagram => {
                        out.push((frame.port, frame.payload));
                        Ok(())
                    }
                    Kind::Bye if frame.port == 0 && frame.payload.is_empty() => {
                        self.close();
                        Ok(())
                    }
                    // Never negotiated here: a host has no reason to send it.
                    Kind::Actor => Ok(()),
                    _ => Err(()),
                }
            }
            Phase::Closed => Ok(()),
        }
    }

    /// Keeps a QoS answer to a lookup this tunnel asked; false for any other
    /// datagram on the QoS channel.
    fn answer(&mut self, payload: &[u8], now: Instant) -> bool {
        let Some(nonce) = crate::qos::reply_nonce(payload) else {
            return false;
        };
        let Some((kid, _)) = self.qos.asked.remove(&nonce) else {
            return false;
        };
        self.qos.answers.insert(kid, (payload.to_vec(), now));
        true
    }

    /// One game datagram to the host on channel `port`: the byte count, or
    /// a Winsock error as the native client gives.
    pub fn send(&mut self, port: u16, payload: &[u8]) -> Result<usize, u32> {
        if self.closed() {
            return Err(10054); // WSAECONNRESET
        }
        if port > MAX_PORT {
            return Err(10022);
        }
        if payload.len() > MAX_PAYLOAD {
            return Err(10040); // WSAEMSGSIZE
        }
        let frame = Frame { kind: Kind::Datagram, port, peer: 0, payload: payload.to_vec() };
        match self.socket.send(Message::Binary(tunnel::encode(&frame))) {
            Ok(()) => Ok(payload.len()),
            Err(_) => {
                self.close();
                Err(10054)
            }
        }
    }

    /// A QoS lookup (`request`, as the title's lookup sends it) answered from
    /// the newest answer for its session if it is [`QOS_FRESH`], with the
    /// request's nonce; the lookup also goes to the host (at most every
    /// [`QOS_ASK`]) so a later call has a fresh answer. With no answer yet:
    /// `WouldBlock`.
    pub fn qos(&mut self, request: &[u8], now: Instant) -> io::Result<Vec<u8>> {
        let lookup = crate::qos::decode_lookup(request).ok_or(io::ErrorKind::InvalidInput)?;
        let kid = lookup.kid;
        let up = matches!(self.phase, Phase::Up { .. });
        self.qos
            .asked
            .retain(|_, (_, at)| now.saturating_duration_since(*at) < CONNECT_WAIT);
        let asked_lately = self
            .qos
            .asked
            .values()
            .any(|(k, at)| *k == kid && now.saturating_duration_since(*at) < QOS_ASK);
        if up && !asked_lately && self.qos.asked.len() < 64 {
            let frame = Frame { kind: Kind::Datagram, port: QOS_PORT, peer: 0, payload: request.to_vec() };
            if self.socket.send(Message::Binary(tunnel::encode(&frame))).is_ok() {
                self.qos.asked.insert(lookup.nonce, (kid, now));
            }
        }
        match self.qos.answers.get(&kid) {
            Some((reply, at)) if now.saturating_duration_since(*at) < QOS_FRESH => {
                let mut reply = reply.clone();
                reply[8..16].copy_from_slice(&lookup.nonce);
                Ok(reply)
            }
            _ if self.closed() => Err(io::ErrorKind::ConnectionReset.into()),
            _ => Err(io::ErrorKind::WouldBlock.into()),
        }
    }

    /// Says goodbye and closes.
    pub fn stop(&mut self) {
        if self.phase != Phase::Closed {
            let _ = self.socket.send(Message::Binary(control(Kind::Bye)));
        }
        self.close();
    }
}

impl Drop for PageTunnel {
    fn drop(&mut self) {
        self.stop();
    }
}

fn control(kind: Kind) -> Vec<u8> {
    tunnel::encode(&Frame { kind, port: 0, peer: 0, payload: Vec::new() })
}

#[cfg(test)]
mod tests;
