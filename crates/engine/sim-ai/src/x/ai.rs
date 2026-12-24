//! `x::ai`: AI functions another lane owns, bound to the lifted callee through
//! [`Host::callout`](super::Host::callout) until that lane's port lands and the
//! row of its `PORTS` rebinds the call (docs/engine/sim-ai/ai-port-plan.md, "How `x::`
//! is bound"). Each wrapper's arguments are the registers and stack slots the
//! callee's own prologue reads (`h2 disasm <addr>`); the doc line names them.

use sim_world::Handle;

use super::{Word, call, call_mem};
use crate::cx::AiCx;
use crate::entry::{Mem, Reg, Slot};

/// `1a6d80` (no arguments): builds the behaviour descriptor tables `0x4f0a60` and `0x4f2cc0`.
pub async fn behaviors_initialize(cx: &mut AiCx<'_>) {
    call(cx, 0x1a6d80, &[], &[]).await;
}

/// `1df950` (`di` a team, `bx` another): restarts the timer's ticks.
pub async fn game_allegiance_provoke(cx: &mut AiCx<'_>, a: i16, b: i16) {
    call(cx, 0x1df950, &[(Reg::Edi, a.word()), (Reg::Ebx, b.word())], &[]).await;
}

/// `1f3190` (`eax` an actor).
pub async fn actor_destination_update(cx: &mut AiCx<'_>, actor: Handle) {
    call(cx, 0x1f3190, &[(Reg::Eax, actor.raw())], &[]).await;
}

/// `1f38c0` (`eax` an actor).
pub async fn actor_move_update(cx: &mut AiCx<'_>, actor: Handle) {
    call(cx, 0x1f38c0, &[(Reg::Eax, actor.raw())], &[]).await;
}

/// `1f86a0` (`eax` an actor).
pub async fn actor_path_clear(cx: &mut AiCx<'_>, actor: Handle) {
    call(cx, 0x1f86a0, &[(Reg::Eax, actor.raw())], &[]).await;
}

/// `1fc7e0` (stack 0 an actor).
pub async fn actor_combat_update(cx: &mut AiCx<'_>, actor: Handle) {
    call(cx, 0x1fc7e0, &[], &[actor.raw()]).await;
}

/// `200930` (no arguments): the squad arrays' init after `1c7790`'s allocation. Hooked: the arrays
/// it made take the store's limits ([`crate::limits::after_retail_allocation`]).
pub async fn squads_initialize(cx: &mut AiCx<'_>) {
    call(cx, 0x200930, &[], &[]).await;
    crate::limits::after_retail_allocation(cx.ai, crate::limits::RetailAllocator::Squads);
}

/// `200b30` (no arguments): empties the squad arrays.
pub async fn squads_initialize_for_new_map(cx: &mut AiCx<'_>) {
    call(cx, 0x200b30, &[], &[]).await;
}

/// `201c80` (no arguments): the squads' tick.
pub async fn squads_update(cx: &mut AiCx<'_>) {
    call(cx, 0x201c80, &[], &[]).await;
}

/// `203ed0` (`edi` an actor, stack 0 a flag): takes the actor out of its squad.
pub async fn squad_detach_actor(cx: &mut AiCx<'_>, actor: Handle, flag: impl Word) {
    call(cx, 0x203ed0, &[(Reg::Edi, actor.raw())], &[flag.word()]).await;
}

/// `203f60` (`ecx` an actor).
pub async fn squadless_attach_actor(cx: &mut AiCx<'_>, actor: Handle) {
    call(cx, 0x203f60, &[(Reg::Ecx, actor.raw())], &[]).await;
}

/// `203fb0` (`edi` an actor).
pub async fn squadless_detach_actor(cx: &mut AiCx<'_>, actor: Handle) {
    call(cx, 0x203fb0, &[(Reg::Edi, actor.raw())], &[]).await;
}

/// `204ca0` (`ebx` an actor).
pub async fn actor_update_squad_status(cx: &mut AiCx<'_>, actor: Handle) {
    call(cx, 0x204ca0, &[(Reg::Ebx, actor.raw())], &[]).await;
}

/// `20b930` (no arguments): the vocalisation arrays' allocation.
pub async fn ai_dialogue_initialize(cx: &mut AiCx<'_>) {
    call(cx, 0x20b930, &[], &[]).await;
}

/// `20b9b0` (no arguments): empties the vocalisation array.
pub async fn ai_dialogue_initialize_for_new_map(cx: &mut AiCx<'_>) {
    call(cx, 0x20b9b0, &[], &[]).await;
}

/// `20ba60` (six stack words: `a`, `b`, `c`, `d`, `e`, and a pointer to three words or null): queues
/// a notice of kind `a` for the object `b`; the byte it returns is whether it was taken.
#[allow(clippy::too_many_arguments)]
pub async fn ai_dialogue_event(
    cx: &mut AiCx<'_>,
    a: impl Word,
    b: impl Word,
    c: impl Word,
    d: impl Word,
    e: impl Word,
    notice: Option<[u32; 3]>,
) -> u8 {
    let stack = [a.word(), b.word(), c.word(), d.word(), e.word(), 0];
    let mut mem = [notice.map(|w| Mem::new(Slot::Stack(5), &w)), None];
    call_mem(cx, 0x20ba60, &[], &stack, &mut mem).await.eax as u8
}

/// `20fb30` (no arguments): the dialogue's tick.
pub async fn ai_dialogue_queue_update(cx: &mut AiCx<'_>) {
    call(cx, 0x20fb30, &[], &[]).await;
}

/// `20ff50` (stack 0 an object).
pub async fn ai_dialogue_queue_handle_unit_death(cx: &mut AiCx<'_>, object: Handle) {
    call(cx, 0x20ff50, &[], &[object.raw()]).await;
}

/// `210180` (stack 0 an object).
pub async fn ai_dialogue_queue_obsess(cx: &mut AiCx<'_>, object: Handle) {
    crate::path::refs::ai_dialogue_queue_obsess(cx, object.raw()).await;
}

/// `257d00` (no arguments): the command script arrays' init. Hooked: the arrays it made take the
/// store's limits ([`crate::limits::after_retail_allocation`]).
pub async fn cs_initialize(cx: &mut AiCx<'_>) {
    call(cx, 0x257d00, &[], &[]).await;
    crate::limits::after_retail_allocation(cx.ai, crate::limits::RetailAllocator::CommandScripts);
}

/// `258600` (`edi` an actor).
pub async fn cs_remove_all(cx: &mut AiCx<'_>, actor: Handle) {
    call(cx, 0x258600, &[(Reg::Edi, actor.raw())], &[]).await;
}

/// `258660` (stack 0 an actor).
pub async fn cs_actor_update(cx: &mut AiCx<'_>, actor: Handle) {
    call(cx, 0x258660, &[], &[actor.raw()]).await;
}

/// `25a380` (stack 0 an actor).
pub use crate::perception::cs_apply_persistent_state;

/// `25b9f0` (`ebx` a prop reference or none, stack 0 an actor, stack 1 a pointer to a vector):
/// the actor's reaction to damage through the reference.
pub use crate::perception::actor_stimulus_damage;

/// `25c050` (`eax` a link, `ecx` an actor).
pub async fn actor_stimulus_vehicle_eviction(cx: &mut AiCx<'_>, link: impl Word, actor: Handle) {
    crate::perception::actor_stimulus_vehicle_eviction(cx, link.word(), actor).await;
}

/// `25c170` (no arguments): the prop arrays' init (`perception::props_initialize`).
pub async fn props_initialize(cx: &mut AiCx<'_>) {
    crate::perception::props_initialize(cx);
}

/// `25c230` (stack 0 an actor, stack 1 a prop reference, stack 2 a level word): the actor first
/// notices the reference (lane 2's port, `perception::prop_acknowledge`).
pub async fn prop_acknowledge(cx: &mut AiCx<'_>, actor: Handle, reference: u32, level: u32) {
    crate::perception::prop_acknowledge(cx, actor, reference, level as i16).await;
}

/// `25ae40` (`ebx` an actor, stack 0 a prop reference, stack 1 a flag byte): the actor's reaction to
/// a reference it has just noticed.
pub use crate::perception::actor_stimulus_prop_acknowledged;

/// `25b6b0` (`eax` a prop reference, stack 0 an actor): the actor's reaction to a reference that
/// has gone to state 3.
pub async fn actor_stimulus_acknowledged_danger_zone(cx: &mut AiCx<'_>, reference: u32, actor: Handle) {
    // Boxed: 25b6b0 reaches 25d020, which reaches 25c230 and 25ae40, which call this.
    Box::pin(crate::perception::actor_stimulus_acknowledged_danger_zone(cx, reference, actor)).await;
}

/// `25b120` (stack 0 an actor, stack 1 a prop reference, stack 2 a flag): the actor's reaction to a
/// reference whose byte `+0x27` is above zero.
pub async fn actor_stimulus_prop_sighted(cx: &mut AiCx<'_>, actor: Handle, reference: u32, flag: bool) {
    // Boxed: 25b120 reaches 25d020, which reaches 25c230 and 25ae40, which call this.
    Box::pin(crate::perception::actor_stimulus_prop_sighted(cx, actor, reference, flag)).await;
}

/// `26c2d0` (`eax` a prop reference): the reference's observation is taken of its prop's object.
pub use crate::firing_positions::eval::prop_find_pathfinding_location;

/// `25c3a0` (`eax` an actor, `ecx` a prop reference, `edx` a kind): gives the reference a track.
pub async fn track_prop_ref(cx: &mut AiCx<'_>, actor: Handle, reference: u32, kind: u32) {
    crate::perception::track_prop_ref(cx, actor, reference, kind as i16).await;
}

/// `25d740` (`ecx` a prop reference): the slot of the reference's track, none when it has none
/// (`perception::f25d740`).
#[track_caller]
pub fn f25d740(cx: &AiCx, reference: sim_world::Handle) -> Option<u32> {
    crate::perception::f25d740(cx, reference.raw())
}

