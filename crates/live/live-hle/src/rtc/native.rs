//! A WebRTC peer natively: str0m (sans-IO) on a thread of its own with one
//! UDP socket for ICE, STUN and the DTLS/SCTP data channel. Its local
//! candidates are the host addresses it is given and, for each STUN server
//! that answers, its public (server reflexive) address. Datagram frames from
//! the peer are handed to `on_frame` on this thread.

use std::{
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, ToSocketAddrs, UdpSocket},
    sync::{
        Arc, Mutex, MutexGuard,
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    time::{Duration, Instant},
};

use live_proto::rtc::{CHANNEL_LABEL, Signal};
use str0m::{
    Candidate, Event, IceConnectionState, Input, Output, Rtc,
    channel::{ChannelConfig, ChannelId, Reliability},
    change::{SdpAnswer, SdpOffer, SdpPendingOffer},
    net::{Protocol, Receive},
};

use super::{OnFrame, Phase, Role, Transport};

/// The longest the thread waits for the socket before it looks at its
/// commands again.
const TICK: Duration = Duration::from_millis(10);
/// How often an unanswered STUN request goes again.
const STUN_AGAIN: Duration = Duration::from_millis(500);
const STUN_TRIES: u32 = 4;

enum Command {
    Signal(Signal),
    Frame(Vec<u8>),
    Close,
}

#[derive(Default)]
struct Shared {
    signals: Vec<Signal>,
    phase: Option<Phase>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) struct NativePeer {
    commands: Sender<Command>,
    shared: Arc<Mutex<Shared>>,
}

impl Transport for NativePeer {
    fn signal(&mut self, signal: Signal) {
        let _ = self.commands.send(Command::Signal(signal));
    }
    fn signals(&mut self) -> Vec<Signal> {
        std::mem::take(&mut lock(&self.shared).signals)
    }
    fn send(&mut self, frame: &[u8]) -> bool {
        self.phase() == Phase::Open && self.commands.send(Command::Frame(frame.to_vec())).is_ok()
    }
    fn received(&mut self) -> Vec<Vec<u8>> {
        Vec::new()
    }
    fn phase(&mut self) -> Phase {
        lock(&self.shared).phase.unwrap_or(Phase::Connecting)
    }
    fn close(&mut self) {
        let _ = self.commands.send(Command::Close);
    }
}

impl Drop for NativePeer {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Close);
    }
}

/// Starts a peer: an offerer makes its offer at once; an answerer waits for
/// the offer.
pub(crate) fn spawn(
    role: Role,
    host_ips: &[Ipv4Addr],
    stun: &[String],
    on_frame: OnFrame,
) -> io::Result<NativePeer> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.set_read_timeout(Some(TICK))?;
    let port = socket.local_addr()?.port();
    let (commands, rx) = mpsc::channel();
    let shared = Arc::new(Mutex::new(Shared::default()));
    let mut peer = Peer {
        rtc: Rtc::builder().set_stats_interval(None).build(Instant::now()),
        socket,
        role,
        local: host_ips
            .iter()
            .map(|ip| SocketAddr::V4(SocketAddrV4::new(*ip, port)))
            .collect(),
        stun: Vec::new(),
        stun_urls: stun.to_vec(),
        pending: None,
        channel: None,
        mid: None,
        shared: shared.clone(),
        on_frame,
        replies: Vec::new(),
        started: Instant::now(),
    };
    for addr in peer.local.clone() {
        if let Ok(c) = Candidate::host(addr, "udp") {
            peer.rtc.add_local_candidate(c);
        }
    }
    std::thread::Builder::new()
        .name("live-rtc-peer".into())
        .spawn(move || peer.run(rx))?;
    Ok(NativePeer { commands, shared })
}

/// `stun:host:port` as an IPv4 address.
fn resolve_stun(url: &str) -> Option<SocketAddr> {
    let host = url.strip_prefix("stun:")?;
    host.to_socket_addrs().ok()?.find(SocketAddr::is_ipv4)
}

