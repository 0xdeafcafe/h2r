//! A converted sound as bytes: the payload a stored `snd!` carries
//! (docs/games/h1/asset-store.md, "Per asset, per level, per build").
//!
//! A Halo 2 `snd!` is 20 bytes of indices into its map's `ugh!` gestalt, so
//! a sound in the store cannot be those bytes: the gestalt is built when a
//! map is. The stored tag keeps the header (indices unset) and, as a raw
//! resource no field names, this encoding of the [`ConvertedSound`] it was
//! read as, samples included. The build decodes it and calls
//! [`ConvertedSound::add_to`] for each sound its closure reaches.
//!
//! Little-endian. `H1SD`, a version `u32`, the header (20), playback
//! (`0x38`), scale (`0x14`), the range count `u32`; per range its name, its
//! parameters (10) and its permutation count; per permutation its name, skip
//! fraction `i16`, gain `i8`, time `u16`, mouth curve and chunk count; each
//! chunk. Names and byte runs are a `u32` length then the bytes. Version 2
//! has each permutation's facial sequence after its mouth curve, and only a
//! sound with one is written so: the others keep the bytes they are stored in.

use std::collections::HashMap;

use map::build::{RawId, TagSet};

use crate::sounds::convert::{ConvertedSound, PermutationOut, RangeOut, snd};
use crate::sounds::{Error, Result};

const MAGIC: &[u8; 4] = b"H1SD";
const VERSION: u32 = 1;
/// The version of a sound with a facial sequence.
const FACIAL: u32 = 2;

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_bytes(out: &mut Vec<u8>, b: &[u8]) {
    put_u32(out, b.len() as u32);
    out.extend_from_slice(b);
}

impl ConvertedSound {
    /// The payload form ([module docs](self)). The promotion is not part of
    /// it: it is the stored tag's own fields.
    pub fn to_payload(&self) -> Vec<u8> {
        let has_facial = self.ranges.iter().flat_map(|r| &r.permutations).any(|p| !p.facial.is_empty());
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        put_u32(&mut out, if has_facial { FACIAL } else { VERSION });
        out.extend_from_slice(&self.header);
        out.extend_from_slice(&self.playback);
        out.extend_from_slice(&self.scale);
        put_u32(&mut out, self.ranges.len() as u32);
        for r in &self.ranges {
            put_bytes(&mut out, r.name.as_bytes());
            out.extend_from_slice(&r.parameters);
            put_u32(&mut out, r.permutations.len() as u32);
            for p in &r.permutations {
                put_bytes(&mut out, p.name.as_bytes());
                out.extend_from_slice(&p.skip_fraction.to_le_bytes());
                out.push(p.gain as u8);
                out.extend_from_slice(&p.time_ms.to_le_bytes());
                put_bytes(&mut out, &p.mouth);
                if has_facial {
                    put_bytes(&mut out, &p.facial);
                }
                put_u32(&mut out, p.chunks.len() as u32);
                for c in &p.chunks {
                    put_bytes(&mut out, c);
                }
            }
        }
        out
    }

    /// A sound from its payload; no promotion.
    pub fn from_payload(b: &[u8]) -> Result<Self> {
        let mut r = Reader { b, at: 0 };
        if r.take(4)? != MAGIC {
            return Err(Error::Invalid("not a sound payload".into()));
        }
        let v = r.u32()?;
        if ![VERSION, FACIAL].contains(&v) {
            return Err(Error::Invalid(format!("sound payload version {v}")));
        }
        let mut header = [0u8; snd::LEN];
        header.copy_from_slice(r.take(snd::LEN)?);
        let mut playback = [0u8; 0x38];
        playback.copy_from_slice(r.take(0x38)?);
        let mut scale = [0u8; 0x14];
        scale.copy_from_slice(r.take(0x14)?);
        let mut ranges = Vec::new();
        for _ in 0..r.u32()? {
            let name = r.text()?;
            let mut parameters = [0u8; 10];
            parameters.copy_from_slice(r.take(10)?);
            let mut permutations = Vec::new();
            for _ in 0..r.u32()? {
                let name = r.text()?;
                let skip_fraction = i16::from_le_bytes(r.take(2)?.try_into().expect("2"));
                let gain = r.take(1)?[0] as i8;
                let time_ms = u16::from_le_bytes(r.take(2)?.try_into().expect("2"));
                let mouth = r.run()?.to_vec();
                let facial = if v == FACIAL { r.run()?.to_vec() } else { Vec::new() };
                let mut chunks = Vec::new();
                for _ in 0..r.u32()? {
                    chunks.push(r.run()?.to_vec());
                }
                permutations.push(PermutationOut {
                    name,
                    skip_fraction,
                    gain,
                    time_ms,
                    mouth,
                    facial,
                    chunks,
                });
            }
            ranges.push(RangeOut {
                name,
                parameters,
                permutations,
            });
        }
        if r.at != b.len() {
            return Err(Error::Invalid("trailing bytes in a sound payload".into()));
        }
        Ok(ConvertedSound {
            header,
            playback,
            scale,
            ranges,
            promotion: None,
        })
    }
}

