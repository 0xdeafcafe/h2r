//! HLE-only QoS side channel. This is not the Xbox encrypted wire protocol.
use live_proto::replication;
use std::{
    collections::BTreeMap,
    io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};
use timeline::host_clock::Instant;
const QUERY: &[u8; 8] = b"H2QOS001";
const REPLY: &[u8; 8] = b"H2QOR001";
pub(crate) const LOOKUP_REQUEST_LEN: usize = 24;
const LOOKUP_REPLY_HEADER: usize = 23;
pub(crate) const MAX_LOOKUP_DATA: usize = 1020;
const VERSION_MARKER: [u8; 2] = *b"RV";

/// One version for the title sockets, tunnel responder and Live worker.
/// Boot selects it before guest execution. Standalone HLE uses stock.
#[derive(Clone, Default)]
pub(crate) struct Version(Arc<OnceLock<u16>>);

impl Version {
    pub(crate) fn set(&self, version: u16) {
        assert!(version != 0, "replication version must be explicit");
        assert!(
            self.0.set(version).is_ok(),
            "replication version is fixed at startup"
        );
    }

    pub(crate) fn get(&self) -> u16 {
        self.0.get().copied().unwrap_or(replication::STOCK)
    }
}

pub(crate) struct Lookup {
    pub nonce: [u8; 8],
    pub kid: [u8; 8],
    version: Option<u16>,
}

pub(crate) fn decode_lookup(input: &[u8]) -> Option<Lookup> {
    if input.len() != LOOKUP_REQUEST_LEN || &input[..8] != QUERY {
        return None;
    }
    let nonce: [u8; 8] = input[8..16].try_into().unwrap();
    Some(Lookup {
        version: (nonce[6..8] == VERSION_MARKER)
            .then(|| u16::from_le_bytes([nonce[4], nonce[5]])),
        nonce,
        kid: input[16..24].try_into().unwrap(),
    })
}

/// Tag the opaque nonce to keep the query recognizable by legacy responders.
/// The response carries its own version beyond the length-delimited title data.
pub(crate) fn encode_lookup(nonce: u32, kid: [u8; 8], version: u16) -> [u8; LOOKUP_REQUEST_LEN] {
    let mut request = [0; LOOKUP_REQUEST_LEN];
    request[..8].copy_from_slice(QUERY);
    request[8..12].copy_from_slice(&nonce.to_le_bytes());
    request[12..14].copy_from_slice(&version.to_le_bytes());
    request[14..16].copy_from_slice(&VERSION_MARKER);
    request[16..24].copy_from_slice(&kid);
    request
}

pub(crate) fn reply_nonce(response: &[u8]) -> Option<[u8; 8]> {
    (response.len() >= LOOKUP_REPLY_HEADER && &response[..8] == REPLY)
        .then(|| response[8..16].try_into().unwrap())
}

