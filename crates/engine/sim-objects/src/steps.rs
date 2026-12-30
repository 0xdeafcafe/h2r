//! The movement seam (docs/dev/multi-game.md, "Seams"): a game moves a
//! biped or vehicle through a [`MovementStep`] it registers at startup
//! (Halo 2's vehicle step is the engine's own update,
//! [`crate::vehicle::Halo2Step`]), and the engine's one dispatch ([`crate::movement::route`])
//! asks the registry. The engine names no game here: a step says which
//! [`MovementModel`] key it serves and claims a biped definition by the
//! format the loaded map's table records for it (rule 5, by content), a
//! vehicle definition by the record it carries
//! ([`MovementStep::claims_vehicle`]).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use sim_tags::formats::TagFormat;
use sim_world::Store;

use crate::movement::{Claim, Data, Kind, MovementModel};

/// What a step did this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The step moved the object: Halo 2's update does not run.
    Ran,
    /// The step is not ported: a named gap the caller logs before Halo 2's
    /// update runs.
    Unported(&'static str),
}

/// What a biped's movement reads from the object and writes back, in
/// plain numbers: the engine fills it from the object (the control
/// record, the animation's root motion, the move's contacts) and a step
/// never sees guest memory. World axes, 30 Hz ticks, radians. The fields
/// are the ground input record of Halo 3's character physics
/// (docs/games/h3/notes/2026-12-06-h3-bipeds-research.md, "Ground step").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    /// The object's position (in; out when [`Motion::placed`]).
    pub position: [f32; 3],
    /// The object's velocity (in and out).
    pub velocity: [f32; 3],
    /// The object's forward unit vector (its xy turns the animation's
    /// forward and left motion into the world). In and out: the host
    /// writes back a forward the step changed.
    pub forward: [f32; 3],
    /// The unit's throttle (forward, left, up), desired facing and desired
    /// aim, as the control record holds them.
    pub throttle: [f32; 3],
    pub desired_facing: [f32; 3],
    /// The control requests a body turn even inside the ordinary idle facing cone.
    pub precise_facing: bool,
    pub desired_aim: [f32; 3],
    /// The unit's aim (`UnitPart::aim`): where the unit update has turned
    /// it toward the desired aim, which the animation's aim reads.
    pub aim: [f32; 3],
    /// The unit normal of the ground under the feet (the input's `+0x90`);
    /// `None` when nothing is under the feet. With contacts from the host
    /// ([`StepHost::contacts`]) a contact the ground rule picks replaces
    /// it and it is kept when none is picked; without them it is the host's.
    pub ground_normal: Option<[f32; 3]>,
    /// The velocity of the ground object under the feet, zero on static ground.
    pub ground_velocity: [f32; 3],
    /// The playing animations' root motion this frame in the object's
    /// frame (forward, left, up), per frame as the animation holds it,
    /// each animation weighted by its blend weight and its playback rate
    /// (`0x822faf30` multiplies by `rate × 30`, so the step does the 30).
    pub root_motion: [f32; 3],
    /// The crouch fraction, 0 standing to 1 crouched (in and out), whether
    /// crouch is held, and whether the object is crouching (its flag).
    pub crouch: f32,
    pub crouch_held: bool,
    pub crouching: bool,
    /// The stun term (0 to 1) and whether the biped is a player's
    /// (`use_player_physics`).
    pub stun: f32,
    pub player: bool,
    /// The player's full-speed factor (1 at retail numbers) and the
    /// globals' stun movement penalty (`player_information`).
    pub full_speed: f32,
    pub stun_penalty: f32,
    /// The adhesion push is off this tick (the input's byte `+0xb0`, or
    /// the jump's time gate).
    pub jumped: bool,
    /// The input's braking flag (flag bit 11): the acceleration limit may
    /// boost when the change reverses the velocity.
    pub brake: bool,
    /// The input's flag bit 5 and its factor `+0x9c`: the horizontal
    /// change is scaled by one less the factor.
    pub lateral_damping: Option<f32>,
    /// The input's flag bit 4 and its gravity `+0x14c`: when the change is
    /// cut, the vertical change falls by `dt * gravity`.
    pub gravity: Option<f32>,
    /// The air acceleration (the input's `+0x164`): the horizontal change
    /// an airborne biped may make in a second. 0 leaves no air control.
    pub air_acceleration: f32,
    /// The host biped's airborne animation flag. A player can still steer
    /// with animation motion while this flag is set.
    pub unit_airborne: bool,
    /// The move found ground under an airborne biped, or a ground biped
    /// that just landed, at this downward speed (the object's `+0x538`);
    /// `None` when it did not.
    pub landing_speed: Option<f32>,
    /// The landing is forced hard (the object's flag halfword `+0x448`,
    /// bit 1).
    pub landing_forced: bool,
    /// The jump input is held (the object's flag `+0x188`, bit 1).
    pub jump_held: bool,
    /// A player's jump cooldown (the object's signed byte `+0x491`); `None`
    /// for an object without a player (`+0x17c`). The step sets it to the
    /// cooldown when a jump launches.
    pub jump_cooldown: Option<i8>,
    /// The object's up vector (`+0x6c`), which the jump lifts along. In
    /// and out, as `forward`.
    pub up: [f32; 3],
    /// A player's jump penalty (the globals' `player_information +0x38`),
    /// scaled by `stun`; `None` for an object without a player.
    pub jump_penalty: Option<f32>,
    /// The object has a player handle (`+0x16c`): the jump hook runs, and
    /// may replace the launch velocity by `jump_assist`.
    pub jump_hook: bool,
    pub jump_assist: Option<[f32; 3]>,
    /// The object's flag `+0xac` bit 9: its velocity is a fixed one, so it
    /// never leaves the ground (`0x82385420`).
    pub fixed_velocity: bool,
    /// The physics mode byte `+0x4c2` is 1 (the ground mode's).
    pub physics_ground: bool,
    /// The world's gravity, in the world's units a second squared, as the
    /// host reads it; `None` when it has none. The game's step applies its
    /// own gravity scale to it (a biped's `gravity_scale`).
    pub world_gravity: Option<f32>,
    /// What the ground carry cap reads (`h3_sim::ground::carry_cap`);
    /// `None` leaves the velocity alone.
    pub ground_carry: Option<GroundCarry>,
    /// A player's gravity scale (its traits' gravity, `0x820f0748`); `None`
    /// for an object without a player, whose scale is its definition's.
    pub player_gravity: Option<f32>,
    /// The game tick, which the ground carry cap compares with the tick its
    /// kept anchor was stored on (0 when the host has no clock).
    pub tick: u32,
    /// The globals' `full_speed_multiplier` (retail 1) and the ramp's
    /// fraction (0 to 1, how far the player has come to full speed); the
    /// full-speed factor is `(multiplier - 1) x ramp + full_speed`.
    pub full_speed_multiplier: f32,
    pub full_speed_ramp: f32,
    /// The game's difficulty (0 easy to 3 legendary, the game globals'
    /// short `+0x132`); `None` when the host reads none.
    pub difficulty: Option<i16>,
    /// The step moved the object through the structure itself (out): the
    /// host places it at `position` with `velocity` and runs no move of its
    /// own (a game whose step collides, as Halo 1's biped move does).
    pub placed: bool,
    /// The unit's melee action (Halo 2's action `0x1b`, its update
    /// `ea090`) while it runs; `None` when it does not. In and out: a step
    /// that times the melee itself writes back the strike tick and the
    /// length the action runs on, and the action's strike `cf3d0` is the
    /// one hit.
    pub melee: Option<MeleeAction>,
}

