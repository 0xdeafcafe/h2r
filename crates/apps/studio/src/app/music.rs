//! Looping sounds (`lsnd`) in the music editor
//! (docs/apps/studio/rich-editors.md, "Music: looping sounds"): Halo 2's
//! music and ambience are looping sounds whose tracks each chain up to
//! seven `snd!` pieces (in, loop, out, and the alternate sequence's
//! transitions, loop and out).
//!
//! **Read.** [`read`] takes the tag from the document with its edits, by
//! the offsets of `defs/lsnd.txt` (**D**, the Halo 1 converter's layout,
//! Coagulation's and Beaver Creek's retail loops); the pieces' offsets
//! are also the engine's (`sim_sound::looping::Segment`, **E**). Each
//! value has the named path `tag.set` and the package's `set` lines take.
//!
//! **Sequence.** [`schedule`] plays the tracks the way the engine chains
//! them: `sim_sound`'s segment successors (`0x44a150`, `0x44a16c`), its
//! overlay rule (`Segments::from_track_flags`, `playing::select`) and its
//! out choice (`OutSegment`), driven by a [`Plan`]: when the alternate is
//! asked for and when the loop stops. A segment moves on when its sound
//! ends, as the table does on its instance's end tick. The pieces' lengths
//! are their decoded audio's (permutation 0 of the first pitch range);
//! a piece that cannot be decoded keeps its header's `max_play_time` and
//! is silent in the mix. What the engine draws at random (a permutation,
//! the gain and pitch spread, the detail sounds) is not drawn here.
//!
//! **Remix.** A piece may be swapped for an imported WAV or FLAC file
//! ([`Swap`]): trimmed to a start and end, snapped to the beat a simple
//! tempo detector finds (`sound_edit::tempo`, ours), and for a loop piece
//! given a crossfade that folds its tail over its head so it loops
//! without a seam (`Edit::LoopCrossfade`). The mix plays the swap in the
//! piece's place. [`App::lsnd_save`] writes the remix as package patches:
//! each swap a `raw` patch of the piece's `snd!` (the source WAV and its
//! sidecar of edits, `replace: true`, which the `sound` builder writes
//! over the sound in place), and each changed field of the `lsnd` a
//! `set` patch.
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ::workspace::patches::{self, Patch, RawOp};
use map::{FourCC, TagId};
use sim_sound::looping::Segment;
use sim_sound::segments::playing::{self, Segments};
use sim_sound::segments::stopping::OutSegment;
use sound_edit::tempo::{self, Tempo};
use sound_edit::{Edit, SoundDoc, Wave};

use super::fx::{Bytes, DocBytes};
use super::{App, TagDoc};

pub const LSND: FourCC = FourCC(*b"lsnd");
pub const SND: FourCC = FourCC(*b"snd!");
/// Bytes of a track element (`defs/lsnd.txt`).
pub const TRACK_LEN: u32 = 0x58;
/// Bytes of a detail sound element (`defs/lsnd.txt`).
pub const DETAIL_LEN: u32 = 0x34;
/// Rows of a block read at most.
pub const MAX_ROWS: u32 = 64;
/// The longest plan the mix plays, ms.
pub const MAX_PLAN_MS: f64 = 180_000.0;
/// Sounds one plan may start before it is refused.
pub const MAX_SPANS: usize = 4096;
/// The shortest a piece is taken to be, ms: a zero-length sound cannot
/// spin the chain.
const MIN_PIECE_MS: f64 = 10.0;

/// One piece of a track: its name in the API, its field in `lsnd.txt` and
/// the offset of its tag reference in the track element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub name: &'static str,
    pub field: &'static str,
    pub offset: u32,
}

/// The pieces in `sim_sound`'s [`Segment`] order (`0x44a188`).
pub const PIECES: [Piece; Segment::COUNT] = [
    Piece { name: "in", field: "sound_in", offset: 0x14 },
    Piece { name: "loop", field: "sound_loop", offset: 0x1c },
    Piece { name: "out", field: "sound_out", offset: 0x24 },
    Piece { name: "alt_trans_in", field: "sound_alternate_transition_in", offset: 0x40 },
    Piece { name: "alt_loop", field: "sound_alternate_loop", offset: 0x2c },
    Piece { name: "alt_trans_out", field: "sound_alternate_transition_out", offset: 0x48 },
    Piece { name: "alt_out", field: "sound_alternate_out", offset: 0x34 },
];