/// `25d810` (`eax` an object, stack 0 an actor, stack 1 a flag byte): the actor's prop reference to
/// the object, made when the flag is set and it has none; none (all ones) when it has none (lane 2's
/// port, `perception::prop_ref_get_by_object_index`).
pub async fn prop_ref_get_by_object_index(cx: &mut AiCx<'_>, object: u32, actor: Handle, flag: u32) -> u32 {
    crate::perception::prop_ref_get_by_object_index(cx, object, actor, flag as u8 != 0).await
}

/// `26ace0` (`eax` an object, stack 0 an actor, stack 1 a mode): makes the actor's clump's prop
/// reference to the object (the prop found in the clump, or made) and returns its handle, none (all
/// ones) when there is none to make.
pub async fn clump_create_new_prop_ref(cx: &mut AiCx<'_>, object: u32, actor: Handle, mode: u32) -> u32 {
    call(cx, 0x26ace0, &[(Reg::Eax, object)], &[actor.raw(), mode]).await.eax
}

/// `264210` (`esi` a prop reference, `edi` an actor): the reference's track is refreshed.
pub use crate::targeting::refresh::force_prop_position_refresh;

/// `25d770` (`eax` an actor, stack 0 an object): the actor's prop reference to the object, none
/// (all ones) when it has none.
pub async fn prop_ref_get_acknowledged_by_object_index(cx: &mut AiCx<'_>, actor: impl Word, object: impl Word) -> u32 {
    crate::perception::prop_ref_get_acknowledged_by_object_index(cx, Handle::from_raw(actor.word()), object.word()).await
}

/// `2938c0` (`eax` a flock): marks the flock's objects, and whether any of them is marked (`al`).
pub async fn flock_update_activation_status(cx: &mut AiCx<'_>, flock: Handle) -> bool {
    call(cx, 0x2938c0, &[(Reg::Eax, flock.raw())], &[]).await.eax as u8 != 0
}

/// `293130` (stack 0 a flock): makes the flock's next object; its handle, none (all ones) when none is made.
/// It draws the seed, so a seam on it declares `Rng` in `writes`.
pub async fn flock_create_creature(cx: &mut AiCx<'_>, flock: Handle) -> u32 {
    call(cx, 0x293130, &[], &[flock.raw()]).await.eax
}

/// `293a20` (stack 0 a flock).
pub async fn flock_update_danger(cx: &mut AiCx<'_>, flock: Handle) {
    call(cx, 0x293a20, &[], &[flock.raw()]).await;
}

/// `294380` (`eax` a flock, stack 0 an object): hands the object on.
pub async fn boid_update(cx: &mut AiCx<'_>, flock: Handle, object: Handle) {
    call(cx, 0x294380, &[(Reg::Eax, flock.raw())], &[object.raw()]).await;
}

/// `2628f0` (stack 0 an actor, stack 1 a position key, all ones for none; `ret 8`): the actor lets go of its
/// held position (`props::third::actor_set_current_firing_position`, lane 21's port).
pub async fn actor_set_current_firing_position(cx: &mut AiCx<'_>, actor: Handle) {
    Box::pin(crate::props::third::actor_set_current_firing_position(cx, actor, u32::MAX)).await;
}

/// `262ba0` (`eax` an actor).
pub use crate::targeting::refresh::actor_perception_update;

/// `268c60` (`eax` a clump): the clump's report of a prop it has not heard.
pub async fn clump_mark_relevance(cx: &mut AiCx<'_>, clump: u32) {
    crate::clumps::upkeep::clump_mark_relevance(cx, clump);
}

/// `265d30` (stack 0 an actor, stack 1 a prop reference): the reference's priority for the actor, in
/// `xmm0` (lane 2's port, `targeting::actor_compute_prop_target_weight`, with its `after` hooks: `f265d30_scored`).
pub async fn actor_compute_prop_target_weight(cx: &mut AiCx<'_>, actor: Handle, reference: Handle) -> f32 {
    crate::targeting::f265d30_scored(cx, actor, reference.raw()).await
}

/// `1e2030` (`eax` an actor): whether the actor's weapon, its unit's bearing and the weapon
/// definition's flag `+0x12f` let it act with the weapon (`al`).
pub async fn actor_has_ranged_weapon(cx: &mut AiCx<'_>, actor: Handle) -> bool {
    call(cx, 0x1e2030, &[(Reg::Eax, actor.raw())], &[]).await.eax as u8 != 0
}

/// `1e4f90` (`ebx` an actor): the element of the nearest character tag's block at `+0x7c` (stride
/// `0x40`) the actor's style picks, as a guest pointer; zero when the character has none.
pub async fn character_definition_charge_multi_properties_get(cx: &mut AiCx<'_>, actor: Handle) -> u32 {
    call(cx, 0x1e4f90, &[(Reg::Ebx, actor.raw())], &[]).await.eax
}

/// `1e5240` (`esi` an actor): the element of the actor's character's weapon block (`1e5280`) for the
/// weapon the actor holds (`1e1f20`), as a guest pointer; zero when it holds none or the character
/// has no such element.
pub async fn actor_weapon_properties_get(cx: &mut AiCx<'_>, actor: Handle) -> u32 {
    call(cx, 0x1e5240, &[(Reg::Esi, actor.raw())], &[]).await.eax
}

/// `1b6070` (`ecx` a prop, stack 0 and 1 the low and high words of a handle, `ret 8`): whether the prop's list of
/// handles (`+0x3e`, `+0x53` of them) holds the handle (`al`).
pub async fn pursuit_area_discarded(cx: &mut AiCx<'_>, prop: u32, low: u16, high: u16) -> bool {
    call(cx, 0x1b6070, &[(Reg::Ecx, prop)], &[u32::from(low), u32::from(high)]).await.eax as u8 != 0
}

/// `1b0710` (`eax` an object, `ecx` an actor, `edx` a pointer to a float written, `esi` a pointer to another
/// written): the reach `edx` takes (16 when the object's word `+0x1fc` and the actor's `+0x26c` are both none,
/// else 100) and that times 2.25 (`esi`).
pub async fn actor_get_desired_follow_range(cx: &mut AiCx<'_>, object: u32, actor: Handle) -> (f32, f32) {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Edx), &[0])), Some(Mem::new(Slot::Reg(Reg::Esi), &[0]))];
    call_mem(cx, 0x1b0710, &[(Reg::Eax, object), (Reg::Ecx, actor.raw())], &[], &mut mem).await;
    let out = |m: &Option<Mem>| f32::from_bits(m.as_ref().expect("the block comes back").words[0]);
    (out(&mem[0]), out(&mem[1]))
}

/// `267a80` (`edx` a pointer to a point, `esi` a pointer to a start, `edi` a pointer to a direction: three
/// floats each, read; `ecx` a pointer to a float written, or none; stack 0 a pointer to a vector written, or
/// none, `ret 4`): how the point lies against the line from the start along the direction, the code in `eax`
/// (0 to 2) and the distance (`ecx`, 0 when the callee stops early). This binding passes no vector out (lane 24's
/// port, `targeting::selection::actor_perception_aiming_vector_test_blockage`).
pub async fn actor_perception_aiming_vector_test_blockage(cx: &mut AiCx<'_>, point: u32, start: u32, direction: u32, wants_distance: bool) -> (u32, f32) {
    let mut distance = 0.0f32;
    let code = crate::targeting::selection::actor_perception_aiming_vector_test_blockage(cx, point, start, direction, wants_distance.then_some(&mut distance), None);
    (code, distance)
}

/// `266640` (stack 0 an actor): the actor's step of target selection (lane 24's port,
/// `targeting::selection::actor_situation_update`).
pub use crate::targeting::selection::actor_situation_update;

/// `266540` (stack 0 an actor, `ret 4`): lane 23's; `266640` runs it once it has chosen the target.
pub use crate::targeting::scoring::actor_target_update;

/// `2662f0` (stack 0 an actor, `ret 4`): lane 23's; `266640` runs it after `266540`.
pub use crate::targeting::scoring::actor_situation_combat_status_update;

/// `267c50` (stack 0 an actor): the actor's threat and the looks of its props, one step of its update
/// (`targeting::upkeep`'s port).
pub use crate::targeting::upkeep::actor_emotion_update;

/// `296600` (`eax` a prop reference, `ecx` an actor; the float in `xmm0`): the actor's weight for the reference.
pub async fn actor_look_compute_prop_interest(cx: &mut AiCx<'_>, reference: u32, actor: Handle) -> f32 {
    call(cx, 0x296600, &[(Reg::Eax, reference), (Reg::Ecx, actor.raw())], &[]).await.float
}

/// `20e190` (`eax` a unit's object; the float in `xmm0`): the player weighting of the unit's actor, 0 for a unit
/// with no actor (`dialogue::player_weighting` answers a cached one without the call).
pub async fn dialogue_player_weighting(cx: &mut AiCx<'_>, unit: u32) -> f32 {
    call(cx, 0x20e190, &[(Reg::Eax, unit)], &[]).await.float
}

/// `267a80` (`edx` a pointer to a point, `esi` a pointer to a start, `edi` a pointer to a direction, three floats each,
/// read; `ecx` a pointer to a float written, here none; stack 0 a pointer to a vector written, or none, `ret 4`): how
/// the point lies against the line from the start along the direction, the code in `eax` (0 to 2), and the vector when
/// one is asked for (it comes in as `out`).
pub async fn f267a80_out(
    cx: &mut AiCx<'_>,
    point: [f32; 3],
    start: [f32; 3],
    direction: [f32; 3],
    out: Option<[f32; 3]>,
) -> (u32, [f32; 3]) {
    let mut mem = vec![
        Some(Mem::floats(Slot::Reg(Reg::Edx), &point)),
        Some(Mem::floats(Slot::Reg(Reg::Esi), &start)),
        Some(Mem::floats(Slot::Reg(Reg::Edi), &direction)),
    ];
    if let Some(o) = out {
        mem.push(Some(Mem::floats(Slot::Stack(0), &o)));
    }
    let ret = call_mem(cx, 0x267a80, &[(Reg::Ecx, 0)], &[0], &mut mem).await;
    let out = mem.get(3).and_then(Option::as_ref).map_or([0.0; 3], |m| m.to_floats::<3>());
    (ret.eax, out)
}