/// Places a stored sound in a map being built: the sound read from its
/// `payload` ([`ConvertedSound::from_payload`]) adds its entries to
/// `gestalt` and its chunks to `set`, and the gestalt indices land in
/// `header`, the built `snd!` block of the stored tag (whose promotion
/// fields stay as they are).
pub fn place(
    payload: &[u8],
    gestalt: &mut crate::sounds::SoundGestalt,
    set: &mut map::build::TagSet,
    header: &mut map::build::Block,
) -> crate::sounds::Result<()> {
    SamplePool::default().place(payload, gestalt, set, header)
}

/// Shared by the stored sounds of one map build. Each chunk retains its
/// own gestalt row and runtime handle. Only immutable sample bytes share
/// a file offset, and only with another chunk added through this pool.
#[derive(Default)]
pub struct SamplePool {
    chunks: HashMap<[u8; 32], RawId>,
}

impl SamplePool {
    fn intern(&mut self, set: &mut TagSet, bytes: Vec<u8>, align: u32) -> RawId {
        let hash = tags::repo::sha256(&bytes);
        if let Some(&id) = self.chunks.get(&hash)
            && let Some(raw) = set.raw.get(id.0)
            && raw.align == align
            && raw.bytes == bytes
        {
            return id;
        }
        let id = set.add_raw(bytes, align);
        self.chunks.insert(hash, id);
        id
    }

