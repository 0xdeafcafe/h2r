//! A unit's equipment on the guest's objects (docs/games/h3/equipment.md,
//! "The host"): the slot a unit takes a deployable into, the use button,
//! the deployed item's tick and the actions it asks for, over a registered
//! [`sim_objects::equipment_steps::EquipmentStep`]. The engine names no
//! game: the step claims a definition by its format, and a match no step
//! serves (Halo 2's) runs nothing here.
//!
//! | Entry | From | Does |
//! |---|---|---|
//! | [`pickup`] | `sim_grenade`'s `ccba0`, before the grenade slots | a deployable item goes into the unit's slot; the item is deleted |
//! | [`use_held`] | the unit update, when the use button is pressed | plans the deploy ([`sim_objects::equipment_use::plan`]), makes the item's object, starts its state |
//! | [`tick`] | `sim_item`'s `10b4d0`, after the item's own update | the step's actions, applied by [`apply`] |
//! | [`forget_unit`] | the unit's destruction | the unit's slot goes |
//!
//! The objects the step asks about (`near`) are read from the arena's table
//! ([`sim_objects::ObjectTable::import`]); the actions write the bodies in
//! the arena, or call the guest to delete an object.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `b7930` | `esi` the placement block, stack: definition, unit, owner record | none |
//! | `b7b40` | stack: the placement block | `eax` the object, all ones for none |
//! | `b8540` | stack: object | none |
//! | `1697c0` | stack: flags, `&start`, `&delta`, the object to ignore, -1, `&out` | `al`; the record (`+4` fraction, `+28` plane) |

use std::sync::Arc;

use guest_layout::entry::{Cx, GuestCall};
use guest_layout::points;
use guest_layout::ObjectType;
use sim_objects::equipment_steps::{
    self, Action, Body, EquipmentStep, EquipmentStepHost, EquipmentSteps, Item, Near, Surface, Vec3, note_host_gap, ran,
};
use sim_objects::bridge::{self, Capability};
use sim_objects::equipment_use::{self, Outcome, Plan, Pose};
use sim_objects::movement::MovementModel;
use sim_objects::{ObjectCore, ObjectRecord, ObjectTable, UnitPart};
use sim_tags::formats;

use crate::callouts::{Scratch, call};

/// The guest functions the entries call, declared by `sim_grenade` too.
pub const GUEST_CALLS: &[u32] = &[PLACEMENT_NEW, OBJECT_MAKE, points::OBJECT_DELETE.base, points::SIM_COLLISION_QUERY.base];

const PLACEMENT_NEW: u32 = 0x000b_7930;
const OBJECT_MAKE: u32 = 0x000b_7b40;

/// The players' datum array.
const PLAYER_ARRAY: u32 = 0x004e_8c24;
const PLAYER_ROW: u32 = 0x21c;
/// The player record's local slot (a word, all ones for a remote player).
const PLAYER_LOCAL: u32 = 0x28;
/// The match's globals: the options inside them hold the variant's flags.
const GAME_GLOBALS: u32 = points::GAME_GLOBALS.base;
const TEAM_PLAY_AT: u32 = guest_layout::game::OPTIONS + guest_layout::game::VARIANT + 0x48;

/// The unit body's owner record sources (as `sim_grenade`'s throw).
const OWNER_WORD: u32 = 0x138;
const OWNER_DWORD: u32 = 0x13c;

/// The frame the placement's callees' blocks live in: the owner record
/// (12 bytes) and the placement block (`0xc4`).
const FRAME: u32 = 0xe0;
const OWNER_AT: u32 = 0x00;
const BLOCK_AT: u32 = 0x10;
const BLOCK_POSITION: u32 = 0x1c;
const BLOCK_VECTOR: u32 = 0x28;
const BLOCK_PERPENDICULAR: u32 = 0x34;

/// The item's own timer (`sim_objects::item::TIMER`), a word the item
/// update counts down and deletes the item at, leaving its detonation.
const ITEM_TIMER: u32 = 0x12e;

