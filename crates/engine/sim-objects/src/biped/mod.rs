//! The biped update's typed systems (docs/engine/sim-world/sim-world-design.md,
//! slice K3), each `async` over [`BipedHost`]. A biped's body is an
//! [`ObjectRecord`] in the host's [`ObjectTable`]: the systems read and
//! write it through typed fields ([`BipedPart`], the unit part, the core)
//! and the host puts the changed slots in the guest before each callout and
//! reads changed object pages after it. The host also reads the guest's
//! memory for what is not an object (the image's constants, tag data,
//! globals, the physics components, the kernel's stack frames) and answers
//! the guest functions a system still needs; the live host is
//! `sim_bridge::sim_biped`.

use guest_layout::tags::entry_layout;
use guest_layout::{Field, Off, View, points};

use crate::{ObjectCore, ObjectRecord, ObjectTable};

pub mod actions;
pub mod airborne;
pub mod carry;
pub mod clearance;
pub mod facing_update;
pub mod fallback;
pub mod impact;
pub mod jump;
pub mod local_pose;
pub mod look;
pub mod movement_block;
pub mod movement_callees;
pub mod movement_input;
pub mod movement_step;
pub mod notice;
pub mod place;
pub mod request;
pub mod seat;
pub mod seat_aim;
pub mod post;
pub mod queries;
pub mod state;
pub mod state1;
pub mod state3;
pub mod state3_step;
pub mod state_steps;
pub mod step_host;
pub mod turn;
pub mod update;
pub mod walk;

/// Keep the guest address across callouts and load fields only as needed.
fn tag_view<V: View>(host: &impl BipedHost, datum: u32) -> V {
    let tags = host.read32(points::TAG_ENTRIES.base);
    V::at(host.read32(entry_layout::data_field(tags, datum)))
}

fn object_definition<V: View>(host: &impl BipedHost, object: u32) -> V {
    tag_view(host, core(host, object, ObjectCore::DEFINITION).raw())
}

/// A field of `object`'s body, by its offset from the body's start (a core,
/// unit or tail offset).
pub(crate) fn core<T: Field>(h: &(impl BipedHost + ?Sized), object: u32, field: Off<T>) -> T {
    h.rec(object).field(field)
}

/// Sets a field of `object`'s body ([`core`]).
pub(crate) fn set_core<T: Field>(h: &mut (impl BipedHost + ?Sized), object: u32, field: Off<T>, v: T) {
    h.rec_mut(object).set_field(field, v);
}

/// A field of `object`'s biped part ([`crate::BipedPart`]).
pub(crate) fn part<T: Field>(h: &(impl BipedHost + ?Sized), object: u32, field: Off<T>) -> T {
    h.rec(object).part_field(field)
}

/// Sets a field of `object`'s biped part.
pub(crate) fn set_part<T: Field>(h: &mut (impl BipedHost + ?Sized), object: u32, field: Off<T>, v: T) {
    h.rec_mut(object).set_part_field(field, v);
}

/// A field of `object`'s unit part ([`crate::UnitPart`]).
pub(crate) fn unit<T: Field>(h: &(impl BipedHost + ?Sized), object: u32, field: Off<T>) -> T {
    h.rec(object).unit_field(field)
}

/// Sets a field of `object`'s unit part.
pub(crate) fn set_unit<T: Field>(h: &mut (impl BipedHost + ?Sized), object: u32, field: Off<T>, v: T) {
    h.rec_mut(object).set_unit_field(field, v);
}

/// The "no object" handle.
pub const NONE: u32 = u32::MAX;

/// The type byte of a machine (`mach`).
const MACHINE: u8 = 7;

/// What the biped systems need of the guest: its memory and the guest
/// functions they call.
#[allow(async_fn_in_trait)]
pub trait BipedHost {
    /// Guest memory that is not an object's body.
    fn read8(&self, addr: u32) -> u8;
    fn read16(&self, addr: u32) -> u16;
    fn read32(&self, addr: u32) -> u32;
    fn write8(&mut self, addr: u32, v: u8);
    fn write16(&mut self, addr: u32, v: u16);
    fn write32(&mut self, addr: u32, v: u32);

    /// The objects the systems work on.
    fn table(&self) -> &ObjectTable;
    fn table_mut(&mut self) -> &mut ObjectTable;

    /// The record of `object`; a handle no live object holds is a named
    /// stop.
    fn rec(&self, object: u32) -> &ObjectRecord {
        crate::unit_update::rec(self.table(), "biped", object)
    }
    /// [`Self::rec`], mutable.
    fn rec_mut(&mut self, object: u32) -> &mut ObjectRecord {
        crate::unit_update::rec_mut(self.table_mut(), "biped", object)
    }
    /// Where `object`'s body is in guest memory, for the callees that are
    /// handed a pointer into it.
    fn body_addr(&self, object: u32) -> u32 {
        self.rec(object).body_addr
    }

    /// An action callback of the action table (`e6830`): `ecx` the object,
    /// `(object, index)` on the stack; its `al`.
    async fn action_callback(&mut self, callback: u32, object: u32, index: u32) -> bool;