/// A co-op ping (docs/live/coop/live-coop.md, "Ping"): magic, nonce, then the
/// sender's own last round trip to us in ms (0: none yet), so the host
/// learns its guest's measurement from the guest's next ping. Answered by
/// any responder, for any sender: it carries nothing but the echo.
const PING: &[u8; 8] = b"H2PNG001";
const PONG: &[u8; 8] = b"H2PNR001";
pub(crate) const PING_LEN: usize = 18;
pub(crate) const PONG_LEN: usize = 16;
/// The session each peer last asked about and got an answer for, by its
/// address: what a peer first heard from on a game channel is joining.
pub(crate) type Asked = Arc<Mutex<BTreeMap<Ipv4Addr, [u8; 8]>>>;
/// What pinging peers reported, by their address: (ms, when).
pub(crate) type Pings = Arc<Mutex<BTreeMap<Ipv4Addr, (u16, Instant)>>>;
pub(crate) fn ping_packet(nonce: u64, report: u16) -> [u8; PING_LEN] {
    let mut p = [0; PING_LEN];
    p[..8].copy_from_slice(PING);
    p[8..16].copy_from_slice(&nonce.to_le_bytes());
    p[16..18].copy_from_slice(&report.to_le_bytes());
    p
}
/// The responder's side of a ping: the echo to send back, after noting
/// what the sender reported.
pub(crate) fn answer_ping(input: &[u8], sender: Ipv4Addr, pings: &Pings) -> Option<[u8; PONG_LEN]> {
    if input.len() != PING_LEN || &input[..8] != PING {
        return None;
    }
    let report = u16::from_le_bytes([input[16], input[17]]);
    if report != 0 {
        pings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(sender, (report, Instant::now()));
    }
    let mut out = [0; PONG_LEN];
    out[..8].copy_from_slice(PONG);
    out[8..16].copy_from_slice(&input[8..16]);
    Some(out)
}
/// One ping to the responder at `address` (the peer's QoS port), reporting
/// `report`: the round trip, if the echo came back within `timeout`.
pub(crate) fn ping(address: SocketAddrV4, report: u16, timeout: Duration) -> Option<Duration> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect(address).ok()?;
    let nonce = NONCE.fetch_add(1, Ordering::Relaxed);
    let started = Instant::now();
    socket.send(&ping_packet(nonce, report)).ok()?;
    let mut input = [0; 64];
    loop {
        let left = timeout.checked_sub(started.elapsed())?;
        socket
            .set_read_timeout(Some(left.max(Duration::from_millis(1))))
            .ok()?;
        let n = socket.recv(&mut input).ok()?;
        if n == PONG_LEN && &input[..8] == PONG && input[8..16] == nonce.to_le_bytes() {
            return Some(started.elapsed());
        }
    }
}
/// Probe the queue's targets concurrently on one socket. Accept an echo
/// only from the endpoint and for the nonce sent for that target.
pub(crate) fn measure(
    candidates: Vec<live_proto::matchmaking::Candidate>,
    timeout: Duration,
) -> std::io::Result<Vec<live_proto::matchmaking::Sample>> {
    use live_proto::matchmaking::Sample;
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    let started = Instant::now();
    let mut pending = BTreeMap::new();
    let mut samples = Vec::with_capacity(candidates.len());
    for target in candidates {
        let addr = SocketAddrV4::new(*target.endpoint.ip(), target.endpoint.port() + 2);
        let nonce = NONCE.fetch_add(1, Ordering::Relaxed);
        let sent = Instant::now();
        if socket.send_to(&ping_packet(nonce, 0), addr).is_ok() {
            pending.insert(nonce, (addr, sent, samples.len()));
        }
        samples.push(Sample {
            target: target.xuid,
            generation: target.generation,
            rtt_ms: None,
        });
    }
    let mut buffer = [0; 64];
    while !pending.is_empty() {
        let Some(left) = timeout.checked_sub(started.elapsed()) else {
            break;
        };
        socket.set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
        let (len, sender) = match socket.recv_from(&mut buffer) {
            Ok(packet) => packet,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => break,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if len != PONG_LEN || &buffer[..8] != PONG {
            continue;
        }
        let nonce = u64::from_le_bytes(buffer[8..16].try_into().unwrap());
        if let Some(&(addr, sent, index)) = pending.get(&nonce)
            && sender == SocketAddr::V4(addr)
        {
            samples[index].rtt_ms = Some(round_trip_ms(sent.elapsed()));
            pending.remove(&nonce);
        }
    }
    Ok(samples)
}

/// A round trip in whole milliseconds as sessions carry it: at least 1.
pub fn round_trip_ms(d: Duration) -> u16 {
    u16::try_from(d.as_millis())
        .unwrap_or(u16::MAX)
        .clamp(1, live_proto::session::PING_MAX_MS)
}
static NONCE: AtomicU64 = AtomicU64::new(1);
#[derive(Clone, Default)]
pub(crate) struct Listener {
    pub enabled: bool,
    pub data: Vec<u8>,
    pub bandwidth: u32,
    /// When its data was last set non-empty (a running count), so the
    /// newest lobby data wins ([`answer`]).
    pub data_set: u64,
}
/// What the responder answers about `kid`: (enabled, bandwidth, data), or
/// None for a session this console doesn't listen for.
///
/// A host's lobby has two ids: the XNKID the title made for its squad and
/// listens on with no data, and the session id the server gave its
/// advertisement, which gets the lobby data. A joining guest probes the
/// squad's id and the title's join (`0x0006f5f5`) fails on no data
/// ("network problems", `error_join_data_decode_failure`). So an enabled
/// listener without data answers with the newest data this console
/// listens with.
pub(crate) fn answer(
    listeners: &BTreeMap<[u8; 8], Listener>,
    kid: &[u8; 8],
) -> Option<(bool, u32, Vec<u8>)> {
    let entry = listeners.get(kid)?;
    if !entry.enabled {
        return Some((false, entry.bandwidth, Vec::new()));
    }
    let data = if entry.data.is_empty() {
        listeners
            .values()
            .filter(|l| l.enabled && !l.data.is_empty())
            .max_by_key(|l| l.data_set)
            .map(|l| l.data.clone())
            .unwrap_or_default()
    } else {
        entry.data.clone()
    };
    Some((true, entry.bandwidth, data))
}

/// Answer Live join preflight on UDP or the dedicated tunnel. Only matching
/// peers receive a title description and contribute a session key hint.
pub(crate) fn answer_lookup(
    listeners: &Listeners,
    asked: &Asked,
    sender: Ipv4Addr,
    lookup: &Lookup,
    local: u16,
) -> Option<Vec<u8>> {
    let (mut enabled, bandwidth, mut data) =
        answer(&listeners.lock().unwrap_or_else(|e| e.into_inner()), &lookup.kid)?;
    match replication::require(local, lookup.version) {
        Ok(()) => {
            asked
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(sender, lookup.kid);
        }
        Err(error) => {
            eprintln!("live: qos: {sender}: {error}");
            enabled = false;
            data.clear();
        }
    }

    let mut response = Vec::with_capacity(LOOKUP_REPLY_HEADER + data.len() + 2);
    response.extend_from_slice(REPLY);
    response.extend_from_slice(&lookup.nonce);
    response.push(if enabled {
        3 | if data.is_empty() { 0 } else { 8 }
    } else {
        7
    });
    response.extend_from_slice(&bandwidth.to_le_bytes());
    response.extend_from_slice(&(data.len() as u16).to_le_bytes());
    response.extend_from_slice(&data);
    if lookup.version.is_some() {
        response.extend_from_slice(&local.to_le_bytes());
    }
    Some(response)
}

#[derive(Default)]
pub(crate) struct Info {
    pub flags: u8,
    pub probes: u16,
    pub rtt: u16,
    pub bandwidth: u32,
    pub data: Vec<u8>,
}
pub(crate) type Listeners = Arc<Mutex<BTreeMap<[u8; 8], Listener>>>;
pub(crate) struct Responder {
    poller: Arc<crate::socket_wait::Poller>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl Responder {
    pub fn start(
        address: SocketAddrV4,
        listeners: Listeners,
        pings: Pings,
        asked: Asked,
        version: Version,
    ) -> std::io::Result<Self> {
        let socket = UdpSocket::bind((address.ip().to_owned(), address.port() + 2))?;
        socket.set_nonblocking(true)?;
        let poller = Arc::new(crate::socket_wait::Poller::new()?);
        let mut ready = crate::socket_wait::SocketWait::new(poller.clone(), None, Some(&socket))?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::Builder::new()
            .name("h2-xnet-qos".into())
            .spawn(move || {
                let mut input = [0; LOOKUP_REQUEST_LEN + 1];
                // Each session a peer asked for that this console doesn't
                // listen for, said once: the usual cause of the title's
                // "network problems" join failure.
                let mut unknown = std::collections::BTreeSet::new();
                while !flag.load(Ordering::Acquire) {
                    let (n, sender) = match socket.recv_from(&mut input) {
                        Ok(packet) => packet,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            if let Err(e) = ready.wait(None)
                                && e.kind() != std::io::ErrorKind::Interrupted
                            {
                                break;
                            }
                            continue;
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    };
                    if n == PING_LEN {
                        if let SocketAddr::V4(v4) = sender
                            && let Some(out) = answer_ping(&input[..n], *v4.ip(), &pings)
                        {
                            let _ = socket.send_to(&out, sender);
                        }
                        continue;
                    }
                    let (SocketAddr::V4(peer), Some(lookup)) =
                        (sender, decode_lookup(&input[..n]))
                    else {
                        continue;
                    };
                    let Some(response) =
                        answer_lookup(&listeners, &asked, *peer.ip(), &lookup, version.get())
                    else {
                        let kid = lookup.kid;
                        if unknown.insert(kid) {
                            let ours: Vec<_> = listeners
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .keys()
                                .map(|k| live_proto::sign::hex(k))
                                .collect();
                            eprintln!(
                                "live: qos: {sender} asked about session {}, which this console \
                                 isn't listening for (listening: {}); no answer",
                                live_proto::sign::hex(&kid),
                                if ours.is_empty() {
                                    "none".to_owned()
                                } else {
                                    ours.join(", ")
                                }
                            );
                        }
                        continue;
                    };
                    let _ = socket.send_to(&response, sender);
                }
            })?;
        Ok(Self {
            poller,
            stop,
            thread: Some(thread),
        })
    }
}
impl Drop for Responder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.poller.notify();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
/// Tries per QoS lookup target. A host under load (three games on one Mac
/// run at a few frames a second) can miss one short window; a host that
/// doesn't listen for the session never answers.
pub(crate) const QUERY_TRIES: u32 = 3;
const QUERY_WAIT: Duration = Duration::from_millis(100);
/// Asks the responder at `address` (its QoS port, + 2) about session
/// `kid`; the error is the last try's.
pub(crate) fn query_why(
    address: SocketAddrV4,
    kid: [u8; 8],
    probes: u16,
    local: u16,
) -> io::Result<Info> {
    let mut last = io::Error::from(io::ErrorKind::TimedOut);
    for _ in 0..QUERY_TRIES {
        match query_once(address, kid, probes, local) {
            Ok(info) => return Ok(info),
            Err(e)
                if e.kind() == io::ErrorKind::ConnectionRefused || version_refusal(&e).is_some() =>
            {
                return Err(e);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Asks `ask` about each of a host's endpoints in order (its LAN address
/// first when it has one, `network::endpoints`) until one answers: the
/// index that answered, if any, and each try's result. A version refusal
/// is an answer too: the host was reached and said no.
pub(crate) fn first_answer(
    order: &[SocketAddrV4],
    mut ask: impl FnMut(SocketAddrV4) -> io::Result<Info>,
) -> (Option<usize>, Vec<io::Result<Info>>) {
    let mut tries = Vec::with_capacity(order.len());
    for (i, &address) in order.iter().enumerate() {
        let result = ask(address);
        let answered = match &result {
            Ok(_) => true,
            Err(e) => version_refusal(e).is_some(),
        };
        tries.push(result);
        if answered {
            return (Some(i), tries);
        }
    }
    (None, tries)
}

/// The first of a host's endpoints (`Session::reach_order`) that answers
/// a join's QoS lookup, with its readiness; the last refusal or `false`
/// when none answers.
pub(crate) fn ready_at(
    order: &[SocketAddrV4],
    kid: [u8; 8],
    local: u16,
) -> (Option<SocketAddrV4>, Result<bool, replication::IncompatibleVersion>) {
    let (answered, mut tries) = first_answer(order, |address| query_why(address, kid, 1, local));
    let reply = tries.pop().unwrap_or_else(|| Err(io::ErrorKind::NotFound.into()));
    (answered.map(|i| order[i]), join_readiness(reply))
}

/// The queue uses the same version check as title-driven Live direct and
/// invited joins. A refusal ends the candidate check before handing it off.
pub(crate) fn ready_to_join(
    address: SocketAddrV4,
    kid: [u8; 8],
    local: u16,
) -> Result<bool, replication::IncompatibleVersion> {
    join_readiness(query_why(address, kid, 1, local))
}

fn join_readiness(reply: io::Result<Info>) -> Result<bool, replication::IncompatibleVersion> {
    match reply {
        Ok(info) => Ok(!info.data.is_empty()),
        Err(error) => match version_refusal(&error) {
            Some(reason) => Err(reason),
            None => Ok(false),
        },
    }
}

pub(crate) fn version_refusal(error: &io::Error) -> Option<replication::IncompatibleVersion> {
    error.get_ref()?.downcast_ref().copied()
}

fn query_once(address: SocketAddrV4, kid: [u8; 8], probes: u16, local: u16) -> io::Result<Info> {
    // The browser has no UDP: a dedicated host's responder is asked over
    // its tunnel, which answers from the newest reply it holds
    // (tunnel_page.rs) or WouldBlock until one comes.
    let request = encode_lookup(NONCE.fetch_add(1, Ordering::Relaxed) as u32, kid, local);
    let nonce = request[8..16].try_into().unwrap();
    // A host reached over a WebRTC link answers over it (rtc/mod.rs).
    if let Some(reply) = crate::rtc::qos_lookup(address, &request, QUERY_WAIT) {
        return decode_reply(&reply?, nonce, probes, local);
    }
    #[cfg(target_arch = "wasm32")]
    let reply = crate::tunnel_client::qos_lookup(address, &request)?;
    #[cfg(not(target_arch = "wasm32"))]
    let mut response = [0; LOOKUP_REPLY_HEADER + MAX_LOOKUP_DATA + 3];
    #[cfg(not(target_arch = "wasm32"))]
    let reply = {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        socket.connect((address.ip().to_owned(), address.port() + 2))?;
        socket.set_read_timeout(Some(QUERY_WAIT))?;
        socket.send(&request)?;
        let len = socket.recv(&mut response)?;
        &response[..len]
    };
    decode_reply(&reply, nonce, probes, local)
}

pub(crate) fn decode_reply(response: &[u8], nonce: [u8; 8], probes: u16, local: u16) -> io::Result<Info> {
    if reply_nonce(response) != Some(nonce) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let data_len = u16::from_le_bytes(response[21..23].try_into().unwrap()) as usize;
    let end = LOOKUP_REPLY_HEADER + data_len;
    if data_len > MAX_LOOKUP_DATA || end > response.len() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let version = match &response[end..] {
        [] => None,
        [low, high] => Some(u16::from_le_bytes([*low, *high])),
        _ => return Err(io::ErrorKind::InvalidData.into()),
    };
    replication::require(local, version)
        .map_err(|e| io::Error::new(io::ErrorKind::Unsupported, e))?;
    Ok(Info {
        flags: response[16],
        probes,
        rtt: 5,
        bandwidth: u32::from_le_bytes(response[17..21].try_into().unwrap()),
        data: response[LOOKUP_REPLY_HEADER..end].to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ping_is_echoed_and_its_report_noted() {
        let pings = Pings::default();
        let sender = Ipv4Addr::new(192, 0, 2, 7);
        let echo = answer_ping(&ping_packet(9, 0), sender, &pings).unwrap();
        assert_eq!(&echo[..8], PONG);
        assert_eq!(echo[8..16], 9u64.to_le_bytes());
        assert!(pings.lock().unwrap().is_empty(), "0 reports nothing");
        answer_ping(&ping_packet(10, 37), sender, &pings).unwrap();
        assert_eq!(pings.lock().unwrap()[&sender].0, 37);
        // Anything else is not a ping.
        assert!(answer_ping(&[0; PING_LEN], sender, &pings).is_none());
        assert!(answer_ping(&ping_packet(1, 1)[..17], sender, &pings).is_none());
    }

    #[test]
    fn matchmaking_measures_the_same_echo_as_coop() {
        use live_proto::{Xuid, matchmaking::Candidate};

        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let base = socket.local_addr().unwrap().port() - 2;
        let responder = std::thread::spawn(move || {
            let mut bytes = [0; PING_LEN];
            let (len, sender) = socket.recv_from(&mut bytes).unwrap();
            let SocketAddr::V4(sender) = sender else { unreachable!() };
            let pings = Pings::default();
            let response = answer_ping(&bytes[..len], *sender.ip(), &pings).unwrap();
            socket.send_to(&response, sender).unwrap();
            assert!(pings.lock().unwrap().is_empty());
        });
        let samples = measure(
            vec![Candidate {
                xuid: Xuid(1),
                endpoint: SocketAddrV4::new(Ipv4Addr::LOCALHOST, base),
                generation: "8000000000000001".into(),
            }],
            Duration::from_secs(2),
        )
        .unwrap();
        responder.join().unwrap();
        assert_eq!(samples[0].target, Xuid(1));
        assert_eq!(samples[0].generation, "8000000000000001");
        assert!(samples[0].rtt_ms.is_some_and(|ms| ms > 0));
    }

    #[test]
    fn a_listener_without_data_answers_with_the_newest_lobby_data() {
        let squad = [0x86, 0x99, 0xd9, 0x7a, 0xea, 0xb8, 0x46, 0xec];
        let session = [0x83, 0xbd, 0x67, 0x94, 0x78, 0x74, 0x7d, 0xf9];
        let old = [0x82, 1, 2, 3, 4, 5, 6, 7];
        let on = |data: &[u8], data_set| Listener {
            enabled: true,
            data: data.to_vec(),
            bandwidth: 7,
            data_set,
        };
        let mut l = BTreeMap::new();
        l.insert(squad, on(&[], 0));
        // Nothing to lend yet: no data.
        assert_eq!(answer(&l, &squad), Some((true, 7, vec![])));
        l.insert(old, on(b"older lobby", 1));
        l.insert(session, on(&[0xab; 172], 2));
        assert_eq!(answer(&l, &squad), Some((true, 7, vec![0xab; 172])));
        assert_eq!(answer(&l, &session).unwrap().2.len(), 172);
        assert_eq!(answer(&l, &old).unwrap().2, b"older lobby");
        // Disabled: no data, and lends none.
        l.get_mut(&session).unwrap().enabled = false;
        assert_eq!(answer(&l, &session), Some((false, 7, vec![])));
        assert_eq!(answer(&l, &squad).unwrap().2, b"older lobby");
        assert_eq!(answer(&l, &[9; 8]), None);
    }

    const JOIN_KID: [u8; 8] = [0x81; 8];
    const JOIN_PEER: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 12);
    const LOBBY: &[u8] = b"synthetic title description";

    fn join_listener() -> Listeners {
        let listeners = Listeners::default();
        listeners.lock().unwrap().insert(
            JOIN_KID,
            Listener {
                enabled: true,
                bandwidth: 1234,
                data: LOBBY.to_vec(),
                data_set: 1,
            },
        );
        listeners
    }

    #[test]
    fn mixed_versions_are_refused_before_replication() {
        use replication::{CREATURE_FULL, CREATURE_PROBE, IncompatibleVersion, STOCK};

        let listeners = join_listener();
        for host in [STOCK, CREATURE_PROBE, CREATURE_FULL] {
            for guest in [STOCK, CREATURE_PROBE, CREATURE_FULL] {
                let asked = Asked::default();
                let request = encode_lookup(73, JOIN_KID, guest);
                let lookup = decode_lookup(&request).unwrap();
                assert_eq!(lookup.version, Some(guest));
                let packet = answer_lookup(&listeners, &asked, JOIN_PEER, &lookup, host).unwrap();
                let result = decode_reply(&packet, lookup.nonce, 1, guest);
                if guest == host {
                    let info = result.unwrap();
                    assert_eq!(info.data, LOBBY);
                    assert_eq!(info.flags, 0xb);
                    assert_eq!(info.bandwidth, 1234);
                    assert_eq!(asked.lock().unwrap().get(&JOIN_PEER), Some(&JOIN_KID));
                } else {
                    // The host refused before publishing any lobby or peer
                    // key data. The joiner also verifies the host's version.
                    assert_eq!(packet[16], 7);
                    assert_eq!(packet[21..23], [0, 0]);
                    assert_eq!(packet.len(), LOOKUP_REPLY_HEADER + 2);
                    assert!(asked.lock().unwrap().is_empty());
                    let reason = result.err().unwrap();
                    assert_eq!(reason.kind(), io::ErrorKind::Unsupported);
                    assert_eq!(
                        reason.get_ref().unwrap().downcast_ref::<IncompatibleVersion>(),
                        Some(&IncompatibleVersion { local: guest, peer: Some(host) })
                    );
                }
            }
        }
    }

    #[test]
    fn legacy_live_lookup_is_explicitly_incompatible_in_both_directions() {
        let listeners = join_listener();
        let asked = Asked::default();
        let mut old_request = encode_lookup(73, JOIN_KID, replication::STOCK);
        old_request[12..16].fill(0);
        let old_lookup = decode_lookup(&old_request).unwrap();
        assert_eq!(old_lookup.version, None);
        let rejection = answer_lookup(
            &listeners,
            &asked,
            JOIN_PEER,
            &old_lookup,
            replication::STOCK,
        )
        .unwrap();
        assert_eq!(rejection[16], 7);
        assert_eq!(rejection.len(), LOOKUP_REPLY_HEADER);
        assert!(asked.lock().unwrap().is_empty());

        let new_request = encode_lookup(73, JOIN_KID, replication::STOCK);
        let new_lookup = decode_lookup(&new_request).unwrap();
        let mut old_reply = answer_lookup(
            &listeners,
            &asked,
            JOIN_PEER,
            &new_lookup,
            replication::STOCK,
        )
        .unwrap();
        // An old responder echoes the same nonce and title data. Its
        // reply has no version after the title payload.
        old_reply.truncate(old_reply.len() - 2);
        let reason = decode_reply(&old_reply, new_lookup.nonce, 1, replication::STOCK)
            .err()
            .unwrap();
        assert_eq!(reason.kind(), io::ErrorKind::Unsupported);
        assert!(reason.to_string().starts_with("replication_version_mismatch"));
    }

    #[test]
    fn queue_join_readiness_preserves_definite_refusals() {
        let mismatch = replication::IncompatibleVersion {
            local: replication::CREATURE_PROBE,
            peer: Some(replication::STOCK),
        };
        assert_eq!(
            join_readiness(Err(io::Error::new(io::ErrorKind::Unsupported, mismatch))),
            Err(mismatch),
        );
        for kind in [io::ErrorKind::TimedOut, io::ErrorKind::Unsupported] {
            assert_eq!(join_readiness(Err(kind.into())), Ok(false));
        }
        assert_eq!(join_readiness(Ok(Info::default())), Ok(false));
        assert_eq!(
            join_readiness(Ok(Info {
                flags: 0xb,
                data: LOBBY.to_vec(),
                ..Info::default()
            })),
            Ok(true),
        );
    }

    #[test]
    fn a_qos_reply_must_match_its_query_and_have_a_complete_version() {
        let listeners = join_listener();
        let asked = Asked::default();
        let request = encode_lookup(73, JOIN_KID, replication::STOCK);
        let lookup = decode_lookup(&request).unwrap();
        let mut reply =
            answer_lookup(&listeners, &asked, JOIN_PEER, &lookup, replication::STOCK).unwrap();
        let wrong_nonce = [0; 8];
        let reason = decode_reply(&reply, wrong_nonce, 1, replication::STOCK)
            .err()
            .unwrap();
        assert_eq!(reason.kind(), io::ErrorKind::InvalidData);
        reply.pop();
        let reason = decode_reply(&reply, lookup.nonce, 1, replication::STOCK)
            .err()
            .unwrap();
        assert_eq!(reason.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_lookup_tries_the_lan_address_then_the_public_one() {
        let lan = SocketAddrV4::new(Ipv4Addr::new(10, 0, 3, 7), 3074);
        let public = SocketAddrV4::new(Ipv4Addr::new(203, 0, 113, 8), 3074);
        let lobby = || Info {
            flags: 0xb,
            data: LOBBY.to_vec(),
            ..Info::default()
        };
        // The LAN address answers: the public one is never asked.
        let mut asked = Vec::new();
        let (at, tries) = first_answer(&[lan, public], |a| {
            asked.push(a);
            Ok(lobby())
        });
        assert_eq!((at, asked.as_slice(), tries.len()), (Some(0), &[lan][..], 1));
        // No answer on the LAN: the public endpoint next.
        let mut asked = Vec::new();
        let (at, tries) = first_answer(&[lan, public], |a| {
            asked.push(a);
            if a == lan {
                Err(io::ErrorKind::TimedOut.into())
            } else {
                Ok(lobby())
            }
        });
        assert_eq!(at, Some(1));
        assert_eq!(asked, [lan, public]);
        assert!(tries[0].is_err() && tries[1].is_ok());
        // A version refusal on the LAN is the host's answer: no second try.
        let refusal = replication::IncompatibleVersion {
            local: replication::STOCK,
            peer: Some(replication::CREATURE_FULL),
        };
        let (at, tries) = first_answer(&[lan, public], |_| {
            Err(io::Error::new(io::ErrorKind::Unsupported, refusal))
        });
        assert_eq!((at, tries.len()), (Some(0), 1));
        // Neither answers: both tried, none answered.
        let (at, tries) = first_answer(&[lan, public], |_| Err(io::ErrorKind::TimedOut.into()));
        assert_eq!((at, tries.len()), (None, 2));
    }

    #[test]
    fn a_join_probes_the_lan_responder_before_the_public_endpoint() {
        // The host's responder on loopback stands in for its LAN address;
        // an unused port for the public one behind a NAT with no hairpin.
        let listeners = join_listener();
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let lan = SocketAddrV4::new(Ipv4Addr::LOCALHOST, socket.local_addr().unwrap().port() - 2);
        let responder = std::thread::spawn(move || {
            let mut input = [0; LOOKUP_REQUEST_LEN];
            let (n, sender) = socket.recv_from(&mut input).unwrap();
            let lookup = decode_lookup(&input[..n]).unwrap();
            let reply = answer_lookup(
                &listeners,
                &Asked::default(),
                JOIN_PEER,
                &lookup,
                replication::STOCK,
            )
            .unwrap();
            socket.send_to(&reply, sender).unwrap();
        });
        let public = SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 1), 9);
        let (at, ready) = ready_at(&[lan, public], JOIN_KID, replication::STOCK);
        responder.join().unwrap();
        assert_eq!(at, Some(lan));
        assert_eq!(ready, Ok(true));
    }

    #[test]
    fn round_trips_are_whole_milliseconds_from_one() {
        assert_eq!(round_trip_ms(Duration::from_micros(300)), 1);
        assert_eq!(round_trip_ms(Duration::from_millis(42)), 42);
        assert_eq!(
            round_trip_ms(Duration::from_secs(60)),
            live_proto::session::PING_MAX_MS
        );
    }
}
