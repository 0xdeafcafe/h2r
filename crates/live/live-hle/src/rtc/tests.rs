use super::*;

use std::{
    sync::mpsc,
    time::Duration,
};

use live_proto::{
    CreatedAccount, Discovery, lxm,
    session::{NewSession, Slots, Visibility},
    sign::{self, AccountRequest, EventBody, KeyPair},
    streams, types,
};
use serde_json::json;

#[test]
fn a_datagram_to_a_peer_goes_on_the_channel_of_its_port_offset() {
    let base: SocketAddrV4 = "198.51.100.7:3074".parse().unwrap();
    assert_eq!(port_offset(base, "198.51.100.7:3074".parse().unwrap()), Some(0));
    assert_eq!(port_offset(base, "198.51.100.7:3080".parse().unwrap()), Some(6));
    assert_eq!(port_offset(base, "198.51.100.7:3081".parse().unwrap()), None);
    assert_eq!(port_offset(base, "198.51.100.8:3075".parse().unwrap()), None);
    assert_eq!(port_offset(base, "198.51.100.7:3073".parse().unwrap()), None);
}

#[test]
fn nothing_is_signalled_without_an_account() {
    let links = Links::new(Options { stun: Vec::new(), host_ips: vec![Ipv4Addr::LOCALHOST] });
    links.set_signer(None);
    // The process's account is not this test's to set; a link opened with
    // it would still need a valid session id.
    assert!(!links.join("not-a-session", &["198.51.100.7:3074".parse().unwrap()]));
    assert_eq!(links.send_to("198.51.100.7:3075".parse().unwrap(), b"x"), None);
}

struct Server {
    embedded: live_server::Embedded,
    dir: std::path::PathBuf,
    agent: ureq::Agent,
    discovery: Discovery,
}

struct Account {
    xuid: live_proto::Xuid,
    key: Arc<KeyPair>,
}

