//! The state a Halo 1 object carries from tick to tick
//! (docs/games/h1/physics.md, "Saves and networking"), and its fixed
//! little-endian layout in the world's `H1` section.
//!
//! Values are `f32` as the executable stores them; the step's chains run
//! at 53 bits between a load and a store. Which object offset each field
//! stands for is cited on the field.

use h1_contract::physics::entry::Read;
use sim_world::{Reader, RestoreError, Writer};

use crate::physics::Pose;
use crate::physics::record::{Record, flag};

/// One mass point's state: what `0x83970` left in its `0x130`-byte record
/// on the last tick the physics ran (the record is the vehicle update's
/// own stack, refilled every tick, which the common tail reads; these
/// are kept for the agent API).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointState {
    /// The contact flags (record `+0x00`).
    pub flags: u32,
    /// How far the ground probe found the point inside the surface
    /// (record `+0x74`, `0x82380`).
    pub depth: f32,
    /// The surface's Halo 1 material type (record `+0x70`), -1 for none.
    pub material: i16,
}

impl PointState {
    /// A point touching nothing.
    pub const REST: PointState = PointState { flags: 0, depth: 0.0, material: -1 };

    /// What a tick's record leaves: its flags, depth and material.
    pub fn take(&mut self, r: &Record) {
        self.flags = r.flags;
        self.depth = r.depth;
        self.material = r.material;
    }

    /// Whether the ground probe found the point inside a surface.
    pub fn grounded(&self) -> bool {
        self.flags & flag::GROUND != 0
    }
}

/// The bits of the vehicle's flag word (object `+0x424`) the vehicle update
/// `0x39450` reads and writes (**E**; names **S**).
pub mod vehicle_flag {
    /// The blur state: the speed is at least the blur speed (`0x39cab`).
    pub const BLUR: u16 = 1 << 0;
    /// The driver crouches (the unit control's bit 0, `0x394c4`).
    pub const CROUCH: u16 = 1 << 2;
    /// The brake: the driver jumps, or (with the definition's flag bit 4)
    /// throttles against the speed (`0x394d8` to `0x3953a`).
    pub const BRAKE: u16 = 1 << 3;
    /// Righting a flipped vehicle (`0x39557`), set by the common tail.
    pub const FLIPPING: u16 = 1 << 4;
}

/// A vehicle's state.
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleState {
    /// Object `+0x42c`, `+0x430`, `+0x434`: speed, slide and turn, which
    /// `0x80e10` and `0x80e80` move toward the driver's throttle and
    /// facing.
    pub speed: f32,
    pub slide: f32,
    pub turn: f32,
    /// Object `+0x424`: [`vehicle_flag`] bits.
    pub flags: u16,
    /// Object `+0x426`: set to 15 when the physics leaves the vehicle at
    /// rest (`0x39a50`); while positive the at-rest path calls `0x36870`
    /// and `0x369f0` (`0x39b9c`).
    pub rest_ticks: i16,
    /// Object `+0x428`: ticks since a mass point was on the ground or held
    /// up by its antigravity, to 255 (`0x35630`). The hover control's
    /// braking push fades over it.
    pub air_ticks: u8,
    /// Object `+0x429` and `+0x42a`: how the vehicle is being righted
    /// (0 not, 1 to 4 the axis and sign, `0x395bb` to `0x3967f`) and the
    /// ticks it has been (at most 30).
    pub flip_kind: u8,
    pub flip_ticks: u8,
    /// Object `+0x42b`: ticks a mass point has been on the ground, to 255;
    /// 0 on a tick none is (`0x35630`). The hover control (`0x38160`) cuts
    /// its acceleration by 0.05 a count, to 0.98, while the driver faces
    /// more than 45 degrees off its forward.
    pub ground_ticks: u8,
    /// Object `+0x438`, `+0x43c`, `+0x440`: how far the wheels or treads
    /// have turned, within the wheel circumference: the wheeled control
    /// `0x391c0` moves the first by the speed, the tread control `0x392e0`
    /// the second and third by the left and right tread's speed.
    pub travel: [f32; 3],
    /// Object `+0x444`: how much the hover control holds the vehicle up,
    /// 0 to 1: the share of its powered mass points whose antigravity ray
    /// hit, times its up's z (at least 0.4), moved toward by at most 0.1 a
    /// tick (`0x389a3..0x38aa3`). The plane control keeps its lift word
    /// here (`0x38ba1..0x38bef`); no other type writes it.
    pub hover: f32,
    /// Object `+0x448`: the plane's thrust word, the speed's share of its
    /// top speed squared times the driver's power (`0x38c13`), or the
    /// staged fighter's turn word, its spin over its turn rate, eased
    /// (`0x37ee4`). Only those write it; the function export reads it (sources 34 and 36, `0x35a70`).
    pub flight: f32,
    /// Object `+0x44c..+0x453`: each suspension animation's compression,
    /// 0 to 255 for 0 to 1 (`0x369f0`), in the graph's order.
    pub suspension: [u8; 8],
    /// The seed of the hover thrusters' random directions (Halo 1's is the
    /// global `0x2e364c`, seeded from the clock at start; here each vehicle
    /// keeps its own, from its handle: [`crate::vehicle::thrusters`]).
    pub seed: u32,
    /// One per `phys` mass point, in the tag's order.
    pub points: Vec<PointState>,
}

