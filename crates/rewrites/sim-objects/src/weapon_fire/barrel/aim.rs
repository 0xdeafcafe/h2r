//! `104480..10494d` and `104937`: one projectile of the shot, its point and
//! direction from the marker, the unit's shot origin and the aim (docs/engine/
//! lifted-to-rust-map.md, "Weapon fire"). `s` is the frame base
//! ([`super::FRAME`] below the entry `esp`), `i` the loop index.
//!
//! | Slot | Holds |
//! |---|---|
//! | `+28`, `+2c`, `+30` | the direction (the marker record's `+3c`) |
//! | `+48`, `+4c`, `+50` | the point (the marker record's `+60`) |
//! | `+40`, `+44` | the target's id and node (`-1`, `0xffff` for none) |
//! | `+54`, `+64` | the aim angle and aim, which `1fddd0` writes; zero otherwise |
//! | `+b4..+bc` | the unit's velocity, from `[4687a4]` until `c8290` writes it |
//! | `+ec..+f4` | the support velocity `109e00` |
//! | `+8c` | the velocity's dot with the direction, not below zero |
//! | `+26`, `+27`, `+84`, `+c0`, `+c4` | flags: the root has a seat link, the support answered, the shot is aimed, the weapon is the unit's current one, the unit's definition flag |

use guest_layout::entry::GuestCall;
use guest_layout::unit::WEAPON_SLOTS;
use guest_layout::{Datum, Unit};

use super::{R, call, sext16};
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ZERO};
use crate::weapon_fire::aim_source::{self, Args as AimArgs};
use crate::weapon_fire::origin::{self, CARRIER, SEGMENT_CLIP};
use crate::weapon_fire::{NONE, eye, leaves, support};

/// The projectile's point and direction, the unit's origin and the aim. False
/// when the aim source says there is no shot (the iteration ends, `10554e`).
pub async fn locate<H: Callout>(h: &mut H, s: u32, r: &mut R, weapon: u32, barrel_arg: u32, i: u32) -> bool {
    let at = |n: u32| s.wrapping_add(n);
    let rec = h.read_u32(at(0x1c));
    let blk = h.read_u32(at(0x34));
    let count = h.read_u32(at(0x68));
    // `104480`.
    let start = h.read_u32(call::VELOCITY_START);
    for k in 0..3 {
        let v = h.read_u32(start.wrapping_add(4 * k));
        h.write_u32(at(0xb4 + 4 * k), v);
    }
    h.write_u8(at(0x27), 0);
    h.put_f32(at(0x8c), 0.0);
    h.put_f32(at(0x54), 0.0);
    h.put_f32(at(0x64), 0.0);
    h.write_u8(at(0x26), 0);
    if (count as u16 as i16) > 1 && (h.read_u32(rec) >> 12) & 1 != 0 {
        // Only the projectile the marker byte names fires: `cdq; idiv`.
        let byte = i32::from(h.read_u8(blk.wrapping_add(0x2e)));
        let rem = byte.wrapping_rem(i32::from(count as u16 as i16));
        if rem != i32::from(i as u16 as i16) {
            return false;
        }
    }
    // `1044f5`.
    let index = sext16(i);
    h.write_u32(at(0x38), index);
    let off = index.wrapping_mul(super::RECORD);
    h.write_u32(at(0x20), off);
    for k in 0..3 {
        let p = h.read_u32(at(0x308).wrapping_add(off).wrapping_add(4 * k));
        h.write_u32(at(0x48 + 4 * k), p);
        let d = h.read_u32(at(0x2e4).wrapping_add(off).wrapping_add(4 * k));
        h.write_u32(at(0x28 + 4 * k), d);
    }
    h.write_u32(at(0x40), NONE);
    h.write_u16(at(0x44), 0xffff);
    let unit = h.read_u32(at(0x3c));
    // `104937`: a record with bit 6, or no unit, skips the aim.
    if (h.read_u32(rec) >> 6) & 1 == 0 && unit != NONE && !with_unit(h, s, rec, weapon, barrel_arg, unit).await {
        return false;
    }
    // `10493b`: the registers the error region reads.
    r.x2 = h.f32_at(at(0x2c));
    r.x3 = h.f32_at(at(0x30));
    r.x5 = h.f32_at(at(0x28));
    true
}

