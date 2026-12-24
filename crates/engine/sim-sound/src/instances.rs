//! The sound table: every sound the sim runs, as a record in a Rust pool
//! (docs/engine/sim-sound/sound-instances.md, "The table").
//!
//! [`Sounds`] is the `kind::SOUND` store: a [`Pool<Instance>`] of 384
//! slots with retail's salts and slot order, and the permutation
//! [`Chooser`]'s history. Both are saved and hashed. [`Sounds::admit`]
//! takes retail's draws from the shared [`Rng`] in retail's order
//! (`0x126000`); [`Sounds::step`] ends sounds on computed ticks and calls
//! the [`OwnerHost`] in retail's order. Nothing here knows a channel, a
//! voice or a device, and nothing reads guest memory: tags arrive as
//! [`SoundTags`], built from the map once.

use std::collections::BTreeMap;

use sim_world::{Fnv64, Pool, Reader, Record, RestoreError, Writer};
pub use sim_world::{Handle, Rng};

use crate::chooser::{ChooseError, Chooser};
use crate::events::TableEvent;
use crate::impulse::Selection;
use crate::looping::pitch::TrackClock;
use crate::owners::{Owner, OwnerHost, Phase, Reason, ramp_done};
use crate::schedule::end_tick;

/// Slots in the pool: retail's `0x180` (`0x125486`).
pub const CAPACITY: u32 = 384;
/// The pool's name seed: `"sound instances"`, whose first two bytes seed
/// the first salt (`0x4534b8`, `data_make_valid`'s copy at `0x16b6d2`).
pub const POOL_NAME: u16 = u16::from_le_bytes(*b"so");
/// `[0x45dc50]`, about `1/65535`: a draw's top 16 bits to `0..=1`.
pub const DRAW_SCALE: u32 = 0x3780_0080;
/// `[0x44a0b4]`: a request whose level plus gain is at or under this is silent.
pub const GAIN_FLOOR: f32 = -64.0;
/// `[0x440c48]`: the gain base of a request with no gain of its own.
pub const DEFAULT_GAIN_BASE: f32 = 0.0;
/// The game thread's x87 control word (53-bit precision, all masked): the
/// pitch draw's extended arithmetic runs under it.
pub const FPU_CONTROL: u16 = 0x027f;

/// A sound tag's datum. The table passes it through; [`SoundTags`] reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TagIndex(pub u32);

/// A draw's top 16 bits times [`DRAW_SCALE`], exactly as the x87 holds it
/// (16 bits by 24 is exact in an `f64`). Steps `rng` once.
pub fn unit_draw(rng: &mut Rng) -> f64 {
    f64::from(rng.next_u32() >> 16) * f64::from(f32::from_bits(DRAW_SCALE))
}

/// The gain draw, `0x125260`: `gain + range * r`, through an `f32`.
pub fn gain_draw(rng: &mut Rng, playback: &Playback) -> f32 {
    let r = unit_draw(rng) as f32;
    ((playback.gain_range - 0.0) * r + 0.0) + playback.gain
}

/// The pitch draw, `0x1252f0`: `lo + (hi - lo) * r` in extended precision
/// under [`FPU_CONTROL`], stored as an `f32` by the caller (`0x126116`).
pub fn pitch_draw(rng: &mut Rng, playback: &Playback) -> f32 {
    use x87::abi::{self as fp, arith_op as op, src_kind as src};
    let draw = rng.next_u32() >> 16;
    let mut fpu = fp::X87Abi::default();
    fp::ldcw(&mut fpu, FPU_CONTROL);
    fp::ld_int(&mut fpu, i64::from(playback.pitch[1]));
    fp::ld_int(&mut fpu, i64::from(playback.pitch[0]));
    fp::ld_int(&mut fpu, i64::from(draw));
    fp::arith(&mut fpu, op::MUL, 0, src::F32, DRAW_SCALE.into());
    fp::xch(&mut fpu, 2);
    fp::arith(&mut fpu, op::SUB, 0, src::ST, 1);
    fp::arith(&mut fpu, op::MUL | fp::ARITH_POP, 2, src::ST, 0);
    fp::xch(&mut fpu, 1);
    fp::arith(&mut fpu, op::ADD, 0, src::ST, 1);
    f32::from_bits(fp::st_f32(&fpu, 0).1.value)
}

/// A gestalt playback row (tag `+6` indexes it, `0x38` bytes a row).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Playback {
    /// `+0x10`: the gain draw's base.
    pub gain: f32,
    /// `+0x14`: the gain draw's spread.
    pub gain_range: f32,
    /// `+0x18`, `+0x1a`: the pitch draw's bounds.
    pub pitch: [i16; 2],
}

/// What admission and the chooser read of one sound tag.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SoundTag {
    /// Tag `+0`: bit 3 sets the instance's source flag bit 0.
    pub flags: u8,
    /// The tag's class's `+0xA` byte (class `+2` into the sound globals'
    /// classes): bit 2 sets the source flag `0x80`, bit 5 turns the
    /// chooser's history off.
    pub class_flags: u8,
    /// Tag `+2`: the sound class ([`crate::class`]).
    pub class: u8,
    pub playback: Playback,
    /// Tag `+8`: the gestalt index of its first pitch range.
    pub first_range: i16,
    /// Tag `+10`.
    pub range_count: i8,
    /// Tag `+11`: the gestalt scale row.
    pub scale: i8,
    /// Tag `+12`: the promotion bank, `0xff` for none.
    pub promotion: u8,
    /// The minimum and maximum distance: the class row's `+0x18` and
    /// `+0x1c` when tag flag `0x400` or `0x800` sets it, else playback `+0`
    /// and `+4` (`0x124fc0`, `0x125010`). A source can override each
    /// ([`distances`]). Presentation only: nothing in the table reads it.
    pub distance: [f32; 2],
}

impl SoundTag {
    pub fn history_off(&self) -> bool {
        self.class_flags & (1 << 5) != 0
    }
}