impl VehicleState {
    /// A vehicle with no input, no righting and `points` mass points
    /// touching nothing.
    pub fn at_rest(points: usize) -> Self {
        VehicleState {
            speed: 0.0,
            slide: 0.0,
            turn: 0.0,
            flags: 0,
            rest_ticks: 0,
            air_ticks: 0,
            flip_kind: 0,
            flip_ticks: 0,
            ground_ticks: 0,
            travel: [0.0; 3],
            hover: 0.0,
            flight: 0.0,
            suspension: [0; 8],
            seed: 0,
            points: vec![PointState::REST; points],
        }
    }
}

/// The words of a Halo 1 biped object the biped step keeps from tick to
/// tick (docs/games/h1/physics.md, "Biped step"): the ones the biped
/// update `0x4c980` and its callees own, not the unit control the host
/// writes ([`crate::biped::Frame`]). Offsets are object offsets (**E**);
/// roles marked **S** are read from use, not from a name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BipedState {
    /// The posture requested at the previous animation update (0x41c55).
    /// A blocked head can force it even after the player releases crouch.
    pub next_crouch: bool,
    /// `+0x424`: bit 0 airborne (the jump `0x4b170` sets it and refuses
    /// while it is set), bit 1 a second state `0x4c980` counts (**S**).
    pub flags: u32,
    /// `+0x42a`: the turn mode `0x4c980` sets from the animation byte
    /// `+0x253` and the facing `0x48090` reads (1 turns by the moving
    /// turning speed).
    pub turn_mode: u8,
    /// `+0x430`: the surface the biped stands on, -1 for none (the jump
    /// clears it; the climbing orientation of `0x478d0` reads it) (**S**).
    pub ground: u32,
    /// `+0x459`, `+0x45a`: ticks with `flags` bit 0 and bit 1 set, to 127.
    pub airborne_ticks: u8,
    pub state_ticks: u8,
    /// `+0x45c`: cleared by the jump (**S**: a landing counter).
    pub landing: u8,
    /// `+0x460`: a word whose value 1 refuses the jump (**S**).
    pub action: u16,
    /// `+0x468`: the bank angle a flying biped's up is turned by.
    pub bank: f32,
    /// `+0x46c`: the surface normal the limp and climbing orientations
    /// turn up toward.
    pub normal: [f32; 3],
    /// The words the after stage and the seat branch keep from tick to
    /// tick, which the routines read on [`crate::biped::Frame`]
    /// ([`Kept::load`], [`Kept::keep`]).
    pub kept: Kept,
}

