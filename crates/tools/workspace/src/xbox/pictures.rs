//! The pictures of a map for the original Xbox: none takes more than the
//! largest one on the disc ([`MOST`]), which is the most its texture cache
//! is known to hold at once.
//!
//! ```text
//! too large ─► nothing of it is see-through ─► DXT1, half the bytes, the same colours
//!           ─► still too large              ─► its largest copy goes: half as wide and high
//! ```
//!
//! A picture's bytes stay where they are in the file and only get shorter,
//! so nothing else of the map moves.
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use map::{FourCC, Map, RawPointer, ResourceFile};

/// The bytes of the largest picture on the disc, its smaller copies with it:
/// a 1024 by 256 one in 32-bit colour. (V: every image record of
/// `halo2.iso`; no side of one is over 2048.)
pub const MOST: u32 = 1_398_144;
/// A picture's bytes are rounded up to this.
const ROUND: usize = 128;

const HEADER: u32 = 0x4c;
const IMAGES: usize = 0x44;
const IMAGE: u32 = 0x74;

const DXT1: u16 = 14;
const DXT3: u16 = 15;
const DXT5: u16 = 16;

/// A picture that was brought down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Smaller {
    pub tag: String,
    pub was: [u16; 2],
    pub now: [u16; 2],
}

/// A picture that is too large and stays so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Large {
    pub tag: String,
    pub size: [u16; 2],
    pub bytes: u32,
}

/// Bytes to write over a map's metadata, and over raw data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Plan {
    pub fields: Vec<(u32, Vec<u8>)>,
    pub raw: Vec<(RawPointer, u32, Vec<u8>)>,
    pub smaller: Vec<Smaller>,
    pub large: Vec<Large>,
    /// Which of the swaps found their picture.
    pub swapped: Vec<bool>,
}

/// A picture of the map to put another in the place of: the bytes it is
/// stored as, and those that go there, as many.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Swap {
    pub was: Vec<u8>,
    pub now: Vec<u8>,
}

/// A two-dimensional picture as it is stored, its largest copy first.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stored {
    format: u16,
    size: [u16; 2],
    /// Copies after the first.
    copies: u16,
    bytes: Vec<u8>,
}

/// The bytes of one copy of a picture; `None` for a format whose copies do
/// not lie one after the other as plain texels or blocks.
fn copy_bytes(format: u16, [w, h]: [u16; 2]) -> Option<usize> {
    let (w, h) = (usize::from(w), usize::from(h));
    let blocks = w.div_ceil(4) * h.div_ceil(4);
    Some(match format {
        0..=2 | 17 | 18 => w * h,
        3 | 6 | 8 | 9 | 22 | 23 => 2 * w * h,
        10 | 11 => 4 * w * h,
        DXT1 => 8 * blocks,
        DXT3 | DXT5 => 16 * blocks,
        _ => return None,
    })
}

fn halved(size: [u16; 2]) -> [u16; 2] {
    size.map(|v| (v / 2).max(1))
}

impl Stored {
    /// The bytes its copies take, before they are rounded up.
    fn used(&self) -> Option<usize> {
        let sizes = std::iter::successors(Some(self.size), |s| Some(halved(*s)));
        sizes.take(usize::from(self.copies) + 1).map(|s| copy_bytes(self.format, s)).sum()
    }

    /// It without the copies' see-through part, when it has none to lose.
    fn opaque(&self) -> Option<Stored> {
        let used = self.used().filter(|n| *n <= self.bytes.len())?;
        let whole: fn(&[u8]) -> bool = match self.format {
            DXT3 => |alpha: &[u8]| alpha.iter().all(|b| *b == 0xff),
            DXT5 => solid,
            _ => return None,
        };
        let blocks = self.bytes[..used].chunks_exact(16);
        if !blocks.clone().all(|b| whole(&b[..8])) {
            return None;
        }
        let bytes = blocks.flat_map(|b| colours(b[8..].try_into().expect("half a block"))).collect();
        Some(Stored { format: DXT1, bytes, ..self.clone() })
    }

    /// It without its largest copy.
    fn half(&self) -> Option<Stored> {
        let first = copy_bytes(self.format, self.size)?;
        (self.copies > 0 && first < self.bytes.len()).then(|| Stored {
            size: halved(self.size),
            copies: self.copies - 1,
            bytes: self.bytes[first..].to_vec(),
            ..*self
        })
    }

    /// It as the original can hold it, or `None` for one that cannot be
    /// brought down.
    fn fitted(mut self) -> Option<Stored> {
        self.used().filter(|n| *n <= self.bytes.len())?;
        if let Some(opaque) = self.opaque() {
            self = opaque;
        }
        loop {
            let used = self.used()?;
            if used.next_multiple_of(ROUND) <= MOST as usize {
                self.bytes.truncate(used);
                self.bytes.resize(used.next_multiple_of(ROUND), 0);
                return Some(self);
            }
            self = self.half()?;
        }
    }
}

