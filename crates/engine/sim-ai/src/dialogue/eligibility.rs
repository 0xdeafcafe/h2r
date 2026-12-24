//! `20d8c0` (`dialogue_unit_can_vocalize`): whether a unit says a pattern's vocalization, which link
//! of the vocalization's chain it says, the sound it says it with and the weight of saying it.
//!
//! | Step | Retail | Here |
//! |---|---|---|
//! | the vocalization the pattern names, in the block | `20d970..20d9ab` | [`vocalize`] |
//! | the speaker's state: busy, silenced, a biped that may not speak | `20d9be..20da60` | [`Speaker::busy`], [`Speaker::silenced`], [`Speaker::hushed`] |
//! | a repeat of the parent vocalisation's variant | `20da66..20da8a` (`114440`) | [`unit_get_dialogue_variant`] |
//! | the actor's state against the pattern's conditions, and its command script | `20da90..20dae8` | [`Speaker::conditions_hold`] |
//! | the pattern's flags (`+0xa`) | `20daf4..20dfe5` | [`PatternFlags`], [`flag_gates`] |
//! | the actor's level against the vocalization's | `20dfee..20e01d` | [`vocalize`] |
//! | the queue weight, a player's silence and the skip chance | `20e02f..20e0c7` | [`vocalize`] |
//! | the chain: the first link the side may say again and the unit can | `20e0c9..20e134` (`1144a0`, in [`sound`]) | [`say_first_ready`] |
//!
//! It returns the vocalization (`ax`), and writes the found sound (stack 5) and the weight (stack 6):
//! the sound and the weight when a link is said, none and 0 otherwise. Its one change of state is
//! the draw of the shared random stream for the skip chance; the rest reads.

use sim_world::Handle;

use super::{BIPED, NONE, SpeakerSearch, definition, is_unit, unit_dialogue};
use crate::cx::AiCx;
use crate::fp;
use crate::l2;
use crate::records::DialogueGlobals;

mod sound;

use sound::unit_can_vocalize;

/// Object body offsets the function reads.
mod body {
    /// The unit's actor.
    pub const UNIT_ACTOR: u32 = 0x12c;
    /// The unit's flags; bit 3 silences it.
    pub const UNIT_FLAGS: u32 = 0x134;
    /// The unit's team, a word.
    pub const UNIT_TEAM: u32 = 0x138;
    /// The unit's player.
    pub const UNIT_PLAYER: u32 = 0x13c;
    /// The object's kind.
    pub const KIND: u32 = 0xaa;
    /// A biped's byte that is not 0 while it may not speak.
    pub const BIPED_HUSHED: u32 = 0x39d;
}

/// Pattern offsets (an `adlg` pattern).
mod pattern {
    /// The vocalization index, a signed word.
    pub const VOCALIZATION: u32 = 0x2;
    /// The flags word [`super::PatternFlags`] names.
    pub const FLAGS: u32 = 0xa;
    /// The index of the AI globals float the actor's `+0x3d8` must reach (`1c9e50`), a signed word.
    pub const GLOBALS_FLOAT: u32 = 0x18;
    /// The attitude the actor must hold (`272ab0`), a signed word; 0 for any, at a lower weight.
    pub const ATTITUDE: u32 = 0x1a;
    /// The conditions mask the actor's state (`1a7ad0`) must lie within.
    pub const CONDITIONS: u32 = 0x3c;
}

/// Vocalization offsets (an `adlg` vocalization, [`VOCALIZATION_BYTES`] bytes).
mod vocalization {
    /// The next vocalization of the chain, `0xffff` at its end.
    pub const NEXT: u32 = 0x8;
    /// The priority, a signed word; one under [`super::URGENT`] is not said by an occupied actor.
    pub const PRIORITY: u32 = 0xa;
    /// The highest actor level that says it, a signed word.
    pub const LEVEL: u32 = 0x16;
    /// The chance it is skipped when the subject or the cause is a player.
    pub const SKIP_WITH_PLAYER: u32 = 0x44;
    /// The chance it is skipped otherwise.
    pub const SKIP: u32 = 0x48;
}