/// The biped words `0x4c980`'s later stages keep between ticks
/// (`crate::biped::after`, `crate::biped::seated`), saved with the state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kept {
    /// `+0x428`, `+0x429`: an action's ticks and its length (`0x4b410`).
    pub action_ticks: [u8; 2],
    /// `+0x450`: the tick of the last actor probe, -1 none.
    pub probe_time: u32,
    /// `+0x45b`: the settle counter of `0x4b000`.
    pub settle_ticks: u8,
    /// `+0x45d`, `+0x45e`: the melee timer and its strike tick.
    pub melee: [u8; 2],
    /// `+0x47c`, `+0x47d`: the ragdoll pass's count and its end.
    pub ragdoll: [u8; 2],
    /// `+0x42b`, `+0x42c`: the ticks the last riding unit is kept for, and
    /// that unit (-1 none) (`0x4c4b0`).
    pub ride_ticks: i8,
    pub ride_unit: u32,
    /// `+0x434`: the ground object the writeback clears (-1).
    pub ground_object: u32,
    /// `+0x438`: the position the last move left.
    pub last_position: [f32; 3],
    /// `+0x478`: the ground plane's distance (`+0x46c` its normal).
    pub ground_d: f32,
    /// `+0x44c`: the object the biped rides, -1 none.
    pub riding: u32,
    /// `+0x454`, `+0x458`: the object last stood on and the bump counter
    /// of `0x4b720`.
    pub bump_object: u32,
    pub bump_ticks: i8,
}

impl Default for Kept {
    fn default() -> Self {
        Kept {
            action_ticks: [0; 2],
            probe_time: u32::MAX,
            settle_ticks: 0,
            melee: [0; 2],
            ragdoll: [0; 2],
            ride_ticks: 0,
            ride_unit: u32::MAX,
            ground_object: u32::MAX,
            last_position: [0.0; 3],
            ground_d: 0.0,
            riding: u32::MAX,
            bump_object: u32::MAX,
            bump_ticks: 0,
        }
    }
}

impl Kept {
    /// The kept words into the routines' frame.
    pub fn load(&self, f: &mut crate::biped::Frame) {
        f.action_ticks = self.action_ticks;
        f.probe_time = self.probe_time;
        f.settle_ticks = self.settle_ticks;
        f.melee = self.melee;
        f.ragdoll = self.ragdoll;
        f.ride_ticks = self.ride_ticks;
        f.ride_unit = self.ride_unit;
        f.ground_object = self.ground_object;
        f.last_position = self.last_position;
        f.ground_d = self.ground_d;
        f.riding = self.riding;
        f.bump_object = self.bump_object;
        f.bump_ticks = self.bump_ticks;
    }

    /// The words the routines left in `f`.
    pub fn keep(f: &crate::biped::Frame) -> Kept {
        Kept {
            action_ticks: f.action_ticks,
            probe_time: f.probe_time,
            settle_ticks: f.settle_ticks,
            melee: f.melee,
            ragdoll: f.ragdoll,
            ride_ticks: f.ride_ticks,
            ride_unit: f.ride_unit,
            ground_object: f.ground_object,
            last_position: f.last_position,
            ground_d: f.ground_d,
            riding: f.riding,
            bump_object: f.bump_object,
            bump_ticks: f.bump_ticks,
        }
    }

    fn write(&self, w: &mut Writer) {
        w.u8(self.action_ticks[0]);
        w.u8(self.action_ticks[1]);
        w.u32(self.probe_time);
        w.u8(self.settle_ticks);
        w.u8(self.melee[0]);
        w.u8(self.melee[1]);
        w.u8(self.ragdoll[0]);
        w.u8(self.ragdoll[1]);
        w.u8(self.ride_ticks as u8);
        w.u32(self.ride_unit);
        w.u32(self.ground_object);
        for v in self.last_position {
            w.u32(v.to_bits());
        }
        w.u32(self.ground_d.to_bits());
        w.u32(self.riding);
        w.u32(self.bump_object);
        w.u8(self.bump_ticks as u8);
    }