/// Whether every texel of a DXT5 block's alpha is all there.
fn solid(alpha: &[u8]) -> bool {
    let (a, b) = (u32::from(alpha[0]), u32::from(alpha[1]));
    let level = |code: u32| match (code, a > b) {
        (0, _) => a,
        (1, _) => b,
        (n, true) => ((8 - n) * a + (n - 1) * b) / 7,
        (6, false) => 0,
        (7, false) => 255,
        (n, false) => ((6 - n) * a + (n - 1) * b) / 5,
    };
    let codes = alpha[2..8].iter().rev().fold(0u64, |all, b| all << 8 | u64::from(*b));
    (0..16).all(|i| level((codes >> (3 * i) & 7) as u32) == 255)
}

/// The colours of a DXT3 or DXT5 block as a DXT1 one has them. A block of
/// DXT1 whose first colour is not the higher has three colours and a hole.
fn colours(block: [u8; 8]) -> [u8; 8] {
    let [a0, a1, b0, b1, codes @ ..] = block;
    let (a, b) = (u16::from_le_bytes([a0, a1]), u16::from_le_bytes([b0, b1]));
    let codes = u32::from_le_bytes(codes);
    let (a, b, codes) = match a.cmp(&b) {
        std::cmp::Ordering::Greater => (a, b, codes),
        std::cmp::Ordering::Equal => (a, b, 0),
        std::cmp::Ordering::Less => (b, a, codes ^ 0x5555_5555),
    };
    let mut out = [0; 8];
    out[..2].copy_from_slice(&a.to_le_bytes());
    out[2..4].copy_from_slice(&b.to_le_bytes());
    out[4..].copy_from_slice(&codes.to_le_bytes());
    out
}

