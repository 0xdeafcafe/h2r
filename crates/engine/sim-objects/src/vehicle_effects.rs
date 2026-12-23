//! The vehicle's contact effect updates `f6060` (definition type 3) and
//! `f62f0` (type 4), the two callees of the host's dispatch `f6010`, as
//! typed kernels (docs/engine/sim-objects/object-update-bodies-units.md, "Vehicle
//! contact effects"), transcribed from `h2 disasm`. Every guest callee
//! stays one [`Callout`] with the registers and stack arguments retail
//! sets; the frames are retail's, so a callee that is handed a pointer into
//! one reads what retail wrote there. The callees are Rust ports behind the
//! hook: the marker lookup `b8d30`, the collision sweep `1697c0`, the
//! cone `146320`, the projection `1201a0`, the chain point `1763a0` and the
//! effect spawn `175fa0`.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | [`type3`] (`f6060`) | stack: object; `ret 4` | none |
//! | [`type4`] (`f62f0`) | stack: object; `ret 4` | none |
//!
//! Both look up the markers `0f0000bb` (and, for `f6060`, `0d0000bc`) of
//! the object into a block of `0x70`-byte rows (`+3c` a direction, `+60` a
//! position); for each row they draw a cone direction (`146320`), sweep
//! from the row's position along it (`1697c0`) and, on a hit, spawn the
//! definition's effect (`+2a0`) at the hit with an intensity from the
//! sweep's fraction.
//!
//! | Region | `f6060` | `f62f0` |
//! |---|---|---|
//! | gate | the effect (`+2a0`) is not none | the debug byte `[5107ee]` is set, the effect is not none and the body's `+25c` is above zero |
//! | rows | two lookups into one block, the second after the first's rows; each sweep is the cone direction scaled by `+370` (rows of the first lookup) or `+374` times `[45dbfc] + [45dc0c]` | one lookup; each sweep is the cone direction itself (cone bound `15.0`) |
//! | spawn | the effect with the hit's `1 - fraction` as the intensity and the lift | the effect with an intensity from the fraction, the axis and `+25c`; the chain point's normal, and the point `(marker + hit) * [45dbbc]` pulled back along it |
//!
//! The frame of `f6060` is `0x8a4` bytes of locals and three saved
//! registers; `f62f0`'s is `0x8cc`. `t` below is the base of each (retail's
//! `ESP` after the saved registers), and a retail `[esp + x]` there is
//! `t + x`. Each pushed argument moves a later `[esp + x]` by four bytes;
//! the notes say where.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::Vehi;

use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE, ZERO};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::projectile_detonate::{ChainPoint, EffectSpawn};
use crate::sse::Sse;
use crate::vehicle::VehiclePart;

const NONE: u32 = u32::MAX;

/// Bytes of `f6060`'s frame below its aligned base: `0x8a4` of locals and
/// three saved registers.
pub const TYPE3_FRAME_BYTES: u32 = 0x8b0;
/// Bytes of `f62f0`'s frame below its aligned base.
pub const TYPE4_FRAME_BYTES: u32 = 0x8d8;

/// The guest functions the updates call.
pub mod callee {
    /// `b8d30 (ecx, ebx: &rows; stack: object, marker name, capacity) ->
    /// eax`: fills marker rows for the object's markers of that name and
    /// answers how many it found.
    pub const FIND_MARKERS: u32 = 0x000b_8d30;
    /// `1697c0 (stack: flags, &start, &displacement, object, none,
    /// &result) -> al`: the collision sweep.
    pub const SWEEP: u32 = 0x0016_97c0;
    /// `146320 (eax: &out, ecx: &direction, edi: seed; stack: 0, bound)`:
    /// draws a direction in a cone about the marker's.
    pub const CONE: u32 = 0x0014_6320;
    /// `1201a0 (eax: &vector, ecx: &fallback)`: makes the vector a unit.
    pub const NORMALISE: u32 = 0x0012_01a0;
    /// `1763a0 (eax: &points, ecx: &position, edx: &direction; stack:
    /// &normal)`: fills the chain points at a hit.
    pub const CHAIN_POINT: u32 = 0x0017_63a0;
    /// `175fa0 (stack: &spawn)`: spawns an effect.
    pub const SPAWN: u32 = 0x0017_5fa0;
}

