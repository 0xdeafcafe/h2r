//! What a line of dialogue does to the mouth of whoever says it
//! (docs/games/h3/sound.md, "Mouths"). Each take of a voiced sound has one
//! in the gestalt's extra infos, in two forms: how open the jaw is at every
//! tick, and which shapes the face makes when.
//!
//! | Part | Fields |
//! |---|---|
//! | section (`0x2c`) | data size `+0`, its address `+0xc`, takes `+0x14`, faces `+0x20` (count, address) |
//! | take (`0x10`) | offset and length of its curve in the data |
//! | face (`0xc`) | count and address of its sequences: one, or none |
//! | sequence (`0x28`) | `f32` first and last second, seconds to fade in and to fade out; keys `+0x1c` |
//! | key (`0x8`) | `i16` milliseconds, three phonemes, a weight for each (127 is all of it) |

use crate::tag::TagMemory;
use crate::{Error, Result};

/// Curve bytes a second.
pub const HZ: f32 = 30.0;
/// The shapes a face makes, numbered from the closed mouth.
pub const PHONEMES: usize = 16;

const SECTION_LEN: usize = 0x2c;
const TAKE_LEN: usize = 0x10;
const FACE_LEN: usize = 0xc;
const SEQUENCE_LEN: usize = 0x28;
const KEY_LEN: usize = 8;
/// A weight that is all of a shape.
const WHOLE: f32 = 127.0;
/// The phoneme that opens the jaw furthest, on Lord Hood and on a marine.
const WIDEST: u8 = 4;
/// More rows or keys than this are not a line's.
const MOST: u32 = 0x1_0000;

/// One take's mouth.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mouth {
    /// How open the jaw is, a byte a tick ([`HZ`]), 255 all the way.
    pub curve: Vec<u8>,
    /// What its face does, if the line has that.
    pub face: Option<Face>,
}

/// The shapes a face makes over a line, in seconds from the line's start. It
/// starts before the first word and ends after the last.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Face {
    /// The first second and the last.
    pub span: [f32; 2],
    /// How long the face takes to begin to speak, and to stop.
    pub fade: [f32; 2],
    /// In order of time.
    pub keys: Vec<Key>,
}

/// Up to three shapes at one time, strongest first. What a key doesn't name,
/// the face doesn't do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Key {
    /// Milliseconds from the line's start.
    pub ms: i16,
    /// Each below [`PHONEMES`].
    pub phonemes: [u8; 3],
    /// How much of each, 127 all of it.
    pub weights: [u8; 3],
}

impl Key {
    /// How much of `phoneme` there is, 0 to 1.
    pub fn weight(&self, phoneme: usize) -> f32 {
        let named = self.phonemes.iter().zip(self.weights).filter(|(p, _)| usize::from(**p) == phoneme);
        let most = named.map(|(_, w)| w).max().unwrap_or(0);
        (f32::from(most) / WHOLE).min(1.0)
    }
}

impl Face {
    /// How much the face speaks at `seconds`, 0 to 1.
    pub fn speaks(&self, seconds: f32) -> f32 {
        let part = |over: f32, by: f32| if by > 0.0 { (over / by).clamp(0.0, 1.0) } else { f32::from(over >= 0.0) };
        let [first, last] = self.span;
        part(seconds - first, self.fade[0]).min(part(last - seconds, self.fade[1]))
    }

    /// How much of each shape there is at `seconds`. It goes from key to key
    /// as Halo 2's does, slowest beside a key.
    pub fn shapes(&self, seconds: f32) -> [f32; PHONEMES] {
        let ms = seconds * 1000.0;
        let after = self.keys.iter().position(|k| f32::from(k.ms) > ms);
        let (from, to) = match after {
            Some(0) => (self.keys.first(), self.keys.first()),
            Some(i) => (self.keys.get(i - 1), self.keys.get(i)),
            None => (self.keys.last(), self.keys.last()),
        };
        let (Some(from), Some(to)) = (from, to) else { return [0.0; PHONEMES] };
        let gap = f32::from(to.ms) - f32::from(from.ms);
        let u = if gap > 0.0 { (ms - f32::from(from.ms)) / gap } else { 0.0 };
        let u = u * u * (3.0 - 2.0 * u);
        std::array::from_fn(|p| from.weight(p) + (to.weight(p) - from.weight(p)) * u)
    }
}

impl Mouth {
    /// Whether it does nothing.
    pub fn is_empty(&self) -> bool {
        self.curve.is_empty() && self.face.is_none()
    }

    /// How open the jaw is at `seconds`, 0 to 1, and 0 outside the line.
    pub fn open(&self, seconds: f32) -> f32 {
        // A tick's own second can read as a hair before it.
        let tick = (seconds * HZ + 1e-3).floor();
        if tick < 0.0 {
            return 0.0;
        }
        self.curve.get(tick as usize).map_or(0.0, |b| f32::from(*b) / 255.0)
    }

