//! The area object's three tests as typed kernels
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Area object tests"),
//! transcribed from `h2 disasm`: whether the object is hit (`d72e0`),
//! whether a hit is marked by the difficulty draw (`d73c0`), and whether
//! the hit is blocked by the world (`d6f90`). `d74e0` runs them as Rust,
//! each at the entry `ESP` its call would have given it.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `d72e0` | `eax` object; stack: record; `ret 4` | `al` |
//! | `d73c0` | `esi` the slot byte; stack: object, record; `ret 8` | `al` |
//! | `d6f90` | `ebx` object, `esi` the nearest point; stack: record; `ret 4` | `al` |
//!
//! `d6f90`'s frame is `0xa8` bytes below the entry `ESP` (`e`); the
//! collision casts are handed pointers into it:
//!
//! | `e-a8+` | Holds |
//! |---|---|
//! | `08` | the vector from the record's point `+30` to the nearest, then each cast's offset |
//! | `1c`, `28` | the perpendicular (`11d000`, the Rust leaf, normalised) and the cross product (normalised) |
//! | `34` | the second cast's delta: the nearest less the first cast's hit |
//! | `40` | the first cast's hit point (the result's `+8`) |
//! | `4c` | the casts' result; its word `+24` is set to all ones before each |

use guest_layout::Datum;
use guest_layout::entry::{GuestCall, Regs};

use super::guest::{GAME_MODE_RECORD, IMAGE_EPSILON, IMAGE_ZERO, unit_kind};
use super::section::draw;
use crate::callout::Callout;
use crate::projectile_leaves;

pub const LOOKUP: u32 = 0x000b_adc0;
pub const TEAM: u32 = 0x001d_f560;
pub const DIFFICULTY: u32 = 0x001e_9700;
pub const NORMALIZE: u32 = 0x0003_0bf0;
pub const CAST: u32 = 0x0016_97c0;
pub const ROOT: u32 = 0x000b_af80;

/// The guest functions the three kernels call, for the lift's keep list.
pub const CALLS: &[u32] = &[LOOKUP, TEAM, DIFFICULTY, NORMALIZE, CAST, ROOT];

/// `[0x45dbbc]`: what `d73c0` scales the difficulty's answer by before the
/// draw.
pub const MARK_SCALE: u32 = 0x0045_dbbc;
/// The casts' flags: the first ray's, then the ray back to the nearest
/// point's (and the single cast's).
pub const OUT_FLAGS: u32 = 0x04a0_8c2d;
pub const BACK_FLAGS: u32 = 0x14a0_8c2d;
/// The frames below the entry `ESP`: `d72e0` four pushes, `d73c0` three,
/// `d6f90` `sub esp, a0` and two.
pub const TEST_FRAME: u32 = 0x10;
pub const MARK_FRAME: u32 = 0x0c;
pub const BLOCKED_FRAME: u32 = 0xa8;

fn shl(n: u32) -> u32 {
    1u32 << (n & 31)
}

/// `d72e0 (eax: object; stack: record) -> al`, entered at `e`: no object
/// whose header byte `+2` has bit 4 or whose body has bit 0 of `+4`; with
/// the definition's `+0c` bit 1, an object `badc0(object, 3)` answers
/// with a player; else not the record's own object when the definition
/// says (`+14` bit 0), and a unit passes the mode's and the team test's
/// say (`+14` bits 15 and 3).
pub async fn test<H: Callout + Send>(h: &mut H, e: u32, object: u32, record: u32) -> bool {
    h.enter(e.wrapping_sub(TEST_FRAME));
    let header = h.header(Datum(object));
    let def = h.definition(h.read_u32(record));
    if h.read_u8(header.wrapping_add(2)) & 0x10 != 0 {
        return false;
    }
    let body = h.read_u32(header.wrapping_add(8));
    if h.read_u8(body.wrapping_add(4)) & 1 != 0 {
        return false;
    }
    if h.read_u8(def.wrapping_add(0x0c)) & 2 != 0 {
        let found = h.call("damage area test lookup badc0", GuestCall::new(LOOKUP).eax(object).args([3])).await.eax;
        return found != 0 && h.read_u32(found.wrapping_add(0x13c)) != u32::MAX;
    }
    let flags = h.read_u32(def.wrapping_add(0x14));
    if flags & 1 != 0 && object == h.read_u32(record.wrapping_add(0x0c)) {
        return false;
    }
    if !unit_kind(h.read_u8(body.wrapping_add(0xaa))) {
        return true;
    }
    // `ecx` holds the header, or the mode record's pointer once read.
    let mut high = header;
    if flags & 0x8000 != 0 {
        high = h.read_u32(GAME_MODE_RECORD);
        if h.read_u32(high.wrapping_add(8)) == 1 && h.read_u32(body.wrapping_add(0x13c)) != u32::MAX {
            return false;
        }
    }
    if flags & 8 == 0 {
        return true;
    }
    // `cx` and `si` over those high halves and the definition's.
    let ecx = (high & 0xffff_0000) | u32::from(h.read_u16(body.wrapping_add(0x138)));
    let esi = (def & 0xffff_0000) | u32::from(h.read_u16(record.wrapping_add(0x10)));
    h.call("damage area test team 1df560", GuestCall::new(TEAM).ecx(ecx).esi(esi)).await.eax & 0xff != 0
}

