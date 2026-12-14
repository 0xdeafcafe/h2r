//! The base's tags kept across builds in the process
//! (docs/apps/studio/content-stage.md, "The base kept between builds").
//!
//! Reading a tag from a disc map (`tag_repo_build::MapSource`) extracts it
//! and hashes every raw resource it points at, the hash being the
//! resource's name in the tag (`tags::repo::RawRes::hash`), which the map
//! builder lays resources out by. A build over the same base reads the same
//! tags each time, so [`Memoised`] keeps each tag read, with where its raw
//! resources are, in a [`Memo`] the process holds for that base
//! ([`memo_for`]). A later build over the same files takes the tags from
//! the memo and reads a resource's bytes from its place, without hashing.
//!
//! A base is known by a [`BaseId`]: a fingerprint of its map's bytes and of
//! the shared caches beside it, so a changed file is another base. A tag
//! read from a map depends on those files alone, and not on which roots a
//! build walks from, so one memo serves every build over them.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::sync::{Arc, Mutex, MutexGuard};

use map::ResourceFile;
use tags::repo::{LooseTag, RawRes, TagKey, TagSource};
use tag_repo_build::MapSource;

/// Where a raw resource is: (file, offset, length).
pub type Place = (ResourceFile, u32, u32);

/// How many bases the process keeps; the one used longest ago goes first.
const KEEP: usize = 2;

/// A base map and its shared caches, by their bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BaseId([u64; 2]);

const P1: u64 = 0x9E37_79B1_85EB_CA87;
const P2: u64 = 0xC2B2_AE3D_27D4_EB4F;
const P3: u64 = 0x1656_67B1_9E37_79F9;

fn round(acc: u64, word: u64) -> u64 {
    acc.wrapping_add(word.wrapping_mul(P2)).rotate_left(31).wrapping_mul(P1)
}

fn avalanche(mut h: u64) -> u64 {
    h ^= h >> 33;
    h = h.wrapping_mul(P2);
    h ^= h >> 29;
    h = h.wrapping_mul(P3);
    h ^ (h >> 32)
}

/// Four lanes of xxHash64's round over 32-byte blocks.
struct Lanes([u64; 4]);

impl Lanes {
    fn block(&mut self, block: &[u8]) {
        for (i, lane) in self.0.iter_mut().enumerate() {
            let word = u64::from_le_bytes(block[i * 8..i * 8 + 8].try_into().expect("8 bytes"));
            *lane = round(*lane, word);
        }
    }

    /// `bytes` after its length, the last block padded with zeros.
    fn bytes(&mut self, bytes: &[u8]) {
        let mut head = [0u8; 32];
        head[..8].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
        self.block(&head);
        let mut blocks = bytes.chunks_exact(32);
        for b in &mut blocks {
            self.block(b);
        }
        let rest = blocks.remainder();
        if !rest.is_empty() {
            let mut last = [0u8; 32];
            last[..rest.len()].copy_from_slice(rest);
            self.block(&last);
        }
    }
}

impl BaseId {
    /// The base made of `files`, each a name (the map's file stem) and its
    /// bytes, in the order given. A fingerprint for telling files apart,
    /// not a cryptographic hash: it reads the bytes once, at memory speed.
    pub fn of<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> BaseId {
        let mut lanes = Lanes([P1, P2, P3, P1 ^ P2]);
        for (name, bytes) in files {
            lanes.bytes(name.as_bytes());
            lanes.bytes(bytes);
        }
        let [a, b, c, d] = lanes.0;
        BaseId([
            avalanche(a ^ b.rotate_left(7) ^ c.rotate_left(12) ^ d.rotate_left(18)),
            avalanche(d ^ c.rotate_left(7) ^ b.rotate_left(12) ^ a.rotate_left(18) ^ P3),
        ])
    }
}

/// The tags read from one base: each by key, and where each raw resource
/// they point at is, by hash.
#[derive(Debug, Default)]
pub struct Memo {
    tags: HashMap<TagKey, LooseTag>,
    places: HashMap<[u8; 32], Place>,
}

impl Memo {
    /// How many tags the memo holds.
    pub fn len(&self) -> usize {
        self.tags.len()
    }

    /// Whether the memo holds no tag.
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The process's memo for the base `id`, empty the first time.
pub fn memo_for(id: BaseId) -> Arc<Mutex<Memo>> {
    static MEMOS: Mutex<Vec<(BaseId, Arc<Mutex<Memo>>)>> = Mutex::new(Vec::new());
    let mut memos = lock(&MEMOS);
    let memo = match memos.iter().position(|(at, _)| *at == id) {
        Some(i) => memos.remove(i).1,
        None => Arc::default(),
    };
    memos.push((id, memo.clone()));
    if memos.len() > KEEP {
        memos.remove(0);
    }
    memo
}

/// A tag source whose raw resources can be read by place, as a disc map's
/// can: what [`Memoised`] reads a kept tag's resources through.
pub trait Placed: TagSource {
    /// Where a raw resource this source has read is.
    fn place(&self, hash: &[u8; 32]) -> Option<Place>;
    /// The bytes at a place in one of the source's files.
    fn read_place(&mut self, place: Place) -> tags::repo::Result<Vec<u8>>;
}

impl<R: Read + Seek> Placed for MapSource<'_, R> {
    fn place(&self, hash: &[u8; 32]) -> Option<Place> {
        self.raw_place(hash)
    }

    fn read_place(&mut self, (file, offset, len): Place) -> tags::repo::Result<Vec<u8>> {
        self.read_raw(file, offset, len)
    }
}

/// `src` with the tags it gives kept in `memo`, and those `memo` already
/// holds given from it. `src` must read the files `memo` was made for
/// ([`memo_for`] of their [`BaseId`]), opened as they are, with nothing
/// added to it.
pub struct Memoised<'a, S: ?Sized> {
    src: &'a mut S,
    memo: Arc<Mutex<Memo>>,
}

impl<'a, S: Placed + ?Sized> Memoised<'a, S> {
    pub fn new(src: &'a mut S, memo: Arc<Mutex<Memo>>) -> Self {
        Memoised { src, memo }
    }
}

impl<S: Placed + ?Sized> TagSource for Memoised<'_, S> {
    fn keys(&self) -> Vec<TagKey> {
        self.src.keys()
    }

    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        if let Some(tag) = lock(&self.memo).tags.get(key) {
            return Ok(Some(tag.clone()));
        }
        let Some(tag) = self.src.read(key)? else {
            return Ok(None);
        };
        let mut memo = lock(&self.memo);
        if let Some(tree) = tag.tree() {
            for r in &tree.raws {
                if let Some(place) = self.src.place(&r.hash) {
                    memo.places.insert(r.hash, place);
                }
            }
        }
        memo.tags.insert(key.clone(), tag.clone());
        Ok(Some(tag))
    }

    fn raw(&mut self, raw: &RawRes) -> tags::repo::Result<Vec<u8>> {
        if self.src.place(&raw.hash).is_none() {
            let kept = lock(&self.memo).places.get(&raw.hash).copied();
            if let Some(place) = kept {
                return self.src.read_place(place);
            }
        }
        self.src.raw(raw)
    }

    fn groups(&self) -> Vec<map::TagGroup> {
        self.src.groups()
    }

    fn low_detail_region(&mut self, key: &TagKey) -> tags::repo::Result<Option<tags::repo::LowDetail>> {
        self.src.low_detail_region(key)
    }
}

#[cfg(test)]
#[path = "memo_tests.rs"]
mod tests;