    fn read(r: &mut Reader<'_>) -> Result<Kept, RestoreError> {
        Ok(Kept {
            action_ticks: [r.u8()?, r.u8()?],
            probe_time: r.u32()?,
            settle_ticks: r.u8()?,
            melee: [r.u8()?, r.u8()?],
            ragdoll: [r.u8()?, r.u8()?],
            ride_ticks: r.u8()? as i8,
            ride_unit: r.u32()?,
            ground_object: r.u32()?,
            last_position: [f32::from_bits(r.u32()?), f32::from_bits(r.u32()?), f32::from_bits(r.u32()?)],
            ground_d: f32::from_bits(r.u32()?),
            riding: r.u32()?,
            bump_object: r.u32()?,
            bump_ticks: r.u8()? as i8,
        })
    }
}

impl Default for BipedState {
    /// A biped on no surface, no flags set.
    fn default() -> Self {
        BipedState {
            next_crouch: false,
            flags: 0,
            turn_mode: 0,
            ground: u32::MAX,
            airborne_ticks: 0,
            state_ticks: 0,
            landing: 0,
            action: u16::MAX,
            bank: 0.0,
            normal: [0.0, 0.0, 1.0],
            kept: Kept::default(),
        }
    }
}

/// Which step, with its own state.
#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Vehicle(VehicleState),
    Biped(BipedState),
}

/// One Halo 1 object's state.
#[derive(Clone, Debug, PartialEq)]
pub struct H1Object {
    /// The object's salted handle.
    pub handle: u32,
    /// The datum of the `h1mv` entry its definition names.
    pub entry: u32,
    /// The queued external force and torque (object `+0x460..+0x474`),
    /// added and cleared by the physics entry `0x84d40`.
    pub force: [f32; 3],
    pub torque: [f32; 3],
    /// The object's flag word (object `+0x04`): the step owns the bits
    /// `0x81b90` writes (`physics::integrate::object_flag`) and reads bit
    /// 24 (`0x39a59`); the others stay 0.
    pub flags: u32,
    /// Halo 1's pose (object `+0x0c..+0x48`: the centre of mass, per-tick
    /// velocities), the target the step handed the host last tick; `None`
    /// until the first tick takes the host's.
    pub pose: Option<Pose>,
    pub body: Body,
}

impl H1Object {
    /// An object at rest: no input, no queued force, every mass point
    /// touching nothing, its pose the host's on its first tick.
    pub fn at_rest(handle: u32, entry: u32, read: &Read) -> Self {
        let body = match (&read.vehicle, &read.phys) {
            (Some(_), phys) => Body::Vehicle(VehicleState {
                seed: handle,
                ..VehicleState::at_rest(phys.as_ref().map_or(0, |p| p.points.len()))
            }),
            (None, _) => Body::Biped(BipedState::default()),
        };
        H1Object { handle, entry, force: [0.0; 3], torque: [0.0; 3], flags: 0, pose: None, body }
    }

