//! `faa60`'s damage regions: `fac29`..`fae83`, the stun mark and the packet
//! (or, in mode 4, the material of the hit object's own model), and
//! `fb192`..`fb2c1`, the second packet on a surface hit.
//!
//! The packet is a [`DamagePacket`] at [`PACKET_AT`] that
//! [`callee::NEW_DAMAGE_PACKET`] clears and names the effect of; its scale
//! is the strength, its material the one the hit leaves, its kind the
//! projectile's packet kind and its reporting byte the definition's.
//! [`callee::DAMAGE_OBJECT`] applies it; [`callee::MATERIAL_KNOWN`]
//! answers whether the material it left has a response.

// `!(a > b)` is retail's `comiss`/`jbe`: true for a NaN, which `a <= b` is not.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::{Obje, Proj};

use super::{CollisionRecord, DamagePacket, Frame, Hit, NONE, PACKET_AT, PROJECTILE_FLAGS, body_of, callee};
use crate::callout::{Callout, bit};
use crate::damage::guest::GuestMem;
use crate::fields::Fields;
use crate::object_core::ObjectCore;
use crate::projectile_part::ProjectilePart;

/// The first material response row's material word, in the model's
/// block (`+0x60` count, `+0x64` the first row) at `+0xcc`.
mod model {
    pub const ROW_COUNT: u32 = 0x60;
    pub const ROWS: u32 = 0x64;
    pub const MATERIAL: u32 = 0xcc;
}

/// The `st(0)`-free copy of a vector, three dwords.
fn copy3<H: GuestMem + ?Sized>(h: &mut H, from: u32, to: u32) {
    for i in 0..3 {
        let v = h.read_u32(from.wrapping_add(4 * i));
        h.write_u32(to.wrapping_add(4 * i), v);
    }
}

/// `fac29`..`fae83`: in the campaign modes (4 and 5) with a count of one, an
/// object hit by a definition that asks for it is marked as stunned by the
/// body that hit it; then, for an object hit with an impact damage, the
/// packet. Mode 4 takes the material from the hit object's model instead
/// of applying a packet.
pub async fn damage<H: Callout>(h: &mut H, c: &Hit) {
    let (frame, record, projectile) = (c.frame, c.record, c.projectile());
    let kind = h.field(record, CollisionRecord::KIND);
    let flags = h.field(c.def, PROJECTILE_FLAGS);
    let mode = h.mode() as i8;
    if (4..=5).contains(&mode) && c.count == 1 {
        if kind != 4 {
            return;
        }
        if bit(flags, 5) && !bit(h.field(projectile, ProjectilePart::FLAGS), 13) {
            let who = h.field(record, CollisionRecord::OBJECT);
            if who != NONE {
                let other = body_of(h, who);
                if h.field(other, ObjectCore::ENTITY) != NONE {
                    h.set_field(projectile, ProjectilePart::STUN_OBJECT, who);
                    let node = h.field(record, CollisionRecord::NODE);
                    h.set_field(projectile, ProjectilePart::STUN_NODE, node);
                    let f = h.field(projectile, ProjectilePart::FLAGS);
                    h.set_field(projectile, ProjectilePart::FLAGS, f | 0x2000);
                }
            }
        }
    }

    if kind != 4 {
        return;
    }
    let effect = h.field(c.def, Proj::IMPACT_DAMAGE).0;
    if effect == NONE {
        return;
    }

    if h.mode() == 4 {
        // The hit object's model names a block whose first row's word is
        // the material; the lift is the object's own shield.
        let who = h.field(record, CollisionRecord::OBJECT);
        if who == NONE {
            return;
        }
        let other = body_of(h, who);
        let shield = h.field(other, ObjectCore::SHIELD);
        if !(shield > 0.0) {
            return;
        }
        // The damage flags' low byte, bit 2.
        if bit(u32::from(h.read_u8(ObjectCore::DAMAGE_FLAGS.at(other))), 2) {
            return;
        }
        if h.field(c.me, ObjectCore::DAMAGE_OWNER_OBJECT).0 == who {
            return;
        }
        let tag = h.field(other, ObjectCore::DEFINITION).0;
        let od = h.definition(tag);
        let model = h.field(od, Obje::MODEL).0;
        if model == NONE {
            return;
        }
        let md = h.definition(model);
        if (h.read_u32(md.wrapping_add(model::ROW_COUNT)) as i32) <= 0 {
            return;
        }
        let rows = h.read_u32(md.wrapping_add(model::ROWS));
        let word = h.read_u16(rows.wrapping_add(model::MATERIAL));
        h.set_field(frame, Frame::MATERIAL, word);
        h.set_field(frame, Frame::LIFT, shield);
        return;
    }

    let packet = c.at(PACKET_AT);
    h.set_field(packet, DamagePacket::MATERIAL, 0xffff);
    h.call("projectile damage init d6660", GuestCall::new(callee::NEW_DAMAGE_PACKET).edx(packet).args([effect])).await;
    // `d6660` clears the packet and writes the effect at `+0`.
    let first = h.field(packet, DamagePacket::FLAGS);
    let reporting = h.field(c.def, Proj::DAMAGE_REPORTING_TYPE);
    let packet_kind = h.field(projectile, ProjectilePart::PACKET_KIND);
    let strength = h.read_u32(Frame::STRENGTH.at(frame));
    h.set_field(packet, DamagePacket::FLAGS, first | 8);
    h.set_field(packet, DamagePacket::REPORTING, reporting & 0x3f);
    h.set_field(packet, DamagePacket::SCALE, strength);
    h.set_field(packet, DamagePacket::KIND, packet_kind);
    let owner = GuestCall::new(callee::COPY_DAMAGE_OWNER).eax(c.object).ecx(DamagePacket::OWNER.at(packet));
    h.call("projectile marker triple bc190", owner).await;
    point_and_aim(h, c).await;
    let (handle, node, part, marker) = (
        h.field(record, CollisionRecord::OBJECT),
        h.field(record, CollisionRecord::NODE),
        h.field(record, CollisionRecord::PART),
        h.field(record, CollisionRecord::MARKER),
    );
    let normal = CollisionRecord::NORMAL.at(record);
    h.call(
        "projectile damage instance d7b80",
        // fae3e..fae4e pushes the node and packet from ecx and eax.
        // esi still holds the incoming velocity pointer from faa79.
        GuestCall::new(callee::DAMAGE_OBJECT)
            .eax(packet)
            .ecx(u32::from(node))
            .esi(c.velocity)
            .args([packet, handle, u32::from(node), u32::from(part), u32::from(marker), normal]),
    )
    .await;
    let material = h.read_u32(DamagePacket::MATERIAL.at(packet));
    let known = h.call("projectile surface of 188690", GuestCall::new(callee::MATERIAL_KNOWN).args([material])).await.eax;
    if known != 0 {
        let w = h.field(packet, DamagePacket::MATERIAL);
        h.set_field(frame, Frame::MATERIAL, w);
    }
    let lift = h.read_u32(DamagePacket::LIFT.at(packet));
    h.write_u32(Frame::LIFT.at(frame), lift);
}

