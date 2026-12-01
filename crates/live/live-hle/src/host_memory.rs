//! The browser's socket adapter (host.rs's API, in memory). A browser has
//! no UDP or TCP sockets, but the title will not offer Xbox Live unless its
//! own sockets open: here every datagram socket opens, binds (port 0 takes
//! a free one) and sends. A datagram to a port bound in this process
//! arrives there (the title's sockets talking to each other); any other is
//! dropped, as UDP may drop it. Stream sockets open but refuse to connect.
//! [`deliver`] puts a datagram from outside (a tunnel, docs/live/live-server/dedicated-host/dedicated-host.md)
//! on a bound port. Nothing blocks: an empty socket answers WouldBlock and
//! [`wait`] answers at once. Used on wasm32, and natively with feature
//! `memory-sockets` (docs/runtime/web-runtime/web-runtime.md, "The network").
use std::{
    collections::{BTreeMap, VecDeque},
    io,
    net::{Ipv4Addr, SocketAddrV4},
    sync::{Arc, Mutex, MutexGuard, Weak},
};

/// Datagrams a socket keeps unread; past that the newest are dropped, as a
/// full UDP receive buffer drops them.
const QUEUE: usize = 256;
/// Where port 0 binds from (the IANA dynamic range).
const EPHEMERAL: u16 = 49152;

#[derive(Default)]
struct Inner {
    local: Option<SocketAddrV4>,
    peer: Option<SocketAddrV4>,
    queue: VecDeque<(Vec<u8>, SocketAddrV4)>,
    closed: bool,
    options: BTreeMap<u8, i32>,
}

type Shared = Arc<Mutex<Inner>>;

/// The bound datagram sockets by port, for loopback and [`deliver`].
static PORTS: Mutex<BTreeMap<u16, Weak<Mutex<Inner>>>> = Mutex::new(BTreeMap::new());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn bound(port: u16) -> Option<Shared> {
    let mut ports = lock(&PORTS);
    let found = ports.get(&port).and_then(Weak::upgrade);
    if found.is_none() {
        ports.remove(&port);
    }
    found
}

/// Queues `data` from `from` on the datagram socket bound to `port`: false
/// when none is, or its queue is full.
pub fn deliver(port: u16, data: &[u8], from: SocketAddrV4) -> bool {
    let Some(socket) = bound(port) else { return false };
    let mut s = lock(&socket);
    if s.closed || s.queue.len() >= QUEUE {
        return false;
    }
    s.queue.push_back((data.to_vec(), from));
    true
}

pub struct Socket {
    pub datagram: bool,
    inner: Shared,
}

impl Drop for Socket {
    fn drop(&mut self) {
        if let Some(local) = lock(&self.inner).local {
            let mut ports = lock(&PORTS);
            if ports.get(&local.port()).is_some_and(|w| w.ptr_eq(&Arc::downgrade(&self.inner))) {
                ports.remove(&local.port());
            }
        }
    }
}

impl Socket {
    pub fn new(datagram: bool) -> io::Result<Self> {
        Ok(Self { datagram, inner: Shared::default() })
    }
    pub fn low_delay(&self) -> io::Result<()> {
        Ok(())
    }
    pub fn bind(&self, a: SocketAddrV4) -> io::Result<()> {
        let mut s = lock(&self.inner);
        if s.local.is_some() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "already bound"));
        }
        let mut ports = lock(&PORTS);
        ports.retain(|_, w| w.strong_count() > 0);
        let port = if a.port() != 0 {
            if self.datagram && ports.contains_key(&a.port()) {
                return Err(io::ErrorKind::AddrInUse.into());
            }
            a.port()
        } else {
            (EPHEMERAL..=u16::MAX)
                .find(|p| !ports.contains_key(p))
                .ok_or(io::Error::from(io::ErrorKind::AddrInUse))?
        };
        if self.datagram {
            ports.insert(port, Arc::downgrade(&self.inner));
        }
        s.local = Some(SocketAddrV4::new(*a.ip(), port));
        Ok(())
    }
    pub fn connect(&self, a: SocketAddrV4) -> io::Result<()> {
        if !self.datagram {
            return Err(io::ErrorKind::ConnectionRefused.into());
        }
        lock(&self.inner).peer = Some(a);
        Ok(())
    }
    pub fn nonblocking(&self, _on: bool) -> io::Result<()> {
        Ok(())
    }
    pub fn available(&self) -> io::Result<u32> {
        Ok(lock(&self.inner).queue.front().map_or(0, |(d, _)| d.len() as u32))
    }
    pub fn send(&self, data: &[u8], target: Option<SocketAddrV4>, _flags: i32) -> io::Result<usize> {
        let (from, to) = {
            let s = lock(&self.inner);
            if s.closed {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            if !self.datagram {
                return Err(io::ErrorKind::NotConnected.into());
            }
            let to = target.or(s.peer).ok_or(io::Error::from(io::ErrorKind::NotConnected))?;
            // An unbound socket that sends is bound to a free port, as UDP does.
            let from = match s.local {
                Some(local) => local,
                None => {
                    drop(s);
                    self.bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))?;
                    lock(&self.inner).local.expect("just bound")
                }
            };
            (from, to)
        };
        // Loopback: the title's own sockets. Anything else goes nowhere.
        deliver(to.port(), data, from);
        Ok(data.len())
    }
    pub fn recv(&self, data: &mut [u8], flags: i32) -> io::Result<(usize, SocketAddrV4)> {
        let mut s = lock(&self.inner);
        // MSG_PEEK (2) leaves the datagram queued.
        let next = if flags & 2 != 0 { s.queue.front().cloned() } else { s.queue.pop_front() };
        let Some((bytes, from)) = next else {
            return Err(io::ErrorKind::WouldBlock.into());
        };
        let n = bytes.len().min(data.len());
        data[..n].copy_from_slice(&bytes[..n]);
        // Cut short to the buffer, as recvfrom does; the caller reads into
        // one large enough to see a datagram whole.
        Ok((n, from))
    }
    pub fn shutdown(&self, how: i32) -> io::Result<()> {
        if how != 0 {
            lock(&self.inner).closed = true;
        }
        Ok(())
    }
    pub fn set_option(&self, option: OptionName, value: i32) -> io::Result<()> {
        lock(&self.inner).options.insert(option as u8, value);
        Ok(())
    }
    pub fn get_option(&self, option: OptionName) -> io::Result<i32> {
        let default = match option {
            OptionName::SendBuffer | OptionName::ReceiveBuffer => 65536,
            _ => 0,
        };
        Ok(lock(&self.inner).options.get(&(option as u8)).copied().unwrap_or(default))
    }
    pub fn linger(&self, _on: u16, _secs: u16) -> io::Result<()> {
        Ok(())
    }
    pub fn timeout(&self, _receive: bool, _millis: u32) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub enum OptionName {
    Reuse,
    Broadcast,
    SendBuffer,
    ReceiveBuffer,
    Error,
    NoDelay,
    KeepAlive,
}