/// `268510` (no arguments): the squads' second tick pass.
pub use crate::clumps::clumps_update;

/// `2694d0` (`eax` a clump, `edx` an actor): the clump forgets the actor.
pub async fn clump_remove_actor(cx: &mut AiCx<'_>, clump: impl Word, actor: Handle) {
    crate::clumps::upkeep::clump_remove_actor(cx, clump.word(), actor).await;
}

/// `26ae30` (stack 0 an object).
pub async fn clump_handle_deleted_object(cx: &mut AiCx<'_>, object: Handle) {
    call(cx, 0x26ae30, &[], &[object.raw()]).await;
}

/// `26b230` (`ecx` a clump, `edi` an object): the clump's prop of the object, none (all ones)
/// when it has none.
pub async fn clump_get_clump_prop(cx: &mut AiCx<'_>, clump: impl Word, object: impl Word) -> u32 {
    crate::perception::clump_get_clump_prop(cx, clump.word(), object.word())
}

/// `26c120` (`eax` an actor): whether the actor can report a notice (`al`).
pub use crate::firing_positions::eval::actor_pathfinding_available;

/// `26be60` (`eax` an object): whether the unit may be aimed at for a place: false when its byte `+0x3dc` is 1
/// and the low bit of `+0x348` is set (`al`; `clumps::queries::biped_pathfinding_available`).
pub async fn biped_pathfinding_available(cx: &mut AiCx<'_>, object: u32) -> bool {
    crate::clumps::queries::biped_pathfinding_available(cx, object)
}

/// `28f8d0` (`eax` an object): the upkeep of the object a swarm-less actor holds in `other` (`1e3b60`).
pub async fn swarm_input_update(cx: &mut AiCx<'_>, object: u32) {
    call(cx, 0x28f8d0, &[(Reg::Eax, object)], &[]).await;
}

/// `1e3a00` (`edi` a unit, stack 0 a pointer to the actor's block `+0x22c`, 14 words, read and written):
/// the actor's view of its unit.
pub async fn actor_input_sample_position(cx: &mut AiCx<'_>, unit: u32, block: &mut [u32; 14]) {
    let mut mem = [Some(Mem::new(Slot::Stack(0), &*block))];
    call_mem(cx, 0x1e3a00, &[(Reg::Edi, unit)], &[], &mut mem).await;
    block.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..14]);
}

/// `267370` (stack 0 a unit; `xmm0` a float): a number the actor keeps at `+0x2cc` (lane 24's port,
/// `targeting::selection::actor_get_inherent_scariness`).
pub use crate::targeting::selection::actor_get_inherent_scariness;

/// `28e4b0` (`ecx` a target handle, `dx` its kind 1 to 3, `ebx` a pointer to a word, `edi` a pointer to
/// three floats, stack 0 a pointer to three floats): finds what a swarm object is after: whether it
/// is there, its handle, its position (stack 0) and a second vector (`edi`). The word and vectors
/// are written even when it is not there (`-1` for the handle).
pub async fn swarm_target_get_info(cx: &mut AiCx<'_>, target: u32, kind: i16) -> (bool, u32, [f32; 3], [f32; 3]) {
    let mut mem = [
        Some(Mem::new(Slot::Reg(Reg::Ebx), &[u32::MAX])),
        Some(Mem::new(Slot::Reg(Reg::Edi), &[0; 3])),
        Some(Mem::new(Slot::Stack(0), &[0; 3])),
    ];
    let ret = call_mem(cx, 0x28e4b0, &[(Reg::Ecx, target), (Reg::Edx, kind.word())], &[], &mut mem).await;
    let handle = mem[0].as_ref().expect("comes back").words[0];
    (ret.eax as u8 != 0, handle, mem[2].as_ref().expect("comes back").to_floats::<3>(), mem[1].as_ref().expect("comes back").to_floats::<3>())
}

/// `2900b0` (`eax` an object, `edi` a pointer to three floats read, `ebx` a pointer to three floats
/// written on success, stack 0 and 1 two floats): whether the object can reach the point; `out` is
/// written only when it can.
pub async fn swarm_creature_moving_jump(cx: &mut AiCx<'_>, object: u32, point: [f32; 3], out: &mut [f32; 3], near: f32, far: f32) -> bool {
    let mut mem = [Some(Mem::floats(Slot::Reg(Reg::Edi), &point)), Some(Mem::floats(Slot::Reg(Reg::Ebx), out))];
    let ret = call_mem(cx, 0x2900b0, &[(Reg::Eax, object)], &[near.to_bits(), far.to_bits()], &mut mem).await;
    *out = mem[1].as_ref().expect("comes back").to_floats::<3>();
    ret.eax as u8 != 0
}

/// `28f0e0` (`eax` a pointer to three floats, `ebx` a pointer to the `27`-word marker `b8d30` made,
/// stack 0 an object, stack 1 the marker's unit): turns the object to face along the vector.
pub async fn swarm_creature_infect(cx: &mut AiCx<'_>, direction: [f32; 3], marker: &[u32; 27], object: u32, unit: u32) {
    let mut mem = [Some(Mem::floats(Slot::Reg(Reg::Eax), &direction)), Some(Mem::new(Slot::Reg(Reg::Ebx), marker))];
    call_mem(cx, 0x28f0e0, &[], &[object, unit], &mut mem).await;
}

/// `28f290` (`eax` an object, stack 0 and 1 pointers to three floats, written): the object's aim and
/// up vectors for the swarm block, `al` whether it had them.
pub async fn swarm_action_execute_command_script(cx: &mut AiCx<'_>, object: u32, aim: &mut [f32; 3], up: &mut [f32; 3]) -> bool {
    let mut mem = [Some(Mem::floats(Slot::Stack(0), aim)), Some(Mem::floats(Slot::Stack(1), up))];
    let ret = call_mem(cx, 0x28f290, &[(Reg::Eax, object)], &[], &mut mem).await;
    *aim = mem[0].as_ref().expect("comes back").to_floats::<3>();
    *up = mem[1].as_ref().expect("comes back").to_floats::<3>();
    ret.eax as u8 != 0
}

/// `262890` (`eax` an actor, stack 0 a key): whether the key is one of the four six-byte entries the actor keeps at
/// `+0x402` (and not the none key `[0x470fa0]`).
pub async fn actor_firing_position_discarded(cx: &mut AiCx<'_>, actor: Handle, key: u32) -> bool {
    call(cx, 0x262890, &[(Reg::Eax, actor.raw())], &[key]).await.eax as u8 != 0
}

/// `26d290` (`ecx` a pointer to a scenario point, `edx` a pointer to a position record, both read for their first two
/// floats; `edi` a word; `ebx` a pointer to a word, written): whether the position is reachable from the point (`al`);
/// the word is `edi` or the word `26c590` found. `to` and `out` are guest pointers, as the caller holds them.
pub async fn sector_index_from_point_and_sector(cx: &mut AiCx<'_>, from: [u32; 4], to: u32, word: u32, out: u32) -> bool {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ecx), &from)), None];
    call_mem(cx, 0x26d290, &[(Reg::Edx, to), (Reg::Edi, word), (Reg::Ebx, out)], &[], &mut mem).await.eax as u8 != 0
}

/// `272a00` (`ecx` an actor): the actor's style, `(byte +0x32, word +0x24)`, none without one
/// (lane 5's port, `orders::actor_get_style`).
pub use crate::orders::actor_get_style;

/// `298370` (`eax` an actor).
pub async fn actor_look_update(cx: &mut AiCx<'_>, actor: Handle) {
    call(cx, 0x298370, &[(Reg::Eax, actor.raw())], &[]).await;
}

/// `1fbac0` (`ret 0x14`: stack 0 an actor, stack 1 an object, stack 2 a word mode, stack 3 a byte
/// flag, stack 4 a pointer to the six-word block `1c95d0` and `1c9c80` build, read back): tells the
/// actor of the object.
pub async fn handle_sound(cx: &mut AiCx<'_>, actor: Handle, object: Handle, a: u32, b: u32, block: [u32; 6]) {
    let mut mem = [Some(Mem::new(Slot::Stack(4), &block)), None];
    call_mem(cx, 0x1fbac0, &[], &[actor.raw(), object.raw(), a, b], &mut mem).await;
}

/// The first behaviour layer in an actor, and the bytes of one (`records::Actor`'s stack).
const ACTOR_STACK: u32 = 0x90;
const ACTOR_LAYER: u32 = 0x40;

/// Address of a live actor layer for descriptor callbacks that operate in place.
pub(crate) fn layer_address(cx: &mut AiCx, actor: Handle, layer: i16) -> u32 {
    let array = cx.mem_u32(0x004f_55f0);
    let data = cx.mem_u32(array.wrapping_add(0x44));
    data.wrapping_add(u32::from(actor.index()) * 0x888)
        .wrapping_add(ACTOR_STACK)
        .wrapping_add(ACTOR_LAYER.wrapping_mul(layer as i32 as u32))
}

/// The behaviour table's callback at `slot` (`+0x1c`, `+0x24`, `+0x28`, `+0x30`, `+0x34`) of the
/// behaviour `id` on `layer` of the actor's stack, called with `arg`: `call [[0x46eeb8 + id * 4] +
/// slot]` with the stack words the actor, the layer's address in the actor array (zero from the
/// fifth layer on) and `arg`; nothing when the descriptor has no function in the slot. The
/// local layer edits run directly in `behaviour::callbacks`.
pub async fn behaviour_hook(
    cx: &mut AiCx<'_>,
    slot: u32,
    id: i16,
    actor: Handle,
    layer: Option<i16>,
    arg: impl Word,
) {
    let descriptor = cx.mem_u32(0x0046_eeb8u32.wrapping_add((id as i32 as u32).wrapping_mul(4)));
    if descriptor == 0 || cx.mem_i16(descriptor + 2) == 0 {
        // Ranking descriptors end at +0x14. A later slot would alias another descriptor.
        return;
    }
    let function = cx.mem_u32(descriptor.wrapping_add(slot));
    let tick = cx.tick.tick;
    if function == 0 || layer.is_some_and(|index| {
        crate::behaviour::callbacks::event(function, cx, actor, index, arg.word(), tick)
    }) {
        return;
    }
    let layer_at = layer.map_or(0, |l| layer_address(cx, actor, l));
    call(cx, function, &[], &[actor.raw(), layer_at, arg.word()]).await;
}