fn half(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// What to write over `map` so that its own pictures are the ones `swaps`
/// has and none is too large. The disc's shared pictures are the disc's.
pub(super) fn plan<R: Read + Seek>(map: &mut Map<R>, swaps: &[Swap]) -> map::Result<Plan> {
    let mut out = Plan { swapped: vec![false; swaps.len()], ..Plan::default() };
    // What became of the bytes a pointer names: two records may share them.
    let mut done: BTreeMap<u32, Option<Stored>> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let tags: Vec<_> = (map.tags().iter())
        .filter(|t| t.group == FourCC(*b"bitm"))
        .filter_map(|t| Some((t.name.clone().unwrap_or_default(), t.location.filter(|l| l.size >= HEADER)?)))
        .collect();
    for (tag, at) in tags {
        let head = map.read_file_range(at.space.translate(at.address, HEADER)?, HEADER.into())?;
        let (count, images) = (word(&head, IMAGES), word(&head, IMAGES + 4));
        for i in 0..count {
            let Some(record_at) = i.checked_mul(IMAGE).and_then(|v| images.checked_add(v)) else { break };
            // Two tags may share their records.
            if !seen.insert(record_at) {
                continue;
            }
            let record = map.read_file_range(at.space.translate(record_at, IMAGE)?, IMAGE.into())?;
            let size = word(&record, 0x34);
            let Some(raw) =
                RawPointer::decode(word(&record, 0x1c)).filter(|p| p.file == ResourceFile::Local && size > 0)
            else {
                continue;
            };
            let swap = swaps.iter().position(|s| s.was.len() == size as usize);
            if size <= MOST && swap.is_none() {
                continue;
            }
            let sides = [half(&record, 4), half(&record, 6)];
            let fitted = match done.get(&raw.offset) {
                Some(done) => done.clone(),
                None => {
                    let mut bytes = map.read_file_range(raw.offset.into(), size.into())?;
                    if let Some(n) = swap.filter(|n| swaps[*n].was == bytes) {
                        out.swapped[n] = true;
                        bytes.clone_from(&swaps[n].now);
                        out.raw.push((raw, size, bytes.clone()));
                    }
                    let stored = Stored { format: half(&record, 0xc), size: sides, copies: half(&record, 0x14), bytes };
                    // A cube or a volume, and one whose copies are kept in
                    // places of their own, is as it is.
                    let plain = half(&record, 0xa) == 0 && word(&record, 0x38) == 0 && word(&record, 0x3c) == 0;
                    let fitted = if size <= MOST {
                        Some(stored)
                    } else {
                        Some(stored).filter(|_| plain).and_then(Stored::fitted)
                    };
                    if let Some(f) = fitted.as_ref().filter(|_| size > MOST) {
                        out.raw.retain(|(at, ..)| at.offset != raw.offset);
                        out.raw.push((raw, size, f.bytes.clone()));
                    }
                    done.insert(raw.offset, fitted.clone());
                    fitted
                }
            };
            if size <= MOST {
                continue;
            }
            let Some(now) = fitted else {
                out.large.push(Large { tag: tag.clone(), size: sides, bytes: size });
                continue;
            };
            let mut new = record.clone();
            for (at, v) in [(4, now.size[0]), (6, now.size[1]), (0xc, now.format), (0x14, now.copies)] {
                new[at..at + 2].copy_from_slice(&v.to_le_bytes());
            }
            if now.size != sides {
                for at in [0x10, 0x12] {
                    let v = (half(&record, at) as i16) / 2;
                    new[at..at + 2].copy_from_slice(&v.to_le_bytes());
                }
            }
            new[0x34..0x38].copy_from_slice(&(now.bytes.len() as u32).to_le_bytes());
            out.fields.push((record_at, new));
            out.smaller.push(Smaller { tag: tag.clone(), was: sides, now: now.size });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block's texels, as the Xbox's DXT reader has them: DXT1's third
    /// kind of colour is told by the order of the two.
    fn read(b: [u8; 8], dxt1: bool) -> Vec<Option<[u32; 3]>> {
        let (a, c) = (half(&b, 0), half(&b, 2));
        let of = |v: u16| [u32::from(v >> 11), u32::from(v >> 5 & 63), u32::from(v & 31)];
        let mix = |x: u32, y: u32, over: u32| {
            let (p, q) = (of(a), of(c));
            Some([0, 1, 2].map(|i| (x * p[i] + y * q[i]) * 6 / over))
        };
        let four = !dxt1 || a > c;
        (0..16)
            .map(|i| match (word(&b, 4) >> (2 * i) & 3, four) {
                (0, _) => mix(1, 0, 1),
                (1, _) => mix(0, 1, 1),
                (2, true) => mix(2, 1, 3),
                (3, true) => mix(1, 2, 3),
                (2, false) => mix(1, 1, 2),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_block_has_the_same_colours_in_half_the_room() {
        let codes = 0b11_10_01_00_00_01_10_11_11_10_01_00_00_01_10_11u32.to_le_bytes();
        for (a, b) in [(0xf800u16, 0x001fu16), (0x001f, 0xf800), (0x07e0, 0x07e0), (0, 0xffff)] {
            let mut block = [0; 8];
            block[..2].copy_from_slice(&a.to_le_bytes());
            block[2..4].copy_from_slice(&b.to_le_bytes());
            block[4..].copy_from_slice(&codes);
            assert_eq!(read(block, false), read(colours(block), true), "{a:04x} {b:04x}");
        }
    }

    #[test]
    fn a_hole_in_a_picture_is_seen() {
        assert!(solid(&[255, 255, 0, 0, 0, 0, 0, 0]));
        assert!(solid(&[0, 255, 0x49, 0x92, 0x24, 0x49, 0x92, 0x24]), "every code is 1");
        assert!(solid(&[0, 1, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]), "every code is 7");
        assert!(!solid(&[255, 0, 0, 0, 0, 0, 0, 0x20]), "the last texel is 1");
        assert!(!solid(&[254, 254, 0, 0, 0, 0, 0, 0]));
    }

    fn stored(format: u16, side: u16, block: [u8; 16]) -> Stored {
        let mut s = Stored { format, size: [side, side / 2], copies: side.ilog2() as u16, bytes: Vec::new() };
        let used = s.used().unwrap();
        s.bytes = block.repeat(used / 16);
        s
    }

    #[test]
    fn a_picture_comes_down_only_as_far_as_it_has_to() {
        let mut opaque = [0; 16];
        opaque[..2].copy_from_slice(&[255, 255]);
        opaque[8..12].copy_from_slice(&[9, 9, 1, 1]);
        // A dome of a map made here: all of it stays.
        let dome = stored(DXT5, 2048, opaque).fitted().unwrap();
        assert_eq!((dome.format, dome.size, dome.copies), (DXT1, [2048, 1024], 11));
        assert_eq!(dome.bytes.len(), MOST as usize);

        let mut holes = opaque;
        holes[0] = 0;
        let cut = stored(DXT5, 2048, holes).fitted().unwrap();
        assert_eq!((cut.format, cut.size, cut.copies), (DXT5, [1024, 512], 10));
        assert!(cut.bytes.len() <= MOST as usize && cut.used().unwrap() <= cut.bytes.len());

        // One with no copies has nothing to come down to.
        let alone = Stored { format: 11, size: [1024, 512], copies: 0, bytes: vec![0; 1 << 21] };
        assert_eq!(alone.fitted(), None);
        assert_eq!(copy_bytes(12, [4, 4]), None);
    }
}