/// The guest globals the updates read.
pub mod global {
    /// The random generator's pointer.
    pub const RANDOM_STATE: u32 = 0x004e_7408;
    /// The pointer `1201a0` is handed in `ecx`: the vector a too short
    /// direction becomes.
    pub const FALLBACK_DIRECTION: u32 = 0x0046_87bc;
    /// `f62f0`'s switch: the debug byte.
    pub const ENABLED: u32 = 0x0051_07ee;
    /// `f6060` multiplies the row's rate (`+370` or `+374`) by it.
    pub const RATE_SCALE: u32 = 0x0045_dbfc;
    /// `f6060` adds it to the scaled rate; `f62f0` multiplies the
    /// direction's dot with the chain point's normal by it.
    pub const RATE_OFFSET: u32 = 0x0045_dc0c;
    /// `f62f0` multiplies the sum of the marker's and the hit's positions
    /// by it.
    pub const MEAN_SCALE: u32 = 0x0045_dbbc;
}
use callee::*;
use global::*;

/// The marker names `f6060`'s first lookup and `f62f0`'s only one use, and
/// `f6060`'s second.
const MARKER_NAME_A: u32 = 0x0f00_00bb;
const MARKER_NAME_B: u32 = 0x0d00_00bc;
/// The first lookup of `f6060` and the lookup of `f62f0` take at most this
/// many rows; the block holds [`ROW_CAPACITY`].
const FIRST_LOOKUP_LIMIT: u32 = 0x0f;
const ROW_CAPACITY: u32 = 0x10;
/// The cone bound of `f6060` (`0.2623`, its sweep length scaled later) and
/// `f62f0` (`15.0`).
const CONE_SHORT: u32 = 0x3e86_0a92;
const CONE_LONG: u32 = 0x4170_0000;
/// The sweep's flags.
const SWEEP_FLAGS: u32 = 0x0080_0007;
/// [`EffectSpawn::FLAGS`] bit 2: the effect is the surface's.
const SPAWN_SURFACE_EFFECT: u32 = 4;
/// Both of the spawn's colours.
const GREY: u32 = 0xff80_8080;
/// The name of the last chain point of `f62f0`.
const LAST_POINT_NAME: u32 = 0x0800_00ba;
/// How many chain points `f6060` and `f62f0` hand the spawn.
const TYPE3_POINTS: u32 = 6;
const TYPE4_POINTS: u32 = 7;
/// Retail's `EBX` in `f62f0` walks the rows at this offset, past the end of
/// the direction, and the spawn is handed it.
const ROW_CURSOR: u32 = 0x44;

guest_layout::layout! {
    /// A row of the block `b8d30` fills.
    pub struct MarkerRow: 0x70 {
        /// The marker's direction.
        DIRECTION direction @ 0x3c: [f32; 3],
        /// The marker's position.
        POSITION position @ 0x60: [f32; 3],
    }
}

guest_layout::layout! {
    /// The result of the collision sweep `1697c0` and the normal the chain
    /// point `1763a0` writes after it.
    pub struct SweepResult: 0x40 {
        /// How far along the displacement it hit.
        FRACTION fraction @ 0x04: f32,
        /// Where it hit.
        POSITION position @ 0x08: [f32; 3],
        /// A word the sweep leaves, set to `ffff` before it.
        LINK link @ 0x24: u16,
        /// The surface's normal, written by the chain point.
        NORMAL normal @ 0x28: [f32; 3],
    }
}

