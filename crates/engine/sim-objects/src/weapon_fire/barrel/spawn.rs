//! `104c12..1053e2`: the projectiles of one marker (docs/engine/
//! lifted-to-rust-map.md, "Weapon fire"). The count comes from the record's
//! word `+6a`, multiplied by the weapon's queued word `+1a2` for the first
//! barrel, and by one more than the barrel block's word `+2c`; each
//! projectile then:
//!
//! | Step | Does |
//! |---|---|
//! | placement | `b7930` fills the placement at `+104` from the effect tag, the owner and the owner's link block at `+a8`; the point (`+48`) and direction (`+28`) go to `+120` and `+12c`; flag `+26` sets bit 2 of the flags at `+11c` |
//! | counter | the block's float `+10`: when zero, or when the word `+0e` reaches the record's `+2e`, the byte `+12` is set and the word cleared |
//! | lerp | with the aim angle `+54` zero: `(hi - lo) * blk[+1c] + lo` for the record's pairs `+5c`/`+74`, `+60`/`+78`, by the charge `+58` |
//! | spread | a cone (`146320`) unless the record's bit 5 and the weapon's `+16e` bit 6 are set; with the record's bit 7 the first direction is kept for the rest; the perpendicular axis from the smallest component; `1055b0` turns the direction by the pattern |
//! | velocity | the direction scaled by the dot at `+8c`, plus the support velocity's part perpendicular to it, plus the aim's excess over the definition's `+17c` |
//! | object | `b7b40` creates it; the strength (`+188`), the type word (`+1a8`), the target (`+144`, `+148`), the flags, the notice (`a7870`), the source tag (`+1a4`), `fa100`, and for the shot's seat link the node's point (`b8c00`, `141590`, `142570`) |

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use x87::abi::arith_op;

use super::{R, call, is_zero};
use crate::callout::Callout;
use crate::damage::guest::{ONE, ZERO};
use crate::projectile_hit::fpu::Fpu;
use crate::weapon_fire::{NONE, addr, fan, leaves, shots, spread};

/// A row of `probe.weapon`'s `commands` for the shot of `weapon`: the typed
/// kernel calls the projectile step directly, so no hook sees a projectile
/// launched (or refused) and the probe's `projectiles` stay empty.
fn trace(weapon: u32, what: impl FnOnce() -> String) {
    crate::steps::trace("weapon", weapon, what);
}

/// The projectiles of the marker: the count, then each.
pub async fn run<H: Callout>(h: &mut H, s: u32, r: &mut R, weapon: u32, barrel_arg: u32) {
    let at = |n: u32| s.wrapping_add(n);
    let rec = h.read_u32(at(0x1c));
    let blk = h.read_u32(at(0x34));
    let mut tag = h.read_u32(rec.wrapping_add(0x90));
    let mut per = u32::from(h.read_u16(rec.wrapping_add(0x6a)));
    if barrel_arg as u16 == 0 {
        let wb = h.read_u32(at(0x60));
        let queued = h.read_u16(wb.wrapping_add(0x1a2)) as i16;
        if queued > 0 {
            let def = h.read_u32(at(0xcc));
            tag = h.read_u32(h.read_u32(def.wrapping_add(0x2d4)).wrapping_add(0x17c));
            per = u32::from((per as u16).wrapping_mul(queued as u16));
            h.write_u16(wb.wrapping_add(0x1a2), 0);
        }
    }
    let extra = h.read_u16(blk.wrapping_add(0x2c));
    h.write_u32(at(0xa0), tag);
    h.write_u32(at(0x20), per);
    if extra != 0 {
        per = (u32::from(extra) + 1).wrapping_mul(per);
        h.write_u32(at(0x20), per);
        h.write_u16(blk.wrapping_add(0x2c), 0);
    }
    if tag == NONE {
        trace(weapon, || "barrel names no projectile: nothing is launched".into());
        return;
    }
    // A projectile with a conical spread is `yaw * pitch` rays for each of the barrel's.
    if let Some(fan) = fan::of(h, tag) {
        per = per.wrapping_mul(fan.count());
        h.write_u32(at(0x20), per);
    }
    let owner = leaves::owner(h, Datum(weapon)).await;
    h.write_u32(at(0xdc), owner);
    h.write_u32(at(0x14), 0);
    if (h.read_u16(at(0x20)) as i16) <= 0 {
        trace(weapon, || format!("projectile {tag:#x}: the shot's count is {per}, nothing is launched"));
        return;
    }
    loop {
        shot(h, s, r, weapon).await;
        let j = h.read_u32(at(0x14)).wrapping_add(1);
        h.write_u32(at(0x14), j);
        // `cmp ax, [esp+20h]; jl`: words, signed.
        if (j as u16 as i16) >= (h.read_u16(at(0x20)) as i16) {
            break;
        }
    }
}