    /// Its face, or one that opens as the curve does for a line that has the
    /// curve alone: a cry, as a rule. `None` for a line with neither.
    pub fn shapes(&self) -> Option<Face> {
        if self.face.is_some() || self.curve.is_empty() {
            return self.face.clone();
        }
        let key = |(tick, open): (usize, &u8)| {
            let ms = i16::try_from((tick as f32 * 1000.0 / HZ) as i32).ok()?;
            let weight = (f32::from(*open) * WHOLE / 255.0).round() as u8;
            Some(Key { ms, phonemes: [WIDEST, 0, 0], weights: [weight, 0, 0] })
        };
        let keys = self.curve.iter().enumerate().map_while(key).collect();
        Some(Face { span: [0.0, self.curve.len() as f32 / HZ], fade: [0.0; 2], keys })
    }

    /// The seconds after the line's start by which the mouth is done.
    pub fn ends(&self) -> f32 {
        let said = self.curve.len() as f32 / HZ;
        self.face.as_ref().map_or(said, |f| said.max(f.span[1]))
    }
}

struct Row(Vec<u8>);

impl Row {
    fn read<M: TagMemory>(mem: &mut M, at: u32, len: usize) -> Result<Self> {
        mem.read_addr(at, len).map(Self)
    }

    fn word(&self, at: usize) -> u32 {
        u32::from_be_bytes(self.0[at..at + 4].try_into().expect("four bytes"))
    }

    fn real(&self, at: usize) -> Result<f32> {
        let v = f32::from_bits(self.word(at));
        if v.is_finite() { Ok(v) } else { Err(Error::Invalid(format!("a mouth's time is {v}"))) }
    }

    /// The elements of the block at `at`, `len` bytes each.
    fn block<M: TagMemory>(&self, mem: &mut M, at: usize, len: usize) -> Result<Vec<Self>> {
        let count = self.word(at);
        if count == 0 {
            return Ok(Vec::new());
        }
        if count > MOST {
            return Err(Error::Invalid(format!("a mouth has {count} rows")));
        }
        let all = mem.read_addr(self.word(at + 4), count as usize * len)?;
        Ok(all.chunks_exact(len).map(|row| Self(row.to_vec())).collect())
    }
}

/// The mouths of an extra info whose section is at `at`, one a take.
pub fn read<M: TagMemory>(mem: &mut M, at: u32) -> Result<Vec<Mouth>> {
    let section = Row::read(mem, at, SECTION_LEN)?;
    let size = section.word(0);
    if size > MOST * 16 {
        return Err(Error::Invalid(format!("a sound's mouths are {size} bytes")));
    }
    let data = if size == 0 { Vec::new() } else { mem.read_addr(section.word(0xc), size as usize)? };
    let takes = section.block(mem, 0x14, TAKE_LEN)?;
    let faces = section.block(mem, 0x20, FACE_LEN)?;
    let mut out = Vec::with_capacity(takes.len());
    for (i, take) in takes.iter().enumerate() {
        let (from, len) = (take.word(0) as usize, take.word(4) as usize);
        let curve: &[u8] = match len {
            0 => &[],
            _ => data.get(from..from.saturating_add(len)).ok_or(Error::Bounds {
                what: "mouth curve",
                offset: from as u64,
                size: len as u64,
                limit: data.len() as u64,
            })?,
        };
        let face = match faces.get(i) {
            Some(row) => face(mem, row)?,
            None => None,
        };
        out.push(Mouth { curve: curve.to_vec(), face });
    }
    Ok(out)
}

fn face<M: TagMemory>(mem: &mut M, row: &Row) -> Result<Option<Face>> {
    let sequences = row.block(mem, 0, SEQUENCE_LEN)?;
    let Some(first) = sequences.first() else { return Ok(None) };
    let mut keys = Vec::new();
    for key in first.block(mem, 0x1c, KEY_LEN)? {
        let b = &key.0;
        let phonemes = [b[2], b[3], b[4]];
        if let Some(p) = phonemes.iter().find(|p| usize::from(**p) >= PHONEMES) {
            return Err(Error::Invalid(format!("a mouth makes shape {p} of {PHONEMES}")));
        }
        keys.push(Key { ms: i16::from_be_bytes([b[0], b[1]]), phonemes, weights: [b[5], b[6], b[7]] });
    }
    if keys.is_empty() {
        return Ok(None);
    }
    Ok(Some(Face { span: [first.real(0)?, first.real(4)?], fade: [first.real(8)?, first.real(0xc)?], keys }))
}

#[cfg(test)]
#[path = "mouth_tests.rs"]
mod tests;