/// `1fb7e0` (`eax` a kind word, `ecx` an actor, `edx` a pointer to five words or null, stack 0 and 1
/// two words): tells the actor's unit of an event (lane 5's recorded-animation window): a kind other
/// than `0xffff` queues the notice `20ba60` (`kind`, the actor's unit, `a`, `b`, -1) and the byte is
/// whether it was taken.
pub async fn actor_say(cx: &mut AiCx<'_>, kind: u32, actor: Handle, words: Option<[u32; 5]>, a: u32, b: u32) -> u8 {
    let mut mem = [words.map(|w| Mem::new(Slot::Reg(Reg::Edx), &w)), None];
    call_mem(cx, 0x1fb7e0, &[(Reg::Eax, kind), (Reg::Ecx, actor.raw())], &[a, b], &mut mem).await.eax as u8
}

/// `1f57f0` (`eax` an actor, `ecx` a code, `edx` a pointer to two floats, read): the actor's reaction
/// along the vector (lane 4's look and aim window).
pub async fn actor_impulse_submit(cx: &mut AiCx<'_>, actor: Handle, code: u32, v: [f32; 2]) {
    let mut mem = [Some(Mem::floats(Slot::Reg(Reg::Edx), &v)), None];
    call_mem(cx, 0x1f57f0, &[(Reg::Eax, actor.raw()), (Reg::Ecx, code)], &[], &mut mem).await;
}

/// `1e3480` (`ecx` an object): the actor of the unit or swarm object: a unit's (kinds 0 and 1) from its
/// body `+0x12c`; a swarm's (kind 0xc) from `+0x134`, else the word `+4` of the record its `+0x13a`
/// offset names; none (all ones) otherwise.
pub async fn f1e3480(cx: &mut AiCx<'_>, object: u32) -> u32 {
    call(cx, 0x1e3480, &[(Reg::Ecx, object)], &[]).await.eax
}

/// `28fa60` (`eax` a swarm object, `ecx` a pointer to three floats, read, stack 0 a pointer to the
/// `14`-word view, written): the view of the swarm object nearest the point; whether there is one (`al`).
pub async fn swarm_perception_find_sense_position(cx: &mut AiCx<'_>, swarm: u32, point: [f32; 3], block: &mut [u32; 14]) -> bool {
    let mut mem = [Some(Mem::floats(Slot::Reg(Reg::Ecx), &point)), Some(Mem::new(Slot::Stack(0), &*block))];
    let ret = call_mem(cx, 0x28fa60, &[(Reg::Eax, swarm)], &[], &mut mem).await;
    block.copy_from_slice(&mem[1].as_ref().expect("the block comes back").words[..14]);
    ret.eax as u8 != 0
}

/// `1e51a0` (`eax` an actor): the actor's character's perception block, a pointer, none when it has
/// none; the result is its range, the float at `+0x18`.
pub async fn actor_perception_properties_get(cx: &mut AiCx<'_>, actor: Handle) -> Option<f32> {
    f1e51a0_at(cx, actor, 0x18).await
}

/// `1e51a0` (`eax` an actor): the actor's character's perception block as a guest pointer, zero when
/// it has none.
pub async fn f1e51a0_block(cx: &mut AiCx<'_>, actor: Handle) -> u32 {
    call(cx, 0x1e51a0, &[(Reg::Eax, actor.raw())], &[]).await.eax
}

/// `1e51a0` and the float at `+at` of the block it finds, none when there is no block: the port
/// ([`crate::actor_tail::actor_perception_properties_get`]) over the character tags, no guest call. Perception asks it for
/// every actor and every thing it notices, and a guest call costs a crossing out and in.
pub async fn f1e51a0_at(cx: &mut AiCx<'_>, actor: Handle, at: u32) -> Option<f32> {
    let block = crate::actor_tail::actor_perception_properties_get(cx, actor)?;
    let at = at as usize;
    let word = block.get(at..at + 4).unwrap_or_else(|| panic!("sim-ai: 1e51a0: +{at:#x} is past the {}-byte element", block.len()));
    Some(f32::from_le_bytes([word[0], word[1], word[2], word[3]]))
}

/// `1e1de0` (`ecx` an actor): whether the actor is not held back from a perception pass (`al`).
pub async fn actor_in_combat(cx: &mut AiCx<'_>, actor: Handle) -> bool {
    call(cx, 0x1e1de0, &[(Reg::Ecx, actor.raw())], &[]).await.eax as u8 != 0
}

/// `26bf10` (`ecx` an object): whether the object's root takes part in the firing positions (`al`)
/// (`clumps::queries::object_pathfinding_immediate`).
pub async fn object_pathfinding_immediate(cx: &mut AiCx<'_>, object: u32) -> bool {
    crate::clumps::queries::object_pathfinding_immediate(cx, object)
}

/// `26c240` (`eax` an observation block of `0x6a` bytes, read and written, `ecx` an object): the
/// block's firing-position fields (`+0x44` to `+0x57`).
pub use crate::firing_positions::eval::prop_find_pathfinding_location_internal;

/// `26ba60` (`eax` a prop, stack 0 an actor, stack 1 a clump): whether the clump takes the prop for
/// the actor to report (`al`) (`clumps::queries::clump_prop_search_allow_vocalization`).
pub async fn clump_prop_search_allow_vocalization(cx: &mut AiCx<'_>, prop: u32, actor: Handle, clump: u32) -> bool {
    crate::clumps::queries::clump_prop_search_allow_vocalization(cx, prop, actor.raw(), clump).await
}

/// `26ba40` (`ecx` a clump, stack 0 an actor, stack 1 a prop): whether the clump takes the prop for the actor (`al`)
/// (`clumps::queries::clump_prop_found_allow_vocalization`).
pub async fn clump_prop_found_allow_vocalization(cx: &mut AiCx<'_>, clump: u32, actor: Handle, prop: u32) -> bool {
    crate::clumps::queries::clump_prop_found_allow_vocalization(cx, clump, actor.raw(), prop).await
}

/// `1f8660` (`ecx` an actor): whether the actor's byte `+0x50c` is set and its word `+0x504` is 1 (`al`).
pub async fn actor_path_executing(cx: &mut AiCx<'_>, actor: Handle) -> bool {
    call(cx, 0x1f8660, &[(Reg::Ecx, actor.raw())], &[]).await.eax as u8 != 0
}

/// `1e4290` (`eax` an actor, stack 0 a flag byte).
pub async fn actor_unit_control_boost(cx: &mut AiCx<'_>, actor: Handle, flag: bool) {
    call(cx, 0x1e4290, &[(Reg::Eax, actor.raw())], &[u32::from(flag)]).await;
}

/// `26c180` (`edx` an actor): the actor takes its place (`perception::actor_find_pathfinding_location`).
pub use crate::perception::actor_find_pathfinding_location;

/// `26bfa0` (`ecx` an object, stack 0 a pointer to a word, stack 1 a pointer to a point of four words,
/// both written): the object's place for a firing position; the word is the object's cluster or none.
/// The point is written when the object has a place (`clumps::queries::object_get_pathfinding_location`).
pub async fn object_get_pathfinding_location(cx: &mut AiCx<'_>, object: u32, point: [u32; 4]) -> (u32, [u32; 4]) {
    crate::clumps::queries::object_get_pathfinding_location(cx, object, point).await
}

/// `26bfa0` as [`object_get_pathfinding_location`], the word starting as `word` (a caller whose word is its own, which the callee may leave).
pub async fn f26bfa0_with(cx: &mut AiCx<'_>, object: u32, word: u32, point: [u32; 4]) -> (u32, [u32; 4]) {
    let mut mem = [Some(Mem::new(Slot::Stack(0), &[word])), Some(Mem::new(Slot::Stack(1), &point))];
    call_mem(cx, 0x26bfa0, &[(Reg::Ecx, object)], &[0, 0], &mut mem).await;
    let word = mem[0].as_ref().expect("the word comes back").words[0];
    let w = &mem[1].as_ref().expect("the point comes back").words;
    (word, [w[0], w[1], w[2], w[3]])
}

/// `f1070` (`ebx` an object, stack 0 zero, stack 1 a pointer to a word, stack 2 a pointer to a point of three words,
/// stack 3 and 4 pointers to words, all written, `ret 0x14`): a vehicle's place for `26bfa0`: the cluster word, the point,
/// and the two words `210420` takes. Each word comes in as none; the point is the callee's to fill.
pub async fn vehicle_find_pathfinding_location(cx: &mut AiCx<'_>, object: u32) -> ([u32; 4], [u32; 3]) {
    let mut mem = [
        Some(Mem::new(Slot::Stack(1), &[u32::MAX])),
        Some(Mem::new(Slot::Stack(2), &[0; 3])),
        Some(Mem::new(Slot::Stack(3), &[u32::MAX])),
        Some(Mem::new(Slot::Stack(4), &[u32::MAX])),
    ];
    call_mem(cx, 0xf1070, &[(Reg::Ebx, object)], &[0, 0, 0, 0, 0], &mut mem).await;
    place_blocks(&mem)
}

/// `dfdb0` (`eax` an object, stack 0 zero, stack 1 to 4 as `f1070`'s, `ret 0x14`): a biped's place for `26bfa0`.
pub async fn biped_find_pathfinding_location(cx: &mut AiCx<'_>, object: u32) -> ([u32; 4], [u32; 3]) {
    let mut mem = [
        Some(Mem::new(Slot::Stack(1), &[u32::MAX])),
        Some(Mem::new(Slot::Stack(2), &[0; 3])),
        Some(Mem::new(Slot::Stack(3), &[u32::MAX])),
        Some(Mem::new(Slot::Stack(4), &[u32::MAX])),
    ];
    call_mem(cx, 0xdfdb0, &[(Reg::Eax, object)], &[0, 0, 0, 0, 0], &mut mem).await;
    place_blocks(&mem)
}