/// A unit's melee action, the bytes of the unit's action record that the
/// action's update `ea090` counts on (docs/games/h3/bipeds.md, "The engine
/// host").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeleeAction {
    /// `+0x32`: the ticks the action has run (0 on the tick it began).
    pub tick: u8,
    /// `+0x33`: the tick the strike `cf3d0` runs on.
    pub strike: u8,
    /// `+0x35`: the ticks the action runs for.
    pub length: u8,
}

/// What the ground carry cap reads (`0x820e81e4`), the vectors of the
/// input record, named by where the retail code reads them. The host fills
/// `origin` and `moved_to` (the position the move starts from and where the
/// ground carries it in the tick); the game's step fills the anchors (the
/// animation velocity and the one it kept) and drops the cap on a tick that
/// does not follow the one the anchor was kept on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GroundCarry {
    /// The object record's vector at `+0x64`, which the move's offset is
    /// measured from.
    pub origin: [f32; 3],
    /// The input's vector at `+0x134`: where the move ended.
    pub moved_to: [f32; 3],
    /// The input's vector at `+0x154` this tick, and the one the motor kept
    /// at `+0x10` from the previous tick.
    pub anchor: [f32; 3],
    pub anchor_last: [f32; 3],
}

impl Default for Motion {
    fn default() -> Self {
        Motion {
            position: [0.0; 3],
            velocity: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            throttle: [0.0; 3],
            desired_facing: [1.0, 0.0, 0.0],
            precise_facing: false,
            desired_aim: [1.0, 0.0, 0.0],
            aim: [1.0, 0.0, 0.0],
            ground_normal: None,
            ground_velocity: [0.0; 3],
            root_motion: [0.0; 3],
            crouch: 0.0,
            crouch_held: false,
            crouching: false,
            stun: 0.0,
            player: false,
            full_speed: 1.0,
            stun_penalty: 0.0,
            jumped: false,
            brake: false,
            lateral_damping: None,
            gravity: None,
            air_acceleration: 0.0,
            unit_airborne: false,
            landing_speed: None,
            landing_forced: false,
            jump_held: false,
            jump_cooldown: None,
            up: [0.0, 0.0, 1.0],
            jump_penalty: None,
            jump_hook: false,
            jump_assist: None,
            fixed_velocity: false,
            physics_ground: true,
            world_gravity: None,
            ground_carry: None,
            player_gravity: None,
            tick: 0,
            full_speed_multiplier: 1.0,
            full_speed_ramp: 0.0,
            difficulty: None,
            placed: false,
            melee: None,
        }
    }
}

/// The biped movement numbers a match's globals carry for one game: what a
/// biped whose definition lacks that game's data moves by under that
/// game's model ("the object's numbers, else the match's",
/// docs/games/h3/bipeds.md, "Which objects"). The fields are the `bipd`
/// fields a registered step reads, under their names; the host reads them
/// from the globals tag of the model's game ([`MovementTable::from_floats`]
/// takes them in [`MovementTable::NAMES`]' order) and [`Self::applied_to`]
/// lays them over the object's own record.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MovementTable {
    pub jump_velocity: f32,
    pub maximum_soft_landing_time: f32,
    pub maximum_hard_landing_time: f32,
    pub minimum_soft_landing_velocity: f32,
    pub minimum_hard_landing_velocity: f32,
    pub maximum_hard_landing_velocity: f32,
    pub stun_duration: f32,
    pub crouch_transition_velocity: f32,
    pub downhill_velocity_scale: f32,
    pub uphill_velocity_scale: f32,
    pub negative_sine_downhill_falloff_angle: f32,
    pub sine_uphill_falloff_angle: f32,
    pub sine_uphill_cutoff_angle: f32,
    pub ground_adhesion_velocity_scale: f32,
    pub airborne_reaction_time_scale: f32,
    pub gravity_scale: f32,
}

impl MovementTable {
    /// The field names, in the order of the globals' block and of
    /// [`Self::from_floats`].
    pub const NAMES: [&'static str; 16] = [
        "jump_velocity",
        "maximum_soft_landing_time",
        "maximum_hard_landing_time",
        "minimum_soft_landing_velocity",
        "minimum_hard_landing_velocity",
        "maximum_hard_landing_velocity",
        "stun_duration",
        "crouch_transition_velocity",
        "downhill_velocity_scale",
        "uphill_velocity_scale",
        "negative_sine_downhill_falloff_angle",
        "sine_uphill_falloff_angle",
        "sine_uphill_cutoff_angle",
        "ground_adhesion_velocity_scale",
        "airborne_reaction_time_scale",
        "gravity_scale",
    ];

    /// The table of floats in [`Self::NAMES`]' order.
    pub fn from_floats(f: [f32; 16]) -> Self {
        MovementTable {
            jump_velocity: f[0],
            maximum_soft_landing_time: f[1],
            maximum_hard_landing_time: f[2],
            minimum_soft_landing_velocity: f[3],
            minimum_hard_landing_velocity: f[4],
            maximum_hard_landing_velocity: f[5],
            stun_duration: f[6],
            crouch_transition_velocity: f[7],
            downhill_velocity_scale: f[8],
            uphill_velocity_scale: f[9],
            negative_sine_downhill_falloff_angle: f[10],
            sine_uphill_falloff_angle: f[11],
            sine_uphill_cutoff_angle: f[12],
            ground_adhesion_velocity_scale: f[13],
            airborne_reaction_time_scale: f[14],
            gravity_scale: f[15],
        }
    }

    /// `bipd` with the table's numbers over its own: the object keeps its
    /// shape, its look and everything else it has, and moves by the match's
    /// numbers.
    pub fn applied_to(&self, bipd: &sim_tags::generated::Bipd) -> sim_tags::generated::Bipd {
        let mut b = bipd.clone();
        b.jump_velocity = self.jump_velocity;
        b.maximum_soft_landing_time = self.maximum_soft_landing_time;
        b.maximum_hard_landing_time = self.maximum_hard_landing_time;
        b.minimum_soft_landing_velocity = self.minimum_soft_landing_velocity;
        b.minimum_hard_landing_velocity = self.minimum_hard_landing_velocity;
        b.maximum_hard_landing_velocity = self.maximum_hard_landing_velocity;
        b.stun_duration = self.stun_duration;
        b.crouch_transition_velocity = self.crouch_transition_velocity;
        b.downhill_velocity_scale = self.downhill_velocity_scale;
        b.uphill_velocity_scale = self.uphill_velocity_scale;
        b.negative_sine_downhill_falloff_angle = self.negative_sine_downhill_falloff_angle;
        b.sine_uphill_falloff_angle = self.sine_uphill_falloff_angle;
        b.sine_uphill_cutoff_angle = self.sine_uphill_cutoff_angle;
        b.ground_adhesion_velocity_scale = self.ground_adhesion_velocity_scale;
        b.airborne_reaction_time_scale = self.airborne_reaction_time_scale;
        b.gravity_scale = self.gravity_scale;
        b
    }
}

/// One contact point the move left on an object's rigid bodies, as the
/// step reads it (Halo 3's `0x44`-byte contact points: `+0x20` the
/// point's height, `+0x24..+0x2c` its normal).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// The contact point's height (world z).
    pub height: f32,
    /// The surface's unit normal at the point.
    pub normal: [f32; 3],
    /// The contact record's flag bit 1 (the halfword `+0x3e`): the contact
    /// iterator `0x820e7880` skips a point that has it, unless asked for
    /// all of them (`0x820e7498` does not).
    pub ignored: bool,
}

/// The contacts of one object's move (world axes), game-neutral: the game's
/// step applies its own rule to them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contacts {
    /// The object's origin height (the input's `+0x100`).
    pub origin_z: f32,
    /// The direction the ground rule measures a contact normal against
    /// (the input's `+0x90`; the object's up for a biped standing upright).
    pub reference: [f32; 3],
    /// The points, in the order the move left them.
    pub points: Vec<Contact>,
}

