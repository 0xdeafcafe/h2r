//! `d74e0`, area damage on one object and, when asked, its siblings and
//! children, as a typed kernel (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Section states"), transcribed from `h2 disasm`. Stack: the record (a
//! copy the area pass `d6c80` made), the object and a walk byte; `ret 0c`.
//! Every callee is one [`Callout`] except the area tests `d72e0`, `d73c0`
//! and `d6f90` ([`area_test`]) and the recursion into the children, which
//! run as Rust at the entry `ESP` the call would have given them.
//!
//! The frame is `0x64` bytes below the entry `ESP` (`e`); a callee handed
//! a pointer into it reads what retail wrote:
//!
//! | `e+` | Holds |
//! |---|---|
//! | `+04` | the record's slot, whose low byte `d72e0` answers and `d73c0` reads and writes; then the falloff's clamp flag |
//! | `+08`, `+0c` | the object and the walk byte, rewritten for each sibling |
//! | `-3c` | the object's point nearest the record's (`baff0`), handed to `d6f90` |
//! | `-30` | the vector `baff0` leaves beside it |
//! | `-18`, `-0c` | the direction and the source block `153d10` gets |
//!
//! In order, for the object and then (with the walk byte) each sibling:
//! `d72e0` and `d73c0` decide whether it is hit; the record's `+3c` is the
//! unit vector to the nearest point (`+60` its distance) and `+48` the
//! direction to the object's centre (a body element's when the body names
//! one with no record flagged, `d74b0`); a record with a cone (`+2c` of the
//! definition) and a unit direction (`+6c`, `|1 - |d|^2| <= 1e-4` on the
//! x87 at 53 bits) weights by the angle (`322bd8`, the arc cosine); the
//! falloff `+0` to `+4` weights by the distance (`+64`, `+58`, `+54`), a
//! player's object by `+64`'s own range (`+58`). A hit object outside
//! mode 4 takes the damage instance `d7b80` (its children too when the
//! information's flags say so); in mode 4 a player's unit is told
//! (`153d10`).

use std::future::Future;
use std::pin::Pin;

use guest_layout::Datum;
use guest_layout::entry::{GuestCall, f80_from_f32};

use super::area_test;
use super::guest::{MODE_SILENT, ONE, SMALL};
use super::section::PLAYERS;
use crate::callout::Callout;
use crate::x80::f32_from_f80;

pub const AREA_TEST: u32 = 0x000d_72e0;
pub const AREA_MARK: u32 = 0x000d_73c0;
pub const NEAREST: u32 = 0x000b_aff0;
pub const NORMALIZE: u32 = 0x0003_0bf0;
pub const ARC_COSINE: u32 = 0x0032_2bd8;
pub const LOOKUP: u32 = 0x000b_adc0;
pub const BLOCKED: u32 = 0x000d_6f90;
pub const PLAYER_OF: u32 = 0x0014_de90;
pub const PLAYER_DAMAGE: u32 = 0x0015_3d10;
pub const INSTANCE: u32 = 0x000d_7b80;

/// The guest functions the kernel calls, for the lift's keep list.
pub const CALLS: &[u32] = &[NEAREST, NORMALIZE, ARC_COSINE, LOOKUP, PLAYER_OF, PLAYER_DAMAGE, INSTANCE];

/// The frame below the entry `ESP` (`sub esp, 54` and four pushes), and
/// where a child's call enters: three arguments and the return address
/// below it.
pub const FRAME: u32 = 0x64;
pub const CHILD_DELTA: u32 = 0x74;
/// The body elements' table pointer (`[[0x51e9b8] + 0x44]`, `0xa0` apiece).
pub const ELEMENTS: u32 = 0x0051_e9b8;
/// `[0x45e178]`: under this squared distance the centre direction steps
/// back along `baff0`'s vector.
pub const CLOSE: u32 = 0x0045_e178;
/// `[0x45dbcc]`: `-1.0`.
pub const MINUS_ONE: u32 = 0x0045_dbcc;

/// Where a call with `args` stack arguments made at `low` enters.
fn below(low: u32, args: u32) -> u32 {
    low.wrapping_sub(4 * args + 4)
}

/// `30bf0 (eax: vector)`: normalised in place, the length in `xmm0`.
async fn normalize<H: Callout + Send>(h: &mut H, v: u32) -> (f32, u32) {
    let r = h.call("damage area normalise 30bf0", GuestCall::new(NORMALIZE).eax(v)).await;
    (f32::from_bits(r.xmm0 as u32), r.ecx)
}