/// A gestalt pitch range with its bounds row inlined.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PitchRange {
    /// Bounds `+2`, `+4`: the outer bounds for blending and the bounds
    /// used to measure a pitch's distance from this range.
    pub natural: [i16; 2],
    /// Bounds `+6`, `+8`: the pitches the range plays at full gain.
    pub playable: [i16; 2],
    /// Range `+8`: the gestalt index of its first permutation.
    pub first_permutation: i16,
    /// Range `+0xA`.
    pub count: i16,
}

/// A gestalt permutation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Permutation {
    /// `+2`: the chance, in 1/65535ths, a pick of it is skipped.
    pub skip: u16,
    /// Its estimated length in milliseconds at the tag's lowest pitch,
    /// per `0x218ca0` with pitch zero. `None` when the tag gives no length.
    pub length_ms: Option<u32>,
}

/// A gestalt scale row (`20` bytes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scale {
    /// `+8`, `+10`: the pitch a request's scale spans.
    pub pitch: [i16; 2],
}

impl Scale {
    /// The absolute pitch used for both range selection and channel playback.
    /// Keep the draw between the scaled span and the lower bound (0x128ca0).
    pub fn pitch_at(&self, scale: f32, draw: f32) -> f32 {
        let [lo, hi] = self.pitch.map(f32::from);
        ((hi - lo) * scale + draw) + lo
    }
}

/// The static tag data the table reads, built from the map once. Indexes
/// are the gestalt's absolute ones.
pub trait SoundTags {
    fn sound(&self, tag: TagIndex) -> Option<&SoundTag>;
    fn range(&self, index: u16) -> Option<&PitchRange>;
    /// Bounds row `+0`: the recording's natural pitch in cents.
    fn range_natural_pitch(&self, _index: u16) -> i16 {
        0
    }
    fn permutation(&self, index: u16) -> Option<&Permutation>;
    fn scale(&self, index: i8) -> Option<&Scale>;
    /// The promotion bank's range for `rule`, as stored (`0xffff` for none).
    fn promotion(&self, bank: u8, rule: u16) -> Option<u16>;
    /// A looping sound tag's tracks and detail sounds.
    fn looping(&self, _tag: TagIndex) -> Option<&crate::looping::LoopTag> {
        None
    }

    /// The extra playback inputs `0x21b0e0` reads for a track's sound tag.
    fn loop_playback(&self, _tag: TagIndex) -> crate::looping::LoopPlayback {
        crate::looping::LoopPlayback::default()
    }
}

/// [`SoundTags`] as plain vectors.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TagTable {
    pub sounds: BTreeMap<TagIndex, SoundTag>,
    pub ranges: Vec<PitchRange>,
    pub range_pitches: BTreeMap<u16, i16>,
    pub permutations: Vec<Permutation>,
    pub scales: Vec<Scale>,
    /// Per bank, its rows' ranges (`0x218f10`: bank `28` bytes, row `16`).
    pub promotions: Vec<Vec<u16>>,
    pub loops: BTreeMap<TagIndex, crate::looping::LoopTag>,
    pub loop_playback: BTreeMap<TagIndex, crate::looping::LoopPlayback>,
}

impl SoundTags for TagTable {
    fn sound(&self, tag: TagIndex) -> Option<&SoundTag> {
        self.sounds.get(&tag)
    }
    fn range(&self, index: u16) -> Option<&PitchRange> {
        self.ranges.get(usize::from(index))
    }
    fn range_natural_pitch(&self, index: u16) -> i16 {
        self.range_pitches.get(&index).copied().unwrap_or_default()
    }
    fn permutation(&self, index: u16) -> Option<&Permutation> {
        self.permutations.get(usize::from(index))
    }
    fn scale(&self, index: i8) -> Option<&Scale> {
        usize::try_from(index).ok().and_then(|i| self.scales.get(i))
    }
    fn promotion(&self, bank: u8, rule: u16) -> Option<u16> {
        self.promotions.get(usize::from(bank))?.get(usize::from(rule)).copied()
    }
    fn looping(&self, tag: TagIndex) -> Option<&crate::looping::LoopTag> {
        self.loops.get(&tag)
    }

    fn loop_playback(&self, tag: TagIndex) -> crate::looping::LoopPlayback {
        self.loop_playback.get(&tag).copied().unwrap_or_default()
    }
}

/// Where an object's sound sits on it: the owner callback's payload (record
/// `+0x5C`, `0x28` bytes copied from the caller's source `+0x50`). The marker
/// node (`0xFF` for none, which is node 0), the position and the forward
/// vector in the node's space; every tick `0x18c3b0` carries them to the
/// world through the object's node. Floats are kept as bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Attach {
    /// Payload `+0`.
    pub node: u8,
    /// Payload `+4` to `+0xF`.
    pub position: [u32; 3],
    /// Payload `+0x10` to `+0x1B`.
    pub forward: [u32; 3],
}

/// The request's 17 source words (record `+0xC` to `+0x4F`, instance
/// `+0x18` to `+0x5B`): flags, scale, level offset, position and the rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SourceParams(pub [u32; 17]);

impl SourceParams {
    /// The words nothing reads, zeroed: a caller's record carries whatever
    /// its frame held in the words its flags leave unused, so the same
    /// request from two code paths (a lifted caller, a Rust one) differs
    /// there, and the table's saved bytes and hash with it. Word 13 is read
    /// only under word 0 bit 2, word 14 under bit 3, and word 12 only for a
    /// world source with a column (`byte 2` of word 0, [`Scene::heard`]);
    /// words 15 and 16 (record `+0x48`, `+0x4C`) are read by nothing.
    pub fn canonical(mut self) -> Self {
        let w0 = self.0[0];
        self.0[15] = 0;
        self.0[16] = 0;
        if w0 & (1 << 2) == 0 {
            self.0[13] = 0;
        }
        if w0 & (1 << 3) == 0 {
            self.0[14] = 0;
        }
        let column = crate::spatial::SourceSpace::decode((w0 >> 24) as u8) == crate::spatial::SourceSpace::World
            && (w0 >> 16) as u8 != 0;
        if !column {
            self.0[12] = 0;
        }
        self
    }