/// The object that holds a biped up where the structure does not: a crate,
/// a machine, a vehicle or another biped ([`StepHost::footing`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Footing {
    pub object: u32,
    /// Where its surface is under the feet, world axes.
    pub point: [f32; 3],
    /// The surface's unit normal.
    pub normal: [f32; 3],
}

/// A rigid object's pose and velocities as the host holds them, world
/// axes: what a step that moves the whole body reads at the start of its
/// tick and hands back as its target ([`StepHost::set_body`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Body {
    /// The object's origin (its model's).
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    /// World units a second.
    pub velocity: [f32; 3],
    /// Radians a second about the vector's axis.
    pub angular: [f32; 3],
    /// The object rides a parent: its pose is the parent's to set.
    pub attached: bool,
}

/// The control a unit's driver gives it, as the host reads it from the
/// unit (game-neutral: a step maps it to its own control words).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Control {
    /// Forward, left and up throttle.
    pub throttle: [f32; 3],
    /// The desired facing and aim, world axes.
    pub facing: [f32; 3],
    pub aim: [f32; 3],
    /// The crouch and jump requests.
    pub crouch: bool,
    pub jump: bool,
    /// The unit is driven by an AI actor (its unit part's `actor` is set).
    pub ai: bool,
    /// The vehicle is held where it is: Halo 2's hover (vehicle `+0x348`
    /// bit 2, set by `VEHICLE_HOVER` `0xf0fd0`, which `vehicle_hover` and
    /// the end of a `recording_play_and_hover` call). Its own type physics
    /// skips while it is set.
    pub hover: bool,
    /// The driver's and the gunner's seat power, 0 to 1
    /// (`vehicle::seat_power`): Halo 2's ramped power for a powered seat,
    /// else 1 while the seat is held and 0 while it is empty. An empty
    /// vehicle's is 0.
    pub power: [f32; 2],
}

/// The level's structure as a step may query it: the active structure's
/// collision BSP, decoded once, the memory the structure's words are read
/// from, and the tables a game's own queries need, all borrowed from the
/// host for the call. The game builds its queries on it
/// (`h1_sim::structure::Structure`).
pub struct StructureView<'a> {
    pub bsp: &'a sim_collision::Bsp,
    pub memory: &'a dyn sim_collision::GuestRead,
    /// Moves whenever the tables below (all but the breakable mask) may
    /// have changed: a step may keep what it derives from them under it.
    /// 0 is no promise (derive again every call).
    pub generation: u64,
    /// The structure tag's address (its clusters and water rows).
    pub structure: u32,
    /// Each BSP leaf's cluster, `-1` none.
    pub leaf_clusters: &'a [i16],
    /// Each structure material index's global material name; `None` when
    /// the host cannot name it (no material, or no map strings
    /// registered: [`register_map_strings`]).
    pub materials: &'a [Option<String>],
    /// The breakable mask (bit set: the surface stands), `None` for a
    /// structure with no broken surfaces.
    pub intact: Option<&'a [u32]>,
    /// The world bounds, lower then upper corner.
    pub world_bounds: ([f32; 3], [f32; 3]),
    /// The structure's vehicle floor and ceiling, 0 for none.
    pub vehicle_limits: (f32, f32),
    /// The level's bodies of water and the game tick to read them at, for a
    /// step that floats its objects itself ([`MovementStep::reads_water`]);
    /// `None` where the host lends none.
    pub water: Option<(&'a sim_core::water::Bodies, u32)>,
}

/// Something a step asks the host's own systems to do for its object
/// (effects, seats, removal): the step's game decides when, the host how.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    /// Play the definition's contact effect `effect` at its contact point
    /// `contact` (footsteps, landings, a jump).
    ContactEffect { effect: u16, contact: u16 },
    /// The unit leaves its seat.
    ExitSeat,
    /// The unit is thrown out of its seat.
    Eject,
    /// The object is removed from the game (it left the world).
    Remove,
    /// A hard landing: the game globals' falling damage effect at `scale`
    /// (0 to 1 between the harmful landing speeds).
    FallingDamage { scale: f32 },
    /// The step drives airborne motion but leaves the terminal speed,
    /// immunity and distance damage checks to the host after placement.
    CheckTerminalFall,
    /// A fall past the terminal speed: the game globals' distance damage
    /// effect, whole.
    TerminalDamage,
}

impl Request {
    /// The request's kind, without its words (a named gap's text).
    pub fn name(&self) -> &'static str {
        match self {
            Request::ContactEffect { .. } => "contact effect",
            Request::ExitSeat => "seat exit",
            Request::Eject => "seat ejection",
            Request::Remove => "removal",
            Request::FallingDamage { .. } => "falling damage",
            Request::CheckTerminalFall => "terminal fall check",
            Request::TerminalDamage => "terminal damage",
        }
    }
}

/// What a step may reach beyond its object handle; the host owns all of
/// it. A host that has none of it answers `None` and the step is
/// unported (a named gap) until the host is wired.
pub trait StepHost {
    /// A pending request to right the vehicle. Clear only when accepted.
    fn right_vehicle(&mut self) -> u8 { 0 }
    fn righting_started(&mut self) {}
    /// The game's store of section `kind` in the host's world
    /// (`sim_world::World::store_mut`); a step downcasts it through
    /// [`Store::as_any_mut`].
    fn store(&mut self, kind: u16) -> Option<&mut dyn Store>;
    /// `object`'s motion record.
    fn motion(&mut self, object: u32) -> Option<Motion>;
    /// The motion the step left, written back to `object`.
    fn set_motion(&mut self, object: u32, motion: &Motion);
    /// The `bipd` record of `object`'s definition.
    fn biped(&mut self, object: u32) -> Option<Arc<sim_tags::generated::Bipd>>;
    /// The contacts the move left on `object`; `None` when the host runs
    /// no move for it (the step then has no ground information of its own).
    fn contacts(&mut self, object: u32) -> Option<Contacts> {
        let _ = object;
        None
    }
    /// The object under `object`'s feet, for a step that takes no contacts
    /// ([`MovementStep::needs_biped_ground`]) and whose own queries are of
    /// the structure alone.
    fn footing(&mut self, object: u32) -> Option<Footing> {
        let _ = object;
        None
    }
    /// The full datum of `object`'s definition tag.
    fn definition(&mut self, object: u32) -> Option<u32> {
        let _ = object;
        None
    }
    /// Runs `f` over the loaded map's tags; `false` when the host has none
    /// to give (`f` is not run).
    fn with_tags(&mut self, f: &mut dyn FnMut(&dyn sim_tags::TagBytes)) -> bool {
        let _ = f;
        false
    }
    /// `object`'s pose and velocities.
    fn body(&mut self, object: u32) -> Option<Body> {
        let _ = object;
        None
    }
    /// The body the step leaves `object` at: the host places the object
    /// there and hands its physics body the velocities that carry it there
    /// in the physics step (docs/games/h1/physics.md, "Havok interplay").
    fn set_body(&mut self, object: u32, body: &Body) {
        let _ = (object, body);
    }
    /// The control `object`'s driver gives it (a unit's own control
    /// record).
    fn control(&mut self, object: u32) -> Option<Control> {
        let _ = object;
        None
    }
    /// Runs `f` over the level's structure; `false` when the host has none
    /// to give (`f` is not run).
    fn with_structure(&mut self, f: &mut dyn FnMut(&StructureView<'_>)) -> bool {
        let _ = f;
        false
    }
    /// A part of the step that did not run although the step did: a named
    /// gap the host logs once and lists with the step's own
    /// ([`unported`]).
    fn note_gap(&mut self, why: &'static str) {
        let _ = why;
    }
    /// The step asks the host to carry out `request` for `object` after
    /// the step (in the order asked). The default does nothing.
    fn request(&mut self, object: u32, request: Request) {
        let _ = (object, request);
    }
    /// Something the step's object does this tick beyond its motion: a
    /// sound, damage, an effect, the blur or the animation
    /// ([`StepEvent`]). The host applies it with its own services after
    /// the step ran, in the order the step emitted them; a host that
    /// cannot names the gap. The default drops it.
    fn event(&mut self, object: u32, event: &StepEvent) {
        let _ = (object, event);
    }
    /// The world frames of `object`'s markers called `name`, in the
    /// model's order; empty when the model has none of that name, `None`
    /// when the host cannot look markers up.
    fn markers(&mut self, object: u32, name: &str) -> Option<Vec<Marker>> {
        let _ = (object, name);
        None
    }
}

/// Which of the object definition's sounds a [`StepEvent::Sound`] plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepSound {
    /// The suspension sound.
    Suspension,
    /// The crash sound.
    Crash,
}

