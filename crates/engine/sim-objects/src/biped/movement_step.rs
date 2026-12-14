//! The biped's movement step `e24f0` as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md, "Slice 7a bodies"), written
//! from `h2 disasm`: the decisions are Rust, and every guest callee stays one
//! [`Callout`] with the registers and stack arguments retail sets.
//!
//! `e24f0 (stack: object, record, out)`; `ret 0xc`; `al` is whether the step
//! ran (the early exit keeps the byte `ddfb0` answered; the full step
//! answers 1). The record is the update's three-word request, `out` the
//! movement output block `dc5c0` filled. The step runs in this order:
//!
//! | Part | Does |
//! |---|---|
//! | gate | `ddfb0` (a landed or held unit); with the body's `+c1` bit 0 set the settle `b9b90`; a body set to idle with the part's and the aim's bits gives up here |
//! | physics | `1e55d0` over the out block into a frame block; its vectors go to the body `+70`, `+7c` and the out block `+f4`; `1e5af0` and `e2e90` take the movement state and the record |
//! | step word | the record's `+4` word of `0400000c` with the body's `+34a` byte of 1: the `+3a8` counter against the tick, the part's animation word through `1cb970` and `1ce1e0`; the answer of `dd300` goes to `+3a9` |
//! | part | the part's links and the body's state byte (`+3dc`): the aim vectors by `141710`, `1427f0` and `1cd8a0`, or `1cdb00` |
//! | state | the block's flag bit 2 picks `e6f90` or the state 6 gates, then `e5930`; the crouch counter `+3aa` walks to zero |
//! | request | the body's `+134` bit 23 follows the flags (`1c3770`); with the crouch forced, the counter is set from the definition's `+268` and `+26c` |
//! | pose | by the body's `+c0` bit 6: the output position and velocity handed to `1c4b00`, or a position integrated from the block's vector, its bounds, `b87b0`, `b58c0`, `1c4a80`, `b8600` and `bba20` |
//! | tail | the body's `+3a4` ramp: down, or up to 1, by the body's `+148` flags |
//!
//! The frame is retail's, kept in guest memory below the entry's `ESP`: a
//! callee handed a pointer into it (the block, the vectors, the word `1cb970`
//! answers) reads and writes it. `sp` below is retail's `ESP` after the
//! prologue (`sub esp, 0xd0` and four pushes), so a retail `[esp + x]` with
//! no pushes pending is `sp + x`; the slots:
//!
//! | Slot | Holds |
//! |---|---|
//! | `13` | the held byte (`ddfb0`'s answer, then the crouch-forced byte) |
//! | `14` | the object's header offset |
//! | `18`, `1c`, `20` | the integrated position |
//! | `24` | the word `1cb970` answers; later the pose flag byte |
//! | `28`, `2c` | the part and the definition |
//! | `30` | the block `1e55d0` fills (`0x70` bytes: flags at `+0`, vectors at `+c`, `+18`, `+24`, the byte `+54`) |
//! | `3c`, `40`, `44` | the block's velocity (the third scaled by the crouch rate) |
//! | `48`, `54` | the block's two vectors |
//! | `84`, `88` | the block's byte and the vector `b75a0` takes |
//! | `94` | the block's offset vector |
//! | `a0`, `ac` | the two blocks `141710` and `1427f0` fill |

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::post::{crouch_at, landing_at};
use crate::biped_leaves::{KindIds, animation_kind};
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE, SMALL, ZERO};
use crate::xmm::Xmm;

/// Bytes of the frame below the entry's `ESP`: `0xd0` of locals, the four
/// saved registers.
pub const FRAME_BYTES: u32 = 0xe0;

