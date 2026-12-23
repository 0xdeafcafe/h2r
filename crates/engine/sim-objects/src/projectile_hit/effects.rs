//! `faa60`'s last region (`fb756`..`fbd00`): the effects of the hit and its
//! end.
//!
//! The [`EffectSpawn`] descriptor at [`PACKET_AT`] is what
//! [`callee::SPAWN`] spawns from: its flags (bit 0 the object hit is named,
//! bit 2 the effect is the material's), the effect, the object hit and
//! its node, the damage owner, the chain point record
//! ([`callee::CHAIN_POINT`]) and the intensity. The effect and sound
//! arrays ([`Frame::EFFECTS`], [`Frame::SOUNDS`]) are
//! [`callee::EFFECT_SET`]'s.
//!
//! | Step | Does |
//! |---|---|
//! | [`effects`] | the frame's flags, the direction made unit ([`callee::FACE`]) and its chain point, the intensity and lift clamped to `0..=1`, the descriptor cleared and filled |
//! | spawns | when the dot is over [`global::DOT_LIMIT`]: each effect of the effect array, the definition's impact effect when the material is known, each sound of the sound array; then the notice ([`callee::NOTICE`]) |
//! | at rest | the definition's detonation-started effect when the projectile's flags (bit 5 clear; bit 4, or the word 3) say so |
//! | [`end`] | the second jump table: the projectile's state raised to 1 or 2, or [`callee::CLOSE`], or nothing |

use guest_layout::Off;
use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::Proj;

use super::{
    CHAIN_POINT_AT, CollisionRecord, EffectSpawn, Frame, Hit, NONE, PACKET_AT, SOUND_AT, SOUND_PLAY_AT, SoundPlacement,
    SoundPlay, callee, clamp, global,
};
use crate::callout::{Callout, bit};
use crate::damage::guest::ONE;
use crate::fields::Fields;
use crate::object_core::ObjectCore;
use crate::projectile_part::ProjectilePart;

/// The frame's flags, the direction and the intensity, then the effects.
pub async fn effects<H: Callout>(h: &mut H, c: &Hit) {
    let (frame, projectile) = (c.frame, c.projectile());
    // The direction copied: x, z, y.
    let direction = Frame::DIRECTION.at(frame);
    let copy = Frame::COPY.at(frame);
    let (x, y, z) = (h.read_u32(direction), h.read_u32(direction.wrapping_add(4)), h.read_u32(direction.wrapping_add(8)));
    h.write_u32(copy, x);
    h.write_u32(copy.wrapping_add(8), z);
    h.write_u32(copy.wrapping_add(4), y);

    let replica = h.mode() == 4 && h.field(c.me, ObjectCore::ENTITY) != NONE;
    let word = h.field(frame, Frame::RESPONSE) as u16;
    h.set_field(frame, Frame::NOT_REPLICA, u8::from(!replica));
    h.set_field(frame, Frame::WORD_IS_0, u8::from(word == 0));
    h.set_field(frame, Frame::WORD_IS_3, u8::from(word == 3));
    let flags = h.field(projectile, ProjectilePart::FLAGS);
    h.set_field(frame, Frame::AT_REST, u8::from(!bit(flags, 5) && (bit(flags, 4) || word == 3)));

    // `fb7dd`: `ecx` is the fallback vector `1201a0` copies when the direction is too short.
    let fallback = h.read_u32(global::DOWN_VECTOR);
    h.call("projectile face 1201a0", GuestCall::new(callee::FACE).eax(copy).ecx(fallback)).await;
    let point = c.at(CHAIN_POINT_AT);
    let call = GuestCall::new(callee::CHAIN_POINT)
        .eax(point)
        .ecx(CollisionRecord::POSITION.at(c.record))
        .edx(copy)
        .args([CollisionRecord::NORMAL.at(c.record)]);
    h.call("projectile chain point 1763a0", call).await;
    for at in [Frame::INTENSITY, Frame::LIFT] {
        let v = h.field(frame, at);
        h.set_field(frame, at, clamp(v, 0.0, 1.0));
    }

    // The descriptor.
    let desc = c.at(PACKET_AT);
    for i in 0..EffectSpawn::SIZE / 4 {
        h.write_u32(desc.wrapping_add(4 * i), 0);
    }
    for f in [EffectSpawn::EFFECT, EffectSpawn::OBJECT, EffectSpawn::OWNER_OBJECT, EffectSpawn::OWNER_PLAYER] {
        h.set_field(desc, f, NONE);
    }
    h.set_field(desc, EffectSpawn::NODE, 0xffff);
    h.set_field(desc, EffectSpawn::OWNER_TEAM, 0xffff);
    h.set_field(desc, EffectSpawn::COLOUR_A, 0xff80_8080);
    h.set_field(desc, EffectSpawn::COLOUR_B, 0xff80_8080);
    h.set_field(desc, EffectSpawn::CLEARED_34, 0);
    h.set_field(desc, EffectSpawn::CLEARED_38, 0);
    h.set_field(desc, EffectSpawn::CLEARED_3C, 0);
    h.set_field(desc, EffectSpawn::CLEARED_30, 0);
    h.set_field(desc, EffectSpawn::POINTS, point);
    let (intensity, lift) = (h.read_u32(Frame::INTENSITY.at(frame)), h.read_u32(Frame::LIFT.at(frame)));
    h.set_field(desc, EffectSpawn::INTENSITY, intensity);
    h.set_field(desc, EffectSpawn::LIFT, lift);
    h.set_field(desc, EffectSpawn::POINT_COUNT, 6);
    h.set_field(desc, EffectSpawn::RECORD, c.record);

    // In mode 4, a replica hit with the word 0 or 3 spawns nothing here.
    let quiet = h.mode() == 4
        && h.field(frame, Frame::NOT_REPLICA) == 0
        && (h.field(frame, Frame::WORD_IS_0) != 0 || h.field(frame, Frame::WORD_IS_3) != 0);
    if !quiet {
        // At fbc1c ebx is either the body from faa8d or the final
        // sound-loop index from fbb26, depending on the branch at fb90f.
        let mut notice_ebx = c.me;
        if h.field(frame, Frame::DOT) > h.f32_at(global::DOT_LIMIT) {
            let mut spawned = spawns(h, c).await;
            spawned |= sounds(h, c).await;
            notice_ebx = 3;
            let at_rest = h.field(frame, Frame::AT_REST) != 0;
            if (at_rest || spawned) && h.mode() != 4 && h.field(c.me, ObjectCore::ENTITY) != NONE {
                let (a, b) = (h.field(frame, Frame::WORD_IS_0) != 0, h.field(frame, Frame::WORD_IS_3) != 0);
                if a || b {
                    let angle = h.read_u32(Frame::ANGLE.at(frame));
                    let intensity = h.read_u32(Frame::INTENSITY.at(frame));
                    let lift = h.read_u32(Frame::LIFT.at(frame));
                    let call = GuestCall::new(callee::NOTICE).eax(c.object).edx(c.record).esi(copy).args([angle, intensity, lift]);
                    h.call("projectile notice a85c0", call).await;
                }
            }
        }
        let flags = h.field(projectile, ProjectilePart::FLAGS);
        if !bit(flags, 5) && (bit(flags, 4) || h.field(frame, Frame::RESPONSE) as u16 == 3) {
            let started = h.field(c.def, Proj::DETONATION_STARTED).0;
            emit(h, c, started, notice_ebx, |f| f | 4).await;
        }
    }
    end(h, c).await;
}

