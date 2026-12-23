//! The callees of the unit animation state `111650` that are typed, as
//! kernels over guest memory ([`GuestMem`]) or a [`Callout`] host,
//! transcribed from `h2 disasm` (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Unit callouts"). `C` is the unit's channels block (body plus the word
//! at `+33e`), `A` its animation block (body plus the word at `+12a`).
//!
//! | Retail | Kernel | What |
//! |---|---|---|
//! | `10dc70 (eax unit) -> al` | [`scales_step`] | the fade `C+40` and the twelve scale bytes `C+50`, the blink byte `C+2` |
//! | `10eaf0 (eax unit) -> al` | [`weights_blend`] | the thirteen weight bytes `C+6e` blended by `C+60 * C+64` |
//! | `10ee70 (edx vector) -> eax` | [`vector_tail`] | the address past a bit vector's words |
//! | `10eea0 (ecx bit, edx vector) -> al` | [`vector_bit`] | one bit of the vector's words |
//! | `110fc0 (eax unit) -> al` | [`channel_name_test`] | `C+a4` is one of four names |
//! | `111010 (ecx unit) -> al` | [`overlay_allows`] | `c7070`, then `A+7c` against a set |
//! | `113910 (eax unit) -> al` | [`timers_tick`] | `1d9320` on the five timers `C+80`..`C+90` |
//! | `10ee20 (ecx block) -> al` | [`block_done`] | the block's flag or its live channel's state (`e6800` inline) |
//! | `10eef0 (eax unit, dl byte; stack 0) -> eax` | [`default_name`] | the name for the body's state `+14c`, and `1ce180` |
//!
//! Float steps are retail's scalar SSE ([`Sse`]); `10eaf0`'s last test is
//! x87 on the `x87` crate's model under the game's control word, and a step
//! the model does not take logs a gap and answers from `f64`, which is
//! exact for the clamped weight it tests. Retail's scratch words below its
//! own `ESP` (`10dc70`'s loop counter and float spill, the saved
//! registers) are not written: no caller reads them.

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use x87::abi::{self, X87Abi, arith_op, src_kind, unary_op};

use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::scenery::{AnimationBlock, block_tail};
use crate::sse::Sse;
use crate::unit_part::UnitPart;
use crate::xmm::Xmm;

const NONE: u32 = u32::MAX;

/// The definition's `+1e8`: the rate the scale bytes decay by (the biped's
/// lipsync decay weight, `Bipd::LIPSYNC_DECAY_WEIGHT`).
const DEFINITION_SCALE_RATE: Off<f32> = Off::new(0x1e8);

guest_layout::layout! {
    /// The unit's channels block (body plus [`UnitPart::CHANNELS_OFFSET`]).
    pub struct Channels: 0xfc {
        /// Flags: bit 1 the blend is busy (`1cc0a0`), bit 7 the action channel has started.
        FLAGS flags @ 0x00: u8,
        /// The blink countdown, `ff` while the fade is not 0.
        BLINK blink @ 0x02: u8,
        /// A countdown stepped by the default name; reset to 4 below 0.
        COUNTDOWN countdown @ 0x03: u8,
        /// A word that is `ffff` without a blink.
        BLINK_WORD blink_word @ 0x36: u16,
        /// The fade's target, none without one.
        TARGET target @ 0x38: u32,
        /// The fade.
        FADE fade @ 0x40: f32,
        /// The twelve scale bytes, signed.
        SCALES scales @ 0x50: [u8; 12],
        /// The weights' rate, above 0 while they blend.
        RATE rate @ 0x60: f32,
        /// How long the weights have blended.
        AGE age @ 0x64: f32,
        /// The weight the live byte moves toward.
        BLEND_TO blend_to @ 0x68: f32,
        /// The weight byte that moves, signed.
        LIVE live @ 0x6c: i16,
        /// The thirteen weight bytes.
        WEIGHTS weights @ 0x6e: [u8; 13],
        /// The five animation timers, a word each ([`callee::TIMER_STEP`]).
        TIMERS timers @ 0x80: [u32; 5],
        /// The channel name.
        NAME name @ 0xa4: u32,
        /// The action channel ([`AnimationChannel`]).
        ACTION action @ 0xdc: u32,
    }
}

