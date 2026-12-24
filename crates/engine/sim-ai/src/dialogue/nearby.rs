//! The speaker searches over the AI's actors: the friend, enemy, leader or peer near the event's
//! subject (`20e720`), and with no subject the actors the event's AI index names (`20e460`) or
//! the actors that stand apart from its team (`20e580`).
//!
//! | Address | Port | Candidates |
//! |---|---|---|
//! | `20e720` | [`dialogue_find_speaker`] | the actors near the subject ([`around`]), friends or enemies by its team, then its leader or a peer when asked |
//! | `20e460` | [`dialogue_find_speaker_ai_index`] | the actors the AI index names ([`walk`]) |
//! | `20e580` | [`dialogue_find_speaker_enemy_ai_index`] | every active actor whose team stands apart from the AI index's first actor's |
//!
//! Each candidate's unit is asked for a line (`20d8c0`, [`super::dialogue_unit_can_vocalize`]); one
//! it says with a weight above 0 scores its player weighting (`20e190`) times that weight, and the
//! search near the subject scales the score by the candidate's distance ([`nearness`]). The best
//! score above 0 speaks; its found word, vocalization (the low word only), weight and player
//! weighting are written to the [`SpeakerSearch`] whether or not one was found.

use sim_world::Handle;

use super::SpeakerSearch;
use super::selection::{Best, Line};
use crate::actors::{actor_iterator_next, ActorIter};
use crate::cx::AiCx;
use crate::{l2, x};

mod around;
mod walk;

#[cfg(test)]
mod tests;

use around::{NearbyActors, Side};
use walk::AiActors;

const NONE: u32 = u32::MAX;
/// `[0x45dc18]`, `8.0`: how far from the subject a speaker is looked for.
const RADIUS: f32 = 8.0;
/// `[0x45dc90]`, `64.0`: the squared distance past which nearness no longer falls.
const FAR_SQUARED: f32 = 64.0;
/// `[0x45de4c]`, `1/64`: the squared distance's scale into nearness.
const NEARNESS_SCALE: f32 = 0.015625;
/// `[0x45dbc0]`, `1.0`, and `[0x45dbbc]`, `0.5`: nearness is `(1 - d * scale) * 0.5 + 1`.
const ONE: f32 = 1.0;
const HALF: f32 = 0.5;

/// The subject's team word in its body (`+0x138`).
const OBJECT_TEAM: u32 = 0x138;

/// `20e720` (`al` whether the speaker is a friend, `ecx` the AI index; stack 0 the vocalizations
/// block, 1 the pattern, 2 the subject, 3 the cause, 4 the parent vocalisation, 5 and 6 the leader
/// and peer flags, 7 to 10 the search's pointers; `ret 0x2c`): the friend, enemy, leader or peer
/// that speaks, none.
///
/// With no subject it is the AI index's search ([`dialogue_find_speaker_ai_index`] for a friend,
/// [`dialogue_find_speaker_enemy_ai_index`] for an enemy), and none, with nothing written, when
/// there is no AI index either.
#[allow(clippy::too_many_arguments)]
pub(super) async fn dialogue_find_speaker(
    cx: &mut AiCx<'_>,
    friend: bool,
    ai: u32,
    vocalizations: u32,
    pattern: u32,
    subject: u32,
    cause: u32,
    parent: u32,
    (leader, peer): (bool, bool),
    s: &mut SpeakerSearch,
) -> u32 {
    if subject == NONE {
        if ai == NONE {
            return NONE;
        }
        return if friend {
            dialogue_find_speaker_ai_index(cx, ai, vocalizations, pattern, parent, s).await
        } else {
            dialogue_find_speaker_enemy_ai_index(cx, ai, vocalizations, pattern, parent, s).await
        };
    }
    let line = Line { cause, vocalizations, pattern, subject, parent };
    let side = if friend { Side::Friends } else { Side::Enemies };
    let tie = if leader {
        Tie::Leader
    } else if peer {
        Tie::Peer
    } else {
        Tie::Any
    };
    near_subject(cx, &line, side, tie).await.answer(s)
}