    /// Place a stored sound using the same sample pool as earlier sounds
    /// in this set. See [`place`] for the one-sound case.
    pub fn place(
        &mut self,
        payload: &[u8],
        gestalt: &mut crate::sounds::SoundGestalt,
        set: &mut TagSet,
        header: &mut map::build::Block,
    ) -> crate::sounds::Result<()> {
        let sound = ConvertedSound::from_payload(payload)?;
        let placed = sound.add_samples(gestalt, set, |set, bytes, align| {
            self.intern(set, bytes, align)
        })?;
        let n = crate::sounds::convert::snd::LEN;
        if header.bytes.len() < n || placed.root.bytes.len() < n {
            return Err(crate::sounds::Error::Invalid(
                "a stored snd! is shorter than its 20-byte header".into(),
            ));
        }
        header.bytes[..n].copy_from_slice(&placed.root.bytes[..n]);
        Ok(())
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let s = self
            .b
            .get(self.at..self.at + n)
            .ok_or_else(|| Error::Invalid("a sound payload is cut short".into()))?;
        self.at += n;
        Ok(s)
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("4")))
    }

    fn run(&mut self) -> Result<&'a [u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }

    fn text(&mut self) -> Result<String> {
        String::from_utf8(self.run()?.to_vec())
            .map_err(|_| Error::Invalid("a sound payload name is not UTF-8".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_chunks_share_only_bytes_and_retain_permutation_order() {
        use crate::sounds::convert::CHUNK_ALIGN;
        use crate::sounds::gestalt::{ChunkPointer, SoundGestalt, blocks};
        use map::build::Block;

        let mut set = TagSet::new(map::CacheType::Campaign, "fixture", "fixture");
        let mut pool = SamplePool::default();
        let mut gestalt = SoundGestalt::default();
        let a = vec![7; 72];
        let mut b = a.clone();
        b[71] ^= 1;
        // A stale or colliding digest must never be enough to reuse a raw.
        let other = set.add_raw(b.clone(), CHUNK_ALIGN);
        pool.chunks.insert(tags::repo::sha256(&a), other);
        let mut header = [0; snd::LEN];
        header[snd::PITCH_RANGE_COUNT] = 1;
        let mut sound = ConvertedSound {
            header,
            playback: [0; 0x38],
            scale: [0; 0x14],
            ranges: vec![RangeOut {
                name: "range".into(),
                parameters: [0; 10],
                permutations: vec![PermutationOut {
                    name: "sample".into(),
                    skip_fraction: 0,
                    gain: 0,
                    time_ms: 10,
                    mouth: Vec::new(),
                    facial: Vec::new(),
                    chunks: vec![a.clone(), b.clone(), a.clone()],
                }],
            }],
            promotion: None,
        };
        let mut first = Block::zeroed(snd::LEN);
        pool.place(&sound.to_payload(), &mut gestalt, &mut set, &mut first)
            .unwrap();
        sound.ranges[0].permutations[0].chunks = vec![b.clone(), a.clone()];
        sound.ranges[0].permutations[0].gain = 3;
        let mut second = Block::zeroed(snd::LEN);
        pool.place(&sound.to_payload(), &mut gestalt, &mut set, &mut second)
            .unwrap();

        assert_eq!(set.raw.len(), 3, "two sample blocks plus the unrelated raw");
        assert_eq!(first.bytes[snd::FIRST_PITCH_RANGE], 0);
        assert_eq!(second.bytes[snd::FIRST_PITCH_RANGE], 1);
        assert_eq!(gestalt.element(blocks::PERMUTATIONS, 0)[4], 0);
        let perm = gestalt.element(blocks::PERMUTATIONS, 1);
        assert_eq!(perm[4], 3);
        assert_eq!(&perm[12..16], &[3, 0, 2, 0]);
        assert_eq!(gestalt.chunks.len(), 5);
        for (chunk, expected) in gestalt.chunks.iter().zip([&a, &b, &a, &b, &a]) {
            let ChunkPointer::Local(id) = chunk.pointer else {
                panic!("external samples")
            };
            assert_ne!(id, other);
            assert_eq!(&set.raw[id.0].bytes, expected);
            assert_eq!(set.raw[id.0].align, CHUNK_ALIGN);
            assert_eq!(chunk.size, 72);
            assert_eq!(chunk.runtime, u32::MAX);
        }
    }

    #[test]
    fn a_sound_survives_its_payload() {
        let mut s = ConvertedSound {
            header: [3; snd::LEN],
            playback: [4; 0x38],
            scale: [5; 0x14],
            ranges: vec![RangeOut {
                name: "r".into(),
                parameters: [6; 10],
                permutations: vec![
                    PermutationOut {
                        name: "a".into(),
                        skip_fraction: -2,
                        gain: -3,
                        time_ms: 900,
                        mouth: vec![1, 2],
                        facial: Vec::new(),
                        chunks: vec![vec![9; 40], vec![8; 4]],
                    },
                    PermutationOut {
                        name: String::new(),
                        skip_fraction: 0,
                        gain: 0,
                        time_ms: 0,
                        mouth: Vec::new(),
                        facial: Vec::new(),
                        chunks: Vec::new(),
                    },
                ],
            }],
            promotion: None,
        };
        let p = s.to_payload();
        assert_eq!(ConvertedSound::from_payload(&p).unwrap(), s);
        assert!(ConvertedSound::from_payload(&p[..p.len() - 1]).is_err());
        let mut extra = p.clone();
        extra.push(0);
        assert!(ConvertedSound::from_payload(&extra).is_err());

        assert_eq!(p[4], 1, "a sound with no facial sequence keeps its bytes");
        s.ranges[0].permutations[1].facial = vec![5, 6, 7];
        let p = s.to_payload();
        assert_eq!(p[4], 2);
        assert_eq!(ConvertedSound::from_payload(&p).unwrap(), s);
    }
}