/// `104556..10493b`: the unit's chain of owners and the aim. The returned
/// flag is false when the aim source answers no.
async fn with_unit<H: Callout>(h: &mut H, s: u32, rec: u32, weapon: u32, barrel_arg: u32, unit: u32) -> bool {
    let at = |n: u32| s.wrapping_add(n);
    h.write_u32(at(0x18), (unit & 0xffff).wrapping_mul(12));
    let ub = h.body(Datum(unit));
    if (h.read_u8(ub.wrapping_add(0x10a)) >> 2) & 1 != 0 {
        return true;
    }
    let udef = h.definition(h.read_u32(ub));
    let unit_flag = ((h.read_u32(udef.wrapping_add(0xbc)) >> 3) & 1) as u8;
    let mut ebp = h.read_u32(ub.wrapping_add(0x13c));
    let mut edx = h.read_u32(ub.wrapping_add(0x12c));
    let mut ebx = ub.wrapping_add(0x1c8);
    h.write_u32(at(0x14), edx);
    h.write_u8(at(0xc4), unit_flag);
    h.write_u8(at(0x84), 1);
    if ebp != NONE {
        h.write_u8(at(0x26), 1);
    }
    // The chain of owners to its root: the root's links decide the rest.
    let first = h.read_u32(ub.wrapping_add(0x24c));
    let mut root = unit;
    let mut cur = first;
    while cur != NONE {
        root = cur;
        let rb = h.body(Datum(cur));
        edx = h.read_u32(rb.wrapping_add(0x12c));
        ebp = h.read_u32(rb.wrapping_add(0x13c));
        ebx = rb.wrapping_add(0x1c8);
        h.write_u32(at(0x14), edx);
        cur = h.read_u32(rb.wrapping_add(0x24c));
    }
    // The root's player record, word `+6fe` of 4: the shot is not aimed.
    if edx != NONE {
        let players = h.read_u32(h.read_u32(call::PLAYERS).wrapping_add(0x44));
        let record = players.wrapping_add((edx & 0xffff).wrapping_mul(0x888));
        if h.read_u16(record.wrapping_add(0x6fe)) == 4 {
            h.write_u8(at(0x84), 0);
        }
    }
    if first != NONE {
        h.write_u8(at(0x84), 0);
    }
    let spread = if ebp != NONE { rec.wrapping_add(0x7c) } else { 0 };
    let a = origin::Args {
        object: root,
        velocity: at(0xb4),
        spread,
        project: h.read_u32(at(0xc4)) as u8,
        aim: h.read_u32(at(0x84)) as u8,
        clip: 1,
    };
    // Six pushed words, then the return address.
    origin::shot_origin(h, s.wrapping_sub(28), at(0x28), at(0x48), a).await;
    let ok = support::support_velocity(h, s.wrapping_sub(16), root, at(0xec), 1).await;
    h.write_u8(at(0x27), u8::from(ok));
    project_velocity(h, s);
    if (h.read_u32(rec) >> 3) & 1 != 0 {
        // `104713`: the point again from the record, the eye, and a clip from the eye to it.
        let off = h.read_u32(at(0x20));
        let p = at(0x308).wrapping_add(off);
        let (x, y, z) = (h.read_u32(p), h.read_u32(p.wrapping_add(4)), h.read_u32(p.wrapping_add(8)));
        h.write_u32(at(0x48), x);
        h.write_u32(at(0x50), z);
        h.write_u32(at(0x4c), y);
        eye::eye(h, s.wrapping_sub(4), at(0x268), unit).await;
        let carrier = h.call("barrel fire carrier baf40", GuestCall::new(CARRIER).eax(unit)).await.eax;
        let c = GuestCall::new(SEGMENT_CLIP).esi(at(0x268)).edi(at(0x48)).edx(carrier).ecx(NONE).args([at(0x1c8)]);
        if h.call("barrel fire clip 16a7c0", c).await.eax as u8 != 0 {
            for k in 0..3 {
                let v = h.read_u32(at(0x1c8 + 4 * k));
                h.write_u32(at(0x48 + 4 * k), v);
            }
        }
    }
    if ebp != NONE {
        return seated_aim(h, s, rec, weapon, barrel_arg, unit, ub, ebp, ebx).await;
    }
    // `104890`: no seat link on the root, so the player aims.
    let player = h.read_u32(at(0x14));
    if player == NONE {
        return true;
    }
    let reference = if (h.read_u32(rec) >> 8) & 1 != 0 { at(0x78) } else { at(0x48) };
    let args = AimArgs { aim: at(0x64), angle: at(0x54), id: at(0x40) };
    let al = aim_source::aim_source(h, s.wrapping_sub(16), player, at(0x28), reference, args).await;
    if al != 0
        && let Some(direction) = h.offhand_aim(player, root, weapon).and_then(unit_direction)
        && is_left_weapon(h, root, weapon)
    {
        for (i, component) in direction.into_iter().enumerate() {
            h.put_f32(at(0x28 + 4 * i as u32), component);
        }
        // The left controller supplies the direction and has no right-hand assist.
        h.put_f32(at(0x54), 0.0);
        h.put_f32(at(0x64), 0.0);
        h.write_u32(at(0x40), NONE);
        project_velocity(h, s);
        return true;
    }
    if (h.read_u32(rec) >> 13) & 1 != 0 {
        let id = h.read_u32(at(0x40));
        if id != NONE {
            let header = h.header(Datum(id));
            let ty = h.read_u8(header.wrapping_add(3));
            let reset = if ty == 0 { h.read_u16(h.read_u32(header.wrapping_add(8)).wrapping_add(0x1fc)) == 0xffff } else { ty != 1 };
            if reset {
                h.write_u32(at(0x40), NONE);
                h.write_u16(at(0x44), 0xffff);
            }
        }
    }
    al != 0
}