/// The piece called `name` ([`Piece::name`]).
pub fn piece_index(name: &str) -> Option<usize> {
    PIECES.iter().position(|p| p.name == name)
}

/// Whether piece `i` repeats (the loop and the alternate loop): the pieces
/// a crossfade folds.
pub fn is_loop_piece(i: usize) -> bool {
    i == usize::from(Segment::LOOP.0) || i == usize::from(Segment::ALT_LOOP.0)
}

/// Track flag bits as the engine reads them (`sim_sound::looping::TrackTag`,
/// **E**); `defs/lsnd.txt` names them from Halo 1's converter (**D**).
pub const TRACK_FLAGS: [(u32, &str); 4] = [
    (1, "in_over_loop"),
    (2, "outs_over"),
    (4, "alternate_over_and_crossfade"),
    (16, "alternate_fades_without_out"),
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
    pub pieces: [TagId; Segment::COUNT],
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

fn u32_at(m: &dyn Bytes, at: u32) -> u32 {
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

/// The named path of track `track`'s field `field`, as `tag.set` and a
/// package's `set` line take it.
pub fn track_path(track: usize, field: &str) -> String {
    format!("tracks[{track}].{field}")
}

/// The numeric fields of a track `lsnd.set` writes: name, offset, and
/// whether it is the `u32` flags (else an `f32`).
pub const TRACK_FIELDS: [(&str, u32, bool); 6] = [
    ("flags", 4, true),
    ("gain", 8, false),
    ("fade_in", 0xc, false),
    ("fade_out", 0x10, false),
    ("alternate_crossfade", 0x50, false),
    ("alternate_fade_out", 0x54, false),
];

/// The address of track `track`'s element of the `lsnd` `tag`.
pub fn track_address(doc: &TagDoc, tag: TagId, track: usize) -> Result<u32, String> {
    let t = doc.tag(tag).ok_or("no such tag")?;
    let m = DocBytes { doc, tag };
    let n = u32_at(&m, t.address + 0x1c);
    if track as u32 >= n.min(MAX_ROWS) {
        return Err(format!("track {track}: the loop has {n}"));
    }
    Ok(u32_at(&m, t.address + 0x20) + track as u32 * TRACK_LEN)
}

/// The `snd!` called `path` in the document (any case).
pub fn sound_named(doc: &TagDoc, path: &str) -> Option<TagId> {
    let path = path.strip_prefix("snd!:").unwrap_or(path);
    doc.tags()
        .iter()
        .find(|t| t.group == SND && t.name.eq_ignore_ascii_case(path))
        .map(|t| t.id)
}

/// The write that sets track `track`'s `field` of `tag` to `value`: a
/// number for [`TRACK_FIELDS`], a `snd!` path (or null for none) for a
/// piece ([`PIECES`]' names or fields). One undo step, as `tag.set`'s.
pub fn set_track_field(
    doc: &TagDoc,
    tag: TagId,
    track: usize,
    field: &str,
    value: &serde_json::Value,
) -> Result<super::TagAction, String> {
    let element = track_address(doc, tag, track)?;
    let (offset, bytes, name) = if let Some(&(name, offset, flags)) =
        TRACK_FIELDS.iter().find(|f| f.0 == field)
    {
        let bytes = if flags {
            let v = value.as_u64().filter(|&v| v <= u64::from(u32::MAX)).ok_or("flags: a whole number")?;
            (v as u32).to_le_bytes().to_vec()
        } else {
            let v = value.as_f64().filter(|v| v.is_finite()).ok_or_else(|| format!("{name}: a number"))?;
            (v as f32).to_le_bytes().to_vec()
        };
        (offset, bytes, name)
    } else if let Some(p) = PIECES.iter().find(|p| p.name == field || p.field == field) {
        let id = match value {
            serde_json::Value::Null => TagId::NULL,
            serde_json::Value::String(path) => {
                sound_named(doc, path).ok_or_else(|| format!("{}: the map has no snd! {path}", p.name))?
            }
            _ => return Err(format!("{}: a snd! path, or null for none", p.name)),
        };
        let group = if id == TagId::NULL { u32::MAX } else { SND.as_u32() };
        let mut bytes = group.to_le_bytes().to_vec();
        bytes.extend_from_slice(&id.0.to_le_bytes());
        (p.offset, bytes, p.field)
    } else {
        let names: Vec<&str> = TRACK_FIELDS.iter().map(|f| f.0).chain(PIECES.iter().map(|p| p.name)).collect();
        return Err(format!("field {field:?}: one of {}", names.join(", ")));
    };
    Ok(super::TagAction::Write(super::TagWrite {
        tag,
        address: element + offset,
        bytes,
        label: track_path(track, name),
        merge: None,
    }))
}

// ---- sequencing -------------------------------------------------------

/// What one preview does: the alternate asked for at `alternate_at_ms`
/// (never, with none), the loop stopped at `stop_at_ms`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub alternate_at_ms: Option<f64>,
    pub stop_at_ms: f64,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            alternate_at_ms: None,
            stop_at_ms: 30_000.0,
        }
    }
}