/// The four blocks of `f1070` and `dfdb0` as `([cluster word, stack 3's word, stack 4's word, 0], point)`.
fn place_blocks(mem: &[Option<Mem>]) -> ([u32; 4], [u32; 3]) {
    let w = |i: usize| mem[i].as_ref().expect("the block comes back").words.clone();
    let p = w(1);
    ([w(0)[0], w(2)[0], w(3)[0], 0], [p[0], p[1], p[2]])
}

/// `210420` (`eax` a pointer to a point of four words, written, `ecx` a word, `esi` a pointer to a point of three
/// words, stack 0 a word, `ret 4`): puts the point in the place the words name, or the point itself and word none
/// when they name no place (`al` set, unused).
pub async fn ai_point3d_new(cx: &mut AiCx<'_>, out: [u32; 4], word: u32, point: [u32; 3], at: u32) -> [u32; 4] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Eax), &out)), Some(Mem::new(Slot::Reg(Reg::Esi), &point))];
    call_mem(cx, 0x210420, &[(Reg::Ecx, word)], &[at], &mut mem).await;
    let w = &mem[0].as_ref().expect("the point comes back").words;
    [w[0], w[1], w[2], w[3]]
}

/// `1f4460` (`ebx` an actor, stack 0 a pointer to a point of four words, stack 1 the word `26bfa0` found,
/// stack 2 an object, stack 3 a flag): points the actor at the place; whether it took it (`al`).
pub async fn actor_move_to_point(cx: &mut AiCx<'_>, actor: Handle, point: [u32; 4], word: u32, object: u32, flag: u32) -> bool {
    let mut mem = [Some(Mem::new(Slot::Stack(0), &point))];
    call_mem(cx, 0x1f4460, &[(Reg::Ebx, actor.raw())], &[0, word, object, flag], &mut mem).await.eax as u8 != 0
}

/// `1caa40` (`eax` an object, `esi` a pointer to three floats, written): the object's position as a
/// unit's marker has it.
pub async fn ai_get_center_of_mass(cx: &mut AiCx<'_>, object: u32) -> [f32; 3] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &[0; 3]))];
    call_mem(cx, 0x1caa40, &[(Reg::Eax, object)], &[], &mut mem).await;
    mem[0].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `1fa7f0` (no arguments): the structure bsp's first element at `+0xc8` when its count (`+0xc4`) is above
/// zero, else 0 (`eax`).
pub async fn global_pathfinding_data_get(cx: &mut AiCx<'_>) -> u32 {
    call(cx, 0x1fa7f0, &[], &[]).await.eax
}

/// `26d0e0` (`eax` a pointer to three floats read, `edx` a pointer to a point of four words, written, stack 0
/// the word `1fa7f0` returned): the place a position has in the structure bsp; `eax` is its cluster word.
pub async fn sector_index_from_point(cx: &mut AiCx<'_>, position: [f32; 3], bsp: u32) -> (u32, [u32; 4]) {
    crate::firing_positions::eval::sector_index_from_point(cx, position, bsp).await
}

/// `263810` (`eax` the view of `14` words, `ecx` a point of three floats, stack 0 an actor, stack 1 a pointer to the
/// view's `+0xc` (its object position), stack 2 the mode 2, stack 3 a mode word, stack 4 a flag, stack 5 a word):
/// whether the actor's look at the point is taken (`eax`).
#[allow(clippy::too_many_arguments)]
pub async fn actor_visibility_at_point(
    cx: &mut AiCx<'_>,
    actor: Handle,
    point: [f32; 3],
    eye: &[u32; 14],
    mode: u32,
    flag: bool,
    word: u32,
) -> u32 {
    let view_at = [eye[3], eye[4], eye[5]].map(f32::from_bits);
    let seen = crate::targeting::refresh::actor_visibility_at_point(cx, actor, point, eye, Some(view_at), 2, mode as u16, flag, word).await;
    u32::from(seen)
}

/// `268700` (`eax` a clump): the clump's per-tick pass over its props and actors.
pub use crate::clumps::upkeep::clump_remove_dead_references;

/// `268840` (no arguments): the clump array's own pass, once a second.
pub use crate::clumps::upkeep::clumps_update_state;

/// `269870` (`eax` a clump): the clump's first aging pass.
pub use crate::clumps::upkeep::clump_update_perception;

/// `26a210` (`eax` a clump): the clump's second aging pass.
pub async fn clump_refresh_props(cx: &mut AiCx<'_>, clump: u32) {
    call(cx, 0x26a210, &[(Reg::Eax, clump)], &[]).await;
}

/// `26b290` (stack 0 a clump): the clump's third aging pass.
pub async fn clump_update_behavior_state(cx: &mut AiCx<'_>, clump: u32) {
    call(cx, 0x26b290, &[], &[clump]).await;
}

/// `1e18f0` (`ecx` and `edx` two words, stack 0 and 1 two words, `ret 8`): the unit-side notice `1ca260` forwards.
pub async fn actor_handle_weapon_trade(cx: &mut AiCx<'_>, ecx: u32, edx: u32, stack: [u32; 2]) {
    call(cx, 0x1e18f0, &[(Reg::Ecx, ecx), (Reg::Edx, edx)], &stack).await;
}

/// `290250` (seven stack words, `ret 0x1c`): the swarm table's entry `1ca290` forwards its call to; `eax`.
pub use crate::swarms::swarm_spawner_new;

/// `2902b0` (eight stack words, `ret 0x20`): a swarm spawned from the spawner the eighth word indexes, with the
/// seven words `290250` was given; `eax`.
pub async fn swarm_spawner_new_at_index(cx: &mut AiCx<'_>, words: [u32; 8]) -> u32 {
    call(cx, 0x2902b0, &[], &words).await.eax
}

/// `1fc350` (`ebx` an object, stack 0 a pointer to the payload of a control link, written; `ret 4`): lets go of
/// what a link of kind 4 or 5 holds.
pub async fn f1fc350(cx: &mut AiCx<'_>, object: u32, payload: &mut [u32]) {
    let mut mem = [Some(Mem::new(Slot::Stack(0), payload))];
    call_mem(cx, 0x1fc350, &[(Reg::Ebx, object)], &[], &mut mem).await;
    payload.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..payload.len()]);
}

/// `1f03e0` (`eax` a pointer to the payload of a control link, written): the payload of a kind 1 link.
pub async fn f1f03e0(cx: &mut AiCx<'_>, payload: &mut [u32]) {
    payload_call(cx, 0x1f03e0, payload).await;
}

/// `1ec570` (`eax` a pointer to the payload of a control link, written): the payload of a kind 3 link.
pub async fn f1ec570(cx: &mut AiCx<'_>, payload: &mut [u32]) {
    payload_call(cx, 0x1ec570, payload).await;
}

/// `1eb640` (`eax` a pointer to the payload of a control link, written): the payload of a kind 6 link.
pub async fn f1eb640(cx: &mut AiCx<'_>, payload: &mut [u32]) {
    payload_call(cx, 0x1eb640, payload).await;
}

async fn payload_call(cx: &mut AiCx<'_>, addr: u32, payload: &mut [u32]) {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Eax), payload))];
    call_mem(cx, addr, &[], &[], &mut mem).await;
    payload.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..payload.len()]);
}

/// `1fc2f0` (`eax` a pointer to the payload of a control link, written, `edx` a pointer to three floats, stack 0 a
/// flag byte, `ret 4`): the payload of a kind 4 (flag clear) or kind 5 link at the position.
pub async fn f1fc2f0(cx: &mut AiCx<'_>, payload: &mut [u32], position: [f32; 3], flag: bool) {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Eax), payload)), Some(Mem::floats(Slot::Reg(Reg::Edx), &position))];
    call_mem(cx, 0x1fc2f0, &[], &[u32::from(flag)], &mut mem).await;
    payload.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..payload.len()]);
}

/// `1c3770` (stack 0 an object, stack 1 a flag, `ret 8`): the object's attachment is refreshed after its control link
/// changed to or from kind 3, 4 or 5.
pub async fn havok_object_rebuild(cx: &mut AiCx<'_>, object: u32, flag: bool) {
    call(cx, 0x1c3770, &[], &[object, u32::from(flag)]).await;
}

/// `200240` (`eax` a word, stack 0 a word, `ret 4`): what `1ca9f0` forwards to with the AI on.
pub async fn actor_handle_projectile_impact(cx: &mut AiCx<'_>, first: u32, second: u32) {
    call(cx, 0x200240, &[(Reg::Eax, first)], &[second]).await;
}

/// `290bf0` (`eax` a swarm): the swarm's lifecycle step for its first object (`1e1150` calls it after a team change).
pub async fn swarm_set_team(cx: &mut AiCx<'_>, swarm: u32) {
    call(cx, 0x290bf0, &[(Reg::Eax, swarm)], &[]).await;
}

/// `28e2b0` (`eax` a swarm): the swarm's objects take the flag `1e2a00` asks for.
pub async fn swarm_kill(cx: &mut AiCx<'_>, swarm: u32) {
    call(cx, 0x28e2b0, &[(Reg::Eax, swarm)], &[]).await;
}

/// `268810` (`eax` a clump): the clump is in use (byte `+0x1c` 1, word `+0x24` 1).
pub async fn clump_activate(cx: &mut AiCx<'_>, clump: u32) {
    crate::clumps::upkeep::clump_activate(cx, clump);
}

/// `203360` (stack 0 a squad): the squad's per-member reset.
pub async fn squad_update_status(cx: &mut AiCx<'_>, squad: u32) {
    call(cx, 0x203360, &[], &[squad]).await;
}

/// `1e1150` (`eax` an actor, `cx` a team): sets the actor's team (`+0x24`) and tells its unit or swarm.
pub async fn actor_set_team(cx: &mut AiCx<'_>, actor: Handle, team: u16) {
    call(cx, 0x1e1150, &[(Reg::Eax, actor.raw()), (Reg::Ecx, team.word())], &[]).await;
}

