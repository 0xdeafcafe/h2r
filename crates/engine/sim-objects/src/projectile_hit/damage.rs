//! `faa60`'s damage regions: `fac29`..`fae83`, the stun mark and the packet
//! (or, in mode 4, the surface of the hit object's own definition), and
//! `fb192`..`fb2c1`, the second packet on a surface hit.
//!
//! The packet is `0x88` bytes at `s + 60` that `d6660` clears and names the
//! effect of (`+0`); its `+4` is its flags, `+54` the strength, `+7c` the
//! surface, `+7e` the object's type word and `+84` the definition's packet
//! byte. `d7b80` applies it; `188690` answers whether the surface it left at
//! `+7c` has a row.

// `!(a > b)` is retail's `comiss`/`jbe`: true for a NaN, which `a <= b` is not.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use guest_layout::entry::GuestCall;

use super::{Hit, NONE, addr, body, body_of, def, rec, slot};
use crate::callout::{Callout, bit};
use crate::damage::guest::GuestMem;

/// The `st(0)`-free copy of a vector, three dwords.
fn copy3<H: GuestMem + ?Sized>(h: &mut H, from: u32, to: u32) {
    for i in 0..3 {
        let v = h.read_u32(from.wrapping_add(4 * i));
        h.write_u32(to.wrapping_add(4 * i), v);
    }
}

/// `fac29`..`fae83`: in the campaign modes (4 and 5) with a count of one, an
/// object hit by a definition that asks for it is marked as stunned by the
/// body that hit it; then, for an object hit with an impact effect (`+14c`),
/// the packet. Mode 4 takes the surface from the hit object's definition
/// instead of applying a packet.
pub async fn damage<H: Callout>(h: &mut H, c: &Hit) {
    let l = |x: u32| c.l(x);
    let kind = h.read_u32(c.r(rec::KIND));
    let flags = h.read_u32(c.def + def::FLAGS);
    let mode = h.mode() as i8;
    if (4..=5).contains(&mode) && c.count == 1 {
        if kind != 4 {
            return;
        }
        if bit(flags, 5) && !bit(h.read_u32(c.me + body::FLAGS), 13) {
            let who = h.read_u32(c.r(rec::HANDLE));
            if who != NONE {
                let other = body_of(h, who);
                if h.read_u32(other + body::LINK_D4) != NONE {
                    h.write_u32(c.me + body::STUN, who);
                    let node = h.read_u16(c.r(rec::NODE));
                    h.write_u16(c.me + body::STUN_NODE, node);
                    let f = h.read_u32(c.me + body::FLAGS);
                    h.write_u32(c.me + body::FLAGS, f | 0x2000);
                }
            }
        }
    }

    if kind != 4 {
        return;
    }
    let effect = h.read_u32(c.def + def::IMPACT_EFFECT);
    if effect == NONE {
        return;
    }

    if h.mode() == 4 {
        // The hit object's definition names a block whose first element's
        // word is the surface; the lift is the object's own `+f0`.
        let who = h.read_u32(c.r(rec::HANDLE));
        if who == NONE {
            return;
        }
        let other = body_of(h, who);
        let power = h.f32_at(other + body::POWER);
        if !(power > 0.0) {
            return;
        }
        if bit(u32::from(h.read_u8(other + body::FLAGS_BYTE)), 2) {
            return;
        }
        if h.read_u32(c.me + body::MARKER_Y) == who {
            return;
        }
        let tag = h.read_u32(other);
        let od = h.definition(tag);
        let link = h.read_u32(od + def::LINK);
        if link == NONE {
            return;
        }
        let ld = h.definition(link);
        if (h.read_u32(ld + def::LINK_COUNT) as i32) <= 0 {
            return;
        }
        let data = h.read_u32(ld + def::LINK_DATA);
        let word = h.read_u16(data + def::LINK_WORD);
        h.write_u16(l(slot::SURFACE), word);
        h.put_f32(l(slot::LIFT), power);
        return;
    }

    h.write_u16(l(0xdc), 0xffff);
    h.call("projectile damage init d6660", GuestCall::new(addr::DAMAGE_INIT).edx(l(slot::PACKET)).args([effect])).await;
    // The packet's flags are at `+4`: `d6660` clears the packet and writes
    // the effect at `+0`.
    let first = h.read_u32(l(slot::PACKET + 4));
    let byte = h.read_u8(c.def + def::PACKET_BYTE);
    let word = h.read_u16(c.me + body::TYPE_WORD);
    let strength = h.read_u32(l(slot::STRENGTH));
    h.write_u32(l(slot::PACKET + 4), first | 8);
    h.write_u8(l(0xe4), byte & 0x3f);
    h.write_u32(l(0xb4), strength);
    h.write_u16(l(0xde), word);
    h.call("projectile marker triple bc190", GuestCall::new(addr::MARKER_TRIPLE).eax(c.object).ecx(l(slot::PACKET + 8))).await;
    point_and_aim(h, c).await;
    let (handle, node, part, marker) = (h.read_u32(c.r(rec::HANDLE)), h.read_u16(c.r(rec::NODE)), h.read_u16(c.r(rec::WORD_44)), h.read_u16(c.r(rec::WORD_5A)));
    h.call(
        "projectile damage instance d7b80",
        // fae3e..fae4e pushes the node and packet from ecx and eax.
        // esi still holds the incoming velocity pointer from faa79.
        GuestCall::new(addr::DAMAGE_INSTANCE)
            .eax(l(slot::PACKET))
            .ecx(u32::from(node))
            .esi(c.velocity)
            .args([l(slot::PACKET), handle, u32::from(node), u32::from(part), u32::from(marker), c.r(rec::NORMAL)]),
    )
    .await;
    let surface = h.read_u32(l(0xdc));
    let known = h.call("projectile surface of 188690", GuestCall::new(addr::SURFACE_OF).args([surface])).await.eax;
    if known != 0 {
        let w = h.read_u16(l(0xdc));
        h.write_u16(l(slot::SURFACE), w);
    }
    let lift = h.read_u32(l(0xd8));
    h.write_u32(l(slot::LIFT), lift);
}

