//! `0x84d40` (**E**): the physics entry of a staged `phys` (radius not
//! positive): the powered inputs' matrices, the body frame (`0x81900`),
//! the mass point forces (`0x83970`), the queued and passed force and
//! torque, the integrate and sweep (`0x81b90`), then object against object
//! (`0x84c00`).

use std::fmt;

use h1_contract::physics::materials::Terrain;
use h1_contract::physics::phys::Phys;

use super::forces;
use super::frame::Frame;
use super::integrate::{self, Motion};
use super::record::Record;
use super::{Pose, Powered, cmp, ld, st};
use crate::world::World;

/// Why the entry did not run.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// A positive `phys` radius takes the single routine `0x824b0`, which
    /// is not ported.
    PositiveRadius(f32),
    /// The inputs hold fewer entries than the `phys` has powered mass
    /// points; `0x84d40` orients one per powered point.
    Powered { have: usize, points: usize },
    Forces(forces::Error),
    Integrate(integrate::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::PositiveRadius(r) => {
                write!(f, "0x84d40: a phys of radius {r} takes 0x824b0, which is not ported")
            }
            Error::Powered { have, points } => {
                write!(f, "0x84d40: {have} powered inputs for {points} powered mass points")
            }
            Error::Forces(e) => e.fmt(f),
            Error::Integrate(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

/// The queued external force and torque (object `+0x460..+0x474`): what
/// other code adds between ticks, added and cleared by the entry.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Queued {
    pub force: [f32; 3],
    pub torque: [f32; 3],
}

/// The entry's optional arguments: the type control routine's powered
/// inputs (second argument; the turret passes none), and a force and a
/// torque to add this tick (fourth and fifth).
#[derive(Debug, Default)]
pub struct Inputs<'a> {
    pub powered: Option<&'a mut [Powered]>,
    pub force: Option<[f32; 3]>,
    pub torque: Option<[f32; 3]>,
}

/// `0x84d40` for the object `handle` whose words are `pose` and `queued`,
/// filling `records` (one per mass point). Each powered input gets its
/// matrix from its quaternion ([`Powered::orient`]).
///
/// `0x84c00` pairs the vehicle with the objects near it (`0x8d320`):
/// another vehicle's mass points (`0x81160`) or a biped (`0x846e0`). Those
/// contacts are Havok's (docs/rewrites/h1-physics.md, "Havok interplay"),
/// so the step runs it with no other object, where it changes nothing.
#[allow(clippy::too_many_arguments)]
pub fn entry(
    handle: u32,
    pose: &mut Pose,
    queued: &mut Queued,
    phys: &Phys,
    materials: &[Terrain],
    inputs: Inputs<'_>,
    records: &mut [Record],
    world: &mut dyn World,
) -> Result<Motion, Error> {
    if cmp::gt(ld(phys.radius), 0.0) {
        return Err(Error::PositiveRadius(phys.radius));
    }
    let frame = Frame::new(handle, pose, phys);
    let powered = match inputs.powered {
        Some(p) => {
            if p.len() < phys.powered.len() {
                return Err(Error::Powered { have: p.len(), points: phys.powered.len() });
            }
            for input in p.iter_mut().take(phys.powered.len()) {
                input.orient();
            }
            Some(&*p)
        }
        None => None,
    };
    let sums = forces::forces(&frame, pose, phys, materials, powered, records, world).map_err(Error::Forces)?;

    let mut force: [f32; 3] = std::array::from_fn(|i| st(ld(sums.force[i]) + ld(queued.force[i])));
    let mut torque: [f32; 3] = std::array::from_fn(|i| st(ld(sums.torque[i]) + ld(queued.torque[i])));
    *queued = Queued::default();
    if let Some(f) = inputs.force {
        force = std::array::from_fn(|i| st(ld(force[i]) + ld(f[i])));
    }
    if let Some(t) = inputs.torque {
        torque = std::array::from_fn(|i| st(ld(torque[i]) + ld(t[i])));
    }
    integrate::integrate(phys, pose, force, torque, records, world).map_err(Error::Integrate)
}
