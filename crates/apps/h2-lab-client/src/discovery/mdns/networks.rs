//! The networks this machine is on, and a socket on each. A multicast goes
//! out on one network, and the system's choice may be a virtual one.

use std::io;
use std::net::{Ipv4Addr, UdpSocket};

/// A socket whose multicasts go out on `address`'s network.
pub fn socket(address: Ipv4Addr) -> io::Result<UdpSocket> {
    // Linux sends a multicast on the network of the address it is bound to.
    let socket = UdpSocket::bind((address, 0))?;
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawSocket;
        use windows_sys::Win32::Networking::WinSock::{IP_MULTICAST_IF, IPPROTO_IP, setsockopt};

        let network = address.octets();
        // SAFETY: the option is an IPv4 address in network order, of the
        // length given, read during the call.
        let failed = unsafe {
            setsockopt(
                socket.as_raw_socket() as usize,
                IPPROTO_IP,
                IP_MULTICAST_IF,
                network.as_ptr(),
                network.len() as i32,
            )
        };
        if failed != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    socket.set_multicast_ttl_v4(255)?;
    Ok(socket)
}

/// This machine's IPv4 address on each network that is up.
#[cfg(unix)]
pub fn addresses() -> io::Result<Vec<Ipv4Addr>> {
    let mut list = std::ptr::null_mut();
    // SAFETY: getifaddrs fills `list`, freed below with freeifaddrs.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut found = Vec::new();
    let mut next = list;
    while !next.is_null() {
        // SAFETY: `next` is a non-null entry of the list getifaddrs returned.
        let entry = unsafe { &*next };
        next = entry.ifa_next;
        let flags = entry.ifa_flags as i32;
        let wanted = libc::IFF_UP | libc::IFF_MULTICAST;
        if entry.ifa_addr.is_null() || flags & wanted != wanted || flags & libc::IFF_LOOPBACK != 0 {
            continue;
        }
        // SAFETY: a non-null address has at least its family.
        if i32::from(unsafe { (*entry.ifa_addr).sa_family }) == libc::AF_INET {
            // SAFETY: an AF_INET address is a sockaddr_in.
            let address = unsafe { std::ptr::read_unaligned(entry.ifa_addr.cast::<libc::sockaddr_in>()) };
            found.push(Ipv4Addr::from(address.sin_addr.s_addr.to_ne_bytes()));
        }
    }
    // SAFETY: `list` came from getifaddrs and is freed once.
    unsafe { libc::freeifaddrs(list) };
    Ok(found)
}

/// This machine's IPv4 address on each network that is up.
#[cfg(windows)]
pub fn addresses() -> io::Result<Vec<Ipv4Addr>> {
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses,
        IF_TYPE_SOFTWARE_LOOPBACK, IP_ADAPTER_ADDRESSES_LH, IP_ADAPTER_NO_MULTICAST,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut bytes = 16 << 10;
    // Whole u64s, for the alignment the records need.
    let mut list: Vec<u64> = Vec::new();
    // The list may grow between being measured and being read.
    let mut tries = 3;
    let status = loop {
        list.resize((bytes as usize).div_ceil(8), 0);
        // SAFETY: `list` holds `bytes` bytes, which is what the call may write.
        let status = unsafe {
            GetAdaptersAddresses(
                u32::from(AF_INET),
                flags,
                std::ptr::null(),
                list.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        tries -= 1;
        if status != ERROR_BUFFER_OVERFLOW || tries == 0 {
            break status;
        }
    };
    match status {
        0 => {}
        ERROR_NO_DATA => return Ok(Vec::new()),
        code => return Err(io::Error::from_raw_os_error(code as i32)),
    }
    let mut found = Vec::new();
    let mut next: *const IP_ADAPTER_ADDRESSES_LH = list.as_ptr().cast();
    while !next.is_null() {
        // SAFETY: the call filled the list, whose pointers lead inside `list`.
        let adapter = unsafe { &*next };
        next = adapter.Next;
        // SAFETY: both arms of the union are the same flags.
        let silent = unsafe { adapter.Anonymous2.Flags } & IP_ADAPTER_NO_MULTICAST != 0;
        if adapter.OperStatus != IfOperStatusUp || adapter.IfType == IF_TYPE_SOFTWARE_LOOPBACK || silent {
            continue;
        }
        let mut unicast = adapter.FirstUnicastAddress;
        while !unicast.is_null() {
            // SAFETY: as above.
            let entry = unsafe { &*unicast };
            unicast = entry.Next;
            let address = entry.Address.lpSockaddr;
            // SAFETY: a non-null address has at least its family.
            if !address.is_null() && unsafe { (*address).sa_family } == AF_INET {
                // SAFETY: an AF_INET address is a SOCKADDR_IN.
                let address = unsafe { std::ptr::read_unaligned(address.cast::<SOCKADDR_IN>()) };
                // SAFETY: every arm of the union is the same four bytes.
                found.push(Ipv4Addr::from(unsafe { address.sin_addr.S_un.S_addr }.to_ne_bytes()));
            }
        }
    }
    Ok(found)
}
