//! LAN authentication for h2 lab (docs/apps/cli/lab.md). The pairing code carries
//! the TLS server's pin and a one-time secret. Each paired connection proves
//! its key against a fresh challenge before speaking the lab protocol.
//!
//! This is the driver's end and what both ends say. The listener, the
//! stored pairing and who is let in are the host's (`h2-lab`'s `lan`). The
//! connection under it is `paired-link`'s, as the devices' is.

pub mod peers;

use std::io::{Read, Write};
use std::mem::size_of;
use std::net::SocketAddr;

use anyhow::{Context, Result, ensure};
pub use paired_link::{ACCEPTED, AUTH, DENIED, Key, fingerprint, proof, random, read_array, send, verify};

use self::peers::Peer;

/// The first byte of a connection that spends a pairing code. One that is
/// paired begins with [`AUTH`].
pub const PAIR: u8 = 2;
pub type PairSecret = [u8; 16];

pub fn connect(host: &str, addr: SocketAddr) -> Result<impl Read + Write + Send + use<>> {
    let peers = peers::trusted_peers(host)?;
    let mut stream = authenticate(addr, &peers)?;
    stream.sock.authenticated(None)?;
    Ok(stream)
}

pub fn pair(host: &str, addr: SocketAddr, code: &str) -> Result<()> {
    let (pin, secret) = parse_pair_code(code)?;
    let peer = Peer {
        pin,
        key: random()?,
    };
    let pending = peers::stage_peer(host, &peer)?;
    pair_with(addr, &peer, &secret)?;
    pending.publish()
}

pub fn authenticate(addr: SocketAddr, peers: &[Peer]) -> Result<tls::ClientStream> {
    let pins = peers.iter().map(|peer| peer.pin).collect();
    let (mut stream, verified_pin) = tls::connect(addr, pins)?;
    let peer = peers
        .iter()
        .find(|peer| peer.pin == verified_pin)
        .context("the lab host's TLS key does not match a pairing")?;
    send(&mut stream, &[AUTH])?;
    let challenge = read_array(&mut stream)?;
    send(&mut stream, proof(&peer.key, &challenge).as_ref())?;
    ensure!(
        read_array::<1>(&mut stream)?[0] == ACCEPTED,
        "lab authentication refused (pair again if the key was revoked)"
    );
    Ok(stream)
}

pub fn pair_with(addr: SocketAddr, peer: &Peer, secret: &PairSecret) -> Result<()> {
    let (mut stream, _) = tls::connect(addr, vec![peer.pin])?;
    let mut request = [0; 1 + size_of::<PairSecret>() + size_of::<Key>()];
    request[0] = PAIR;
    request[1..1 + secret.len()].copy_from_slice(secret);
    request[1 + secret.len()..].copy_from_slice(&peer.key);
    send(&mut stream, &request)?;
    ensure!(
        read_array::<1>(&mut stream)?[0] == ACCEPTED,
        "lab pairing refused (the code may be invalid, expired, used, or rate-limited)"
    );
    Ok(())
}

/// The lab's connection: `paired-link`'s, in the lab's name.
pub mod tls {
    use std::net::{SocketAddr, TcpStream};
    use std::sync::Arc;

    use anyhow::Result;
    use paired_link::Key;
    use paired_link::tls::{self, Speaks};
    pub use paired_link::tls::{ClientStream, ServerStream};

    const LAB: Speaks = Speaks { alpn: b"h2lab/1", other: "lab host" };

    pub fn identity(private_key: Vec<u8>) -> Result<(Key, Arc<rustls::ServerConfig>)> {
        tls::identity(LAB, private_key)
    }

    pub fn accept(config: Arc<rustls::ServerConfig>, socket: TcpStream) -> Result<ServerStream> {
        tls::accept(LAB, config, socket)
    }

    pub fn connect(addr: SocketAddr, pins: Vec<Key>) -> Result<(ClientStream, Key)> {
        tls::connect(LAB, addr, pins)
    }
}

pub fn pair_code(pin: Key, secret: PairSecret) -> String {
    let mut code = [0; size_of::<Key>() + size_of::<PairSecret>()];
    code[..pin.len()].copy_from_slice(&pin);
    code[pin.len()..].copy_from_slice(&secret);
    live_proto::pack::to_base64(&code)
}

pub fn parse_pair_code(code: &str) -> Result<(Key, PairSecret)> {
    ensure!(code.trim().len() == 64, "invalid lab pairing code");
    let bytes = live_proto::pack::from_base64(code.trim())
        .map_err(|_| anyhow::anyhow!("invalid lab pairing code"))?;
    let bytes: [u8; size_of::<Key>() + size_of::<PairSecret>()] = bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid lab pairing code"))?;
    let (pin, secret) = bytes.split_at(size_of::<Key>());
    Ok((pin.try_into().unwrap(), secret.try_into().unwrap()))
}

#[cfg(test)]
mod tests;