struct Peer {
    rtc: Rtc,
    socket: UdpSocket,
    role: Role,
    local: Vec<SocketAddr>,
    /// Each STUN server, how many requests went and the last one's
    /// transaction id and time.
    stun: Vec<(SocketAddr, u32, Option<([u8; 12], Instant)>)>,
    /// The STUN servers, resolved on the peer's thread.
    stun_urls: Vec<String>,
    pending: Option<SdpPendingOffer>,
    channel: Option<ChannelId>,
    /// The data channel's media id, for the candidates sent after the
    /// session description.
    mid: Option<String>,
    shared: Arc<Mutex<Shared>>,
    on_frame: OnFrame,
    replies: Vec<Vec<u8>>,
    started: Instant,
}

impl Peer {
    fn say(&self, signal: Signal) {
        lock(&self.shared).signals.push(signal);
    }

    fn phase(&self, phase: Phase) {
        lock(&self.shared).phase = Some(phase);
    }

    fn run(mut self, rx: Receiver<Command>) {
        self.stun = self
            .stun_urls
            .iter()
            .filter_map(|s| resolve_stun(s))
            .map(|a| (a, 0, None))
            .collect();
        if self.role == Role::Offer {
            let mut api = self.rtc.sdp_api();
            api.add_channel_with_config(ChannelConfig {
                label: CHANNEL_LABEL.into(),
                ordered: false,
                reliability: Reliability::MaxRetransmits { retransmits: 0 },
                negotiated: None,
                protocol: String::new(),
            });
            match api.apply() {
                Some((offer, pending)) => {
                    let sdp = offer.to_sdp_string();
                    self.mid = application_mid(&sdp);
                    self.pending = Some(pending);
                    self.say(Signal::Offer { sdp });
                }
                None => return self.phase(Phase::Closed),
            }
        }
        let mut buf = vec![0u8; 2000];
        loop {
            let Some(timeout) = self.drain() else {
                return self.phase(Phase::Closed);
            };
            loop {
                match rx.try_recv() {
                    Ok(Command::Close) | Err(TryRecvError::Disconnected) => {
                        let _ = self.rtc.close();
                        self.drain();
                        return self.phase(Phase::Closed);
                    }
                    Ok(command) => {
                        if !self.command(command) {
                            return self.phase(Phase::Closed);
                        }
                        if self.drain().is_none() {
                            return self.phase(Phase::Closed);
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
            self.stun_ask();
            let wait = timeout
                .saturating_duration_since(Instant::now())
                .clamp(Duration::from_millis(1), TICK);
            let _ = self.socket.set_read_timeout(Some(wait));
            let input = match self.socket.recv_from(&mut buf) {
                Ok((n, source)) => {
                    if self.stun_answer(source, &buf[..n]) {
                        continue;
                    }
                    let Ok(contents) = buf[..n].try_into() else { continue };
                    let destination = self.local.first().copied().unwrap_or(source);
                    Input::Receive(
                        Instant::now(),
                        Receive { proto: Protocol::Udp, source, destination, contents },
                    )
                }
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    Input::Timeout(Instant::now())
                }
                Err(_) => return self.phase(Phase::Closed),
            };
            if self.rtc.accepts(&input) && self.rtc.handle_input(input).is_err() {
                return self.phase(Phase::Closed);
            }
        }
    }

    /// One mutation from the link; false when the peer cannot go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Frame(frame) => {
                if let Some(id) = self.channel
                    && let Some(mut channel) = self.rtc.channel(id)
                {
                    // A full send buffer drops it, as UDP would.
                    let _ = channel.write(true, &frame);
                }
                true
            }
            Command::Signal(Signal::Offer { sdp }) if self.role == Role::Answer && self.mid.is_none() => {
                let Ok(offer) = SdpOffer::from_sdp_string(&sdp) else { return false };
                match self.rtc.sdp_api().accept_offer(offer) {
                    Ok(answer) => {
                        let sdp = answer.to_sdp_string();
                        self.mid = application_mid(&sdp);
                        self.say(Signal::Answer { sdp });
                        true
                    }
                    Err(_) => false,
                }
            }
            Command::Signal(Signal::Answer { sdp }) if self.role == Role::Offer => {
                let (Some(pending), Ok(answer)) = (self.pending.take(), SdpAnswer::from_sdp_string(&sdp)) else {
                    return false;
                };
                self.rtc.sdp_api().accept_answer(pending, answer).is_ok()
            }
            Command::Signal(Signal::Candidate { candidate, .. }) => {
                // A browser's mDNS (`.local`) candidate does not parse and
                // is passed over: its public one comes too.
                if let Ok(c) = Candidate::from_sdp_string(&candidate)
                    && c.addr().is_ipv4()
                {
                    self.rtc.add_remote_candidate(c);
                }
                true
            }
            Command::Signal(Signal::Bye) => false,
            // A second offer or answer, or one for the other role.
            Command::Signal(_) => true,
            Command::Close => false,
        }
    }

