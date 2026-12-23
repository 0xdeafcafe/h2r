//! `1053e2..10554e`: the shot's damage record (docs/engine/sim-bridge/
//! lifted-to-rust-map.md, "Weapon fire"). Outside the campaign mode 4, and
//! when the barrel record names a damage effect, a [`DamageRecord`] of
//! `0x22` dwords at [`super::DAMAGE`] in the frame is built from the shot
//! (the effect, the point and direction, the unit, the record's reporting
//! type), and `ba300`, `d66d0` and `d6c80` apply it.

use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::WeapBarrels;

use super::{DAMAGE, Frame, call, words};
use crate::callout::Callout;
use crate::damage::guest::IMAGE_ONE;
use crate::fields::Fields;
use crate::weapon_fire::NONE;

guest_layout::layout! {
    /// The damage record `d66d0` and `d6c80` take, in the frame.
    pub struct DamageRecord: 0x88 {
        /// The damage effect tag.
        EFFECT effect @ 0x00: u32,
        /// Flag bits; the shot sets bit 3.
        FLAGS flags @ 0x04: u32,
        /// The block `d66d0` fills from the unit: two handles and a word,
        /// none here.
        SOURCE source @ 0x08: [u32; 2],
        SOURCE_WORD source_word @ 0x10: u16,
        /// A handle, none here.
        CAUSE cause @ 0x14: u32,
        /// The unit that fired.
        UNIT unit @ 0x18: u32,
        /// The location `ba300` initialises: a handle and a word, none
        /// here, and the word at [`call::DAMAGE_WORD`].
        LOCATION location @ 0x1c: u32,
        LOCATION_INDEX location_index @ 0x20: u16,
        LOCATION_WORD location_word @ 0x22: u16,
        /// The shot's point, twice.
        ORIGIN origin @ 0x24: [f32; 3],
        POINT point @ 0x30: [f32; 3],
        /// One in each lane.
        SCALE scale @ 0x54: [f32; 3],
        /// The shot's direction.
        DIRECTION direction @ 0x6c: [f32; 3],
        /// The word at [`call::NO_SURFACE`], and none.
        SURFACE surface @ 0x7c: u16,
        SURFACE_INDEX surface_index @ 0x7e: u16,
        /// The barrel record's damage reporting type, six bits.
        REPORTING reporting @ 0x84: u8,
    }
}

/// The damage record, after the projectiles of one marker.
pub async fn run<H: Callout>(h: &mut H, s: u32, weapon: u32) {
    if h.mode() == 4 {
        return;
    }
    let rec = h.field(s, Frame::RECORD);
    let effect = h.field(rec, WeapBarrels::DAMAGE_EFFECT);
    if effect.is_none() {
        return;
    }
    let d = s.wrapping_add(DAMAGE);
    let one = h.f32_at(IMAGE_ONE);
    // `rep stosd`: `0x22` dwords.
    for k in 0..DamageRecord::SIZE / 4 {
        h.write_u32(d.wrapping_add(4 * k), 0);
    }
    let surface = h.read_u16(call::NO_SURFACE);
    let [px, py, pz] = h.field(s, words(Frame::POINT));
    let [dx, dy, dz] = h.field(s, words(Frame::DIRECTION));
    let (origin, point, direction) = (words(DamageRecord::ORIGIN), words(DamageRecord::POINT), words(DamageRecord::DIRECTION));
    h.set_field(d, DamageRecord::SURFACE, surface);
    h.set_element(d, origin, 2, pz);
    h.set_element(d, point, 2, pz);
    h.set_element(d, origin, 1, py);
    h.set_element(d, point, 1, py);
    h.set_field(d, DamageRecord::EFFECT, effect.0);
    let word = h.read_u16(call::DAMAGE_WORD);
    h.set_element(d, direction, 0, dx);
    h.set_element(d, direction, 1, dy);
    h.set_field(d, DamageRecord::LOCATION_WORD, word);
    let reporting = h.field(rec, WeapBarrels::DAMAGE_EFFECT_REPORTING_TYPE) & 0x3f;
    let flags = h.field(d, DamageRecord::FLAGS) | 8;
    h.set_field(d, DamageRecord::FLAGS, flags);
    let unit = h.field(s, Frame::UNIT);
    h.set_element(d, origin, 0, px);
    h.set_element(d, point, 0, px);
    h.set_field(d, DamageRecord::REPORTING, reporting);
    h.set_element(d, DamageRecord::SOURCE, 1, NONE);
    h.set_element(d, DamageRecord::SOURCE, 0, NONE);
    h.set_field(d, DamageRecord::SOURCE_WORD, 0xffff);
    h.set_field(d, DamageRecord::CAUSE, NONE);
    h.set_field(d, DamageRecord::LOCATION, NONE);
    h.set_field(d, DamageRecord::LOCATION_INDEX, 0xffff);
    let scale = DamageRecord::SCALE.at(d);
    h.put_f32(scale.wrapping_add(4), one);
    h.put_f32(scale.wrapping_add(8), one);
    h.set_field(d, DamageRecord::SURFACE_INDEX, 0xffff);
    h.put_f32(scale, one);
    h.set_element(d, direction, 2, dz);
    h.set_field(d, DamageRecord::UNIT, unit);
    let location = DamageRecord::LOCATION.at(d);
    let c = GuestCall::new(call::LOCATION_INIT).eax(location).ecx(weapon).edx(dz).esi(NONE).edi(unit);
    h.call("barrel fire location ba300", c).await;
    if unit != NONE {
        let source = DamageRecord::SOURCE.at(d);
        let c = GuestCall::new(call::DAMAGE_PREPARE).edi(unit).esi(NONE).args([unit, source]);
        h.call("barrel fire damage prepare d66d0", c).await;
    }
    let c = GuestCall::new(call::DAMAGE_APPLY).edi(unit).esi(NONE).args([d, unit]);
    h.call("barrel fire damage apply d6c80", c).await;
}
