//! Where a lab host is on the network. A typed address is used as it is; a
//! name is looked up by Bonjour, through the system on macOS and by a
//! query of our own ([`mdns`]) elsewhere. Discovery yields an address only:
//! the pairing code and the pinned TLS identity authenticate the host.

use std::net::{IpAddr, SocketAddr};

use anyhow::{Context, Result, ensure};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(not(target_os = "macos"), test))]
// A Mac only tests it.
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod mdns;

/// What a host advertises, for its `--listen`.
#[cfg(target_os = "macos")]
pub use macos::{Advertisement, advertise};

pub const PORT: u16 = 29422;

/// Accept a numeric endpoint, DNS hostname with an explicit port, or the
/// exact name of a Bonjour lab instance.
pub fn resolve(host: &str) -> Result<SocketAddr> {
    ensure!(!host.is_empty(), "the lab host name is empty");
    if let Ok(addr) = host.parse::<SocketAddr>() {
        return Ok(addr);
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, PORT));
    }
    if let Some((name, port)) = host.rsplit_once(':')
        && let Ok(port) = port.parse::<u16>()
    {
        return host_address(name, port).with_context(|| format!("finding host {name:?}"));
    }
    lab_address(host).with_context(|| format!("finding Bonjour lab {host:?}"))
}

#[cfg(target_os = "macos")]
use macos::{host_address, resolve as lab_address};

#[cfg(not(target_os = "macos"))]
use mdns::resolve as lab_address;

/// A `.local` name is the network's own; any other is the system's to know.
#[cfg(not(target_os = "macos"))]
fn host_address(name: &str, port: u16) -> Result<SocketAddr> {
    use std::net::ToSocketAddrs;

    if mdns::is_local(name) {
        return mdns::host_address(name, port);
    }
    let addrs: Vec<SocketAddr> = (name, port).to_socket_addrs()?.collect();
    // The default lab listener binds IPv4.
    addrs
        .iter()
        .find(|addr| addr.is_ipv4())
        .or(addrs.first())
        .copied()
        .with_context(|| format!("no address for {name:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_addresses_bypass_bonjour() {
        for (host, expected) in [
            ("127.0.0.1", "127.0.0.1:29422"),
            ("127.0.0.1:12000", "127.0.0.1:12000"),
            ("::1", "[::1]:29422"),
            ("[::1]:12000", "[::1]:12000"),
        ] {
            assert_eq!(
                resolve(host).unwrap(),
                expected.parse::<SocketAddr>().unwrap()
            );
        }
        assert!(resolve("").is_err());
    }
}