fn f3<H: Callout>(h: &H, at: u32) -> [f32; 3] {
    [h.f32_at(at), h.f32_at(at.wrapping_add(4)), h.f32_at(at.wrapping_add(8))]
}

/// `d74e0 (record, object, walk: stack 0 to 2)`, entered at `e`.
pub fn area_object<'a, H: Callout + Send>(
    h: &'a mut H,
    e: u32,
    record: u32,
    object: u32,
    walk: u32,
) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        h.enter(e.wrapping_sub(FRAME));
        h.write_u32(e.wrapping_add(4), record);
        h.write_u32(e.wrapping_add(8), object);
        h.write_u32(e.wrapping_add(0xc), walk);
        let (mut object, mut walk) = (object, walk);
        loop {
            let body = h.body(Datum(object));
            // `d72e0` and `d73c0` run as Rust, each entered below the frame
            // and its arguments.
            let low = e.wrapping_sub(FRAME);
            let take = area_test::test(h, below(low, 1), object, record).await;
            h.write_u8(e.wrapping_add(4), u8::from(take));
            let marked = area_test::mark(h, below(low, 2), e.wrapping_add(4), object, record).await;
            if h.read_u8(e.wrapping_add(4)) != 0 && !hit(h, e, record, object, walk, body, marked).await {
                return;
            }
            // `d7ab3`: the next sibling, with the walk byte.
            if walk as u8 == 0 {
                return;
            }
            let next = h.read_u32(body.wrapping_add(0x0c));
            if next == u32::MAX {
                return;
            }
            walk = (walk & !0xff) | 1;
            h.write_u8(e.wrapping_add(0xc), 1);
            object = next;
            h.write_u32(e.wrapping_add(8), next);
        }
    })
}

