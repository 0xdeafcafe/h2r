//! Packets made by hand, and a responder in memory at the other end.

use std::cell::RefCell;
use std::collections::VecDeque;

use super::*;

const HOST: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 7);
const OTHER: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 7);

fn labels(out: &mut Vec<u8>, name: &[&str]) {
    for label in name {
        out.push(label.len() as u8);
        out.extend(label.as_bytes());
    }
}

fn header(id: u16, flags: u16, questions: u16, answers: u16, additional: u16) -> Vec<u8> {
    [id, flags, questions, answers, 0, additional].iter().flat_map(|w| w.to_be_bytes()).collect()
}

/// A record's type, class (with the bit that replaces older ones), life and
/// data, after its name.
fn record(out: &mut Vec<u8>, kind: u16, ttl: u32, data: &[u8]) {
    out.extend(kind.to_be_bytes());
    out.extend(0x8001_u16.to_be_bytes());
    out.extend(ttl.to_be_bytes());
    out.extend((data.len() as u16).to_be_bytes());
    out.extend(data);
}

/// What a Mac answers a one-shot question with: the question again, the
/// service, and `addresses` of its machine, with names pointing back.
fn lab_answer(id: u16, port: u16, addresses: &[Ipv4Addr]) -> Vec<u8> {
    let mut p = header(id, 0x8400, 1, 1, addresses.len() as u16);
    labels(&mut p, &["Sam's Mac. 2", "_h2lab", "_tcp"]);
    let local = p.len() as u16;
    labels(&mut p, &["local"]);
    p.push(0);
    p.extend(SRV.to_be_bytes());
    p.extend(INTERNET.to_be_bytes());
    p.extend([0xc0, 12]); // the question's name
    let machine = p.len() as u16 + 10 + 6;
    let mut data = vec![0, 0, 0, 0];
    data.extend(port.to_be_bytes());
    labels(&mut data, &["Sams-Mac"]);
    data.extend((0xc000 | local).to_be_bytes());
    record(&mut p, SRV, 10, &data);
    for address in addresses {
        p.extend((0xc000 | machine).to_be_bytes());
        record(&mut p, A, 10, &address.octets());
    }
    p
}

fn machine_answer(id: u16, address: Ipv4Addr, ttl: u32) -> Vec<u8> {
    let mut p = header(id, 0x8400, 0, 1, 0);
    labels(&mut p, &["SAMS-MAC", "local"]);
    p.push(0);
    record(&mut p, A, ttl, &address.octets());
    p
}

/// A network with a responder on it: `answer` gives what it says to each
/// question.
struct Network<F> {
    answer: F,
    asked: RefCell<Vec<Vec<u8>>>,
    coming: RefCell<VecDeque<(Vec<u8>, Ipv4Addr)>>,
}

impl<F: Fn(&[u8]) -> Vec<(Vec<u8>, Ipv4Addr)>> Network<F> {
    fn new(answer: F) -> Self {
        Self { answer, asked: RefCell::default(), coming: RefCell::default() }
    }
}

impl<F: Fn(&[u8]) -> Vec<(Vec<u8>, Ipv4Addr)>> Link for Network<F> {
    fn send(&self, packet: &[u8]) -> io::Result<()> {
        self.asked.borrow_mut().push(packet.to_vec());
        self.coming.borrow_mut().extend((self.answer)(packet));
        Ok(())
    }

    fn receive(&self, packet: &mut [u8]) -> Option<(usize, Ipv4Addr)> {
        let (bytes, from) = self.coming.borrow_mut().pop_front()?;
        packet[..bytes.len()].copy_from_slice(&bytes);
        Some((bytes.len(), from))
    }
}

fn id(question: &[u8]) -> u16 {
    u16::from_be_bytes([question[0], question[1]])
}

/// The type a question asks for.
fn kind(question: &[u8]) -> u16 {
    let at = question.len() - 4;
    u16::from_be_bytes([question[at], question[at + 1]])
}

const SOON: Duration = Duration::from_millis(200);