guest_layout::layout! {
    /// `f6060`'s frame; `t` is retail's `ESP` after the saved registers.
    pub struct Type3Frame: 0x8b0 {
        /// The marker the loop is at.
        INDEX index @ 0x10: u32,
        /// The vehicle's body.
        BODY body @ 0x14: u32,
        /// The cone direction drawn for the marker.
        DIRECTION direction @ 0x18: [f32; 3],
        /// How many rows both lookups found.
        TOTAL total @ 0x24: u32,
        /// What the first lookup answered (its low word is its row count).
        FIRST first @ 0x28: u32,
        /// The vehicle's definition.
        DEFINITION definition @ 0x2c: u32,
        /// The direction, made unit.
        FACING facing @ 0x30: [f32; 3],
        /// The sweep's displacement: the direction scaled.
        DISPLACEMENT displacement @ 0x3c: [f32; 3],
        /// The effect spawn ([`EffectSpawn`]).
        SPAWN spawn @ 0x48: [u32; 0x18],
        /// The sweep's result ([`SweepResult`]).
        RESULT result @ 0xa8: [u32; 0x10],
        /// The chain points ([`ChainPoint`]), six.
        POINTS points @ 0x108: [u32; 0x2a],
        /// The marker rows ([`MarkerRow`]), room for sixteen.
        ROWS rows @ 0x1b0: [u32; 0x1c0],
    }
}

guest_layout::layout! {
    /// `f62f0`'s frame; `t` is retail's `ESP` after the saved registers.
    pub struct Type4Frame: 0x8d8 {
        /// How many rows are left.
        LEFT left @ 0x10: u32,
        /// The intensity the spawn takes.
        INTENSITY intensity @ 0x14: f32,
        /// The cone direction, made unit.
        FACING facing @ 0x18: [f32; 3],
        /// The cone direction drawn for the marker.
        CONE cone @ 0x24: [f32; 3],
        /// The vehicle's definition.
        DEFINITION definition @ 0x30: u32,
        /// The vehicle's body.
        BODY body @ 0x34: u32,
        /// The marker's and the hit's positions added and scaled.
        MEAN mean @ 0x38: [f32; 3],
        /// The sweep's displacement: the cone direction.
        DISPLACEMENT displacement @ 0x44: [f32; 3],
        /// The effect spawn ([`EffectSpawn`]).
        SPAWN spawn @ 0x50: [u32; 0x18],
        /// The sweep's result ([`SweepResult`]).
        RESULT result @ 0xb0: [u32; 0x10],
        /// The chain points ([`ChainPoint`]), seven.
        POINTS points @ 0x110: [u32; 0x31],
        /// The marker rows ([`MarkerRow`]), room for sixteen.
        ROWS rows @ 0x1d8: [u32; 0x1c0],
    }
}

/// The body of the object `object` names and its definition.
fn body_and_definition<H: GuestMem + ?Sized>(h: &H, object: u32) -> (u32, u32) {
    let body = h.body(Datum(object));
    (body, h.definition(h.field(body, ObjectCore::DEFINITION).raw()))
}

/// Zeroes `words` words from `at` (`rep stosd`).
fn clear<H: GuestMem + ?Sized>(h: &mut H, at: u32, words: u32) {
    for i in 0..words {
        h.write_u32(at.wrapping_add(4 * i), 0);
    }
}