/// The guest functions the step calls (those the other biped kernels also
/// call are named there: `b9b90`, `1c3770`, `1c4b00`,
/// `bba20`, `b58c0`, `1e5af0`).
pub mod addr {
    pub const SETTLE: u32 = 0x000b_9b90;
    pub const PHYSICS: u32 = 0x001e_55d0;
    pub const MOVE_VECTORS: u32 = 0x001e_5af0;
    pub const STATE_RECORD: u32 = 0x000e_2e90;
    pub const BLOCK_VECTOR: u32 = 0x000b_75a0;
    pub const ANIMATION_FIND: u32 = 0x001c_b970;
    pub const ANIMATION_START: u32 = 0x001c_e1e0;
    pub const AIM_CROSS: u32 = 0x0014_1710;
    pub const AIM_BASIS: u32 = 0x0014_27f0;
    pub const AIM_APPLY: u32 = 0x001c_d8a0;
    pub const PART_APPLY: u32 = 0x001c_db00;
    pub const STATE4_FINISH: u32 = 0x000e_6f90;
    pub const STATE_TIMER: u32 = 0x000e_5930;
    pub const CROUCH_WALK: u32 = 0x000e_0c70;
    pub const REQUEST: u32 = 0x001c_3770;
    pub const CROUCH_RATE: u32 = 0x000d_d7d0;
    pub const POSE_CHECK: u32 = 0x000b_87b0;
    pub const ENTITY_EVENT: u32 = 0x000b_58c0;
    pub const ROOT_UPDATE: u32 = 0x001c_4a80;
    pub const ROOT_SETTLE: u32 = 0x000b_8600;
    pub const WAKE: u32 = 0x000b_ba20;
    pub const CLAMP_VELOCITY: u32 = 0x001c_4b00;
}
use addr as a;

/// The globals the step reads.
mod at {
    pub const OBJECTS: u32 = 0x004e_0300;
    pub const UNITS: u32 = 0x0051_e9b8;
    pub const TICK: u32 = 0x0051_0c54;
    pub const MODE_RECORD: u32 = 0x004e_6948;
    pub const ZERO_VECTOR: u32 = 0x0046_87a4;
    pub const COUNT_LIMIT: u32 = 0x0045_dc68;
    pub const CROUCH_SCALE: u32 = 0x0044_07b8;
    pub const CROUCH_BASE: u32 = 0x0045_dbbc;
    pub const BOUND_LOW: u32 = 0x0045_e4ac;
    pub const BOUND_HIGH: u32 = 0x0045_dffc;
    pub const RAMP_RATE: u32 = 0x0045_dc10;
    pub const RAMP_FLOOR: u32 = 0x0045_dbcc;
    pub const RAMP_DOWN: u32 = 0x0045_dbfc;
    /// The physics constants record; gravity is its first float.
    pub const PHYSICS_CONSTANTS: u32 = 0x0051_e9c4;
}

const NONE: u32 = u32::MAX;
/// The record's step word: the first of the animation words `dd300` sorts.
const STEP_WORD: u32 = 0x0400_000c;
/// The animation key `1cb970` is asked for twice.
const ANIMATION_KEY: u32 = 0x0700_0101;
/// The part's word that gives the step up at once.
const PART_SKIP_WORD: u32 = 0x0e00_00c2;

/// The object table's data, `[[0x4e0300] + 0x44]`.
fn objects<H: GuestMem>(h: &H) -> u32 {
    h.read_u32(h.read_u32(at::OBJECTS).wrapping_add(0x44))
}

/// `ddfb0`: movement keeps a held unit active even at rest. State 3
/// checks only the unit, state 6 always moves, and `+34b` vetoes both.
fn held_at(h: &impl GuestMem, body: u32) -> bool {
    if h.read_u8(body.wrapping_add(0x34b)) != 0 {
        return false;
    }
    let unit = h.read_u32(body.wrapping_add(0xb4));
    let held = unit != NONE && {
        let table = h.read_u32(h.read_u32(at::UNITS).wrapping_add(0x44));
        let row = table.wrapping_add((unit & 0xffff) * 160);
        let view = h.read_u32(row.wrapping_add(0x70));
        h.read_u8(view.wrapping_add(0x44)) != 0 && h.read_u32(row.wrapping_add(4)) & (1 << 18) == 0
    };
    match h.read_u8(body.wrapping_add(0x3dc)) {
        3 => held,
        4..=6 => true,
        _ => {
            // de022..de056 sums f32 squares in x87's 53-bit mode. Even
            // the smallest and largest f32 squares fit f64. The jbe also
            // succeeds for an unordered comparison.
            let [x, y, z] = [0x1b0, 0x1b4, 0x1b8].map(|at| f64::from(h.f32_at(body.wrapping_add(at))));
            let length_squared = (x * x + y * y) + z * z;
            !(f64::from(h.f32_at(SMALL)) > length_squared.abs()) || held || landing_at(h, body)
        }
    }
}

