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

use guest_layout::entry::GuestCall;

use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE, ZERO};
use crate::sse::Sse;

const NONE: u32 = u32::MAX;

/// Bytes of `f6060`'s frame below its aligned base: `0x8a4` of locals and
/// three saved registers.
pub const TYPE3_FRAME_BYTES: u32 = 0x8b0;
/// Bytes of `f62f0`'s frame below its aligned base.
pub const TYPE4_FRAME_BYTES: u32 = 0x8d8;

/// The guest functions, globals and constants.
pub mod addr {
    pub const MARKERS: u32 = 0x000b_8d30;
    pub const SWEEP: u32 = 0x0016_97c0;
    pub const CONE: u32 = 0x0014_6320;
    pub const FACE: u32 = 0x0012_01a0;
    pub const CHAIN_POINT: u32 = 0x0017_63a0;
    pub const SPAWN: u32 = 0x0017_5fa0;
    /// The random generator's pointer.
    pub const RANDOM_STATE: u32 = 0x004e_7408;
    /// The pointer `1201a0` is handed in `ecx`: the vector a too short
    /// direction becomes.
    pub const FACE_BASIS: u32 = 0x0046_87bc;
    /// `f62f0`'s switch: the debug byte.
    pub const ENABLED: u32 = 0x0051_07ee;
    /// `f6060`'s scale of `+370` and `+374`, and its offset.
    pub const K_SCALE: u32 = 0x0045_dbfc;
    pub const K_OFFSET: u32 = 0x0045_dc0c;
    /// `f62f0`'s scale of the marker and hit mean.
    pub const K_MEAN: u32 = 0x0045_dbbc;
}
use addr::*;

/// The marker name `f6060`'s first lookup and `f62f0`'s only one use, and
/// `f6060`'s second.
const MARKER_A: u32 = 0x0f00_00bb;
const MARKER_B: u32 = 0x0d00_00bc;
/// The cone bound of `f6060` (`0.2623`, its sweep length scaled later) and
/// `f62f0` (`15.0`).
const CONE_SHORT: u32 = 0x3e86_0a92;
const CONE_LONG: u32 = 0x4170_0000;
/// The sweep's flags.
const SWEEP_FLAGS: u32 = 0x0080_0007;
/// The row stride of a marker block.
const ROW: u32 = 0x70;