guest_layout::layout! {
    /// An animation channel of a block.
    pub struct AnimationChannel: 0x20 {
        /// The graph tag, none when unnamed.
        TAG tag @ 0x00: u32,
        /// The animation index, `ffff` when unnamed.
        INDEX index @ 0x06: u16,
        /// Bit 0 stopped, bit 3 ended.
        STATE state @ 0x11: u8,
        /// Bit 0 playing.
        PLAYING playing @ 0x12: u8,
        /// The playing animation's rate.
        RATE rate @ 0x1c: f32,
    }
}

/// The second channel of an animation block ([`AnimationChannel`]).
const SECOND_CHANNEL: u32 = 0x40;

guest_layout::layout! {
    /// A bit vector: its base, descriptor and count byte.
    pub struct BitVector: 0x9 {
        /// The base the words are offset from.
        BASE base @ 0x00: u32,
        /// The descriptor ([`VectorDescriptor`]).
        DESCRIPTOR descriptor @ 0x04: u32,
        /// The bit count.
        COUNT count @ 0x08: u8,
    }
}

guest_layout::layout! {
    /// A bit vector's descriptor.
    pub struct VectorDescriptor: 0x10 {
        /// A signed byte added to the words' offset.
        SHIFT shift @ 0x00: i8,
        /// A signed half word added to the words' offset.
        HALF half @ 0x06: i16,
        /// A word added to the words' offset.
        WORD word @ 0x0c: u32,
    }
}

/// The image's constants, by the address each is read from.
/// The guest functions.
pub mod callee {
    /// `1d9320 (ecx timer) -> al`: one animation timer stepped.
    pub const TIMER_STEP: u32 = 0x001d_9320;
    /// `c7070 (ecx unit) -> al`: the overlay name is one of the image's five.
    pub const OVERLAY_LINK: u32 = 0x000c_7070;
    /// `1ce180 (ecx, edx, edi block; name, 1, 0)`, `ret 0xc`: the block's
    /// resource request.
    pub const REQUEST: u32 = 0x001c_e180;
}

/// The guest globals and image constants.
pub mod global {
    /// `1.0`.
    pub const ONE: u32 = 0x0045_dbc0;
    /// `1e-4`.
    pub const SMALL: u32 = 0x0045_dbdc;
    /// `10dc70`'s fade steps: down (below `SMALL`), up, and the decay.
    pub const FADE_DOWN: u32 = 0x0045_e074;
    pub const FADE_UP: u32 = 0x0044_07b8;
    pub const FADE_DECAY: u32 = 0x0044_08a4;
    /// `10dc70`'s scale factors: the byte's, the rate's default, the last.
    pub const SCALE_BYTE: u32 = 0x0054_7648;
    pub const SCALE_RATE: u32 = 0x0045_dc84;
    pub const SCALE_LAST: u32 = 0x0045_dd60;
    /// `10eaf0`'s byte factor (the last is [`SCALE_LAST`]).
    pub const WEIGHT_BYTE: u32 = 0x0054_764c;
    /// The game's random stream: the pointer to its record; the seed is
    /// its `+4`.
    pub const RANDOM: u32 = 0x004e_7408;
}

/// The bytes `113910` and `111010` push before their guest call (`ebx`,
/// `esi`): their call `ESP` is the entry `ESP` less these.
pub const TIMERS_FRAME: u32 = 8;
pub const OVERLAY_FRAME: u32 = 8;
/// `10eef0`'s pushes (`ecx` as its kept word, `ebx`, `ebp`, `esi`, `edi`).
pub const NAME_FRAME: u32 = 0x14;

/// The channels block: body plus the word at `+33e`.
pub(crate) fn channels<H: GuestMem + ?Sized>(h: &H, body: u32) -> u32 {
    body.wrapping_add(i32::from(h.field(kind_part(body), UnitPart::CHANNELS_OFFSET)) as u32)
}

/// The animation block: body plus the word at `+12a`.
pub(crate) fn anim_block<H: GuestMem + ?Sized>(h: &H, body: u32) -> u32 {
    body.wrapping_add(i32::from(h.field(body, ObjectCore::ANIMATION_MANAGER)) as u32)
}