#[test]
fn a_question_is_one_plain_query() {
    let mut search = Search::lab("Sam's Mac. 2").unwrap();
    search.id = 0x1234;
    let mut wanted = header(0x1234, 0, 1, 0, 0);
    labels(&mut wanted, &["sam's mac. 2", "_h2lab", "_tcp", "local"]);
    wanted.extend([0, 0, 33, 0, 1]);
    assert_eq!(search.question(), wanted);

    for bad in [String::new(), "x".repeat(64)] {
        assert!(Search::lab(&bad).is_err());
    }
    for bad in ["", "a..local", ".local"] {
        assert!(Search::machine(bad, 1).is_err(), "{bad:?}");
    }
    assert!(is_local("Mac.LOCAL.") && is_local("a.b.local"));
    assert!(!is_local("local") && !is_local(".local") && !is_local("mac.example"));
}

#[test]
fn a_lab_is_found_by_its_name_in_one_answer() {
    let network = Network::new(|q: &[u8]| vec![(lab_answer(id(q), 29422, &[OTHER, HOST]), HOST)]);
    // Names are the same in either case, and the address it answered from
    // comes before the first.
    let found = run(&[network], Search::lab("SAM'S MAC. 2").unwrap(), SOON).unwrap();
    assert_eq!(found, SocketAddr::new(HOST.into(), 29422));

    // Behind another address, the first it names is the one to try.
    let network = Network::new(|q: &[u8]| vec![(lab_answer(id(q), 30000, &[OTHER, HOST]), Ipv4Addr::new(203, 0, 113, 1))]);
    let found = run(&[network], Search::lab("Sam's Mac. 2").unwrap(), SOON).unwrap();
    assert_eq!(found, SocketAddr::new(OTHER.into(), 30000));
}

#[test]
fn a_machine_without_an_address_in_the_answer_is_asked_for_at_once() {
    let network = Network::new(|q: &[u8]| match kind(q) {
        SRV => vec![(lab_answer(id(q), 29422, &[]), HOST)],
        A => vec![(machine_answer(id(q), HOST, 10), HOST)],
        other => panic!("asked for {other}"),
    });
    let quiet = Network::new(|_: &[u8]| vec![]);
    let links: [&dyn Link; 2] = [&quiet, &network];
    let found = run(&links, Search::lab("Sam's Mac. 2").unwrap(), SOON).unwrap();
    assert_eq!(found, SocketAddr::new(HOST.into(), 29422));
    let asked: Vec<u16> = network.asked.borrow().iter().map(|q| kind(q)).collect();
    assert_eq!(asked, [SRV, A]);
    assert_eq!(quiet.asked.borrow().len(), 2);

    let network = Network::new(|q: &[u8]| vec![(machine_answer(id(q), HOST, 10), HOST)]);
    let found = run(&[network], Search::machine("sams-mac.local.", 7).unwrap(), SOON).unwrap();
    assert_eq!(found, SocketAddr::new(HOST.into(), 7));
}

impl Link for &dyn Link {
    fn send(&self, packet: &[u8]) -> io::Result<()> {
        (**self).send(packet)
    }

    fn receive(&self, packet: &mut [u8]) -> Option<(usize, Ipv4Addr)> {
        (**self).receive(packet)
    }
}

