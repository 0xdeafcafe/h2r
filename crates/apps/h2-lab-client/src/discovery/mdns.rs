//! A lookup on the local network with no system service behind it: one
//! multicast DNS question (RFC 6762, a "one-shot" query from a port of our
//! own, which a responder answers directly) on every network this machine
//! is on. It learns an IPv4 address and nothing else. Whatever answers is
//! not trusted: the pinned key decides who is there.
//!
//! The lab's listener binds IPv4 unless it is told otherwise. A host on
//! IPv6 is reached by its typed address.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};

mod networks;

const SERVICE: [&str; 3] = ["_h2lab", "_tcp", "local"];
const PORT: u16 = 5353;
const GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), PORT);
/// How long a lookup goes on, as long as the system's on macOS.
const TIMEOUT: Duration = Duration::from_secs(4);
/// A question or its answer may be lost. Windows' firewall also lets
/// direct answers to a multicast in for only a few seconds.
const ASK_AGAIN: Duration = Duration::from_secs(1);
/// How long each network's socket is listened to in turn.
const TURN: Duration = Duration::from_millis(20);
/// The most a multicast DNS packet may hold.
const PACKET_MAX: usize = 9000;

const A: u16 = 1;
const SRV: u16 = 33;
const INTERNET: u16 = 1;

/// The address of the lab that calls itself `name`.
pub fn resolve(name: &str) -> Result<SocketAddr> {
    look(Search::lab(name)?)
}

/// The address of the machine `name`, a `.local` one.
pub fn host_address(name: &str, port: u16) -> Result<SocketAddr> {
    look(Search::machine(name, port)?)
}

pub fn is_local(name: &str) -> bool {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    name.strip_suffix(".local").is_some_and(|rest| !rest.is_empty())
}

fn look(search: Search) -> Result<SocketAddr> {
    let sockets: Vec<UdpSocket> = networks::addresses()
        .context("listing this machine's networks")?
        .into_iter()
        .filter_map(|address| networks::socket(address).ok())
        .collect();
    ensure!(!sockets.is_empty(), "this machine is on no IPv4 network");
    for socket in &sockets {
        socket.set_read_timeout(Some(TURN))?;
    }
    run(&sockets, search, TIMEOUT)
}

/// One network to ask on.
trait Link {
    fn send(&self, packet: &[u8]) -> io::Result<()>;
    /// The next packet and who sent it, `None` when none came for a while.
    fn receive(&self, packet: &mut [u8]) -> Option<(usize, Ipv4Addr)>;
}

impl Link for UdpSocket {
    fn send(&self, packet: &[u8]) -> io::Result<()> {
        self.send_to(packet, GROUP).map(drop)
    }

    fn receive(&self, packet: &mut [u8]) -> Option<(usize, Ipv4Addr)> {
        match self.recv_from(packet) {
            // Answers come from the multicast DNS port, whoever sends them.
            Ok((len, SocketAddr::V4(from))) if from.port() == PORT => Some((len, *from.ip())),
            Ok(_) => None,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => None,
            // One network's trouble is not the others'. Don't spin on it.
            Err(_) => {
                std::thread::sleep(TURN);
                None
            }
        }
    }
}

fn run(links: &[impl Link], mut search: Search, limit: Duration) -> Result<SocketAddr> {
    let deadline = Instant::now() + limit;
    let mut ask_at = Instant::now();
    let mut packet = vec![0; PACKET_MAX];
    loop {
        let now = Instant::now();
        ensure!(
            now < deadline,
            "nothing on this network answered to that name; give its address instead, as IP or IP:PORT"
        );
        if now >= ask_at {
            let question = search.question();
            let mut failed = None;
            let mut sent = false;
            for link in links {
                match link.send(&question) {
                    Ok(()) => sent = true,
                    Err(e) => failed = Some(e),
                }
            }
            if let Some(e) = failed.filter(|_| !sent) {
                return Err(e).context("asking the network for the name");
            }
            ask_at = now + ASK_AGAIN;
        }
        for link in links {
            let Some((len, from)) = link.receive(&mut packet) else { continue };
            match search.learn(&packet[..len], from) {
                Some(Learnt::Address(address)) => return Ok(address),
                // Its machine's address was not in the answer: ask at once.
                Some(Learnt::Machine) => ask_at = Instant::now(),
                None => {}
            }
        }
    }
}

/// A name's labels in lower case: names are the same in either.
type Name = Vec<Vec<u8>>;

fn name(labels: &[&str]) -> Result<Name> {
    let bytes: usize = labels.iter().map(|label| label.len() + 1).sum();
    ensure!(
        bytes < 255 && labels.iter().all(|label| (1..=63).contains(&label.len())),
        "{:?} is no network name",
        labels.join(".")
    );
    Ok(labels.iter().map(|label| label.as_bytes().to_ascii_lowercase()).collect())
}

/// What is looked for, and how far it has got.
struct Search {
    /// Told from the answers to someone else's question.
    id: u16,
    service: Option<Name>,
    machine: Option<(Name, u16)>,
}

#[derive(Debug, PartialEq)]
enum Learnt {
    /// Which machine the lab is on.
    Machine,
    Address(SocketAddr),
}

impl Search {
    fn lab(instance: &str) -> Result<Self> {
        // One label, dots and spaces included.
        let [service, protocol, domain] = SERVICE;
        Ok(Self {
            id: new_id()?,
            service: Some(name(&[instance, service, protocol, domain])?),
            machine: None,
        })
    }