/// Readiness now, as `poll`'s revents: readable (1) with a datagram queued,
/// writable (4) for an open datagram socket. Never waits: a browser step
/// cannot, and nothing arrives while it runs.
pub fn wait(sockets: &[(&Socket, i16)], _millis: i32) -> io::Result<Vec<i16>> {
    Ok(sockets
        .iter()
        .map(|(socket, events)| {
            let s = lock(&socket.inner);
            let mut ready = 0;
            if !s.queue.is_empty() {
                ready |= 1;
            }
            if socket.datagram && !s.closed {
                ready |= 4;
            }
            ready & *events
        })
        .collect())
}

/// A Winsock error for the guest.
pub fn wsa(error: &io::Error) -> u32 {
    use io::ErrorKind::*;
    match error.kind() {
        WouldBlock => 10035,
        AddrInUse => 10048,
        ConnectionRefused => 10061,
        NotConnected => 10057,
        BrokenPipe => 10058,
        _ => 10022,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(port: u16) -> SocketAddrV4 {
        SocketAddrV4::new(Ipv4Addr::new(10, 0, 0, 1), port)
    }

    /// Two bound sockets reach each other; a datagram to an unbound port
    /// is sent and dropped; an empty socket would block.
    #[test]
    fn memory_sockets_loop_back_between_bound_ports() {
        let a = Socket::new(true).unwrap();
        let b = Socket::new(true).unwrap();
        a.bind(at(41000)).unwrap();
        b.bind(at(41001)).unwrap();
        assert_eq!(a.send(b"hi", Some(at(41001)), 0).unwrap(), 2);
        assert_eq!(wait(&[(&b, 1)], 0).unwrap(), vec![1]);
        assert_eq!(b.available().unwrap(), 2);
        let mut buf = [0; 16];
        let (n, from) = b.recv(&mut buf, 0).unwrap();
        assert_eq!((&buf[..n], from), (&b"hi"[..], at(41000)));
        assert_eq!(wsa(&b.recv(&mut buf, 0).unwrap_err()), 10035);
        assert_eq!(a.send(b"x", Some(at(41999)), 0).unwrap(), 1);
        assert_eq!(wait(&[(&a, 1 | 4)], 0).unwrap(), vec![4]);
    }

    /// A port is held while its socket lives; port 0 takes a free one;
    /// streams refuse to connect.
    #[test]
    fn memory_sockets_hold_ports_and_refuse_streams() {
        let a = Socket::new(true).unwrap();
        a.bind(at(41100)).unwrap();
        let b = Socket::new(true).unwrap();
        assert_eq!(wsa(&b.bind(at(41100)).unwrap_err()), 10048);
        drop(a);
        b.bind(at(41100)).unwrap();
        assert!(deliver(41100, b"in", at(7)));
        let mut buf = [0; 4];
        assert_eq!(b.recv(&mut buf, 2).unwrap().0, 2, "a peek leaves it");
        assert_eq!(b.recv(&mut buf, 0).unwrap().1, at(7));
        let c = Socket::new(true).unwrap();
        c.bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        assert!(lock(&c.inner).local.unwrap().port() >= EPHEMERAL);
        let t = Socket::new(false).unwrap();
        assert_eq!(wsa(&t.connect(at(80)).unwrap_err()), 10061);
    }
}
