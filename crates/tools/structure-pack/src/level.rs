//! One structure BSP of one level, as this crate is handed it.

use building_kit::{Face, Part, Structure};
use mesh_edit::math::Vec3;
use pathfind::interior::Portal;

use crate::along::Thing;
use crate::collide::Collision;

/// A room as the disc divides the level.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Cluster {
    /// `[x0, x1, y0, y1, z0, z1]`.
    pub bounds: [f32; 6],
    /// Whether a sky is seen from it.
    pub sky: bool,
}

impl Cluster {
    pub fn holds(&self, p: Vec3, slack: f32) -> bool {
        (0..3).all(|k| p[k] >= self.bounds[2 * k] - slack && p[k] <= self.bounds[2 * k + 1] + slack)
    }
}

/// How the level's own lightmap lights a face.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Light {
    /// The image of the lightmap's bitmap, and its palette.
    pub page: u16,
    pub palette: u8,
    /// Where on the page each corner is.
    pub at: [[f32; 2]; 3],
}

/// One structure BSP.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Level {
    /// Its faces. [`Part::Object`] is a placement's number, and every
    /// placement is there.
    pub structure: Structure,
    /// By [`Part::Room`]'s number.
    pub clusters: Vec<Cluster>,
    pub portals: Vec<Portal>,
    /// How each face is lit, `None` where it is not, or empty when the
    /// caller did not read it.
    pub lightmap: Vec<Option<Light>>,
    /// What stops things in it, or empty when the caller did not read it.
    pub collision: Collision,
    /// What is placed in it that a structure may bring.
    pub things: Vec<Thing>,
    /// Those of `things`, by number, that stand in another structure BSP of
    /// the level and not in this one.
    pub elsewhere: Vec<u32>,
    /// Places players start at and things they pick up lie at.
    pub played: Vec<Vec3>,
}

pub(crate) fn points(face: &Face) -> [Vec3; 3] {
    face.corners.map(|c| c.position)
}

/// The placement a face belongs to.
pub(crate) fn placement(face: &Face) -> Option<u32> {
    match face.part {
        Part::Object(number) => Some(number),
        Part::Room(_) => None,
    }
}

/// A box that holds nothing yet.
pub(crate) const EMPTY: [Vec3; 2] = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];

pub(crate) fn grow(bounds: &mut [Vec3; 2], p: Vec3) {
    for k in 0..3 {
        bounds[0][k] = bounds[0][k].min(p[k]);
        bounds[1][k] = bounds[1][k].max(p[k]);
    }
}