/// The vocalizations block (stack 0): the count, then the elements' address.
const BLOCK_ADDRESS: u32 = 0x4;
const VOCALIZATION_BYTES: u32 = 0x60;
/// The vocalisation's variant word, compared with the speaker's (`114440`).
const VOCALISATION_VARIANT: usize = 0x4c;
/// The command script's byte that lets its actor speak.
const SCRIPT_ALLOWS_SPEECH: usize = 0x82;
/// The squad's scenario entry's flags; bit 4 lets its actors speak to [`PatternFlags::ORDERS`].
const ORDERS_FLAGS: u32 = 0x24;
/// `[0x4f939c]`: the dialogue globals, one [`DialogueGlobals::ENTRY`] for each side `20f040` answers.
const DIALOGUE_GLOBALS: u32 = 0x004f_939c;
/// The guest word retail compares with when a speaker with no actor meets the AI globals float
/// gate: `[actor + 0x3d8]` with the actor's address 0.
const NO_ACTOR_FLOAT: u32 = 0x3d8;

/// The priority from which an occupied actor still speaks.
const URGENT: i16 = 0xd;
/// The behaviour `1a6fe0` looks for that keeps an actor quiet.
const QUIET_BEHAVIOUR: i16 = 0x38;
/// The behaviours of [`PatternFlags::SEARCHING`], in retail's order.
const SEARCH_BEHAVIOURS: [i16; 2] = [0x22, 0x1b];
/// The player's team.
const PLAYER_TEAM: i16 = 1;
/// The teams [`PatternFlags::PLAYER_CAUSE`] answers by the player's representation (`+0x88`).
const MASTERCHIEF_TEAM: i16 = 2;
const DERVISH_TEAMS: [i16; 2] = [3, 7];

/// `[0x45dbc0]` (1.0): the weight a vocalization starts at.
const START: f32 = 1.0;
/// `[0x44ae8c]` (0.6): the weight of a speaker with allies, and of an open attitude.
const LOWER: f32 = f32::from_bits(0x3f19_999a);
/// `[0x45dc80]` (1.1): the scale of a speaker whose prop is of the subject or the cause.
const HOLDS_PROP: f32 = f32::from_bits(0x3f8c_cccd);
/// `[0x44ae88]` (0.8): the scale of each later link of the chain.
const LATER_LINK: f32 = f32::from_bits(0x3f4c_cccd);

/// The pattern flags (`+0xa`).
#[derive(Clone, Copy)]
struct PatternFlags(u16);

impl PatternFlags {
    /// The actor must see the subject (`25d770`) at state 1 or 2.
    const SEES_SUBJECT: u16 = 1 << 0;
    /// The actor must see the cause at state 1 or 2.
    const SEES_CAUSE: u16 = 1 << 1;
    /// The speaker must have allies ([`Speaker::with_allies`]).
    const WITH_ALLIES: u16 = 1 << 2;
    /// The actor's prop (`+0x338`) must be of the subject.
    const PROP_OF_SUBJECT: u16 = 1 << 3;
    /// The actor's prop (`+0x338`) must be of the cause.
    const PROP_OF_CAUSE: u16 = 1 << 4;
    /// Unless the cause is a player, the speaker's team must stand with the player's.
    const ALLY_UNLESS_PLAYER_CAUSE: u16 = 1 << 5;
    /// The actor must run one of [`SEARCH_BEHAVIOURS`].
    const SEARCHING: u16 = 1 << 6;
    /// The actor's squad's orders must allow it ([`ORDERS_FLAGS`] bit 4).
    const ORDERS: u16 = 1 << 7;
    /// The cause must be a player the speaker's team answers ([`player_cause_suits`]).
    const PLAYER_CAUSE: u16 = 1 << 8;

    fn has(self, flag: u16) -> bool {
        self.0 & flag != 0
    }
}