/// `10dc70`. With a target (`C+38` not none) the fade `C+40` moves toward
/// it: below `SMALL` by `FADE_DOWN`, floored at 0; otherwise by `FADE_UP`,
/// capped at 1; the answer is 1. Without one the fade decays by
/// `FADE_DECAY` to 0 and each scale byte `C+50..C+5c` becomes `byte *
/// SCALE_BYTE * rate * SCALE_LAST` truncated and clamped to a signed byte
/// (`rate` the definition's `+1e8` when above 0, else `SCALE_RATE`); the
/// answer is whether any is not 0. Then, with the word `C+36` not none, a
/// fade not exactly 0 sets the blink byte `C+2` to `ff`; at 0 a non-zero
/// byte counts down and a zero one is drawn anew, `30 + (draw * e1 >> 16)`.
pub fn scales_step<H: GuestMem + ?Sized>(h: &mut H, unit: Datum) -> bool {
    let mut s = Sse::new();
    let body = h.body(unit);
    let def = h.definition(h.read_u32(body));
    let c = channels(h, body);
    let fade_at = Channels::FADE.at(c);
    if h.field(c, Channels::TARGET) != NONE {
        let v = h.f32_at(fade_at);
        let x = if s.above(h.f32_at(global::SMALL), v) {
            let x = s.add(v, h.f32_at(global::FADE_DOWN));
            if s.above(x, 0.0) { x } else { 0.0 }
        } else {
            let x = s.add(v, h.f32_at(global::FADE_UP));
            let one = h.f32_at(global::ONE);
            if s.above(x, one) { one } else { x }
        };
        h.put_f32(fade_at, x);
        return true;
    }
    let x = s.sub(h.f32_at(fade_at), h.f32_at(global::FADE_DECAY));
    let x = if s.above(x, 0.0) { x } else { 0.0 };
    let (k_byte, k_rate, k_last) = (h.f32_at(global::SCALE_BYTE), h.f32_at(global::SCALE_RATE), h.f32_at(global::SCALE_LAST));
    h.put_f32(fade_at, x);
    let mut any = false;
    for i in 0..12u32 {
        let at = c.wrapping_add(Channels::SCALES.offset + i);
        let rate = h.field(def, DEFINITION_SCALE_RATE);
        let rate = if s.above(rate, 0.0) { rate } else { k_rate };
        let b = f32::from(h.read_u8(at) as i8);
        let v = s.mul(b, k_byte);
        let v = s.mul(v, rate);
        let v = s.mul(v, k_last);
        let n = (Xmm::cvtt(v) as i32).clamp(-128, 127) as u8;
        h.write_u8(at, n);
        any |= n != 0;
    }
    // Retail reads the body again through the table for the word `+36`,
    // and keeps the first channels block for the rest.
    let again = h.body(unit);
    if h.field(channels(h, again), Channels::BLINK_WORD) == 0xffff {
        return any;
    }
    let blink = Channels::BLINK.at(c);
    if s.differs(h.f32_at(fade_at), 0.0) {
        h.write_u8(blink, 0xff);
        return any;
    }
    let k = h.read_u8(blink);
    if k != 0 {
        h.write_u8(blink, k - 1);
        return any;
    }
    let record = h.read_u32(global::RANDOM).wrapping_add(4);
    let seed = h.read_u32(record).wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    h.write_u32(record, seed);
    let draw = ((seed >> 16).wrapping_mul(0xe1) >> 16) as u8;
    h.write_u8(blink, draw.wrapping_add(0x1e));
    any
}

/// `10eaf0`. With `C+60` above 0: `C+64` gains 1 and `t = C+60 * C+64`
/// clamped to `[0, 1]`; each weight byte `C+6e+i` (`i` below 13) is
/// `byte * WEIGHT_BYTE`, moved toward `C+68` by `t` when `i` is the word
/// `C+6c` and scaled by `1 - t` otherwise, times `SCALE_LAST`, truncated
/// and saturated to `ff`. When `|t - 1|` is below `SMALL` (x87) `C+60` and
/// `C+64` go to 0. The answer is 1; without `C+60` above 0 it is 0.
pub fn weights_blend<H: GuestMem + ?Sized>(h: &mut H, unit: Datum) -> bool {
    let mut s = Sse::new();
    let body = h.body(unit);
    let c = channels(h, body);
    let (rate_at, age_at) = (Channels::RATE.at(c), Channels::AGE.at(c));
    if !s.above(h.f32_at(rate_at), 0.0) {
        return false;
    }
    let one = h.f32_at(global::ONE);
    let age = s.add(h.f32_at(age_at), one);
    let t = s.mul(h.f32_at(rate_at), age);
    h.put_f32(age_at, age);
    let t = if s.above(0.0, t) {
        0.0
    } else if s.above(t, one) {
        one
    } else {
        t
    };
    let (k_byte, k_last) = (h.f32_at(global::WEIGHT_BYTE), h.f32_at(global::SCALE_LAST));
    let rest = s.sub(one, t);
    for i in 0..13u32 {
        let at = c.wrapping_add(Channels::WEIGHTS.offset + i);
        let v = s.mul(f32::from(h.read_u8(at)), k_byte);
        let live = i32::from(h.field(c, Channels::LIVE));
        let r = if i as i32 == live {
            let d = s.sub(h.field(c, Channels::BLEND_TO), v);
            let d = s.mul(d, t);
            s.add(d, v)
        } else {
            s.mul(v, rest)
        };
        let r = s.mul(r, k_last);
        let n = Xmm::cvtt(r);
        h.write_u8(at, if n <= 0xff { n as u8 } else { 0xff });
    }
    if near_one(t, one, h.f32_at(global::SMALL)) {
        h.put_f32(rate_at, 0.0);
        h.put_f32(age_at, 0.0);
    }
    true
}