/// The image word the biped's ground probe takes the collision query's flags
/// from (`sim_biped`): the structure and the objects, the unit ignored.
const RAY_FLAGS: u32 = 0x000e_323e;
/// The ray's frame: the start and the displacement (`0x10` each) and the
/// hit record (`0x60`) behind them.
const RAY_FRAME: u32 = 0x80;
const RAY_RECORD: u32 = 0x20;
const RAY_FRACTION: u32 = 0x04;
const RAY_PLANE: u32 = 0x28;
/// The unit body's shield stun, in ticks (`sim_objects::damage_update::DamageBody::stun`:
/// the body's damage fields start at `+e4`).
const SHIELD_STUN: u32 = 0x104;
/// No object, as the guest's calls take it.
const NONE: u32 = u32::MAX;
/// The game's ticks a second, which the flash's length is told in.
const TICKS_PER_SECOND: f32 = 30.0;

/// Guest memory, read and written through the entry's `Cx`. A fault reads
/// zero and writes nothing: the equipment does nothing rather than stop.
struct Mem(Cx);

impl Mem {
    fn u32(&self, a: u32) -> u32 {
        self.0.read(|m| m.u32(a)).unwrap_or(0)
    }
    fn u16(&self, a: u32) -> u16 {
        self.0.read(|m| m.u16(a)).unwrap_or(0)
    }
    fn set(&self, a: u32, bytes: &[u8]) {
        let _ = self.0.write(|m| m.write(a, bytes));
    }
    fn set_u32(&self, a: u32, v: u32) {
        self.set(a, &v.to_le_bytes());
    }
    fn set_f32(&self, a: u32, v: f32) {
        self.set_u32(a, v.to_bits());
    }
    fn set_u16(&self, a: u32, v: u16) {
        self.set(a, &v.to_le_bytes());
    }
    fn set_vec(&self, a: u32, v: Vec3) {
        for (i, x) in v.into_iter().enumerate() {
            self.set_f32(a + 4 * i as u32, x);
        }
    }

    /// Equipment skips the second read when no table is published.
    fn tag(&self, datum: u32) -> u32 {
        let entries = self.u32(points::TAG_ENTRIES.base);
        if entries == 0 { 0 } else { self.u32(guest_layout::tags::entry_layout::data_field(entries, datum)) }
    }

    /// A word of the definition `datum`'s root.
    fn definition_word(&self, datum: u32, at: u32) -> u32 {
        match self.tag(datum) {
            0 => 0,
            root => self.u32(root.wrapping_add(at)),
        }
    }

    /// The match's game tick.
    fn game_tick(&self) -> u32 {
        match self.u32(points::GAME_TIME.base) {
            0 => 0,
            time => self.u32(time.wrapping_add(8)),
        }
    }

    /// Whether the match is a team match (the variant's team-play flag).
    fn team_play(&self) -> bool {
        match self.u32(GAME_GLOBALS) {
            0 => false,
            globals => self.u32(globals.wrapping_add(TEAM_PLAY_AT)) & guest_layout::game::TEAM_PLAY != 0,
        }
    }

    /// The arena's objects as a table, `None` while there is none.
    fn table(&self) -> Option<ObjectTable> {
        self.0.read(|m| ObjectTable::import(m)).ok().flatten()
    }
}

#[test]
fn equipment_skips_the_tag_field_when_the_table_is_null() {
    use guest_layout::entry::{EntryFuture, Regs, Ret, testing};
    use guest_layout::testing::FakeGuest;

    let mut guest = FakeGuest::new();
    guest.put_u32(points::TAG_ENTRIES.base, 0).put_u32(0x18, 123);
    let entry = |cx: Cx| -> EntryFuture {
        Box::pin(async move { Ok(Ret::new(Mem(cx).tag(1), 0)) })
    };
    let run = testing::run(&entry, guest, Regs::default(), |_, _| unreachable!());
    assert_eq!(run.result, Ok(Ret::new(0, 0)));
}