/// What a gate does when it fails: [`Gate::Reject`] also drops the vocalization (the result is
/// none), [`Gate::Refuse`] keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gate {
    Pass,
    Refuse,
    Reject,
}

/// The unit that speaks and its actor.
struct Speaker {
    unit: u32,
    actor: Option<Handle>,
}

impl Speaker {
    fn new(cx: &AiCx, unit: u32) -> Self {
        let actor = l2::body_u32(cx, unit, body::UNIT_ACTOR);
        Speaker { unit, actor: (actor != NONE).then(|| Handle::from_raw(actor)) }
    }

    fn team(&self, cx: &AiCx) -> i16 {
        l2::body_u16(cx, self.unit, body::UNIT_TEAM) as i16
    }

    fn player(&self, cx: &AiCx) -> u32 {
        l2::body_u32(cx, self.unit, body::UNIT_PLAYER)
    }

    /// `20d9f6..20da26`: an actor that is engaged (`+0x223`) does not speak; one that is occupied
    /// (`+0x225`) or runs the quiet behaviour does not say a vocalization under [`URGENT`].
    fn busy(&self, cx: &AiCx, priority: i16) -> bool {
        let Some(actor) = self.actor else { return false };
        let a = cx.actor(actor);
        if a.o223() != 0 {
            return true;
        }
        let occupied = a.o225() != 0 || crate::behaviour::table::actor_executing_layer(cx, actor, QUIET_BEHAVIOUR) != 0xffff;
        occupied && priority < URGENT
    }

    /// `20da2b..20da3d`: the unit's flags silence it (bit 3).
    fn silenced(&self, cx: &AiCx) -> bool {
        (l2::body_u32(cx, self.unit, body::UNIT_FLAGS) >> 3) & 1 != 0
    }

    /// `20da42..20da54`: a biped whose `+0x39d` is not 0 says nothing.
    fn hushed(&self, cx: &AiCx) -> bool {
        l2::body_u8(cx, self.unit, body::KIND) == BIPED && l2::body_u8(cx, self.unit, body::BIPED_HUSHED) != 0
    }

    /// `20da90..20dae8`: the actor's state (`1a7ad0`) lies within the pattern's conditions, and its
    /// command script, when it runs one, allows speech. A speaker with no actor passes.
    fn conditions_hold(&self, cx: &AiCx, conditions: u32) -> Gate {
        let Some(actor) = self.actor else { return Gate::Pass };
        let state = crate::behaviour::table::behavior_build_condition_flags(cx, actor);
        if conditions & state != state {
            return Gate::Reject;
        }
        let script = cx.actor(actor).command_script();
        if script != NONE && l2::rd8(&l2::command_script(cx.ai, script).bytes, SCRIPT_ALLOWS_SPEECH) == 0 {
            return Gate::Refuse;
        }
        Gate::Pass
    }

    /// `20db04..20db43`: the actor's reference to `object` (`25d770`) is at state 1 or 2. The
    /// speaker itself and a speaker with no actor pass; an object of none does not.
    async fn sees(&self, cx: &mut AiCx<'_>, object: u32) -> bool {
        if object == self.unit {
            return true;
        }
        let Some(actor) = self.actor else { return true };
        if object == NONE {
            return false;
        }
        let r = crate::perception::prop_ref_get_acknowledged_by_object_index(cx, actor, object).await;
        r != NONE && (1..=2).contains(&l2::prop_ref(cx.ai, r).o24())
    }

    /// `20dcbe..20dcdb`: the actor's prop (`+0x338`) is of `object`; none is of nothing.
    fn prop_is_of(cx: &AiCx, actor: Handle, object: u32) -> bool {
        let prop = cx.actor(actor).o338();
        object != NONE && prop != NONE && l2::prop_ref(cx.ai, prop).object() == object
    }