#[test]
fn other_answers_are_passed_over_and_silence_names_the_typed_address() {
    let network = Network::new(|q: &[u8]| {
        let id = id(q);
        let mut asked = lab_answer(id, 29422, &[HOST]);
        asked[2] = 0; // a question, not an answer
        let mut refused = lab_answer(id, 29422, &[HOST]);
        refused[3] = 3; // no such name
        vec![
            (lab_answer(id.wrapping_add(1), 29422, &[HOST]), HOST),
            (asked, HOST),
            (refused, HOST),
            (machine_answer(id, HOST, 10), HOST),
            (lab_answer(id, 0, &[HOST]), HOST),
            (vec![], HOST),
        ]
    });
    let error = run(&[network], Search::lab("Sam's Mac. 2").unwrap(), SOON).unwrap_err();
    assert!(error.to_string().contains("IP:PORT"), "{error}");

    // Another lab's answer, and addresses that are nobody's.
    let network = Network::new(|q: &[u8]| vec![(lab_answer(id(q), 29422, &[HOST]), HOST)]);
    assert!(run(&[network], Search::lab("Studio").unwrap(), SOON).is_err());
    for address in [Ipv4Addr::LOCALHOST, Ipv4Addr::UNSPECIFIED, Ipv4Addr::BROADCAST, *GROUP.ip()] {
        let network = Network::new(|q: &[u8]| vec![(machine_answer(id(q), address, 10), HOST)]);
        assert!(run(&[network], Search::machine("sams-mac.local", 7).unwrap(), SOON).is_err());
    }
    // A record taken back.
    let network = Network::new(|q: &[u8]| vec![(machine_answer(id(q), HOST, 0), HOST)]);
    assert!(run(&[network], Search::machine("sams-mac.local", 7).unwrap(), SOON).is_err());
}

#[test]
fn a_network_that_cannot_be_asked_is_an_error_only_when_none_can() {
    struct Down;
    impl Link for Down {
        fn send(&self, _: &[u8]) -> io::Result<()> {
            Err(io::ErrorKind::NetworkUnreachable.into())
        }
        fn receive(&self, _: &mut [u8]) -> Option<(usize, Ipv4Addr)> {
            None
        }
    }
    let network = Network::new(|q: &[u8]| vec![(lab_answer(id(q), 29422, &[HOST]), HOST)]);
    let links: [&dyn Link; 2] = [&Down, &network];
    assert!(run(&links, Search::lab("Sam's Mac. 2").unwrap(), SOON).is_ok());
    let error = run(&[Down], Search::lab("Sam's Mac. 2").unwrap(), SOON).unwrap_err();
    assert!(format!("{error:#}").contains("asking the network"), "{error:#}");
}

#[test]
fn a_malformed_packet_is_no_answer() {
    let whole = lab_answer(9, 29422, &[HOST]);
    assert_eq!(records(&whole, 9).unwrap().len(), 2);
    for len in 0..whole.len() {
        assert!(records(&whole[..len], 9).is_none(), "cut at {len}");
    }
    // Every single byte changed: read or refused, never a panic or a hang.
    for at in 0..whole.len() {
        for value in [0, 1, 0x3f, 0x40, 0xc0, 0xff] {
            let mut packet = whole.clone();
            packet[at] = value;
            let _ = records(&packet, 9);
        }
    }
    // A name that points at itself, forwards, or into a loop.
    for pointer in [[0xc0, 12], [0xc0, 14], [0xff, 0xff]] {
        let mut packet = header(9, 0x8400, 0, 1, 0);
        packet.extend(pointer);
        record(&mut packet, A, 10, &HOST.octets());
        assert!(records(&packet, 9).is_none(), "{pointer:?}");
    }
    let mut packet = header(9, 0x8400, 0, 1, 0);
    labels(&mut packet, &["a"]);
    packet.extend([0xc0, 12]);
    record(&mut packet, A, 10, &HOST.octets());
    assert!(records(&packet, 9).is_none());
    // A name longer than any may be.
    let mut packet = header(9, 0x8400, 0, 1, 0);
    let label = "x".repeat(63);
    labels(&mut packet, &[label.as_str(); 4]);
    packet.push(0);
    record(&mut packet, A, 10, &HOST.octets());
    assert!(records(&packet, 9).is_none());
    // An address of the wrong size.
    let mut packet = header(9, 0x8400, 0, 1, 0);
    labels(&mut packet, &["a"]);
    packet.push(0);
    record(&mut packet, A, 10, &[1, 2, 3]);
    assert!(records(&packet, 9).is_none());
}

#[test]
fn this_machines_networks_are_listed_without_its_own_loop() {
    let addresses = networks::addresses().unwrap();
    assert!(addresses.iter().all(|a| !a.is_loopback() && !a.is_unspecified()), "{addresses:?}");
    // The local loop has a socket like any other.
    assert!(networks::socket(Ipv4Addr::LOCALHOST).is_ok());
}
