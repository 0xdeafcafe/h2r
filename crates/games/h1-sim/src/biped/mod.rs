//! The Halo 1 biped step: Halo 1's biped update `0x4c980`, the update
//! slot of the biped type definition at `0x1fc228` (docs/games/h1/physics.md,
//! "Biped step"), ported by hand from Halo 1's Xbox executable.
//!
//! | Module | Halo 1 routines |
//! |---|---|
//! | [`after`] | `0x4cba9` to `0x4cce8`: the stages after the physics (`0x4a9f0`, `0x48e10`, `0x4b410`, `0x4b3a0`, the melee timer, `0x4b000`, `0x49280`, `0x493e0`, with `0x47640`, `0x47f40`, `0x11000`) |
//! | [`seated`] | `0x4c9cf` to `0x4ca52`: the seat branch (with `0x4b580`) |
//! | [`orient`] | `0x478d0`: forward and up from the biped's kind (upright, flying, climbing, limp) |
//! | [`facing`] | `0x48090`: forward turned toward the desired facing, or the turn request |
//! | [`jump`] | `0x4b170`: the launch along up |
//! | [`drive`] | `0x4b9d0`: the move block from the throttle, the root motion (with `0x40880` a stage) and the `bipd` (with `0x487e0`), and the writeback after `0x49600` |
//! | [`land`] | the writeback's callees `0x47520`, `0x4b330`, `0x4b720`, `0x4b820`: landing, stand, the object underfoot, the fall |
//! | [`walk`] | `0x49600`: the target velocity (with `0x47e60`), the ground pick, the edge walk, the riding and out parts ([`walk::step`]) |
//! | [`collide`] | `0x172bf0`, `0x170c10` and their callees: the sphere slid through the structure |
//! | [`vector`] | `0x11120`, `0x110d0`, `0x11270` |
//! | [`plane`] | not Halo 1's: the free plane the oracle and the tests stand in for the move with |
//!
//! [`step`] runs `0x4c980` for a biped with no parent, in its order. The
//! stages of later slices are the [`Stages`] the caller hands it ([`Walk`]
//! puts the ported physics in front of the host's): the
//! seat branch, the physics and the move (`0x4b9d0`), the ground fit,
//! landing and animation requests, and the unit animation update
//! (`0x41b40`) whose answer launches the jump. [`Gaps`] answers each with
//! its named gap, and the step then changes nothing and answers
//! `Unported`, so Halo 2's update carries the biped.
//!
//! The update answers 1 on both of its exits (`0x4cd19`, `0x4cd29`): a
//! step that runs answers `Ran`.

pub mod after;
pub mod collide;
pub mod drive;
pub mod facing;
pub mod jump;
pub mod land;
pub mod orient;
pub mod plane;
pub mod seated;
pub mod vector;
pub mod walk;

#[cfg(test)]
mod tests;

use h1_contract::physics::biped as part;
use h1_contract::physics::entry::Read;

use crate::Step;
use crate::state::{BipedState, Body, H1Object};
use crate::world::World;

pub use plane::FreePlane;

/// The host gives [`crate::H1Store::step`] no unit words for a biped: it
/// steps through [`crate::H1Store::step_biped`].
pub const NO_FRAME: &str =
    "the Halo 1 biped step (0x4c980) needs the unit's words the host holds (docs/games/h1/physics.md, slice 15 host intake)";
/// [`Gaps`]' answer for a seated biped (`+0xcc` a parent); [`Walk`] runs
/// [`seated::seated`].
pub const SEATED: &str = "a seated Halo 1 biped (0x4c980's parent branch) is not ported (docs/games/h1/physics.md, slice 15)";
/// The physics and the move (`0x4b9d0`: `0x4bc90` the throttle to a
/// velocity, `0x49600` move and slide).
pub const PHYSICS: &str = "the Halo 1 biped physics and move (0x4b9d0, 0x4bc90, 0x49600) are not ported (docs/games/h1/physics.md, slice 14)";
/// [`Gaps`]' answer for the after stages (`0x4a9f0`, `0x48e10`, `0x4b410`,
/// `0x4b3a0`, `0x4b000`, `0x49280`, `0x493e0`); [`Walk`] runs
/// [`after::after`].
pub const AFTER: &str = "the Halo 1 biped ground fit, landing and requests (0x4a9f0, 0x48e10, 0x4b410, 0x4b3a0, 0x4b000) are not ported (docs/games/h1/physics.md, slice 15)";
/// The unit animation update `0x41b40`, whose answer 1 launches the jump.
pub const ANIMATION: &str = "the Halo 1 unit animation update (0x41b40) is the host's (docs/games/h1/physics.md, slice 15)";