/// `d73c0 (esi: slot; stack: object, record) -> al`, entered at `e`: a
/// hit (the slot's byte) of a definition with `+14` bit 12 on a kind-12
/// object whose definition has `+bc` bit 1, not the record's own, is
/// marked unless the record's `+4` bit 6 (with `+14` bit 10) clears it or
/// the draw falls under the difficulty's answer (`1e9700(8)`, written
/// over the object's argument slot) times `[0x45dbbc]`. The slot ends
/// holding whether it is marked; any other object's slot ends clear.
pub async fn mark<H: Callout + Send>(h: &mut H, e: u32, slot: u32, object: u32, record: u32) -> bool {
    h.enter(e.wrapping_sub(MARK_FRAME));
    h.write_u32(e.wrapping_add(4), object);
    h.write_u32(e.wrapping_add(8), record);
    let body = h.body(Datum(object));
    let def = h.definition(h.read_u32(record));
    if h.read_u8(slot) == 0 || h.read_u32(def.wrapping_add(0x14)) & 0x1000 == 0 {
        return false;
    }
    h.write_u8(slot, 0);
    if shl(h.read_u8(body.wrapping_add(0xaa)).into()) & 0x1000 == 0 {
        return false;
    }
    let own = h.definition(h.read_u32(body));
    if (h.read_u32(own.wrapping_add(0xbc)) >> 1) & 1 == 0 || object == h.read_u32(record.wrapping_add(0x0c)) {
        return false;
    }
    let r = h.call("damage area mark difficulty 1e9700", GuestCall::new(DIFFICULTY).args([8])).await;
    let x = f32::from_bits(r.xmm0 as u32);
    h.write_u8(slot, 1);
    h.put_f32(e.wrapping_add(4), x);
    if h.read_u32(def.wrapping_add(0x14)) & 0x400 != 0 && h.read_u8(record.wrapping_add(4)) & 0x40 != 0 {
        h.write_u8(slot, 0);
    }
    // `comiss; jbe`, then `fcomip; jbe` of the product over the draw (both
    // exact in `f64` at 53 bits).
    if x > h.f32_at(IMAGE_ZERO) {
        let d = draw(h);
        if f64::from(x) * f64::from(h.f32_at(MARK_SCALE)) > d {
            h.write_u8(slot, 0);
            return false;
        }
    }
    h.read_u8(slot) != 0
}

fn f3<H: Callout>(h: &H, at: u32) -> [f32; 3] {
    [h.f32_at(at), h.f32_at(at.wrapping_add(4)), h.f32_at(at.wrapping_add(8))]
}

fn put3<H: Callout>(h: &mut H, at: u32, v: [f32; 3]) {
    for (k, x) in v.into_iter().enumerate() {
        h.put_f32(at.wrapping_add(4 * k as u32), x);
    }
}

/// The topmost parent of `object` (body `+14`), all ones for none.
fn root_of<H: Callout>(h: &H, object: u32) -> u32 {
    let (mut root, mut at) = (u32::MAX, object);
    while at != u32::MAX {
        root = at;
        at = h.read_u32(h.body(Datum(at)).wrapping_add(0x14));
    }
    root
}