    /// An action request's handler (`call [descriptor]`): stack: the object,
    /// `&request` (the eight words in a block); its `al` and the request's
    /// first word as it left it.
    async fn request_handler(&mut self, handler: u32, object: u32, request: [u32; 8]) -> (u8, u32);
    /// `1e54d0`: `edi` the body's `+3dc` (the movement state), stack: the
    /// state to enter (1, 2 or 3).
    async fn enter_state(&mut self, object: u32, state: u32);
    /// `1cd070`: `eax` the name `a4`, `ecx` the animation block (a guest
    /// address), stack: `a1`, `a2`, `a3`, the flags, `3f` (`ret 14`); `al`.
    async fn animation_start(&mut self, block: u32, name: u32, args: [u32; 5]) -> u8;
    /// `113740`: `eax` the object.
    async fn channels_reset(&mut self, object: u32);
    /// `1cc0a0`: `esi` the animation block (a guest address); `al`.
    async fn block_busy(&mut self, block: u32) -> bool;
    /// `ba350`: `esi` the object, stack: a float's bits (`ret 4`).
    async fn object_rate(&mut self, object: u32, rate: u32);
    /// `113410`: stack: the object (`ret 4`).
    async fn channels_update(&mut self, object: u32);
    /// `bfa40`: `eax` the object, stack: 0; the live host runs
    /// [`local_pose::local_pose`].
    async fn timer_unwake(&mut self, object: u32);
    /// `ba1d0`: `eax` the object, `ecx` a three-word out frame, stack: 0;
    /// the frame.
    async fn root_velocity(&mut self, object: u32) -> [u32; 3];
    /// `e4d90`: `edx` 2, stack: the object, a kind, a float.
    async fn fall_impact(&mut self, object: u32, kind: u32, weight: u32);

    /// `SIM_MARKER_TRANSFORMS`: `eax` the body, `ebx` a buffer whose words
    /// `+60..+6c` are `position` before and after, `ecx` 0, `esi` the node
    /// matrices, stack: the object, the marker name, 1; whether `ax` found
    /// it, and the position the buffer holds.
    async fn look_marker(&mut self, object: u32, body: u32, matrices: u32, name: u32, position: [u32; 3]) -> (bool, [u32; 3]);
    /// `cba50` (`UNIT_CLAMP_DIRECTION`): `eax` the object, stack: `&aim`
    /// (three words, clamped in place), 0.
    async fn look_clamp(&mut self, object: u32, aim: [u32; 3]) -> [u32; 3];
    /// `25aad0`: `eax` the actor, `edx` the actors' data, `ecx` `&rate`,
    /// stack: `&rate`; the rate (a float) it left there.
    async fn crouch_rate(&mut self, actor: u32, actors: u32, rate: u32) -> u32;
    /// `e4770`: `edi` the object, `esi` its body, stack: the object; `al`.
    async fn jump(&mut self, object: u32, body: u32) -> bool;
    /// `badc0`: `eax` the contact, stack: none (-1); the whole `eax`.
    async fn contact_accepts(&mut self, contact: u32) -> u32;
    /// `1c9c00`: `eax` the contact, `edi` the object (`e2fa0` keeps it there).
    async fn contact_notice(&mut self, object: u32, contact: u32);
    /// `1fb6f0`: stack: the object; `al`.
    async fn contact_target(&mut self, object: u32) -> bool;

    /// The classic jetpack cheat in force for this tick
    /// (`sim_game::cheats`): a player's biped flies on the controls' thrust
    /// bit ([`post::jetpack::THRUST`]) and sinks slowly with crouch held.
    /// Off unless the live host runs a cheating tick, so retail by default.
    fn jetpack(&self) -> bool {
        false
    }
    /// The classic super jump cheat in force for this tick: a player's
    /// jump is [`jump::SUPER_JUMP`] times as fast. Off by default.
    fn super_jump(&self) -> bool {
        false
    }
    /// The biped `object` has pushed `contact` past `[45dc68]` seconds (`e2fa0`'s bump), just
    /// before its counter is set back to `counter` (minus the ticks of `[45dbbc]` seconds).
    /// Retail does nothing here; the original's debug build gave the biped's player the contact
    /// there under its bump possession cheat, and set a biped so taken to the same `counter`,
    /// which a host that runs the cheats does (`sim_game::cheats`).
    async fn contact_bumped(&mut self, _object: u32, _contact: u32, _counter: u8) {}