/// `fld t; fsub one; fabs; fld small; fcomip st, st(1); fstp st(0)`, then
/// `ja`: `small` above `|t - one|`, on the x87 model under the game's
/// control word.
fn near_one(t: f32, one: f32, small: f32) -> bool {
    let mut x = X87Abi { control: 0x027f, ..Default::default() };
    let ok = |c: u32| c & abi::status::MASK == abi::status::OK;
    let flags = (|| {
        let steps = [
            abi::ld_f32(&mut x, t.to_bits()),
            abi::arith(&mut x, arith_op::SUB, 0, src_kind::F32, u64::from(one.to_bits())),
            abi::unary(&mut x, unary_op::ABS),
            abi::ld_f32(&mut x, small.to_bits()),
        ];
        if !steps.into_iter().all(ok) {
            return None;
        }
        let flags = abi::cmp(&mut x, 0, src_kind::ST, 1, 1, true);
        (ok(flags) && ok(abi::st_st(&mut x, 0, true))).then_some(flags)
    })();
    match flags {
        Some(f) => f & (abi::EFL_CF | abi::EFL_ZF) == 0,
        None => logging::gap!(
            f64::from(small) > (f64::from(t) - f64::from(one)).abs(),
            "unit weights 10eaf0: the x87 model does not take the weight test of {t}"
        ),
    }
}

/// The word offset of a bit vector's first word: `((count + 31) >> 3 &
/// ~3)` past the base, plus the descriptor's word `+6`, its `+c` and its
/// signed byte `+0`. `vector` is `{base, descriptor, count byte}`.
fn vector_words<H: GuestMem + ?Sized>(h: &H, vector: u32) -> u32 {
    let count = u32::from(h.field(vector, BitVector::COUNT));
    let d = h.field(vector, BitVector::DESCRIPTOR);
    (((count.wrapping_add(0x1f) as i32) >> 3) as u32 & !3)
        .wrapping_add(i32::from(h.field(d, VectorDescriptor::HALF)) as u32)
        .wrapping_add(h.field(d, VectorDescriptor::WORD))
        .wrapping_add(i32::from(h.field(d, VectorDescriptor::SHIFT)) as u32)
}

/// `10ee70`: the vector's base plus `vector_words`.
pub fn vector_tail<H: GuestMem + ?Sized>(h: &H, vector: u32) -> u32 {
    vector_words(h, vector).wrapping_add(h.field(vector, BitVector::BASE))
}

/// `10eea0`: bit `bit & 31` of the word `bit >> 5` (the low word of `ecx`,
/// signed) at the vector's base plus `vector_words`.
pub fn vector_bit<H: GuestMem + ?Sized>(h: &H, bit: u32, vector: u32) -> bool {
    let n = i32::from(bit as u16 as i16);
    let at = vector_words(h, vector).wrapping_add(((n >> 5) as u32).wrapping_mul(4)).wrapping_add(h.field(vector, BitVector::BASE));
    h.read_u32(at) & (1 << (n & 31)) != 0
}

/// `110fc0`'s four names (the jumps compare them signed; the set is exact).
const CHANNEL_NAMES: [u32; 4] = [0x0900_0008, 0x0900_0009, 0x0a00_0066, 0x0f00_067f];