    fn machine(host: &str, port: u16) -> Result<Self> {
        let labels: Vec<&str> = host.trim_end_matches('.').split('.').collect();
        Ok(Self {
            id: new_id()?,
            service: None,
            machine: Some((name(&labels)?, port)),
        })
    }

    fn question(&self) -> Vec<u8> {
        let (name, kind) = match (&self.machine, &self.service) {
            (Some((name, _)), _) => (name, A),
            (None, Some(name)) => (name, SRV),
            (None, None) => unreachable!("a search looks for something"),
        };
        let mut packet = Vec::new();
        // No flags, one question, no records.
        for word in [self.id, 0, 1, 0, 0, 0] {
            packet.extend(word.to_be_bytes());
        }
        for label in name {
            packet.push(label.len() as u8);
            packet.extend(label);
        }
        packet.push(0);
        packet.extend(kind.to_be_bytes());
        packet.extend(INTERNET.to_be_bytes());
        packet
    }

    /// Takes in one packet `from` a machine. Anything that is no answer to
    /// this search is passed over.
    fn learn(&mut self, packet: &[u8], from: Ipv4Addr) -> Option<Learnt> {
        let records = records(packet, self.id)?;
        let mut learnt = None;
        if self.machine.is_none() {
            self.machine = records.iter().find_map(|record| match &record.data {
                Data::Service { port, machine } if Some(&record.name) == self.service.as_ref() => {
                    Some((machine.clone(), *port))
                }
                _ => None,
            });
            learnt = self.machine.as_ref().map(|_| Learnt::Machine);
        }
        let (machine, port) = self.machine.as_ref()?;
        let addresses: Vec<Ipv4Addr> = records
            .iter()
            .filter(|record| record.name == *machine)
            .filter_map(|record| match record.data {
                Data::Address(address) => Some(address),
                _ => None,
            })
            .collect();
        // A machine on several networks names them all. The one it answered
        // from is one that reaches here.
        let address = addresses.iter().find(|a| **a == from).or(addresses.first());
        match address {
            Some(address) => Some(Learnt::Address(SocketAddr::new(IpAddr::V4(*address), *port))),
            None => learnt,
        }
    }
}

fn new_id() -> Result<u16> {
    crate::lan::random().map(u16::from_ne_bytes)
}

struct Record {
    name: Name,
    data: Data,
}

enum Data {
    Service { port: u16, machine: Name },
    Address(Ipv4Addr),
    Other,
}

/// The records of an answer to question `id`. `None` for any other packet
/// and for a malformed one.
fn records(packet: &[u8], id: u16) -> Option<Vec<Record>> {
    let mut reader = Reader { packet, at: 0 };
    let answers = reader.u16()?;
    let flags = reader.u16()?;
    // An answer, to a plain query, with no error.
    if answers != id || flags & 0xf80f != 0x8000 {
        return None;
    }
    let questions = reader.u16()?;
    let count = u32::from(reader.u16()?) + u32::from(reader.u16()?) + u32::from(reader.u16()?);
    for _ in 0..questions {
        reader.name()?;
        reader.take(4)?;
    }
    let mut records = Vec::new();
    for _ in 0..count {
        let name = reader.name()?;
        let kind = reader.u16()?;
        // The top bit says the record replaces older ones.
        let class = reader.u16()? & 0x7fff;
        let lives = reader.take(4)? != [0; 4];
        let len = usize::from(reader.u16()?);
        let end = reader.at + len;
        if end > packet.len() {
            return None;
        }
        // A record that lives no time takes an earlier one back.
        let data = match kind {
            SRV if class == INTERNET && lives => {
                reader.take(4)?; // priority and weight
                let port = reader.u16()?;
                let machine = reader.name()?;
                if port == 0 || machine.is_empty() || reader.at != end {
                    return None;
                }
                Data::Service { port, machine }
            }
            A if class == INTERNET && lives => {
                let address = Ipv4Addr::from(<[u8; 4]>::try_from(packet.get(reader.at..end)?).ok()?);
                if address.is_loopback() || address.is_unspecified() || address.is_multicast() || address.is_broadcast() {
                    Data::Other
                } else {
                    Data::Address(address)
                }
            }
            _ => Data::Other,
        };
        reader.at = end;
        records.push(Record { name, data });
    }
    Some(records)
}

struct Reader<'a> {
    packet: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let bytes = self.packet.get(self.at..self.at.checked_add(len)?)?;
        self.at += len;
        Some(bytes)
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }

    /// A name, whose end may be a pointer to one earlier in the packet.
    fn name(&mut self) -> Option<Name> {
        let mut labels = Vec::new();
        let mut at = self.at;
        // Where the packet goes on, once a pointer has led away from it.
        let mut after = None;
        // A pointer leads further back than the last, so reading ends.
        let mut before = self.at;
        let mut bytes = 0;
        loop {
            let len = usize::from(*self.packet.get(at)?);
            match len >> 6 {
                0 if len == 0 => {
                    self.at = after.unwrap_or(at + 1);
                    return Some(labels);
                }
                0 => {
                    bytes += len + 1;
                    if bytes >= 255 {
                        return None;
                    }
                    labels.push(self.packet.get(at + 1..at + 1 + len)?.to_ascii_lowercase());
                    at += 1 + len;
                }
                3 => {
                    let to = ((len & 0x3f) << 8) | usize::from(*self.packet.get(at + 1)?);
                    if to >= before {
                        return None;
                    }
                    after.get_or_insert(at + 2);
                    before = to;
                    at = to;
                }
                _ => return None,
            }
        }
    }
}

#[cfg(test)]
mod tests;