/// `1e1250` (stack 0 an actor): the actor's unit-side attach after `1e0d50` swapped the driven unit.
pub async fn actor_detach_from_unit(cx: &mut AiCx<'_>, actor: Handle) {
    call(cx, 0x1e1250, &[], &[actor.raw()]).await;
}

/// `204390` (`ebx` a squad index, or none): whether the squad is one the hand-off of the structure bsp
/// keeps (`al`).
pub async fn squad_runtime_within_structure_bsp(cx: &mut AiCx<'_>, squad: u32) -> bool {
    call(cx, 0x204390, &[(Reg::Ebx, squad)], &[]).await.eax as u8 != 0
}

/// `203cc0` (`edx` a squad index): clears the squad's flag bit 7 and takes it off the bsp it was handed to.
pub async fn squad_deactivate(cx: &mut AiCx<'_>, squad: u32) {
    call(cx, 0x203cc0, &[(Reg::Edx, squad)], &[]).await;
}

/// `203d70` (stack 0 an actor, stack 1 a squad index, stack 2 a flag): puts the actor into the squad.
pub async fn squad_attach_actor(cx: &mut AiCx<'_>, actor: Handle, squad: u32, flag: u32) {
    call(cx, 0x203d70, &[], &[actor.raw(), squad, flag]).await;
}

/// `1e5450` (`ecx` an actor, stack 0 a weapon definition tag; `ret 4`): the element of its character's block at
/// tag `+0xe4` (stride `0xb4`, key `+4`) for the definition, searched along the character's parent chain, as a
/// guest pointer; zero when none has one.
pub async fn character_vehicle_properties_get(cx: &mut AiCx<'_>, actor: Handle, definition: u32) -> u32 {
    call(cx, 0x1e5450, &[(Reg::Ecx, actor.raw())], &[definition]).await.eax
}

/// `210c90` (`eax` a pointer to a position record of four words, `ebx` a pointer to three floats, `edi` a pointer
/// to three floats, written): the vector from the second to the first, or the record's own when its word `+0xc`
/// is not none.
pub async fn f210c90(cx: &mut AiCx<'_>, record: [u32; 4], from: [f32; 3]) -> [f32; 3] {
    crate::path::refs::f210c90(cx, super::game::located(record), from).await
}

/// `d0e00` (`eax` an object, `xmm0` a float): sets the object's body flags and the float `+0x2b8` (`xmm0` times `0.25`).
pub async fn unit_active_camouflage_disable(cx: &mut AiCx<'_>, object: u32, value: f32) {
    let mut args = crate::entry::Args::none();
    args.regs[Reg::Eax as usize] = object;
    args.xmm0 = value.to_bits();
    let st = super::Stores { ai: &mut *cx.ai, objects: &mut *cx.objects, rng: &mut *cx.rng };
    cx.host.callout(0xd0e00, &mut args, st).await;
}

/// `28e090` (stack 0 an actor, stack 1 a swarm): makes the actor the swarm's.
pub async fn actor_attach_swarm(cx: &mut AiCx<'_>, actor: Handle, swarm: u32) {
    call(cx, 0x28e090, &[], &[actor.raw(), swarm]).await;
}

/// `28dab0` (stack 0 a character, stack 1 a scenario placement): makes the swarm of the placement, none when the
/// swarm array is full.
pub async fn swarm_place(cx: &mut AiCx<'_>, character: u32, placement: u32) -> u32 {
    call(cx, 0x28dab0, &[], &[character, placement]).await.eax
}

/// What `2036c0` answers: its two bytes and its float.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CharacterValue {
    /// The byte `esi` points at.
    pub has: bool,
    /// The byte the stack pointer names.
    pub other: bool,
    /// The float `edi` points at.
    pub value: f32,
}

/// `2036c0` (`ecx` a character, stack 0 a key word, stack 1 a pointer to a byte, `esi` a pointer to a byte,
/// `edi` a pointer to a float, `ret 8`): the character's value for the key by the game's difficulty.
pub async fn major_upgrade_chance(cx: &mut AiCx<'_>, character: u32, key: u16) -> CharacterValue {
    let mut mem = [
        Some(Mem::new(Slot::Stack(1), &[0])),
        Some(Mem::new(Slot::Reg(Reg::Esi), &[0])),
        Some(Mem::new(Slot::Reg(Reg::Edi), &[0])),
    ];
    call_mem(cx, 0x2036c0, &[(Reg::Ecx, character)], &[key.word()], &mut mem).await;
    let w = |i: usize| mem[i].as_ref().expect("the block comes back").words[0];
    CharacterValue { other: w(0) as u8 != 0, has: w(1) as u8 != 0, value: f32::from_bits(w(2)) }
}

/// `203900` (`ecx` a squad index, stack 0 a float): whether the squad takes the character up a step at the float.
pub async fn squad_consider_major_upgrade(cx: &mut AiCx<'_>, squad: u32, value: f32) -> bool {
    call(cx, 0x203900, &[(Reg::Ecx, squad)], &[value.word()]).await.eax as u8 != 0
}

/// `1f34b0` (`eax` an actor, `edx` a pointer to three floats, `esi` a pointer to three floats, stack 0 a float,
/// stack 1 a word): gives the actor's unit a push along the direction, from the position.
pub async fn actor_set_persistent_movement_override(cx: &mut AiCx<'_>, actor: Handle, direction: [f32; 3], position: [f32; 3], speed: f32, word: u32) {
    let mut mem = [Some(Mem::floats(Slot::Reg(Reg::Edx), &direction)), Some(Mem::floats(Slot::Reg(Reg::Esi), &position))];
    call_mem(cx, 0x1f34b0, &[(Reg::Eax, actor.raw())], &[speed.word(), word], &mut mem).await;
}

/// `295e60` (stack 0 a structure bsp index): the flocks' pass for the bsp the hand-off chose.
pub async fn environment_objects_fix_runtime_references(cx: &mut AiCx<'_>, bsp: i32) {
    call(cx, 0x295e60, &[], &[bsp as u32]).await;
}

/// `210280` (no arguments): the scenario's AI points are refreshed for the loaded bsp.
pub use crate::path::refs::ai_refresh_reference_frames;

/// `292f10` (no arguments): the scenario's flocks are made for the loaded bsp.
pub async fn flocks_initialize_for_new_structure_bsp(cx: &mut AiCx<'_>) {
    call(cx, 0x292f10, &[], &[]).await;
}

/// `292f60` (no arguments): the flocks' tick.
pub async fn flocks_dispose_from_old_structure_bsp(cx: &mut AiCx<'_>) {
    call(cx, 0x292f60, &[], &[]).await;
}

/// `204d30` (`eax` a squad or none, `ecx` a pointer to the three-word iterator, written): the first
/// actor of the squad, or of the detached list for none (`[iterator + 8]`).
pub async fn squad_actor_iterator_new(cx: &mut AiCx<'_>, squad: u32) -> u32 {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ecx), &[0; 3])), None];
    call_mem(cx, 0x204d30, &[(Reg::Eax, squad)], &[], &mut mem).await;
    mem[0].as_ref().expect("the block comes back").words[2]
}

/// `1e2990` (`ecx` an actor, stack 0 a flag): the actor is let go.
pub async fn actor_erase(cx: &mut AiCx<'_>, actor: u32, flag: u32) {
    call(cx, 0x1e2990, &[(Reg::Ecx, actor)], &[flag]).await;
}

/// `1fc210` (`eax` an object, stack 0 an actor): the actor is told of the object.
pub async fn actor_handle_bump(cx: &mut AiCx<'_>, object: u32, actor: u32) {
    call(cx, 0x1fc210, &[(Reg::Eax, object)], &[actor]).await;
}

/// `1e28b0` (`eax` an actor): the actor's weapon check.
pub async fn actor_handle_stun(cx: &mut AiCx<'_>, actor: u32) {
    call(cx, 0x1e28b0, &[(Reg::Eax, actor)], &[]).await;
}

/// `1e17d0` (`ebx` an actor, stack 0 an object): the actor lets go of the object.
pub async fn actor_handle_deleted_object(cx: &mut AiCx<'_>, actor: u32, object: u32) {
    call(cx, 0x1e17d0, &[(Reg::Ebx, actor)], &[object]).await;
}

/// `205320` (stack 0 an object): the squads let go of the object.
pub async fn squads_handle_deleted_unit(cx: &mut AiCx<'_>, object: u32) {
    call(cx, 0x205320, &[], &[object]).await;
}

/// `210020` (stack 0 an object): the object's dialogue entries are dropped.
pub use crate::path::refs::ai_dialogue_queue_handle_object_deleted;

/// `290b90` (stack 0 an object): the swarm spawners let go of the object.
pub async fn swarm_spawners_handle_deleted_object(cx: &mut AiCx<'_>, object: u32) {
    crate::swarms::swarm_spawners_handle_deleted_object(cx, object);
}

/// `201a50` (`eax` a handle, `ecx` an object): the squad entry of a vehicle's passenger is dropped.
pub async fn squad_remove_vehicle(cx: &mut AiCx<'_>, handle: u32, object: u32) {
    call(cx, 0x201a50, &[(Reg::Eax, handle), (Reg::Ecx, object)], &[]).await;
}

/// `2103d0` (`edx` an object): the object leaves the vocalisations.
pub async fn ai_reference_frame_handle_deleted_object(cx: &mut AiCx<'_>, object: u32) {
    crate::path::refs::ai_reference_frame_handle_deleted_object(cx, object);
}

/// `20f8b0` (`ebx` a vocalisation, stack 0 the address of a dialogue globals entry): takes the vocalisation out of
/// the entry's list (`+0x7d0`, the links at `+0x50`) and counts it off (`+0x7d4`); whether it was in the list (`al`).
pub async fn queue_remove_record(cx: &mut AiCx<'_>, entry_at: u32, vocalisation: u32) -> bool {
    call(cx, 0x20f8b0, &[(Reg::Ebx, vocalisation)], &[entry_at]).await.eax as u8 != 0
}