/// One marker's world frame ([`StepHost::markers`]): its position and its
/// forward unit vector.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub position: [f32; 3],
    pub forward: [f32; 3],
}

/// What a step that moved a vehicle asks the host to do besides placing it
/// ([`StepHost::event`]), game-neutral: the host does it with its own
/// services (`vehicle::registered` for a vehicle). The object's function
/// values take another route (docs/engine/sim-objects/object-functions-native.md).
#[derive(Clone, Debug, PartialEq)]
pub enum StepEvent {
    /// The definition's suspension or crash sound on the object, at
    /// `scale` (0 to 1).
    Sound { sound: StepSound, scale: f32 },
    /// The globals' falling damage to each biped child.
    RiderDamage,
    /// The globals' vehicle collision damage to the object, at `scale`.
    CollisionDamage { scale: f32 },
    /// A surface contact where a mass point moves along the ground, each
    /// tick it does: the mass point's index (a host keeps one contact per
    /// point and ends it the first tick the point asks for none), the
    /// material's name (`None` for none), the point, the direction, the
    /// scale, the point's ordinal among the wheels (the points Halo 2
    /// gives a friction point, in the step's order; `None` for a hull
    /// point), its slide across its forward and the vehicle's speed (both
    /// per second), which Halo 2's contact holds sort a friction point by
    /// (`228f30`), and whether the point is metallic. A point the
    /// definition gives no friction point plays the definition's vehicle
    /// material effects instead (Halo 1's model, `0x37330`): their slide
    /// kind, a metallic point's impact kind.
    MaterialEffect {
        point: u8,
        material: Option<&'static str>,
        position: [f32; 3],
        direction: [f32; 3],
        scale: f32,
        wheel: Option<u8>,
        slip: f32,
        speed: f32,
        metallic: bool,
    },
    /// The definition's effect (thrusters) where the incident ray
    /// (`forward`) meets the surface facing `normal`, at `scale`.
    Effect { position: [f32; 3], forward: [f32; 3], normal: [f32; 3], scale: f32 },
    /// The blur permutation on or off.
    Blur { on: bool },
    /// The host's animation update for the object, after the step.
    Animate,
    /// The words the host's vehicle pose and function exports read, as
    /// the step leaves them for the vehicle's animation graph and its
    /// function exports: the steering, the speed and the slide (a
    /// second's), the front (`thrust`) and back (`brake`) wheels' travel
    /// and the left and right treads' travel (each within the wheel
    /// circumference), the hover and flight words (0 to 1: how much the
    /// vehicle is held up, a flier's thrust), the engine's speed as a share
    /// of its top speed (0 to 1) and its gear, and one level per suspension
    /// entry of the graph, in the graph's order (0 none to 255 full
    /// compression).
    Pose {
        steering: f32,
        speed: f32,
        slide: f32,
        thrust: f32,
        brake: f32,
        treads: [f32; 2],
        hover: f32,
        flight: f32,
        engine: f32,
        gear: u8,
        suspension: Vec<u8>,
    },
}

/// A host with nothing behind it: every step is unported there.
pub struct NoHost;

impl StepHost for NoHost {
    fn store(&mut self, _: u16) -> Option<&mut dyn Store> {
        None
    }
    fn motion(&mut self, _: u32) -> Option<Motion> {
        None
    }
    fn set_motion(&mut self, _: u32, _: &Motion) {}
    fn biped(&mut self, _: u32) -> Option<Arc<sim_tags::generated::Bipd>> {
        None
    }
}

/// A registered game's movement fields in its converted globals (`matg`).
/// Only a tag of this format has these offsets. The row offsets follow
/// [`MovementTable::NAMES`] order, independent of the order on disk.
#[derive(Debug)]
pub struct MovementGlobals {
    pub format: TagFormat,
    pub table: u32,
    pub row_offsets: [usize; MovementTable::NAMES.len()],
    pub run_forward: u32,
    pub airborne_acceleration: u32,
    pub stun_movement_penalty: u32,
    pub stun_jumping_penalty: u32,
}

/// A game's movement for the objects whose definitions it claims.
pub trait MovementStep: Send + Sync {
    /// The sandbox key this step runs under ([`MovementModel::word`]).
    fn model(&self) -> MovementModel;
    /// Whether the step moves objects of `kind`; a kind it does not serve
    /// runs Halo 2's update with no gap.
    fn serves(&self, kind: Kind) -> bool;
    /// Whether a biped definition in `format` carries this game's data.
    fn claims(&self, format: TagFormat) -> bool;
    /// This physics moves nothing without its record: a player, an actor or
    /// a driven vehicle that has none is never handed to another game's step.
    fn requires_records(&self) -> bool { false }
    /// Whether another game's biped, a player's or an actor's, names a
    /// record of this game's that the level build gave it.
    fn biped_record(&self, _tags: &dyn sim_tags::TagBytes, _datum: u32) -> bool { false }
    /// Seat placement and ragdoll take ownership of the body.
    fn suspend_biped(&self, _object: u32) {}
    /// Where this game's match-wide numbers live, if it supplies any.
    fn globals(&self) -> Option<&'static MovementGlobals> {
        None
    }
    /// Whether the vehicle definition `definition` (its full datum)
    /// carries this game's data, read through `host`'s tags: the
    /// definition's own record, whatever its format. The default carries
    /// none; a step that serves vehicles answers from the definition.
    fn claims_vehicle(&self, definition: u32, host: &mut dyn StepHost) -> bool {
        let _ = (definition, host);
        false
    }
    /// Whether the step's run is the engine's own update, which the caller
    /// runs in place with no [`Self::step`] call ([`crate::movement::Route::Native`]):
    /// Halo 2's vehicle step ([`crate::vehicle::Halo2Step`]). A native
    /// step claims a vehicle in the native form and carries no record of
    /// its own ([`MovementSteps::vehicle_record`]).
    fn native(&self) -> bool {
        false
    }
    /// One tick of `object`, with what the host lets it reach.
    fn step(&self, kind: Kind, object: u32, host: &mut dyn StepHost) -> Step;
    /// Whether the step turns an object of `kind` itself (its own
    /// orientation and facing): the host's facing update does not run
    /// before it. A step that does not keeps the host's facing.
    fn owns_facing(&self, kind: Kind) -> bool {
        let _ = kind;
        false
    }
    /// Whether a biped needs the host's standing contacts and support
    /// velocity before it moves. A step that probes the ground itself
    /// can opt out. The host still checks its move against objects.
    fn needs_biped_ground(&self) -> bool {
        true
    }
    /// Whether the step floats an object of `kind` itself, on the water its
    /// structure view lends ([`StructureView::water`]): the host's water
    /// phase then leaves those objects alone.
    fn reads_water(&self, kind: Kind) -> bool {
        let _ = kind;
        false
    }
    /// Whether the step moves the biped `object` by its playing
    /// animation's root motion this tick (`player`: a player drives it),
    /// so a clip that carries none under a held stick holds it where it
    /// is (`biped::step_host::run` names that once). A step that moves
    /// the biped by speeds of its own answers no for it: Halo 1 moves a
    /// player's biped, a biped whose tag has player physics and a flier
    /// by their speeds, any other by its root motion. The default is yes.
    fn moves_by_root_motion(&self, object: u32, player: bool, host: &mut dyn StepHost) -> bool {
        let _ = (object, player, host);
        true
    }
}

