use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use live_net::page::{Message, WebSocket};
use live_proto::tunnel::{self, Frame, Kind};

use super::*;

/// The page's socket as the tunnel sees it: what it sent, and what the
/// page has received for it to take.
#[derive(Default)]
struct Page {
    sent: Vec<Message>,
    inbox: VecDeque<Message>,
    closed: bool,
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Page>>);

impl WebSocket for Fake {
    fn send(&mut self, message: Message) -> Result<(), String> {
        let mut page = self.0.lock().unwrap();
        if page.closed {
            return Err("closed".into());
        }
        page.sent.push(message);
        Ok(())
    }
    fn try_recv(&mut self) -> Result<Option<Message>, String> {
        Ok(self.0.lock().unwrap().inbox.pop_front())
    }
    fn close(&mut self) {
        self.0.lock().unwrap().closed = true;
    }
}

impl Fake {
    fn host(&self, kind: Kind, port: u16, peer: u32, payload: &[u8]) {
        let frame = Frame { kind, port, peer, payload: payload.to_vec() };
        self.0.lock().unwrap().inbox.push_back(Message::Binary(tunnel::encode(&frame)));
    }
    fn sent(&self) -> Vec<Frame> {
        std::mem::take(&mut self.0.lock().unwrap().sent)
            .into_iter()
            .map(|m| match m {
                Message::Binary(b) => tunnel::decode(&b).unwrap(),
                other => panic!("the tunnel sends binary frames, not {other:?}"),
            })
            .collect()
    }
    fn closed(&self) -> bool {
        self.0.lock().unwrap().closed
    }
}

const PEER: u32 = 7;

fn up(now: Instant) -> (Fake, PageTunnel) {
    let page = Fake::default();
    let mut t = PageTunnel::open(Box::new(page.clone()), now);
    // The hello may carry an actor version and a datagram offer the
    // browser never asked for.
    let mut hello = vec![10, 77, 0, 9, 1];
    hello.extend(
        tunnel::DatagramOffer { ip: Ipv4Addr::UNSPECIFIED, port: 31200, token: [3; tunnel::DATAGRAM_TOKEN] }.encode(),
    );
    page.host(Kind::Hello, 0, PEER, &hello);
    assert!(t.pump(now).is_empty());
    (page, t)
}

/// The hello goes first and the host's answer brings the tunnel up with
/// its peer id and synthetic address.
#[test]
fn the_hello_goes_first_and_the_hosts_brings_it_up() {
    let now = Instant::now();
    let page = Fake::default();
    let mut t = PageTunnel::open(Box::new(page.clone()), now);
    assert_eq!(t.phase(), Phase::Connecting);
    assert_eq!(page.sent(), vec![Frame { kind: Kind::Hello, port: 0, peer: 0, payload: vec![] }]);
    assert!(t.pump(now).is_empty());
    assert_eq!(t.phase(), Phase::Connecting, "nothing came yet");
    page.host(Kind::Hello, 0, PEER, &[10, 77, 0, 9]);
    t.pump(now);
    assert_eq!(t.phase(), Phase::Up { peer: PEER, host: Ipv4Addr::new(10, 77, 0, 9) });
    let (_, t) = up(now);
    assert_eq!(t.phase(), Phase::Up { peer: PEER, host: Ipv4Addr::new(10, 77, 0, 9) });
}

/// A host that never answers, answers with something else, or peer 0
/// ends the connection.
#[test]
fn no_hello_or_a_wrong_one_closes() {
    let now = Instant::now();
    let page = Fake::default();
    let mut t = PageTunnel::open(Box::new(page.clone()), now);
    t.pump(now + CONNECT_WAIT - Duration::from_millis(1));
    assert!(!t.closed());
    t.pump(now + CONNECT_WAIT);
    assert!(t.closed() && page.closed());

    for (kind, peer, payload) in [
        (Kind::Hello, 0, vec![10, 77, 0, 9]),
        (Kind::Hello, PEER, vec![192, 168, 0, 9]),
        (Kind::Datagram, PEER, vec![10, 77, 0, 9]),
    ] {
        let page = Fake::default();
        let mut t = PageTunnel::open(Box::new(page.clone()), now);
        page.host(kind, 0, peer, &payload);
        t.pump(now);
        assert!(t.closed(), "{kind:?} {peer} {payload:?}");
    }
}