    /// `bytes` of the guest's stack below the update's own frame, kept until
    /// the entry returns as retail's locals are, and the address of its
    /// first byte. Callees' frames lie below every block taken so far.
    fn frame(&mut self, bytes: u32) -> u32;
    /// `baf80`: `ecx` the object; `eax` its root.
    async fn root(&mut self, object: u32) -> u32;
    /// `1ec500`: `edi` and `esi` the object; `al`.
    async fn ai_hook(&mut self, object: u32) -> bool;
    /// The damage packet (`0x88` bytes): its half-word `+7c` set to `ffff`,
    /// `d6660` (`edx` the packet, stack: the effect), the packet's word `+4`
    /// or'd with 4 and its byte `+84` set to 1, `d66d0` (stack: the object,
    /// `&packet + 8`) and `d7b80` (stack: `&packet`, the object, -1, -1, -1,
    /// 0).
    async fn damage_packet(&mut self, object: u32, effect: u32);
    /// `ba1d0`: `eax` the object, `ecx` `out` (three words it fills), stack:
    /// 0.
    async fn velocity_at(&mut self, object: u32, out: u32);
    /// `b7740`: `eax` the object, `ecx` `linear` (three words), `edi` 0,
    /// stack: 0.
    async fn set_velocity(&mut self, object: u32, linear: u32);
    /// `1c4b00`: `eax` the object, `ebx` `velocity` (three words, which it
    /// may change), stack: 0, 1.
    async fn clamp_velocity(&mut self, object: u32, velocity: u32);
    /// `b9b90`: `edx` 0, stack: the object.
    async fn settle(&mut self, object: u32);
    /// `b7360`: `eax` the object.
    async fn wake(&mut self, object: u32);
    /// `bba20`: `eax` the object.
    async fn wake_for_post(&mut self, object: u32);
    /// `1d1c10`: `esi` the physics component, `edi` the object; `al`.
    async fn component_update(&mut self, component: u32, object: u32) -> bool;
    /// `b9dd0`: `eax` the object, `esi` `out` (three words it fills).
    async fn world_position(&mut self, object: u32, out: u32);
    /// `1e5a60`: `eax` the physics record, `ecx` `out` (a 16-byte block it
    /// fills: a flags byte at `+4`, a contact index at `+8`, an object at
    /// `+c`), `ebx` `state` (the address of body `+3dc`).
    async fn physics_step(&mut self, record: u32, out: u32, state: u32);
    /// `1efb40` (`esi` a 32-byte buffer, `edi` `key`, stack: the object;
    /// `al`) and, when it answered, `1efd80` (stack: the buffer, `key`; the
    /// shape in `eax`).
    async fn contact_shape(&mut self, object: u32, key: u32) -> Option<u32>;
    /// `1cfdf0`: `edx` and `esi` the physics component, `xmm2` `speed` (a
    /// float's bits); `al`.
    async fn landing_gate(&mut self, component: u32, speed: u32) -> bool;
    /// `1201a0`: `eax` `vector` (three words, normalised in place), `ecx`
    /// `basis` (three words copied over a vector too short to normalise).
    async fn contact_orient(&mut self, vector: u32, basis: u32);
    /// `1e20b0`: `eax` the actor; a float's bits in `xmm0`.
    async fn actor_speed(&mut self, actor: u32) -> u32;
    /// `1697c0`: stack: `flags`, `start`, `delta` (each three words), -1,
    /// -1, `out` (the record it fills, its hit point at `+8`); `al`.
    async fn collision_query(&mut self, flags: u32, start: u32, delta: u32, out: u32) -> bool;
    /// `114b60`: `eax` -1, `edx` `e`, stack: the object, `d`, 0.
    async fn stuck_report(&mut self, object: u32);
    /// `ba160`: `eax` the object, stack: `out` (a 0x34-byte world matrix
    /// with the forward axis at `+4` and translation at `+28`).
    async fn world_matrix(&mut self, object: u32, out: u32);
    /// `1e68a0`: `eax` the physics record, `ecx` `state` (the address of
    /// body `+3dc`), `bl` `supported`, stack: `args`, first first.
    async fn physics_prepare(&mut self, record: u32, state: u32, supported: bool, args: [u32; 10]);
    /// `1d0870`: `eax` a rigid-body index (-1 for none), `ecx` `component`
    /// (the physics component's record, whose `+4` and `+70` it reads),
    /// `edi` `out` (three words it fills).
    async fn body_velocity(&mut self, index: u32, component: u32, out: u32);

    /// `e3380`, the seat update: stack: the object; the live host runs
    /// [`seat::seat_update`].
    async fn seat_update(&mut self, object: u32);
    /// `e3700`, the seat's exit test: `eax` the object. A biped in state 1
    /// falling faster than the globals' falling element's `+5c` takes its
    /// distance damage (`+28`) and may be deleted (`b8540`); it does not
    /// take the unit out of its seat (that is action `1e`, `e68c0`). The
    /// live host runs [`seat::seat_exit`].
    async fn seat_exit(&mut self, object: u32);
    /// `30bf0`: `eax` `vector` (three words, normalised in place); the
    /// length's bits (`xmm0`).
    async fn normalize(&mut self, vector: u32) -> u32;
    /// `e01d0`, the facing update: stack: the object, `record` (three
    /// words); `al`.
    async fn facing_update(&mut self, object: u32, record: u32) -> bool;
    /// `dc5c0`: stack: the object, `out` (a block it fills).
    async fn movement_input(&mut self, object: u32, out: u32);
    /// `1e5af0`: `eax` `out`, `ecx` `up` (body `+7c`), `edx` `state` (body
    /// `+3dc`), stack: `forward` (body `+70`).
    async fn move_vectors(&mut self, out: u32, up: u32, state: u32, forward: u32);
    /// `e24f0`, the movement step: stack: the object, `record`, `out`; `al`.
    async fn movement_step(&mut self, object: u32, record: u32, out: u32, ids: &crate::biped_leaves::KindIds) -> bool;
    /// The animation request half of `e24f0` for a biped a registered step
    /// moved ([`movement_step::animation_request`]): stack: the object,
    /// `record`, `out`. The body is not moved.
    async fn animation_request(&mut self, object: u32, record: u32, out: u32);
    /// `e0ef0`, the state 3 step: stack: the object; `al`.
    async fn state3_step(&mut self, object: u32) -> bool;
    /// `e3910`, the state 3 turn: `eax` the object; the live host runs
    /// [`turn::state3_turn`].
    async fn state3_turn(&mut self, object: u32);
    /// `10f340`: `eax` the object, stack: a request word, an animation name;
    /// `al`, whether the object's animation can play it.
    async fn animation_ready(&mut self, object: u32, request: u32, name: u32) -> bool;
    /// `113e40`: `eax` the object; `al`. The live host runs
    /// [`queries::post_state`].
    async fn post_state(&mut self, object: u32) -> bool;
    /// `b58c0`: stack: the entity (body `+d4`), `flags`.
    async fn entity_event(&mut self, entity: u32, flags: u32);
    /// `111650`, the unit animation state: stack: the object, `request`
    /// (the update's three-word record); `al`.
    async fn unit_animation(&mut self, object: u32, request: u32) -> bool;

    /// The movement steps games registered ([`crate::steps`]); the
    /// process's registry unless a host holds its own.
    fn movement_steps(&self) -> std::sync::Arc<crate::steps::MovementSteps> {
        crate::steps::registered()
    }