/// `20fe20` (stack 0 the address of a dialogue globals entry): drops the vocalisations of the entry's list whose
/// byte `+0x48` is set, letting go of what they hold.
pub async fn multi_deletion_remove_marked(cx: &mut AiCx<'_>, entry_at: u32) {
    call(cx, 0x20fe20, &[], &[entry_at]).await;
}

/// The clump class table's functions `26b630` to `26b750` (stack 0 a clump, stack 1 a pointer to the thirteen class
/// counts, stack 2 a pointer to the thirteen cumulative ones, both divided by the clump's actor count): the word each
/// leaves in `ax`.
///
/// `26b630` (clump table entry 0): clears the clump's actor count; `0xffff` for none.
pub async fn clump_state_idle_next_state(cx: &mut AiCx<'_>, clump: u32, counts: &mut [f32; 13], cumulative: &mut [f32; 13]) -> u16 {
    // `clumps::queries::clump_state_idle_next_state`: the entry's floats are not read.
    let _ = (counts, cumulative);
    crate::clumps::queries::clump_state_idle_next_state(cx, clump)
}

/// `26b660` (clump table entry 1): as `26b630`, for state 1.
pub async fn clump_state_postcombat_next_state(cx: &mut AiCx<'_>, clump: u32, counts: &mut [f32; 13], cumulative: &mut [f32; 13]) -> u16 {
    let _ = (counts, cumulative);
    crate::clumps::queries::clump_state_postcombat_next_state(cx, clump)
}

/// `26b6b0` (clump table entry 2): as `26b630`, for state 2.
pub async fn clump_state_searching_next_state(cx: &mut AiCx<'_>, clump: u32, counts: &mut [f32; 13], cumulative: &mut [f32; 13]) -> u16 {
    // `clumps::queries::clump_state_searching_next_state` over the entry the port holds.
    let _ = (cx, clump, counts);
    if cumulative[2] == 0.0 { 1 } else { 0xffff }
}

/// `26b700` (clump table entry 3): as `26b630`, for state 3.
pub async fn clump_state_attacking_next_state(cx: &mut AiCx<'_>, clump: u32, counts: &mut [f32; 13], cumulative: &mut [f32; 13]) -> u16 {
    // `clumps::queries::clump_state_attacking_next_state` over the entry the port holds.
    let _ = (cx, clump, counts);
    if cumulative[2] == 0.0 {
        1
    } else if cumulative[5] == 0.0 {
        2
    } else {
        0xffff
    }
}

/// `26b6e0` (the promotion test of clump table entry 1, `al`): whether a clump of a lower state moves up to state 2.
pub async fn clump_state_searching_override(cx: &mut AiCx<'_>, clump: u32, counts: &mut [f32; 13], cumulative: &mut [f32; 13]) -> bool {
    // `clumps::queries::clump_state_searching_override` over the entry the port holds.
    let _ = (cx, clump, counts);
    cumulative[3] > 0.0
}

/// `26b750` (the promotion test of clump table entry 2, `al`): whether a clump of a lower state moves up to state 3.
pub async fn clump_state_attacking_override(cx: &mut AiCx<'_>, clump: u32, counts: &mut [f32; 13], cumulative: &mut [f32; 13]) -> bool {
    // `clumps::queries::clump_state_attacking_override` over the entry the port holds.
    let _ = (cx, clump, counts);
    cumulative[5] > 0.0
}

/// `25f7b0` (stack 0 an actor, stack 1 a context, stack 2 a candidate; `ret 0xc`): the candidate's
/// extra scoring for a context whose kind word is 5 (`props::first::firing_position_compute_line_of_sight`).
pub async fn firing_position_compute_line_of_sight(cx: &mut AiCx<'_>, actor: Handle, ctx: u32, cand: u32) {
    crate::props::first::firing_position_compute_line_of_sight(cx, actor.raw(), ctx, cand).await;
}

/// The first callback table's row at `function` (`0x44ad94`), called as `260060` calls it: stack 0 the actor,
/// stack 1 the context (`edi`), stack 2 the flag, stack 3 the candidate (`ebx`). Every row is a port
/// (`perception::pre_evaluator_global`, `props::first`).
pub async fn props_first_table(cx: &mut AiCx<'_>, function: u32, ctx: u32, cand: u32, actor: Handle, flag: u32) {
    use crate::props::first as p;
    let (a, n) = (actor.raw(), flag as i16);
    match function {
        0x25dd50 => crate::perception::pre_evaluator_global(cx, actor, ctx, n, cand).await,
        0x25e430 => p::pre_evaluator_cornering(cx, a, ctx, n, cand).await,
        0x25e780 => p::pre_evaluator_uncover(cx, a, ctx, n, cand),
        0x25e800 => p::pre_evaluator_pursuit(cx, a, ctx, n, cand).await,
        0x25eb00 => p::pre_evaluator_hint_plane(cx, a, ctx, n, cand),
        0x25eb70 => p::pre_evaluator_panic(cx, a, ctx, n, cand),
        0x25ec90 => p::pre_evaluator_guard(cx, a, ctx, n, cand),
        0x25ed60 => p::pre_evaluator_postsearch(cx, a, ctx, n, cand),
        0x25edd0 => p::pre_evaluator_hide(cx, a, ctx, n, cand),
        0x25eea0 => p::pre_evaluator_attack(cx, a, ctx, n, cand).await,
        0x25f290 => p::pre_evaluator_combatmove(cx, a, ctx, n, cand).await,
        _ => panic!("sim-ai: 0x{function:x} is not a row of the first props table (0x44ad94)"),
    }
}

/// `29e050` (`eax` a pointer to the point the look starts at, `ebx` an actor's word `+0x26c`, stack 0 a
/// pointer to the position record to look at, stack 1 its second word, stack 2 a pointer to the look's
/// result block; `ret 0xc`): whether the position is seen. Both blocks are in guest memory already.
pub async fn path_3d_available(cx: &mut AiCx<'_>, start: u32, ebx: u32, position: u32, second: u32, result: u32) -> bool {
    call(cx, 0x29e050, &[(Reg::Eax, start), (Reg::Ebx, ebx)], &[position, second, result]).await.eax as u8 != 0
}

/// `204ec0` (`dx` a squad's word, `esi` a pointer to an iterator of five words, written; stack 0 a mode, stack 1 a
/// flag): starts the walk over the scenario positions the squad's actors may take.
pub async fn squad_area_iterator_new(cx: &mut AiCx<'_>, squad: u16, mode: u32, flag: u32) -> [u32; 5] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &[0; 5]))];
    call_mem(cx, 0x204ec0, &[(Reg::Edx, u32::from(squad))], &[mode, flag], &mut mem).await;
    let w = &mem[0].as_ref().expect("the block comes back").words;
    [w[0], w[1], w[2], w[3], w[4]]
}

/// `205010` (`edx` a pointer to the iterator `204ec0` made, read and written; no stack arguments): steps it. `ax` is
/// the next position's index, all ones when the walk is over; the iterator's words at `+2` and `+6` are then the
/// element and the block of that position.
pub async fn squad_area_iterator_next(cx: &mut AiCx<'_>, iterator: [u32; 5]) -> (u16, [u32; 5]) {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Edx), &iterator))];
    let ret = call_mem(cx, 0x205010, &[], &[], &mut mem).await;
    let w = &mem[0].as_ref().expect("the block comes back").words;
    (ret.eax as u16, [w[0], w[1], w[2], w[3], w[4]])
}

/// `260160` (`eax` a candidate entry, `ecx` a query, `esi` an actor): whether the candidate holds (`al`). The
/// entry and the query are guest addresses (`props::second::firing_position_forced_evaluation`).
pub async fn firing_position_forced_evaluation(cx: &mut AiCx<'_>, candidate: u32, query: u32, actor: Handle) -> bool {
    crate::props::second::firing_position_forced_evaluation(cx, candidate, query, actor).await != 0
}

/// `2605d0` (`edi` an actor, `ebx` a query, stack 0 a pointer to an entry of `0x78` bytes the best candidate is copied
/// to or none, stack 1 a pointer to the word the position's holder is put in or none, stack 2 a path scratch buffer
/// (`1caae0`'s), stack 3 a pointer to a byte; `ret 0x10`): the position the query settles the actor on, all ones for
/// none (`props::second::actor_select_firing_position`). The entry, the word, the buffer and the byte are guest addresses.
pub use crate::props::second::actor_select_firing_position;

/// `260670` (stack 0 an actor, stack 1 a query, stack 2 a candidate array of entries of `0x78` bytes, stack 3 their
/// count, stack 4 a pointer to an entry the best is copied to or none, stack 5 a pointer to the word the holder is
/// put in or none, stack 6 a path scratch buffer, stack 7 a pointer to a byte; `ret 0x20`): the position key the
/// search settles on (`props::second::actor_select_firing_position_internal`). Every pointer is a guest address.
#[allow(clippy::too_many_arguments)]
pub async fn actor_select_firing_position_internal(
    cx: &mut AiCx<'_>,
    actor: Handle,
    query: u32,
    candidates: u32,
    count: u32,
    best: u32,
    holder: u32,
    scratch: u32,
    flag: u32,
) -> u32 {
    crate::props::second::actor_select_firing_position_internal(cx, actor, query, candidates, count, best, holder, scratch, flag).await
}

/// `262a30` (stack 0 a position key; `ret 4`): the actor that holds the position in the sight cache, all ones when
/// none does.
pub use crate::targeting::refresh::firing_position_get_owner;

/// `262b40` (stack 0 a position key; `ret 4`): where the position is: a pointer to its `0x20` bytes in the
/// scenario's firing-set block (a firing set's dynamic ones for a key with bit 31 set), zero when there is none.
pub async fn firing_position_ref_get_definition(cx: &mut AiCx<'_>, position: u32) -> u32 {
    crate::targeting::refresh::firing_position_ref_get_definition(cx, position)
}

/// `267840` (`eax` a prop reference, stack 0 an actor, stack 1 a pointer to three floats, written; `ret 8`): whether
/// the actor may take the reference's place, and the place (lane 24's port, `targeting::selection::actor_perception_friend_prop_is_attacking`; the
/// place starts as zeros).
pub async fn actor_perception_friend_prop_is_attacking(cx: &mut AiCx<'_>, reference: u32, actor: Handle) -> (bool, [f32; 3]) {
    let mut place = [0.0f32; 3];
    let ok = crate::targeting::selection::actor_perception_friend_prop_is_attacking(cx, reference, actor, &mut place).await;
    (ok, place)
}