/// One descriptor spawned ([`callee::SPAWN`]): the effect, the body's
/// damage owner and, for an object hit, the object and its node; `flags`
/// makes the descriptor's flags from what they were.
async fn emit<H: Callout>(h: &mut H, c: &Hit, effect: u32, ebx: u32, flags: impl Fn(u32) -> u32) {
    let desc = c.at(PACKET_AT);
    let owner_player = h.field(c.me, ObjectCore::DAMAGE_OWNER_PLAYER).0;
    let owner_object = h.field(c.me, ObjectCore::DAMAGE_OWNER_OBJECT).0;
    let owner_team = h.field(c.me, ObjectCore::DAMAGE_OWNER_TEAM) as u16;
    h.set_field(desc, EffectSpawn::EFFECT, effect);
    h.set_field(desc, EffectSpawn::OWNER_OBJECT, owner_object);
    let before = h.field(desc, EffectSpawn::FLAGS);
    h.set_field(desc, EffectSpawn::OWNER_TEAM, owner_team);
    let mut f = flags(before);
    h.set_field(desc, EffectSpawn::OWNER_PLAYER, owner_player);
    h.set_field(desc, EffectSpawn::FLAGS, f);
    if h.field(c.record, CollisionRecord::KIND) == 4 {
        f |= 1;
        let (node, who) = (h.field(c.record, CollisionRecord::NODE), h.field(c.record, CollisionRecord::OBJECT));
        h.set_field(desc, EffectSpawn::FLAGS, f);
        h.set_field(desc, EffectSpawn::OBJECT, who);
        h.set_field(desc, EffectSpawn::NODE, node);
    }
    h.call("projectile spawn 175fa0", GuestCall::new(callee::SPAWN).ebx(ebx).args([desc])).await;
}