/// The registered steps, one per model key.
#[derive(Clone, Default)]
pub struct MovementSteps(Vec<Arc<dyn MovementStep>>);

impl MovementSteps {
    /// Registers `step`, replacing an earlier step for the same model.
    pub fn register(&mut self, step: Arc<dyn MovementStep>) {
        self.0.retain(|s| s.model() != step.model());
        self.0.push(step);
    }

    /// The step `model` runs under, if one is registered.
    pub fn for_model(&self, model: MovementModel) -> Option<&dyn MovementStep> {
        self.0.iter().find(|s| s.model() == model).map(|s| &**s)
    }

    /// What the registry says about a definition in `format`. A vehicle's
    /// data is its definition's own ([`Self::claim_vehicle`]): by format
    /// alone a served vehicle is never claimed.
    pub fn claim(&self, model: MovementModel, kind: Kind, format: TagFormat) -> Claim {
        match self.for_model(model) {
            None => Claim::NoStep,
            Some(s) if !s.serves(kind) => Claim::NotServed,
            Some(_) if kind == Kind::Vehicle => Claim::Lacks,
            Some(s) if s.claims(format) => Claim::Has,
            Some(_) => Claim::Lacks,
        }
    }

    /// What the registry says about the vehicle definition `definition`
    /// (its full datum): whether `model`'s step finds its data in the
    /// definition, through `host`'s tags ([`MovementStep::claims_vehicle`]).
    pub fn claim_vehicle(&self, model: MovementModel, definition: u32, host: &mut dyn StepHost) -> Claim {
        match self.for_model(model) {
            None => Claim::NoStep,
            Some(s) if !s.serves(Kind::Vehicle) => Claim::NotServed,
            Some(s) if s.claims_vehicle(definition, host) => Claim::Has,
            Some(_) => Claim::Lacks,
        }
    }

    /// What the match's physics `game` says about the vehicle definition
    /// `definition` (its full datum), whatever game the vehicle came from,
    /// and the game whose step drives it ([`Self::vehicle_step`]). With no
    /// step for `game`, or none that moves its vehicles, the claim names the
    /// gap ([`Claim::NoStep`], [`Claim::NotServed`]).
    pub fn vehicle_claim(&self, game: MovementModel, definition: u32, host: &mut dyn StepHost) -> (MovementModel, Data) {
        let gap = |claim| (game, Data { claim, ..Data::default() });
        if self.for_model(game).is_none() {
            return gap(Claim::NoStep);
        }
        let Some(step) = self.vehicle_step(game) else { return gap(Claim::NotServed) };
        let claim = if step.claims_vehicle(definition, host) { Claim::Has } else { Claim::Lacks };
        (step.model(), Data { claim, globals: false, native: step.native() })
    }

    /// The step that drives every vehicle under `game`'s physics: `game`'s
    /// own when it moves vehicles, else the native one standing in for it
    /// (Halo 3's, until `h3-sim` moves vehicles). A physics that needs its
    /// own records ([`MovementStep::requires_records`]) has no stand-in.
    fn vehicle_step(&self, game: MovementModel) -> Option<&dyn MovementStep> {
        let own = self.for_model(game)?;
        if own.serves(Kind::Vehicle) {
            return Some(own);
        }
        if own.requires_records() {
            return None;
        }
        self.0.iter().find(|s| s.native() && s.serves(Kind::Vehicle)).map(|s| &**s)
    }

    /// The game other than `model` whose registered step finds its own
    /// data in the vehicle definition `definition` (the first registered),
    /// if any: the definition carries that game's drive record.
    pub fn vehicle_record(&self, model: MovementModel, definition: u32, host: &mut dyn StepHost) -> Option<MovementModel> {
        self.0
            .iter()
            .filter(|s| s.model() != model && !s.native() && s.serves(Kind::Vehicle))
            .find(|s| s.claims_vehicle(definition, host))
            .map(|s| s.model())
    }

    /// The one physics a match that asks for `model`'s runs: `model`'s own
    /// when its step is the native one, or moves bipeds and has a step for
    /// its vehicles ([`Self::vehicle_step`]); else the native set. Every
    /// mover reads this one word, so nothing is chosen apart: which step
    /// drives the vehicles follows from it.
    pub fn whole(&self, model: MovementModel) -> MovementModel {
        let own = self.for_model(model);
        if own.is_some_and(|s| s.native() || (s.serves(Kind::Biped) && self.vehicle_step(model).is_some())) {
            return model;
        }
        self.0.iter().find(|s| s.native()).map_or(model, |s| s.model())
    }

    /// One tick of `object` under `model`'s step; an unregistered model
    /// answers an unported step.
    pub fn step(&self, model: MovementModel, kind: Kind, object: u32, host: &mut dyn StepHost) -> Step {
        match self.for_model(model) {
            Some(s) => s.step(kind, object, host),
            None => Step::Unported("no movement step is registered for the model"),
        }
    }
}

static REGISTERED: crate::bridge::Published<MovementSteps> = crate::bridge::Published::new();

/// The process's registry, which the composition root fills at startup
/// ([`register`]); the hosts' default `movement_steps`.
pub fn registered() -> Arc<MovementSteps> {
    REGISTERED.load().clone()
}

/// Registers `step` in the process's registry.
pub fn register(step: Arc<dyn MovementStep>) {
    REGISTERED.update(|steps| steps.register(step));
}

/// How a game makes the store its step holds in the world
/// ([`register_store`]).
pub type MakeStore = fn() -> Box<dyn Store>;

struct Slot {
    kind: u16,
    version: u16,
    make: MakeStore,
    /// The store; `None` while a host has taken it for an entry.
    store: Option<Box<dyn Store>>,
}

struct Slots {
    /// Moves on a [`reset_stores`]: a host's stores of an earlier one are dropped.
    generation: u64,
    slots: Vec<Slot>,
}

static SLOTS: Mutex<Slots> = Mutex::new(Slots { generation: 0, slots: Vec::new() });

fn slots() -> std::sync::MutexGuard<'static, Slots> {
    SLOTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Registers the store `make` builds for section `kind`, which the process
/// holds for the steps ([`StepHost::store`]) and the world carries in its
/// save through a [`SharedStore`]; a second registration of a kind replaces
/// the first. The composition root calls it at startup, as it calls
/// [`register`].
pub fn register_store(kind: u16, make: MakeStore) {
    let store = make();
    let version = store.version();
    let mut g = slots();
    g.slots.retain(|s| s.kind != kind);
    g.slots.push(Slot { kind, version, make, store: Some(store) });
    g.slots.sort_by_key(|s| s.kind);
}

/// The stores a host has taken from the process for an entry, one per
/// registered kind ([`take_stores`]).
#[derive(Default)]
pub struct HeldStores {
    generation: u64,
    stores: Vec<Box<dyn Store>>,
}

impl HeldStores {
    /// The held store of section `kind`.
    pub fn get(&mut self, kind: u16) -> Option<&mut dyn Store> {
        self.stores.iter_mut().find(|s| s.kind() == kind).map(|s| &mut **s as &mut dyn Store)
    }
}

/// Takes every registered store that is not already taken (an entry nested
/// in another's finds the outer's gone, and its step is a named gap).
pub fn take_stores() -> HeldStores {
    let mut g = slots();
    let generation = g.generation;
    let stores = g.slots.iter_mut().filter_map(|s| s.store.take()).collect();
    HeldStores { generation, stores }
}