/// The object offsets of the words the step reads and writes (**E**); the
/// oracle writes and reads the executable's object at them.
pub mod at {
    pub const POSITION: u32 = 0x0c;
    pub const VELOCITY: u32 = 0x18;
    pub const FORWARD: u32 = 0x24;
    pub const UP: u32 = 0x30;
    pub const ANGULAR: u32 = 0x3c;
    /// The halfword `0x4c980` counts while a limp biped is at rest.
    pub const REST_TICKS: u32 = 0x6c;
    /// Object flags: bit 5 at rest.
    pub const OBJECT_FLAGS: u32 = 0x04;
    /// The byte whose bit 2 makes the biped limp.
    pub const LIMP: u32 = 0xb6;
    pub const PARENT: u32 = 0xcc;
    pub const ACTORS: u32 = 0x1a4;
    pub const UNIT_FLAGS: u32 = 0x1b4;
    pub const CONTROL_FLAGS: u32 = 0x1b8;
    pub const PLAYER: u32 = 0x1c8;
    pub const DESIRED_FACING: u32 = 0x1d4;
    pub const THROTTLE: u32 = 0x228;
    pub const ANIMATION_TURN: u32 = 0x253;
    pub const ANIMATION_STATE: u32 = 0x257;
    pub const STUN: u32 = 0x3d4;
    pub const FLAGS: u32 = 0x424;
    pub const TURN_MODE: u32 = 0x42a;
    pub const GROUND: u32 = 0x430;
    pub const AIRBORNE_TICKS: u32 = 0x459;
    pub const STATE_TICKS: u32 = 0x45a;
    pub const LANDING: u32 = 0x45c;
    pub const ACTION: u32 = 0x460;
    pub const BANK: u32 = 0x468;
    pub const NORMAL: u32 = 0x46c;
}

/// The bits of [`BipedState::flags`] (`+0x424`).
pub mod flag {
    pub const AIRBORNE: u32 = 1 << 0;
    pub const SECOND: u32 = 1 << 1;
}

/// The words of the `bipd` and its unit block the slice's routines read
/// (offsets in the tag, **E**).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Definition {
    /// `+0x2f4`: bit 0 turns without the turn request, bit 2 flying, bit 6
    /// climbs any surface (**S**: the census names).
    pub flags: u32,
    /// `+0x17c`, the unit flags: bit 20 holds the turn request back.
    pub unit_flags: u32,
    /// `+0x2f0`: radians a second.
    pub moving_turning_speed: f32,
    /// `+0x4c8`: the cosine of the stationary turning threshold (cached
    /// by the tag's post-processing).
    pub stationary_turning: f32,
    /// `+0x3b4`: world units a tick.
    pub jump_velocity: f32,
    /// `+0x324` to `+0x330`, a flying biped's: the bank angle, the bank
    /// apply and decay times, the pitch ratio.
    pub flight: [f32; 4],
    /// `+0x344`, `+0x348`, a flying biped's: the angular velocity and
    /// acceleration maxima.
    pub angular_maximum: [f32; 2],
}

/// The `bipd +0x2f4` flags the routines test.
pub mod definition_flag {
    pub const TURNS_FREELY: u32 = 1 << 0;
    pub const FLYING: u32 = 1 << 2;
    pub const CLIMBS: u32 = 1 << 6;
}

impl Definition {
    /// The words from an entry's `biped` and `unit` parts; `None` for a
    /// vehicle's entry.
    pub fn of(read: &Read) -> Option<Definition> {
        Definition::from_parts(read.biped.as_ref()?, &read.unit)
    }

    /// The words from the two parts as `h1_contract` reads them.
    pub fn from_parts(b: &part::Biped, unit: &h1_contract::physics::unit::Unit) -> Option<Definition> {
        Some(Definition {
            flags: b.flags,
            unit_flags: unit.flags,
            moving_turning_speed: b.moving_turning_speed,
            stationary_turning: b.word(part::CACHED)?,
            jump_velocity: b.jump_velocity,
            flight: [
                b.word(part::BANK_ANGLE)?,
                b.word(part::BANK_ANGLE + 4)?,
                b.word(part::BANK_ANGLE + 8)?,
                b.word(part::BANK_ANGLE + 12)?,
            ],
            angular_maximum: [b.word(part::ANGULAR_VELOCITY_MAXIMUM)?, b.word(part::ANGULAR_ACCELERATION_MAXIMUM)?],
        })
    }
}