    /// Word 0's low half: bits 8 and 11 play at once, without delay.
    pub fn flags(&self) -> u16 {
        self.0[0] as u16
    }
    /// Word 1 (record `+0x10`): where in the tag's scale the sound plays.
    pub fn scale(&self) -> f32 {
        f32::from_bits(self.0[1])
    }
    /// Word 2 (record `+0x14`): the level offset `0x1251e0` adds, in dB.
    pub fn level_offset(&self) -> f32 {
        f32::from_bits(self.0[2])
    }
}

/// A sound's minimum and maximum distance (`0x124fc0`, `0x125010`): source
/// word 0 bit 2 takes the minimum from word 13, bit 3 the maximum from word
/// 14, else the tag's ([`SoundTag::distance`]).
pub fn distances(tag: &SoundTag, source: &SourceParams) -> [f32; 2] {
    distance_overrides(tag.distance, source)
}

/// Source distance overrides, applied to the resolved tag/class defaults.
pub fn distance_overrides(defaults: [f32; 2], source: &SourceParams) -> [f32; 2] {
    let word0 = source.0[0];
    let min = if word0 & (1 << 2) != 0 { f32::from_bits(source.0[13]) } else { defaults[0] };
    let max = if word0 & (1 << 3) != 0 { f32::from_bits(source.0[14]) } else { defaults[1] };
    [min, max]
}

/// `0x1251e0`'s value for a sound the phase admits itself (loop segments,
/// detail sounds): the tag's and class's level for the source's scale. The
/// bridge reads the inputs (the tag's curves, the class's runtime state)
/// inside the phase; it draws nothing.
pub trait Levels {
    fn level(&self, tag: TagIndex, source: &SourceParams) -> f32;
    /// The guest function a source that cannot give levels yet names: the
    /// bridge refuses a start by that name rather than admit it at a level
    /// it made up.
    fn refused(&self) -> Option<&'static str> {
        None
    }
}

/// The same level for every sound: tests, and hosts with no class state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flat(pub f32);

impl Levels for Flat {
    fn level(&self, _: TagIndex, _: &SourceParams) -> f32 {
        self.0
    }
}

/// The record fields admission copies unread, as retail stores them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Options {
    /// Instance `+4`: record `+8` with flag bit 1, else 0.
    pub flags: u16,
    /// Instance `+6`: record `+4`.
    pub word_06: u16,
    /// Instance `+8`: record `+0x98` with flag bit 8, else `-1`.
    pub word_08: u32,
    /// Instance `+0xA0`: the promotion rule argument's low byte.
    pub rule: u8,
    /// Instance `+0xA1`: the second argument's low byte.
    pub channel: u8,
    /// Instance `+0xA2`: record `+0x8e`'s low byte sign-extended with flag
    /// bit 6, else `-1`.
    pub word_a2: u16,
    /// Instance `+0xA4`: record `+0x90` with flag bit 9, else `0xff`.
    pub byte_a4: u8,
}

/// One admission request: the record at the start entries' `+0` plus their
/// arguments, read by the bridge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Request {
    pub tag: TagIndex,
    /// The second argument; its low byte is kept.
    pub channel: u8,
    /// The fourth argument: a promotion rule, `-1` for none.
    pub rule: i32,
    /// Record `+4`.
    pub word_04: u16,
    /// Record `+8` (flag bit 1).
    pub flags_08: Option<u32>,
    pub source: SourceParams,
    /// The owner callback's payload when the sound sits on an object's
    /// node (record `+0x5C`, its size word `+0x8C` is `0x28`).
    pub attach: Option<Attach>,
    /// The callback table and payload (flag bit 5), classified.
    pub owner: Owner,
    /// Record `+0x50` (flag bit 3): the object the sound belongs to, when it
    /// has one. Presentation only: the host decides the speaker from it.
    pub object: Option<u32>,
    /// The loop and track that hold it (flags 3 and 4).
    pub track: Option<(Handle, u8)>,
    /// Record `+0x94` (flag bit 7): the gain draw's base.
    pub gain_base: Option<f32>,
    /// Record `+0x9c`, `+0x9e` (flag bit 10): an explicit range and
    /// permutation. Nothing is drawn for them.
    pub selection: Option<(u16, u16)>,
    /// Record `+0x8e` (flag bit 6).
    pub extra_8e: Option<u16>,
    /// Record `+0x90` (flag bit 9).
    pub extra_90: Option<u8>,
    /// Record `+0x98` (flag bit 8).
    pub extra_98: Option<u32>,
    /// `0x1251e0`'s value for the request: the tag's and class's level for
    /// its scale, which reads the class's runtime state. It draws nothing;
    /// the bridge computes it. For an impulse, level plus gain at or under
    /// [`GAIN_FLOOR`] prevents admission.
    pub level: f32,
    /// A looping sound's detail sound: where it plays is the host's
    /// (presentation draws from its own seed copy and reads the listener).
    pub detail: bool,
    /// The track sound this one continues with no gap: a loop's next
    /// segment, started on its predecessor's end tick. Presentation only.
    pub follows: Option<Handle>,
}

impl Request {
    /// A request for `tag` with every optional field absent.
    pub fn new(tag: TagIndex) -> Self {
        Self {
            tag,
            channel: 0,
            rule: -1,
            word_04: 0,
            flags_08: None,
            source: SourceParams::default(),
            attach: None,
            owner: Owner::None,
            object: None,
            track: None,
            gain_base: None,
            selection: None,
            extra_8e: None,
            extra_90: None,
            extra_98: None,
            level: 0.0,
            detail: false,
            follows: None,
        }
    }
}

/// Why admission returned no handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejected {
    /// Level plus gain at or under the floor. The gain draw was taken.
    Silent,
    /// No free slot. An impulse already took its gain draw.
    Full,
    /// The tag is not in [`SoundTags`]. Nothing was drawn.
    UnknownTag(TagIndex),
    /// The tag's scale row is missing. The pitch draw was taken.
    NoScale(i8),
    /// The promotion bank or its row is missing.
    NoPromotion { bank: u8, rule: i32 },
    /// The chooser could not choose; the draws so far were taken.
    Choose(ChooseError),
}

