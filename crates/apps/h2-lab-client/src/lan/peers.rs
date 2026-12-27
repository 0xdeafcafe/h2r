//! The hosts this driver is paired with: each one's pinned TLS key, and the
//! key this driver proves to it.

use std::fs;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::Key;
use crate::private::{self, PendingWrite, read_json};
use crate::proto::to_hex;

#[derive(Deserialize, Serialize)]
pub struct Peer {
    pub pin: Key,
    pub key: Key,
}

pub fn trusted_peers(host: &str) -> Result<Vec<Peer>> {
    trusted_peers_in(&peer_dir()?, host)
}

pub fn trusted_peers_in(dir: &Path, host: &str) -> Result<Vec<Peer>> {
    if let Some(peer) = read_json(&peer_path(dir, host))? {
        return Ok(vec![peer]);
    }

    if host.parse::<IpAddr>().is_ok() || host.parse::<SocketAddr>().is_ok() {
        let mut candidates = Vec::new();
        let entries = match fs::read_dir(dir) {
            Ok(entries) => Some(entries),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e).with_context(|| format!("reading {}", dir.display())),
        };
        for entry in entries.into_iter().flatten() {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "json")
                && let Ok(Some(peer)) = read_json::<Peer>(&path)
            {
                let modified = entry.metadata().and_then(|meta| meta.modified()).ok();
                candidates.push((modified, peer));
            }
        }

        // A host accepts only its latest paired driver key. When several
        // aliases pin the same host, prefer the most recently saved pairing.
        candidates.sort_by(|(a, _), (b, _)| b.cmp(a));
        if !candidates.is_empty() {
            return Ok(candidates.into_iter().map(|(_, peer)| peer).collect());
        }
    }

    anyhow::bail!("lab host {host:?} is unpaired (run `h2 lab pair {host} <code>`)")
}

pub fn stage_peer(host: &str, peer: &Peer) -> Result<PendingWrite> {
    let dir = peer_dir()?;
    private::dir(&dir)?;
    // Finish writing the driver key before asking the host to spend the code.
    PendingWrite::new(&peer_path(&dir, host), &serde_json::to_vec(peer)?)
}

fn peer_dir() -> Result<PathBuf> {
    Ok(host_dirs::config()
        .context("finding the lab driver configuration directory")?
        .join("lab")
        .join("peers"))
}

pub fn peer_path(dir: &Path, host: &str) -> PathBuf {
    // Bonjour instance names are case-insensitive. Hashing also lets an IP
    // address with a port use the same layout without escaping file names.
    let name = to_hex(&super::fingerprint(host.to_ascii_lowercase().as_bytes()));
    dir.join(format!("{name}.json"))
}
