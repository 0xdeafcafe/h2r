//! What a looping sound's tag (`lsnd`) says, its tracks and their pieces, by
//! the offsets of `defs/lsnd.txt`. The music editor (`app::music`) and a save
//! of the Sound screen (`app/mixes/loop_save.rs`) read it.
use map::{FourCC, TagId};

use super::TagDoc;
use super::fx::{Bytes, DocBytes};

pub const LSND: FourCC = FourCC(*b"lsnd");
pub const SND: FourCC = FourCC(*b"snd!");
/// Bytes of a track element (`defs/lsnd.txt`).
pub const TRACK_LEN: u32 = 0x58;
/// Bytes of a detail sound element (`defs/lsnd.txt`).
pub const DETAIL_LEN: u32 = 0x34;
/// Rows of a block read at most.
pub const MAX_ROWS: u32 = 64;

/// One piece of a track: its name in the API, its field in `lsnd.txt` and
/// the offset of its tag reference in the track element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub name: &'static str,
    pub field: &'static str,
    pub offset: u32,
}

/// How many pieces a track has.
pub const PIECE_COUNT: usize = 7;

/// The pieces in `sim_sound::looping::Segment`'s order (`0x44a188`).
pub const PIECES: [Piece; PIECE_COUNT] = [
    Piece { name: "in", field: "sound_in", offset: 0x14 },
    Piece { name: "loop", field: "sound_loop", offset: 0x1c },
    Piece { name: "out", field: "sound_out", offset: 0x24 },
    Piece { name: "alt_trans_in", field: "sound_alternate_transition_in", offset: 0x40 },
    Piece { name: "alt_loop", field: "sound_alternate_loop", offset: 0x2c },
    Piece { name: "alt_trans_out", field: "sound_alternate_transition_out", offset: 0x48 },
    Piece { name: "alt_out", field: "sound_alternate_out", offset: 0x34 },
];

/// One track of a looping sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub index: usize,
    /// `+0`, a string ID's text (empty with none).
    pub name: String,
    /// `+4`.
    pub flags: u32,
    /// `+8`, dB.
    pub gain_db: f32,
    /// `+0xc`, `+0x10`, seconds.
    pub fade_in: f32,
    pub fade_out: f32,
    /// `+0x50`: an alternate swap's crossfade, seconds.
    pub crossfade: f32,
    /// `+0x54`, seconds.
    pub alt_fade_out: f32,
    /// The piece's sound, [`TagId::NULL`] where there is none.
    pub pieces: [TagId; PIECE_COUNT],
}

/// One detail sound: played now and then over the tracks.
#[derive(Clone, Debug, PartialEq)]
pub struct Detail {
    pub index: usize,
    pub name: String,
    pub sound: TagId,
    /// Seconds between plays.
    pub period: [f32; 2],
    pub gain_db: f32,
    pub flags: u32,
}

/// A looping sound as the editor reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Looping {
    /// `+0`.
    pub flags: u32,
    pub tracks: Vec<Track>,
    pub details: Vec<Detail>,
}

pub(super) fn u32_at(m: &dyn Bytes, at: u32) -> u32 {
    m.bytes(at, 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn f32_at(m: &dyn Bytes, at: u32) -> f32 {
    f32::from_bits(u32_at(m, at))
}

/// A tag reference's datum (`+4` of its 8 bytes).
fn tag_at(m: &dyn Bytes, at: u32) -> TagId {
    m.bytes(at, 8)
        .map_or(TagId::NULL, |b| TagId(u32::from_le_bytes([b[4], b[5], b[6], b[7]])))
}

fn rows(m: &dyn Bytes, at: u32, stride: u32) -> (u32, u32) {
    let n = u32_at(m, at).min(MAX_ROWS);
    let a = u32_at(m, at + 4);
    if n == 0 || m.bytes(a, n * stride).is_none() {
        return (0, a);
    }
    (n, a)
}

fn name_at(m: &dyn Bytes, at: u32) -> String {
    let id = u32_at(m, at);
    if id == 0 {
        return String::new();
    }
    m.string(id).unwrap_or_default()
}

/// The looping sound whose element starts at `root`.
pub fn read_at(m: &dyn Bytes, root: u32) -> Looping {
    let (n, at) = rows(m, root + 0x1c, TRACK_LEN);
    let tracks = (0..n)
        .map(|i| {
            let t = at + i * TRACK_LEN;
            Track {
                index: i as usize,
                name: name_at(m, t),
                flags: u32_at(m, t + 4),
                gain_db: f32_at(m, t + 8),
                fade_in: f32_at(m, t + 0xc),
                fade_out: f32_at(m, t + 0x10),
                crossfade: f32_at(m, t + 0x50),
                alt_fade_out: f32_at(m, t + 0x54),
                pieces: PIECES.map(|p| tag_at(m, t + p.offset)),
            }
        })
        .collect();
    let (n, at) = rows(m, root + 0x24, DETAIL_LEN);
    let details = (0..n)
        .map(|i| {
            let d = at + i * DETAIL_LEN;
            Detail {
                index: i as usize,
                name: name_at(m, d),
                sound: tag_at(m, d + 4),
                period: [f32_at(m, d + 0xc), f32_at(m, d + 0x10)],
                gain_db: f32_at(m, d + 0x14),
                flags: u32_at(m, d + 0x18),
            }
        })
        .collect();
    Looping {
        flags: u32_at(m, root),
        tracks,
        details,
    }
}

/// The `lsnd` `tag` of the document, with its edits.
pub fn read(doc: &TagDoc, tag: TagId) -> Result<Looping, String> {
    let t = doc.tag(tag).ok_or("no such tag")?;
    if t.group != LSND {
        return Err(format!(
            "{} is a {} tag, not a looping sound (lsnd)",
            t.name,
            tags::defs::fourcc_text(t.group)
        ));
    }
    let m = DocBytes { doc, tag };
    if m.bytes(t.address, 0x2c).is_none() {
        return Err(format!("{} has no data in this map", doc.tag_label(tag.0)));
    }
    Ok(read_at(&m, t.address))
}