/// One running sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    pub tag: TagIndex,
    pub owner: Owner,
    /// The request's object ([`Request::object`]).
    pub object: Option<u32>,
    /// Range and permutation relative to the tag (`+0x9C`, `+0x9D`). The
    /// chunk is the mixer host's and is always 0 here.
    pub selection: Selection,
    /// `+0x94`: the track gain, or the impulse gain base plus its draw.
    pub gain: f32,
    /// `+0x90`: the pitch draw.
    pub pitch: f32,
    /// `+0x98`: the seed word after the pitch draw.
    pub seed: u32,
    pub source: SourceParams,
    /// Where it sits on its object ([`Attach`]); the owner host moves
    /// `source` to it each tick.
    pub attach: Option<Attach>,
    pub options: Options,
    pub start: u32,
    /// The tick it plays out on. `None` only for a sound nothing ends but a
    /// stop; every admitted sound, loop segments included, has one.
    pub end: Option<u32>,
    pub phase: Phase,
    pub track: Option<(Handle, u8)>,
    pub(crate) track_clock: Option<TrackClock>,
}

impl Record for Instance {
    fn write(&self, w: &mut Writer) {
        w.u32(self.tag.0);
        self.owner.write(w);
        w.u8(self.selection.range as u8);
        w.u8(self.selection.permutation as u8);
        w.u16(self.selection.chunk as u16);
        w.u32(self.gain.to_bits());
        w.u32(self.pitch.to_bits());
        w.u32(self.seed);
        for word in self.source.0 {
            w.u32(word);
        }
        let o = self.options;
        w.u16(o.flags);
        w.u16(o.word_06);
        w.u32(o.word_08);
        w.u8(o.rule);
        w.u8(o.channel);
        w.u16(o.word_a2);
        w.u8(o.byte_a4);
        w.u32(self.start);
        w.u8(u8::from(self.end.is_some()));
        w.u32(self.end.unwrap_or(0));
        match self.phase {
            Phase::Playing => w.u8(0),
            Phase::Fading { since, until } => {
                w.u8(1);
                w.u32(since);
                w.u32(until);
            }
        }
        w.u8(u8::from(self.track.is_some()) + u8::from(self.track_clock.is_some()));
        let (looping, track) = self.track.unwrap_or((Handle::NONE, 0));
        w.u32(looping.raw());
        w.u8(track);
        w.u8(u8::from(self.object.is_some()));
        w.u32(self.object.unwrap_or(u32::MAX));
        if let Some(clock) = self.track_clock {
            w.u64(clock.remaining_ms.to_bits());
            w.u32(clock.pitch.to_bits());
            w.u32(clock.tick);
        }
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let bad = |what| RestoreError::Corrupt { kind: sim_world::kind::SOUND, what };
        let flag = |r: &mut Reader<'_>| match r.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(bad("instance flag byte")),
        };
        let tag = TagIndex(r.u32()?);
        let owner = Owner::read(r)?;
        let selection =
            Selection { range: r.u8()? as i8, permutation: r.u8()? as i8, chunk: r.u16()? as i16 };
        let gain = f32::from_bits(r.u32()?);
        let pitch = f32::from_bits(r.u32()?);
        let seed = r.u32()?;
        let mut source = SourceParams::default();
        for word in &mut source.0 {
            *word = r.u32()?;
        }
        let options = Options {
            flags: r.u16()?,
            word_06: r.u16()?,
            word_08: r.u32()?,
            rule: r.u8()?,
            channel: r.u8()?,
            word_a2: r.u16()?,
            byte_a4: r.u8()?,
        };
        let start = r.u32()?;
        let has_end = flag(r)?;
        let end = r.u32()?;
        let phase = match r.u8()? {
            0 => Phase::Playing,
            1 => Phase::Fading { since: r.u32()?, until: r.u32()? },
            _ => return Err(bad("instance phase")),
        };
        let track_kind = r.u8()?;
        if track_kind > 2 {
            return Err(bad("instance track kind"));
        }
        let looping = Handle::from_raw(r.u32()?);
        let track = r.u8()?;
        let has_object = flag(r)?;
        let object = r.u32()?;
        let track_clock = if track_kind == 2 {
            let remaining_ms = f64::from_bits(r.u64()?);
            let pitch = f32::from_bits(r.u32()?);
            let tick = r.u32()?;
            if !remaining_ms.is_finite() || remaining_ms < 0.0 || !pitch.is_finite() || tick < start || !has_end {
                return Err(bad("instance track clock"));
            }
            Some(TrackClock { remaining_ms, pitch, tick })
        } else {
            None
        };
        Ok(Self {
            tag,
            owner,
            object: has_object.then_some(object),
            selection,
            gain,
            pitch,
            seed,
            source,
            attach: None,
            options,
            start,
            end: has_end.then_some(end),
            phase,
            track: (track_kind != 0).then_some((looping, track)),
            track_clock,
        })
    }
}

/// What the table did, for `sim.ledger` (not saved, not hashed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub admitted: u64,
    pub rejected_silent: u64,
    pub rejected_full: u64,
    /// Admitted with no permutation length: ended on the start tick.
    pub refused_no_length: u64,
    /// Admitted with a length under half a tick: it plays out on its
    /// first step, and a loop segment of it moves the chain on at once.
    pub zero_length: u64,
    /// Finishes by [`Reason`], in [`Reason::ALL`] order.
    pub ended: [u64; 5],
}

impl Counters {
    pub fn ended(&self, reason: Reason) -> u64 {
        self.ended[Reason::ALL.iter().position(|&r| r == reason).unwrap_or(0)]
    }
}

/// How many finishes [`Sounds::recent_ends`] keeps.
pub const RECENT_ENDS: usize = 48;

/// One finish: the tag, the owner's kind, why, and how many ticks it ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndNote {
    pub tag: TagIndex,
    pub owner: &'static str,
    /// The owner's object, when it names one.
    pub object: Option<u32>,
    pub reason: Reason,
    pub tick: u32,
    pub ran: u32,
    /// The ticks it was meant to run (`end - start`), `None` for no end.
    pub length: Option<u32>,
}