/// What the sequencer needs of a track: its flags, fades and each piece's
/// length (none where it has no sound).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    pub flags: u32,
    /// An alternate swap's crossfade, seconds.
    pub crossfade: f32,
    /// The fade of every sound of the track at a stop, seconds.
    pub fade_out: f32,
    pub lengths: [Option<f64>; Segment::COUNT],
}

/// One sound the plan starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub track: usize,
    /// Into [`PIECES`].
    pub piece: usize,
    pub start_ms: f64,
    pub length_ms: f64,
    /// Played on top of the segment that follows it, not as the segment.
    pub overlay: bool,
    /// Faded out from `.0` over `.1` ms (a crossfade or the stop).
    pub fade: Option<(f64, f64)>,
}

impl Span {
    /// When it is silent: its end, or its fade's.
    pub fn end_ms(&self) -> f64 {
        let end = self.start_ms + self.length_ms;
        match self.fade {
            Some((at, over)) => end.min(at + over),
            None => end,
        }
    }
}

const NONE: u32 = u32::MAX;

/// One track's chain under the plan.
struct Chain<'a> {
    track: usize,
    timing: &'a Timing,
    options: Segments,
    alternate: bool,
    current: Segment,
    primary: Option<usize>,
    out: &'a mut Vec<Span>,
}

impl Chain<'_> {
    fn length(&self, piece: usize) -> Option<f64> {
        self.timing.lengths.get(piece).copied().flatten().map(|l| l.max(MIN_PIECE_MS))
    }

    fn push(&mut self, piece: usize, at: f64, overlay: bool) -> Result<Option<usize>, String> {
        let Some(length_ms) = self.length(piece) else {
            return Ok(None);
        };
        if self.out.len() >= MAX_SPANS {
            return Err(format!(
                "the plan starts more than {MAX_SPANS} sounds: stop it sooner or lengthen the pieces"
            ));
        }
        self.out.push(Span {
            track: self.track,
            piece,
            start_ms: at,
            length_ms,
            overlay,
            fade: None,
        });
        Ok(Some(self.out.len() - 1))
    }

    /// Move on from `from` at `at` (`Sounds::advance`): the chain's overlay,
    /// then its primary; a chain that stays put replays its own sound.
    fn advance(&mut self, from: Segment, at: f64) -> Result<(), String> {
        let alternate = self.alternate;
        let lengths = self.timing.lengths;
        let choice = playing::select(
            u32::from(from.0),
            NONE,
            self.options,
            |k| Ok::<_, ()>(u32::from(Segment(k as u8).next(alternate).0)),
            |k| Ok(lengths.get(k as usize).copied().flatten().map(|_| k)),
        )
        .map_err(|()| "the chain did not resolve".to_owned())?;
        let segment = Segment(choice.segment as u8);
        if choice.overlay != NONE {
            self.push(choice.overlay as usize, at, true)?;
        }
        self.primary = if choice.primary != NONE {
            self.push(choice.primary as usize, at, false)?
        } else if segment == from && from.next(alternate) == from {
            self.push(usize::from(from.0), at, false)?
        } else {
            None
        };
        self.current = segment;
        Ok(())
    }

    fn primary_end(&self) -> Option<f64> {
        self.primary
            .and_then(|i| self.out.get(i))
            .map(|s| s.start_ms + s.length_ms)
    }
}