impl Server {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("h2-hle-rtc-{}-{}", std::process::id(), sign::random_id()));
        let embedded = live_server::start_embedded(
            live_server::MEMORY_DB,
            "127.0.0.1:0".parse().unwrap(),
            &dir,
            live_server::http::Site::default(),
        )
        .unwrap();
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();
        let discovery = agent
            .get(&format!("{}/.well-known/h2live.json", embedded.url))
            .call()
            .unwrap()
            .into_json()
            .unwrap();
        Self { embedded, dir, agent, discovery }
    }

    fn api(&self) -> String {
        format!("{}/v1", self.embedded.url)
    }

    fn author(&self, a: &Account) -> String {
        live_proto::Author::Account { xuid: a.xuid, server: self.discovery.id.clone() }.to_string()
    }

    fn bearer(&self, a: &Account, method: &str) -> String {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        format!("Bearer {}", sign::issue_token(&a.key, &self.author(a), &self.discovery.id, method, now))
    }

    fn account(&self, tag: &str) -> Account {
        let key = Arc::new(KeyPair::generate());
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let body = AccountRequest::sign(&key, tag, None, &self.discovery.id, now);
        let created: CreatedAccount = self
            .agent
            .post(&format!("{}/accounts", self.api()))
            .set("content-type", "application/jose")
            .send_string(&body)
            .unwrap()
            .into_json()
            .unwrap();
        let a = Account { xuid: created.xuid, key };
        let jws = EventBody::new(
            &a.key,
            &self.author(&a),
            &streams::presence(a.xuid),
            types::SIGNED_IN,
            json!({"xuid": a.xuid, "state": "online"}),
            time::OffsetDateTime::now_utc(),
        )
        .sign(&a.key);
        self.agent
            .post(&format!("{}/events", self.api()))
            .set("authorization", &self.bearer(&a, lxm::EVENTS_WRITE))
            .send_string(&jws)
            .unwrap();
        a
    }

    /// A public session `host` hosts; its id.
    fn session(&self, host: &Account) -> String {
        let new = NewSession {
            addr: Some("127.0.0.1".parse().unwrap()),
            port: 3074,
            host_address: vec![0; 36],
            slots: Slots { public_filled: 1, public_open: 3, ..Default::default() },
            attributes: Default::default(),
            flags: "custom".into(),
            hopper_id: None,
            map: None,
            name: None,
            language: None,
            visibility: Visibility::Public,
            map_id: None,
            skulls: None,
            campaign: None,
            ping_ms: None,
            variant_ext: None,
            rules: None,
            firefight: None,
            browser: None,
        };
        let created: serde_json::Value = self
            .agent
            .post(&format!("{}/sessions", self.api()))
            .set("authorization", &self.bearer(host, lxm::SESSIONS_WRITE))
            .set("content-type", "application/json")
            .send_string(&serde_json::to_string(&new).unwrap())
            .unwrap()
            .into_json()
            .unwrap();
        created["session_id"].as_str().unwrap().to_owned()
    }

    fn signer(&self, a: &Account) -> Signer {
        Signer::new(&self.api(), &self.discovery.id, a.xuid, a.key.clone())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

type Arrivals = mpsc::Receiver<(SocketAddrV4, u8, Vec<u8>)>;

/// A console's links on loopback, with no STUN, whose datagrams come out
/// of the returned receiver (from the injector's address).
fn console() -> (Arc<Links>, Arrivals) {
    let links = Links::new(Options { stun: Vec::new(), host_ips: vec![Ipv4Addr::LOCALHOST] });
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    links.set_deliver(Arc::new(move |injector: &Injector, channel, payload: &[u8]| {
        let _ = lock(&tx).send((injector.addr(), channel, payload.to_vec()));
    }));
    (links, rx)
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Two native consoles in one public session, a joiner and its host,
/// signal through a real Live server over HTTP and open a str0m data
/// channel on loopback; then the game's datagrams flow both ways, each on
/// its XNet port's channel, the host sees the joiner at a `10.78.x.y`
/// address, and the joiner's QoS lookup is answered by the host's
/// listeners over the link.
#[test]
fn a_joiner_and_its_host_trade_datagrams_over_a_data_channel_signalled_through_live() {
    let server = Server::new();
    let host = server.account("RtcHost");
    let joiner = server.account("RtcJoiner");
    let session = server.session(&host);

    let (host_links, host_rx) = console();
    host_links.set_signer(Some(server.signer(&host)));
    host_links.set_hosted(Some(session.clone()));
    let kid = crate::sessions::wire_id(&session).unwrap();
    let listeners = crate::qos::Listeners::default();
    lock(&listeners).insert(
        kid,
        crate::qos::Listener { enabled: true, bandwidth: 1000, data: b"lobby".to_vec(), data_set: 1 },
    );
    let asked = crate::qos::Asked::default();
    let asked_by = asked.clone();
    host_links.set_answer_qos(Arc::new(move |from: Ipv4Addr, request: &[u8]| {
        let lookup = crate::qos::decode_lookup(request)?;
        crate::qos::answer_lookup(&listeners, &asked_by, from, &lookup, 1)
    }));
    let (joiner_links, joiner_rx) = console();
    joiner_links.set_signer(Some(server.signer(&joiner)));

    // The host as the session read shows it: its XNet base.
    let base: SocketAddrV4 = "198.51.100.7:3074".parse().unwrap();
    assert!(joiner_links.join(&session, &[base]));
    assert!(joiner_links.reaches(base));
    until("the link to open", || {
        joiner_links.phase(base) == Some(Phase::Open) && host_links.open_bases().len() == 1
    });
    let peer = host_links.open_bases()[0];
    assert_eq!(peer, "10.78.0.1:3074".parse().unwrap());

    // Joiner to host on channel 1 (base + 1).
    let to_host = SocketAddrV4::new(*base.ip(), base.port() + 1);
    let mut got = None;
    until("the joiner's datagram", || {
        assert_eq!(joiner_links.send_to(to_host, b"hello host"), Some(Ok(10)));
        got = host_rx.recv_timeout(Duration::from_millis(50)).ok();
        got.is_some()
    });
    let (from, channel, payload) = got.unwrap();
    assert_eq!((channel, payload.as_slice()), (1, &b"hello host"[..]));
    assert_eq!(host_links.source(from, 1), Some("10.78.0.1:3075".parse().unwrap()));

    // Host to joiner, back on channel 1 of the joiner's address.
    let to_joiner = SocketAddrV4::new(*peer.ip(), peer.port() + 1);
    let mut got = None;
    until("the host's datagram", || {
        assert_eq!(host_links.send_to(to_joiner, b"hello joiner"), Some(Ok(12)));
        got = joiner_rx.recv_timeout(Duration::from_millis(50)).ok();
        got.is_some()
    });
    let (from, channel, payload) = got.unwrap();
    assert_eq!((channel, payload.as_slice()), (1, &b"hello joiner"[..]));
    assert_eq!(joiner_links.source(from, 1), Some(SocketAddrV4::new(*base.ip(), 3075)));

    // A QoS lookup rides channel 2 and is answered from the host's side.
    let request = crate::qos::encode_lookup(7, kid, 1);
    let mut answer = None;
    until("the QoS answer", || {
        answer = qos_lookup(base, &request, Duration::from_millis(100)).and_then(Result::ok);
        answer.is_some()
    });
    let info = crate::qos::decode_reply(&answer.unwrap(), request[8..16].try_into().unwrap(), 1, 1).unwrap();
    assert_eq!(info.data, b"lobby");
    assert_eq!(lock(&asked).get(&Ipv4Addr::new(10, 78, 0, 1)), Some(&kid), "asked as the joiner's address");

    // Leaving closes the link on both sides.
    joiner_links.close_session(&session);
    until("both sides to close", || {
        joiner_links.phase(base).is_none() && host_links.open_bases().is_empty()
    });
    assert!(joiner_links.signals_sent() >= 1 && host_links.signals_sent() >= 1);
    drop(server);
}

/// A host that advertises holds Live's notice socket and makes no inbox
/// read but the one after the socket is let in, however many rounds pass;
/// a signal for it is a notice, and the notice one read.
#[test]
fn a_host_reads_its_inbox_only_when_live_says_a_signal_waits() {
    let server = Server::new();
    let host = server.account("RtcQuiet");
    let joiner = server.account("RtcKnock");
    let session = server.session(&host);
    let (host_links, _rx) = console();
    host_links.set_signer(Some(server.signer(&host)));
    host_links.set_hosted(Some(session.clone()));
    until("the notice socket", || {
        host_links.step();
        host_links.listening()
    });
    until("the read after connecting", || {
        host_links.step();
        host_links.inbox_reads() >= 1
    });
    assert_eq!(host_links.inbox_reads(), 1);

    // Rounds with nothing told: no read.
    for _ in 0..60 {
        host_links.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(host_links.inbox_reads(), 1, "no read without a notice");

    // A signal lands in the host's inbox: one read.
    let knock = Outgoing { to: None, link: "k1".into(), signal: Signal::Bye };
    server.signer(&joiner).send(&session, &knock).unwrap();
    until("the read the notice asks for", || {
        host_links.step();
        host_links.inbox_reads() >= 2
    });
    for _ in 0..15 {
        host_links.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(host_links.inbox_reads(), 2, "one notice, one read");

    // Hosting nothing, the socket goes.
    host_links.set_hosted(None);
    host_links.step();
    assert!(!host_links.listening());
    drop(server);
}

/// A player who cannot have the session's map says so to its host, which
/// learns whose refusal it is and opens no link.
#[test]
fn a_refused_players_reason_reaches_the_host() {
    let server = Server::new();
    let host = server.account("RtcLobby");
    let joiner = server.account("RtcRefused");
    let session = server.session(&host);
    let (host_links, _rx) = console();
    host_links.set_signer(Some(server.signer(&host)));
    host_links.set_hosted(Some(session.clone()));
    // This test's own maps: the refusals heard are the process's.
    let map = live_proto::maps::MapId([0x5e; 32]);
    let other = live_proto::maps::MapId([0x5f; 32]);
    assert_eq!(member_refusal(&map), None);

    refusals::send(&server.signer(&joiner), &session, map, "variant_base_missing").unwrap();
    until("the refusal", || {
        host_links.step();
        member_refusal(&map).is_some()
    });
    let refused = member_refusal(&map).unwrap();
    assert_eq!((refused.xuid, refused.gamertag.as_str()), (joiner.xuid, "RtcRefused"));
    assert_eq!(refused.code, "variant_base_missing");
    assert_eq!(member_refusal(&other), None, "the host's map has changed");
    assert!(host_links.open_bases().is_empty());

    // Words are not a refusal's name.
    assert!(refusals::send(&server.signer(&joiner), &session, map, "Words for the host.").is_err());
    drop(server);
}
