//! The `phys` part: Halo 1's vehicle physics tag, whole (root `0x80`, then
//! the inertial matrices, the powered mass points and the mass points).
//!
//! The physics entry `0x84d40` takes the tag through `vehi +0x8c` (the id
//! word of the `obje +0x80` reference) and branches on the sign of
//! [`RADIUS`]; the staged path reads the mass point count at
//! [`MASS_POINTS`] (`0x81900`, `0x83970`). Field names are Halo 1's tag
//! definition's; which routine reads which word is the port's to cite.

use super::{Error, Resolve, Result, Words, lay, split};

/// The part's name in errors.
pub const PART: &str = "phys";
/// Root bytes.
pub const ROOT_LEN: usize = 0x80;

/// `f32`: its sign picks the solver (`0x84d40`, **E**): positive runs
/// `0x824b0`, otherwise the staged path.
pub const RADIUS: usize = 0x00;
/// `f32`.
pub const MOMENT_SCALE: usize = 0x04;
/// `f32`.
pub const MASS: usize = 0x08;
/// `f32[3]`.
pub const CENTER_OF_MASS: usize = 0x0c;
/// `f32`.
pub const DENSITY: usize = 0x18;
/// `f32`.
pub const GRAVITY_SCALE: usize = 0x1c;
/// `f32`.
pub const GROUND_FRICTION: usize = 0x20;
/// `f32`.
pub const GROUND_DEPTH: usize = 0x24;
/// `f32`.
pub const GROUND_DAMP_FRACTION: usize = 0x28;
/// `f32`.
pub const GROUND_NORMAL_K1: usize = 0x2c;
/// `f32`.
pub const GROUND_NORMAL_K0: usize = 0x30;
/// `f32`.
pub const WATER_FRICTION: usize = 0x38;
/// `f32`.
pub const WATER_DEPTH: usize = 0x3c;
/// `f32`.
pub const WATER_DENSITY: usize = 0x40;
/// `f32`.
pub const AIR_FRICTION: usize = 0x48;
/// `f32` each: xx, yy, zz.
pub const MOMENTS: usize = 0x50;
/// Block of [`MATRIX_LEN`]: the inertial matrix and its inverse.
pub const INERTIAL_MATRICES: usize = 0x5c;
/// Block of [`POWERED_LEN`].
pub const POWERED_MASS_POINTS: usize = 0x68;
/// Block of [`MASS_POINT_LEN`].
pub const MASS_POINTS: usize = 0x74;

/// Bytes of one inertial matrix: three rows of `f32[3]`.
pub const MATRIX_LEN: usize = 0x24;
/// Bytes of one powered mass point.
pub const POWERED_LEN: usize = 0x80;
/// Bytes of one mass point.
pub const MASS_POINT_LEN: usize = 0x80;

/// The blocks the part keeps, in field order.
pub const KEPT: [(usize, usize); 3] =
    [(INERTIAL_MATRICES, MATRIX_LEN), (POWERED_MASS_POINTS, POWERED_LEN), (MASS_POINTS, MASS_POINT_LEN)];

/// Powered mass point fields.
pub mod powered {
    /// `char[32]`.
    pub const NAME: usize = 0x00;
    /// `u32`: bit 0 ground friction, bit 1 water friction, bit 2 air
    /// friction, bit 3 water lift, bit 4 air lift, bit 5 thrust, bit 6
    /// antigravity (the tag definition's order).
    pub const FLAGS: usize = 0x20;
    /// `f32` each: strength, offset, height, damp fraction, normal k1, k0.
    pub const ANTIGRAVITY: usize = 0x24;
}

/// Mass point fields.
pub mod point {
    /// `char[32]`.
    pub const NAME: usize = 0x00;
    /// `i16`: the powered mass point it belongs to, -1 for none.
    pub const POWERED: usize = 0x20;
    /// `i16`: the model node it rides.
    pub const NODE: usize = 0x22;
    /// `u32`: bit 0 metallic.
    pub const FLAGS: usize = 0x24;
    /// `f32`.
    pub const RELATIVE_MASS: usize = 0x28;
    /// `f32`.
    pub const MASS: usize = 0x2c;
    /// `f32`.
    pub const RELATIVE_DENSITY: usize = 0x30;
    /// `f32`.
    pub const DENSITY: usize = 0x34;
    /// `f32[3]`.
    pub const POSITION: usize = 0x38;
    /// `f32[3]`.
    pub const FORWARD: usize = 0x44;
    /// `f32[3]`.
    pub const UP: usize = 0x50;
    /// `u16`: point, forward, left, up (the tag definition's order).
    pub const FRICTION_TYPE: usize = 0x5c;
    /// `f32`.
    pub const FRICTION_PARALLEL_SCALE: usize = 0x60;
    /// `f32`.
    pub const FRICTION_PERPENDICULAR_SCALE: usize = 0x64;
    /// `f32`.
    pub const RADIUS: usize = 0x68;
}