/// The game state outside the object the jump and the move read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Globals {
    /// The game globals' player information word `+0x84`
    /// (`[0x39be4c] +0x174`), the jump's loss per unit of stun (**S**).
    pub jump_penalty: f32,
    /// The super jump cheat byte `0x2fab54`.
    pub super_jump: bool,
    /// The words of the player information player physics reads
    /// (`0x4c14f`).
    pub player: PlayerInformation,
    /// The byte `[0x27629c] +2` that multiplies a player's speeds by the
    /// double speed multiplier (**S**: the double speed cheat).
    pub double_speed: bool,
    /// The game's difficulty, `[[0x27629c] +0x0e]` (0 easy to 3 legendary).
    pub difficulty: i16,
    /// Row 8 of the game globals' difficulty table (`[[0x39be4c] +0x120]`,
    /// four values a row, one per difficulty): the speed variance's scale
    /// `0xfaed0` answers ([`difficulty_value`]); `None` when the globals
    /// have no table (`+0x11c` or `+0x120` 0).
    pub speed_variance: Option<[f32; 4]>,
    /// The byte `0x1f76f9` is 0: a flipped vehicle does not eject its
    /// riders (it is 1 in the image).
    pub no_flip_exit: bool,
    /// The byte `[0x2f9138] +9` is set: an action plays no effect (**S**).
    pub no_action_effects: bool,
    /// The word `0x2f9110` is set: a biped below the world is not removed
    /// (**S**).
    pub no_kill_below: bool,
    /// The game globals' falling damage words `0x4b820` reads; `None` when
    /// the globals hold none (no fall hurts).
    pub falling: Option<Falling>,
    /// The cheat byte `0x2fab51` (**S**: no falling damage for players).
    pub no_player_falling_damage: bool,
    /// The cheat byte `0x2fab53` (**S**: bump possession).
    pub bump_possession: bool,
}

/// The game globals' falling damage block (`[[0x39be4c] +0x18c]`) as
/// `0x4b820` reads it (offsets in the block, **E**; names **S**).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Falling {
    /// `+0x8c`: the downward speed past which a fall is terminal.
    pub terminal: f32,
    /// `+0x90`, `+0x94`: the landing depth where falling damage starts,
    /// and where it is whole.
    pub harmful: [f32; 2],
}

/// `0xfaed0` (**E**, `cx` the difficulty, stack: the row; `ret 4`): the
/// row's value for the difficulty, the difficulty held to 0..=3 (a
/// negative one reads column 0); 1 when the globals have no table.
pub fn difficulty_value(row: Option<[f32; 4]>, difficulty: i16) -> f32 {
    match row {
        None => 1.0,
        Some(r) => r[difficulty.clamp(0, 3) as usize],
    }
}

/// The parent of a seated biped (`+0xcc`), as the seat branch reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parent {
    /// `+0x64`: the object type ([`seated::kind`]); `u16::MAX` for none.
    pub kind: u16,
    /// `+0x04`: the object flags (bit 1 ejects a flipped vehicle's riders).
    pub flags: u32,
    /// `+0x30`: up.
    pub up: [f32; 3],
    /// `+0xb6` bit 2: a limp biped.
    pub limp: bool,
    /// The definition's unit flags (`+0x17c`; bit 6 has an actor rider call out).
    pub unit_flags: u32,
    /// A vehicle's `+0x428` (**S**).
    pub ticks: u8,
}

impl Default for Parent {
    fn default() -> Self {
        Parent { kind: u16::MAX, flags: 0, up: [0.0, 0.0, 1.0], limp: false, unit_flags: 0, ticks: 0 }
    }
}

/// The animation frame a footstep reads (`0x4b06e`): the animation's frame
/// (`+0x82`) and its left and right foot frames (the animation's `+0x40`,
/// `+0x41` in the graph's `+0x78` block of `0xb4`-byte rows).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Feet {
    pub frame: i16,
    pub left: u8,
    pub right: u8,
}

/// The game globals' player information (`[0x39be4c] +0x174`) as player
/// physics reads it (`0x4c133` to `0x4c2e4`, **E**; names from the tag
/// layout).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayerInformation {
    /// `+0x2c`: the forward speed in animation state 1.
    pub walking_speed: f32,
    /// `+0x30`.
    pub double_speed: f32,
    /// `+0x34`, `+0x38`, `+0x3c`: forward, backward, sideways.
    pub run: [f32; 3],
    /// `+0x40`.
    pub run_acceleration: f32,
    /// `+0x44`, `+0x48`, `+0x4c`: forward, backward, sideways.
    pub sneak: [f32; 3],
    /// `+0x50`.
    pub sneak_acceleration: f32,
    /// `+0x54`.
    pub airborne_acceleration: f32,
    /// `+0x80`: the speed lost per unit of stun.
    pub stun_movement_penalty: f32,
}