    /// The match's physics; the first call of a match seals it against a
    /// rules override ([`crate::movement`]).
    fn movement_model(&mut self) -> crate::movement::MovementModel {
        crate::movement::resolve_physics()
    }

    /// The format of the definition `datum` (the loaded map's format
    /// table, `sim_tags::formats`).
    fn format_of(&self, datum: u32) -> sim_tags::formats::TagFormat {
        sim_tags::formats::of(datum)
    }

    /// The game store of section `kind` the host holds for a registered
    /// step ([`crate::steps::StepHost::store`]); none until the host holds one.
    fn step_store(&mut self, kind: u16) -> Option<&mut dyn sim_world::Store> {
        let _ = kind;
        None
    }

    /// The movement table the loaded map's globals carry for the game whose
    /// data `claims` accepts a tag's format for ([`crate::steps::MovementTable`]);
    /// `None` when the map's globals carry none. Asked only for a biped whose
    /// definition lacks the model's data, under a model other than Halo 2's.
    fn step_match_movement(
        &self,
        claims: &dyn Fn(sim_tags::formats::TagFormat) -> bool,
    ) -> Option<crate::steps::MovementTable> {
        let _ = claims;
        None
    }

    /// The `bipd` record of `object`'s definition.
    fn step_biped(&mut self, object: u32) -> Option<std::sync::Arc<sim_tags::generated::Bipd>> {
        let _ = object;
        None
    }

    /// Runs `f` over the loaded map's tags for a registered step
    /// ([`crate::steps::StepHost::with_tags`]); `false` for a host with
    /// none.
    fn step_tags(&mut self, f: &mut dyn FnMut(&dyn sim_tags::TagBytes)) -> bool {
        let _ = f;
        false
    }

    /// Runs `f` over the level's structure for a registered step
    /// ([`crate::steps::StepHost::with_structure`]); `false` for a host
    /// with none.
    fn step_structure(&mut self, f: &mut dyn FnMut(&crate::steps::StructureView<'_>)) -> bool {
        let _ = f;
        false
    }

    /// Carries out what a registered step asked for `object`
    /// ([`crate::steps::StepHost::request`]), in the order asked, after the
    /// step's move is placed ([`step_host::finish`]). A host that cannot
    /// names the request's kind once.
    async fn step_request(&mut self, object: u32, request: crate::steps::Request) {
        let _ = object;
        logging::gap!(
            (),
            "the biped host does not carry out a registered step's {} request (docs/games/h3/bipeds.md, \"The engine host\")",
            request.name()
        );
    }

    /// Whether the host runs a move for a registered step: it has a
    /// collision world to slide the biped's pill through
    /// ([`Self::step_hulls`], [`Self::step_ray`]). A host without one gives
    /// the step no motion, and the step is a named gap.
    fn step_collides(&self) -> bool {
        false
    }

    /// The convex hulls of the collision world, for the exact pill slide
    /// ([`step_host`]).
    fn step_hulls(&self) -> Option<std::sync::Arc<Vec<sim_collision::hulls::Hull>>> {
        sim_collision::hulls::current()
    }

    /// The nearest surface of the level's structure and objects along the
    /// ray from `start` by `delta` (world axes); `None` for a miss.
    async fn step_ray(&mut self, start: [f32; 3], delta: [f32; 3]) -> Option<step_host::RayHit> {
        let _ = (start, delta);
        None
    }

    /// What the nearest surface along the ray from `start` by `delta` is: the
    /// level's structure or an object (its handle). A diagnostic of the
    /// slide's hits ([`step_host::Slide`]); `None` for a miss or a host that
    /// cannot tell.
    async fn step_source(&mut self, start: [f32; 3], delta: [f32; 3]) -> Option<step_host::HitSource> {
        let _ = (start, delta);
        None
    }

    /// Whether `object` is a machine: a lift, a door, a wheel.
    fn step_is_machine(&self, object: u32) -> bool {
        self.table().at_slot_of(object).is_some_and(|(_, r)| r.kind == MACHINE)
    }

    /// `object`'s crouch request changed: its physics body's shape is built
    /// again (`1c3770`).
    async fn step_shape_changed(&mut self, object: u32) {
        let _ = object;
    }

    /// Whether [`Self::step_surface_near`] answers: the host can sweep a
    /// sphere against the level's structure and objects. A host that cannot
    /// leaves the move on [`Self::step_ray`] alone.
    fn step_sweeps(&self) -> bool {
        false
    }

    /// Whether the collision queries meet the objects a placed biped must
    /// not pass: vehicles, machines, crates, bipeds and creatures, whether or not
    /// their body state carries the in-world bit (bit 22) the retail ground
    /// probe asks for, which a vehicle and a crate lack. [`step_host::object_clip`]
    /// holds it for its queries only. The default has nothing to switch.
    fn step_solid_objects(&mut self, on: bool) {
        let _ = on;
    }

    /// The nearest point of the level's structure and objects within
    /// `radius` of `center`, `None` when there is none. For a mean push
    /// between two faces the ray to either can be longer than the radius.
    /// `ray_reach` bounds that ray independently. The sphere sweep of
    /// [`step_host`] supplies its direction so a second approaching face
    /// can stop a move tangent to the nearest one. A resting query passes zero.
    async fn step_surface_near(&mut self, center: [f32; 3], radius: f32, ray_reach: f32, _direction: [f32; 3]) -> Option<[f32; 3]> {
        let _ = (center, radius, ray_reach);
        None
    }

    /// `object`'s root motion this frame for a registered step (forward,
    /// left, up, per frame, in the object's frame; [`crate::steps::Motion`]);
    /// `None` when the host cannot read the animation's.
    async fn step_root_motion(&mut self, object: u32) -> Option<[f32; 3]> {
        let _ = object;
        None
    }

    /// The world's gravity in world units a second squared; `None` when the
    /// host does not know it.
    fn step_gravity(&self) -> Option<f32> {
        None
    }

    /// The globals' player information (the converted `matg`'s); `None`
    /// when the host reads none (the step then runs on neutral numbers).
    fn step_player_info(&self) -> Option<crate::player_traits::PlayerInfo> {
        None
    }

    /// The traits of `object`'s player `player` (the handle; Halo 2's
    /// variant options and the player record's speed); neutral for a host
    /// that reads none.
    fn step_player_traits(&self, player: u32) -> crate::player_traits::PlayerTraits {
        let _ = player;
        Default::default()
    }

    /// The game's tick number, which the ground carry cap compares with the
    /// tick its kept anchor was stored on; `None` when the host has no clock
    /// (the cap then never applies).
    fn step_tick(&self) -> Option<u32> {
        None
    }

    /// The game's difficulty (the game globals' short `+0x132`, 0 easy to
    /// 3 legendary); `None` for a host that reads none.
    fn step_difficulty(&self) -> Option<i16> {
        None
    }

    /// The velocity of the ground object `object` stands on (Halo 2's
    /// support velocity, `109e00`, the one the jump reads); `None` on static
    /// ground or for a host that does not know it.
    async fn step_ground_velocity(&mut self, object: u32) -> Option<[f32; 3]> {
        let _ = object;
        None
    }

    /// Moves Halo 2's physics component to where a registered step left
    /// `object` (`object_set_position`, `b75a0`, with the object's forward
    /// and up), so the component and the step never disagree. A host that
    /// holds no component does nothing.
    async fn step_place(&mut self, object: u32, position: [f32; 3], forward: [f32; 3], up: [f32; 3]) {
        let _ = (object, position, forward, up);
    }

    /// `1c6d00`, Halo 2's channel root motion: the movement data of the clip
    /// the channel at the guest address `channel` plays, at its current
    /// frame, as a displacement per animation frame (forward, left, up;
    /// the floats' bits). The host takes the rate and the 30 the guest
    /// scales its answer by out again; `None` for a host that cannot call
    /// it.
    async fn root_sample(&mut self, channel: u32) -> Option<[u32; 3]> {
        let _ = channel;
        None
    }
}

#[cfg(test)]
pub(crate) mod fake {
    //! A host over a byte map whose callouts are scripted.