/// A powered mass point.
#[derive(Clone, Debug, PartialEq)]
pub struct PoweredPoint {
    pub name: String,
    pub flags: u32,
    /// Strength, offset, height, damp fraction, normal k1, normal k0.
    pub antigravity: [f32; 6],
}

/// A mass point.
#[derive(Clone, Debug, PartialEq)]
pub struct MassPoint {
    pub name: String,
    pub powered: i16,
    pub node: i16,
    pub flags: u32,
    pub relative_mass: f32,
    pub mass: f32,
    pub relative_density: f32,
    pub density: f32,
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    pub friction_type: u16,
    pub friction_parallel_scale: f32,
    pub friction_perpendicular_scale: f32,
    pub radius: f32,
}

/// The `phys` part, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Phys {
    pub radius: f32,
    pub moment_scale: f32,
    pub mass: f32,
    pub center_of_mass: [f32; 3],
    pub density: f32,
    pub gravity_scale: f32,
    pub ground_friction: f32,
    pub ground_depth: f32,
    pub ground_damp_fraction: f32,
    pub ground_normal_k1: f32,
    pub ground_normal_k0: f32,
    pub water_friction: f32,
    pub water_depth: f32,
    pub water_density: f32,
    pub air_friction: f32,
    pub moments: [f32; 3],
    /// Row-major 3x3 matrices, in tag order (inertia, then its inverse).
    pub inertial_matrices: Vec<[f32; 9]>,
    pub powered: Vec<PoweredPoint>,
    pub points: Vec<MassPoint>,
}

impl Phys {
    /// Reads the part. A positive [`RADIUS`] is [`Error::PositiveRadius`]:
    /// the system runs the staged path only.
    pub fn read(d: &[u8]) -> Result<Self> {
        let blocks = split(PART, d, ROOT_LEN, &KEPT)?;
        let w = Words(d);
        let radius = w.f32(RADIUS);
        if radius > 0.0 {
            return Err(Error::PositiveRadius { radius });
        }
        let matrices = blocks[0]
            .chunks(MATRIX_LEN)
            .map(|m| {
                let m = Words(m);
                std::array::from_fn(|i| m.f32(4 * i))
            })
            .collect();
        let powered = blocks[1]
            .chunks(POWERED_LEN)
            .map(|p| {
                let p = Words(p);
                PoweredPoint {
                    name: p.name(powered::NAME),
                    flags: p.u32(powered::FLAGS),
                    antigravity: std::array::from_fn(|i| p.f32(powered::ANTIGRAVITY + 4 * i)),
                }
            })
            .collect();
        let points = blocks[2]
            .chunks(MASS_POINT_LEN)
            .map(|p| {
                let p = Words(p);
                MassPoint {
                    name: p.name(point::NAME),
                    powered: p.i16(point::POWERED),
                    node: p.i16(point::NODE),
                    flags: p.u32(point::FLAGS),
                    relative_mass: p.f32(point::RELATIVE_MASS),
                    mass: p.f32(point::MASS),
                    relative_density: p.f32(point::RELATIVE_DENSITY),
                    density: p.f32(point::DENSITY),
                    position: p.vec3(point::POSITION),
                    forward: p.vec3(point::FORWARD),
                    up: p.vec3(point::UP),
                    friction_type: p.u16(point::FRICTION_TYPE),
                    friction_parallel_scale: p.f32(point::FRICTION_PARALLEL_SCALE),
                    friction_perpendicular_scale: p.f32(point::FRICTION_PERPENDICULAR_SCALE),
                    radius: p.f32(point::RADIUS),
                }
            })
            .collect();
        Ok(Phys {
            radius,
            moment_scale: w.f32(MOMENT_SCALE),
            mass: w.f32(MASS),
            center_of_mass: w.vec3(CENTER_OF_MASS),
            density: w.f32(DENSITY),
            gravity_scale: w.f32(GRAVITY_SCALE),
            ground_friction: w.f32(GROUND_FRICTION),
            ground_depth: w.f32(GROUND_DEPTH),
            ground_damp_fraction: w.f32(GROUND_DAMP_FRACTION),
            ground_normal_k1: w.f32(GROUND_NORMAL_K1),
            ground_normal_k0: w.f32(GROUND_NORMAL_K0),
            water_friction: w.f32(WATER_FRICTION),
            water_depth: w.f32(WATER_DEPTH),
            water_density: w.f32(WATER_DENSITY),
            air_friction: w.f32(AIR_FRICTION),
            moments: w.vec3(MOMENTS),
            inertial_matrices: matrices,
            powered,
            points,
        })
    }
}

/// The part from a map's `phys` tag: `root` is the tag's data (at least
/// [`ROOT_LEN`] bytes), `resolve` gives a block's elements.
pub fn part(root: &[u8], resolve: &Resolve<'_>) -> Result<Vec<u8>> {
    let r = root.get(..ROOT_LEN).ok_or(Error::TooShort { part: PART, len: root.len(), need: ROOT_LEN })?;
    let blocks: Vec<usize> = KEPT.iter().map(|k| k.0).collect();
    lay(PART, r.to_vec(), &[], &blocks, &KEPT, resolve)
}
