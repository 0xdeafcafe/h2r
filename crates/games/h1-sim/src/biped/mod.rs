//! The Halo 1 biped step: Halo 1's biped update `0x4c980`, the update
//! slot of the biped type definition at `0x1fc228` (docs/games/h1/physics.md,
//! "Biped step"), ported by hand from Halo 1's Xbox executable.
//!
//! | Module | Halo 1 routines |
//! |---|---|
//! | [`orient`] | `0x478d0`: forward and up from the biped's kind (upright, flying, climbing, limp) |
//! | [`facing`] | `0x48090`: forward turned toward the desired facing, or the turn request |
//! | [`jump`] | `0x4b170`: the launch along up |
//! | [`drive`] | `0x4b9d0` to its call of `0x49600`: the move block from the throttle, the root motion and the `bipd` (with `0x487e0`) |
//! | [`walk`] | `0x49600`'s target velocity; its collide part is the named gap [`walk::MOVE`] |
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

pub mod drive;
pub mod facing;
pub mod jump;
pub mod orient;
pub mod plane;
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
/// A seated biped (`+0xcc` a parent): `0x4b580`, `0x428f0`, `0x425d0`.
pub const SEATED: &str = "a seated Halo 1 biped (0x4c980's parent branch) is not ported (docs/games/h1/physics.md, slice 15)";
/// The physics and the move (`0x4b9d0`: `0x4bc90` the throttle to a
/// velocity, `0x49600` move and slide).
pub const PHYSICS: &str = "the Halo 1 biped physics and move (0x4b9d0, 0x4bc90, 0x49600) are not ported (docs/games/h1/physics.md, slice 14)";
/// The ground fit, landing and animation requests (`0x4a9f0`, `0x48e10`,
/// `0x4b410`, `0x4b3a0`, `0x4b000`, `0x49280`, `0x493e0`).
pub const AFTER: &str = "the Halo 1 biped ground fit, landing and requests (0x4a9f0, 0x48e10, 0x4b410, 0x4b3a0, 0x4b000) are not ported (docs/games/h1/physics.md, slice 15)";
/// The unit animation update `0x41b40`, whose answer 1 launches the jump.
pub const ANIMATION: &str = "the Halo 1 unit animation update (0x41b40) is the host's (docs/games/h1/physics.md, slice 15)";
/// A flying biped's facing: the head of `0x48090` and `0x3d320`.
pub const FLYING: &str = "a flying Halo 1 biped's facing (0x48090 head, 0x3d320) is not ported (docs/games/h1/physics.md, slice 13)";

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
    /// The parent branch (`0x4c9cf` to `0x4ca52`).
    fn seated(&mut self, biped: &mut Biped, def: &Definition) -> Result<(), &'static str>;
    /// `0x4b9d0`, the physics and the move.
    fn physics(&mut self, biped: &mut Biped, def: &Definition, requests: &mut Requests, world: &mut dyn World) -> Result<(), &'static str>;
    /// `0x4cba9` to `0x4cce8`: the ground fit or landing stage the state
    /// picks, the melee timer, `0x4b000`, `0x49280`, `0x493e0`.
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
    /// `0xfaed0` with 8: the game's random draw, as the register holds it
    /// (the speed variance of `bipd` flag bit 11).
    fn random(&mut self) -> Result<f64, &'static str> {
        Err(drive::RANDOM)
    }
    /// `0x14ae40` on `actor` (**S**): whether an airborne actor's biped
    /// takes the ledge words ([`drive::LEDGE`]).
    fn actor_falls(&mut self, actor: u32) -> Result<bool, &'static str> {
        let _ = actor;
        Err(drive::ACTOR)
    }
}

/// The ported physics in front of the host's stages: `0x4b9d0`'s block
/// ([`drive::block`]) and `0x49600`'s target ([`walk::target`]); the move
/// after it is [`walk::MOVE`]. Every other stage is the host's.
pub struct Walk<'a> {
    pub tag: drive::Tag,
    pub globals: Globals,
    /// The biped's handle (the speed variance reads it).
    pub handle: u32,
    pub host: &'a mut dyn Stages,
}

impl Stages for Walk<'_> {
    fn seated(&mut self, biped: &mut Biped, def: &Definition) -> Result<(), &'static str> {
        self.host.seated(biped, def)
    }
    fn physics(&mut self, biped: &mut Biped, def: &Definition, requests: &mut Requests, _: &mut dyn World) -> Result<(), &'static str> {
        let Some(m) = drive::block(biped, def, &self.tag, &self.globals, self.handle, requests, &mut *self.host)? else {
            return Ok(());
        };
        walk::target(&m)?;
        Err(walk::MOVE)
    }
    fn after(&mut self, biped: &mut Biped, def: &Definition, requests: &mut Requests) -> Result<(), &'static str> {
        self.host.after(biped, def, requests)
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
    fn random(&mut self) -> Result<f64, &'static str> {
        self.host.random()
    }
    fn actor_falls(&mut self, actor: u32) -> Result<bool, &'static str> {
        self.host.actor_falls(actor)
    }
}

/// Stages no slice has ported: each answers its gap.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gaps;

impl Stages for Gaps {
    fn seated(&mut self, _: &mut Biped, _: &Definition) -> Result<(), &'static str> {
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
    if b.frame.parented {
        return stages.seated(b, def);
    }
    head(b, def);
    let mut requests: Requests = [0, (b.frame.control_flags & 1) as u8];
    if !b.frame.limp {
        facing::facing(b, def, &mut requests)?;
    }
    stages.physics(b, def, &mut requests, world)?;
    stages.after(b, def, &mut requests)?;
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
    match update(&mut b, &def, globals, stages, world) {
        Ok(()) => {
            *frame = b.frame;
            *state = b.state;
            Step::Ran
        }
        Err(gap) => Step::Unported(gap),
    }
}