/// The root motion of a biped's animation frame (`+0x7c` the graph,
/// `+0x80` the animation, `+0x82` the frame): `0x4bdbd` reads the frame's
/// dx, dy, dz and yaw by the animation's frame info type (`+0x26`: 1 dx
/// dy, 2 dx dy yaw, 3 dx dy dz yaw); the words a type lacks are 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Root {
    pub motion: [f32; 3],
    pub yaw: f32,
}

/// The words of the biped object the host holds: pose, unit control and
/// animation state. The step reads them and writes back the pose, the
/// desired facing, the throttle and the rest ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// `+0x0c`, `+0x18`, `+0x24`, `+0x30`, `+0x3c`.
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    pub angular: [f32; 3],
    /// `+0x04` bit 5 (at rest) and the halfword `+0x6c` counting it.
    pub at_rest: bool,
    pub rest_ticks: u16,
    /// `+0xb6` bit 2: the biped is limp (**S**).
    pub limp: bool,
    /// `+0xcc`: the biped has a parent (it is seated).
    pub parented: bool,
    /// `+0x1a4`, `+0x1a8`: the actors that may aim its jump (-1 none).
    pub actors: [u32; 2],
    /// `+0x1b4` and `+0x1b8`: the unit's flags and its control flags.
    pub unit_flags: u32,
    pub control_flags: u32,
    /// `+0x1c8`: the player, -1 for none.
    pub player: u32,
    /// `+0x1d4`, `+0x228`.
    pub desired_facing: [f32; 3],
    pub throttle: [f32; 3],
    /// `+0x253`, `+0x257`: the unit's animation bytes (the turn and the
    /// state, **S**).
    pub animation_turn: i8,
    pub animation_state: u8,
    /// `+0x3d4`.
    pub stun: f32,
    /// `+0x464`: the crouch, 0 to 1.
    pub crouch: f32,
    /// `+0x1ec` (**S**: the aim): the move block's `+0x20` for a unit
    /// without flag bit 11.
    pub aim: [f32; 3],
    /// The animation frame's root motion; `None` when `+0x80` is -1.
    pub root: Option<Root>,
    /// `+0x248` bit 2 (**S**): no root motion; a limp biped at rest with
    /// it set does not move.
    pub held: bool,
    /// `+0x238` not 0 (**S**): no speed variance.
    pub variance_off: bool,
    /// `+0xa8` (**S**): above the unit's `+0x240`, the move request is a
    /// hurt one.
    pub vitality: f32,
    /// The player's `+0x6c` (the players table, `0x2fad28`): its speed
    /// factor; 1 with no player.
    pub player_speed: f32,
    /// Object `+0x04` bit 22 (**S**): a biped without a player keeps its
    /// pill's height.
    pub full_height: bool,
    /// The parent's words, when [`Frame::parented`].
    pub parent: Parent,
    /// The game time `[[0x2f8ca0] +0x0c]`, in ticks.
    pub game_time: u32,
    /// `+0x450`: the tick of the last actor probe (`0x49280`, `0x4b580`), -1
    /// none.
    pub probe_time: u32,
    /// `+0x2d2` (**S**): above 0x78 a seated actor may call out.
    pub seated_ticks: i8,
    /// `+0x428`, `+0x429`: an action's ticks and its length (`0x4b410`).
    pub action_ticks: [u8; 2],
    /// `+0x47c`, `+0x47d` (**S**): the ragdoll pass runs while the first is
    /// under the second (`0x4a9f0`).
    pub ragdoll: [u8; 2],
    /// `+0x45b`: the settle counter of `0x4b000`.
    pub settle_ticks: u8,
    /// `+0x45d`, `+0x45e`: the melee timer and the tick it strikes on.
    pub melee: [u8; 2],
    /// The animation's frame and foot frames; `None` when `+0x80` is -1.
    pub feet: Option<Feet>,
    /// Object `+0x04` bit 21, or `+0x4c` -1: outside the structure (`0x493e0`).
    pub outside: bool,
    /// The local random's seed, the cell `0x2e3648` (`0x11000`): game
    /// state the host holds and saves.
    pub local_seed: u32,
    /// `+0x42b`, `+0x42c`: the ticks the last riding unit is kept for
    /// (60 on a ride), and that unit (-1 none) (`0x4c4b0`).
    pub ride_ticks: i8,
    pub ride_unit: u32,
    /// `+0x434`: cleared by the writeback (-1).
    pub ground_object: u32,
    /// `+0x438`: the position the last move left.
    pub last_position: [f32; 3],
    /// `+0x478`: the ground plane's distance (`+0x46c` its normal).
    pub ground_d: f32,
    /// `+0x44c` (**S**): the object the biped rides, -1 none.
    pub riding: u32,
    /// The unit's byte `+0x239` (**S**): at 3 the writeback moves the biped
    /// through the object it rides (`0x4c6fa`, [`Stages::ride`]).
    pub unit_mode: u8,
    /// `+0x454`, `+0x458`: the object the biped last stood on and the bump
    /// counter `0x4b720` keeps (negative: a wait).
    pub bump_object: u32,
    pub bump_ticks: i8,
}

