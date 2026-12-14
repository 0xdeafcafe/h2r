//! The Winsock socket adapter, the Windows counterpart of host.rs: the same
//! API over `SOCKET` handles, `ioctlsocket`, `WSAPoll` and DWORD timeouts.
//! Winsock's option, ioctl and error numbers are the Xbox's own (the
//! console's XNet is Winsock-shaped), so most pass through. Readiness
//! crosses this boundary in `poll`'s Unix numbering (network.rs: IN 1, PRI 2,
//! OUT 4, ERR 8, HUP 16, NVAL 0x20) and is translated to and from WSAPoll's.
//! The browser's adapter is host_memory.rs.
#![allow(unsafe_code)]

use std::{
    ffi::{c_int, c_void},
    io,
    net::{Ipv4Addr, SocketAddrV4},
    sync::{
        Once,
        atomic::{AtomicI32, Ordering},
    },
};

type RawSocket = usize;
const INVALID_SOCKET: RawSocket = !0;
const SOCKET_ERROR: c_int = -1;

const SOL_SOCKET: i32 = 0xffff;
const IPPROTO_IP: i32 = 0;
const IPPROTO_TCP: i32 = 6;
const IP_TOS: i32 = 3;
const FIONBIO: i32 = 0x8004_667e_u32 as i32;
const FIONREAD: i32 = 0x4004_667f_u32 as i32;
const SIO_UDP_CONNRESET: u32 = 0x9800_000C;

const WSA_POLLRDNORM: i16 = 0x100;
const WSA_POLLRDBAND: i16 = 0x200;
const WSA_POLLWRNORM: i16 = 0x10;
const WSA_POLLERR: i16 = 1;
const WSA_POLLHUP: i16 = 2;
const WSA_POLLNVAL: i16 = 4;

#[repr(C)]
struct Address {
    family: u16,
    port: u16,
    ip: [u8; 4],
    zero: [u8; 8],
}
impl Address {
    fn new(a: SocketAddrV4) -> Self {
        Self { family: 2, port: a.port().to_be(), ip: a.ip().octets(), zero: [0; 8] }
    }
    fn endpoint(&self) -> SocketAddrV4 {
        SocketAddrV4::new(Ipv4Addr::from(self.ip), u16::from_be(self.port))
    }
}
#[repr(C)]
struct PollFd {
    fd: RawSocket,
    events: i16,
    revents: i16,
}
#[repr(C)]
struct Linger {
    on: u16,
    secs: u16,
}

#[link(name = "ws2_32")]
unsafe extern "system" {
    fn WSAStartup(version: u16, data: *mut u8) -> c_int;
    fn WSAGetLastError() -> c_int;
    fn socket(af: c_int, kind: c_int, protocol: c_int) -> RawSocket;
    fn closesocket(s: RawSocket) -> c_int;
    fn bind(s: RawSocket, address: *const Address, len: c_int) -> c_int;
    fn connect(s: RawSocket, address: *const Address, len: c_int) -> c_int;
    fn send(s: RawSocket, data: *const u8, len: c_int, flags: c_int) -> c_int;
    fn sendto(s: RawSocket, data: *const u8, len: c_int, flags: c_int, address: *const Address, alen: c_int) -> c_int;
    fn recvfrom(
        s: RawSocket,
        data: *mut u8,
        len: c_int,
        flags: c_int,
        address: *mut Address,
        alen: *mut c_int,
    ) -> c_int;
    fn setsockopt(s: RawSocket, level: c_int, name: c_int, value: *const c_void, len: c_int) -> c_int;
    fn getsockopt(s: RawSocket, level: c_int, name: c_int, value: *mut c_void, len: *mut c_int) -> c_int;
    fn shutdown(s: RawSocket, how: c_int) -> c_int;
    fn ioctlsocket(s: RawSocket, command: c_int, argument: *mut u32) -> c_int;
    fn WSAIoctl(
        s: RawSocket,
        code: u32,
        input: *const c_void,
        input_len: u32,
        output: *mut c_void,
        output_len: u32,
        returned: *mut u32,
        overlapped: *mut c_void,
        routine: *mut c_void,
    ) -> c_int;
    fn WSAPoll(fds: *mut PollFd, count: u32, timeout: c_int) -> c_int;
}