/// The registry and the match's movement model, `None` when no game
/// registered an equipment step (no item can run one).
fn active() -> Option<(MovementModel, Arc<EquipmentSteps>)> {
    let steps = equipment_steps::registered();
    steps.has_steps().then(|| (sim_objects::movement::resolve(), steps))
}

/// The step that serves the definition `definition` under `model` (the
/// shared router, `unit.equipment`, by its model word): a named gap when
/// the data is a game's and the model does not enable it.
fn step_for(steps: &EquipmentSteps, model: MovementModel, definition: u32) -> Option<&dyn EquipmentStep> {
    let data = bridge::model_of(Capability::Equipment, definition);
    equipment_steps::step_for(steps, model, data, definition).map(|(_, s)| s)
}

/// What a step reaches: the game's stores, taken lazily and given back
/// before any guest call ([`World::release`]), and the arena's objects.
struct World {
    cx: Cx,
    stores: Option<sim_objects::steps::HeldStores>,
    table: Option<Option<ObjectTable>>,
}

impl World {
    fn new(cx: &Cx) -> Self {
        World { cx: cx.clone(), stores: None, table: None }
    }

    /// Gives the stores back: a callout may run an entry that takes them.
    fn release(&mut self) {
        if let Some(stores) = self.stores.take() {
            sim_objects::steps::put_stores(stores);
        }
    }

    fn table(&mut self) -> Option<&ObjectTable> {
        let cx = self.cx.clone();
        self.table.get_or_insert_with(|| Mem(cx).table()).as_ref()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.release();
    }
}

/// Whether a record is a unit with the unit part's bytes.
fn is_unit(r: &ObjectRecord) -> bool {
    (r.kind == ObjectType::Biped as u8 || r.kind == ObjectType::Vehicle as u8)
        && r.body.len() >= sim_objects::unit_part::BODY_OFFSET + UnitPart::SIZE
}

/// The unit's team, `-1` for none or a handle that is no unit.
fn team_of(table: &ObjectTable, handle: u32) -> i16 {
    table.by_raw(handle).filter(|r| is_unit(r)).map_or(-1, |r| r.unit_field(UnitPart::TEAM))
}

impl EquipmentStepHost for World {
    fn store(&mut self, kind: u16) -> Option<&mut dyn sim_world::Store> {
        self.stores.get_or_insert_with(sim_objects::steps::take_stores).get(kind)
    }

    fn near(&mut self, owner: u32, center: Vec3, radius: f32) -> Vec<Near> {
        let team_play = Mem(self.cx.clone()).team_play();
        let Some(table) = self.table() else { return Vec::new() };
        let owner_team = team_of(table, owner);
        let allied = |handle: u32, team: i16| handle == owner || (team_play && owner_team >= 0 && team == owner_team);
        let r2 = radius * radius;
        let mut out = Vec::new();
        for (h, r) in table.iter() {
            let body = if is_unit(r) {
                Body::Unit
            } else if r.kind == ObjectType::Projectile as u8 && r.body.len() >= ObjectCore::SIZE {
                Body::Projectile
            } else {
                continue;
            };
            let position = r.field(ObjectCore::POSITION);
            let d = [position[0] - center[0], position[1] - center[1], position[2] - center[2]];
            if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > r2 {
                continue;
            }
            let near = match body {
                Body::Unit => {
                    let health = r.field(ObjectCore::HEALTH);
                    if health <= 0.0 {
                        continue;
                    }
                    Near {
                        handle: h.raw(),
                        body,
                        position,
                        velocity: r.field(ObjectCore::VELOCITY),
                        forward: r.unit_field(UnitPart::AIM),
                        allied: allied(h.raw(), r.unit_field(UnitPart::TEAM)),
                        shield: r.field(ObjectCore::SHIELD),
                        health,
                    }
                }
                Body::Projectile => {
                    let source = r.field(ObjectCore::DAMAGE_OWNER_OBJECT).raw();
                    Near {
                        handle: h.raw(),
                        body,
                        position,
                        velocity: r.field(ObjectCore::VELOCITY),
                        forward: [0.0; 3],
                        allied: allied(source, team_of(table, source)),
                        shield: 0.0,
                        health: 0.0,
                    }
                }
            };
            out.push(near);
        }
        out
    }
}