/// `f6060 (stack: object)`; `ret 4`. `entry` is the callee's `ESP` at its
/// first instruction.
pub async fn type3<H: Callout>(h: &mut H, entry: u32, object: u32) {
    // `push ebp; mov ebp, esp; and esp, -8; sub esp, 8a4h`, then three
    // saved registers.
    let base = entry.wrapping_sub(4) & !7;
    let t = base.wrapping_sub(TYPE3_FRAME_BYTES);
    h.enter(t);

    let (body, def) = body_and_definition(h, object);
    h.set_field(t, Type3Frame::BODY, body);
    h.set_field(t, Type3Frame::DEFINITION, def);
    if h.field(def, Vehi::SPECIAL_EFFECT).is_none() {
        return;
    }

    // The two lookups: `cl` cleared in `ecx` (the object's low byte; the
    // second's `ecx` is its block capacity with the low byte cleared).
    let rows = Type3Frame::ROWS.at(t);
    let first = h
        .call(
            "vehicle effects markers b8d30",
            GuestCall::new(FIND_MARKERS).ecx(object & !0xff).ebx(rows).args([object, MARKER_NAME_A, FIRST_LOOKUP_LIMIT]),
        )
        .await
        .eax;
    let count_a = i32::from(first as u16 as i16);
    let capacity = ROW_CAPACITY.wrapping_sub(first);
    h.set_field(t, Type3Frame::FIRST, first);
    let second = h
        .call(
            "vehicle effects markers b8d30",
            GuestCall::new(FIND_MARKERS)
                .ecx(capacity & !0xff)
                .ebx(rows.wrapping_add(count_a.wrapping_mul(MarkerRow::SIZE as i32) as u32))
                .args([object, MARKER_NAME_B, capacity]),
        )
        .await
        .eax;
    let total = count_a.wrapping_add(i32::from(second as u16 as i16));
    h.set_field(t, Type3Frame::INDEX, 0);
    h.set_field(t, Type3Frame::TOTAL, total as u32);
    if total <= 0 {
        return;
    }

    let part = kind_part(body);
    let result = Type3Frame::RESULT.at(t);
    let spawn = Type3Frame::SPAWN.at(t);
    let points = Type3Frame::POINTS.at(t);
    let mut i: u32 = 0;
    loop {
        let row = rows.wrapping_add((i as u16 as i16 as i32).wrapping_mul(MarkerRow::SIZE as i32) as u32);
        // The cone direction; the result's link word is set to `ffff`
        // first.
        let seed = h.read_u32(RANDOM_STATE).wrapping_add(4);
        h.set_field(result, SweepResult::LINK, 0xffff);
        h.call(
            "vehicle effects cone 146320",
            GuestCall::new(CONE)
                .eax(Type3Frame::DIRECTION.at(t))
                .ecx(MarkerRow::DIRECTION.at(row))
                .edi(seed)
                .args([0, CONE_SHORT]),
        )
        .await;

        // The scale: `+370` for the first lookup's rows, else `+374`.
        let first_rows = (h.field(t, Type3Frame::INDEX) as u16 as i16) < (h.field(t, Type3Frame::FIRST) as u16 as i16);
        {
            let mut s = Sse::new();
            let rate = h.field(part, if first_rows { VehiclePart::INPUT_370 } else { VehiclePart::INPUT_374 });
            let (scale_by, offset) = (h.f32_at(RATE_SCALE), h.f32_at(RATE_OFFSET));
            let scale = {
                let m = s.mul(rate, scale_by);
                s.add(m, offset)
            };
            // The sweep's displacement: the direction scaled.
            for k in 0..3 {
                let v = h.element(t, Type3Frame::DIRECTION, k);
                let d = s.mul(v, scale);
                h.set_element(t, Type3Frame::DISPLACEMENT, k, d);
            }
        }
        let hit = h
            .call(
                "vehicle effects sweep 1697c0",
                GuestCall::new(SWEEP).args([
                    SWEEP_FLAGS,
                    MarkerRow::POSITION.at(row),
                    Type3Frame::DISPLACEMENT.at(t),
                    object,
                    NONE,
                    result,
                ]),
            )
            .await
            .eax
            & 0xff
            != 0;

        if hit {
            // The direction copied and made unit.
            let [x, y, z] = [0, 1, 2].map(|k| h.element(t, Type3Frame::DIRECTION, k));
            h.set_element(t, Type3Frame::FACING, 1, y);
            h.set_element(t, Type3Frame::FACING, 2, z);
            let basis = h.read_u32(FALLBACK_DIRECTION);
            h.set_element(t, Type3Frame::FACING, 0, x);
            h.call("vehicle effects face 1201a0", GuestCall::new(NORMALISE).eax(Type3Frame::FACING.at(t)).ecx(basis))
                .await;
            h.call(
                "vehicle effects chain point 1763a0",
                GuestCall::new(CHAIN_POINT)
                    .eax(points)
                    .ecx(SweepResult::POSITION.at(result))
                    .edx(Type3Frame::FACING.at(t))
                    .args([SweepResult::NORMAL.at(result)]),
            )
            .await;
            // The intensity (one less the fraction) and the descriptor.
            let intensity = {
                let mut s = Sse::new();
                let (one, fraction) = (h.f32_at(ONE), h.field(result, SweepResult::FRACTION));
                s.sub(one, fraction)
            };
            clear(h, spawn, 0x18);
            h.set_field(spawn, EffectSpawn::CLEARED_34, 0);
            h.set_field(spawn, EffectSpawn::CLEARED_38, 0);
            h.set_field(spawn, EffectSpawn::CLEARED_3C, 0);
            h.set_field(spawn, EffectSpawn::CLEARED_30, 0);
            h.set_field(spawn, EffectSpawn::RECORD, 0);
            h.set_field(spawn, EffectSpawn::COLOUR_A, GREY);
            h.set_field(spawn, EffectSpawn::COLOUR_B, GREY);
            let effect = h.field(def, Vehi::SPECIAL_EFFECT).raw();
            h.set_field(spawn, EffectSpawn::NODE, 0xffff);
            h.set_field(spawn, EffectSpawn::OBJECT, NONE);
            h.set_field(spawn, EffectSpawn::OWNER_OBJECT, NONE);
            h.set_field(spawn, EffectSpawn::OWNER_PLAYER, NONE);
            h.set_field(spawn, EffectSpawn::OWNER_TEAM, 0xffff);
            h.set_field(spawn, EffectSpawn::EFFECT, effect);
            h.set_field(spawn, EffectSpawn::POINT_COUNT, TYPE3_POINTS);
            h.set_field(spawn, EffectSpawn::POINTS, points);
            h.set_field(spawn, EffectSpawn::FLAGS, SPAWN_SURFACE_EFFECT);
            h.set_field(spawn, EffectSpawn::INTENSITY, intensity.to_bits());
            h.set_field(spawn, EffectSpawn::LIFT, intensity.to_bits());
            // f61bc advances EBX to this marker's position and retains
            // that pointer through the spawn at f62c7.
            h.call("vehicle effects spawn 175fa0", GuestCall::new(SPAWN).ebx(MarkerRow::POSITION.at(row)).args([spawn]))
                .await;
        }

        // `inc eax; movsx eax, ax; cmp eax, total; jl`.
        i = i.wrapping_add(1);
        h.set_field(t, Type3Frame::INDEX, i);
        if i as u16 as i16 as i32 >= total {
            break;
        }
    }
}