/// The `kind::SOUND` store.
pub struct Sounds {
    pub(crate) instances: Pool<Instance>,
    pub(crate) chooser: Chooser,
    pub(crate) loops: Pool<crate::looping::Looping>,
    /// The start layer's rows (`[0x51ebe0]`, [`crate::starts`]).
    pub(crate) starts: Pool<crate::starts::Start>,
    /// Starts and stops since the last step, in call order.
    pub(crate) pending: Vec<TableEvent>,
    /// Starts whose sound ended or was stopped: their stop components wait
    /// for the bridge ([`Sounds::take_start_stops`]). Not saved: the entry
    /// that queued them drains them.
    pub(crate) start_stops: Vec<Handle>,
    pub(crate) counters: Counters,
    /// The last [`RECENT_ENDS`] finishes, oldest first, for `audio.voices`
    /// (not saved, not hashed).
    pub(crate) recent_ends: std::collections::VecDeque<EndNote>,
}

impl Default for Sounds {
    fn default() -> Self {
        Self::new()
    }
}

impl Sounds {
    /// Section version of [`Sounds::encode`]. Version 2 carries a track's
    /// smoothed scale and each pitch-dependent segment's playout clock.
    pub const VERSION: u16 = 2;

    pub fn new() -> Self {
        Self {
            instances: Pool::new(CAPACITY, POOL_NAME),
            chooser: Chooser::new(),
            loops: Pool::new(crate::looping::CAPACITY, crate::looping::POOL_NAME),
            starts: Pool::new(crate::starts::CAPACITY, crate::starts::POOL_NAME),
            pending: Vec::new(),
            start_stops: Vec::new(),
            counters: Counters::default(),
            recent_ends: std::collections::VecDeque::new(),
        }
    }

    pub fn instances(&self) -> &Pool<Instance> {
        &self.instances
    }
    pub fn get(&self, handle: Handle) -> Option<&Instance> {
        self.instances.get(handle)
    }
    /// A sound's BSP location (the source's words 10 and 11, record `+0x40`
    /// and `+0x44`): what `0x125920` re-finds for each spatial sound when a
    /// structure BSP loads. False when the handle is stale.
    pub fn set_location(&mut self, handle: Handle, location: [u32; 2]) -> bool {
        let Some(i) = self.instances.get_mut(handle) else { return false };
        i.source.0[10] = location[0];
        i.source.0[11] = location[1];
        true
    }

    /// The handle names a running sound (retail's pool row `+2` test).
    pub fn live(&self, handle: Handle) -> bool {
        self.instances.get(handle).is_some()
    }
    /// Every running sound and where it plays now, in slot order: a track
    /// sound uses its loop's position and its track's effective scale. An
    /// impulse uses its own source. The host's scene reads this once a frame.
    pub fn sources(&self) -> Vec<(Handle, SourceParams)> {
        self.instances
            .iter()
            .map(|(handle, i)| {
                let looped = i.track.and_then(|(l, track)| self.loops.get(l).map(|l| l.track_source(track.into())));
                (handle, looped.unwrap_or(i.source))
            })
            .collect()
    }

    pub fn chooser(&self) -> &Chooser {
        &self.chooser
    }
    pub fn chooser_mut(&mut self) -> &mut Chooser {
        &mut self.chooser
    }
    /// The last finishes, oldest first ([`EndNote`]).
    pub fn recent_ends(&self) -> impl Iterator<Item = &EndNote> {
        self.recent_ends.iter()
    }

    pub fn counters(&self) -> &Counters {
        &self.counters
    }

    /// Admit a request on `tick`: `0x126000`'s draws, tests and copies in
    /// its order (the doc's "Admission" table).
    pub fn admit(
        &mut self,
        rng: &mut Rng,
        tags: &dyn SoundTags,
        request: Request,
        tick: u32,
    ) -> Result<Handle, Rejected> {
        self.admit_at_range(rng, tags, request, tick, None)
    }

    pub(crate) fn admit_at_range(
        &mut self,
        rng: &mut Rng,
        tags: &dyn SoundTags,
        request: Request,
        tick: u32,
        range: Option<i16>,
    ) -> Result<Handle, Rejected> {
        let tag = *tags.sound(request.tag).ok_or(Rejected::UnknownTag(request.tag))?;
        let gain_base = request.gain_base.unwrap_or(DEFAULT_GAIN_BASE);
        let gain = if request.track.is_some() {
            // `0x21b940` allocates the track sound even at the channel floor.
            // `0x21baa9` copies the track gain and `0x21c5b0` applies the live level.
            gain_base
        } else {
            // 1, 2: the impulse's gain draw, then its level test.
            let gain = gain_base + gain_draw(rng, &tag.playback);
            let audible = request.level + gain > GAIN_FLOOR;
            if !audible {
                self.counters.rejected_silent += 1;
                return Err(Rejected::Silent);
            }
            gain
        };
        // 3: the slot. The record is filled once the selection is known.
        let placeholder = Instance {
            tag: request.tag,
            owner: request.owner,
            object: request.object,
            selection: Selection { range: 0, permutation: 0, chunk: 0 },
            gain,
            pitch: 0.0,
            seed: 0,
            source: request.source,
            attach: request.attach,
            options: Options::default(),
            start: tick,
            end: Some(tick),
            phase: Phase::Playing,
            track: request.track,
            track_clock: None,
        };
        let Some(handle) = self.instances.alloc(placeholder) else {
            self.counters.rejected_full += 1;
            return Err(Rejected::Full);
        };
        match self.fill(rng, tags, &tag, &request, gain, tick, range) {
            Ok(instance) => {
                *self.instances.get_mut(handle).expect("just allocated") = instance;
                self.counters.admitted += 1;
                self.pending.push(TableEvent::Started {
                    handle,
                    tag: instance.tag,
                    object: instance.object,
                    class: tag.class,
                    announcer: instance.owner == Owner::Announcer,
                    selection: instance.selection,
                    gain: instance.gain,
                    pitch: instance.pitch,
                    source: instance.source,
                    looping: instance.track.is_some(),
                    detail: request.detail,
                    level: request.level,
                    distance: distances(&tag, &instance.source),
                    submix_distance: instance.options.word_06 & 2 != 0,
                    track: instance.track,
                    follows: request.follows,
                    custom: instance.options.word_08,
                    seed: instance.seed,
                    tick,
                });
                Ok(handle)
            }
            Err(e) => {
                let _ = self.instances.free(handle);
                Err(e)
            }
        }
    }