/// `ccba0`'s first question: whether the item of `definition` is a
/// deployable the unit takes into its equipment slot. `None` when it is not
/// (no step, another game's, a grenade or powerup): the grenade slots take
/// it. `Some(taken)` otherwise; the caller deletes a taken item.
pub fn pickup(cx: &Cx, unit: u32, definition: u32) -> Option<bool> {
    let (model, steps) = active()?;
    let format = formats::of(definition);
    let step = step_for(&steps, model, definition)?;
    let m = Mem(cx.clone());
    let word = |at: u32| m.definition_word(definition, at);
    if !step.deployable(format, &word) {
        return None;
    }
    let mut host = World::new(cx);
    let taken = match ran(step.pickup(format, &word, unit, definition, &mut host), model) {
        Some(Ok(_)) => true,
        Some(Err(_)) | None => false,
    };
    Some(taken)
}

/// The unit is destroyed: its slot goes.
pub fn forget_unit(cx: &Cx, unit: u32) {
    let Some((model, steps)) = active() else { return };
    if let Some(step) = steps.step(model) {
        step.forget(unit, &mut World::new(cx));
    }
}

/// The surface the unit's aim meets within reach: a collision ray from its eye
/// along the aim over the structure and the objects (the unit ignored), by
/// the query `1697c0` as the biped's step ray makes it. A wall, a floor or a
/// ceiling: the hit plane's normal is the item's up. `None` when the aim
/// meets nothing within [`equipment_use::SURFACE_REACH`].
async fn aim_surface(cx: &Cx, held: u32, unit: u32, pose: &Pose) -> Option<Surface> {
    let (start, delta) = equipment_use::surface_ray(pose)?;
    let m = Mem(cx.clone());
    let frame = Scratch::new(cx, held + RAY_FRAME);
    for (i, v) in start.into_iter().chain([0.0]).chain(delta).chain([0.0]).enumerate() {
        m.set_f32(frame.at(4 * i as u32), v);
    }
    m.set(frame.at(RAY_RECORD), &[0u8; 0x60]);
    let flags = m.u32(RAY_FLAGS);
    let record = frame.at(RAY_RECORD);
    let args = [flags, frame.at(0), frame.at(0x10), unit, NONE, record];
    let hit = call(cx, "unit equipment surface ray 1697c0", frame.below(GuestCall::new(points::SIM_COLLISION_QUERY.base).args(args))).await;
    if hit.eax as u8 == 0 {
        return None;
    }
    let f = |at: u32| f32::from_bits(m.u32(record + at));
    equipment_use::surface_hit(start, delta, f(RAY_FRACTION), [f(RAY_PLANE), f(RAY_PLANE + 4), f(RAY_PLANE + 8)])
}