/// The sounds `tracks` start under `plan`, as the engine chains them. Each
/// track starts with its in (under its loop when flag bit 0 lays it over),
/// moves on when its segment's sound ends, swaps sequence when the
/// alternate is asked for (crossfading the old sound with flag bit 2), and
/// at the stop fades everything over its fade out and plays its out (the
/// alternate out from the alternate sequence, `OutSegment`).
pub fn schedule(tracks: &[Timing], plan: &Plan) -> Result<Vec<Span>, String> {
    if !(plan.stop_at_ms.is_finite() && (0.0..=MAX_PLAN_MS).contains(&plan.stop_at_ms)) {
        return Err(format!("stop_at_ms: 0 to {MAX_PLAN_MS}"));
    }
    if plan.alternate_at_ms.is_some_and(|a| !(a.is_finite() && a >= 0.0)) {
        return Err("alternate_at_ms: a time of zero or more".into());
    }
    if tracks.len() > sim_sound::looping::TRACKS {
        return Err(format!(
            "{} tracks: the engine plays {} at most and refuses the loop",
            tracks.len(),
            sim_sound::looping::TRACKS
        ));
    }
    let stop = plan.stop_at_ms;
    let mut out = Vec::new();
    for (i, timing) in tracks.iter().enumerate() {
        let first = out.len();
        let mut c = Chain {
            track: i,
            timing,
            options: Segments::from_track_flags(timing.flags),
            alternate: false,
            current: Segment::IN,
            primary: None,
            out: &mut out,
        };
        let intro = c.length(usize::from(Segment::IN.0)).is_some();
        if intro && !c.options.overlay(0) {
            c.primary = c.push(usize::from(Segment::IN.0), 0.0, false)?;
        } else {
            if intro {
                c.push(usize::from(Segment::IN.0), 0.0, true)?;
            }
            c.advance(Segment::IN, 0.0)?;
        }
        loop {
            let end = c.primary_end();
            let asked = plan.alternate_at_ms.filter(|&a| !c.alternate && a < stop);
            if let Some(a) = asked
                && end.is_none_or(|e| a <= e)
            {
                c.alternate = true;
                if c.current.in_alternate() != c.alternate {
                    let old = c.primary;
                    let current = c.current;
                    c.advance(current, a)?;
                    if let Some(old) = old
                        && timing.flags & 4 != 0
                        && c.primary != Some(old)
                    {
                        let fade = f64::from(timing.crossfade.max(0.0)) * 1000.0;
                        if let Some(s) = c.out.get_mut(old) {
                            s.fade = Some((a, fade));
                        }
                    }
                }
                continue;
            }
            match end {
                Some(e) if e < stop => {
                    let current = c.current;
                    c.advance(current, e)?;
                }
                _ => break,
            }
        }
        // The stop: every sound still playing fades, then the out.
        let fade = f64::from(timing.fade_out.max(0.0)) * 1000.0;
        for s in c.out[first..].iter_mut() {
            let sounding = s.start_ms < stop && s.end_ms() > stop;
            if sounding && s.fade.is_none_or(|(at, over)| at + over > stop + fade) {
                s.fade = Some((stop, fade));
            }
        }
        let selector = OutSegment::alternate_selector(c.current.0);
        let alt_out = timing.lengths[usize::from(Segment::ALT_OUT.0)].map(|_| 6);
        let piece = match OutSegment::select(selector, timing.flags, alt_out) {
            OutSegment::Alternate => Segment::ALT_OUT,
            OutSegment::Normal => Segment::OUT,
        };
        c.push(usize::from(piece.0), stop, false)?;
    }
    Ok(out)
}

/// Interleaved stereo at one rate: what [`mix`] reads for a piece.
pub type Stereo = Arc<[f32]>;

/// The plan's sounds mixed to interleaved stereo at `rate`: each span's
/// clip from its start for its length (shorter when the clip is), times
/// its track's linear `gains` (0 mutes), faded linearly where it fades. A
/// span with no clip is silent.
pub fn mix(spans: &[Span], clip: &dyn Fn(usize, usize) -> Option<Stereo>, gains: &[f32], rate: u32) -> Vec<f32> {
    let frame = |ms: f64| (ms.max(0.0) * f64::from(rate) / 1000.0) as usize;
    let total = spans.iter().map(|s| frame(s.end_ms())).max().unwrap_or(0);
    let total = total.min(frame(MAX_PLAN_MS + 60_000.0));
    let mut out = vec![0f32; total * 2];
    for s in spans {
        let gain = gains.get(s.track).copied().unwrap_or(1.0);
        if gain == 0.0 {
            continue;
        }
        let Some(samples) = clip(s.track, s.piece) else { continue };
        let start = frame(s.start_ms);
        let frames = (samples.len() / 2).min(frame(s.length_ms));
        let fade = s.fade.map(|(at, over)| (frame(at), frame(over)));
        for f in 0..frames {
            let at = start + f;
            if at >= total {
                break;
            }
            let mut g = gain;
            if let Some((from, over)) = fade
                && at >= from
            {
                if over == 0 || at >= from + over {
                    break;
                }
                g *= 1.0 - (at - from) as f32 / over as f32;
            }
            out[at * 2] += samples[f * 2] * g;
            out[at * 2 + 1] += samples[f * 2 + 1] * g;
        }
    }
    out
}