/// `d753d` to `d7aae`: one object hit. False when `d6f90` ends the call.
async fn hit<H: Callout + Send>(h: &mut H, e: u32, record: u32, object: u32, walk: u32, body: u32, marked: bool) -> bool {
    let info = h.info(Datum(object));
    let def = h.definition(h.read_u32(record));
    h.write_u8(e.wrapping_add(4), 0);
    let (nearest, vector) = (e.wrapping_sub(0x3c), e.wrapping_sub(0x30));
    let point = record.wrapping_add(0x30);
    // d7566: ESI holds the same point that the caller pushes.
    let c = GuestCall::new(NEAREST).eax(object).ebx(nearest).esi(point).edi(vector).args([point]);
    h.call("damage area nearest baff0", c).await;
    let to_near = record.wrapping_add(0x3c);
    for k in 0..3u32 {
        let d = h.f32_at(nearest.wrapping_add(4 * k)) - h.f32_at(point.wrapping_add(4 * k));
        h.put_f32(to_near.wrapping_add(4 * k), d);
    }
    let (length, _) = normalize(h, to_near).await;
    h.put_f32(record.wrapping_add(0x60), length);

    // `d75bd`: the direction to the centre.
    let to_centre = record.wrapping_add(0x48);
    let element = h.read_u32(body.wrapping_add(0xb4));
    // The walk path skips d6f90. ECX comes from the copy at d75d1
    // or the last guest call along the cone and falloff path.
    let mut ecx;
    if element == u32::MAX {
        ecx = h.read_u32(to_near.wrapping_add(4));
        for k in 0..3u32 {
            let v = h.read_u32(to_near.wrapping_add(4 * k));
            h.write_u32(to_centre.wrapping_add(4 * k), v);
        }
    } else {
        let el = h.read_u32(h.read_u32(ELEMENTS).wrapping_add(0x44)).wrapping_add((element & 0xffff).wrapping_mul(0xa0));
        // `d74b0`, inline: one of the element's records flagged.
        let flagged = |h: &H| {
            let (count, array) = (h.read_u32(el.wrapping_add(0x74)) as i32, h.read_u32(el.wrapping_add(0x70)));
            (0..count).any(|i| {
                let r = h.read_u32(array.wrapping_add(0x40).wrapping_add((i as u32).wrapping_mul(0x60)));
                h.read_u8(r.wrapping_add(0x40)) != 0
            })
        };
        let centre = if el != 0 && h.read_u32(el.wrapping_add(0x74)) != 0 && !flagged(h) {
            let at = h.read_u32(h.read_u32(h.read_u32(el.wrapping_add(0x70)).wrapping_add(0x40)).wrapping_add(0x3c)).wrapping_add(0x70);
            f3(h, at)
        } else {
            let c = f3(h, body.wrapping_add(0x30));
            for (k, v) in c.into_iter().enumerate() {
                h.put_f32(e.wrapping_sub(0x24).wrapping_add(4 * k as u32), v);
            }
            c
        };
        for (k, v) in centre.into_iter().enumerate() {
            let d = v - h.f32_at(point.wrapping_add(4 * k as u32));
            h.put_f32(to_centre.wrapping_add(4 * k as u32), d);
        }
        ecx = normalize(h, to_centre).await.1;
        let (p, n) = (f3(h, point), f3(h, nearest));
        let (dz, dy, dx) = (p[2] - n[2], p[1] - n[1], p[0] - n[0]);
        let squared = dz * dz + dy * dy + dx * dx;
        if h.f32_at(CLOSE) > squared {
            for k in 0..3u32 {
                let back = 0.0f32 - h.f32_at(vector.wrapping_add(4 * k));
                let v = h.f32_at(to_centre.wrapping_add(4 * k)) + back;
                h.put_f32(vector.wrapping_add(4 * k), back);
                h.put_f32(to_centre.wrapping_add(4 * k), v);
            }
        } else {
            for k in 0..3u32 {
                let v = h.f32_at(to_centre.wrapping_add(4 * k)) + h.f32_at(to_near.wrapping_add(4 * k));
                h.put_f32(to_centre.wrapping_add(4 * k), v);
            }
            ecx = normalize(h, to_centre).await.1;
        }
    }

    // `d7754`: the cone, then the falloff.
    let one = h.f32_at(ONE);
    let mut outside = false;
    if !(h.f32_at(def.wrapping_add(0x2c)) == 0.0) {
        let a = f3(h, record.wrapping_add(0x6c));
        let (x, y, z) = (f64::from(a[0]), f64::from(a[1]), f64::from(a[2]));
        let off = (f64::from(one) - (x * x + y * y + z * z)).abs();
        if !(off > f64::from(h.f32_at(SMALL))) {
            let n = f3(h, to_near);
            let dot = a[2] * n[2] + a[1] * n[1] + a[0] * n[0];
            let low = h.f32_at(MINUS_ONE);
            let clamped = if low > dot { low } else if dot > one { one } else { dot };
            let r = h.call("damage area arc cosine 322bd8", GuestCall::new(ARC_COSINE).st(f80_from_f32(clamped))).await;
            ecx = r.ecx;
            let angle = f32_from_f80(r.st0.unwrap_or_else(|| panic!("damage area: arc cosine 322bd8 left nothing in st(0)")));
            let inner = f64::from(h.f32_at(def.wrapping_add(0x28))) + f64::from(h.f32_at(SMALL));
            if !(inner > f64::from(angle)) {
                let cone = h.f32_at(def.wrapping_add(0x2c));
                if cone > angle {
                    let inner = h.f32_at(def.wrapping_add(0x28));
                    let w = one - (angle - inner) / (cone - inner);
                    let w = if 0.0 > w { 0.0 } else if w > one { one } else { w };
                    h.put_f32(record.wrapping_add(0x5c), w);
                } else {
                    outside = true;
                }
            }
        }
    }
    let (weight, clamped) = if outside {
        (0.0f32, true)
    } else {
        let range = h.f32_at(def.wrapping_add(4)) - h.f32_at(def);
        let mut w = one;
        if range > 0.0 {
            w = one - (h.f32_at(record.wrapping_add(0x60)) - h.f32_at(def)) / range;
            if 0.0 > w {
                h.write_u8(e.wrapping_add(4), 1);
                w = 0.0;
            } else if w > one {
                w = one;
            }
        }
        (w, h.read_u8(e.wrapping_add(4)) != 0)
    };
    h.put_f32(record.wrapping_add(0x64), weight);
    h.put_f32(record.wrapping_add(0x58), weight);
    if clamped {
        let flags = h.read_u32(record.wrapping_add(4)) | 0x2000;
        h.put_f32(record.wrapping_add(0x5c), 0.0);
        h.write_u32(record.wrapping_add(4), flags);
    }
    if h.read_u8(def.wrapping_add(0x0c)) & 1 == 0 {
        h.put_f32(record.wrapping_add(0x54), weight);
    }
    if h.f32_at(def.wrapping_add(0x64)) > 0.0 {
        let lookup = h.call("damage area lookup badc0", GuestCall::new(LOOKUP).eax(object).args([3])).await;
        ecx = lookup.ecx;
        let found = lookup.eax;
        let v = if found != 0 && h.read_u32(found.wrapping_add(0x13c)) != u32::MAX {
            let q = h.f32_at(record.wrapping_add(0x60)) / h.f32_at(def.wrapping_add(0x64));
            one - if 0.0 > q { 0.0 } else if q > one { one } else { q }
        } else {
            0.0
        };
        h.put_f32(record.wrapping_add(0x58), v);
    }
    let close = h.f32_at(def.wrapping_add(0x68)) > h.f32_at(record.wrapping_add(0x60));
    h.write_u8(record.wrapping_add(0x68), close as u8);
    if !(weight > 0.0) && !close && !(h.f32_at(record.wrapping_add(0x58)) > 0.0) {
        return true;
    }

    // `d7961`: the hit.
    let mut esi = def;
    if walk as u8 == 0 {
        // `d6f90` runs as Rust, entered below the frame and the record.
        esi = nearest;
        let (blocked, cast_ecx) = area_test::blocked_regs(h, below(e.wrapping_sub(FRAME), 1), object, nearest, record).await;
        if blocked & 0xff != 0 {
            return false;
        }
        ecx = cast_ecx;
    }
    if h.mode() != MODE_SILENT {
        let c = GuestCall::new(INSTANCE).eax(object).ecx(ecx).esi(esi)
            .args([record, object, u32::MAX, u32::MAX, u32::MAX, 0]);
        h.call("damage area instance d7b80", c).await;
        if marked {
            let flags = h.read_u32(record.wrapping_add(4)) | 0x40;
            h.write_u32(record.wrapping_add(4), flags);
        }
        if info != 0 && h.read_u8(info) & 8 != 0 {
            let child = h.read_u32(body.wrapping_add(0x10));
            if child != u32::MAX {
                area_object(h, e.wrapping_sub(CHILD_DELTA), record, child, 1).await;
            }
        }
    } else {
        player_damage(h, e, record, object, body).await;
    }
    true
}