/// `f62f0 (stack: object)`; `ret 4`. `entry` is the callee's `ESP` at its
/// first instruction.
pub async fn type4<H: Callout>(h: &mut H, entry: u32, object: u32) {
    // `push ebp; mov ebp, esp; and esp, -8; sub esp, 8cch`, then three
    // saved registers.
    let base = entry.wrapping_sub(4) & !7;
    let t = base.wrapping_sub(TYPE4_FRAME_BYTES);
    h.enter(t);

    if h.read_u8(ENABLED) == 0 {
        return;
    }
    let (body, def) = body_and_definition(h, object);
    h.set_field(t, Type4Frame::BODY, body);
    h.set_field(t, Type4Frame::DEFINITION, def);
    if h.field(def, Vehi::SPECIAL_EFFECT).is_none() {
        return;
    }
    let part = kind_part(body);
    let (speed, zero) = (h.field(part, VehiclePart::PULL), h.f32_at(ZERO));
    if Sse::new().at_most(speed, zero) {
        return;
    }

    // The lookup: `ecx` is the definition with its low byte cleared.
    let rows = Type4Frame::ROWS.at(t);
    let found = h
        .call(
            "vehicle effects markers b8d30",
            GuestCall::new(FIND_MARKERS).ecx(def & !0xff).ebx(rows).args([object, MARKER_NAME_A, FIRST_LOOKUP_LIMIT]),
        )
        .await
        .eax;
    if (found as u16 as i16) <= 0 {
        return;
    }
    let mut left = u32::from(found as u16);
    h.set_field(t, Type4Frame::LEFT, left);
    let result = Type4Frame::RESULT.at(t);
    let mut row = rows;
    loop {
        let seed = h.read_u32(RANDOM_STATE).wrapping_add(4);
        h.set_field(result, SweepResult::LINK, 0xffff);
        h.call(
            "vehicle effects cone 146320",
            GuestCall::new(CONE)
                .eax(Type4Frame::CONE.at(t))
                .ecx(MarkerRow::DIRECTION.at(row))
                .edi(seed)
                .args([0, CONE_LONG]),
        )
        .await;

        // The sweep's displacement is the cone direction.
        for k in 0..3 {
            let v = h.element(t, Type4Frame::CONE, k);
            h.set_element(t, Type4Frame::DISPLACEMENT, k, v);
        }
        let hit = h
            .call(
                "vehicle effects sweep 1697c0",
                GuestCall::new(SWEEP).args([
                    SWEEP_FLAGS,
                    MarkerRow::POSITION.at(row),
                    Type4Frame::DISPLACEMENT.at(t),
                    object,
                    NONE,
                    result,
                ]),
            )
            .await
            .eax
            & 0xff
            != 0;

        if hit {
            spawn_row(h, t, row, part, def).await;
        }

        // `dec eax; jne`.
        left = left.wrapping_sub(1);
        row = row.wrapping_add(MarkerRow::SIZE);
        h.set_field(t, Type4Frame::LEFT, left);
        if left == 0 {
            break;
        }
    }
}

