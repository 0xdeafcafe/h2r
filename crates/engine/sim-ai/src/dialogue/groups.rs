//! The speaker searches over the subject's groups: the units seated with it in its vehicle
//! (`20ea60`), the actors of the joint behaviour it is in (`20ec80`) and the actors of its clump
//! (`20eeb0`).
//!
//! Each search asks each member it walks for the event's line, in the walk's order
//! ([`Best::consider`]), and keeps the one whose weight times its player weighting is the
//! highest, the first of equals. All three end the same way: they write the kept speaker's found
//! word, vocalization (the low word only), weight and player weighting through the search's
//! pointers, none, `0xffff`, 0 and 0 when they keep no one, and return the speaker.
//!
//! | Address | Port | Members |
//! |---|---|---|
//! | `20ea60` | [`dialogue_find_speaker_vehicle`] | the occupants of every seat of the outermost vehicle the subject sits in |
//! | `20ec80` | [`dialogue_find_speaker_joint`] | the joined actors of the joint the subject's top joint behaviour layer runs |
//! | `20eeb0` | [`dialogue_find_speaker_clump`] | the actors of the subject's clump, the subject's own among them |
//!
//! The vehicle search lists the seats (`c8a40`, which `c8b80` wraps) and finds each one's occupant
//! (`c8f60`) in Rust ([`crate::seats`]).

use sim_world::Handle;

use super::facts::actor_is_leader;
use super::selection::{Best, Line};
use super::{NONE, SpeakerSearch, body, outermost_vehicle, seated_vehicle};
use crate::cx::AiCx;
use crate::l2;
use crate::seats::{seat_occupant, unit_seats};
use crate::x;

/// The unit's team word, in its body.
const UNIT_TEAM: u32 = 0x138;

/// `[0x46eeb8 + id * 4]`: the descriptor of behaviour `id`. Its word `+2` is the behaviour's
/// type and its byte `+0x3c` is set for a behaviour that runs a joint.
const BEHAVIOURS: u32 = 0x0046_eeb8;
const DESCRIPTOR_TYPE: u32 = 0x2;
const DESCRIPTOR_JOINT: u32 = 0x3c;
/// The descriptor types whose joint byte counts.
const SELECTOR: u16 = 1;
const ACTION: u16 = 2;
/// The joint a behaviour layer runs: a handle at `+0x10` of the layer.
const LAYER_JOINT: usize = 0x10;

/// The joint's member entries: 10 of 12 bytes from `+4`, each an actor and its state word.
const JOINT_MEMBERS: usize = 10;
const MEMBER_BYTES: usize = 12;
const MEMBER_ACTOR: usize = 0x4;
const MEMBER_STATE: usize = 0x8;
/// The state word of a member that has joined.
const JOINED: u16 = 3;

/// `20ea60` (`dialogue_find_speaker_vehicle`): the best speaker among the occupants of the seats
/// of the outermost vehicle the seated subject rides in. An occupant speaks when it is not the
/// subject or the cause, is no enemy of the subject's team (`1df560`) and has an actor.
pub(super) async fn dialogue_find_speaker_vehicle(
    cx: &mut AiCx<'_>,
    vocalizations: u32,
    pattern: u32,
    subject: u32,
    cause: u32,
    parent: u32,
    s: &mut SpeakerSearch,
) -> u32 {
    let line = Line { cause, vocalizations, pattern, subject, parent };
    let mut best = Best::new();
    if let Some(vehicle) = subject_vehicle(cx, subject) {
        let root = outermost_vehicle(cx, vehicle);
        for seat in unit_seats(cx, root) {
            let occupant = seat_occupant(cx, seat.unit, seat.seat);
            if may_speak_in_vehicle(cx, &line, occupant).await {
                best.consider(cx, &line, occupant).await;
            }
        }
    }
    best.answer(s)
}

/// `20ec80` (`dialogue_find_speaker_joint`): the best speaker among the units of the actors that
/// have joined the joint the subject's actor runs in its topmost joint behaviour layer, the
/// subject's own actor aside; with `leader`, only the actors whose kind the subject's actor's kind
/// leads ([`actor_is_leader`]).
#[allow(clippy::too_many_arguments)]
pub(super) async fn dialogue_find_speaker_joint(
    cx: &mut AiCx<'_>,
    subject: u32,
    vocalizations: u32,
    pattern: u32,
    cause: u32,
    parent: u32,
    leader: bool,
    s: &mut SpeakerSearch,
) -> u32 {
    let line = Line { cause, vocalizations, pattern, subject, parent };
    let mut best = Best::new();
    if let Some(joint) = subject_joint(cx, subject) {
        for slot in 0..JOINT_MEMBERS {
            if let Some(unit) = joint_member_unit(cx, joint, slot, subject, leader) {
                best.consider(cx, &line, unit).await;
            }
        }
    }
    best.answer(s)
}