/// Gives the stores back; stores of an earlier generation ([`reset_stores`])
/// are dropped.
pub fn put_stores(held: HeldStores) {
    let mut g = slots();
    if held.generation != g.generation {
        return;
    }
    for store in held.stores {
        if let Some(slot) = g.slots.iter_mut().find(|s| s.kind == store.kind()) {
            if slot.store.is_none() {
                slot.store = Some(store);
            }
        }
    }
}

/// Starts a map with fresh stores and no movement history for the object
/// handles that the new map can reuse.
pub fn reset_stores() {
    crate::biped::step_host::clear_history();
    let mut g = slots();
    g.generation += 1;
    for s in &mut g.slots {
        s.store = Some((s.make)());
    }
}

/// The registered store of `kind`, for the length of `f`; `None` when it
/// is not registered or a host holds it.
pub fn with_store<R>(kind: u16, f: impl FnOnce(&mut dyn Store) -> R) -> Option<R> {
    let mut g = slots();
    let store = g.slots.iter_mut().find(|s| s.kind == kind)?.store.as_mut()?;
    Some(f(&mut **store))
}

/// A registered store as the world holds it: a proxy of the store the
/// process holds, so the world's save, hash and restore reach it
/// (`sim_world::World::attach`).
pub struct SharedStore(u16);

/// The proxies for every registered store, for a world to attach.
pub fn shared_stores() -> Vec<Box<dyn Store>> {
    slots().slots.iter().map(|s| Box::new(SharedStore(s.kind)) as Box<dyn Store>).collect()
}

impl Store for SharedStore {
    fn kind(&self) -> u16 {
        self.0
    }
    fn version(&self) -> u16 {
        slots().slots.iter().find(|s| s.kind == self.0).map_or(0, |s| s.version)
    }
    fn encode(&self) -> Vec<u8> {
        with_store(self.0, |s| s.encode()).unwrap_or_default()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn std::any::Any + Send>, sim_world::RestoreError> {
        with_store(self.0, |s| s.decode(version, body)).unwrap_or(Err(sim_world::RestoreError::Corrupt {
            kind: self.0,
            what: "the game store is held by an entry",
        }))
    }
    fn install(&mut self, state: Box<dyn std::any::Any + Send>) {
        let _ = with_store(self.0, |s| s.install(state));
    }
}

/// One named gap a step answered [`Step::Unported`] for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnportedGap {
    pub model: MovementModel,
    /// The object kind's word (`biped`, `vehicle`).
    pub kind: String,
    /// The step's own words.
    pub reason: &'static str,
}

static UNPORTED: Mutex<BTreeSet<UnportedGap>> = Mutex::new(BTreeSet::new());

/// The named gaps the steps have answered so far, once each per model,
/// kind and reason, in order (`probe.move`'s `gaps`). A game start
/// empties it.
pub fn unported() -> Vec<UnportedGap> {
    UNPORTED.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect()
}

/// Game start empties the list ([`crate::movement::start`]).
pub(crate) fn clear_unported() {
    UNPORTED.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// Records a named gap of a step that is not a movement step (`kind`
/// `weapon` or `grenade`): the weapon and grenade seams call it where they
/// log the gap, so `probe.weapon`'s `gaps` lists it.
pub(crate) fn note_unported(model: MovementModel, kind: &str, reason: &'static str) {
    UNPORTED.lock().unwrap_or_else(|e| e.into_inner()).insert(UnportedGap { model, kind: kind.to_owned(), reason });
}

/// One thing a weapon or grenade step did, as the agent API's capture
/// reads it ([`trace_begin`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trace {
    /// `weapon` or `grenade`.
    pub source: &'static str,
    /// The weapon's or the unit's handle.
    pub object: u32,
    /// The command or answer, in words.
    pub what: String,
}

/// `None` while nothing captures; the rows since the capture began.
static TRACE: Mutex<Option<Vec<Trace>>> = Mutex::new(None);

/// Starts collecting [`trace`] rows (an earlier capture's rows are
/// dropped).
pub fn trace_begin() {
    *TRACE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Vec::new());
}

/// Stops collecting and drops what is held.
pub fn trace_end() {
    *TRACE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The rows collected since the last call (or since [`trace_begin`]);
/// empty when nothing captures.
pub fn trace_take() -> Vec<Trace> {
    TRACE.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(std::mem::take).unwrap_or_default()
}

/// Records one row when a capture runs; `what` is built only then. The
/// rows are capped so a forgotten capture cannot grow without bound.
pub fn trace(source: &'static str, object: u32, what: impl FnOnce() -> String) {
    let mut g = TRACE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(rows) = g.as_mut().filter(|r| r.len() < 4096) {
        rows.push(Trace { source, object, what: what() });
    }
}

/// One value of a store's report ([`register_report`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(&'static str),
}

/// A game's reading of one object in its store, as named values: the
/// store as `Any` and the object's handle in, `None` when the store
/// holds no state for it. Fields are added at the end of the list; a
/// reader goes by name.
pub type ReportFn = fn(&dyn std::any::Any, u32) -> Option<Vec<(&'static str, Field)>>;

struct Report {
    kind: u16,
    name: &'static str,
    read: ReportFn,
}

static REPORTS: Mutex<Vec<Report>> = Mutex::new(Vec::new());

/// Registers how the agent API reads an object out of the store of
/// section `kind`, under `name`; a second registration of the same kind
/// and name replaces the first (one store may have several readings: the
/// biped's, the weapon's, the unit's grenades'). The composition root calls it next to
/// [`register_store`].
pub fn register_report(kind: u16, name: &'static str, read: ReportFn) {
    let mut g = REPORTS.lock().unwrap_or_else(|e| e.into_inner());
    g.retain(|r| !(r.kind == kind && r.name == name));
    g.push(Report { kind, name, read });
    g.sort_by_key(|r| (r.kind, r.name));
}

/// Every registered store's reading of `handle`: the report's name and
/// its fields, for each store that holds state for the object. A store
/// an entry holds is skipped.
pub fn store_reports(handle: u32) -> Vec<(&'static str, Vec<(&'static str, Field)>)> {
    let reports: Vec<(u16, &'static str, ReportFn)> =
        REPORTS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|r| (r.kind, r.name, r.read)).collect();
    reports
        .into_iter()
        .filter_map(|(kind, name, read)| {
            let fields = with_store(kind, |s| s.as_any().and_then(|a| read(a, handle)))??;
            Some((name, fields))
        })
        .collect()
}

/// The loaded map's string table by the map's name (the cache header's,
/// `guest_layout::global::CACHE_MAP_NAME`): each string ID's text at its
/// index (the ID's low 24 bits), `None` when the map does not open. The
/// map file is the host's, so the composition root registers the reader
/// ([`register_map_strings`]); a host with none names no string.
pub type MapStrings = fn(&str) -> Option<Arc<[Option<String>]>>;

static MAP_STRINGS: Mutex<Option<MapStrings>> = Mutex::new(None);

/// Registers how the loaded map's strings are read ([`MapStrings`]); a
/// second registration replaces the first.
pub fn register_map_strings(read: MapStrings) {
    *MAP_STRINGS.lock().unwrap_or_else(|e| e.into_inner()) = Some(read);
}

/// The strings of the map `name`, through the registered reader. Opens
/// the map: a caller keeps what it needs.
pub fn map_strings(name: &str) -> Option<Arc<[Option<String>]>> {
    let read = (*MAP_STRINGS.lock().unwrap_or_else(|e| e.into_inner()))?;
    read(name)
}