/// The hit of one row of `f62f0`: the intensity from the fraction, the
/// direction's last component and the body's `+25c` (a value outside
/// `(0, 1]` skips the row), then the direction made unit, the chain point
/// and the spawn. False when the row was skipped.
async fn spawn_row<H: Callout>(h: &mut H, t: u32, row: u32, part: u32, def: u32) -> bool {
    let result = Type4Frame::RESULT.at(t);
    let spawn = Type4Frame::SPAWN.at(t);
    let points = Type4Frame::POINTS.at(t);
    let last = points.wrapping_add((TYPE4_POINTS - 1) * ChainPoint::SIZE);
    let mut s = Sse::new();
    let (one, zero) = (h.f32_at(ONE), 0.0f32);
    let fraction = h.field(result, SweepResult::FRACTION);
    let axis = h.element(row, MarkerRow::DIRECTION, 2);
    let speed = h.field(part, VehiclePart::PULL);
    let intensity = {
        let a = s.sub(one, fraction);
        let b = s.sub(zero, axis);
        let m = s.mul(a, b);
        s.mul(m, speed)
    };
    if s.above(zero, intensity) {
        return false;
    }
    if s.at_most(intensity, one) {
        h.set_field(t, Type4Frame::INTENSITY, intensity);
        if s.at_most(intensity, zero) {
            return false;
        }
    } else {
        h.set_field(t, Type4Frame::INTENSITY, one);
    }

    // The mean of the row's position and the hit, scaled.
    let k = h.f32_at(MEAN_SCALE);
    for i in 0..3 {
        let (m, p) = (h.element(row, MarkerRow::POSITION, i), h.element(result, SweepResult::POSITION, i));
        let sum = s.add(m, p);
        let v = s.mul(sum, k);
        h.set_element(t, Type4Frame::MEAN, i, v);
    }
    // The direction: the cone's, made unit.
    let [x, y, z] = [0, 1, 2].map(|k| h.element(t, Type4Frame::CONE, k).to_bits());
    h.set_element(t, Type4Frame::FACING, 0, f32::from_bits(x));
    let basis = h.read_u32(FALLBACK_DIRECTION);
    h.set_element(t, Type4Frame::FACING, 2, f32::from_bits(z));
    h.set_element(t, Type4Frame::FACING, 1, f32::from_bits(y));
    h.call("vehicle effects face 1201a0", GuestCall::new(NORMALISE).eax(Type4Frame::FACING.at(t)).ecx(basis))
        .await;
    h.call(
        "vehicle effects chain point 1763a0",
        GuestCall::new(CHAIN_POINT)
            .eax(points)
            .ecx(SweepResult::POSITION.at(result))
            .edx(Type4Frame::FACING.at(t))
            .args([SweepResult::NORMAL.at(result)]),
    )
    .await;

    // The chain point's normal `n` and the direction `d`: `m = (n2 * d2 +
    // n1 * d1 + d0 * n0) * RATE_OFFSET`, and the last point is the mean
    // pulled back, `d - n * m`, named `LAST_POINT_NAME`.
    let normal = |h: &H, k| h.element(result, SweepResult::NORMAL, k);
    let (n2, n1) = (normal(h, 2), normal(h, 1));
    let (d2, d1) = (h.element(t, Type4Frame::FACING, 2), h.element(t, Type4Frame::FACING, 1));
    let [e, c, b] = [1, 2, 0].map(|k| h.element(t, Type4Frame::MEAN, k).to_bits());
    let n0 = normal(h, 0);
    let t0 = s.mul(n2, d2);
    let t1 = s.mul(n1, d1);
    let sum = s.add(t0, t1);
    let d0 = h.element(t, Type4Frame::FACING, 0);
    h.set_element(last, ChainPoint::POSITION, 2, f32::from_bits(c));
    h.set_element(last, ChainPoint::POSITION, 1, f32::from_bits(e));
    let t2 = s.mul(d0, n0);
    h.set_element(last, ChainPoint::POSITION, 0, f32::from_bits(b));
    let sum = s.add(sum, t2);
    let scale = h.f32_at(RATE_OFFSET);
    let m = s.mul(sum, scale);
    h.set_field(spawn, EffectSpawn::RECORD, 0);
    clear(h, spawn, 0x18);
    h.set_field(spawn, EffectSpawn::CLEARED_34, 0);
    h.set_field(spawn, EffectSpawn::CLEARED_38, 0);
    h.set_field(spawn, EffectSpawn::CLEARED_3C, 0);
    h.set_field(spawn, EffectSpawn::CLEARED_30, 0);
    h.set_field(spawn, EffectSpawn::RECORD, 0);
    let effect = h.field(def, Vehi::SPECIAL_EFFECT).raw();
    let (pn0, pn1, pn2) = (s.mul(n0, m), s.mul(n1, m), s.mul(n2, m));
    let (r0, r1, r2) = (s.sub(d0, pn0), s.sub(d1, pn1), s.sub(d2, pn2));
    h.set_field(spawn, EffectSpawn::COLOUR_A, GREY);
    h.set_field(spawn, EffectSpawn::COLOUR_B, GREY);
    h.set_field(last, ChainPoint::NAME, LAST_POINT_NAME);
    h.set_element(last, ChainPoint::DIRECTION, 0, r0);
    h.set_element(last, ChainPoint::DIRECTION, 1, r1);
    h.set_element(last, ChainPoint::DIRECTION, 2, r2);
    h.set_field(spawn, EffectSpawn::NODE, 0xffff);
    h.set_field(spawn, EffectSpawn::OBJECT, NONE);
    h.set_field(spawn, EffectSpawn::OWNER_OBJECT, NONE);
    h.set_field(spawn, EffectSpawn::OWNER_PLAYER, NONE);
    h.set_field(spawn, EffectSpawn::OWNER_TEAM, 0xffff);
    h.set_field(spawn, EffectSpawn::EFFECT, effect);
    h.set_field(spawn, EffectSpawn::POINT_COUNT, TYPE4_POINTS);
    let intensity = h.field(t, Type4Frame::INTENSITY).to_bits();
    h.set_field(spawn, EffectSpawn::POINTS, points);
    h.set_field(spawn, EffectSpawn::FLAGS, SPAWN_SURFACE_EFFECT);
    h.set_field(spawn, EffectSpawn::INTENSITY, intensity);
    h.set_field(spawn, EffectSpawn::LIFT, intensity);
    // At f6649 EBX still points at the current row's direction end.
    h.call("vehicle effects spawn 175fa0", GuestCall::new(SPAWN).ebx(row.wrapping_add(ROW_CURSOR)).args([spawn]))
        .await;
    true
}