/// `20eeb0` (`dialogue_find_speaker_clump`): the best speaker among the units of the actors of
/// the subject's actor's clump, in the clump's order. The subject and the cause are not set aside.
pub(super) async fn dialogue_find_speaker_clump(
    cx: &mut AiCx<'_>,
    vocalizations: u32,
    pattern: u32,
    subject: u32,
    cause: u32,
    parent: u32,
    s: &mut SpeakerSearch,
) -> u32 {
    let line = Line { cause, vocalizations, pattern, subject, parent };
    let mut best = Best::new();
    if let Some(clump) = subject_clump(cx, subject) {
        let mut next = l2::clump(cx.ai, clump).first_actor();
        while next != NONE {
            let actor = cx.actor(Handle::from_raw(next));
            let unit = actor.unit();
            next = actor.next_in_clump();
            if unit != NONE {
                best.consider(cx, &line, unit).await;
            }
        }
    }
    best.answer(s)
}

/// The vehicle the subject is seated in: its parent, when it has one, a seat and the parent is a
/// vehicle.
fn subject_vehicle(cx: &AiCx, subject: u32) -> Option<u32> {
    if l2::body_u32(cx, subject, body::PARENT) == NONE {
        return None;
    }
    seated_vehicle(cx, subject)
}

/// Whether a seat's occupant may be asked for the subject's line in `20ea60`.
async fn may_speak_in_vehicle(cx: &mut AiCx<'_>, line: &Line, occupant: u32) -> bool {
    if occupant == line.subject || occupant == line.cause || occupant == NONE {
        return false;
    }
    let ours = l2::body_u16(cx, line.subject, UNIT_TEAM) as i16;
    let theirs = l2::body_u16(cx, occupant, UNIT_TEAM) as i16;
    if x::game::game_team_is_enemy(cx, theirs, ours).await {
        return false;
    }
    l2::body_u32(cx, occupant, body::UNIT_ACTOR) != NONE
}

/// The joint the subject's actor runs: the joint of its topmost behaviour layer whose behaviour
/// runs one. None for no subject, no actor or no such layer.
fn subject_joint(cx: &mut AiCx, subject: u32) -> Option<u32> {
    if subject == NONE {
        return None;
    }
    let actor = l2::body_u32(cx, subject, body::UNIT_ACTOR);
    if actor == NONE {
        return None;
    }
    let actor = Handle::from_raw(actor);
    let mut layer = cx.actor(actor).stack_top();
    while layer >= 0 {
        let behaviour = cx.actor(actor).layer_behaviour(layer);
        if runs_joint(cx, behaviour) {
            return Some(l2::rd32(cx.actor(actor).layer(layer), LAYER_JOINT));
        }
        layer -= 1;
    }
    None
}

/// Whether behaviour `id` runs a joint: a selector's or an action's descriptor with its joint
/// byte set. No behaviour (-1) does not.
fn runs_joint(cx: &mut AiCx, id: i16) -> bool {
    if id == -1 {
        return false;
    }
    let descriptor = cx.mem_u32(BEHAVIOURS.wrapping_add((i32::from(id) as u32).wrapping_mul(4)));
    let kind = cx.mem_i16(descriptor.wrapping_add(DESCRIPTOR_TYPE)) as u16;
    (kind == ACTION || kind == SELECTOR) && super::mem_u8(cx, descriptor.wrapping_add(DESCRIPTOR_JOINT)) != 0
}

/// The unit `20ec80` asks of the joint's member entry `slot`: the member's unit, when the entry
/// holds an actor that has joined, other than the subject's own, that (with `leader`) the
/// subject's actor leads, and that has a unit.
fn joint_member_unit(cx: &mut AiCx, joint: u32, slot: usize, subject: u32, leader: bool) -> Option<u32> {
    let entry = slot * MEMBER_BYTES;
    let record = l2::joint(cx.ai, joint);
    let member = l2::rd32(&record.bytes, entry + MEMBER_ACTOR);
    if member == NONE || l2::rd16(&record.bytes, entry + MEMBER_STATE) != JOINED {
        return None;
    }
    let own = l2::body_u32(cx, subject, body::UNIT_ACTOR);
    if member == own {
        return None;
    }
    if leader && !actor_is_leader(cx, own, member) {
        return None;
    }
    let unit = cx.actor(Handle::from_raw(member)).unit();
    (unit != NONE).then_some(unit)
}

/// The clump of the subject's actor; none for no subject, no actor or no clump.
fn subject_clump(cx: &AiCx, subject: u32) -> Option<u32> {
    if subject == NONE {
        return None;
    }
    let actor = l2::body_u32(cx, subject, body::UNIT_ACTOR);
    if actor == NONE {
        return None;
    }
    let clump = cx.actor(Handle::from_raw(actor)).clump();
    (clump != NONE).then_some(clump)
}

#[cfg(test)]
mod tests;