/// The animation request half of `e24f0`, for a biped a registered step
/// moves (docs/games/h3/bipeds.md, "The engine host"): the character
/// physics `1e55d0` over the out block into a frame block, whose words `+4`
/// and `+8` (the movement kind and its byte) `e2e90` turns into the record's
/// animation names, as `e24f0` does. The block's vectors are not handed to
/// the body: the registered step has moved it, and nothing moves twice.
/// `out` is the block `dc5c0` filled and `1e5af0` turned.
pub async fn animation_request<H: Callout>(h: &mut H, entry: u32, object: u32, record: u32, out: u32) {
    let sp = entry.wrapping_sub(FRAME_BYTES);
    h.enter(sp);
    let block = sp.wrapping_add(0x30);
    let header_off = (object & 0xffff).wrapping_mul(12);
    let body = h.read_u32(objects(h).wrapping_add(header_off).wrapping_add(8));
    let state_at = body.wrapping_add(0x3dc);
    h.call("animation request physics 1e55d0", GuestCall::new(a::PHYSICS).eax(block).args([state_at, out])).await;
    let (kind, byte) = (h.read_u32(block.wrapping_add(4)), h.read_u32(block.wrapping_add(8)));
    h.call(
        "animation request state record e2e90",
        GuestCall::new(a::STATE_RECORD).eax(object).ebx(record).edi(record.wrapping_add(4)).args([kind, byte, record.wrapping_add(8)]),
    )
    .await;
}