impl Default for Frame {
    fn default() -> Self {
        Frame {
            position: [0.0; 3],
            velocity: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            angular: [0.0; 3],
            at_rest: false,
            rest_ticks: 0,
            limp: false,
            parented: false,
            actors: [u32::MAX; 2],
            unit_flags: 0,
            control_flags: 0,
            player: u32::MAX,
            desired_facing: [1.0, 0.0, 0.0],
            throttle: [0.0; 3],
            animation_turn: 0,
            animation_state: 0,
            stun: 0.0,
            crouch: 0.0,
            aim: [1.0, 0.0, 0.0],
            root: None,
            held: false,
            variance_off: false,
            vitality: 0.0,
            player_speed: 1.0,
            full_height: false,
            parent: Parent::default(),
            game_time: 0,
            probe_time: u32::MAX,
            seated_ticks: 0,
            action_ticks: [0; 2],
            ragdoll: [0; 2],
            settle_ticks: 0,
            melee: [0; 2],
            feet: None,
            outside: false,
            local_seed: 0,
            ride_ticks: 0,
            ride_unit: u32::MAX,
            ground_object: u32::MAX,
            last_position: [0.0; 3],
            ground_d: 0.0,
            riding: u32::MAX,
            unit_mode: 0,
            bump_object: u32::MAX,
            bump_ticks: 0,
        }
    }
}

/// The whole biped object as the routines see it: the host's words and
/// the step's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Biped {
    pub frame: Frame,
    pub state: BipedState,
}

/// The two bytes `0x4c980` keeps on its stack and hands its callees: the
/// turn request `0x48090` may write (2 or 3) and the control flags' bit 0.
pub type Requests = [u8; 2];