    /// Steps 4 to 7: the pitch draw, the copies, the selection, the end.
    #[allow(clippy::too_many_arguments)]
    fn fill(
        &mut self,
        rng: &mut Rng,
        tags: &dyn SoundTags,
        tag: &SoundTag,
        request: &Request,
        gain: f32,
        tick: u32,
        range: Option<i16>,
    ) -> Result<Instance, Rejected> {
        let pitch = if request.track.is_some() {
            // `0x21ba56` through `0x21baa3` draws between two copies of
            // playback +0x18. The first bound is also used at `0x21a966`.
            rng.next_u32();
            f32::from(tag.playback.pitch[0])
        } else {
            pitch_draw(rng, &tag.playback)
        };
        let seed = rng.state();
        let mut source = request.source;
        if tag.flags & 8 != 0 {
            source.0[0] |= 1;
        }
        if tag.class_flags & 4 != 0 {
            source.0[0] |= 0x80;
        }
        let options = Options {
            flags: request.flags_08.map_or(0, |v| v as u16),
            word_06: request.word_04,
            word_08: request.extra_98.unwrap_or(u32::MAX),
            rule: request.rule as u8,
            channel: request.channel,
            word_a2: request.extra_8e.map_or(u16::MAX, |v| v as u8 as i8 as i16 as u16),
            byte_a4: request.extra_90.unwrap_or(0xff),
        };
        let (range, permutation) = match request.selection {
            Some((range, permutation)) => (range as u8 as i8, permutation as u8 as i8),
            None => {
                let range = if let Some(range) = range {
                    i32::from(range)
                } else if request.rule != -1 {
                    promoted_range(tags, tag, request.rule)?
                } else {
                    let scale = tags.scale(tag.scale).ok_or(Rejected::NoScale(tag.scale))?;
                    let wanted = scale.pitch_at(request.source.scale(), pitch);
                    pitch_range(tags, tag, -1, wanted).map_err(Rejected::Choose)?
                };
                let permutation = self
                    .chooser
                    .choose(rng, tags, tag, range as i16)
                    .map_err(Rejected::Choose)?;
                (range as u8 as i8, permutation as u8 as i8)
            }
        };
        let selection = Selection { range, permutation, chunk: 0 };
        let mut track_clock = None;
        let end = match length_ms(tags, tag, selection) {
            Some(ms) => {
                if request.track.is_some() && let Some(scale) = tags.scale(tag.scale) {
                    let natural = tags.range_natural_pitch(selection.range_index(tag.first_range) as u16);
                    track_clock = TrackClock::new(ms, tag, scale, request.source.scale(), pitch, natural, tick);
                }
                let end = track_clock.map_or_else(|| end_tick(tick, ms), TrackClock::end);
                if end == tick {
                    self.counters.zero_length += 1;
                }
                Some(end)
            }
            None => {
                self.counters.refused_no_length += 1;
                Some(tick)
            }
        };
        Ok(Instance {
            tag: request.tag,
            owner: request.owner,
            object: request.object,
            selection,
            gain,
            pitch,
            seed,
            source,
            attach: request.attach,
            options,
            start: tick,
            end,
            phase: Phase::Playing,
            track: request.track,
            track_clock,
        })
    }

    /// Stop a sound (`0x126360`): the owner hears `stopping`, then it fades
    /// for `fade_ticks` and ends with [`Reason::Faded`]. False when the
    /// handle is stale or the sound is already fading.
    pub fn stop(&mut self, handle: Handle, tick: u32, fade_ticks: u32, owners: &mut dyn OwnerHost) -> bool {
        let Some(instance) = self.instances.get(handle).copied() else { return false };
        if instance.phase != Phase::Playing {
            return false;
        }
        if let Owner::Start { start, own } = instance.owner {
            // `0x21db30`: the start's end with reason 1, then the sound is
            // given back to the owner it kept.
            if let Some(host) = instance.owner.host() {
                owners.ended(self, &host, handle, instance.tag, Reason::Stopped);
            }
            self.start_ended(start, Reason::Stopped);
            if let Some(i) = self.instances.get_mut(handle) {
                i.owner = own.owner();
            }
        } else if instance.owner.has_host() {
            owners.stopping(&instance.owner, handle, instance.tag);
        }
        if let Some(i) = self.instances.get_mut(handle) {
            i.phase = Phase::Fading { since: tick, until: tick.saturating_add(fade_ticks) };
        }
        self.pending.push(TableEvent::Stopped { handle, fade_ticks, tick });
        true
    }

    /// Finish a sound: `ended` with it still in the pool, then free it
    /// (`0x127320`, `0x127390`).
    pub fn finish(&mut self, handle: Handle, reason: Reason, tick: u32, owners: &mut dyn OwnerHost) -> Option<TableEvent> {
        let instance = *self.instances.get(handle)?;
        match instance.owner {
            // `0x21da90`: the stop-all tells the start nothing.
            Owner::Start { .. } if reason == Reason::Cleared => {}
            Owner::Start { start, .. } => {
                if let Some(host) = instance.owner.host() {
                    owners.ended(self, &host, handle, instance.tag, reason);
                }
                self.start_ended(start, reason);
            }
            _ if instance.owner.has_host() => owners.ended(self, &instance.owner, handle, instance.tag, reason),
            _ => {}
        }
        if let Owner::Loop { looping, track } = instance.owner {
            self.unlink(looping, track, handle);
        }
        self.instances.free(handle).ok()?;
        self.counters.ended[Reason::ALL.iter().position(|&r| r == reason).unwrap_or(0)] += 1;
        if self.recent_ends.len() == RECENT_ENDS {
            self.recent_ends.pop_front();
        }
        self.recent_ends.push_back(EndNote {
            tag: instance.tag,
            owner: instance.owner.kind_name(),
            object: instance.owner.unit(),
            reason,
            tick,
            ran: tick.saturating_sub(instance.start),
            length: instance.end.map(|e| e.saturating_sub(instance.start)),
        });
        Some(TableEvent::Ended { handle, reason, tick })
    }