/// The unit presses the use button: what its slot holds deploys at its
/// feet. `held` is the bytes of the caller's guest frame the callees'
/// frames stay below.
pub async fn use_held(cx: &Cx, unit: u32, held: u32) {
    let Some((model, steps)) = active() else { return };
    let Some(step) = steps.step(model) else { return };
    let m = Mem(cx.clone());
    let Some(table) = m.table() else { return };
    let Some(record) = table.by_raw(unit).filter(|r| is_unit(r) && r.kind == ObjectType::Biped as u8) else { return };
    let pose = Pose { position: record.field(ObjectCore::POSITION), aim: record.unit_field(UnitPart::AIM) };
    let owner = [m.u32(record.body_addr + OWNER_DWORD), unit, u32::from(m.u16(record.body_addr + OWNER_WORD))];
    drop(table);
    // A mine needs a surface; the ray is the host's, the step decides what it is used for.
    let surface = aim_surface(cx, held, unit, &pose).await;
    let format_of = |d: u32| formats::of(d);
    let word_of = |d: u32, at: u32| m.definition_word(d, at);

    let mut host = World::new(cx);
    let outcome = equipment_use::plan(step, model, unit, pose, move |_: &Pose| surface, &format_of, &word_of, &mut host);
    host.release();
    let Outcome::Deploy(plan) = outcome else { return };
    let Some(object) = spawn(cx, held, owner, &plan).await else {
        note_host_gap("deploy", "the item's object was not made");
        return;
    };
    equipment_use::commit(step, model, &plan, object, &format_of, &word_of, &mut host);
    host.release();
}

/// The deployed item's object: made from the equipment's own definition at
/// the plan's place, facing the plan's forward along its up. `None` when the
/// guest makes none.
async fn spawn(cx: &Cx, held: u32, owner: [u32; 3], plan: &Plan) -> Option<u32> {
    let m = Mem(cx.clone());
    let frame = Scratch::new(cx, held + FRAME);
    let (record, block) = (frame.at(OWNER_AT), frame.at(BLOCK_AT));
    for (i, w) in owner.into_iter().enumerate() {
        m.set_u32(record + 4 * i as u32, w);
    }
    call(
        cx,
        "unit equipment placement b7930",
        frame.below(GuestCall::new(PLACEMENT_NEW).esi(block).args([plan.held.definition, plan.unit, record])),
    )
    .await;
    m.set_vec(block + BLOCK_POSITION, plan.deploy.position);
    m.set_vec(block + BLOCK_VECTOR, plan.forward);
    m.set_vec(block + BLOCK_PERPENDICULAR, plan.deploy.up);
    let object = call(cx, "unit equipment make b7b40", frame.below(GuestCall::new(OBJECT_MAKE).args([block]))).await.eax;
    (object != u32::MAX).then_some(object)
}

/// One tick of the deployed item `object` after its own update `10b4d0`:
/// the step's actions, applied. `kind` is the object's type byte, `held` as
/// [`use_held`]'s.
pub async fn tick(cx: &Cx, object: u32, kind: u8, held: u32) {
    if kind != ObjectType::Equipment as u8 {
        return;
    }
    let Some((model, steps)) = active() else { return };
    let mut host = World::new(cx);
    let found = host.table().map(|table| {
        table
            .by_raw(object)
            .filter(|r| r.body.len() >= ObjectCore::SIZE)
            .map(|r| (r.field(ObjectCore::DEFINITION).raw(), r.field(ObjectCore::POSITION), r.field(ObjectCore::UP)))
    });
    let Some(found) = found else { return };
    let Some((definition, position, up)) = found else {
        // The update deleted it: the step's state goes with it.
        if let Some(step) = steps.step(model) {
            end_item(cx, step, &mut host, object).await;
        }
        return;
    };
    let format = formats::of(definition);
    let Some(step) = step_for(&steps, model, definition) else { return };
    let m = Mem(cx.clone());
    let word = |at: u32| m.definition_word(definition, at);
    let item = Item { handle: object, definition, owner: u32::MAX, position, up };
    let actions = ran(step.tick(format, &word, &item, &mut host), model).unwrap_or_default();
    host.release();
    if !actions.is_empty() {
        apply(cx, held, step, &mut host, object, &actions).await;
    }
}