/// Game datagrams go out as peer-0 frames on their channel and come in as
/// (channel, payload), oldest first; one for another peer ends it.
#[test]
fn datagrams_go_both_ways_on_their_channels() {
    let now = Instant::now();
    let (page, mut t) = up(now);
    page.sent();
    assert_eq!(t.send(1, b"out"), Ok(3));
    assert_eq!(page.sent(), vec![Frame { kind: Kind::Datagram, port: 1, peer: 0, payload: b"out".to_vec() }]);
    assert_eq!(t.send(7, b"x"), Err(10022));
    assert_eq!(t.send(0, &[0; MAX_PAYLOAD + 1]), Err(10040));
    page.host(Kind::Datagram, 0, PEER, b"a");
    page.host(Kind::Datagram, 4, PEER, b"b");
    // An actor frame was never negotiated; it is passed over.
    page.host(Kind::Actor, 0, PEER, b"c");
    assert_eq!(t.pump(now), vec![(0, b"a".to_vec()), (4, b"b".to_vec())]);
    page.host(Kind::Datagram, 0, PEER + 1, b"d");
    assert!(t.pump(now).is_empty());
    assert!(t.closed());
    assert_eq!(t.send(1, b"late"), Err(10054));
}

/// The host's bye, or the socket's close, ends it; dropping the tunnel
/// says bye.
#[test]
fn bye_close_and_drop_end_it() {
    let now = Instant::now();
    let (page, mut t) = up(now);
    page.host(Kind::Bye, 0, PEER, &[]);
    t.pump(now);
    assert!(t.closed() && page.closed());

    let (page, mut t) = up(now);
    page.0.lock().unwrap().inbox.push_back(Message::Close(Some((1000, String::new()))));
    t.pump(now);
    assert!(t.closed());

    let (page, t) = up(now);
    page.sent();
    drop(t);
    assert_eq!(page.sent(), vec![Frame { kind: Kind::Bye, port: 0, peer: 0, payload: vec![] }]);
    assert!(page.closed());
}

fn reply_to(request: &[u8], data: &[u8], local: u16) -> Vec<u8> {
    let mut reply = b"H2QOR001".to_vec();
    reply.extend_from_slice(&request[8..16]);
    reply.push(3 | 8);
    reply.extend_from_slice(&1_000_000u32.to_le_bytes());
    reply.extend_from_slice(&(data.len() as u16).to_le_bytes());
    reply.extend_from_slice(data);
    reply.extend_from_slice(&local.to_le_bytes());
    reply
}

/// A QoS lookup asks the host over channel 2 and answers WouldBlock until
/// the host's reply comes; then it answers at once, with the asking
/// lookup's nonce, while the reply is fresh.
#[test]
fn qos_is_asked_over_the_tunnel_and_answered_from_the_newest_reply() {
    let local = live_proto::replication::STOCK;
    let kid = [0x11; 8];
    let now = Instant::now();
    let page = Fake::default();
    let mut t = PageTunnel::open(Box::new(page.clone()), now);
    page.sent();
    let first = crate::qos::encode_lookup(1, kid, local);
    let would_block = |r: io::Result<Vec<u8>>| r.unwrap_err().kind() == io::ErrorKind::WouldBlock;
    assert!(would_block(t.qos(&first, now)));
    assert!(page.sent().is_empty(), "not asked before the hello");

    page.host(Kind::Hello, 0, PEER, &[10, 77, 0, 9]);
    t.pump(now);
    assert!(would_block(t.qos(&first, now)));
    assert_eq!(page.sent(), vec![Frame { kind: Kind::Datagram, port: 2, peer: 0, payload: first.to_vec() }]);
    assert!(would_block(t.qos(&crate::qos::encode_lookup(2, kid, local), now)));
    assert!(page.sent().is_empty(), "asked at most every {QOS_ASK:?}");

    // The reply is the tunnel's own, not a game datagram.
    page.host(Kind::Datagram, 2, PEER, &reply_to(&first, b"desc", local));
    assert!(t.pump(now).is_empty());
    let third = crate::qos::encode_lookup(3, kid, local);
    let later = now + QOS_ASK;
    let reply = t.qos(&third, later).unwrap();
    let info = crate::qos::decode_reply(&reply, third[8..16].try_into().unwrap(), 1, local).unwrap();
    assert_eq!(info.data, b"desc");
    assert_eq!(page.sent().len(), 1, "and asked again for the next call");
    // Another session has no answer; a stale one is no answer.
    assert!(would_block(t.qos(&crate::qos::encode_lookup(4, [0x22; 8], local), later)));
    assert!(would_block(t.qos(&third, now + QOS_FRESH)));
    // A reply nobody asked for is a game datagram on channel 2.
    page.host(Kind::Datagram, 2, PEER, b"not qos");
    assert_eq!(t.pump(later), vec![(2, b"not qos".to_vec())]);
}