/// One projectile, `104cc0..1053ce`.
async fn shot<H: Callout>(h: &mut H, s: u32, r: &mut R, weapon: u32) {
    let at = |n: u32| s.wrapping_add(n);
    let rec = h.read_u32(at(0x1c));
    let blk = h.read_u32(at(0x34));
    let wb = h.read_u32(at(0x60));
    let owner = h.read_u32(at(0xdc));
    h.write_u8(at(0x12), 0);
    
    let word = if owner != NONE {
        let ob = h.body(Datum(owner));
        h.write_u32(at(0xac), owner);
        let link = h.read_u32(ob.wrapping_add(0x13c));
        h.write_u32(at(0xa8), link);
        h.read_u16(ob.wrapping_add(0x138))
    } else {
        h.write_u32(at(0xac), NONE);
        h.write_u32(at(0xa8), NONE);
        0xffff
    };
    // `push edx` (the link block) is in flight: `+b4` lies at `frame + 0xb0`, `+a4` at `frame + 0xa0`.
    h.write_u16(at(0xb0), word);
    let tag = h.read_u32(at(0xa0));
    let c = GuestCall::new(call::PLACEMENT_INIT).eax(tag).ecx(owner).edx(at(0xa8)).esi(at(0x104)).args([tag, owner, at(0xa8)]);
    h.call("barrel fire placement b7930", c).await;
    for k in 0..3 {
        let p = h.read_u32(at(0x48 + 4 * k));
        h.write_u32(at(0x120 + 4 * k), p);
        let d = h.read_u32(at(0x28 + 4 * k));
        h.write_u32(at(0x12c + 4 * k), d);
    }
    if h.read_u8(at(0x26)) != 0 {
        let f = h.read_u32(at(0x11c));
        h.write_u32(at(0x11c), f | 4);
    }

    // `104d8c`: the shot counter.
    r.x0 = h.f32_at(blk.wrapping_add(0x10));
    r.x7 = 0.0;
    let reset = |h: &mut H| {
        h.write_u8(at(0x12), 1);
        h.write_u16(blk.wrapping_add(0x0e), 0);
    };
    if is_zero(r.x0) {
        reset(h);
    } else {
        let limit = h.read_u16(rec.wrapping_add(0x2e));
        let n = h.read_u16(blk.wrapping_add(0x0e));
        h.write_u16(blk.wrapping_add(0x0e), n.wrapping_add(1));
        if (n as i16) >= (limit as i16) {
            reset(h);
        }
    }

    // `104dbe`: the aim angle, from the record's pair of ranges by the charge.
    r.x0 = h.f32_at(at(0x54));
    if !is_zero(r.x0) {
        r.x3 = h.f32_at(at(0x58));
    } else {
        r.x0 = h.f32_at(rec.wrapping_add(0x5c));
        r.x5 = h.f32_at(blk.wrapping_add(0x1c));
        if is_zero(r.x0) {
            r.x0 = h.f32_at(rec.wrapping_add(0x74));
        }
        r.x1 = h.f32_at(rec.wrapping_add(0x60));
        r.x4 = if is_zero(r.x1) { h.f32_at(rec.wrapping_add(0x78)) } else { h.f32_at(rec.wrapping_add(0x60)) };
        r.x3 = h.f32_at(at(0x58)); // 00104e0a movss xmm3,[esp+58h]
        r.x2 = h.f32_at(0x45dbc0); // 00104e10 movss xmm2,[45DBC0h]
        r.x1 = h.f32_at(rec.wrapping_add(0x74)); // 00104e18 movss xmm1,[ebp+74h]
        r.x0 *= r.x3; // 00104e1d mulss xmm0,xmm3
        r.x2 -= r.x3; // 00104e21 subss xmm2,xmm3
        r.x1 *= r.x2; // 00104e25 mulss xmm1,xmm2
        r.x1 += r.x0; // 00104e29 addss xmm1,xmm0
        r.x0 = h.f32_at(rec.wrapping_add(0x78)); // 00104e2d movss xmm0,[ebp+78h]
        r.x0 *= r.x2; // 00104e32 mulss xmm0,xmm2
        r.x4 *= r.x3; // 00104e36 mulss xmm4,xmm3
        r.x0 += r.x4; // 00104e3a addss xmm0,xmm4
        r.x0 -= r.x1; // 00104e3e subss xmm0,xmm1
        r.x0 *= r.x5; // 00104e42 mulss xmm0,xmm5
        r.x0 += r.x1; // 00104e46 addss xmm0,xmm1
        h.put_f32(at(0x54), r.x0); // 00104e4a movss [esp+54h],xmm0
    }

    // `104e58`: the cone.
    let flags = h.read_u32(rec);
    if !((flags >> 5) & 1 != 0 && (h.read_u8(wb.wrapping_add(0x16e)) >> 6) & 1 != 0) {
        let hi = h.read_u32(at(0x54));
        r.x0 = h.f32_at(ONE);
        r.x1 = h.f32_at(rec.wrapping_add(0x58));
        let seed = h.read_u32(call::RANDOM_STATE);
        r.x0 -= r.x3;
        r.x0 *= h.f32_at(rec.wrapping_add(0x70));
        r.x1 *= r.x3;
        r.x0 += r.x1;
        let out = at(0x12c);
        let c = GuestCall::new(call::CONE).eax(out).ecx(out).edi(seed).args([r.x0.to_bits(), hi]);
        h.call("barrel fire cone 146320", c).await;
        r.x7 = 0.0;
    }
    if (flags >> 7) & 1 != 0 {
        // The first projectile's direction is kept for the rest.
        let (from, to) = if h.read_u16(at(0x14)) == 0 { (at(0x12c), at(0xe0)) } else { (at(0xe0), at(0x12c)) };
        for k in 0..3 {
            let v = h.read_u32(from.wrapping_add(4 * k));
            h.write_u32(to.wrapping_add(4 * k), v);
        }
    }

    // `104f1d`: an axis perpendicular to the direction, from its smallest component.
    let ax = h.f32_at(at(0x12c)).abs();
    h.put_f32(at(0x38), ax);
    let ay = h.f32_at(at(0x130)).abs();
    h.put_f32(at(0x18), ay);
    let az = h.f32_at(at(0x134)).abs();
    h.put_f32(at(0x5c), az);
    r.x0 = az;
    if ay >= ax && az >= ax {
        r.x0 = h.f32_at(at(0x134));
        r.x1 = r.x7 - h.f32_at(at(0x130));
        r.x3 = r.x7;
    } else {
        // `comiss xmm0, [18]`: the third against the second.
        let lower = !(az >= ay);
        r.x0 = r.x7;
        if lower {
            r.x3 = h.f32_at(at(0x130));
            r.x0 -= h.f32_at(at(0x12c));
            r.x1 = r.x7;
        } else {
            r.x1 = h.f32_at(at(0x12c));
            r.x3 = r.x7;
            r.x3 -= h.f32_at(at(0x134));
        }
    }
    let mut fp = Fpu::new();
    h.put_f32(at(0x138), r.x3);
    fp.ld(h.read_u32(at(0x138)));
    fp.op_mem(arith_op::MUL, h.read_u32(at(0x138)));
    h.put_f32(at(0x140), r.x1);
    fp.ld(h.read_u32(at(0x140)));
    h.put_f32(at(0x13c), r.x0);
    fp.op_mem(arith_op::MUL, h.read_u32(at(0x140)));
    fp.faddp();
    fp.ld(h.read_u32(at(0x13c)));
    fp.op_mem(arith_op::MUL, h.read_u32(at(0x13c)));
    fp.faddp();
    fp.sqrt();
    h.write_u32(at(0x18), fp.store(false));
    fp.abs();
    fp.ld(h.read_u32(call::SMALL));
    // `fcomip st, st(1); fstp st(0); ja`: the smallest length that counts is above this one.
    let tiny = fp.above();
    fp.drop_top();
    if !tiny {
        r.x2 = h.f32_at(ONE);
        r.x2 /= h.f32_at(at(0x18));
        r.x4 = r.x2;
        r.x4 *= r.x3;
        r.x0 *= r.x2;
        r.x1 *= r.x2;
        h.put_f32(at(0x138), r.x4);
        h.put_f32(at(0x13c), r.x0);
        h.put_f32(at(0x140), r.x1);
    }

    // `105044`: the pattern turns the direction about the axis.
    let count = h.read_u32(at(0x20));
    let scale = f32::from_bits(h.read_u32(rec.wrapping_add(0x6c)));
    let mode = h.read_u16(rec.wrapping_add(0x68));
    let index = h.read_u32(at(0x14));
    // The barrel's pattern steps by its own projectile, the fan by the ray within it.
    let fan = fan::of(h, tag);
    let rays = fan.map_or(1, |f| f.count());
    spread::rotate(h, at(0x12c), at(0x138), index / rays, mode, scale, (count / rays) as u8);
    if let Some(f) = fan {
        fan::turn_at(h, at(0x12c), &f, index % rays);
    }

    // `10506b`: the velocity.
    r.x0 = h.f32_at(at(0x8c)); // 0010506b movss xmm0,[esp+8Ch]
    r.x3 = h.f32_at(at(0x130)); // 00105074 movss xmm3,[esp+130h]
    r.x4 = h.f32_at(at(0x134)); // 0010507d movss xmm4,[esp+134h]
    // TODO mov al,[esp+27h]
    // TODO test al,al
    r.x1 = h.f32_at(at(0x12c)); // 0010508c movss xmm1,[esp+12Ch]
    r.x2 = r.x3; // 00105095 movaps xmm2,xmm3
    r.x5 = r.x4; // 00105098 movaps xmm5,xmm4
    r.x1 *= r.x0; // 0010509b mulss xmm1,xmm0
    r.x2 *= r.x0; // 0010509f mulss xmm2,xmm0
    r.x5 *= r.x0; // 001050a3 mulss xmm5,xmm0
    h.put_f32(at(0x144), r.x1); // 001050a7 movss [esp+144h],xmm1
    h.put_f32(at(0x148), r.x2); // 001050b0 movss [esp+148h],xmm2
    h.put_f32(at(0x14c), r.x5); // 001050b9 movss [esp+14Ch],xmm5
    if h.read_u8(at(0x27)) != 0 {
        r.x6 = h.f32_at(at(0x12c)); // 001050c8 movss xmm6,[esp+12Ch]
        r.x2 = h.f32_at(at(0xf4)); // 001050d1 movss xmm2,[esp+0F4h]
        r.x1 = r.x2; // 001050da movaps xmm1,xmm2
        r.x1 *= r.x4; // 001050dd mulss xmm1,xmm4
        r.x0 = r.x6; // 001050e1 movaps xmm0,xmm6
        r.x0 *= h.f32_at(at(0xec)); // 001050e4 mulss xmm0,[esp+0ECh]
        r.x0 += r.x1; // 001050ed addss xmm0,xmm1
        r.x1 = h.f32_at(at(0xf0)); // 001050f1 movss xmm1,[esp+0F0h]
        r.x5 = r.x1; // 001050fa movaps xmm5,xmm1
        r.x5 *= r.x3; // 001050fd mulss xmm5,xmm3
        r.x0 += r.x5; // 00105101 addss xmm0,xmm5
        r.x5 = r.x0; // 00105105 movaps xmm5,xmm0
        r.x5 *= r.x6; // 00105108 mulss xmm5,xmm6
        r.x6 = r.x3; // 0010510c movaps xmm6,xmm3
        r.x6 *= r.x0; // 0010510f mulss xmm6,xmm0
        r.x7 = r.x4; // 00105113 movaps xmm7,xmm4
        r.x7 *= r.x0; // 00105116 mulss xmm7,xmm0
        r.x0 = h.f32_at(at(0xec)); // 0010511a movss xmm0,[esp+0ECh]
        r.x2 -= r.x7; // 00105123 subss xmm2,xmm7
        r.x2 += h.f32_at(at(0x14c)); // 00105127 addss xmm2,[esp+14Ch]
        r.x7 = 0.0; // 00105130 xorps xmm7,xmm7
        r.x0 -= r.x5; // 00105133 subss xmm0,xmm5
        r.x0 += h.f32_at(at(0x144)); // 00105137 addss xmm0,[esp+144h]
        r.x1 -= r.x6; // 00105140 subss xmm1,xmm6
        r.x1 += h.f32_at(at(0x148)); // 00105144 addss xmm1,[esp+148h]
        h.put_f32(at(0x14c), r.x2); // 0010514d movss [esp+14Ch],xmm2
        r.x5 = r.x2; // 00105156 movaps xmm5,xmm2
        h.put_f32(at(0x148), r.x1); // 00105159 movss [esp+148h],xmm1
        r.x2 = r.x1; // 00105162 movaps xmm2,xmm1
        h.put_f32(at(0x144), r.x0); // 00105165 movss [esp+144h],xmm0
        r.x1 = r.x0; // 0010516e movaps xmm1,xmm0
    }
    r.x0 = h.f32_at(at(0x64));
    if r.x0 > r.x7 {
        let def = h.definition(h.read_u32(rec.wrapping_add(0x90)));
        r.x6 = h.f32_at(def.wrapping_add(0x17c));
        if r.x6 > r.x0 {
            r.x0 -= r.x6; // 001051a1 subss xmm0,xmm6
            r.x6 = r.x0; // 001051a5 movaps xmm6,xmm0
            r.x6 *= h.f32_at(at(0x12c)); // 001051a8 mulss xmm6,[esp+12Ch]
            r.x3 *= r.x0; // 001051b1 mulss xmm3,xmm0
            r.x4 *= r.x0; // 001051b5 mulss xmm4,xmm0
            r.x6 += r.x1; // 001051b9 addss xmm6,xmm1
            r.x3 += r.x2; // 001051bd addss xmm3,xmm2
            r.x4 += r.x5; // 001051c1 addss xmm4,xmm5
            h.put_f32(at(0x144), r.x6); // 001051c5 movss [esp+144h],xmm6
            h.put_f32(at(0x148), r.x3); // 001051ce movss [esp+148h],xmm3
            h.put_f32(at(0x14c), r.x4); // 001051d7 movss [esp+14Ch],xmm4
        }
    }

    // `1051e0`: the object.
    if h.read_u8(at(0x25)) == 0 {
        trace(weapon, || format!("projectile {tag:#x}: the mode makes no object for this barrel"));
        return;
    }
    let handle = h.call("barrel fire create b7b40", GuestCall::new(call::OBJECT_CREATE).args([at(0x104)])).await.eax;
    h.write_u32(at(0x5c), handle);
    if handle == NONE {
        trace(weapon, || format!("projectile {tag:#x}: object creation (b7b40) refused"));
        return;
    }
    trace(weapon, || format!("projectile {handle:#x} of {tag:#x} created"));
    let nb = h.body(Datum(handle));
    let shot_word = h.read_u16(at(0x98));
    r.x1 = h.f32_at(rec.wrapping_add(0x64));
    r.x0 = h.f32_at(at(0x58));
    r.x2 = h.f32_at(ONE);
    r.x1 *= r.x0;
    r.x2 -= r.x0;
    r.x0 = h.f32_at(at(0x64));
    r.x1 += r.x2;
    h.put_f32(nb.wrapping_add(0x188), r.x1);
    h.write_u16(nb.wrapping_add(0x1a8), shot_word);
    if r.x0 > h.f32_at(ZERO) {
        let f = h.read_u32(nb.wrapping_add(0x12c));
        h.write_u32(nb.wrapping_add(0x12c), f | 0x100);
    }
    let target = h.read_u32(at(0x40));
    h.write_u32(nb.wrapping_add(0x144), target);
    let node = h.read_u32(at(0x44));
    h.write_u32(nb.wrapping_add(0x148), node);
    if h.read_u8(at(0x12)) == 0 {
        let f = h.read_u32(nb.wrapping_add(0x12c));
        h.write_u32(nb.wrapping_add(0x12c), f & !2);
    }
    if h.read_u8(at(0x13)) != 0 {
        h.call("barrel fire notify a7870", GuestCall::new(call::OBJECT_ENROLL).args([handle])).await;
    }
    let source = h.read_u32(wb);
    h.write_u32(nb.wrapping_add(0x1a4), source);
    // The call pushes its return address.
    shots::barrel_projectile(h, handle, s.wrapping_sub(4)).await;

    // `1052ca`: a projectile that keeps the shot's seat link follows the node's point.
    if h.read_u8(at(0x11)) == 0 || h.read_u16(rec.wrapping_add(0x34)) != 2 {
        return;
    }
    let f = h.read_u32(nb.wrapping_add(0x12c));
    if (f >> 11) & 1 == 0 {
        return;
    }
    let def = h.definition(h.read_u32(nb));
    if (h.read_u32(def.wrapping_add(0xbc)) >> 5) & 1 == 0 || (f >> 13) & 1 == 0 {
        return;
    }
    let link = h.read_u32(nb.wrapping_add(0x150));
    if h.read_u32(h.body(Datum(link)).wrapping_add(0xd4)) == NONE {
        return;
    }
    h.write_u32(at(0x18), 0);
    let nodes = h.call("barrel fire nodes b8c00", GuestCall::new(call::NODE_TABLE).eax(link).args([at(0x18)])).await.eax;
    let bx = h.read_u16(nb.wrapping_add(0x154));
    h.write_u32(at(0x38), nodes);
    if (bx as i16) < 0 {
        return;
    }
    let index = i32::from(bx as i16);
    if index >= h.read_u32(at(0x18)) as i32 {
        return;
    }
    h.call("barrel fire position b9dd0", GuestCall::new(addr::WORLD_POSITION).eax(handle).esi(at(0x25c))).await;
    let matrix = nodes.wrapping_add((index as u32).wrapping_mul(0x34));
    h.call("barrel fire matrix 141590", GuestCall::new(call::NODE_MATRIX).eax(at(0x274)).ecx(matrix)).await;
    let c = GuestCall::new(call::NODE_POINT).eax(at(0x25c)).edx(at(0xf8)).args([at(0x274)]);
    h.call("barrel fire point 142570", c).await;
    // `bx` over the high half the register held, which is the node word's dword at `+44`.
    let high = h.read_u32(at(0x44)) & 0xffff_0000;
    h.write_u32(at(0x9c), high | u32::from(bx));
    h.write_u32(at(0x94), link);
}

#[cfg(test)]
mod trace_tests {
    use super::trace;

    #[test]
    fn a_launch_row_reaches_the_capture_under_the_weapon() {
        const WHO: u32 = 0x7e57_0a01;
        crate::steps::trace_begin();
        trace(WHO, || "projectile 0x1 of 0x2 created".into());
        let rows: Vec<_> = crate::steps::trace_take().into_iter().filter(|t| t.object == WHO).collect();
        crate::steps::trace_end();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].source, "weapon");
        assert!(rows[0].what.contains("created"));
    }
}