/// Each track's linear gain: its own dB, zero when muted or when another
/// track is soloed and it is not.
pub fn track_gains(tracks: &[Track], mute: &[bool], solo: &[bool]) -> Vec<f32> {
    let any_solo = solo.iter().any(|&s| s);
    tracks
        .iter()
        .map(|t| {
            let muted = mute.get(t.index).copied().unwrap_or(false);
            let soloed = solo.get(t.index).copied().unwrap_or(false);
            if muted || (any_solo && !soloed) {
                0.0
            } else {
                10f32.powf(t.gain_db.clamp(-96.0, 24.0) / 20.0)
            }
        })
        .collect()
}

// ---- the remix --------------------------------------------------------

/// An imported file in a piece's place.
#[derive(Clone, Debug, PartialEq)]
pub struct Swap {
    /// The file it came from.
    pub file: PathBuf,
    /// Its samples as imported.
    pub wave: Arc<Wave>,
    /// The part kept, ms of the file; the end of the file with none.
    pub start_ms: f64,
    pub end_ms: Option<f64>,
    /// The crossfade folded over a loop piece's seam, ms (0: none).
    pub crossfade_ms: f64,
    /// Start and end go to the nearest beat of `tempo`.
    pub snap: bool,
    /// What `sound_edit::tempo` found, if anything.
    pub tempo: Option<Tempo>,
    /// Whether the piece loops (its crossfade applies).
    pub looping: bool,
}

impl Swap {
    /// The start and end used: snapped when asked and a tempo was found.
    pub fn bounds(&self) -> (f64, f64) {
        let whole = self.wave.duration_ms() as f64;
        let end = self.end_ms.unwrap_or(whole).min(whole);
        match (self.snap, self.tempo) {
            (true, Some(t)) => {
                let s = t.snap(self.start_ms).min(whole);
                let e = t.snap(end).min(whole);
                if e > s { (s, e) } else { (self.start_ms, end) }
            }
            _ => (self.start_ms, end),
        }
    }

    /// The edits the build applies to the file: the trim, then for a loop
    /// piece the crossfade.
    pub fn edits(&self) -> Vec<Edit> {
        let (start_ms, end_ms) = self.bounds();
        let whole = self.wave.duration_ms() as f64;
        let mut out = Vec::new();
        if start_ms > 0.0 || end_ms < whole {
            out.push(Edit::Trim {
                start_ms,
                end_ms: (end_ms < whole).then_some(end_ms),
            });
        }
        if self.looping && self.crossfade_ms > 0.0 {
            out.push(Edit::LoopCrossfade {
                ms: self.crossfade_ms,
            });
        }
        out
    }

    /// The samples the piece plays: the file through [`Self::edits`].
    pub fn rendered(&self) -> Result<Wave, String> {
        sound_edit::render(&self.wave, &self.edits()).map_err(|e| e.to_string())
    }
}

/// One looping sound's remix.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Remix {
    /// By (track, piece).
    pub swaps: BTreeMap<(usize, usize), Swap>,
    pub mute: Vec<bool>,
    pub solo: Vec<bool>,
    pub plan: Plan,
}

/// The music editor's state in the audition: decoded pieces and remixes,
/// each keyed by the map shown and the tag.
#[derive(Default)]
pub struct Music {
    pieces: HashMap<(String, TagId), Result<(Stereo, u32, f64), String>>,
    remixes: HashMap<(String, TagId), Remix>,
    /// The sound editor's replacements, after their trim, by map, sound,
    /// range and permutation (`app::sound_replace`).
    pub(super) replaced: HashMap<(String, TagId, usize, usize), Arc<Wave>>,
}

/// What the sequencer made of a looping sound: its tracks' timings, the
/// spans, and per piece whether it plays audio or is a placeholder.
#[derive(Clone, Debug, PartialEq)]
pub struct Sequenced {
    pub looping: Looping,
    pub timings: Vec<Timing>,
    pub spans: Vec<Span>,
    /// By (track, piece): `swap`, `decoded`, or why it is silent.
    pub sources: BTreeMap<(usize, usize), Result<&'static str, String>>,
}

/// A mix played or made.
#[derive(Clone, Debug, PartialEq)]
pub struct Mixed {
    pub sequenced: Sequenced,
    pub length_ms: f64,
    pub rate: u32,
    pub output: Option<&'static str>,
}