/// `110fc0`: the channels block's name `C+a4` is one of four.
pub fn channel_name_test<H: GuestMem + ?Sized>(h: &H, unit: Datum) -> bool {
    let c = channels(h, h.body(unit));
    CHANNEL_NAMES.contains(&h.field(c, Channels::NAME))
}

/// The overlay names after which `111010` answers 0: the case labels of
/// its switch (signed jumps; the set is exact).
const OVERLAY_STOPS: [u32; 58] = [
    0x0400_004a, 0x0400_076c, 0x0400_076d, 0x0500_000a, 0x0500_0024, 0x0500_00c3, 0x0500_0768, 0x0500_0769,
    0x0500_076a, 0x0500_076b, 0x0600_005f, 0x0600_008c, 0x0600_00cc, 0x0600_00cd, 0x0600_06ac, 0x0700_000d,
    0x0700_002c, 0x0700_0543, 0x0700_076e, 0x0800_00c4, 0x0800_061e, 0x0800_076f, 0x0900_000e, 0x0900_0011,
    0x0900_0012, 0x0900_001f, 0x0900_0020, 0x0a00_000f, 0x0a00_0010, 0x0a00_0013, 0x0a00_002d, 0x0a00_003e,
    0x0a00_0040, 0x0a00_022d, 0x0a00_05b9, 0x0a00_0767, 0x0b00_002e, 0x0b00_022e, 0x0b00_05b2, 0x0c00_0073,
    0x0c00_0075, 0x0c00_0077, 0x0c00_06b3, 0x0c00_06cd, 0x0d00_0021, 0x0d00_002b, 0x0d00_022c, 0x0e00_002a,
    0x0e00_0038, 0x0e00_003b, 0x0e00_00c2, 0x0e00_00c3, 0x0e00_067d, 0x0f00_003a, 0x1000_006c, 0x1100_0074,
    0x1100_0076, 0x1400_05b3,
];

/// `111010` returns the full register. AL is 0 when `c7070` answers (the overlay is one of the image's
/// five) or the overlay name `A+7c` is one of `OVERLAY_STOPS`; 1
/// otherwise. The body is read before the call, as retail keeps it in
/// `esi`.
pub async fn overlay_allows<H: Callout>(h: &mut H, unit: Datum) -> u32 {
    let body = h.body(unit);
    // `eax` is the slot times 3, as retail leaves it; `c7070` keeps its
    // upper bytes in its answer.
    let g = GuestCall::new(callee::OVERLAY_LINK).eax((unit.raw() & 0xffff) * 3).ecx(unit.raw());
    let linked = h.call("unit overlay link c7070", g).await;
    if linked.eax as u8 != 0 {
        return linked.eax & !0xff;
    }
    let name = h.field(anim_block(h, body), block_tail::OVERLAY_NAME);
    // At 111bf4 the parented unit calls c7070 with this entire result.
    // Most paths compare the name. Three branches subtract two switch
    // keys in sequence before the common return replaces AL only.
    let eax = match name {
        0x0700_000d | 0x0a00_002d | 0x0c00_0075 => 0,
        0x0600_06ad..=0x0700_0542 => name.wrapping_sub(0x0700_002c),
        0x0a00_0014..=0x0a00_003f => name.wrapping_sub(0x0a00_003e),
        0x0c00_0074..=0x0c00_06b2 => name.wrapping_sub(0x0c00_0077),
        _ => name,
    };
    (eax & !0xff) | u32::from(!OVERLAY_STOPS.contains(&name))
}

/// `113910`: `1d9320` on each of the five timers `C+80`, `C+84`, ...,
/// `C+90`, in order; the answer is the `or` of their `al`.
pub async fn timers_tick<H: Callout>(h: &mut H, unit: Datum) -> u8 {
    let c = channels(h, h.body(unit));
    let mut any = 0u8;
    for k in 0..5u32 {
        let g = GuestCall::new(callee::TIMER_STEP).ecx(Channels::TIMERS.at(c).wrapping_add(4 * k));
        any |= h.call("unit animation timer 1d9320", g).await.eax as u8;
    }
    any
}

/// `e6800 (eax channel) -> al`, inline (`10ee20` jumps to it): 1 unless
/// the channel plays (bit 0 of `+12`) and has neither stopped nor ended
/// (`+11` bits 0 and 3).
fn channel_idle<H: GuestMem + ?Sized>(h: &H, channel: u32) -> bool {
    !(h.field(channel, AnimationChannel::PLAYING) & 1 != 0 && h.field(channel, AnimationChannel::STATE) & 9 == 0)
}