/// The packet's point twice (`+84`, `+90`: the record's), the velocity (`+9c`)
/// and its normalisation (`30bf0`): shared by both packets.
async fn point_and_aim<H: Callout>(h: &mut H, c: &Hit) {
    let l = |x: u32| c.l(x);
    let p = c.r(rec::POSITION);
    copy3(h, p, l(0x90));
    copy3(h, p, l(0x84));
    let v = [h.read_u32(c.velocity), h.read_u32(c.velocity.wrapping_add(4)), h.read_u32(c.velocity.wrapping_add(8))];
    h.write_u32(l(0xa4), v[2]);
    h.write_u32(l(0x9c), v[0]);
    h.write_u32(l(0xa0), v[1]);
    h.call("projectile normalise 30bf0", GuestCall::new(addr::NORMALIZE).eax(l(0x9c))).await;
}

/// `fb192`..`fb2c1`: outside mode 4, a hit of a surface (kind 1 or 3) whose
/// record has bit 3 of its `+58` raises a second packet, applied to the
/// surface by `184060`.
pub async fn second<H: Callout>(h: &mut H, c: &Hit) {
    let l = |x: u32| c.l(x);
    if h.mode() == 4 {
        return;
    }
    let kind = h.read_u32(c.r(rec::KIND));
    if kind != 1 && kind != 3 {
        return;
    }
    if h.read_u8(c.r(rec::FLAGS)) & 8 == 0 {
        return;
    }
    let def = h.read_u32(l(slot::DEFINITION));
    let effect = h.read_u32(def + super::def::IMPACT_EFFECT);
    h.write_u16(l(0xdc), 0xffff);
    h.call("projectile damage init d6660", GuestCall::new(addr::DAMAGE_INIT).edx(l(slot::PACKET)).args([effect])).await;
    let flags = h.read_u32(l(slot::PACKET + 4));
    h.write_u32(l(slot::PACKET + 4), flags | 8);
    point_and_aim(h, c).await;
    let word = h.read_u16(c.r(rec::MATERIAL));
    let byte = h.read_u8(def + super::def::PACKET_BYTE);
    h.write_u8(l(0xe4), byte & 0x3f);
    h.write_u16(l(0xdc), word);
    let row = h.call("projectile surface row fd4c0", GuestCall::new(addr::SURFACE_ROW).args([def, u32::from(word)])).await.eax;
    let (w1c, w20) = (h.read_u32(c.r(rec::WORD_1C)), h.read_u32(c.r(rec::WORD_20)));
    let strength = h.read_u32(l(slot::STRENGTH));
    h.write_u32(l(0xe0), row);
    let type_word = h.read_u16(c.me + body::TYPE_WORD);
    h.write_u32(l(0x7c), w1c);
    let w50 = h.read_u32(c.r(rec::WORD_50));
    h.write_u16(l(0xde), type_word);
    let b59 = h.read_u8(c.r(rec::BYTE_59));
    h.write_u32(l(0x80), w20);
    let w3c = h.read_u32(c.r(rec::WORD_3C));
    h.write_u32(l(0xb4), strength);
    h.call(
        "projectile surface damage 184060",
        GuestCall::new(addr::SURFACE_DAMAGE).eax(w3c).args([u32::from(b59), l(slot::PACKET), w50]),
    )
    .await;
}