/// `e24f0 (object, record, out)`; the `al` it answers.
#[allow(clippy::too_many_lines)]
pub async fn movement_step<H: Callout>(h: &mut H, entry: u32, object: u32, record: u32, out: u32, ids: &KindIds) -> u8 {
    let sp = entry.wrapping_sub(FRAME_BYTES);
    h.enter(sp);
    let s = |n: u32| sp.wrapping_add(n);
    let mut x = Xmm::new();

    // A guest call keeping `xmm3..xmm7` as retail's callee leaves them.
    macro_rules! call {
        ($what:expr, $c:expr) => {{
            let c = x.pass($c, &[3, 4, 5, 6, 7]);
            let r = h.call($what, c).await;
            x.adopt(&r, &[3, 4, 5, 6, 7]);
            r
        }};
    }
    // Three words from `from` to `to`.
    macro_rules! copy3 {
        ($from:expr, $to:expr) => {{
            let (from, to) = ($from, $to);
            for i in 0..3 {
                let v = h.read_u32(from.wrapping_add(i * 4));
                h.write_u32(to.wrapping_add(i * 4), v);
            }
        }};
    }
    // `body.3a4` stored, then `to` when `jb` is not taken.
    macro_rules! ramp_store {
        ($body:expr, $first:expr, $second:expr, $jb:expr) => {{
            h.put_f32($body.wrapping_add(0x3a4), $first);
            if !$jb {
                h.put_f32($body.wrapping_add(0x3a4), $second);
            }
        }};
    }

    // The body, its definition, the part and the aim byte.
    let header_off = (object & 0xffff).wrapping_mul(12);
    let body = h.read_u32(objects(h).wrapping_add(header_off).wrapping_add(8));
    h.write_u32(s(0x14), header_off);
    let part_off = h.read_u16(body.wrapping_add(0x12a)) as i16 as i32 as u32;
    let aim_off = h.read_u16(body.wrapping_add(0x33e)) as i16 as i32 as u32;
    let def = h.definition(h.read_u32(body));
    let b348 = h.read_u8(body.wrapping_add(0x348));
    h.write_u8(body.wrapping_add(0x348), b348 & 0xef);
    let part = body.wrapping_add(part_off);
    let aim = body.wrapping_add(aim_off);
    h.write_u32(s(0x2c), def);
    h.write_u32(s(0x28), part);
    h.write_u8(s(0x13), 0);

    // The gate: held, then the settle, then the idle give-up.
    let held = held_at(h, body);
    let mut gated = true;
    if held {
        let c1 = h.read_u8(body.wrapping_add(0xc1)) & 1 != 0;
        h.write_u8(s(0x13), 1);
        if !c1 {
            gated = false;
        } else {
            call!("movement step settle b9b90", GuestCall::new(a::SETTLE).edx(0).args([object]));
        }
    }
    if gated {
        let c1 = h.read_u8(body.wrapping_add(0xc1)) & 1 != 0;
        let idle = (h.read_u8(body.wrapping_add(0x10a)) >> 2) & 1 != 0;
        if c1 && idle {
            if h.read_u8(part.wrapping_add(0x6c)) & 1 != 0 {
                return h.read_u8(s(0x13));
            }
            if (h.read_u8(aim) >> 2) & 1 != 0 {
                return h.read_u8(s(0x13));
            }
        }
    }

    // The physics block and what it hands the body and the out block.
    let state_at = body.wrapping_add(0x3dc);
    // A game's factor on the world's gravity for its biped (the gravity
    // seam): the character physics reads the physics constants' gravity
    // (`[[51e9c4]]`, in `1ec690` at `1ece19`), so the scaled value stands
    // in that word for this one call and the world's is put back after.
    let factor = crate::gravity::factor(h.read_u32(body));
    let gravity = (factor != 1.0).then(|| {
        let cell = h.read_u32(at::PHYSICS_CONSTANTS);
        let world = h.read_u32(cell);
        h.write_u32(cell, crate::gravity::apply(f32::from_bits(world), factor).to_bits());
        (cell, world)
    });
    call!("movement step physics 1e55d0", GuestCall::new(a::PHYSICS).eax(s(0x30)).args([state_at, out]));
    if let Some((cell, world)) = gravity {
        h.write_u32(cell, world);
    }
    let (v0, v1, v2) = (h.read_u32(s(0x48)), h.read_u32(s(0x4c)), h.read_u32(s(0x50)));
    h.write_u32(body.wrapping_add(0x70), v0);
    h.write_u32(body.wrapping_add(0x74), v1);
    h.write_u32(body.wrapping_add(0x78), v2);
    h.write_u32(out.wrapping_add(0xf4), v0);
    h.write_u32(out.wrapping_add(0xf8), v1);
    h.write_u32(out.wrapping_add(0xfc), v2);
    copy3!(s(0x54), body.wrapping_add(0x7c));
    call!(
        "movement step vectors 1e5af0",
        GuestCall::new(a::MOVE_VECTORS).eax(out).ecx(body.wrapping_add(0x7c)).edx(state_at).args([body.wrapping_add(0x70)])
    );
    let (w34, w38) = (h.read_u32(s(0x34)), h.read_u32(s(0x38)));
    call!(
        "movement step state record e2e90",
        GuestCall::new(a::STATE_RECORD).eax(object).ebx(record).edi(record.wrapping_add(4)).args([w34, w38, record.wrapping_add(8)])
    );

    // States 4 and 5 hand the block's vector to `b75a0`.
    let state = h.read_u8(state_at);
    if (state == 4 || state == 5) && h.read_u8(s(0x84)) != 0 {
        call!("movement step block vector b75a0", GuestCall::new(a::BLOCK_VECTOR).eax(s(0x88)).ecx(0).edx(0).args([object, 0, 0]));
    }

    // The step word: the `+3a8` counter against the tick.
    let word = h.read_u32(record.wrapping_add(4));
    if word == STEP_WORD && h.read_u8(body.wrapping_add(0x34a)) == 1 {
        if h.read_u8(body.wrapping_add(0x3a9)) != 0 {
            h.write_u8(body.wrapping_add(0x3a8), 0);
        } else {
            let n = h.read_u8(body.wrapping_add(0x3a8)).wrapping_add(1);
            h.write_u8(body.wrapping_add(0x3a8), n);
        }
        let count = h.read_u8(body.wrapping_add(0x3a8));
        let tick = h.read_u32(at::TICK);
        x.r[1] = h.f32_at(at::COUNT_LIMIT);
        x.r[0] = f32::from(count);
        x.mul(0, h.f32_at(tick.wrapping_add(4)));
        if x.cmp(x.r[1], x.r[0]).ja() {
            let animation = h.read_u32(part.wrapping_add(0x7c));
            h.write_u32(record.wrapping_add(4), animation);
            call!(
                "movement step animation find 1cb970",
                GuestCall::new(a::ANIMATION_FIND).eax(part).edx(STEP_WORD).esi(s(0x24)).args([ANIMATION_KEY, ANIMATION_KEY])
            );
            if h.read_u16(s(0x26)) != 0xffff {
                let found = h.read_u32(s(0x24));
                call!("movement step animation start 1ce1e0", GuestCall::new(a::ANIMATION_START).eax(part).args([found]));
            }
        }
    }
    // e26fb classifies the original word (EBX) even if the animation
    // search replaced the record word. Reuse the update's image operands.
    let kind = animation_kind(word as i32, ids);
    h.write_u8(body.wrapping_add(0x3a9), kind);

    // The part: skipped by its links and words, then by the body's byte.
    let mut skip = h.read_u32(part.wrapping_add(0x68)) == NONE
        || h.read_u32(part) == NONE
        || h.read_u16(part.wrapping_add(6)) == 0xffff
        || h.read_u32(part.wrapping_add(0x7c)) == PART_SKIP_WORD;
    if !skip && object != NONE && h.read_u8(body.wrapping_add(0xb3)) != 0 {
        skip = true;
    }
    if !skip {
        if (h.read_u32(def.wrapping_add(0x264)) >> 2) & 1 != 0 {
            copy3!(s(0x3c), s(0x18));
            if h.read_u8(state_at) == 1 {
                for i in 0..3 {
                    x.r[0] = h.f32_at(s(0x18 + i * 4));
                    x.sub(0, h.f32_at(s(0x94 + i * 4)));
                    h.put_f32(s(0x18 + i * 4), x.r[0]);
                }
            }
            call!(
                "movement step aim cross 141710",
                GuestCall::new(a::AIM_CROSS).eax(body.wrapping_add(0x7c)).ecx(s(0xac)).edx(body.wrapping_add(0x70))
            );
            call!("movement step aim basis 1427f0", GuestCall::new(a::AIM_BASIS).eax(s(0x18)).ecx(s(0xac)).edx(s(0xa0)));
            call!("movement step aim apply 1cd8a0", GuestCall::new(a::AIM_APPLY).eax(object).esi(part).args([s(0xa0)]));
        } else {
            call!("movement step part apply 1cdb00", GuestCall::new(a::PART_APPLY).eax(part).args([object, body.wrapping_add(0x1b0)]));
        }
    }

    // The block's flag bit 2: the state's finish, then the timer.
    if h.read_u8(s(0x30)) & 4 != 0 {
        let st = h.read_u8(state_at);
        let mut timer = true;
        if st == 4 {
            call!("movement step state 4 finish e6f90", GuestCall::new(a::STATE4_FINISH).eax(object));
        } else if st == 6 {
            let off = h.read_u16(body.wrapping_add(0x346)) as i16 as i32 as u32;
            let e = body.wrapping_add(off);
            let link = h.read_u32(e.wrapping_add(0x2c));
            // A linked part that is not past its count leaves the timer.
            if link != NONE && (h.read_u8(e.wrapping_add(0x32)) as i8) <= (h.read_u8(e.wrapping_add(0x33)) as i8) {
                timer = false;
            } else if let Some(bits) = crouch_at(h, h.body(Datum(object))) {
                // e285b forwards e0dc0's shifted flags and keeps EDI from e270f.
                let walk = GuestCall::new(a::CROUCH_WALK).ecx(bits).ebx(object).esi(object).edi(NONE);
                call!("movement step crouch walk e0c70", walk);
            }
        }
        if timer {
            call!("movement step state timer e5930", GuestCall::new(a::STATE_TIMER).eax(object));
        }
    }

    // The crouch counter walks to zero unless the crouch is forced.
    let count = h.read_u8(body.wrapping_add(0x3aa));
    if count != 0 && crouch_at(h, h.body(Datum(object))).is_none() {
        let step = if (count as i8) <= 0 { 1u8 } else { 0xff };
        h.write_u8(body.wrapping_add(0x3aa), step.wrapping_add(count));
    }

    // The body's `+134` bit 23 follows the block's flags and the body's.
    let bit23 = (h.read_u32(body.wrapping_add(0x134)) >> 23) & 1 != 0;
    let flag1 = (h.read_u8(s(0x30)) >> 1) & 1 != 0;
    let flag0 = h.read_u8(body.wrapping_add(0x148)) & 1 != 0;
    let forced = u8::from(crouch_at(h, body).is_some());
    h.write_u8(s(0x13), forced);
    if h.read_u8(state_at) != 4 && forced == 0 {
        let flags = h.read_u32(body.wrapping_add(0x134));
        let next = if !bit23 {
            flag0.then_some(flags | 0x0080_0000)
        } else if !flag0 && flag1 {
            Some(flags & 0xff7f_ffff)
        } else {
            None
        };
        if let Some(v) = next {
            h.write_u32(body.wrapping_add(0x134), v);
            call!("movement step request 1c3770", GuestCall::new(a::REQUEST).args([object, 0]));
        }
    }

    // The forced crouch sets the counter from the definition's `+268`/`+26c`.
    if (h.read_u16(body.wrapping_add(0x348)) >> 14) & 1 == 0
        && h.read_u8(s(0x13)) != 0
        && (h.read_u32(body.wrapping_add(0x134)) >> 23) & 1 == 0
    {
        x.r[0] = h.f32_at(def.wrapping_add(0x268));
        x.sub(0, h.f32_at(def.wrapping_add(0x26c)));
        x.r[1] = 0.0;
        let m = x.r[0];
        x.sub(1, m);
        let tick = h.read_u32(at::TICK);
        x.r[0] = h.f32_at(tick.wrapping_add(4));
        x.mul(0, h.f32_at(at::CROUCH_SCALE));
        let m = x.r[0];
        x.div(1, m);
        x.add(1, h.f32_at(at::CROUCH_BASE));
        let counter = Xmm::cvtt(x.r[1]) as u8;
        call!("movement step request 1c3770", GuestCall::new(a::REQUEST).args([object, 0]));
        let b349 = h.read_u8(body.wrapping_add(0x349));
        h.write_u8(body.wrapping_add(0x349), b349 | 0x20);
        h.write_u8(body.wrapping_add(0x3aa), counter);
        let b349 = h.read_u8(body.wrapping_add(0x349));
        h.write_u8(body.wrapping_add(0x349), b349 | 0x40);
    }

    // The crouch rate scales the third velocity word.
    let r = call!("movement step crouch rate dd7d0", GuestCall::new(a::CROUCH_RATE).eax(object));
    x.r[0] = f32::from_bits(r.xmm0 as u32);
    let bit = ((h.read_u32(body.wrapping_add(0x134)) >> 23) & 1) as u8;
    h.write_u8(record.wrapping_add(9), bit);
    x.r[1] = x.r[0];
    let mut scaled = false;
    if (h.read_u32(def.wrapping_add(0x264)) >> 1) & 1 == 0 {
        let gate = landing_at(h, h.body(Datum(object)));
        scaled = gate || h.read_u8(s(0x13)) != 0;
    }
    if scaled {
        let tick = h.read_u32(at::TICK);
        let rate = h.read_u16(tick.wrapping_add(2)) as i16 as i32;
        x.r[3] = h.f32_at(def.wrapping_add(0x268));
        x.sub(3, h.f32_at(def.wrapping_add(0x26c)));
        x.r[0] = rate as f32;
        let m = x.r[0];
        x.mul(3, m);
        let m = x.r[1];
        x.mul(3, m);
        x.add(3, h.f32_at(s(0x44)));
        h.put_f32(s(0x44), x.r[3]);
    } else {
        x.r[3] = h.f32_at(s(0x44));
    }

    // The pose flags, then by the body's `+c0` bit 6.
    let block0 = h.read_u8(s(0x30));
    let b349 = h.read_u8(body.wrapping_add(0x349));
    h.write_u8(body.wrapping_add(0x349), b349 | 8);
    let b348 = h.read_u8(body.wrapping_add(0x348));
    h.write_u8(body.wrapping_add(0x348), if block0 & 1 != 0 { b348 | 2 } else { b348 & 0xfd });

    if (h.read_u8(body.wrapping_add(0xc0)) >> 6) & 1 != 0 {
        // A unit whose flag word has bit 11 goes straight to the ramp.
        let unit = h.read_u32(body.wrapping_add(0xb4)) & 0xffff;
        let units = h.read_u32(h.read_u32(at::UNITS).wrapping_add(0x44));
        let unit_word = h.read_u32(units.wrapping_add(unit.wrapping_mul(160)).wrapping_add(4));
        if (unit_word >> 11) & 1 == 0 {
            let mut moving = false;
            if h.read_u8(body.wrapping_add(0x34b)) == 0 {
                x.r[2] = h.f32_at(out.wrapping_add(0x138));
                x.r[1] = h.f32_at(out.wrapping_add(0x13c));
                x.r[0] = h.f32_at(out.wrapping_add(0x140));
                x.r[3] = x.r[2];
                let m = x.r[2];
                x.mul(3, m);
                x.r[2] = x.r[1];
                let m = x.r[1];
                x.mul(2, m);
                x.r[1] = x.r[0];
                let m = x.r[2];
                x.add(3, m);
                let m = x.r[0];
                x.mul(1, m);
                let m = x.r[1];
                x.add(3, m);
                let zero = h.f32_at(ZERO);
                let sum = x.r[3];
                moving = x.cmp(sum, zero).ja();
            }
            let held = held_at(h, h.body(Datum(object)));
            h.write_u8(s(0x24), u8::from(held || moving));
            copy3!(s(0x3c), body.wrapping_add(0x88));
            let flag = h.read_u32(s(0x24));
            call!("movement step clamp velocity 1c4b00", GuestCall::new(a::CLAMP_VELOCITY).eax(object).ebx(s(0x3c)).args([0, flag]));
        }
    } else {
        // The position integrated from the block's velocity.
        let tick = h.read_u32(at::TICK);
        x.r[0] = h.f32_at(tick.wrapping_add(4));
        // e2b5c reloads EDI from the header. EBP still addresses the
        // original body for the integration below.
        let mut edi = h.read_u32(objects(h).wrapping_add(header_off).wrapping_add(8));
        let b4 = h.read_u32(edi.wrapping_add(4));
        let bl = (b4 >> 8) & 1 != 0;
        x.r[1] = h.f32_at(s(0x3c));
        x.r[2] = h.f32_at(s(0x40));
        let t = x.r[0];
        x.mul(1, t);
        x.add(1, h.f32_at(body.wrapping_add(0x64)));
        x.mul(2, t);
        x.add(2, h.f32_at(body.wrapping_add(0x68)));
        let m = x.r[3];
        x.mul(0, m);
        x.add(0, h.f32_at(body.wrapping_add(0x6c)));
        h.put_f32(s(0x18), x.r[1]);
        h.put_f32(s(0x1c), x.r[2]);
        h.put_f32(s(0x20), x.r[0]);
        if bl {
            call!("movement step pose check b87b0", GuestCall::new(a::POSE_CHECK).args([object]));
            x.r[0] = h.f32_at(s(0x20));
            x.r[2] = h.f32_at(s(0x1c));
            x.r[1] = h.f32_at(s(0x18));
        }
        let mut store = true;
        if h.read_u32(edi.wrapping_add(0x14)) == NONE {
            // The position inside the bounds on every axis, else nothing is stored.
            x.r[4] = h.f32_at(at::BOUND_LOW);
            x.r[3] = h.f32_at(at::BOUND_HIGH);
            let (lo, hi) = (x.r[4], x.r[3]);
            let (p0, p1, p2) = (x.r[1], x.r[2], x.r[0]);
            if x.cmp(p0, lo).jb()
                || x.cmp(hi, p0).jb()
                || x.cmp(p1, lo).jb()
                || x.cmp(hi, p1).jb()
                || x.cmp(p2, lo).jb()
                || x.cmp(hi, p2).jb()
            {
                store = false;
            }
        }
        if store {
            edi = edi.wrapping_add(0x64);
            copy3!(s(0x18), edi);
            let current = h.read_u32(objects(h).wrapping_add(header_off).wrapping_add(8));
            let entity = h.read_u32(current.wrapping_add(0xd4));
            if entity != NONE {
                call!("movement step entity event b58c0", GuestCall::new(a::ENTITY_EVENT).args([entity, 2]));
            }
        }
        let update = call!("movement step root update 1c4a80", GuestCall::new(a::ROOT_UPDATE).eax(object).args([0, 0]));
        if bl {
            call!("movement step root settle b8600", GuestCall::new(a::ROOT_SETTLE).eax(update.eax).edi(edi).args([object, 0]));
        }
        call!("movement step wake bba20", GuestCall::new(a::WAKE).eax(object));
        let zero = h.read_u32(at::ZERO_VECTOR);
        if zero != 0 {
            copy3!(zero, body.wrapping_add(0x88));
        }
        call!("movement step clamp velocity 1c4b00", GuestCall::new(a::CLAMP_VELOCITY).eax(object).ebx(zero).args([0, 0]));
    }

    // The `+3a4` ramp, by the body's `+2c4`, the game mode and the flags.
    x.r[0] = h.f32_at(body.wrapping_add(0x2c4));
    x.r[1] = 0.0;
    let (a0, a1) = (x.r[0], x.r[1]);
    let order = x.ucmp(a0, a1);
    let mode = h.read_u32(at::MODE_RECORD);
    let ramp = if order.jp() || h.read_u32(mode.wrapping_add(8)) == 2 {
        Ramp::Toward
    } else {
        let flags = h.read_u32(body.wrapping_add(0x148));
        if flags & 0x80 != 0 {
            Ramp::Down
        } else if (flags >> 8) & 1 != 0 {
            Ramp::Up
        } else {
            Ramp::Toward
        }
    };
    let tick = h.read_u32(at::TICK);
    let rate = h.f32_at(tick.wrapping_add(4));
    let current = h.f32_at(body.wrapping_add(0x3a4));
    match ramp {
        Ramp::Down => {
            x.r[1] = rate;
            let k = h.f32_at(at::RAMP_RATE);
            x.mul(1, k);
            x.r[0] = current;
            let m = x.r[1];
            x.sub(0, m);
            x.r[1] = h.f32_at(at::RAMP_FLOOR);
            let (lo, v) = (x.r[1], x.r[0]);
            let jb = x.cmp(lo, v).jb();
            ramp_store!(body, v, lo, jb);
        }
        Ramp::Up => {
            x.r[0] = rate;
            let k = h.f32_at(at::RAMP_RATE);
            x.mul(0, k);
            x.r[1] = h.f32_at(ONE);
            x.add(0, current);
            let (v, hi) = (x.r[0], x.r[1]);
            let jb = x.cmp(v, hi).jb();
            ramp_store!(body, v, hi, jb);
        }
        Ramp::Toward => {
            // `xmm1` is zero.
            x.r[0] = current;
            let zero = x.r[1];
            if x.cmp(current, zero).ja() {
                x.r[2] = rate;
                let k = h.f32_at(at::RAMP_DOWN);
                x.mul(2, k);
                let m = x.r[2];
                x.sub(0, m);
                let v = x.r[0];
                let jb = x.cmp(zero, v).jb();
                ramp_store!(body, v, zero, jb);
            } else if x.cmp(zero, current).ja() {
                x.r[0] = rate;
                let k = h.f32_at(at::RAMP_DOWN);
                x.mul(0, k);
                x.add(0, current);
                let v = x.r[0];
                let jb = x.cmp(v, zero).jb();
                ramp_store!(body, v, zero, jb);
            }
        }
    }
    1
}