/// What [`App::lsnd_save`] wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub package: String,
    /// The patches written: swaps' `raw` patches, then the `set` ones.
    pub patches: Vec<String>,
    /// The files written into the package.
    pub files: Vec<String>,
}

/// The leaf of a tag path.
fn leaf(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// The label a remix's patches carry, so a later save replaces them.
pub fn remix_label(lsnd: &str) -> String {
    format!("remix of {lsnd}")
}

impl App {
    fn music_key(&self, id: TagId) -> (String, TagId) {
        self.sound_key(id)
    }

    /// The looping sound `id` of the document the Tags tool shows.
    pub fn lsnd_read(&self, id: TagId) -> Result<Looping, String> {
        read(self.shown_tags(), id)
    }

    /// The remix of `id`, if it has one.
    pub fn lsnd_remix(&self, id: TagId) -> Option<&Remix> {
        self.audition.music.remixes.get(&self.music_key(id))
    }

    /// The remix of `id`, made empty when it has none.
    pub fn lsnd_remix_mut(&mut self, id: TagId) -> &mut Remix {
        let key = self.music_key(id);
        self.audition.music.remixes.entry(key).or_default()
    }

    /// Piece sound `sound` decoded once (permutation 0 of its first pitch
    /// range with any) as stereo at the output's `rate`, with its length;
    /// a sound that does not decode is not tried again.
    fn lsnd_piece(&mut self, sound: TagId, rate: u32) -> Result<(Stereo, f64), String> {
        let key = self.music_key(sound);
        match self.audition.music.pieces.get(&key) {
            Some(Ok((s, r, len))) if *r == rate => return Ok((s.clone(), *len)),
            Some(Err(why)) => return Err(why.clone()),
            _ => {}
        }
        let got = self.lsnd_decode(sound, rate);
        self.audition.music.pieces.insert(key, got.clone());
        got.map(|(s, _, len)| (s, len))
    }

    fn lsnd_decode(&mut self, sound: TagId, rate: u32) -> Result<(Stereo, u32, f64), String> {
        let info = self.sound_info(sound).map_err(|e| e.to_string())?;
        let range = info
            .ranges
            .iter()
            .position(|r| !r.is_empty())
            .ok_or_else(|| "the sound has no permutation".to_owned())?;
        let clip = self.sound_clip(sound, range, 0).map_err(|e| e.to_string())?;
        let stereo: Stereo = clip.stereo(rate).into();
        Ok((stereo, rate, clip.duration_ms() as f64))
    }

    /// A piece's header length (`max_play_time`) when it is not decoded.
    fn lsnd_piece_header_ms(&mut self, sound: TagId) -> Option<f64> {
        self.sound_info(sound).ok().map(|i| f64::from(i.max_play_time_ms))
    }

    /// The looping sound sequenced under its remix's plan (or `plan`): each
    /// piece's length from its swap, its decoded audio, or its header.
    pub fn lsnd_sequence(&mut self, id: TagId, plan: Option<Plan>, rate: u32) -> Result<Sequenced, String> {
        let looping = self.lsnd_read(id)?;
        let remix = self.lsnd_remix(id).cloned().unwrap_or_default();
        let plan = plan.unwrap_or(remix.plan);
        let mut timings = Vec::new();
        let mut sources = BTreeMap::new();
        for t in &looping.tracks {
            let mut lengths = [None; Segment::COUNT];
            for (p, &sound) in t.pieces.iter().enumerate() {
                if let Some(swap) = remix.swaps.get(&(t.index, p)) {
                    let w = swap.rendered()?;
                    lengths[p] = Some(w.duration_ms() as f64);
                    sources.insert((t.index, p), Ok("swap"));
                    continue;
                }
                if sound == TagId::NULL {
                    continue;
                }
                match self.lsnd_piece(sound, rate) {
                    Ok((_, len)) => {
                        lengths[p] = Some(len);
                        sources.insert((t.index, p), Ok("decoded"));
                    }
                    Err(why) => {
                        lengths[p] = self.lsnd_piece_header_ms(sound);
                        sources.insert((t.index, p), Err(why));
                    }
                }
            }
            timings.push(Timing {
                flags: t.flags,
                crossfade: t.crossfade,
                fade_out: t.fade_out,
                lengths,
            });
        }
        let spans = schedule(&timings, &plan)?;
        Ok(Sequenced {
            looping,
            timings,
            spans,
            sources,
        })
    }

    /// The looping sound mixed under its plan with the remix's mute and
    /// solo, at the output's rate; played from `from_ms` when `play`.
    pub fn lsnd_mix(&mut self, id: TagId, plan: Option<Plan>, play: Option<f64>) -> Result<Mixed, String> {
        let rate = self.sound_output_rate().map_err(|e| e.to_string())?;
        let sequenced = self.lsnd_sequence(id, plan, rate)?;
        let remix = self.lsnd_remix(id).cloned().unwrap_or_default();
        let mut clips: HashMap<(usize, usize), Stereo> = HashMap::new();
        for t in &sequenced.looping.tracks {
            for (p, &sound) in t.pieces.iter().enumerate() {
                if let Some(swap) = remix.swaps.get(&(t.index, p)) {
                    let w = swap.rendered()?.resampled(rate);
                    clips.insert((t.index, p), stereo_of(&w));
                } else if sound != TagId::NULL
                    && let Ok((s, _)) = self.lsnd_piece(sound, rate)
                {
                    clips.insert((t.index, p), s);
                }
            }
        }
        let gains = track_gains(&sequenced.looping.tracks, &remix.mute, &remix.solo);
        let samples = mix(
            &sequenced.spans,
            &|t: usize, p: usize| clips.get(&(t, p)).cloned(),
            &gains,
            rate,
        );
        let length_ms = (samples.len() / 2) as f64 * 1000.0 / f64::from(rate);
        let output = match play {
            Some(from_ms) => {
                let from = (from_ms.max(0.0) * f64::from(rate) / 1000.0) as usize;
                Some(self.sound_play_stereo(samples.into(), from, None).map_err(|e| e.to_string())?)
            }
            None => None,
        };
        Ok(Mixed {
            sequenced,
            length_ms,
            rate,
            output,
        })
    }

    /// Put `file` (WAV or FLAC) in piece `piece` of track `track` of `id`:
    /// read, its tempo found, kept from `start_ms` to `end_ms`, snapped to
    /// the beat with `snap`, with `crossfade_ms` over a loop piece's seam.
    #[allow(clippy::too_many_arguments)]
    pub fn lsnd_swap(
        &mut self,
        id: TagId,
        track: usize,
        piece: usize,
        file: &Path,
        start_ms: f64,
        end_ms: Option<f64>,
        crossfade_ms: f64,
        snap: bool,
    ) -> Result<Swap, String> {
        let looping = self.lsnd_read(id)?;
        if track >= looping.tracks.len() {
            return Err(format!("track {track}: the loop has {}", looping.tracks.len()));
        }
        if piece >= PIECES.len() {
            return Err(format!("piece {piece}: there are {}", PIECES.len()));
        }
        if !(start_ms.is_finite() && start_ms >= 0.0)
            || end_ms.is_some_and(|e| !(e.is_finite() && e > start_ms))
            || !(crossfade_ms.is_finite() && crossfade_ms >= 0.0)
        {
            return Err("start_ms of zero or more, end_ms after it, crossfade_ms of zero or more".into());
        }
        let (wave, tempo) = match self.lsnd_remix(id).and_then(|r| r.swaps.get(&(track, piece))) {
            Some(old) if old.file.as_path() == file => (old.wave.clone(), old.tempo),
            _ => {
                let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
                let wave = Wave::from_audio(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
                let tempo = tempo::detect(&wave);
                (Arc::new(wave), tempo)
            }
        };
        let swap = Swap {
            file: file.to_owned(),
            wave,
            start_ms,
            end_ms,
            crossfade_ms,
            snap,
            tempo,
            looping: is_loop_piece(piece),
        };
        // The edits must render before the swap is kept.
        swap.rendered()?;
        self.lsnd_remix_mut(id).swaps.insert((track, piece), swap.clone());
        Ok(swap)
    }

    /// Take piece `piece` of track `track` back to the map's sound; whether
    /// it was swapped.
    pub fn lsnd_unswap(&mut self, id: TagId, track: usize, piece: usize) -> bool {
        self.lsnd_remix_mut(id).swaps.remove(&(track, piece)).is_some()
    }

    /// Write the remix of `id` to package `package` (the write target, else
    /// `scratch`): each swap as its source WAV, a sidecar of its edits with
    /// `replace: true`, and a `raw` patch of the piece's `snd!`; each
    /// changed field of the `lsnd` as a `set` patch. The remix's earlier
    /// patches are replaced; the package's others are left alone.
    pub fn lsnd_save(&mut self, id: TagId, package: Option<&str>) -> Result<Saved, String> {
        let looping = self.lsnd_read(id)?;
        let doc = self.shown_tags();
        let lsnd = super::edit_lines::tag_ref(doc, id).ok_or("the looping sound has no path in this map")?;
        let lsnd_path = lsnd.split_once(':').map_or(lsnd.as_str(), |(_, p)| p).to_owned();
        let label = remix_label(&lsnd);
        let remix = self.lsnd_remix(id).cloned().unwrap_or_default();
        // The swaps' tags first: a piece with no sound has nothing to replace.
        let mut swaps = Vec::new();
        for (&(track, piece), swap) in &remix.swaps {
            let t = looping
                .tracks
                .get(track)
                .ok_or_else(|| format!("track {track} is gone from the loop"))?;
            let sound = t.pieces[piece];
            if sound == TagId::NULL {
                return Err(format!(
                    "track {track}'s {} has no sound to replace: give the track one first (lsnd.set)",
                    PIECES[piece].name
                ));
            }
            let tag = super::edit_lines::tag_ref(doc, sound)
                .ok_or_else(|| format!("track {track}'s {} sound has no path in this map", PIECES[piece].name))?;
            swaps.push((track, piece, tag, swap.clone()));
        }
        let sets = super::edit_lines::of_tag(doc, id).map(|e| e.set).unwrap_or_default();
        let (pkg, dir) = self.package_dir_for(package)?;
        let data = self.data_root();
        let mut files = Vec::new();
        let mut items = Vec::new();
        let mut raws = Vec::new();
        for (track, piece, tag, swap) in &swaps {
            let stem = format!("sources/music/{}/track{track}-{}", leaf(&lsnd_path), PIECES[*piece].name);
            let wav = format!("{stem}.wav");
            let sidecar = format!("{stem}.sound.yaml");
            let doc = SoundDoc {
                edits: swap.edits(),
                replace: true,
                ..SoundDoc::default()
            };
            write_file(&dir, &wav, &swap.wave.to_wav())?;
            write_file(&dir, &sidecar, doc.to_yaml().as_bytes())?;
            items.push((content::package::Kind::Data, sidecar.clone(), None));
            files.push(wav.clone());
            files.push(sidecar);
            raws.push((tag.clone(), wav));
        }
        super::package_doc::ensure_items(&data, &pkg, &items).map_err(|e| e.to_string())?;
        let maps = self.default_maps(&lsnd);
        let mut written = Vec::new();
        self.patches_edit(&pkg, |list| {
            // The remix's earlier patches, and any other replacement of a
            // sound it now replaces (one raw patch per tag).
            list.retain(|p| {
                p.label.as_deref() != Some(label.as_str())
                    && !(p.raw.is_some() && raws.iter().any(|(t, _)| *t == p.tag))
            });
            for (tag, wav) in &raws {
                let id = patches::next_id(list);
                list.push(Patch {
                    id: id.clone(),
                    label: Some(label.clone()),
                    tag: tag.clone(),
                    maps: maps.clone(),
                    on: true,
                    block: Vec::new(),
                    set: Vec::new(),
                    raw: Some(RawOp {
                        image: None,
                        source: wav.clone(),
                        inputs: Vec::new(),
                        was: None,
                    }),
                    new: None,
                    take: None,
                });
                written.push(id);
            }
            for line in &sets {
                let id = patches::next_id(list);
                let mut p = Patch::set(&id, &lsnd, maps.clone(), line.clone());
                p.label = Some(label.clone());
                list.push(p);
                written.push(id);
            }
            Ok(())
        })?;
        Ok(Saved {
            package: pkg,
            patches: written,
            files,
        })
    }
}

/// A wave as interleaved stereo `f32` (mono on both sides).
pub fn stereo_of(w: &Wave) -> Stereo {
    let ch = usize::from(w.channels.max(1));
    let mut out = Vec::with_capacity(w.frames() * 2);
    for f in w.pcm.chunks_exact(ch) {
        out.push(f32::from(f[0]) / 32768.0);
        out.push(f32::from(f[ch.min(2) - 1]) / 32768.0);
    }
    out.into()
}

/// Write `bytes` at `rel` inside the package `dir`, making its folder.
pub(super) fn write_file(dir: &Path, rel: &str, bytes: &[u8]) -> Result<(), String> {
    let path = dir.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    content::store::write_atomic(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
#[path = "music_tests.rs"]
mod tests;