    use super::BipedHost;
    use crate::{ObjectRecord, ObjectTable};
    use std::collections::HashMap;
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    #[derive(Default)]
    pub(crate) struct Fake {
        pub(crate) mem: HashMap<u32, u8>,
        pub(crate) table: ObjectTable,
        pub(crate) answers: HashMap<u32, bool>,
        pub(crate) calls: Vec<(u32, u32, u32)>,
        /// The other callouts, as `name(args)`.
        pub(crate) log: Vec<String>,
        /// What `root_velocity` answers.
        pub(crate) velocity: [u32; 3],
        /// The bytes of `frame` taken.
        pub(crate) frames: u32,
        /// What `normalize` answers (a float's bits).
        pub(crate) length: u32,
        /// What the registered fake step answers; `None` registers no step.
        pub(crate) registered: Option<crate::steps::Step>,
        /// Register the step under another key and let it turn the biped itself.
        pub(crate) turns: Option<(crate::movement::MovementModel, sim_tags::formats::TagFormat)>,
        /// Optional second model, which owns its facing, for mixed matches.
        pub(crate) other_step: Option<(crate::movement::MovementModel, sim_tags::formats::TagFormat)>,
        /// The fake step's calls, shared with the registry's copies.
        pub(crate) step_log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
        /// The match's movement model.
        pub(crate) model: crate::movement::MovementModel,
        /// The format `format_of` answers for every definition.
        pub(crate) format: sim_tags::formats::TagFormat,
        /// Whether the fake runs a move (`step_collides`), with its floor: a
        /// plane facing up at that height.
        pub(crate) floor: Option<f32>,
        /// The `bipd` the fake answers a step.
        pub(crate) bipd: Option<std::sync::Arc<sim_tags::generated::Bipd>>,
        /// The movement table the fake's Halo 3 globals carry.
        pub(crate) match_table: Option<crate::steps::MovementTable>,
        /// The root motion and the gravity the fake answers a step.
        pub(crate) root: Option<[f32; 3]>,
        pub(crate) gravity: Option<f32>,
        /// The player information and traits the fake answers a step.
        pub(crate) player_info: Option<crate::player_traits::PlayerInfo>,
        pub(crate) player_traits: crate::player_traits::PlayerTraits,
        /// The velocity the fake's ground object has, and the places the
        /// step asked the physics component moved to.
        pub(crate) ground: Option<[f32; 3]>,
        /// The tick the fake's clock reads.
        pub(crate) tick: Option<u32>,
        pub(crate) placed: Vec<(u32, [f32; 3])>,
        /// Whether the object under the feet is a machine.
        pub(crate) machine: bool,
        /// How often a step asked for the body's shape again.
        pub(crate) reshaped: usize,
        /// The requests a step asked the fake to carry out, each with the
        /// number of places made before it.
        pub(crate) requested: Vec<(u32, crate::steps::Request, usize)>,
        /// What the fake's `1c6d00` answers (the bits), and the calls it took
        /// as `[channel, clip]`.
        pub(crate) sample: Option<[u32; 3]>,
        /// Answers by clip reference; they win over `sample`.
        pub(crate) samples: HashMap<u32, [u32; 3]>,
        pub(crate) sampled: Vec<[u32; 2]>,
        /// The source queries the fake answered (as a structure hit).
        pub(crate) sourced: usize,
        /// Whether the surfaces the fake's rays find are an object's.
        pub(crate) objects: bool,
        /// The values `step_solid_objects` was given, in order.
        pub(crate) solid: Vec<bool>,
        /// The bipeds [`Fake::biped`] made.
        bodies: Vec<u32>,
        /// The stores the fake holds for a registered step.
        pub(crate) stores: crate::steps::HeldStores,
        /// The rays asked of `step_ray`.
        pub(crate) rays: Vec<([f32; 3], [f32; 3])>,
        pub(crate) sphere_radii: Vec<f32>,
        pub(crate) ray_reaches: Vec<f32>,
        /// The boxes (`[min, max]`) the fake's sphere queries answer from;
        /// `None` is a host that cannot sweep.
        pub(crate) boxes: Option<Vec<([f32; 3], [f32; 3])>>,
        /// The hulls the fake's collision world holds.
        pub(crate) hulls: Option<std::sync::Arc<Vec<sim_collision::hulls::Hull>>>,
        /// The classic cheats the fake's tick runs with.
        pub(crate) jetpack: bool,
        pub(crate) super_jump: bool,
        /// What `contact_accepts` answers.
        pub(crate) accepts: u32,
        /// The bumps `contact_bumped` was told of: the biped, its contact, the counter.
        pub(crate) bumped: Vec<(u32, u32, u8)>,
    }