    pub(crate) fn write(&self, w: &mut Writer) {
        w.u32(self.handle);
        w.u32(self.entry);
        for v in self.force.iter().chain(&self.torque) {
            w.u32(v.to_bits());
        }
        w.u32(self.flags);
        match &self.pose {
            None => w.u8(0),
            Some(p) => {
                w.u8(1);
                for v in [p.position, p.velocity, p.forward, p.up, p.angular].iter().flatten() {
                    w.u32(v.to_bits());
                }
            }
        }
        match &self.body {
            Body::Vehicle(v) => {
                w.u8(0);
                for f in [v.speed, v.slide, v.turn] {
                    w.u32(f.to_bits());
                }
                w.u16(v.flags);
                w.u16(v.rest_ticks as u16);
                w.bytes(&[v.air_ticks, v.flip_kind, v.flip_ticks, v.ground_ticks]);
                for f in v.travel {
                    w.u32(f.to_bits());
                }
                w.u32(v.hover.to_bits());
                w.u32(v.flight.to_bits());
                w.bytes(&v.suspension);
                w.u32(v.seed);
                w.u16(v.points.len() as u16);
                for p in &v.points {
                    w.u32(p.flags);
                    w.u32(p.depth.to_bits());
                    w.u16(p.material as u16);
                }
            }
            Body::Biped(b) => {
                w.u8(1);
                w.u8(u8::from(b.next_crouch));
                w.u32(b.flags);
                w.u8(b.turn_mode);
                w.u32(b.ground);
                w.u8(b.airborne_ticks);
                w.u8(b.state_ticks);
                w.u8(b.landing);
                w.u16(b.action);
                for v in std::iter::once(b.bank).chain(b.normal) {
                    w.u32(v.to_bits());
                }
                b.kept.write(w);
            }
        }
    }

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let handle = r.u32()?;
        let entry = r.u32()?;
        let mut f = [0f32; 6];
        for v in &mut f {
            *v = f32::from_bits(r.u32()?);
        }
        let flags = r.u32()?;
        let pose = match r.u8()? {
            0 => None,
            1 => {
                let mut v = [[0f32; 3]; 5];
                for c in v.iter_mut().flatten() {
                    *c = f32::from_bits(r.u32()?);
                }
                Some(Pose { position: v[0], velocity: v[1], forward: v[2], up: v[3], angular: v[4] })
            }
            _ => return Err(RestoreError::Corrupt { kind: crate::store::KIND, what: "a pose marker that is not 0 or 1" }),
        };
        let body = match r.u8()? {
            0 => {
                let speed = f32::from_bits(r.u32()?);
                let slide = f32::from_bits(r.u32()?);
                let turn = f32::from_bits(r.u32()?);
                let vflags = r.u16()?;
                let rest_ticks = r.u16()? as i16;
                let b = r.take(4)?;
                let (air_ticks, flip_kind, flip_ticks, ground_ticks) = (b[0], b[1], b[2], b[3]);
                let travel = [f32::from_bits(r.u32()?), f32::from_bits(r.u32()?), f32::from_bits(r.u32()?)];
                let hover = f32::from_bits(r.u32()?);
                let flight = f32::from_bits(r.u32()?);
                let mut suspension = [0u8; 8];
                suspension.copy_from_slice(r.take(8)?);
                let seed = r.u32()?;
                let n = r.u16()?;
                let points = (0..n)
                    .map(|_| {
                        Ok(PointState {
                            flags: r.u32()?,
                            depth: f32::from_bits(r.u32()?),
                            material: r.u16()? as i16,
                        })
                    })
                    .collect::<Result<_, RestoreError>>()?;
                Body::Vehicle(VehicleState {
                    speed,
                    slide,
                    turn,
                    flags: vflags,
                    rest_ticks,
                    air_ticks,
                    flip_kind,
                    flip_ticks,
                    ground_ticks,
                    travel,
                    hover,
                    flight,
                    suspension,
                    seed,
                    points,
                })
            }
            1 => Body::Biped(BipedState {
                next_crouch: match r.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Err(RestoreError::Corrupt { kind: crate::store::KIND, what: "invalid biped posture" }),
                },
                flags: r.u32()?,
                turn_mode: r.u8()?,
                ground: r.u32()?,
                airborne_ticks: r.u8()?,
                state_ticks: r.u8()?,
                landing: r.u8()?,
                action: r.u16()?,
                bank: f32::from_bits(r.u32()?),
                normal: [f32::from_bits(r.u32()?), f32::from_bits(r.u32()?), f32::from_bits(r.u32()?)],
                kept: Kept::read(r)?,
            }),
            _ => return Err(RestoreError::Corrupt { kind: crate::store::KIND, what: "an object of no step" }),
        };
        Ok(H1Object { handle, entry, force: [f[0], f[1], f[2]], torque: [f[3], f[4], f[5]], flags, pose, body })
    }
}