/// Winsock's last error, as an `io::Error` whose `raw_os_error` is the
/// WSA code (the OS error std reads is the same number).
fn last() -> io::Error {
    // SAFETY: no arguments.
    io::Error::from_raw_os_error(unsafe { WSAGetLastError() })
}

/// Winsock must be started once per process before the first socket.
fn startup() -> io::Result<()> {
    static ONCE: Once = Once::new();
    static RESULT: AtomicI32 = AtomicI32::new(0);
    ONCE.call_once(|| {
        // WSADATA is 408 bytes on x64; 512 holds it.
        let mut data = [0u8; 512];
        // SAFETY: WSAStartup writes a WSADATA into the buffer.
        RESULT.store(unsafe { WSAStartup(0x0202, data.as_mut_ptr()) }, Ordering::Relaxed);
    });
    match RESULT.load(Ordering::Relaxed) {
        0 => Ok(()),
        code => Err(io::Error::from_raw_os_error(code)),
    }
}

fn cvt(v: c_int) -> io::Result<()> {
    if v == SOCKET_ERROR { Err(last()) } else { Ok(()) }
}
fn count(v: c_int) -> io::Result<usize> {
    if v == SOCKET_ERROR { Err(last()) } else { Ok(v as usize) }
}

pub struct Socket {
    handle: RawSocket,
    pub datagram: bool,
}
impl Drop for Socket {
    fn drop(&mut self) {
        // SAFETY: the handle is owned and closed exactly once.
        unsafe { closesocket(self.handle) };
    }
}
impl Socket {
    pub fn new(datagram: bool) -> io::Result<Self> {
        startup()?;
        // SAFETY: no pointers; a successful handle is owned exactly once.
        let handle = unsafe { socket(2, if datagram { 2 } else { 1 }, 0) };
        if handle == INVALID_SOCKET {
            return Err(last());
        }
        let s = Self { handle, datagram };
        if datagram {
            // A peer's ICMP port-unreachable must not fail the next receive
            // with WSAECONNRESET, as it does not on the BSD sockets.
            let off = 0u32;
            let mut returned = 0u32;
            // SAFETY: SIO_UDP_CONNRESET takes a BOOL in and nothing out.
            let _ = unsafe {
                WSAIoctl(
                    s.handle,
                    SIO_UDP_CONNRESET,
                    (&off as *const u32).cast(),
                    4,
                    std::ptr::null_mut(),
                    0,
                    &mut returned,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
        }
        Ok(s)
    }
    /// Marks the socket's datagrams low delay (IP_TOS `0xb8`). Windows
    /// ignores or refuses this without a QoS policy; the caller ignores the result.
    pub fn low_delay(&self) -> io::Result<()> {
        self.set_int(IPPROTO_IP, IP_TOS, 0xb8)
    }
    pub fn bind(&self, a: SocketAddrV4) -> io::Result<()> {
        let a = Address::new(a);
        // SAFETY: a is a live, initialized sockaddr_in of the given size.
        cvt(unsafe { bind(self.handle, &a, 16) })
    }
    pub fn connect(&self, a: SocketAddrV4) -> io::Result<()> {
        let a = Address::new(a);
        // SAFETY: as bind; Winsock does not retain the pointer.
        cvt(unsafe { connect(self.handle, &a, 16) })
    }
    pub fn nonblocking(&self, on: bool) -> io::Result<()> {
        let mut value = u32::from(on);
        // SAFETY: FIONBIO takes a pointer to a u_long.
        cvt(unsafe { ioctlsocket(self.handle, FIONBIO, &mut value) })
    }
    /// Bytes readable now: for a datagram socket the next datagram's size.
    pub fn available(&self) -> io::Result<u32> {
        let mut value = 0u32;
        // SAFETY: FIONREAD writes one u_long.
        cvt(unsafe { ioctlsocket(self.handle, FIONREAD, &mut value) })?;
        Ok(value)
    }
    pub fn send(&self, data: &[u8], target: Option<SocketAddrV4>, flags: i32) -> io::Result<usize> {
        let len = data.len().min(c_int::MAX as usize) as c_int;
        // SAFETY: data is readable for len; the optional address lives through the call.
        count(unsafe {
            match target {
                Some(a) => {
                    let a = Address::new(a);
                    sendto(self.handle, data.as_ptr(), len, flags, &a, 16)
                }
                None => send(self.handle, data.as_ptr(), len, flags),
            }
        })
    }
    pub fn recv(&self, data: &mut [u8], flags: i32) -> io::Result<(usize, SocketAddrV4)> {
        let mut a = Address::new(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0));
        let mut alen = 16;
        let len = data.len().min(c_int::MAX as usize) as c_int;
        // SAFETY: each output is initialized and writable for its size.
        let n = count(unsafe { recvfrom(self.handle, data.as_mut_ptr(), len, flags, &mut a, &mut alen) })?;
        Ok((n, a.endpoint()))
    }
    pub fn shutdown(&self, how: i32) -> io::Result<()> {
        // SAFETY: a valid owned handle; how is 0..=2 (SD_RECEIVE, SD_SEND, SD_BOTH).
        cvt(unsafe { shutdown(self.handle, how) })
    }
    fn set_int(&self, level: i32, name: i32, value: i32) -> io::Result<()> {
        // SAFETY: used only with integer-valued options.
        cvt(unsafe { setsockopt(self.handle, level, name, (&value as *const i32).cast(), 4) })
    }
    fn get_int(&self, level: i32, name: i32) -> io::Result<i32> {
        let mut value = 0i32;
        let mut len = 4;
        // SAFETY: integer options return at most four bytes into value.
        cvt(unsafe { getsockopt(self.handle, level, name, (&mut value as *mut i32).cast(), &mut len) })?;
        Ok(value)
    }
    pub fn set_option(&self, option: OptionName, value: i32) -> io::Result<()> {
        let (level, name) = option.native();
        self.set_int(level, name, value)
    }
    pub fn get_option(&self, option: OptionName) -> io::Result<i32> {
        let (level, name) = option.native();
        self.get_int(level, name)
    }
    pub fn linger(&self, on: u16, secs: u16) -> io::Result<()> {
        let value = Linger { on, secs };
        // SAFETY: SO_LINGER takes a LINGER of two u_shorts.
        cvt(unsafe { setsockopt(self.handle, SOL_SOCKET, 0x80, (&value as *const Linger).cast(), 4) })
    }
    pub fn timeout(&self, receive: bool, millis: u32) -> io::Result<()> {
        // SO_RCVTIMEO and SO_SNDTIMEO take a DWORD of milliseconds on Winsock.
        let name = if receive { 0x1006 } else { 0x1005 };
        // SAFETY: a DWORD option.
        cvt(unsafe { setsockopt(self.handle, SOL_SOCKET, name, (&millis as *const u32).cast(), 4) })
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
impl OptionName {
    fn native(self) -> (i32, i32) {
        use OptionName::*;
        match self {
            NoDelay => (IPPROTO_TCP, 1),
            Reuse => (SOL_SOCKET, 4),
            Broadcast => (SOL_SOCKET, 0x20),
            SendBuffer => (SOL_SOCKET, 0x1001),
            ReceiveBuffer => (SOL_SOCKET, 0x1002),
            Error => (SOL_SOCKET, 0x1007),
            KeepAlive => (SOL_SOCKET, 8),
        }
    }
}

/// `poll`'s events (IN 1, PRI 2, OUT 4) as WSAPoll's.
fn to_wsa(events: i16) -> i16 {
    let mut v = 0;
    if events & 1 != 0 {
        v |= WSA_POLLRDNORM;
    }
    if events & 2 != 0 {
        v |= WSA_POLLRDBAND;
    }
    if events & 4 != 0 {
        v |= WSA_POLLWRNORM;
    }
    v
}

/// WSAPoll's revents as `poll`'s (IN 1, PRI 2, OUT 4, ERR 8, HUP 16, NVAL 0x20).
fn from_wsa(revents: i16) -> i16 {
    let mut v = 0;
    if revents & WSA_POLLRDNORM != 0 {
        v |= 1;
    }
    if revents & WSA_POLLRDBAND != 0 {
        v |= 2;
    }
    if revents & WSA_POLLWRNORM != 0 {
        v |= 4;
    }
    if revents & WSA_POLLERR != 0 {
        v |= 8;
    }
    if revents & WSA_POLLHUP != 0 {
        v |= 16;
    }
    if revents & WSA_POLLNVAL != 0 {
        v |= 0x20;
    }
    v
}

/// Returns `poll`-numbered revents for each socket. No HLE or guest lock is held.
pub fn wait(sockets: &[(&Socket, i16)], millis: i32) -> io::Result<Vec<i16>> {
    if sockets.is_empty() {
        // WSAPoll refuses an empty set (WSAEINVAL); it is a plain sleep.
        if millis > 0 {
            std::thread::sleep(std::time::Duration::from_millis(millis as u64));
        }
        return Ok(Vec::new());
    }
    let mut fds: Vec<_> = sockets
        .iter()
        .map(|(s, events)| PollFd { fd: s.handle, events: to_wsa(*events), revents: 0 })
        .collect();
    // SAFETY: fds is writable for its length.
    cvt(unsafe { WSAPoll(fds.as_mut_ptr(), fds.len() as u32, millis) })?;
    Ok(fds.into_iter().map(|x| from_wsa(x.revents)).collect())
}

/// A Winsock error for the guest. Native Windows errors already are one.
pub fn wsa(error: &io::Error) -> u32 {
    use io::ErrorKind::*;
    match error.raw_os_error() {
        Some(n @ 10000..=11999) => n as u32,
        _ => match error.kind() {
            WouldBlock => 10035,
            Interrupted => 10004,
            PermissionDenied => 10013,
            AddrInUse => 10048,
            AddrNotAvailable => 10049,
            ConnectionRefused => 10061,
            ConnectionReset => 10054,
            ConnectionAborted => 10053,
            NotConnected => 10057,
            TimedOut => 10060,
            BrokenPipe => 10058,
            OutOfMemory => 10055,
            _ => 10022,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, UdpSocket};

    fn loopback(port: u16) -> SocketAddrV4 {
        SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)
    }

    fn bound_udp() -> (Socket, SocketAddrV4) {
        let s = Socket::new(true).unwrap();
        s.bind(loopback(0)).unwrap();
        // The OS chose the port; ask a std socket the same way for it.
        let mut a = Address::new(loopback(0));
        let mut len = 16;
        unsafe extern "system" {
            fn getsockname(s: RawSocket, a: *mut Address, len: *mut c_int) -> c_int;
        }
        // SAFETY: a is writable for len bytes.
        assert_eq!(unsafe { getsockname(s.handle, &mut a, &mut len) }, 0);
        let ep = a.endpoint();
        (s, loopback(ep.port()))
    }

    #[test]
    fn datagrams_cross_loopback_with_their_sender_and_size() {
        let (a, a_addr) = bound_udp();
        let (b, b_addr) = bound_udp();
        a.nonblocking(true).unwrap();
        // Nothing queued: not readable, would block.
        assert_eq!(wait(&[(&a, 1)], 0).unwrap(), vec![0]);
        let mut buf = [0u8; 64];
        let e = a.recv(&mut buf, 0).unwrap_err();
        assert_eq!(wsa(&e), 10035, "{e}");
        assert_eq!(a.available().unwrap(), 0);

        assert_eq!(b.send(b"hello winsock", Some(a_addr), 0).unwrap(), 13);
        let events = wait(&[(&a, 1)], 2000).unwrap();
        assert_eq!(events, vec![1]);
        assert_eq!(a.available().unwrap(), 13);
        // A peek leaves it queued.
        let (n, from) = a.recv(&mut buf, 2).unwrap();
        assert_eq!((n, from), (13, b_addr));
        let (n, from) = a.recv(&mut buf, 0).unwrap();
        assert_eq!(&buf[..n], b"hello winsock");
        assert_eq!(from, b_addr);
        assert_eq!(a.available().unwrap(), 0);
    }

    #[test]
    fn a_connected_datagram_socket_sends_without_a_target() {
        let (a, a_addr) = bound_udp();
        let b = Socket::new(true).unwrap();
        b.connect(a_addr).unwrap();
        assert_eq!(b.send(b"ping", None, 0).unwrap(), 4);
        assert_eq!(wait(&[(&a, 1)], 2000).unwrap(), vec![1]);
        let mut buf = [0u8; 8];
        assert_eq!(a.recv(&mut buf, 0).unwrap().0, 4);
    }

    #[test]
    fn a_stream_connects_sends_and_reports_shutdown() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let s = Socket::new(false).unwrap();
        s.set_option(OptionName::NoDelay, 1).unwrap();
        assert_ne!(s.get_option(OptionName::NoDelay).unwrap(), 0);
        s.connect(loopback(port)).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        assert_eq!(s.send(b"abc", None, 0).unwrap(), 3);
        let mut got = [0u8; 3];
        std::io::Read::read_exact(&mut peer, &mut got).unwrap();
        assert_eq!(&got, b"abc");
        std::io::Write::write_all(&mut peer, b"xyz!").unwrap();
        assert_eq!(wait(&[(&s, 1)], 2000).unwrap()[0] & 1, 1);
        assert_eq!(s.available().unwrap(), 4);
        let mut buf = [0u8; 8];
        assert_eq!(s.recv(&mut buf, 0).unwrap().0, 4);
        s.shutdown(2).unwrap();
        // The peer sees the end of the stream.
        let mut rest = Vec::new();
        assert_eq!(std::io::Read::read_to_end(&mut peer, &mut rest).unwrap(), 0);
    }

    #[test]
    fn a_refused_connect_is_the_guests_connection_refused() {
        // A port nothing listens on: bind a listener, note it, drop it.
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let s = Socket::new(false).unwrap();
        let e = s.connect(loopback(port)).unwrap_err();
        assert_eq!(wsa(&e), 10061, "{e}");
    }

    #[test]
    fn options_round_trip_and_a_second_bind_is_in_use() {
        let (a, a_addr) = bound_udp();
        a.set_option(OptionName::Broadcast, 1).unwrap();
        assert_ne!(a.get_option(OptionName::Broadcast).unwrap(), 0);
        a.set_option(OptionName::ReceiveBuffer, 65536).unwrap();
        assert!(a.get_option(OptionName::ReceiveBuffer).unwrap() >= 65536);
        assert_eq!(a.get_option(OptionName::Error).unwrap(), 0);
        a.timeout(true, 50).unwrap();
        a.linger(1, 0).unwrap();
        let _std = UdpSocket::bind("127.0.0.1:0").unwrap();
        let other = Socket::new(true).unwrap();
        let e = other.bind(a_addr).unwrap_err();
        assert_eq!(wsa(&e), 10048, "{e}");
    }

    #[test]
    fn a_receive_timeout_ends_a_blocking_receive() {
        let (a, _) = bound_udp();
        a.timeout(true, 50).unwrap();
        let mut buf = [0u8; 8];
        let e = a.recv(&mut buf, 0).unwrap_err();
        assert_eq!(wsa(&e), 10060, "{e}");
    }

    #[test]
    fn readiness_numbers_are_translated_both_ways() {
        assert_eq!(to_wsa(1 | 4), WSA_POLLRDNORM | WSA_POLLWRNORM);
        assert_eq!(from_wsa(WSA_POLLRDNORM | WSA_POLLERR | WSA_POLLHUP | WSA_POLLNVAL), 1 | 8 | 16 | 0x20);
        assert_eq!(wait(&[], 0).unwrap(), Vec::<i16>::new());
    }

    #[test]
    fn errors_are_translated_for_the_guest() {
        assert_eq!(wsa(&io::Error::from_raw_os_error(10054)), 10054);
        assert_eq!(wsa(&io::Error::from(io::ErrorKind::WouldBlock)), 10035);
        assert_eq!(wsa(&io::Error::from(io::ErrorKind::Other)), 10022);
    }
}