/// `1697c0(flags, start, delta, ignore, second, result)`: the second is
/// the record's `+18`, read just before; the caller clears the result's
/// word `+24` to all ones.
async fn cast<H: Callout + Send>(h: &mut H, flags: u32, start: u32, delta: u32, ignore: u32, second: u32, result: u32) -> Regs {
    let c = GuestCall::new(CAST).args([flags, start, delta, ignore, second, result]);
    h.call("damage area blocked cast 1697c0", c).await
}

/// `d6f90 (ebx: object, esi: nearest; stack: record) -> eax`, entered at
/// `e`; the caller reads `al`. A unit hit by a definition with a radius
/// (`+18`) over `[0x45dbdc]` is blocked when all four rays are: from the
/// record's point `+30` out along the perpendicular and the cross
/// product, each way, by the radius, then back from each hit to the
/// nearest point. Anything else is one cast from the point to the
/// nearest, ignoring the object's root (`baf80`). `eax` is the last
/// cast's answer.
pub async fn blocked<H: Callout + Send>(h: &mut H, e: u32, object: u32, nearest: u32, record: u32) -> u32 {
    blocked_regs(h, e, object, nearest, record).await.0
}

/// d7241 and the single cast leave ECX from the cast on a clear ray.
/// Four blocked rays leave the incremented loop counter (d724a).
pub(super) async fn blocked_regs<H: Callout + Send>(h: &mut H, e: u32, object: u32, nearest: u32, record: u32) -> (u32, u32) {
    let f = e.wrapping_sub(BLOCKED_FRAME);
    h.enter(f);
    let def = h.definition(h.read_u32(record));
    let body = h.body(Datum(object));
    let point = record.wrapping_add(0x30);
    let (offset, side, cross, delta, hit, result) =
        (f.wrapping_add(8), f.wrapping_add(0x1c), f.wrapping_add(0x28), f.wrapping_add(0x34), f.wrapping_add(0x40), f.wrapping_add(0x4c));
    if !unit_kind(h.read_u8(body.wrapping_add(0xaa))) || !(h.f32_at(def.wrapping_add(0x18)) > h.f32_at(IMAGE_EPSILON)) {
        let second = h.read_u32(record.wrapping_add(0x18));
        h.write_u16(result.wrapping_add(0x24), 0xffff);
        let root = h.call("damage area blocked root baf80", GuestCall::new(ROOT).ecx(object)).await.eax;
        let (n, p) = (f3(h, nearest), f3(h, point));
        put3(h, delta, [n[0] - p[0], n[1] - p[1], n[2] - p[2]]);
        let answer = cast(h, BACK_FLAGS, point, delta, root, second, result).await;
        return (answer.eax, answer.ecx);
    }
    let (n, p) = (f3(h, nearest), f3(h, point));
    put3(h, offset, [n[0] - p[0], n[1] - p[1], n[2] - p[2]]);
    // `11d000` is the Rust leaf; it leaves `eax` the out vector.
    projectile_leaves::perpendicular(h, side, offset);
    h.call("damage area blocked normalise 30bf0", GuestCall::new(NORMALIZE).eax(side)).await;
    let (v, s) = (f3(h, offset), f3(h, side));
    put3(h, cross, [s[2] * v[1] - v[2] * s[1], v[2] * s[0] - s[2] * v[0], s[1] * v[0] - v[1] * s[0]]);
    h.call("damage area blocked normalise 30bf0", GuestCall::new(NORMALIZE).eax(cross)).await;
    let mut last = 0;
    for i in 0..4u32 {
        h.write_u16(result.wrapping_add(0x24), 0xffff);
        let radius = h.f32_at(def.wrapping_add(0x18));
        let r = if i % 2 == 0 { radius } else { 0.0 - radius };
        let axis = f3(h, if i < 2 { side } else { cross });
        put3(h, offset, axis.map(|a| a * r));
        let root = root_of(h, object);
        let second = h.read_u32(record.wrapping_add(0x18));
        cast(h, OUT_FLAGS, point, offset, root, second, result).await;
        let at = f3(h, result.wrapping_add(8));
        put3(h, hit, at);
        let root = root_of(h, object);
        let n = f3(h, nearest);
        let at = f3(h, hit);
        put3(h, delta, [n[0] - at[0], n[1] - at[1], n[2] - at[2]]);
        let second = h.read_u32(record.wrapping_add(0x18));
        let answer = cast(h, BACK_FLAGS, hit, delta, root, second, result).await;
        last = answer.eax;
        if last & 0xff == 0 {
            return (last, answer.ecx);
        }
    }
    (last, 4)
}