    /// `20dbb8..20dc67`: the speaker's team stands with the player's (`1df560`), or its actor is
    /// in a clump of more than one.
    async fn with_allies(&self, cx: &mut AiCx<'_>) -> bool {
        if !crate::x::game::game_team_is_enemy(cx, self.team(cx), PLAYER_TEAM).await {
            return true;
        }
        let Some(actor) = self.actor else { return false };
        let clump = cx.actor(actor).clump();
        clump != NONE && l2::clump(cx.ai, clump).count() > 1
    }

    /// `20df90..20df9d`: the AI globals float `index` names (`1c9e50`) is above the actor's
    /// `+0x3d8`, as `comiss` and `ja` test it (an unordered pair is not). Retail reads
    /// `[actor + 0x3d8]` with the actor's address 0 when there is none, so with no actor it
    /// compares with the guest's word at [`NO_ACTOR_FLOAT`].
    fn short_of(&self, cx: &mut AiCx<'_>, index: i16) -> bool {
        let needed = crate::top::ai_danger_level(cx, index);
        let held = match self.actor {
            Some(actor) => cx.actor(actor).o3d8(),
            None => f32::from_bits(cx.mem_u32(NO_ACTOR_FLOAT)),
        };
        needed > held
    }
}

/// The event's objects as `20d8c0` keeps them: the subject, and the cause only when it is a unit.
struct Event {
    subject: u32,
    cause_unit: u32,
}

impl Event {
    fn new(cx: &AiCx, subject: u32, cause: u32) -> Self {
        let cause_unit = if cause != NONE && is_unit(cx.obj(cause).kind) { cause } else { NONE };
        Event { subject, cause_unit }
    }

    /// Whether `object` is a unit a player controls (`+0x13c`); none is not.
    fn is_player(cx: &AiCx, object: u32) -> bool {
        object != NONE && l2::body_u32(cx, object, body::UNIT_PLAYER) != NONE
    }

    /// `20e059..20e084`: whether the subject or the cause is a player.
    fn with_player(&self, cx: &AiCx) -> bool {
        Event::is_player(cx, self.subject) || Event::is_player(cx, self.cause_unit)
    }
}

/// `114440` (`unit_get_dialogue_variant`, `ecx` a unit): the variant word (`+0x14`) of the unit's
/// `udlg`, 0 for a unit with none.
fn unit_get_dialogue_variant(cx: &mut AiCx, unit: u32) -> u32 {
    let dialogue = unit_dialogue(cx, unit);
    if dialogue == NONE {
        return 0;
    }
    let def = definition(cx, dialogue);
    cx.mem_u32(def.wrapping_add(0x14))
}

/// The parent vocalisation's variant word, read by its slot as retail indexes the array.
fn parent_variant(cx: &AiCx, parent: u32) -> u32 {
    l2::rd32(&crate::slot!(cx.ai, vocalisations, parent).bytes, VOCALISATION_VARIANT)
}

/// `20dc6c..20dd56`: the gates of [`PatternFlags::WITH_ALLIES`] and the props, with the weight they
/// set. A speaker with allies the pattern does not ask for weighs [`LOWER`] (set, not scaled), and
/// each prop of the subject or the cause the pattern asks the actor for scales it by
/// [`HOLDS_PROP`]. A speaker with no actor skips the prop gates.
fn allies_and_props(cx: &AiCx, flags: PatternFlags, speaker: &Speaker, event: &Event, with_allies: bool, scale: &mut f32) -> Gate {
    if flags.has(PatternFlags::WITH_ALLIES) {
        if !with_allies {
            return Gate::Reject;
        }
    } else if with_allies {
        *scale = LOWER;
    }
    let Some(actor) = speaker.actor else { return Gate::Pass };
    for (flag, object) in [(PatternFlags::PROP_OF_SUBJECT, event.subject), (PatternFlags::PROP_OF_CAUSE, event.cause_unit)] {
        if flags.has(flag) {
            if !Speaker::prop_is_of(cx, actor, object) {
                return Gate::Reject;
            }
            *scale *= HOLDS_PROP;
        }
    }
    Gate::Pass
}