    /// Takes every output until the next timeout; None once the peer is gone.
    fn drain(&mut self) -> Option<Instant> {
        loop {
            let output = self.rtc.poll_output().ok()?;
            match output {
                Output::Timeout(t) => {
                    for reply in std::mem::take(&mut self.replies) {
                        if let Some(id) = self.channel
                            && let Some(mut channel) = self.rtc.channel(id)
                        {
                            let _ = channel.write(true, &reply);
                        }
                    }
                    if !self.rtc.is_alive() {
                        return None;
                    }
                    if self.channel.is_none() && self.started.elapsed() > super::CONNECT_WAIT {
                        return None;
                    }
                    return Some(t);
                }
                Output::Transmit(t) => {
                    let _ = self.socket.send_to(&t.contents, t.destination);
                }
                Output::Event(event) => match event {
                    Event::ChannelOpen(id, label) if label == CHANNEL_LABEL => {
                        self.channel = Some(id);
                        self.phase(Phase::Open);
                    }
                    Event::ChannelData(data) if Some(data.id) == self.channel && data.binary => {
                        let replies = &mut self.replies;
                        (self.on_frame)(&data.data, &mut |reply| replies.push(reply));
                    }
                    Event::ChannelClose(id) if Some(id) == self.channel => return None,
                    Event::IceConnectionStateChange(IceConnectionState::Disconnected) if self.channel.is_some() => {
                        // ICE may recover; str0m ends the peer if it does not.
                    }
                    Event::Closed => return None,
                    _ => {}
                },
            }
        }
    }

    /// Asks each STUN server (again) for this socket's public address.
    fn stun_ask(&mut self) {
        let now = Instant::now();
        for (server, tries, last) in &mut self.stun {
            let due = match last {
                None => *tries == 0,
                Some((_, at)) => now.duration_since(*at) >= STUN_AGAIN && *tries < STUN_TRIES,
            };
            if !due {
                continue;
            }
            let id: [u8; 12] = std::array::from_fn(|_| fastrand_byte());
            let _ = self.socket.send_to(&stun_request(id), *server);
            *tries += 1;
            *last = Some((id, now));
        }
    }

    /// A STUN server's answer: its mapped address becomes a server reflexive
    /// candidate, sent to the peer. False for any other datagram.
    fn stun_answer(&mut self, source: SocketAddr, datagram: &[u8]) -> bool {
        let Some(i) = self.stun.iter().position(|(s, ..)| *s == source) else {
            return false;
        };
        let Some((id, _)) = self.stun[i].2 else { return false };
        let Some(mapped) = stun_mapped(datagram, &id) else { return false };
        // Answered: no more requests to it.
        self.stun[i].1 = STUN_TRIES;
        self.stun[i].2 = None;
        let Some(base) = self.local.first().copied() else { return true };
        if self.local.contains(&mapped) {
            return true;
        }
        if let Ok(c) = Candidate::server_reflexive(mapped, base, "udp") {
            let line = c.to_sdp_string();
            self.rtc.add_local_candidate(c);
            self.say(Signal::Candidate { candidate: line, mid: self.mid.clone() });
        }
        true
    }
}

/// The `a=mid:` of the `m=application` section.
pub(crate) fn application_mid(sdp: &str) -> Option<String> {
    let section = &sdp[sdp.find("m=application")?..];
    let end = section[1..].find("\nm=").map_or(section.len(), |i| i + 1);
    section[..end]
        .lines()
        .find_map(|l| l.trim().strip_prefix("a=mid:"))
        .map(str::to_owned)
}