/// `20e460` (`ecx` the AI index; stack 0 the vocalizations block, 1 the pattern, 2 the parent
/// vocalisation, 3 to 6 the search's pointers; `ret 0x1c`): the unit of the actors the AI index
/// names that speaks, none.
pub(super) async fn dialogue_find_speaker_ai_index(
    cx: &mut AiCx<'_>,
    ai: u32,
    vocalizations: u32,
    pattern: u32,
    parent: u32,
    s: &mut SpeakerSearch,
) -> u32 {
    let line = Line { cause: NONE, vocalizations, pattern, subject: NONE, parent };
    let mut best = Best::new();
    let mut actors = AiActors::new(cx, ai);
    while let Some(actor) = actors.step(cx) {
        let unit = cx.actor(actor).unit();
        if unit == NONE {
            continue;
        }
        best.consider(cx, &line, unit).await;
    }
    best.answer(s)
}

/// `20e580` (as [`dialogue_find_speaker_ai_index`]; `ret 0x1c`): the unit of the active actors whose
/// team differs from, and stands apart from (`1df560`), the team of the first actor the AI index
/// names that speaks, none; none when the AI index names no actor.
pub(super) async fn dialogue_find_speaker_enemy_ai_index(
    cx: &mut AiCx<'_>,
    ai: u32,
    vocalizations: u32,
    pattern: u32,
    parent: u32,
    s: &mut SpeakerSearch,
) -> u32 {
    let line = Line { cause: NONE, vocalizations, pattern, subject: NONE, parent };
    let mut best = Best::new();
    if let Some(first) = AiActors::new(cx, ai).step(cx) {
        let team = cx.actor(first).team();
        let mut all = ActorIter::new(true);
        while let Some(actor) = actor_iterator_next(cx, &mut all) {
            let theirs = cx.actor(actor).team();
            if theirs == team || !x::game::game_team_is_enemy(cx, team, theirs).await {
                continue;
            }
            let unit = cx.actor(actor).unit();
            if unit == NONE {
                continue;
            }
            best.consider(cx, &line, unit).await;
        }
    }
    best.answer(s)
}

/// Which tie to the subject's actor a speaker near it must have (`20e720`'s stack 5 and 6). A
/// subject with no actor asks for none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tie {
    Any,
    /// The subject's actor's kind row names the speaker's kind as its leader (`277790`).
    Leader,
    /// The speaker's actor is of the subject's actor's kind (`+4`).
    Peer,
}

/// The speaker near the subject: [`dialogue_find_speaker`] with a subject.
async fn near_subject(cx: &mut AiCx<'_>, line: &Line, side: Side, tie: Tie) -> Best {
    let subject = line.subject;
    let subject_actor = l2::body_u32(cx, subject, super::body::UNIT_ACTOR);
    let team = l2::body_u16(cx, subject, OBJECT_TEAM) as i16;
    let centre = x::obj::object_get_origin(cx, subject).await;
    let mut best = Best::new();
    let mut nearby = NearbyActors::new(centre, RADIUS, team, side);
    while let Some(actor) = nearby.step(cx).await {
        let unit = cx.actor(actor).unit();
        if unit == subject || unit == line.cause || unit == NONE {
            continue;
        }
        if subject_actor != NONE && !tied(cx, tie, subject_actor, actor) {
            continue;
        }
        let Some(heard) = line.hear(cx, unit).await else { continue };
        let distance_squared = squared_distance(centre, cx.actor(actor).o238());
        best.offer(unit, heard, nearness(distance_squared) * (heard.player_weight * heard.weight));
    }
    best
}

/// Whether the actor `actor` has the tie to the subject's actor `subject` the search asks for.
fn tied(cx: &mut AiCx<'_>, tie: Tie, subject: u32, actor: Handle) -> bool {
    match tie {
        Tie::Any => true,
        Tie::Leader => super::facts::actor_is_leader(cx, subject, actor.raw()),
        Tie::Peer => cx.actor(Handle::from_raw(subject)).o4() == cx.actor(actor).o4(),
    }
}

/// `|from - to|²` in the SSE order `20e720` sums it: `z² + x²`, then `+ y²`.
fn squared_distance(from: [f32; 3], to: [f32; 3]) -> f32 {
    let (dx, dy, dz) = (from[0] - to[0], from[1] - to[1], from[2] - to[2]);
    dz * dz + dx * dx + dy * dy
}

/// How a speaker's squared distance `d` from the subject scales its score: 1.5 at the subject,
/// falling to 1 at a distance of 8 and beyond. `d` is held to `[0, 64]` first (a NaN stays one).
fn nearness(d: f32) -> f32 {
    let d = if 0.0 > d {
        0.0
    } else if d > FAR_SQUARED {
        FAR_SQUARED
    } else {
        d
    };
    (ONE - d * NEARNESS_SCALE) * HALF + ONE
}