/// `20daf4..20dfe5`: the pattern flags' gates, in retail's order, then the actor's float and
/// attitude ([`actor_gates`]), with the weight they scale.
async fn flag_gates(cx: &mut AiCx<'_>, at: u32, speaker: &Speaker, event: &Event, scale: &mut f32) -> Gate {
    let flags = PatternFlags(cx.mem_i16(at.wrapping_add(pattern::FLAGS)) as u16);
    if flags.has(PatternFlags::SEES_SUBJECT) && !speaker.sees(cx, event.subject).await {
        return Gate::Reject;
    }
    if flags.has(PatternFlags::SEES_CAUSE) && !speaker.sees(cx, event.cause_unit).await {
        return Gate::Reject;
    }
    let with_allies = speaker.with_allies(cx).await;
    let gate = allies_and_props(cx, flags, speaker, event, with_allies, scale);
    if gate != Gate::Pass {
        return gate;
    }
    if flags.has(PatternFlags::ALLY_UNLESS_PLAYER_CAUSE)
        && !Event::is_player(cx, event.cause_unit)
        && crate::x::game::game_team_is_enemy(cx, speaker.team(cx), PLAYER_TEAM).await
    {
        return Gate::Refuse;
    }
    if flags.has(PatternFlags::SEARCHING) && !searching(cx, speaker) {
        return Gate::Refuse;
    }
    if flags.has(PatternFlags::ORDERS) && !squad_orders_allow(cx, speaker) {
        return Gate::Refuse;
    }
    if flags.has(PatternFlags::PLAYER_CAUSE) && !player_cause_suits(cx, speaker, event.cause_unit).await {
        return Gate::Refuse;
    }
    actor_gates(cx, at, speaker, scale)
}

/// `20dde6..20de16`: the actor runs one of [`SEARCH_BEHAVIOURS`] (`1a6fe0`); no actor does not.
fn searching(cx: &AiCx, speaker: &Speaker) -> bool {
    let Some(actor) = speaker.actor else { return false };
    SEARCH_BEHAVIOURS.iter().any(|&b| crate::behaviour::table::actor_executing_layer(cx, actor, b) != 0xffff)
}

/// `20de24..20de68`: the actor's squad (`+0x30`) has a scenario entry (`203330`) whose flags set
/// bit 4. No actor, no squad or no entry does not allow it.
fn squad_orders_allow(cx: &mut AiCx<'_>, speaker: &Speaker) -> bool {
    let Some(actor) = speaker.actor else { return false };
    let squad = cx.actor(actor).squad();
    if squad == NONE {
        return false;
    }
    let orders = super::facts::squad_get_orders(cx, squad);
    orders != 0 && (cx.mem_u32(orders.wrapping_add(ORDERS_FLAGS)) >> 4) & 1 != 0
}

/// `20de7a..20df70`: the cause is a player's unit, and the speaker's team answers it. The player's
/// team answers any; a team that stands apart from it (`1df560`) none; of the others,
/// [`MASTERCHIEF_TEAM`] answers a player of representation (`+0x88`) 0 and [`DERVISH_TEAMS`] one of
/// representation 1.
async fn player_cause_suits(cx: &mut AiCx<'_>, speaker: &Speaker, cause_unit: u32) -> bool {
    if cause_unit == NONE {
        return false;
    }
    let player = l2::body_u32(cx, cause_unit, body::UNIT_PLAYER);
    if player == NONE {
        return false;
    }
    let team = speaker.team(cx);
    if team == PLAYER_TEAM {
        return true;
    }
    if crate::x::game::game_team_is_enemy(cx, team, PLAYER_TEAM).await {
        return false;
    }
    let representation = cx.player(player).state();
    if team == MASTERCHIEF_TEAM {
        representation == 0
    } else if DERVISH_TEAMS.contains(&team) {
        representation == 1
    } else {
        false
    }
}