/// `fb902`..`fba20`: each effect of the effect array, then the
/// definition's impact effect when the material is not "none".
async fn spawns<H: Callout>(h: &mut H, c: &Hit) -> bool {
    let mut spawned = false;
    for i in 0..3 {
        let id = h.element(c.frame, Frame::EFFECTS, i);
        if id != NONE {
            emit(h, c, id, 1, |f| f & !4).await;
            spawned = true;
        }
    }
    let impact_effect = h.field(c.def, Proj::IMPACT_EFFECT).0;
    let material = h.field(c.frame, Frame::MATERIAL);
    if impact_effect != NONE && material != h.read_u16(global::NO_SURFACE) {
        emit(h, c, impact_effect, 1, |f| f | 4).await;
        spawned = true;
    }
    spawned
}

/// `fba20`..`fbb2f`: each sound of the sound array.
async fn sounds<H: Callout>(h: &mut H, c: &Hit) -> bool {
    let frame = c.frame;
    let placement = c.at(SOUND_AT);
    let play = c.at(SOUND_PLAY_AT);
    let mut played = false;
    for j in 0..3 {
        let sound = h.element(frame, Frame::SOUNDS, j);
        if sound == NONE {
            continue;
        }
        let position = CollisionRecord::POSITION.at(c.record);
        for i in 0..3 {
            let v = h.read_u32(position.wrapping_add(4 * i));
            h.write_u32(SoundPlacement::POSITION.at(placement).wrapping_add(4 * i), v);
        }
        let call = GuestCall::new(callee::SOUND_SCALE).eax(Frame::DIRECTION.at(frame));
        let scale = h.call("projectile sound scale 188dd0", call).await.eax;
        let one = h.read_u32(ONE);
        h.set_field(placement, SoundPlacement::SCALE, scale);
        let vector = h.read_u32(global::SOUND_VECTOR);
        for i in 0..3 {
            let v = h.read_u32(vector.wrapping_add(4 * i));
            h.write_u32(SoundPlacement::VECTOR.at(placement).wrapping_add(4 * i), v);
        }
        let location = CollisionRecord::LOCATION.at(c.record);
        let (loc_b, loc_a) = (h.read_u32(location.wrapping_add(4)), h.read_u32(location));
        let out = SoundPlacement::LOCATION.at(placement);
        h.write_u32(out.wrapping_add(4), loc_b);
        h.write_u32(out, loc_a);
        h.set_field(play, SoundPlay::BYTE_2, 0);
        h.set_field(play, SoundPlay::KIND, 0);
        let words: [u32; 9] = h.field(placement, Off::new(0));
        h.set_field(play, SoundPlay::PLACEMENT, words);
        h.set_field(play, SoundPlay::WORD_8, 0);
        h.set_field(play, SoundPlay::WORD_50, 0);
        h.set_field(play, SoundPlay::WORD_4C, 0);
        h.set_field(play, SoundPlay::WORD_54, 0);
        // After `push edx` the stores are `s - 4` based.
        h.set_field(play, SoundPlay::GAIN, one);
        h.set_field(play, SoundPlay::CLASS, 0x11);
        h.set_field(play, SoundPlay::WORD_48, NONE);
        h.set_field(play, SoundPlay::WORD_44, NONE);
        h.call("projectile sound play 189fe0", GuestCall::new(callee::SOUND_PLAY).eax(play).args([sound])).await;
        played = true;
    }
    played
}

/// `fbc21`..`fbd00`: the second jump table (`0xfbd20`), by the response
/// word.
///
/// | Word | Target | Does |
/// |---|---|---|
/// | 0 | `fbc6c` | the projectile's state is at least 1 |
/// | 1, 6 | `fbc36` | the projectile's state is at least 2 |
/// | 3 | `fbc9e` | outside mode 4, or for no replica, [`callee::CLOSE`] closes the hit (the object hit, or none, the node, the point and the record's location) |
/// | 2, 4, 5 | `fbcf6` | nothing |
async fn end<H: Callout>(h: &mut H, c: &Hit) {
    let index = i32::from(h.field(c.frame, Frame::RESPONSE) as u16 as i16);
    if index as u32 > 6 {
        return;
    }
    let projectile = c.projectile();
    let at_least = |h: &mut H, n: i16| {
        if h.field(projectile, ProjectilePart::STATE) < n {
            h.set_field(projectile, ProjectilePart::STATE, n);
        }
    };
    match index {
        0 => at_least(h, 1),
        1 | 6 => at_least(h, 2),
        3 => {
            if h.mode() == 4 && h.field(c.me, ObjectCore::ENTITY) != NONE {
                return;
            }
            let record = c.record;
            let who = if h.field(record, CollisionRecord::KIND) == 4 { h.field(record, CollisionRecord::OBJECT) } else { NONE };
            let node = u32::from(h.field(record, CollisionRecord::NODE));
            let call = GuestCall::new(callee::CLOSE).eax(c.object).args([who, node, c.position, CollisionRecord::LOCATION.at(record)]);
            h.call("projectile close fd560", call).await;
        }
        _ => {}
    }
}
