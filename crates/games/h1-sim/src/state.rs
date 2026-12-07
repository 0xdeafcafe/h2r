//! The state a Halo 1 object carries from tick to tick
//! (docs/games/h1/physics.md, "Saves and networking"), and its fixed
//! little-endian layout in the world's `H1` section.
//!
//! Values are `f32` as the executable stores them; the step's chains run
//! at 53 bits between a load and a store. Which object offset each field
//! stands for is cited on the field; the widths of the vehicle's control
//! bytes are **S** until the vehicle shell slice ports `0x39450`'s head.

use h1_contract::physics::entry::Read;
use sim_world::{Reader, RestoreError, Writer};

/// One mass point's state: what `0x83970` leaves in its `0x130`-byte
/// record that the next tick reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointState {
    /// The contact flags (record `+0x00`).
    pub flags: u32,
    /// How far the ground probe found the point inside the surface
    /// (record `+0x74`, `0x82380`).
    pub depth: f32,
    /// The surface's Halo 1 material type (record `+0x70`), -1 for none.
    pub material: i16,
    /// The wheel or tread spin the common tail keeps (`0x37330`).
    pub spin: f32,
}

impl PointState {
    /// A point touching nothing.
    pub const REST: PointState = PointState { flags: 0, depth: 0.0, material: -1, spin: 0.0 };
}

/// A vehicle's state.
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleState {
    /// Object `+0x42c`, `+0x430`, `+0x434`: speed, slide and turn, which
    /// `0x80e10` and `0x80e80` move toward the throttle.
    pub speed: f32,
    pub slide: f32,
    pub turn: f32,
    /// Object `+0x424..+0x42c`: the vehicle flags, a timer, the flip state
    /// and its ticks, as `0x39450` leaves them.
    pub control: [u8; 8],
    /// One per `phys` mass point, in the tag's order.
    pub points: Vec<PointState>,
}

/// The words of a Halo 1 biped object the biped step keeps from tick to
/// tick (docs/games/h1/physics.md, "Biped step"): the ones the biped
/// update `0x4c980` and its callees own, not the unit control the host
/// writes ([`crate::biped::Frame`]). Offsets are object offsets (**E**);
/// roles marked **S** are read from use, not from a name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BipedState {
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
}

impl Default for BipedState {
    /// A biped on no surface, no flags set.
    fn default() -> Self {
        BipedState {
            flags: 0,
            turn_mode: 0,
            ground: u32::MAX,
            airborne_ticks: 0,
            state_ticks: 0,
            landing: 0,
            action: u16::MAX,
            bank: 0.0,
            normal: [0.0, 0.0, 1.0],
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
    pub body: Body,
}

impl H1Object {
    /// An object at rest: no input, no queued force, every mass point
    /// touching nothing.
    pub fn at_rest(handle: u32, entry: u32, read: &Read) -> Self {
        let body = match (&read.vehicle, &read.phys) {
            (Some(_), phys) => Body::Vehicle(VehicleState {
                speed: 0.0,
                slide: 0.0,
                turn: 0.0,
                control: [0; 8],
                points: vec![PointState::REST; phys.as_ref().map_or(0, |p| p.points.len())],
            }),
            (None, _) => Body::Biped(BipedState::default()),
        };
        H1Object { handle, entry, force: [0.0; 3], torque: [0.0; 3], body }
    }

    pub(crate) fn write(&self, w: &mut Writer) {
        w.u32(self.handle);
        w.u32(self.entry);
        for v in self.force.iter().chain(&self.torque) {
            w.u32(v.to_bits());
        }
        match &self.body {
            Body::Vehicle(v) => {
                w.u8(0);
                for f in [v.speed, v.slide, v.turn] {
                    w.u32(f.to_bits());
                }
                w.bytes(&v.control);
                w.u16(v.points.len() as u16);
                for p in &v.points {
                    w.u32(p.flags);
                    w.u32(p.depth.to_bits());
                    w.u16(p.material as u16);
                    w.u32(p.spin.to_bits());
                }
            }
            Body::Biped(b) => {
                w.u8(1);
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
        let body = match r.u8()? {
            0 => {
                let speed = f32::from_bits(r.u32()?);
                let slide = f32::from_bits(r.u32()?);
                let turn = f32::from_bits(r.u32()?);
                let control = r.take(8)?.try_into().expect("8 bytes");
                let n = r.u16()?;
                let points = (0..n)
                    .map(|_| {
                        Ok(PointState {
                            flags: r.u32()?,
                            depth: f32::from_bits(r.u32()?),
                            material: r.u16()? as i16,
                            spin: f32::from_bits(r.u32()?),
                        })
                    })
                    .collect::<Result<_, RestoreError>>()?;
                Body::Vehicle(VehicleState { speed, slide, turn, control, points })
            }
            1 => Body::Biped(BipedState {
                flags: r.u32()?,
                turn_mode: r.u8()?,
                ground: r.u32()?,
                airborne_ticks: r.u8()?,
                state_ticks: r.u8()?,
                landing: r.u8()?,
                action: r.u16()?,
                bank: f32::from_bits(r.u32()?),
                normal: [f32::from_bits(r.u32()?), f32::from_bits(r.u32()?), f32::from_bits(r.u32()?)],
            }),
            _ => return Err(RestoreError::Corrupt { kind: crate::store::KIND, what: "an object of no step" }),
        };
        Ok(H1Object { handle, entry, force: [f[0], f[1], f[2]], torque: [f[3], f[4], f[5]], body })
    }
}