/// The actions of one item's tick, through the engine's own paths: vitals
/// and velocity are the bodies' fields, a stopped projectile or an expired
/// item is deleted, a detonation is the item's own timer running out (its
/// update deletes it leaving its detonation effect), a blind is the player's
/// screen flash, a jam is the HUD's tracker flag. What the host cannot do is
/// named once ([`note_host_gap`]).
async fn apply(cx: &Cx, held: u32, step: &dyn EquipmentStep, host: &mut World, item: u32, actions: &[Action]) {
    let m = Mem(cx.clone());
    let mut deleted: Vec<u32> = Vec::new();
    for action in actions {
        match *action {
            Action::Heal { unit, shield, health } => {
                with_unit(host, unit, |r| {
                    let (s, h) = equipment_use::healed(r.field(ObjectCore::SHIELD), r.field(ObjectCore::HEALTH), shield, health);
                    m.set_f32(r.body_addr + ObjectCore::SHIELD.offset, s);
                    m.set_f32(r.body_addr + ObjectCore::HEALTH.offset, h);
                });
            }
            Action::DrainShield { unit, fraction } => {
                with_unit(host, unit, |r| {
                    let s = equipment_use::drained(r.field(ObjectCore::SHIELD), fraction);
                    m.set_f32(r.body_addr + ObjectCore::SHIELD.offset, s);
                });
            }
            Action::ScaleRecharge { unit, delay, rate, ceiling } => {
                // The shield and its stun are the unit's damage body (`d5de0`'s step 8 recharges
                // once the stun runs out): the stun counts down faster and the shield gains the
                // rate's excess each tick.
                with_unit(host, unit, |r| {
                    let stun_at = r.body_addr + SHIELD_STUN;
                    let (shield, stun) = equipment_use::recharged(
                        r.field(ObjectCore::SHIELD),
                        m.u16(stun_at),
                        [delay, rate, ceiling],
                        1.0 / TICKS_PER_SECOND,
                    );
                    m.set_f32(r.body_addr + ObjectCore::SHIELD.offset, shield);
                    m.set_u16(stun_at, stun);
                });
            }
            Action::Impulse { unit, velocity } => {
                with_unit(host, unit, |r| {
                    let v = equipment_use::bumped(r.field(ObjectCore::VELOCITY), velocity);
                    m.set_vec(r.body_addr + ObjectCore::VELOCITY.offset, v);
                });
            }
            Action::Stop { projectile, .. } => {
                let alive = host.table().is_some_and(|t| t.by_raw(projectile).is_some());
                if alive && !deleted.contains(&projectile) {
                    deleted.push(projectile);
                    host.release();
                    call(cx, "unit equipment stop b8540", GuestCall::new(points::OBJECT_DELETE.base).args([projectile])).await;
                }
            }
            Action::Blind { unit, ticks, strength } => blind(host, &m, unit, ticks, strength),
            Action::Jam { unit, ticks } => equipment_use::jam_until(unit, m.game_tick(), ticks),
            Action::Detonate => {
                // The item's update counts this word down and deletes the
                // item at zero, playing its detonation damage effect.
                if let Some(body) = body_of(host, item) {
                    m.set_u16(body + ITEM_TIMER, 1);
                }
            }
            Action::SpawnCover { object, velocity, .. } => {
                if object == NONE || object == 0 {
                    note_host_gap("SpawnCover", "the tag names no cover object (the spawner's object did not convert)");
                } else if let Some(made) = spawn_cover(cx, held, host, item, object, velocity).await {
                    keep_child(step, host, item, made);
                }
            }
            Action::Attach { object } => {
                if object == NONE || object == 0 {
                    continue;
                }
                match spawn_cover(cx, held, host, item, object, 0.0).await {
                    Some(made) => keep_child(step, host, item, made),
                    None => note_host_gap("Attach", "the item's spawned object was not made"),
                }
            }
            Action::Expire => {
                if !deleted.contains(&item) {
                    deleted.push(item);
                    host.release();
                    end_item(cx, step, host, item).await;
                    call(cx, "unit equipment expire b8540", GuestCall::new(points::OBJECT_DELETE.base).args([item])).await;
                    host.release();
                }
            }
        }
    }
}

/// The step keeps the handle of an object the item spawned, to delete it with the item.
fn keep_child(step: &dyn EquipmentStep, host: &mut World, item: u32, made: u32) {
    step.attached(item, made, host);
    host.release();
}