/// `10ee20`: 1 when bit 0 of the block's `+6c` is set; otherwise the
/// second channel `+40`, when it is named (`+40` and the word `+46` not
/// none), answers `channel_idle`; else the first `+0`, when named, does;
/// with neither the answer is 0.
pub fn block_done<H: GuestMem + ?Sized>(h: &H, block: u32) -> bool {
    if h.field(block, block_tail::FLAGS) & 1 != 0 {
        return true;
    }
    let named = |at: u32| h.field(at, AnimationChannel::TAG) != NONE && h.field(at, AnimationChannel::INDEX) != 0xffff;
    if named(block.wrapping_add(SECOND_CHANNEL)) {
        return channel_idle(h, block.wrapping_add(SECOND_CHANNEL));
    }
    named(block) && channel_idle(h, block)
}

/// The default name `10eef0` falls back to.
const DEFAULT_NAME: u32 = 0x0700_0101;
/// The state that is its own name, and returned at once.
const STATE_AT_ONCE: u32 = 0x0500_00cb;

/// `10eef0`. The body's state `+14c` picks the name: `6000086` and
/// `6000085` step by `byte` (one and two), five others are their own
/// name, `50000cb` answers itself at once, any other answers
/// `DEFAULT_NAME`. With `arg` 0 and the animation block's names live
/// (`10f630` inline: `A+68`, `A+0` and the word `A+6` not none) whose
/// state `A+70` is not the name, the countdown `C+3` steps: below 0 it is
/// reset to 4 and the answer is the name; otherwise `1ce180` requests the
/// name for the block and the answer is the block's state. `entry` is the
/// entry `ESP` of a guest call: retail's `10f630` writes the state into
/// its argument slot `E+4` and the overlay `A+7c` into its kept word
/// `E-4` (both none when the names are not live), and the kernel writes
/// both.
pub async fn default_name<H: Callout>(h: &mut H, entry: Option<u32>, unit: Datum, byte: u8, arg: u8) -> u32 {
    let body = h.body(unit);
    let state = h.field(kind_part(body), UnitPart::CONTROL_HEADER);
    let step = u32::from(byte != 0);
    let name = match state {
        0x0600_0086 => 0x0600_0086 + step,
        0x0600_0085 => 0x0600_0085 + 2 * step,
        0x0600_0084 | 0x0400_0089 | 0x0700_002c | 0x0700_0039 | 0x0700_00c9 => state,
        STATE_AT_ONCE => return state,
        _ => return DEFAULT_NAME,
    };
    if arg != 0 {
        return name;
    }
    let a = anim_block(h, body);
    if h.field(a, AnimationBlock::STATE) == NONE || h.field(a, AnimationBlock::TAG) == NONE || h.field(a, AnimationBlock::INDEX) == 0xffff {
        // `10f673`: both words none.
        if let Some(e) = entry {
            h.write_u32(e.wrapping_add(4), NONE);
            h.write_u32(e.wrapping_sub(4), NONE);
        }
        return name;
    }
    let (current, overlay) = (h.field(a, block_tail::STATE_NAME), h.field(a, block_tail::OVERLAY_NAME));
    if let Some(e) = entry {
        h.write_u32(e.wrapping_add(4), current);
        h.write_u32(e.wrapping_sub(4), overlay);
    }
    if current == name {
        return name;
    }
    let countdown = Channels::COUNTDOWN.at(channels(h, body));
    let k = h.read_u8(countdown).wrapping_sub(1);
    h.write_u8(countdown, k);
    if (k as i8) < 0 {
        h.write_u8(countdown, 4);
        return name;
    }
    // `ebx` and `esi` as retail holds them (the body, the block's state):
    // `1ce180` saves both.
    let g = GuestCall::new(callee::REQUEST).ecx(DEFAULT_NAME).edx(DEFAULT_NAME).ebx(body).esi(current).edi(a).args([name, 1, 0]);
    h.call("unit default name 1ce180", g).await;
    current
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stop_names_are_sorted_and_apart() {
        assert!(OVERLAY_STOPS.windows(2).all(|w| w[0] < w[1]));
        assert!(CHANNEL_NAMES.windows(2).all(|w| w[0] < w[1]));
    }
}
