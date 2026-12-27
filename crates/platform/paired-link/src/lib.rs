//! A connection between two machines of one person that were paired
//! (docs/platform/paired-link/paired-link.md).
//!
//! ```text
//! asks ── TLS 1.3, the listener's raw Ed25519 key pinned ──> listens
//!      ── AUTH ──────────────────────────────────────────>
//!      <───────────────────────────── 32 fresh random bytes
//!      ── HMAC-SHA256(key of the pairing, those bytes) ──>
//!      <───────────────────────────── ACCEPTED or DENIED
//! ```
//!
//! How a pairing comes about is the user of this crate's: the lab hands out
//! a code, a device gets it through its own system's trusted connection.

pub mod duplex;
pub mod tls;

use std::io::{self, Read, Write};

use anyhow::{Result, ensure};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::Ed25519KeyPair;
use ring::{digest, hmac};

/// The first byte of a connection that proves it is paired.
pub const AUTH: u8 = 1;
/// The answers to it.
pub const ACCEPTED: u8 = 1;
pub const DENIED: u8 = 0;

pub type Key = [u8; 32];

pub fn proof(key: &Key, challenge: &Key) -> hmac::Tag {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), challenge)
}

/// Whether `proof` is `key`'s for `challenge`, in the same time either way.
pub fn verify(key: &Key, challenge: &Key, proof: &Key) -> bool {
    hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256, key), challenge, proof).is_ok()
}

/// Proves to the listener that this end has `key`.
pub fn ask(stream: &mut (impl Read + Write), key: &Key) -> Result<bool> {
    send(stream, &[AUTH])?;
    let challenge = read_array(stream)?;
    send(stream, proof(key, &challenge).as_ref())?;
    Ok(read_array::<1>(stream)?[0] == ACCEPTED)
}

/// Challenges the other end, after its [`AUTH`] was read, and answers it.
pub fn challenge(stream: &mut (impl Read + Write), key: &Key) -> Result<bool> {
    let fresh: Key = random()?;
    send(stream, &fresh)?;
    let given = read_array(stream)?;
    let known = verify(key, &fresh, &given);
    send(stream, &[if known { ACCEPTED } else { DENIED }])?;
    Ok(known)
}

/// A new identity of a listener: its private key in PKCS #8, and the pin the
/// other end keeps.
pub fn new_identity() -> Result<(Vec<u8>, Key)> {
    let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
        .map_err(|_| anyhow::anyhow!("making the key of a pairing"))?;
    let bytes = key.as_ref().to_vec();
    let pin = tls::pin_of(bytes.clone())?;
    Ok((bytes, pin))
}

pub fn fingerprint(bytes: &[u8]) -> Key {
    let mut out = [0; 32];
    out.copy_from_slice(digest::digest(&digest::SHA256, bytes).as_ref());
    out
}

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| anyhow::anyhow!("getting randomness for the handshake"))?;
    Ok(bytes)
}

pub fn read_array<const N: usize>(stream: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    stream.read_exact(&mut bytes)?;
    Ok(bytes)
}

pub fn send(stream: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    stream.write_all(bytes)?;
    stream.flush()
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn from_hex(text: &str) -> Result<Vec<u8>> {
    ensure!(
        text.len().is_multiple_of(2) && text.is_ascii(),
        "not a hexadecimal number"
    );
    (0..text.len())
        .step_by(2)
        .map(|at| {
            u8::from_str_radix(&text[at..at + 2], 16)
                .map_err(|_| anyhow::anyhow!("not a hexadecimal number"))
        })
        .collect()
}

#[cfg(test)]
mod tests;