const STUN_MAGIC: [u8; 4] = [0x21, 0x12, 0xa4, 0x42];

/// A STUN binding request with no attributes (RFC 5389).
pub(crate) fn stun_request(id: [u8; 12]) -> [u8; 20] {
    let mut m = [0u8; 20];
    m[..2].copy_from_slice(&1u16.to_be_bytes());
    m[4..8].copy_from_slice(&STUN_MAGIC);
    m[8..].copy_from_slice(&id);
    m
}

/// A binding success's XOR-MAPPED-ADDRESS (or MAPPED-ADDRESS), IPv4, for
/// the request `id`.
pub(crate) fn stun_mapped(m: &[u8], id: &[u8; 12]) -> Option<SocketAddr> {
    if m.len() < 20 || m[..2] != [0x01, 0x01] || m[4..8] != STUN_MAGIC || &m[8..20] != id {
        return None;
    }
    let len = u16::from_be_bytes([m[2], m[3]]) as usize;
    let attrs = m.get(20..20 + len)?;
    let mut at = 0;
    let mut plain = None;
    while at + 4 <= attrs.len() {
        let kind = u16::from_be_bytes([attrs[at], attrs[at + 1]]);
        let n = u16::from_be_bytes([attrs[at + 2], attrs[at + 3]]) as usize;
        let v = attrs.get(at + 4..at + 4 + n)?;
        if v.len() >= 8 && v[1] == 1 {
            let port = u16::from_be_bytes([v[2], v[3]]);
            let ip = [v[4], v[5], v[6], v[7]];
            match kind {
                0x0020 => {
                    let port = port ^ 0x2112;
                    let ip = std::array::from_fn::<u8, 4, _>(|i| ip[i] ^ STUN_MAGIC[i]);
                    return Some(SocketAddr::new(IpAddr::V4(ip.into()), port));
                }
                0x0001 => plain = Some(SocketAddr::new(IpAddr::V4(ip.into()), port)),
                _ => {}
            }
        }
        at += 4 + n.div_ceil(4) * 4;
    }
    plain
}

fn fastrand_byte() -> u8 {
    crate::network::random(1).ok().and_then(|b| b.first().copied()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stun_answer_gives_the_xor_mapped_address() {
        let id = [7u8; 12];
        let req = stun_request(id);
        assert_eq!(&req[..2], &[0, 1]);
        let mut m = vec![0x01, 0x01, 0, 12];
        m.extend_from_slice(&STUN_MAGIC);
        m.extend_from_slice(&id);
        // XOR-MAPPED-ADDRESS 203.0.113.9:40000
        m.extend_from_slice(&[0x00, 0x20, 0, 8, 0, 1]);
        m.extend_from_slice(&(40000u16 ^ 0x2112).to_be_bytes());
        for (i, b) in [203u8, 0, 113, 9].iter().enumerate() {
            m.push(b ^ STUN_MAGIC[i]);
        }
        assert_eq!(stun_mapped(&m, &id), Some("203.0.113.9:40000".parse().unwrap()));
        assert_eq!(stun_mapped(&m, &[8; 12]), None);
    }

    #[test]
    fn the_data_channel_mid_is_read_from_its_section() {
        let sdp = "v=0\r\nm=audio 9 UDP 0\r\na=mid:a\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\na=mid:1\r\n";
        assert_eq!(application_mid(sdp).as_deref(), Some("1"));
        assert_eq!(application_mid("v=0\r\n"), None);
    }

    #[test]
    fn a_browsers_candidate_line_parses_and_its_mdns_one_does_not() {
        let chrome = "candidate:842163049 1 udp 1677729535 203.0.113.7 54321 typ srflx raddr 0.0.0.0 rport 0 generation 0 ufrag sBk1 network-cost 999";
        let c = Candidate::from_sdp_string(chrome).unwrap();
        assert_eq!(c.addr(), "203.0.113.7:54321".parse().unwrap());
        let mdns = "candidate:1 1 udp 2122260223 9b36eaac-bb2e-49bb-bb78-21c41c499900.local 54321 typ host generation 0";
        assert!(Candidate::from_sdp_string(mdns).is_err());
    }
}
