//! The inputs hash of a key ("Sources and dedup").
//!
//! SHA-256 of the converter version, the source tag's bytes with addresses
//! taken out, and the same for each tag the conversion inlines and each
//! Halo 2 template it reads. The caller passes address-free bytes (block
//! addresses as offsets, raw data by its own hash); this type frames and
//! hashes them. Order is part of the hash.

use sha2::{Digest, Sha256};
use tags::repo::TagKey;

/// A finished inputs hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InputsHash(pub [u8; 32]);

impl InputsHash {
    /// Lowercase hex.
    pub fn hex(&self) -> String {
        tags::repo::hex(&self.0)
    }

    /// From lowercase hex.
    pub fn parse(s: &str) -> Option<Self> {
        if s.len() != 64 || !s.is_ascii() {
            return None;
        }
        let mut out = [0u8; 32];
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
        }
        Some(Self(out))
    }
}

/// Builds an [`InputsHash`].
pub struct Inputs(Sha256);

impl Inputs {
    /// Starts a hash for converter version `converter`.
    pub fn new(converter: u32) -> Self {
        let mut h = Sha256::new();
        h.update(b"h1_store inputs\0");
        h.update(converter.to_le_bytes());
        Inputs(h)
    }

    fn part(mut self, label: &[u8], name: &str, bytes: &[u8]) -> Self {
        self.0.update(label);
        self.0.update((name.len() as u32).to_le_bytes());
        self.0.update(name.as_bytes());
        self.0.update((bytes.len() as u64).to_le_bytes());
        self.0.update(bytes);
        self
    }

    /// The source tag's address-free bytes.
    pub fn source(self, bytes: &[u8]) -> Self {
        self.part(b"S", "", bytes)
    }

    /// A tag the conversion inlines, by its source path.
    pub fn inlined(self, path: &str, bytes: &[u8]) -> Self {
        self.part(b"I", path, bytes)
    }

    /// A Halo 2 template tag the conversion reads, by key and content hash.
    pub fn template(self, key: &TagKey, content_hash: &[u8; 32]) -> Self {
        self.part(b"T", &key.to_string(), content_hash)
    }

    /// The hash.
    pub fn finish(self) -> InputsHash {
        InputsHash(self.0.finalize().into())
    }
}