/// The item ends: the objects it spawned are deleted (one already gone is
/// skipped), then the step drops its state.
async fn end_item(cx: &Cx, step: &dyn EquipmentStep, host: &mut World, item: u32) {
    let children = step.children(item, host);
    host.release();
    for child in children {
        host.table = None;
        let alive = host.table().is_some_and(|t| t.by_raw(child).is_some());
        if alive {
            host.release();
            call(cx, "unit equipment child delete b8540", GuestCall::new(points::OBJECT_DELETE.base).args([child])).await;
        }
    }
    host.table = None;
    step.forget(item, host);
    host.release();
}

/// An object of the definition `object` where the item stands, facing as it
/// does, moving at `velocity` along its up (the instant cover's crate; the
/// others' dome, mine body or lift stand still). The placement has no unit
/// and no owner (a spawned object is nobody's). Its handle, or `None` when
/// the guest made none.
async fn spawn_cover(cx: &Cx, held: u32, host: &mut World, item: u32, object: u32, velocity: f32) -> Option<u32> {
    let (position, forward, up) =
        host.table().and_then(|t| t.by_raw(item)).map(|r| (r.field(ObjectCore::POSITION), r.field(ObjectCore::FORWARD), r.field(ObjectCore::UP)))?;
    host.release();
    let plan = Plan {
        unit: NONE,
        held: equipment_steps::Held { definition: object, charges: 0 },
        deploy: equipment_steps::Deploy { position, up, lifetime: 0, charges: 0 },
        forward,
    };
    let made = spawn(cx, held, [NONE; 3], &plan).await;
    // The objects changed under the cached table.
    host.table = None;
    let Some(made) = made else {
        note_host_gap("deploy", "the spawned object was not made");
        return None;
    };
    if velocity != 0.0 {
        if let Some(body) = body_of(host, made) {
            Mem(cx.clone()).set_vec(body + ObjectCore::VELOCITY.offset, [up[0] * velocity, up[1] * velocity, up[2] * velocity]);
        }
    }
    Some(made)
}

/// The body address of the object `handle` names.
fn body_of(host: &mut World, handle: u32) -> Option<u32> {
    host.table()?.by_raw(handle).map(|r| r.body_addr)
}

/// Runs `f` on the unit `handle` names when it is a live unit.
fn with_unit(host: &mut World, handle: u32, f: impl FnOnce(&ObjectRecord)) {
    if let Some(r) = host.table().and_then(|t| t.by_raw(handle)).filter(|r| is_unit(r)) {
        f(r);
    }
}

/// A whiteout of `strength` for `ticks` on the unit's player's screen: the
/// screen record's flash (`engine::players_seam::fade::flash`). A unit with
/// no local player has no screen.
fn blind(host: &mut World, m: &Mem, unit: u32, ticks: u32, strength: f32) {
    let Some(player) = host.table().and_then(|t| t.by_raw(unit)).filter(|r| is_unit(r)).map(|r| r.unit_field(UnitPart::PLAYER)) else {
        return;
    };
    if player.is_none() {
        return;
    }
    let array = m.u32(PLAYER_ARRAY);
    if array == 0 {
        return;
    }
    let data = m.u32(array.wrapping_add(guest_layout::datum::layout::DATA));
    let record = data.wrapping_add((player.raw() & 0xffff).wrapping_mul(PLAYER_ROW));
    let local = m.u16(record + PLAYER_LOCAL) as i16;
    if !(0..4).contains(&local) {
        return;
    }
    let seconds = ticks as f32 / TICKS_PER_SECOND;
    let _ = m.0.write(|g| engine::players_seam::fade::flash(g, local as u32, strength.clamp(0.0, 1.0), seconds));
}

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[],
    calls: &[GUEST_CALLS],
    install,
};

/// Declares the guest functions the entries call to the lift.
pub(crate) fn install(_b: &mut hooks::Builder) {
}