/// `1f4280` (stack 0 an actor; `ret 4`): the actor's unit lets go of the position it was sent to.
pub async fn actor_move_halt(cx: &mut AiCx<'_>, actor: Handle) {
    call(cx, 0x1f4280, &[], &[actor.raw()]).await;
}

/// `1f46f0` (stack 0 an actor, stack 1 a mode, stack 2 a position key, stack 3 a word, stack 4 a flag; `ret 0x14`):
/// whether the actor's unit takes the order to the position (`al`).
pub async fn actor_move_to_firing_position_internal(cx: &mut AiCx<'_>, actor: Handle, mode: u32, position: u32, word: u32, flag: u32) -> bool {
    call(cx, 0x1f46f0, &[], &[actor.raw(), mode, position, word, flag]).await.eax as u8 != 0
}

/// `29db90` (`eax` an element, `edx` a block, `esi` a pointer to the query's block at `+0x6a0`): the query takes the
/// block's element into its list of places. `block_at` is a guest address.
pub async fn flight_evaluation_cache_add_area(cx: &mut AiCx<'_>, block_at: u32, element: u32, block: u32) {
    call(cx, 0x29db90, &[(Reg::Eax, element), (Reg::Edx, block), (Reg::Esi, block_at)], &[]).await;
}

/// `2683f0` (`eax` a prop reference, `ebx` an actor, stack 0 a word): how fast the actor lets the
/// reference's observation pass (`xmm0`), `clumps::upkeep`'s port.
pub use crate::clumps::upkeep::get_awareness_delta;

/// `2684f0` (`eax` an actor): the state word of the track of the actor's reference `+0x338` (`ax`),
/// zero when it has none, `clumps::upkeep`'s port.
pub use crate::clumps::upkeep::target_get_prop_class;

/// `263d30` (`eax` an actor): 2 when the actor's word `+0x86` is 3 or more, else 1 when its word `+0x84`
/// is 4 or more, else 0 (`eax`).
pub async fn actor_get_perception_knowledge(cx: &mut AiCx<'_>, actor: Handle) -> i16 {
    crate::targeting::refresh::actor_get_perception_knowledge(cx, actor)
}

/// `26aaf0` (stack 0 a clump's record, stack 1 a prop): takes the prop out of the clump.
pub use crate::clumps::membership::clump_delete_prop;

/// `26b1d0` (`eax` an actor): the actor's prop references are given to the clump they join.
pub async fn actor_remove_unacknowledged_prop_refs(cx: &mut AiCx<'_>, actor: Handle) {
    crate::clumps::membership::actor_remove_unacknowledged_prop_refs(cx, actor.raw()).await;
}

/// `26b120` (`eax` a clump, `edi` an object): the prop of the clump that holds the object (a swarm
/// object counts as its swarm's first element), none when it has none (`eax`).
pub async fn clump_get_prop_datum(cx: &mut AiCx<'_>, clump: u32, object: u32) -> u32 {
    crate::clumps::membership::clump_get_prop_datum(cx, clump, object)
}

/// `26abd0` (`esi` a prop reference's record): takes the reference out of its actor's list.
pub use crate::clumps::membership::actor_remove_prop_ref;

/// `26ac60` (`ecx` a prop reference's record): takes the reference out of its prop's list.
pub async fn clump_remove_prop_ref(cx: &mut AiCx<'_>, reference: u32) {
    crate::clumps::membership::clump_remove_prop_ref(cx, reference);
}

/// `26a8d0` (`eax` a prop): makes a prop reference for the prop; its handle, none when the array is full (`eax`).
pub async fn clump_new_prop_ref(cx: &mut AiCx<'_>, prop: u32) -> u32 {
    crate::clumps::membership::clump_new_prop_ref(cx, prop)
}

/// `26aa40` (`eax` an actor, `edx` a prop reference): puts the reference in the actor's list.
pub async fn actor_add_prop_ref(cx: &mut AiCx<'_>, actor: Handle, reference: u32) {
    crate::clumps::membership::actor_add_prop_ref(cx, actor.raw(), reference).await;
}

/// `26a860` (`eax` a prop's record, `ebx` a clump): a copy of the prop for the clump; its handle, none when the array
/// is full (`eax`).
pub async fn f26a860(cx: &mut AiCx<'_>, prop: u32, clump: u32) -> u32 {
    let src = crate::l2::prop(cx.ai, prop).bytes.to_vec();
    crate::clumps::membership::f26a860(cx, &src, clump).await
}

/// `26a960` (`eax` a clump's record, stack 0 a prop): puts the prop in the clump's list.
pub use crate::clumps::membership::clump_add_prop;

/// `26a4f0` (stack 0 a clump's record, stack 1 a word, a score): a new prop for the clump; its handle,
/// none when the clump holds enough or the array is full (`eax`).
pub async fn clump_new_prop_internal(cx: &mut AiCx<'_>, clump: u32, score: u32) -> u32 {
    crate::clumps::membership::clump_new_prop_internal(cx, clump, score as i16).await
}

/// `26a310` (`eax` an object, `cx` a kind, `edx` a clump's record, `edi` a prop's record, stack 0 a score
/// word): fills the new prop.
pub async fn clump_new_prop_init(cx: &mut AiCx<'_>, object: u32, kind: i16, clump: u32, prop: u32, score: u32) {
    crate::clumps::membership::clump_new_prop_init(cx, prop, kind, object, clump, score as i16).await;
}

/// The candidates `269870` gathers: the callees' 16-byte entries, at most this many.
pub const CANDIDATES: usize = 100;

/// One candidate of `269870`: its word `+0` a kind, its dword `+4` an object, its word `+8` a score and its
/// dword `+0xc` a prop, none when it has none.
pub type Candidate = [u32; 4];

/// `269e60` (stack 0 an object, stack 1 a clump's record, stack 2 a prop, stack 3 a pointer to the candidate
/// written, stack 4 zero): the prop's candidate for the clump and its score (`ax`).
pub async fn clump_consider_object(cx: &mut AiCx<'_>, object: u32, clump: u32, prop: u32, entry: &mut Candidate) -> i16 {
    crate::clumps::membership::clump_consider_object(cx, object, clump, prop, Some(entry), 0).await
}

/// `269de0` (stack 0 an object, stack 1 a clump's record, stack 2 a pointer to the candidates, stack 3 a pointer
/// to the count): adds the object's candidate, if it has one, and counts it.
pub use crate::clumps::membership::recursive_clump_consider_object;

/// `25ccd0` (`edx` zero, stack 0 a pointer to the observation block written, stack 1 an object, stack 2 all
/// ones): makes the block of an observation of the object nobody has seen.
pub async fn prop_state_refresh(cx: &mut AiCx<'_>, block: &mut [u32; 27], object: u32) {
    let mut mem = [Some(Mem::new(Slot::Stack(0), &*block)), None];
    call_mem(cx, 0x25ccd0, &[(Reg::Edx, 0)], &[0, object, u32::MAX], &mut mem).await;
    block.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..27]);
}

/// `1f90f0` (`ebx` a pointer to a path request of twenty words, written, stack 0 an actor; `ret 4`): the request for the
/// actor (its speed, a mode byte, the leg's place). The words are what the callee writes; the rest are as the
/// caller's stack held them, zero here.
pub async fn actor_path_input_new(cx: &mut AiCx<'_>, actor: Handle) -> [u32; 20] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ebx), &[0; 20]))];
    call_mem(cx, 0x1f90f0, &[], &[actor.raw()], &mut mem).await;
    let w = &mem[0].as_ref().expect("the block comes back").words;
    std::array::from_fn(|i| w[i])
}

/// `1f9240` (`edi` a pointer to seven words, written, stack 0 an actor; `ret 4`): the actor's movement words, the
/// block a path state keeps at `+0x140b8`. The bytes the callee leaves (`+0xd`, `+0x16`, `+0x17`) are zero here.
pub async fn actor_special_movement_new(cx: &mut AiCx<'_>, actor: Handle) -> [u32; 7] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Edi), &[0; 7]))];
    call_mem(cx, 0x1f9240, &[], &[actor.raw()], &mut mem).await;
    let w = &mem[0].as_ref().expect("the block comes back").words;
    std::array::from_fn(|i| w[i])
}

/// `264b50` (stack 0 an actor, stack 1 a prop reference, stack 2 the view `eye` of `14` words, stack 3 the view of
/// the observed, `14` words; `ret 0x10`): the actor scores the reference's track against the two views (lane 23's).
/// It reads both blocks.
pub async fn prop_status_refresh(cx: &mut AiCx<'_>, actor: Handle, reference: u32, eye: &[u32; 14], view: &[u32; 14]) {
    crate::targeting::scoring::prop_status_refresh(cx, actor, reference, eye, view).await;
}

/// `265680` (stack 0 an actor; `ret 4`): the actor's target-follow step, run before its references (lane 23's).
pub use crate::targeting::scoring::actor_perception_refresh_danger_zone;

/// `29d6c0` (`eax` a pointer to three floats, written, stack 0 a position key; `ret 4`): the facing of the
/// position (from its record, `262b40`), as the up vector for a position with bit 7 of its flag byte `+0xe` set,
/// else made from its angles `+0x18` and `+0x1c`, turned into the world by its location (`2105b0`); whether it
/// did. The block's three floats go in as they are in the guest and come back as the callee left them.
pub async fn firing_position_get_normal(cx: &mut AiCx<'_>, position: u32, facing: [f32; 3]) -> (bool, [f32; 3]) {
    let mut mem = [Some(Mem::floats(Slot::Reg(Reg::Eax), &facing))];
    let ret = call_mem(cx, 0x29d6c0, &[], &[position], &mut mem).await;
    (ret.eax as u8 != 0, mem[0].as_ref().expect("the block comes back").to_floats::<3>())
}