/// The body of the object `handle` names and its definition: the object
/// table's header `+8` and the tag `[body]`.
fn body_and_definition<H: GuestMem + ?Sized>(h: &H, object: u32) -> (u32, u32) {
    let header = h.header(guest_layout::Datum(object));
    let body = h.read_u32(header.wrapping_add(8));
    let tag = h.read_u32(body);
    (body, h.definition(tag))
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
    let l = move |o: u32| t.wrapping_add(o);

    let (body, def) = body_and_definition(h, object);
    h.write_u32(l(0x14), body);
    h.write_u32(l(0x2c), def);
    let effect = h.read_u32(def.wrapping_add(0x2a0));
    if effect == NONE {
        return;
    }

    // The two lookups: `cl` cleared in `ecx` (the object's low byte; the
    // second's `ecx` is its block capacity with the low byte cleared).
    let rows = l(0x1b0);
    let first = h
        .call(
            "vehicle effects markers b8d30",
            GuestCall::new(MARKERS).ecx(object & !0xff).ebx(rows).args([object, MARKER_A, 0x0f]),
        )
        .await
        .eax;
    let count_a = i32::from(first as u16 as i16);
    let capacity = 0x10u32.wrapping_sub(first);
    h.write_u32(l(0x28), first);
    let second = h
        .call(
            "vehicle effects markers b8d30",
            GuestCall::new(MARKERS)
                .ecx(capacity & !0xff)
                .ebx(rows.wrapping_add(count_a.wrapping_mul(ROW as i32) as u32))
                .args([object, MARKER_B, capacity]),
        )
        .await
        .eax;
    let total = count_a.wrapping_add(i32::from(second as u16 as i16));
    h.write_u32(l(0x10), 0);
    h.write_u32(l(0x24), total as u32);
    if total <= 0 {
        return;
    }

    let mut i: u32 = 0;
    loop {
        let at = (i as u16 as i16 as i32).wrapping_mul(ROW as i32) as u32;
        let row = rows.wrapping_add(at);
        // The cone direction at `l(18)`; the record's word `+24` (at
        // `l(cc)`) is set to `ffff` first.
        let seed = h.read_u32(RANDOM_STATE).wrapping_add(4);
        h.write_u16(l(0xcc), 0xffff);
        h.call(
            "vehicle effects cone 146320",
            GuestCall::new(CONE).eax(l(0x18)).ecx(row.wrapping_add(0x3c)).edi(seed).args([0, CONE_SHORT]),
        )
        .await;

        // The scale: `+370` for the first lookup's rows, else `+374`.
        let first_rows = (h.read_u16(l(0x10)) as i16) < (h.read_u16(l(0x28)) as i16);
        {
            let mut s = Sse::new();
            let rate = h.f32_at(body.wrapping_add(if first_rows { 0x370 } else { 0x374 }));
            let (k_scale, k_offset) = (h.f32_at(K_SCALE), h.f32_at(K_OFFSET));
            let scale = {
                let m = s.mul(rate, k_scale);
                s.add(m, k_offset)
            };
            // The sweep's displacement: the direction scaled, at `l(3c)`.
            for (from, to) in [(0x18, 0x3c), (0x1c, 0x40), (0x20, 0x44)] {
                let v = h.f32_at(l(from));
                let d = s.mul(v, scale);
                h.put_f32(l(to), d);
            }
        }
        let hit = h
            .call(
                "vehicle effects sweep 1697c0",
                GuestCall::new(SWEEP).args([SWEEP_FLAGS, row.wrapping_add(0x60), l(0x3c), object, NONE, l(0xa8)]),
            )
            .await
            .eax
            & 0xff
            != 0;

        if hit {
            // The direction copied to `l(30)` and made unit.
            let (x, y, z) = (h.read_u32(l(0x18)), h.read_u32(l(0x1c)), h.read_u32(l(0x20)));
            h.write_u32(l(0x34), y);
            h.write_u32(l(0x38), z);
            let basis = h.read_u32(FACE_BASIS);
            h.write_u32(l(0x30), x);
            h.call("vehicle effects face 1201a0", GuestCall::new(FACE).eax(l(0x30)).ecx(basis)).await;
            h.call(
                "vehicle effects chain point 1763a0",
                GuestCall::new(CHAIN_POINT).eax(l(0x108)).ecx(l(0xb0)).edx(l(0x30)).args([l(0xd0)]),
            )
            .await;
            // The intensity (one less the fraction) and the descriptor.
            let intensity = {
                let mut s = Sse::new();
                let (one, fraction) = (h.f32_at(ONE), h.f32_at(l(0xac)));
                s.sub(one, fraction)
            };
            clear(h, l(0x48), 0x18);
            h.write_u32(l(0x7c), 0);
            h.write_u32(l(0x80), 0);
            h.write_u16(l(0x84), 0);
            h.write_u32(l(0x78), 0);
            h.write_u32(l(0xa4), 0);
            h.write_u32(l(0x9c), 0xff80_8080);
            h.write_u32(l(0xa0), 0xff80_8080);
            let tag = h.read_u32(def.wrapping_add(0x2a0));
            h.write_u16(l(0x60), 0xffff);
            h.write_u32(l(0x50), NONE);
            h.write_u32(l(0x58), NONE);
            h.write_u32(l(0x54), NONE);
            h.write_u16(l(0x5c), 0xffff);
            h.write_u32(l(0x4c), tag);
            h.write_u32(l(0x68), 6);
            h.write_u32(l(0x64), l(0x108));
            h.write_u32(l(0x48), 4);
            h.put_f32(l(0x88), intensity);
            h.put_f32(l(0x8c), intensity);
            // f61bc advances EBX to this marker's position and retains
            // that pointer through the spawn at f62c7.
            h.call(
                "vehicle effects spawn 175fa0",
                GuestCall::new(SPAWN).ebx(row.wrapping_add(0x60)).args([l(0x48)]),
            )
            .await;
        }

        // `inc eax; movsx eax, ax; cmp eax, total; jl`.
        i = i.wrapping_add(1);
        h.write_u32(l(0x10), i);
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
    let l = move |o: u32| t.wrapping_add(o);

    if h.read_u8(ENABLED) == 0 {
        return;
    }
    let (body, def) = body_and_definition(h, object);
    h.write_u32(l(0x34), body);
    h.write_u32(l(0x30), def);
    let effect = h.read_u32(def.wrapping_add(0x2a0));
    if effect == NONE {
        return;
    }
    let (speed, zero) = (h.f32_at(body.wrapping_add(0x25c)), h.f32_at(ZERO));
    if Sse::new().at_most(speed, zero) {
        return;
    }

    // The lookup: `ecx` is the definition with its low byte cleared.
    let found = h
        .call(
            "vehicle effects markers b8d30",
            GuestCall::new(MARKERS).ecx(def & !0xff).ebx(l(0x1d8)).args([object, MARKER_A, 0x0f]),
        )
        .await
        .eax;
    if (found as u16 as i16) <= 0 {
        return;
    }
    let mut left = u32::from(found as u16);
    h.write_u32(l(0x10), left);
    // `ebx` is the row's `+44`, the end of its direction.
    let mut ebx = l(0x21c);
    loop {
        let seed = h.read_u32(RANDOM_STATE).wrapping_add(4);
        h.write_u16(l(0xd4), 0xffff);
        h.call(
            "vehicle effects cone 146320",
            GuestCall::new(CONE).eax(l(0x24)).ecx(ebx.wrapping_sub(8)).edi(seed).args([0, CONE_LONG]),
        )
        .await;

        // The sweep's displacement is the cone direction, at `l(44)`.
        for (from, to) in [(0x24, 0x44), (0x28, 0x48), (0x2c, 0x4c)] {
            let v = h.read_u32(l(from));
            h.write_u32(l(to), v);
        }
        let position = ebx.wrapping_add(0x1c);
        let hit = h
            .call(
                "vehicle effects sweep 1697c0",
                GuestCall::new(SWEEP).args([SWEEP_FLAGS, position, l(0x44), object, NONE, l(0xb0)]),
            )
            .await
            .eax
            & 0xff
            != 0;

        if hit {
            spawn_row(h, t, ebx, body, def).await;
        }

        // `dec eax; jne`.
        left = left.wrapping_sub(1);
        ebx = ebx.wrapping_add(ROW);
        h.write_u32(l(0x10), left);
        if left == 0 {
            break;
        }
    }
}

/// The hit of one row of `f62f0`: the intensity from the fraction, the axis
/// and the body's `+25c` (a value outside `(0, 1]` skips the row), then the
/// direction made unit, the chain point and the spawn. False when the row
/// was skipped.
async fn spawn_row<H: Callout>(h: &mut H, t: u32, ebx: u32, body: u32, def: u32) -> bool {
    let l = move |o: u32| t.wrapping_add(o);
    let mut s = Sse::new();
    let (one, zero) = (h.f32_at(ONE), 0.0f32);
    let fraction = h.f32_at(l(0xb4));
    let axis = h.f32_at(ebx);
    let speed = h.f32_at(body.wrapping_add(0x25c));
    let x0 = {
        let a = s.sub(one, fraction);
        let b = s.sub(zero, axis);
        let m = s.mul(a, b);
        s.mul(m, speed)
    };
    if s.above(zero, x0) {
        return false;
    }
    if s.at_most(x0, one) {
        h.put_f32(l(0x14), x0);
        if s.at_most(x0, zero) {
            return false;
        }
    } else {
        h.put_f32(l(0x14), one);
    }

    // The mean of the row's position and the hit, scaled, at `l(38)`.
    let k = h.f32_at(K_MEAN);
    let position = ebx.wrapping_add(0x1c);
    for (i, to) in [(0u32, 0x38u32), (4, 0x3c), (8, 0x40)] {
        let (m, p) = (h.f32_at(position.wrapping_add(i)), h.f32_at(l(0xb8 + i)));
        let sum = s.add(m, p);
        let v = s.mul(sum, k);
        h.put_f32(l(to), v);
    }
    // The direction `l(18)`: the cone's, made unit.
    let (x, y, z) = (h.read_u32(l(0x24)), h.read_u32(l(0x28)), h.read_u32(l(0x2c)));
    h.write_u32(l(0x18), x);
    let basis = h.read_u32(FACE_BASIS);
    h.write_u32(l(0x20), z);
    h.write_u32(l(0x1c), y);
    h.call("vehicle effects face 1201a0", GuestCall::new(FACE).eax(l(0x18)).ecx(basis)).await;
    h.call(
        "vehicle effects chain point 1763a0",
        GuestCall::new(CHAIN_POINT).eax(l(0x110)).ecx(l(0xb8)).edx(l(0x18)).args([l(0xd8)]),
    )
    .await;

    // The chain point's normal `(n0, n1, n2)` at `l(d8)`, the direction
    // `d` at `l(18)`: `m = (n2 * d2 + n1 * d1 + d0 * n0) * [45dc0c]`, and
    // the pulled-back point `p - n * m` at `l(1c4)`.
    let (n2, n1) = (h.f32_at(l(0xe0)), h.f32_at(l(0xdc)));
    let (d2, d1) = (h.f32_at(l(0x20)), h.f32_at(l(0x1c)));
    let (e, c, b) = (h.read_u32(l(0x3c)), h.read_u32(l(0x40)), h.read_u32(l(0x38)));
    let n0 = h.f32_at(l(0xd8));
    let t0 = s.mul(n2, d2);
    let t1 = s.mul(n1, d1);
    let sum = s.add(t0, t1);
    let d0 = h.f32_at(l(0x18));
    h.write_u32(l(0x1c0), c);
    h.write_u32(l(0x1bc), e);
    let t2 = s.mul(d0, n0);
    h.write_u32(l(0x1b8), b);
    let sum = s.add(sum, t2);
    let k_offset = h.f32_at(K_OFFSET);
    let m = s.mul(sum, k_offset);
    h.write_u32(l(0xac), 0);
    clear(h, l(0x50), 0x18);
    h.write_u32(l(0x84), 0);
    h.write_u32(l(0x88), 0);
    h.write_u16(l(0x8c), 0);
    h.write_u32(l(0x80), 0);
    h.write_u32(l(0xac), 0);
    let tag = h.read_u32(def.wrapping_add(0x2a0));
    let (pn0, pn1, pn2) = (s.mul(n0, m), s.mul(n1, m), s.mul(n2, m));
    let (r0, r1, r2) = (s.sub(d0, pn0), s.sub(d1, pn1), s.sub(d2, pn2));
    h.write_u32(l(0xa4), 0xff80_8080);
    h.write_u32(l(0xa8), 0xff80_8080);
    h.write_u32(l(0x1d0), 0x0800_00ba);
    h.put_f32(l(0x1c4), r0);
    h.put_f32(l(0x1c8), r1);
    h.put_f32(l(0x1cc), r2);
    h.write_u16(l(0x68), 0xffff);
    h.write_u32(l(0x58), NONE);
    h.write_u32(l(0x60), NONE);
    h.write_u32(l(0x5c), NONE);
    h.write_u16(l(0x64), 0xffff);
    h.write_u32(l(0x54), tag);
    h.write_u32(l(0x70), 7);
    let intensity = h.read_u32(l(0x14));
    h.write_u32(l(0x6c), l(0x110));
    h.write_u32(l(0x50), 4);
    h.write_u32(l(0x90), intensity);
    h.write_u32(l(0x94), intensity);
    // At f6649 EBX still points at the current row's direction end.
    h.call("vehicle effects spawn 175fa0", GuestCall::new(SPAWN).ebx(ebx).args([l(0x50)])).await;
    true
}