/// The packet's origin and position (the record's point), its direction
/// (the velocity) made unit by [`callee::NORMALIZE`]: shared by both
/// packets.
async fn point_and_aim<H: Callout>(h: &mut H, c: &Hit) {
    let packet = c.at(PACKET_AT);
    let p = CollisionRecord::POSITION.at(c.record);
    copy3(h, p, DamagePacket::POSITION.at(packet));
    copy3(h, p, DamagePacket::ORIGIN.at(packet));
    let v = [h.read_u32(c.velocity), h.read_u32(c.velocity.wrapping_add(4)), h.read_u32(c.velocity.wrapping_add(8))];
    let direction = DamagePacket::DIRECTION.at(packet);
    h.write_u32(direction.wrapping_add(8), v[2]);
    h.write_u32(direction, v[0]);
    h.write_u32(direction.wrapping_add(4), v[1]);
    h.call("projectile normalise 30bf0", GuestCall::new(callee::NORMALIZE).eax(direction)).await;
}

/// `fb192`..`fb2c1`: outside mode 4, a hit of a surface (kind 1 or 3) whose
/// record has flags bit 3 raises a second packet, applied to the surface
/// by [`callee::SURFACE_DAMAGE`].
pub async fn second<H: Callout>(h: &mut H, c: &Hit) {
    let (frame, record) = (c.frame, c.record);
    if h.mode() == 4 {
        return;
    }
    let kind = h.field(record, CollisionRecord::KIND);
    if kind != 1 && kind != 3 {
        return;
    }
    if h.field(record, CollisionRecord::FLAGS) & 8 == 0 {
        return;
    }
    let def = h.field(frame, Frame::DEFINITION);
    let effect = h.field(def, Proj::IMPACT_DAMAGE).0;
    let packet = c.at(PACKET_AT);
    h.set_field(packet, DamagePacket::MATERIAL, 0xffff);
    h.call("projectile damage init d6660", GuestCall::new(callee::NEW_DAMAGE_PACKET).edx(packet).args([effect])).await;
    let flags = h.field(packet, DamagePacket::FLAGS);
    h.set_field(packet, DamagePacket::FLAGS, flags | 8);
    point_and_aim(h, c).await;
    let material = h.field(record, CollisionRecord::MATERIAL);
    let reporting = h.field(def, Proj::DAMAGE_REPORTING_TYPE);
    h.set_field(packet, DamagePacket::REPORTING, reporting & 0x3f);
    h.set_field(packet, DamagePacket::MATERIAL, material);
    let row = GuestCall::new(callee::MATERIAL_RESPONSE).args([def, u32::from(material)]);
    let row = h.call("projectile surface row fd4c0", row).await.eax;
    let [loc_a, loc_b] = h.field(record, CollisionRecord::LOCATION);
    let strength = h.read_u32(Frame::STRENGTH.at(frame));
    h.set_field(packet, DamagePacket::ROW, row);
    let packet_kind = h.field(c.projectile(), ProjectilePart::PACKET_KIND);
    let location = DamagePacket::LOCATION.at(packet);
    h.write_u32(location, loc_a);
    let surface_index = h.field(record, CollisionRecord::SURFACE_INDEX);
    h.set_field(packet, DamagePacket::KIND, packet_kind);
    let surface_byte = h.field(record, CollisionRecord::SURFACE_BYTE);
    h.write_u32(location.wrapping_add(4), loc_b);
    let surface = h.field(record, CollisionRecord::SURFACE);
    h.set_field(packet, DamagePacket::SCALE, strength);
    let call = GuestCall::new(callee::SURFACE_DAMAGE).eax(surface).args([u32::from(surface_byte), packet, surface_index]);
    h.call("projectile surface damage 184060", call).await;
}