fn is_left_weapon<H: Callout>(h: &H, unit: u32, weapon: u32) -> bool {
    let body = h.body(Datum(unit));
    let slot = h.read_u8(body.wrapping_add(Unit::LEFT_WEAPON_INDEX.offset)) as i8;
    (0..WEAPON_SLOTS as i8).contains(&slot)
        && h.read_u32(body.wrapping_add(Unit::WEAPONS.offset).wrapping_add((slot as u32) * 4)) == weapon
}

fn project_velocity<H: Callout>(h: &mut H, frame: u32) {
    let at = |offset| frame.wrapping_add(offset);
    // Keep retail's operation order and its treatment of NaN.
    let mut velocity = h.f32_at(at(0x28)) * h.f32_at(at(0xb4));
    velocity += h.f32_at(at(0x30)) * h.f32_at(at(0xbc));
    velocity += h.f32_at(at(0x2c)) * h.f32_at(at(0xb8));
    h.put_f32(at(0x8c), velocity);
    if 0.0 > velocity {
        h.put_f32(at(0x8c), 0.0);
    }
}

fn unit_direction(v: [f32; 3]) -> Option<[f32; 3]> {
    if !v.iter().all(|x| x.is_finite()) {
        return None;
    }
    let len = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    (len.is_finite() && len > 1e-6).then(|| v.map(|x| x / len))
}

/// `1047a8..104890`: the root has a seat link: the seat's aim.
#[allow(clippy::too_many_arguments)]
async fn seated_aim<H: Callout>(h: &mut H, s: u32, rec: u32, weapon: u32, barrel_arg: u32, unit: u32, ub: u32, ebp: u32, ebx: u32) -> bool {
    let at = |n: u32| s.wrapping_add(n);
    let slot = h.read_u8(ub.wrapping_add(0x212)) as i8 as i16;
    let held = if slot as u16 == 0xffff {
        NONE
    } else {
        h.read_u32(ub.wrapping_add(0x218).wrapping_add((i32::from(slot) as u32).wrapping_mul(4)))
    };
    h.write_u8(at(0xc0), u8::from(held == weapon));
    if h.read_u8(rec) & 1 != 0 && h.read_u32(ebx) != NONE && h.f32_at(ebx.wrapping_add(0x1c)) > h.f32_at(ZERO) {
        let shaped = leaves::entry_shape(h, Datum(weapon), 1) as u8 != 0;
        let skip = shaped && barrel_arg as u16 == 1 && !leaves::seat_test(h, ebx).await;
        if !skip {
            let id = h.read_u32(ebx);
            let node = h.read_u16(ebx.wrapping_add(4));
            h.write_u32(at(0x40), id);
            h.write_u16(at(0x44), node);
        }
        return true;
    }
    if (h.read_u32(rec) >> 13) & 1 != 0 {
        let wb = h.read_u32(at(0x60));
        let target = h.read_u32(wb.wrapping_add(0x194));
        if target != NONE {
            let node = i32::from(h.read_u8(wb.wrapping_add(0x177)) as i8) as u16;
            h.write_u32(at(0x40), target);
            h.write_u16(at(0x44), node);
            return true;
        }
    }
    let hand = h.read_u32(at(0xc0));
    let c = GuestCall::new(call::SEAT_SHOT_AIM).eax(at(0x28)).ebx(at(0x48)).args([ebp, ebx, hand]);
    h.call("barrel fire seat aim 1a4c00", c).await;
    true
}