    impl Fake {
        /// A word of the memory that is not an object's.
        pub(crate) fn put(&mut self, at: u32, v: u32) {
            self.write32(at, v);
        }

        /// A biped: a zeroed body of `0x500` bytes at the guest address
        /// `0x1000` a biped, the links none. Answers its handle.
        pub(crate) fn biped(&mut self) -> u32 {
            let mut r = ObjectRecord::with_core(0, 0, 0x500);
            r.body_addr = 0x1000 + 0x1000 * self.table.len();
            let object = self.table.alloc(r).expect("a free slot").raw();
            self.bodies.push(object);
            object
        }
    }

    /// A registered biped step. By default the host turns the biped.
    pub(crate) struct FakeStep {
        turns: Option<(crate::movement::MovementModel, sim_tags::formats::TagFormat)>,
        pub(crate) answer: crate::steps::Step,
        pub(crate) log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl crate::steps::MovementStep for FakeStep {
        fn model(&self) -> crate::movement::MovementModel {
            self.turns.map_or(crate::movement::MovementModel::Halo3, |(model, _)| model)
        }
        fn serves(&self, kind: crate::movement::Kind) -> bool {
            kind == crate::movement::Kind::Biped
        }
        fn claims(&self, format: sim_tags::formats::TagFormat) -> bool {
            format == self.turns.map_or(sim_tags::formats::TagFormat::Halo3, |(_, format)| format)
        }
        fn owns_facing(&self, _: crate::movement::Kind) -> bool {
            self.turns.is_some()
        }
        fn step(&self, _: crate::movement::Kind, object: u32, _: &mut dyn crate::steps::StepHost) -> crate::steps::Step {
            self.log.lock().unwrap().push(format!("step({object:#x})"));
            self.answer
        }
    }