/// `20df81..20dfe5`: the actor's `+0x3d8` reaches the AI globals float the pattern names
/// ([`Speaker::short_of`]; an index of 0 or less asks nothing), and its attitude (`272ab0`) is the
/// pattern's. An attitude of 0 takes any at [`LOWER`]; a speaker with no actor holds only that one.
fn actor_gates(cx: &mut AiCx<'_>, at: u32, speaker: &Speaker, scale: &mut f32) -> Gate {
    let index = cx.mem_i16(at.wrapping_add(pattern::GLOBALS_FLOAT));
    if index > 0 && speaker.short_of(cx, index) {
        return Gate::Reject;
    }
    let wanted = cx.mem_i16(at.wrapping_add(pattern::ATTITUDE));
    let Some(actor) = speaker.actor else {
        return if wanted == 0 { Gate::Pass } else { Gate::Reject };
    };
    if wanted == super::facts::actor_get_attitude(cx, actor.raw()) {
        return Gate::Pass;
    }
    if wanted != 0 {
        return Gate::Reject;
    }
    *scale *= LOWER;
    Gate::Pass
}

/// `20e0da..20e0e5`: the dialogue globals' word for vocalization `index` of side `side`, the tick
/// from which the side may say it again: `[[0x4f939c] + side * 0x7dc + index * 4]`. The store holds
/// the globals of both sides, as the guest lays them out; a word outside them (a negative index, or
/// one past the second side) is read where retail reads it, in the guest.
fn next_said(cx: &mut AiCx<'_>, side: u32, index: i16) -> i32 {
    let offset = side.wrapping_mul(DialogueGlobals::ENTRY as u32).wrapping_add((i32::from(index) as u32).wrapping_mul(4));
    let stored = usize::try_from(offset).ok().and_then(|at| cx.ai.dialogue.bytes.get(at..at.checked_add(4)?));
    match stored {
        Some(&[a, b, c, d]) => i32::from_le_bytes([a, b, c, d]),
        _ => {
            let base = cx.mem_u32(DIALOGUE_GLOBALS);
            cx.mem_u32(base.wrapping_add(offset)) as i32
        }
    }
}

/// What the unit says: a link with its sound and weight, or nothing, with the vocalization the
/// function still returns.
#[derive(Debug, PartialEq)]
enum Said {
    Link { vocalization: u16, sound: u32, weight: f32 },
    Nothing { vocalization: u16 },
}

/// Where the chain walk starts: the vocalizations' elements, the link and its element, the side
/// whose globals say when a link may be said again, and the tick it is now.
struct Chain {
    elements: u32,
    vocalization: u16,
    element: u32,
    side: u32,
    now: i32,
}

/// `20e0c9..20e134`: from the chain's first link, the first whose side may say it again by now
/// and the unit can (`1144a0`); each later link weighs [`LATER_LINK`] more. A link of `0xffff`,
/// or an element address of 0, ends the walk with nothing.
fn say_first_ready(cx: &mut AiCx<'_>, unit: u32, chain: Chain, mut weight: f32) -> Said {
    let Chain { elements, mut vocalization, mut element, side, now } = chain;
    if vocalization == 0xffff {
        return Said::Nothing { vocalization };
    }
    loop {
        if element == 0 {
            return Said::Nothing { vocalization };
        }
        if next_said(cx, side, vocalization as i16) <= now {
            let (can, sound) = unit_can_vocalize(cx, unit, vocalization as i16);
            if can {
                return Said::Link { vocalization, sound, weight };
            }
        }
        vocalization = cx.mem_i16(element.wrapping_add(vocalization::NEXT)) as u16;
        weight *= LATER_LINK;
        if vocalization == 0xffff {
            return Said::Nothing { vocalization };
        }
        element = elements.wrapping_add((i32::from(vocalization as i16) as u32).wrapping_mul(VOCALIZATION_BYTES));
    }
}