    /// The table's part of the sound phase on `tick`. Each instance in slot
    /// order: a finished fade ends with `Faded`, a gone owner with
    /// `OwnerGone`, a due end with `PlayedOut`. Then each running owned
    /// instance gets its mouth. Returns the starts and stops since the last
    /// step in call order, then the ends in slot order.
    pub fn step(&mut self, tick: u32, owners: &mut dyn OwnerHost) -> Vec<TableEvent> {
        let mut out = std::mem::take(&mut self.pending);
        for handle in self.instances.handles() {
            let Some(instance) = self.instances.get(handle).copied() else { continue };
            let reason = if ramp_done(instance.phase, tick) {
                Some(Reason::Faded)
            } else if !self.owner_alive(handle, instance.owner, owners) {
                Some(Reason::OwnerGone)
            } else if instance.end.is_some_and(|end| end <= tick) {
                Some(Reason::PlayedOut)
            } else {
                None
            };
            if let Some(reason) = reason {
                out.extend(self.finish(handle, reason, tick, owners));
            }
        }
        for (_, i) in self.instances.iter() {
            if let Some(host) = i.owner.host() {
                owners.mouth(&host, i.tag, i.selection, tick.saturating_sub(i.start));
            }
        }
        out
    }

    /// `0x21da90` for a start's sound that ended or stopped: the start is
    /// queued for its stop components when [`Sounds::start_sound_ended`]
    /// begins its stop.
    fn start_ended(&mut self, start: Handle, reason: Reason) {
        if self.start_sound_ended(start, reason.code()) {
            self.start_stops.push(start);
        }
    }

    /// The owner's `+0` callback: the host's for its owners, the start
    /// layer's for a start's sounds.
    fn owner_alive(&mut self, handle: Handle, owner: Owner, owners: &mut dyn OwnerHost) -> bool {
        match owner {
            // `0x21d9f0`: the start is not stopping; the owner it keeps is
            // not asked.
            Owner::Start { start, .. } => self.starts.get(start).is_some_and(|s| !s.stopping),
            Owner::Started(start) => self.started_alive(handle, start),
            // `0x21bf00` (the loop table's first slot, `0x44a110`): the loop
            // is still there. One freed (stale, deleted with its map) takes
            // its sounds with it: the next step ends them `OwnerGone`.
            Owner::Loop { looping, .. } => self.loops.get(looping).is_some(),
            owner if !owner.has_host() => true,
            // `0x18c250`: the object is alive, then the sound is placed
            // (`0x18c3b0`), which can find it gone too.
            owner => {
                if !owners.alive(&owner) {
                    return false;
                }
                let Some(instance) = self.instances.get_mut(handle) else { return true };
                owners.place(&owner, handle, instance.tag, instance.attach.as_ref(), &mut instance.source)
            }
        }
    }

    /// `0x21d970` for a sound a start admitted: its start is live and not
    /// done. A running start's sound takes the start's source again
    /// (`0x21db80`): a sound start's sound's source; a tag start's is the
    /// one the sound was admitted with.
    fn started_alive(&mut self, handle: Handle, start: Handle) -> bool {
        let Some(s) = self.starts.get(start).copied() else { return false };
        if s.done {
            return false;
        }
        let followed = match (s.stopping, s.of) {
            (false, crate::starts::StartOf::Sound(sound)) => self.instances.get(sound).map(|i| i.source),
            _ => None,
        };
        if let (Some(source), Some(i)) = (followed, self.instances.get_mut(handle)) {
            i.source = source;
        }
        true
    }

    /// The starts queued by a sound's end or stop, in order. For each the
    /// caller runs [`crate::starts::Mode::Stop`], then
    /// [`Sounds::start_stop_end`].
    pub fn take_start_stops(&mut self) -> Vec<Handle> {
        std::mem::take(&mut self.start_stops)
    }

    /// Finish every sound in slot order with `reason` (the stop-all walk
    /// `0x126400` finishes each with reason `0xA`). Returns the ends.
    pub fn finish_all(&mut self, reason: Reason, tick: u32, owners: &mut dyn OwnerHost) -> Vec<TableEvent> {
        let mut out = Vec::new();
        for handle in self.instances.handles() {
            out.extend(self.finish(handle, reason, tick, owners));
        }
        out
    }

    /// `0x1264c0`'s walk when a class rule spares sounds: every sound in
    /// slot order finishes with `reason` except those in `keep`, whose
    /// start clock restarts at `tick` (retail sets the mixer clock word
    /// `+0x8c` to -1). Pending starts and stops precede their ends.
    pub fn finish_except(&mut self, keep: &[Handle], reason: Reason, tick: u32, owners: &mut dyn OwnerHost) -> Vec<TableEvent> {
        let mut out = std::mem::take(&mut self.pending);
        for handle in self.instances.handles() {
            if keep.contains(&handle) {
                if let Some(i) = self.instances.get_mut(handle) {
                    i.start = tick;
                }
            } else {
                out.extend(self.finish(handle, reason, tick, owners));
            }
        }
        out
    }

    /// `0x21d4d0`: delete every start row. The walk frees each row's
    /// companion reference and the row itself; nothing runs a start's
    /// components, and a sound that belonged to a row finds it gone.
    pub fn starts_free_all(&mut self) {
        for handle in self.starts.handles() {
            let _ = self.starts.free(handle);
        }
    }

    /// `0x126400` after its start walk: each sound whose state byte (`+2`)
    /// is 0, that is each one still playing, finished with `reason`; a
    /// sound already fading is left to end on its own. Pending starts
    /// and stops precede their ends.
    pub fn finish_playing(&mut self, reason: Reason, tick: u32, owners: &mut dyn OwnerHost) -> Vec<TableEvent> {
        let mut out = std::mem::take(&mut self.pending);
        for handle in self.instances.handles() {
            if self.instances.get(handle).is_some_and(|i| i.phase == Phase::Playing) {
                out.extend(self.finish(handle, reason, tick, owners));
            }
        }
        out
    }