/// The stages of `0x4c980` other slices port, and the host's. Each answers
/// `Err` with its named gap when it cannot run.
pub trait Stages {
    /// The parent branch (`0x4c9cf` to `0x4ca52`, [`seated::seated`]).
    fn seated(&mut self, biped: &mut Biped, def: &Definition, requests: &mut Requests) -> Result<(), &'static str>;
    /// `0x4b9d0`, the physics and the move.
    fn physics(&mut self, biped: &mut Biped, def: &Definition, requests: &mut Requests, world: &mut dyn World) -> Result<(), &'static str>;
    /// `0x4cba9` to `0x4cce8` ([`after::after`]): the limp, airborne,
    /// action or settle stage the state picks, the melee timer, `0x4b000`,
    /// `0x49280`, `0x493e0`.
    fn after(&mut self, biped: &mut Biped, def: &Definition, requests: &mut Requests) -> Result<(), &'static str>;
    /// `0x41b40`, the unit animation update: whether it answered 1.
    fn animation(&mut self, biped: &mut Biped, requests: &Requests) -> Result<bool, &'static str>;
    /// `0x157fb0`, an actor's aim of the jump `velocity` at `speed`
    /// (`special` when the animation turn byte is 0x27 or 0x28). It may
    /// replace `velocity`; it answers 1 on every path, so the jump goes on.
    fn actor_jump(&mut self, actor: u32, speed: f32, special: bool, velocity: &mut [f32; 3]);
    /// `0x4af60` with effect 4 at contact point `contact`: the jump's
    /// effect at each foot.
    fn jump_effect(&mut self, contact: u16);
    /// `0x4af60` with `effect` at contact point `contact`: the after
    /// stages' effects ([`after::effect`]; 0 and 1 a footstep).
    fn contact_effect(&mut self, effect: u16, contact: u16);
    /// `0x4dec0`: a limp biped's ragdoll pass over its model's nodes (the
    /// nodes are the host's).
    fn ragdoll(&mut self, biped: &Biped);
    /// `0x4cc28` to `0x4ccc3`: a player's melee press. The host's weapon
    /// answers the melee timer `+0x45d` and its strike tick `+0x45e` when
    /// it can melee (no weapon busy, no grenade in hand; the timer from
    /// the melee animation's length, `0xbdf10`), and plays the unit's
    /// melee animation; `None` when it cannot.
    fn melee_start(&mut self, biped: &Biped) -> Option<[u8; 2]>;
    /// `0x43af0`: the melee's strike, on the timer's strike tick.
    fn melee_strike(&mut self, biped: &Biped);
    /// `0x49321` to `0x493ab`: the AI's ground probe below its falling
    /// `actor` (`0x49170`, 6 units down) and its reaction (`0x46c00`).
    fn actor_fall(&mut self, biped: &Biped, actor: u32);
    /// `0x8dc60`: the biped is removed from the game (it fell out of the
    /// world).
    fn remove(&mut self, biped: &Biped);
    /// `0x4b620` to `0x4b6fb`: a seated `actor`'s probes about its vehicle
    /// (`0x49170`) and its call-out (`0x145f30`, 0x26 to 0x28).
    fn vehicle_callout(&mut self, biped: &Biped, actor: u32);
    /// `0x428f0`: the unit leaves its seat (its seat system: the exit
    /// animation, the detach, the AI's notice).
    fn exit_seat(&mut self, biped: &Biped);
    /// `0x425d0`: the unit is thrown out of its seat (a flipped vehicle).
    fn eject(&mut self, biped: &Biped);
    /// `0x14ae40` on `actor` (**S**): whether an airborne actor's biped
    /// takes the ledge words ([`drive::LEDGE`]).
    fn actor_falls(&mut self, actor: u32) -> Result<bool, &'static str> {
        let _ = actor;
        Err(drive::ACTOR)
    }
    /// `0x40880` on the unit with 0 (`0x4bf72`): a root motion turn that
    /// passed the desired facing sets the unit's animation again (the
    /// host's animation). The stand-in stages do nothing.
    fn root_snap(&mut self, biped: &Biped) {
        let _ = biped;
    }
    /// `0x149b60` on `object` with the biped's start velocity
    /// (`0x4b78d`): the biped stands on `object` and bumps it (the AI's
    /// notice of being bumped; the host's). The stand-in stages do nothing.
    fn bumped(&mut self, biped: &Biped, object: u32, velocity: [f32; 3]) {
        let _ = (biped, object, velocity);
    }
    /// `0x119150` on the biped (no player, `0x4b79d`, **S**): whether its
    /// actor counts the bump. The stand-in stages answer no.
    fn actor_bumps(&mut self, biped: &Biped) -> bool {
        let _ = biped;
        false
    }
    /// `0xf8920` then `0xf4c90` (`0x4b7ed`): under the bump possession
    /// cheat, the biped's player takes the unit `object` it stood on; the
    /// answer is whether it did (`0xf8920` named a player). The stand-in
    /// stages answer no.
    fn possess(&mut self, biped: &Biped, object: u32) -> bool {
        let _ = (biped, object);
        false
    }
    /// `0x95680` with the game globals' falling damage effect
    /// (`[[0x39be4c] +0x18c] +0x1c`) at `scale` (`0x4b93e`): a hard
    /// landing hurts. The stand-in stages do nothing.
    fn falling_damage(&mut self, biped: &Biped, scale: f32) {
        let _ = (biped, scale);
    }
    /// `0x94280` then `0x95680` with the globals' distance damage effect
    /// (`+0x38`, `0x4b97c`): a fall past the terminal velocity. The
    /// stand-in stages do nothing.
    fn terminal_damage(&mut self, biped: &Biped) {
        let _ = biped;
    }
    /// `0x4c707` to `0x4c8a8`: the biped moved from `from` to `to` through
    /// the object `object` it rides (`+0x44c`): the host tests the move
    /// against the object's bounds and model (`0xb0cb0`, `0x172de0`,
    /// `0x1731d0`), refuses it when the structure is between
    /// (`0x1721b0`, flags `0xc2a0`), and attaches the biped at the hit in
    /// the node's frame (`0xb6560`, `0x40ef0`). The objects are the
    /// host's. The stand-in stages do nothing.
    fn ride(&mut self, biped: &Biped, object: u32, from: [f32; 3], to: [f32; 3]) {
        let _ = (biped, object, from, to);
    }
}

/// The ported physics in front of the host's stages: `0x4b9d0`'s block
/// ([`drive::block`]), `0x49600` whole ([`walk::step`]) and the writeback
/// ([`drive::writeback`]). Every other stage is the host's.
pub struct Walk<'a> {
    pub tag: drive::Tag,
    pub globals: Globals,
    /// The biped's handle (the speed variance reads it).
    pub handle: u32,
    pub host: &'a mut dyn Stages,
}