/// The text of string ID `id` in `strings` ([`map_strings`]): the entry at
/// its index whose length is the ID's high byte.
pub fn string_text(strings: &[Option<String>], id: u32) -> Option<&str> {
    let text = strings.get((id & 0x00ff_ffff) as usize)?.as_deref()?;
    (usize::from((id >> 24) as u8) == text.len()).then_some(text)
}

/// The step's answer: whether it ran. An unported step logs its gap and
/// answers `false`, and the caller runs Halo 2's update.
pub(crate) fn ran(step: Step, model: MovementModel, kind: &str, definition: u32) -> bool {
    match step {
        Step::Ran => true,
        Step::Unported(why) => {
            UNPORTED.lock().unwrap_or_else(|e| e.into_inner()).insert(UnportedGap { model, kind: kind.to_owned(), reason: why });
            logging::gap!(false, "{model} {kind} (definition {definition:#010x}): {why}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(MovementModel, Step);

    impl MovementStep for Fake {
        fn model(&self) -> MovementModel {
            self.0
        }
        fn serves(&self, kind: Kind) -> bool {
            kind == Kind::Biped
        }
        fn claims(&self, format: TagFormat) -> bool {
            format == TagFormat::Halo3
        }
        fn step(&self, _: Kind, _: u32, _: &mut dyn StepHost) -> Step {
            self.1
        }
    }

    #[test]
    fn the_registry_claims_by_model_kind_and_format() {
        let mut steps = MovementSteps::default();
        let m = MovementModel::Halo3;
        assert_eq!(steps.claim(m, Kind::Biped, TagFormat::Halo3), Claim::NoStep);
        steps.register(Arc::new(Fake(m, Step::Ran)));
        assert_eq!(steps.claim(m, Kind::Biped, TagFormat::Halo3), Claim::Has);
        assert_eq!(steps.claim(m, Kind::Biped, TagFormat::Halo2), Claim::Lacks);
        assert_eq!(steps.claim(m, Kind::Vehicle, TagFormat::Halo3), Claim::NotServed);
        assert_eq!(steps.claim(MovementModel::Halo1, Kind::Biped, TagFormat::Halo3), Claim::NoStep);
    }

    /// A vehicle step whose record the definition `RECORD` carries, in
    /// whatever format: it claims every format for bipeds, so a claim by
    /// format would answer the opposite of its per-definition one.
    struct VehicleOwner(MovementModel);

    const RECORD: u32 = 0x00f1_0001;

    impl MovementStep for VehicleOwner {
        fn model(&self) -> MovementModel {
            self.0
        }
        fn serves(&self, _: Kind) -> bool {
            true
        }
        fn claims(&self, _: TagFormat) -> bool {
            true
        }
        fn claims_vehicle(&self, definition: u32, _: &mut dyn StepHost) -> bool {
            definition == RECORD
        }
        fn step(&self, _: Kind, _: u32, _: &mut dyn StepHost) -> Step {
            Step::Ran
        }
    }

    #[test]
    fn a_vehicle_is_claimed_by_its_definitions_record_never_its_format() {
        let mut steps = MovementSteps::default();
        let m = MovementModel::Halo1;
        assert_eq!(steps.claim_vehicle(m, RECORD, &mut NoHost), Claim::NoStep);
        steps.register(Arc::new(VehicleOwner(m)));
        assert_eq!(steps.claim_vehicle(m, RECORD, &mut NoHost), Claim::Has);
        assert_eq!(steps.claim_vehicle(m, 0x00f2_0001, &mut NoHost), Claim::Lacks);
        for format in TagFormat::ALL {
            assert_eq!(steps.claim(m, Kind::Vehicle, format), Claim::Lacks, "{format:?}");
            assert_eq!(steps.claim(m, Kind::Biped, format), Claim::Has, "{format:?}");
        }
        // A step that does not serve vehicles: Halo 2's update, no claim.
        steps.register(Arc::new(Fake(MovementModel::Halo3, Step::Ran)));
        assert_eq!(steps.claim_vehicle(MovementModel::Halo3, RECORD, &mut NoHost), Claim::NotServed);
    }

    /// A native step, as Halo 2's: it moves vehicles only, the engine's
    /// own update being the bipeds'.
    struct Native;

    impl MovementStep for Native {
        fn model(&self) -> MovementModel {
            MovementModel::Halo2
        }
        fn serves(&self, kind: Kind) -> bool {
            kind == Kind::Vehicle
        }
        fn claims(&self, _: TagFormat) -> bool {
            false
        }
        fn native(&self) -> bool {
            true
        }
        fn step(&self, _: Kind, _: u32, _: &mut dyn StepHost) -> Step {
            Step::Ran
        }
    }

    /// A step that moves bipeds only and moves nothing without its record.
    struct Strict(MovementModel);

    impl MovementStep for Strict {
        fn model(&self) -> MovementModel {
            self.0
        }
        fn serves(&self, kind: Kind) -> bool {
            kind == Kind::Biped
        }
        fn claims(&self, _: TagFormat) -> bool {
            true
        }
        fn requires_records(&self) -> bool {
            true
        }
        fn step(&self, _: Kind, _: u32, _: &mut dyn StepHost) -> Step {
            Step::Ran
        }
    }

    #[test]
    fn a_physics_that_moves_bipeds_only_keeps_its_word_and_the_native_step_stands_in_for_its_vehicles() {
        let (h1, h2, h3) = (MovementModel::Halo1, MovementModel::Halo2, MovementModel::Halo3);
        let mut steps = MovementSteps::default();
        assert_eq!(steps.whole(h3), h3, "nothing to run it with: each object names the gap");
        steps.register(Arc::new(Native));
        assert_eq!([h1, h2, h3].map(|m| steps.whole(m)), [h2; 3], "none registered");
        steps.register(Arc::new(Strict(h1)));
        assert_eq!(steps.whole(h1), h2, "one that needs its records is never half used");
        steps.register(Arc::new(VehicleOwner(h1)));
        steps.register(Arc::new(Fake(h3, Step::Ran)));
        assert_eq!([h1, h2, h3].map(|m| steps.whole(m)), [h1, h2, h3]);
        let driver = |steps: &MovementSteps, m| steps.vehicle_claim(m, RECORD, &mut NoHost).0;
        assert_eq!([h1, h2, h3].map(|m| driver(&steps, m)), [h1, h2, h2], "Halo 2's step for Halo 3's vehicles");
        // The day its step moves vehicles too, the stand-in is gone.
        steps.register(Arc::new(VehicleOwner(h3)));
        assert_eq!((steps.whole(h3), driver(&steps, h3)), (h3, h3));
    }

    #[test]
    fn another_games_record_in_a_vehicle_names_that_game() {
        let mut steps = MovementSteps::default();
        steps.register(Arc::new(VehicleOwner(MovementModel::Halo1)));
        let h2 = MovementModel::Halo2;
        assert_eq!(steps.vehicle_record(h2, RECORD, &mut NoHost), Some(MovementModel::Halo1));
        assert_eq!(steps.vehicle_record(h2, 0x00f2_0001, &mut NoHost), None);
        assert_eq!(steps.vehicle_record(MovementModel::Halo1, RECORD, &mut NoHost), None, "its own game's");
    }

    #[test]
    fn a_string_id_names_the_entry_at_its_index_of_its_length() {
        let strings = [None, Some("dirt".to_owned()), Some("hard_terrain_stone".to_owned())];
        assert_eq!(string_text(&strings, 0x0400_0001), Some("dirt"));
        assert_eq!(string_text(&strings, 0x1200_0002), Some("hard_terrain_stone"));
        // A length that is not the entry's, an index past the table, and
        // an entry with no string name nothing.
        assert_eq!(string_text(&strings, 0x0500_0001), None);
        assert_eq!(string_text(&strings, 0x0400_0009), None);
        assert_eq!(string_text(&strings, 0x0000_0000), None);
    }

    /// A store of one counter, which the held-store tests share.
    #[derive(Default)]
    struct Counter(u32);

    const COUNTER: u16 = 60;

    impl Store for Counter {
        fn kind(&self) -> u16 {
            COUNTER
        }
        fn version(&self) -> u16 {
            3
        }
        fn encode(&self) -> Vec<u8> {
            self.0.to_le_bytes().to_vec()
        }
        fn decode(&self, _: u16, body: &[u8]) -> Result<Box<dyn std::any::Any + Send>, sim_world::RestoreError> {
            Ok(Box::new(u32::from_le_bytes(body.try_into().unwrap())))
        }
        fn install(&mut self, state: Box<dyn std::any::Any + Send>) {
            self.0 = *state.downcast::<u32>().unwrap();
        }
        fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
            Some(self)
        }
    }

    #[test]
    fn a_registered_store_is_held_by_the_process_taken_by_an_entry_and_saved_through_the_world() {
        register_store(COUNTER, || Box::new(Counter::default()));
        let proxy = shared_stores().into_iter().find(|s| s.kind() == COUNTER).expect("a proxy per registered kind");
        assert_eq!(proxy.version(), 3);

        let mut held = take_stores();
        held.get(COUNTER).unwrap().as_any_mut().unwrap().downcast_mut::<Counter>().unwrap().0 = 7;
        // An entry that holds it: the world has nothing to save, and a nested
        // entry takes nothing.
        assert!(with_store(COUNTER, |_| ()).is_none());
        assert!(proxy.encode().is_empty());
        assert!(take_stores().get(COUNTER).is_none());
        put_stores(held);

        assert_eq!(proxy.encode(), 7u32.to_le_bytes());
        let mut proxy = proxy;
        let state = proxy.decode(3, &9u32.to_le_bytes()).unwrap();
        proxy.install(state);
        assert_eq!(proxy.encode(), 9u32.to_le_bytes());

        // A map starts: the store is made again, and an entry's stores of
        // the last one are dropped when it gives them back.
        let held = take_stores();
        crate::biped::step_host::mark_stepped(42, Some([0.0, 0.0, -10.0]));
        reset_stores();
        put_stores(held);
        assert_eq!(proxy.encode(), 0u32.to_le_bytes());
        assert_eq!(crate::biped::step_host::take_stepped(42), None);
    }

    const REPORTED: u16 = 61;

    #[derive(Default)]
    struct Reported(u32);

    impl Store for Reported {
        fn kind(&self) -> u16 {
            REPORTED
        }
        fn version(&self) -> u16 {
            1
        }
        fn encode(&self) -> Vec<u8> {
            self.0.to_le_bytes().to_vec()
        }
        fn decode(&self, _: u16, _: &[u8]) -> Result<Box<dyn std::any::Any + Send>, sim_world::RestoreError> {
            Ok(Box::new(self.0))
        }
        fn install(&mut self, _: Box<dyn std::any::Any + Send>) {}
        fn as_any(&self) -> Option<&dyn std::any::Any> {
            Some(self)
        }
    }

    #[test]
    fn a_registered_report_reads_an_object_out_of_its_store() {
        register_store(REPORTED, || Box::new(Reported(5)));
        register_report(REPORTED, "fake", |any, handle| {
            let r = any.downcast_ref::<Reported>()?;
            (handle == 0x0a0b).then(|| vec![("count", Field::Int(r.0 as i64)), ("grounded", Field::Bool(true))])
        });
        // The held-store test takes every registered store for a moment.
        let mut reports = store_reports(0x0a0b);
        for _ in 0..1000 {
            if !reports.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
            reports = store_reports(0x0a0b);
        }
        let fake = reports.iter().find(|(n, _)| *n == "fake").expect("the registered report answers");
        assert_eq!(fake.1, vec![("count", Field::Int(5)), ("grounded", Field::Bool(true))]);
        // An object the store has no state for is absent, not an empty report.
        assert!(store_reports(0x0c0d).iter().all(|(n, _)| *n != "fake"));
    }

    #[test]
    fn an_unported_answer_is_recorded_once_per_model_kind_and_reason() {
        let why = "a reason only this test gives";
        // A test run panics on every gap (`H2_GAPS=panic`); the record is made first.
        let quiet = |d| std::panic::catch_unwind(|| ran(Step::Unported(why), MovementModel::Halo3, "biped", d)).unwrap_or(false);
        assert!(!quiet(1));
        assert!(!quiet(2));
        assert!(ran(Step::Ran, MovementModel::Halo3, "biped", 3));
        let hits: Vec<_> = unported().into_iter().filter(|g| g.reason == why).collect();
        assert_eq!(hits, vec![UnportedGap { model: MovementModel::Halo3, kind: "biped".into(), reason: why }]);
    }

    #[test]
    fn weapon_and_grenade_gaps_join_the_unported_list_under_their_kind() {
        let (w, g) = ("a weapon reason only this test gives", "a grenade reason only this test gives");
        // A test run panics on every gap (`H2_GAPS=panic`); the record is made first.
        let w_ran = std::panic::catch_unwind(|| crate::weapon_steps::ran::<u8>(Err(w), MovementModel::Halo3, 7));
        let g_ran = std::panic::catch_unwind(|| crate::grenade_steps::ran::<u8>(Err(g), MovementModel::Halo3));
        assert_eq!(w_ran.unwrap_or(None), None);
        assert_eq!(g_ran.unwrap_or(None), None);
        let list = unported();
        assert!(list.iter().any(|x| x.kind == "weapon" && x.reason == w));
        assert!(list.iter().any(|x| x.kind == "grenade" && x.reason == g));
    }

    #[test]
    fn a_trace_collects_only_while_a_capture_runs() {
        const WHO: u32 = 0x7e57_0001;
        trace("weapon", WHO, || "before".into());
        trace_begin();
        trace("weapon", WHO, || "Exploded".into());
        trace("grenade", WHO, || "release".into());
        let mine: Vec<_> = trace_take().into_iter().filter(|t| t.object == WHO).collect();
        assert_eq!(mine.len(), 2);
        assert_eq!((mine[0].source, mine[0].what.as_str()), ("weapon", "Exploded"));
        assert_eq!(mine[1].source, "grenade");
        // Taken rows are gone; the capture goes on.
        assert!(trace_take().iter().all(|t| t.object != WHO));
        trace_end();
        trace("weapon", WHO, || "after".into());
        assert!(trace_take().is_empty());
    }

    #[test]
    fn one_store_may_register_several_reports() {
        const KIND: u16 = 62;
        register_store(KIND, || Box::new(Reported(1)));
        register_report(KIND, "first", |_, _| Some(vec![("a", Field::Int(1))]));
        register_report(KIND, "second", |_, _| Some(vec![("b", Field::Int(2))]));
        register_report(KIND, "second", |_, _| Some(vec![("b", Field::Int(3))]));
        let mut reports = store_reports(1);
        for _ in 0..1000 {
            if reports.iter().any(|(n, _)| *n == "second") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
            reports = store_reports(1);
        }
        assert!(reports.iter().any(|(n, _)| *n == "first"));
        let second: Vec<_> = reports.iter().filter(|(n, _)| *n == "second").collect();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].1, vec![("b", Field::Int(3))]);
    }

    #[test]
    fn a_second_step_for_a_model_replaces_the_first() {
        let mut steps = MovementSteps::default();
        let m = MovementModel::Halo3;
        steps.register(Arc::new(Fake(m, Step::Unported("first"))));
        steps.register(Arc::new(Fake(m, Step::Ran)));
        assert_eq!(steps.step(m, Kind::Biped, 1, &mut NoHost), Step::Ran);
        assert!(matches!(steps.step(MovementModel::Halo1, Kind::Biped, 1, &mut NoHost), Step::Unported(_)));
    }
}