/// `20d8c0` from its arguments to what it says.
async fn vocalize(cx: &mut AiCx<'_>, cause: u32, vocalizations: u32, at: u32, unit: u32, subject: u32, parent: u32) -> Said {
    let speaker = Speaker::new(cx, unit);
    let event = Event::new(cx, subject, cause);
    let index = cx.mem_i16(at.wrapping_add(pattern::VOCALIZATION));
    if index < 0 || i32::from(index) >= cx.mem_u32(vocalizations) as i32 {
        return Said::Nothing { vocalization: 0xffff };
    }
    let elements = cx.mem_u32(vocalizations.wrapping_add(BLOCK_ADDRESS));
    let element = elements.wrapping_add((i32::from(index) as u32).wrapping_mul(VOCALIZATION_BYTES));
    let priority = cx.mem_i16(element.wrapping_add(vocalization::PRIORITY));
    let now = cx.tick.tick as i32;
    // `20f040` (`dialogue_team_get`): the side of the speaker's team, its word zero extended.
    let side = u32::from(crate::x::game::dialogue_team_get(cx, u32::from(speaker.team(cx) as u16)).await);
    let mut vocalization = index as u16;

    if speaker.busy(cx, priority) || speaker.silenced(cx) || speaker.hushed(cx) {
        return Said::Nothing { vocalization };
    }
    if parent != NONE && unit_get_dialogue_variant(cx, unit) == parent_variant(cx, parent) {
        return Said::Nothing { vocalization };
    }

    let mut scale = START;
    let conditions = cx.mem_u32(at.wrapping_add(pattern::CONDITIONS));
    let mut gate = speaker.conditions_hold(cx, conditions);
    if gate == Gate::Pass {
        gate = flag_gates(cx, at, &speaker, &event, &mut scale).await;
    }
    if gate == Gate::Reject {
        vocalization = 0xffff;
    }

    // `20dfee`: an actor above the vocalization's level says nothing of it, whatever the gates said.
    if let Some(actor) = speaker.actor
        && cx.actor(actor).level2() > cx.mem_i16(element.wrapping_add(vocalization::LEVEL))
    {
        return Said::Nothing { vocalization: 0xffff };
    }
    if gate != Gate::Pass {
        return Said::Nothing { vocalization };
    }

    let weight = super::facts::queue_weight(cx, unit, u32::from(vocalization)).await * scale;
    if speaker.player(cx) != NONE {
        return Said::Nothing { vocalization: 0xffff };
    }
    let with_player = event.with_player(cx);
    let skip = cx.mem_u32(element.wrapping_add(if with_player { vocalization::SKIP_WITH_PLAYER } else { vocalization::SKIP }));
    let x = fp::x87();
    let draw = fp::rand_real(&x, cx.rng);
    if fp::above(&x, x.load32(skip), draw) {
        return Said::Nothing { vocalization };
    }
    say_first_ready(cx, unit, Chain { elements, vocalization, element, side, now }, weight)
}

/// `20d8c0` (`eax` the event's cause; stack 0 the vocalizations block, 1 the pattern, 2 the
/// speaker, 3 the subject, 4 the parent vocalisation, 5 the found word, 6 the weight; `ret 0x1c`):
/// the vocalization the speaker says for the pattern, with the sound (`found`) and the weight it
/// says it with; none and 0 when it says nothing.
#[allow(clippy::too_many_arguments)]
pub(super) async fn dialogue_unit_can_vocalize(
    cx: &mut AiCx<'_>,
    cause: u32,
    vocalizations: u32,
    pattern: u32,
    speaker: u32,
    subject: u32,
    parent: u32,
    s: &mut SpeakerSearch,
) -> u16 {
    let (vocalization, found, weight) = match vocalize(cx, cause, vocalizations, pattern, speaker, subject, parent).await {
        Said::Link { vocalization, sound, weight } => (vocalization, sound, weight),
        Said::Nothing { vocalization } => (vocalization, NONE, 0.0),
    };
    s.found = found;
    s.weight = weight;
    vocalization
}

#[cfg(test)]
mod tests;