impl Stages for Walk<'_> {
    fn seated(&mut self, biped: &mut Biped, _: &Definition, requests: &mut Requests) -> Result<(), &'static str> {
        seated::seated(biped, &self.globals, requests, &mut *self.host);
        Ok(())
    }
    fn physics(&mut self, biped: &mut Biped, def: &Definition, requests: &mut Requests, world: &mut dyn World) -> Result<(), &'static str> {
        let Some(m) = drive::block(biped, def, &self.tag, &self.globals, self.handle, requests, &mut *self.host)? else {
            return Ok(());
        };
        // `0x4a8b5`: a player's head probe, for a `bipd` that is neither
        // centred nor spherical.
        let stand = (biped.frame.player != u32::MAX && def.flags & (drive::tag_flag::CENTRED | drive::tag_flag::SPHERICAL) == 0)
            .then_some(walk::Stand { height: self.tag.collision[0], radius: self.tag.collision[2] });
        let moved = walk::step(&m, stand, world);
        drive::writeback(biped, def, &self.tag, &self.globals, &m, &moved, requests, &mut *self.host);
        Ok(())
    }
    fn root_snap(&mut self, biped: &Biped) {
        self.host.root_snap(biped)
    }
    fn bumped(&mut self, biped: &Biped, object: u32, velocity: [f32; 3]) {
        self.host.bumped(biped, object, velocity)
    }
    fn actor_bumps(&mut self, biped: &Biped) -> bool {
        self.host.actor_bumps(biped)
    }
    fn possess(&mut self, biped: &Biped, object: u32) -> bool {
        self.host.possess(biped, object)
    }
    fn falling_damage(&mut self, biped: &Biped, scale: f32) {
        self.host.falling_damage(biped, scale)
    }
    fn terminal_damage(&mut self, biped: &Biped) {
        self.host.terminal_damage(biped)
    }
    fn ride(&mut self, biped: &Biped, object: u32, from: [f32; 3], to: [f32; 3]) {
        self.host.ride(biped, object, from, to)
    }
    fn after(&mut self, biped: &mut Biped, def: &Definition, requests: &mut Requests) -> Result<(), &'static str> {
        after::after(biped, def, &self.globals, requests, &mut *self.host);
        Ok(())
    }
    fn animation(&mut self, biped: &mut Biped, requests: &Requests) -> Result<bool, &'static str> {
        self.host.animation(biped, requests)
    }
    fn actor_jump(&mut self, actor: u32, speed: f32, special: bool, velocity: &mut [f32; 3]) {
        self.host.actor_jump(actor, speed, special, velocity)
    }
    fn jump_effect(&mut self, contact: u16) {
        self.host.jump_effect(contact)
    }
    fn contact_effect(&mut self, effect: u16, contact: u16) {
        self.host.contact_effect(effect, contact)
    }
    fn ragdoll(&mut self, biped: &Biped) {
        self.host.ragdoll(biped)
    }
    fn melee_start(&mut self, biped: &Biped) -> Option<[u8; 2]> {
        self.host.melee_start(biped)
    }
    fn melee_strike(&mut self, biped: &Biped) {
        self.host.melee_strike(biped)
    }
    fn actor_fall(&mut self, biped: &Biped, actor: u32) {
        self.host.actor_fall(biped, actor)
    }
    fn remove(&mut self, biped: &Biped) {
        self.host.remove(biped)
    }
    fn vehicle_callout(&mut self, biped: &Biped, actor: u32) {
        self.host.vehicle_callout(biped, actor)
    }
    fn exit_seat(&mut self, biped: &Biped) {
        self.host.exit_seat(biped)
    }
    fn eject(&mut self, biped: &Biped) {
        self.host.eject(biped)
    }
    fn actor_falls(&mut self, actor: u32) -> Result<bool, &'static str> {
        self.host.actor_falls(actor)
    }
}

/// Stages no slice has ported: each answers its gap.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gaps;

impl Stages for Gaps {
    fn seated(&mut self, _: &mut Biped, _: &Definition, _: &mut Requests) -> Result<(), &'static str> {
        Err(SEATED)
    }
    fn physics(&mut self, _: &mut Biped, _: &Definition, _: &mut Requests, _: &mut dyn World) -> Result<(), &'static str> {
        Err(PHYSICS)
    }
    fn after(&mut self, _: &mut Biped, _: &Definition, _: &mut Requests) -> Result<(), &'static str> {
        Err(AFTER)
    }
    fn animation(&mut self, _: &mut Biped, _: &Requests) -> Result<bool, &'static str> {
        Err(ANIMATION)
    }
    fn actor_jump(&mut self, _: u32, _: f32, _: bool, _: &mut [f32; 3]) {}
    fn jump_effect(&mut self, _: u16) {}
    fn contact_effect(&mut self, _: u16, _: u16) {}
    fn ragdoll(&mut self, _: &Biped) {}
    fn melee_start(&mut self, _: &Biped) -> Option<[u8; 2]> {
        None
    }
    fn melee_strike(&mut self, _: &Biped) {}
    fn actor_fall(&mut self, _: &Biped, _: u32) {}
    fn remove(&mut self, _: &Biped) {}
    fn vehicle_callout(&mut self, _: &Biped, _: u32) {}
    fn exit_seat(&mut self, _: &Biped) {}
    fn eject(&mut self, _: &Biped) {}
}