    impl BipedHost for Fake {
        fn read8(&self, a: u32) -> u8 {
            *self.mem.get(&a).unwrap_or(&0)
        }
        fn read16(&self, a: u32) -> u16 {
            u16::from_le_bytes([self.read8(a), self.read8(a + 1)])
        }
        fn read32(&self, a: u32) -> u32 {
            u32::from_le_bytes([self.read8(a), self.read8(a + 1), self.read8(a + 2), self.read8(a + 3)])
        }
        fn write8(&mut self, a: u32, v: u8) {
            self.mem.insert(a, v);
        }
        fn write16(&mut self, a: u32, v: u16) {
            for (i, b) in v.to_le_bytes().into_iter().enumerate() {
                self.mem.insert(a + i as u32, b);
            }
        }
        fn write32(&mut self, a: u32, v: u32) {
            for (i, b) in v.to_le_bytes().into_iter().enumerate() {
                self.mem.insert(a + i as u32, b);
            }
        }
        fn table(&self) -> &ObjectTable {
            &self.table
        }
        fn table_mut(&mut self) -> &mut ObjectTable {
            &mut self.table
        }
        async fn action_callback(&mut self, callback: u32, object: u32, index: u32) -> bool {
            self.calls.push((callback, object, index));
            self.answers[&index]
        }
        async fn request_handler(&mut self, handler: u32, object: u32, request: [u32; 8]) -> (u8, u32) {
            self.log.push(format!("request_handler({handler:#x}, {object:#x}, {request:x?})"));
            (1, request[0])
        }
        async fn enter_state(&mut self, object: u32, state: u32) {
            self.log.push(format!("enter_state({object:#x}, {state})"));
        }
        async fn animation_start(&mut self, block: u32, name: u32, args: [u32; 5]) -> u8 {
            self.log.push(format!("animation_start({block:#x}, {name:#x}, {args:x?})"));
            u8::from(self.answers.get(&0x1cd070).copied().unwrap_or(true))
        }
        async fn channels_reset(&mut self, object: u32) {
            self.log.push(format!("channels_reset({object:#x})"));
        }
        async fn block_busy(&mut self, block: u32) -> bool {
            self.log.push(format!("block_busy({block:#x})"));
            self.answers.get(&0x1cc0a0).copied().unwrap_or(false)
        }
        async fn object_rate(&mut self, object: u32, rate: u32) {
            self.log.push(format!("object_rate({object:#x}, {rate:#x})"));
        }
        async fn channels_update(&mut self, object: u32) {
            self.log.push(format!("channels_update({object:#x})"));
        }
        async fn timer_unwake(&mut self, object: u32) {
            self.log.push(format!("timer_unwake({object:#x})"));
        }
        async fn root_velocity(&mut self, object: u32) -> [u32; 3] {
            self.log.push(format!("root_velocity({object:#x})"));
            self.velocity
        }
        async fn fall_impact(&mut self, object: u32, kind: u32, weight: u32) {
            self.log.push(format!("fall_impact({object:#x}, {kind}, {weight:#x})"));
        }
        async fn look_marker(&mut self, _: u32, _: u32, _: u32, _: u32, position: [u32; 3]) -> (bool, [u32; 3]) {
            (true, position)
        }
        async fn look_clamp(&mut self, _: u32, aim: [u32; 3]) -> [u32; 3] {
            aim
        }
        async fn crouch_rate(&mut self, _: u32, _: u32, rate: u32) -> u32 {
            rate
        }
        async fn jump(&mut self, _: u32, _: u32) -> bool {
            false
        }
        async fn contact_accepts(&mut self, _: u32) -> u32 {
            self.accepts
        }
        async fn contact_notice(&mut self, _: u32, _: u32) {}
        async fn contact_target(&mut self, _: u32) -> bool {
            false
        }
        fn jetpack(&self) -> bool {
            self.jetpack
        }
        fn super_jump(&self) -> bool {
            self.super_jump
        }
        async fn contact_bumped(&mut self, object: u32, contact: u32, counter: u8) {
            self.bumped.push((object, contact, counter));
        }
        fn frame(&mut self, bytes: u32) -> u32 {
            let at = 0x7000_0000 + self.frames;
            self.frames += bytes.next_multiple_of(16);
            at
        }
        async fn root(&mut self, object: u32) -> u32 {
            object
        }
        async fn ai_hook(&mut self, _: u32) -> bool {
            false
        }
        async fn damage_packet(&mut self, object: u32, effect: u32) {
            self.log.push(format!("damage_packet({object:#x}, {effect:#x})"));
        }
        async fn velocity_at(&mut self, _: u32, out: u32) {
            for (i, w) in self.velocity.into_iter().enumerate() {
                self.write32(out + 4 * i as u32, w);
            }
        }
        async fn set_velocity(&mut self, object: u32, _: u32) {
            self.log.push(format!("set_velocity({object:#x})"));
        }
        async fn clamp_velocity(&mut self, object: u32, _: u32) {
            self.log.push(format!("clamp_velocity({object:#x})"));
        }
        async fn settle(&mut self, object: u32) {
            self.log.push(format!("settle({object:#x})"));
        }
        async fn wake(&mut self, object: u32) {
            self.log.push(format!("wake({object:#x})"));
        }
        async fn wake_for_post(&mut self, object: u32) {
            self.log.push(format!("wake_for_post({object:#x})"));
        }
        async fn component_update(&mut self, _: u32, _: u32) -> bool {
            false
        }
        async fn world_position(&mut self, _: u32, _: u32) {}
        async fn physics_step(&mut self, _: u32, _: u32, _: u32) {}
        async fn contact_shape(&mut self, _: u32, _: u32) -> Option<u32> {
            None
        }
        async fn landing_gate(&mut self, _: u32, _: u32) -> bool {
            false
        }
        async fn contact_orient(&mut self, vector: u32, basis: u32) {
            self.log.push(format!("contact_orient({vector:#x}, {basis:#x})"));
        }
        async fn actor_speed(&mut self, _: u32) -> u32 {
            0
        }
        async fn collision_query(&mut self, _: u32, _: u32, _: u32, _: u32) -> bool {
            false
        }
        async fn stuck_report(&mut self, object: u32) {
            self.log.push(format!("stuck_report({object:#x})"));
        }
        async fn world_matrix(&mut self, _: u32, _: u32) {}
        async fn physics_prepare(&mut self, _: u32, _: u32, _: bool, _: [u32; 10]) {}
        async fn body_velocity(&mut self, index: u32, component: u32, _: u32) {
            self.log.push(format!("body_velocity({index:#x}, {component:#x})"));
        }
        async fn seat_update(&mut self, object: u32) {
            self.log.push(format!("seat_update({object:#x})"));
        }
        async fn seat_exit(&mut self, object: u32) {
            self.log.push(format!("seat_exit({object:#x})"));
        }
        async fn normalize(&mut self, vector: u32) -> u32 {
            self.log.push(format!("normalize({vector:#x})"));
            self.length
        }
        async fn facing_update(&mut self, object: u32, _: u32) -> bool {
            self.log.push(format!("facing_update({object:#x})"));
            false
        }
        async fn movement_input(&mut self, object: u32, _: u32) {
            self.log.push(format!("movement_input({object:#x})"));
        }
        async fn move_vectors(&mut self, _: u32, up: u32, state: u32, forward: u32) {
            self.log.push(format!("move_vectors({up:#x}, {state:#x}, {forward:#x})"));
        }
        async fn movement_step(&mut self, object: u32, _: u32, _: u32, _: &crate::biped_leaves::KindIds) -> bool {
            self.log.push(format!("movement_step({object:#x})"));
            false
        }
        async fn animation_request(&mut self, object: u32, _: u32, _: u32) {
            self.log.push(format!("animation_request({object:#x})"));
        }
        async fn state3_step(&mut self, object: u32) -> bool {
            self.log.push(format!("state3_step({object:#x})"));
            false
        }
        async fn state3_turn(&mut self, object: u32) {
            self.log.push(format!("state3_turn({object:#x})"));
        }
        async fn animation_ready(&mut self, object: u32, request: u32, name: u32) -> bool {
            self.log.push(format!("animation_ready({object:#x}, {request:#x}, {name:#x})"));
            false
        }
        async fn post_state(&mut self, object: u32) -> bool {
            self.log.push(format!("post_state({object:#x})"));
            false
        }
        async fn entity_event(&mut self, entity: u32, flags: u32) {
            self.log.push(format!("entity_event({entity:#x}, {flags})"));
        }
        async fn unit_animation(&mut self, object: u32, _: u32) -> bool {
            self.log.push(format!("unit_animation({object:#x})"));
            false
        }
        fn movement_steps(&self) -> std::sync::Arc<crate::steps::MovementSteps> {
            let mut steps = crate::steps::MovementSteps::default();
            if let Some(answer) = self.registered {
                steps.register(std::sync::Arc::new(FakeStep { turns: self.turns, answer, log: self.step_log.clone() }));
                if let Some(other) = self.other_step {
                    steps.register(std::sync::Arc::new(FakeStep { turns: Some(other), answer, log: self.step_log.clone() }));
                }
            }
            std::sync::Arc::new(steps)
        }
        fn movement_model(&mut self) -> crate::movement::MovementModel {
            self.model
        }
        fn format_of(&self, _: u32) -> sim_tags::formats::TagFormat {
            self.format
        }
        fn step_store(&mut self, kind: u16) -> Option<&mut dyn sim_world::Store> {
            self.stores.get(kind)
        }
        fn step_biped(&mut self, _: u32) -> Option<std::sync::Arc<sim_tags::generated::Bipd>> {
            self.bipd.clone()
        }
        fn step_match_movement(
            &self,
            claims: &dyn Fn(sim_tags::formats::TagFormat) -> bool,
        ) -> Option<crate::steps::MovementTable> {
            self.match_table.filter(|_| claims(sim_tags::formats::TagFormat::Halo3))
        }
        fn step_collides(&self) -> bool {
            self.floor.is_some()
        }
        fn step_hulls(&self) -> Option<std::sync::Arc<Vec<sim_collision::hulls::Hull>>> {
            self.hulls.clone()
        }
        async fn step_ray(&mut self, start: [f32; 3], delta: [f32; 3]) -> Option<super::step_host::RayHit> {
            self.rays.push((start, delta));
            let floor = self.floor?;
            if delta[2] >= 0.0 || start[2] < floor {
                return None;
            }
            let t = (start[2] - floor) / -delta[2];
            (t <= 1.0).then_some(super::step_host::RayHit { fraction: t, normal: [0.0, 0.0, 1.0] })
        }
        fn step_sweeps(&self) -> bool {
            self.boxes.is_some()
        }
        async fn step_surface_near(&mut self, center: [f32; 3], radius: f32, ray_reach: f32, _direction: [f32; 3]) -> Option<[f32; 3]> {
            self.sphere_radii.push(radius);
            self.ray_reaches.push(ray_reach);
            let mut best: Option<([f32; 3], f32)> = None;
            for (lo, hi) in self.boxes.as_deref()? {
                let p = [0, 1, 2].map(|i| center[i].clamp(lo[i], hi[i]));
                let d = (0..3).map(|i| (center[i] - p[i]).powi(2)).sum::<f32>().sqrt();
                if d <= radius && best.is_none_or(|(_, b)| d < b) {
                    best = Some((p, d));
                }
            }
            best.map(|(p, _)| p)
        }
        async fn step_source(&mut self, _: [f32; 3], _: [f32; 3]) -> Option<super::step_host::HitSource> {
            self.sourced += 1;
            Some(if self.objects { super::step_host::HitSource::Object(7) } else { super::step_host::HitSource::Structure })
        }
        fn step_solid_objects(&mut self, on: bool) {
            self.solid.push(on);
        }
        async fn step_root_motion(&mut self, _: u32) -> Option<[f32; 3]> {
            self.root
        }
        fn step_gravity(&self) -> Option<f32> {
            self.gravity
        }
        fn step_player_info(&self) -> Option<crate::player_traits::PlayerInfo> {
            self.player_info
        }
        fn step_player_traits(&self, _: u32) -> crate::player_traits::PlayerTraits {
            self.player_traits
        }
        fn step_tick(&self) -> Option<u32> {
            self.tick
        }
        async fn step_ground_velocity(&mut self, _: u32) -> Option<[f32; 3]> {
            self.ground
        }
        async fn step_place(&mut self, object: u32, position: [f32; 3], _: [f32; 3], _: [f32; 3]) {
            self.placed.push((object, position));
        }
        fn step_is_machine(&self, _: u32) -> bool {
            self.machine
        }
        async fn step_shape_changed(&mut self, _: u32) {
            self.reshaped += 1;
        }
        async fn step_request(&mut self, object: u32, request: crate::steps::Request) {
            self.requested.push((object, request, self.placed.len()));
        }
        async fn root_sample(&mut self, channel: u32) -> Option<[u32; 3]> {
            // The channel is in an object's body, which the record holds.
            let object = self.bodies.iter().copied().find(|&o| {
                let at = self.rec(o).body_addr;
                (at..at + 0x500).contains(&channel)
            })?;
            let clip = self.rec(object).body_u32((channel - self.rec(object).body_addr + 4) as usize);
            self.sampled.push([channel, clip]);
            self.samples.get(&clip).copied().or(self.sample)
        }
    }

    /// Runs a future whose host never waits.
    pub(crate) fn block_on<F: Future>(f: F) -> F::Output {
        let mut f = pin!(f);
        let mut cx = Context::from_waker(Waker::noop());
        match f.as_mut().poll(&mut cx) {
            Poll::Ready(v) => v,
            Poll::Pending => panic!("a scripted host answers every callout at once"),
        }
    }
}