/// `d7992`: in mode 4, a unit with a player is told (`153d10`) the
/// record's tag, the block at `e-0c` (all ones, a word of all ones, a zero
/// word) and the body's `+168` reversed at `e-18`, at full scale.
async fn player_damage<H: Callout + Send>(h: &mut H, e: u32, record: u32, object: u32, body: u32) {
    if (1u32 << (h.read_u8(body.wrapping_add(0xaa)) & 31)) & 3 == 0 {
        return;
    }
    let tag = h.read_u32(record);
    if tag == u32::MAX {
        return;
    }
    let b = h.body(Datum(object));
    if h.call("damage area player 14de90", GuestCall::new(PLAYER_OF).eax(object)).await.eax == u32::MAX {
        return;
    }
    let player = h.call("damage area player 14de90", GuestCall::new(PLAYER_OF).eax(object)).await.eax;
    let row = h.read_u32(h.read_u32(PLAYERS).wrapping_add(0x44)).wrapping_add((player & 0xffff).wrapping_mul(0x21c));
    let word = h.read_u16(row.wrapping_add(0x28)) as i16 as i32 as u32;
    if word == u32::MAX {
        return;
    }
    let (direction, source) = (e.wrapping_sub(0x18), e.wrapping_sub(0x0c));
    h.write_u32(direction.wrapping_add(4), 0);
    h.write_u32(direction.wrapping_add(8), 0);
    let v = f3(h, b.wrapping_add(0x168)).map(|c| 0.0f32 - c);
    h.put_f32(direction, v[0]);
    h.write_u32(source, u32::MAX);
    h.write_u32(source.wrapping_add(4), u32::MAX);
    h.write_u16(source.wrapping_add(8), 0xffff);
    h.write_u16(source.wrapping_add(0xa), 0);
    h.put_f32(direction.wrapping_add(4), v[1]);
    h.put_f32(direction.wrapping_add(8), v[2]);
    let c = GuestCall::new(PLAYER_DAMAGE).args([word, tag, source, direction, 0x3f80_0000, 0x3f80_0000, 0]);
    h.call("damage area player damage 153d10", c).await;
}