    /// `0x1257b0`'s mark on each sound before the wait: the sound's flags
    /// (`+4`) take bit 7 and its fade record (`+0xb0` to `+0xb8`) starts a
    /// `fade_ticks` ramp. No owner hears anything and the state byte stays;
    /// the ramp is the mixer's, so each gets a `Stopped` event for the host.
    pub fn fade_mark_all(&mut self, tick: u32, fade_ticks: u32) -> Vec<TableEvent> {
        let mut out = Vec::new();
        for handle in self.instances.handles() {
            if let Some(i) = self.instances.get_mut(handle) {
                i.options.flags |= 0x80;
                out.push(TableEvent::Stopped { handle, fade_ticks, tick });
            }
        }
        out
    }

    /// The canonical bytes: the instance pool, the chooser, the loop pool,
    /// the start pool, then (only when a sound sits on an object) its
    /// [`Attach`] rows, so a table with none encodes as it always has.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        let pool = self.instances.encode();
        w.u32(pool.len() as u32);
        w.bytes(&pool);
        self.chooser.encode(&mut w);
        let loops = self.loops.encode();
        w.u32(loops.len() as u32);
        w.bytes(&loops);
        let starts = self.starts.encode();
        w.u32(starts.len() as u32);
        w.bytes(&starts);
        let attached: Vec<_> = self.instances.iter().filter_map(|(h, i)| i.attach.map(|a| (h, a))).collect();
        if !attached.is_empty() {
            w.u32(attached.len() as u32);
            for (handle, a) in attached {
                w.u32(handle.raw());
                w.u8(a.node);
                for word in a.position.into_iter().chain(a.forward) {
                    w.u32(word);
                }
            }
        }
        w.finish()
    }

    pub fn decode(version: u16, body: &[u8]) -> Result<Self, RestoreError> {
        let kind = sim_world::kind::SOUND;
        if version != 1 && version != Self::VERSION {
            return Err(RestoreError::SectionVersion { kind, version });
        }
        let mut r = Reader::new(body);
        let len = r.u32()? as usize;
        let pool = r.take(len)?;
        let instances = Pool::decode(kind, CAPACITY, POOL_NAME, 1, pool)?;
        let chooser = Chooser::decode(&mut r)?;
        let len = r.u32()? as usize;
        let loops = r.take(len)?;
        let loops =
            Pool::decode(kind, crate::looping::CAPACITY, crate::looping::POOL_NAME, 1, loops)?;
        let len = r.u32()? as usize;
        let starts = r.take(len)?;
        let starts = Pool::decode(kind, crate::starts::CAPACITY, crate::starts::POOL_NAME, 1, starts)?;
        let mut instances: Pool<Instance> = instances;
        if !r.is_empty() {
            for _ in 0..r.u32()? {
                let handle = Handle::from_raw(r.u32()?);
                let mut attach = Attach { node: r.u8()?, ..Attach::default() };
                for word in attach.position.iter_mut().chain(attach.forward.iter_mut()) {
                    *word = r.u32()?;
                }
                let Some(instance) = instances.get_mut(handle) else {
                    return Err(RestoreError::Corrupt { kind, what: "attach row of a free sound" });
                };
                instance.attach = Some(attach);
            }
        }
        r.end(kind)?;
        Ok(Self { instances, chooser, loops, starts, pending: Vec::new(), start_stops: Vec::new(), counters: Counters::default(), recent_ends: Default::default() })
    }

    pub fn section_hash(&self) -> u64 {
        Fnv64::of(&self.encode())
    }
}

/// The promoted range for `rule`, `0x218f10`: the bank's row, or range 0
/// when the tag has no bank or the row holds none.
pub fn promoted_range(tags: &dyn SoundTags, tag: &SoundTag, rule: i32) -> Result<i32, Rejected> {
    if tag.promotion == 0xff {
        return Ok(0);
    }
    let missing = Rejected::NoPromotion { bank: tag.promotion, rule };
    let row = u16::try_from(rule).map_err(|_| missing)?;
    match tags.promotion(tag.promotion, row).ok_or(missing)? {
        0xffff => Ok(0),
        range => Ok(i32::from(range as i16)),
    }
}

fn plays(range: &PitchRange, pitch: f32) -> bool {
    f32::from(range.playable[0]) <= pitch && pitch <= f32::from(range.playable[1])
}

/// The pitch range for `pitch`, `0x218f50`: the preferred range when it
/// plays the pitch, else the first range in tag order that does, else the
/// nearest by natural bounds. `-1` when the tag has no range with
/// permutations.
pub fn pitch_range(tags: &dyn SoundTags, tag: &SoundTag, preferred: i16, pitch: f32) -> Result<i32, ChooseError> {
    let count = i32::from(tag.range_count);
    let row = |i: i32| {
        let absolute = i32::from(tag.first_range) + i;
        u16::try_from(absolute).ok().and_then(|a| tags.range(a)).ok_or(ChooseError::NoRange { range: absolute })
    };
    if preferred != -1 && i32::from(preferred) < count {
        let r = row(i32::from(preferred))?;
        if plays(r, pitch) && r.count > 0 {
            return Ok(i32::from(preferred));
        }
    }
    let mut best = f32::MAX;
    let mut result = -1;
    for i in 0..count {
        let r = row(i)?;
        if r.count <= 0 {
            continue;
        }
        if plays(r, pitch) {
            return Ok(i);
        }
        let high = f32::from(r.natural[1]);
        let distance = if pitch > high { pitch - high } else { f32::from(r.natural[0]) - pitch };
        if best > distance {
            result = i;
            best = distance;
        }
    }
    Ok(result)
}

/// The length of a selection's permutation, if the tag gives one.
pub fn length_ms(tags: &dyn SoundTags, tag: &SoundTag, selection: Selection) -> Option<u32> {
    let range = u16::try_from(selection.range_index(tag.first_range)).ok()?;
    let range = tags.range(range)?;
    let permutation = u16::try_from(selection.permutation_index(range.first_permutation)).ok()?;
    tags.permutation(permutation)?.length_ms
}

#[cfg(test)]
mod tests;