/// Which way the `+3a4` ramp runs.
enum Ramp {
    /// Down by the rate to the floor.
    Down,
    /// Up by the rate to 1.
    Up,
    /// Toward zero from either side.
    Toward,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::damage::guest::fake::Mem;

    #[test]
    fn held_uses_the_unit_in_state_three_and_the_veto_in_every_state() {
        let mut h = Mem::new();
        let body = Mem::slot_body(1);
        h.write_u8(body + 0x3dc, 3);
        h.put_f32(body + 0x1b0, 1.0);
        h.write_u32(body + 0xb4, NONE);
        assert!(!held_at(&h, body));
        h.write_u32(body + 0xb4, 0xe200_0002);
        h.write_u32(at::UNITS, 0x1000);
        h.write_u32(0x1044, 0x2000);
        let row = 0x2000 + 2 * 160;
        h.write_u32(row + 0x70, 0x3000);
        h.write_u8(0x3044, 1);
        assert!(held_at(&h, body));
        h.write_u32(row + 4, 1 << 18);
        assert!(!held_at(&h, body));
        h.write_u8(body + 0x3dc, 6);
        assert!(held_at(&h, body));
        h.write_u8(body + 0x34b, 1);
        assert!(!held_at(&h, body));
    }

    #[test]
    fn throttle_compares_before_rounding_to_single_precision() {
        let mut h = Mem::new();
        let body = Mem::slot_body(1);
        h.write_u32(body + 0xb4, NONE);
        // 0.01f squared rounds to SMALL in f32 but is below it in x87.
        h.put_f32(body + 0x1b0, 0.01);
        assert!(!held_at(&h, body));
        h.put_f32(body + 0x1b4, 0.00001);
        assert!(held_at(&h, body));
        h.put_f32(body + 0x1b4, f32::NAN);
        assert!(held_at(&h, body));
    }

    #[test]
    fn crouch_walk_receives_the_whole_shifted_flag_word() {
        let mut h = Mem::new();
        let body = Mem::slot_body(1);
        h.write_u8(body + 0x3dc, 6);
        h.write_u8(body + 0x3f8, 1);
        h.write_u16(body + 0x348, 0xe000);
        assert_eq!(crouch_at(&h, body), Some(7));
        h.write_u16(body + 0x348, 0xc000);
        assert_eq!(crouch_at(&h, body), None);
    }
}