/// The turn mode `0x4c980` sets from the animation turn byte (`0x4caaa`:
/// the byte table at `0x4cd3c` over the jumps at `0x4cd30`).
pub fn turn_mode(animation_turn: i8) -> u8 {
    match animation_turn {
        0 | 2 | 3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// `0x4cb31` to `0x4cb70`: a counter of ticks with `bit` set, to 127 (a
/// signed byte's compare).
fn count(n: u8, set: bool) -> u8 {
    if !set {
        0
    } else if (n as i8) < 0x7f {
        n.wrapping_add(1)
    } else {
        n
    }
}

/// `0x1f0d78`: the squared throttle below which it is none.
const THROTTLE_DEAD: f32 = 0.01;

/// The head of the update for a biped with no parent (`0x4ca57` to
/// `0x4cb77`): the orientation, the desired facing flattened unless the
/// biped flies or climbs, the turn mode, the throttle's dead zone and the
/// state counters.
pub fn head(b: &mut Biped, def: &Definition) {
    orient::orient(b, def);
    controls(b, def);
}

/// The head after the orientation (`0x4ca5e` to `0x4cb77`).
pub fn controls(b: &mut Biped, def: &Definition) {
    if b.frame.limp || def.flags & (definition_flag::FLYING | definition_flag::CLIMBS) == 0 {
        let f = &mut b.frame.desired_facing;
        f[2] = 0.0;
        if vector::normalize(f) == 0.0 {
            *f = [1.0, 0.0, 0.0];
        }
    }
    b.state.turn_mode = turn_mode(b.frame.animation_turn);
    if vector::square(b.frame.throttle) < f64::from(THROTTLE_DEAD) {
        b.frame.throttle = [0.0; 3];
    }
    let s = &mut b.state;
    s.airborne_ticks = count(s.airborne_ticks, s.flags & flag::AIRBORNE != 0);
    s.state_ticks = count(s.state_ticks, s.flags & flag::SECOND != 0);
}

/// One tick of `0x4c980` on `b` with `stages`, in place; the first stage's
/// gap when one cannot run (`b` is then partly stepped: [`step`] works on a
/// copy).
pub fn update(b: &mut Biped, def: &Definition, globals: &Globals, stages: &mut dyn Stages, world: &mut dyn World) -> Result<(), &'static str> {
    let mut requests: Requests = [0, 0];
    if b.frame.parented {
        // `0x4c9cf`: the seat branch, then the animation update (`0x4cced`).
        stages.seated(b, def, &mut requests)?;
    } else {
        head(b, def);
        requests[1] = (b.frame.control_flags & 1) as u8;
        if !b.frame.limp {
            facing::facing(b, def, &mut requests);
        }
        stages.physics(b, def, &mut requests, world)?;
        stages.after(b, def, &mut requests)?;
    }
    if stages.animation(b, &requests)? {
        jump::jump(b, def, globals, stages);
    }
    // `0x4cd03`: a limp biped at rest counts its ticks.
    b.frame.rest_ticks = if b.frame.limp && b.frame.at_rest { b.frame.rest_ticks.wrapping_add(1) } else { 0 };
    Ok(())
}

/// One tick of the biped `object`, whose entry is `entry`, with the host's
/// words `frame`. Every stage runs on a copy; the copy is kept only when
/// the whole tick ran, so a gap leaves the object and `frame` as they were
/// for Halo 2's update.
pub fn step(
    object: &mut H1Object,
    entry: &Read,
    frame: &mut Frame,
    globals: &Globals,
    stages: &mut dyn Stages,
    world: &mut dyn World,
) -> Step {
    let Body::Biped(state) = &mut object.body else {
        return Step::Unported(NO_FRAME);
    };
    let Some(def) = Definition::of(entry) else {
        return Step::Unported(NO_FRAME);
    };
    let mut b = Biped { frame: *frame, state: *state };
    // The words the later stages keep between ticks are saved with the
    // state and read on the frame.
    state.kept.load(&mut b.frame);
    match update(&mut b, &def, globals, stages, world) {
        Ok(()) => {
            b.state.kept = crate::state::Kept::keep(&b.frame);
            *frame = b.frame;
            *state = b.state;
            Step::Ran
        }
        Err(gap) => Step::Unported(gap),
    }
}
