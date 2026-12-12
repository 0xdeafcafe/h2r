//! The projection of a frustum light (a cone): the geometry local shadows
//! ([`crate::local_shadows`]), the light volumes ([`crate::volumes`]) and the
//! sun casters read.
//!
//! - **Cones project; spheres do not.** A light has a projection when its
//!   effective volume is a frustum (`LightVolume::Projected`, shape code 2)
//!   whose apex, axis and far extents make one ([`Cone::of`]).
//! - **[`NO_SHADOW`]** is the content's "no stencil shadow" flag, definition
//!   bit 3.
//!
//! This module is pure.

use frame_scene::{Light, LightVolume};

/// Definition flag bit 3: no shadow (`0x00031e02`).
pub const NO_SHADOW: u32 = 1 << 3;
/// The effective volume's shape code for a frustum.
pub const FRUSTUM: u16 = 2;

/// Why a lit cone has no tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConeRefusal {
    /// No candidate record, so no volume.
    NoVolume,
    /// A sphere, or a projected shape other than the frustum.
    Shape,
    /// Its apex, axis or extents are not finite, or make no frustum.
    Degenerate,
}

/// A frustum light's projection: a perspective from its apex.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cone {
    pub apex: [f32; 3],
    /// Unit vectors: the axis, and the tile's x and y across it.
    pub axis: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    /// Half the width and height per unit of depth from the apex.
    pub slopes: [f32; 2],
    /// Depths from the apex along the axis.
    pub near: f32,
    pub far: f32,
}

impl Cone {
    /// The cone of `light`'s effective volume. The volume's origin is the
    /// frustum's apex (`0x000c1a80` sets it behind the light by the near
    /// extent over the slope); its axis has unit depth along the light's
    /// forward, its far centre is the light's position plus the axis
    /// times the far depth, and its far extents are half the width and
    /// height there.
    pub fn of(light: &Light) -> Result<Self, ConeRefusal> {
        let c = light.candidate.as_ref().ok_or(ConeRefusal::NoVolume)?;
        let Some(LightVolume::Projected {
            kind,
            origin,
            axis,
            near,
            far,
            far_extent,
        }) = c.volume
        else {
            return Err(ConeRefusal::Shape);
        };
        if kind != FRUSTUM {
            return Err(ConeRefusal::Shape);
        }
        let finite = |v: &[f32]| v.iter().all(|x| x.is_finite());
        if !finite(&origin)
            || !finite(&axis)
            || !finite(&c.position)
            || !finite(&c.up)
            || !finite(&far_extent)
            || !near.is_finite()
            || !far.is_finite()
        {
            return Err(ConeRefusal::Degenerate);
        }
        let d = normalize(axis).ok_or(ConeRefusal::Degenerate)?;
        let far_centre = add(c.position, scale(axis, far));
        let far_depth = dot(sub(far_centre, origin), d);
        let behind = dot(sub(c.position, origin), d);
        if far_depth <= 0.0 || behind < 0.0 || far_extent[0] <= 0.0 || far_extent[1] <= 0.0 {
            return Err(ConeRefusal::Degenerate);
        }
        let hint = sub(c.up, scale(d, dot(c.up, d)));
        let up = normalize(hint)
            .or_else(|| {
                let other = if d[2].abs() < 0.9 {
                    [0.0, 0.0, 1.0]
                } else {
                    [1.0, 0.0, 0.0]
                };
                normalize(sub(other, scale(d, dot(other, d))))
            })
            .ok_or(ConeRefusal::Degenerate)?;
        let right = cross(d, up);
        let near_depth = (behind + near.max(0.0)).max(far_depth * 1e-3).max(1e-3);
        if near_depth >= far_depth {
            return Err(ConeRefusal::Degenerate);
        }
        Ok(Self {
            apex: origin,
            axis: d,
            right,
            up,
            slopes: [far_extent[0] / far_depth, far_extent[1] / far_depth],
            near: near_depth,
            far: far_depth,
        })
    }

    /// World to tile clip, as rows applied to `[x, y, z, 1]`: x and y in
    /// `[-w, w]` across the cone, z / w in `[0, 1]` from the near to the
    /// far depth, w the depth from the apex.
    pub fn rows(&self) -> [[f32; 4]; 4] {
        let a = self.apex;
        let row =
            |v: [f32; 3], s: f32, off: f32| [v[0] * s, v[1] * s, v[2] * s, -dot(v, a) * s + off];
        let k = self.far / (self.far - self.near);
        [
            row(self.right, 1.0 / self.slopes[0], 0.0),
            row(self.up, 1.0 / self.slopes[1], 0.0),
            row(self.axis, k, -self.near * k),
            row(self.axis, 1.0, 0.0),
        ]
    }

    /// Whether a sphere meets the cone: it is inside every plane of the
    /// frustum or within its radius of one.
    pub fn meets(&self, centre: [f32; 3], radius: f32) -> bool {
        if !radius.is_finite() || !centre.iter().all(|v| v.is_finite()) {
            return false;
        }
        let q = sub(centre, self.apex);
        let depth = dot(q, self.axis);
        if depth < self.near - radius || depth > self.far + radius {
            return false;
        }
        [(self.right, self.slopes[0]), (self.up, self.slopes[1])]
            .into_iter()
            .all(|(across, slope)| {
                let side = dot(q, across).abs() - slope * depth;
                side <= radius * (1.0 + slope * slope).sqrt()
            })
    }

    /// Whether a sphere holds the apex.
    pub fn holds_apex(&self, centre: [f32; 3], radius: f32) -> bool {
        let q = sub(centre, self.apex);
        dot(q, q) <= radius * radius
    }

    /// World units per texel across the tile at `depth`, for a tile of
    /// `edge` texels.
    pub fn texel(&self, depth: f32, edge: u32) -> f32 {
        2.0 * self.slopes[0].max(self.slopes[1]) * depth / edge.max(1) as f32
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(a: [f32; 3]) -> Option<[f32; 3]> {
    let n = dot(a, a).sqrt();
    (n.is_finite() && n > 1e-6).then(|| scale(a, 1.0 / n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_scene::LightCandidate;

    /// A frustum light at `at` looking down -z: apex one unit above it,
    /// reaching ten units below it with half extents of five there, so
    /// its half slopes are 5 / 11.
    fn cone_light(index: u32, priority: f32, at: [f32; 3]) -> Light {
        Light {
            handle: 0x7000 << 16 | index,
            definition: 0xe700_0002,
            definition_flags: NO_SHADOW,
            candidate: Some(LightCandidate {
                position: at,
                forward: [0.0, 0.0, -1.0],
                up: [1.0, 0.0, 0.0],
                colour_a: [1.0; 3],
                colour_b: [1.0; 3],
                intensity: 1.0,
                bounds: ([at[0], at[1], at[2] - 5.0], 8.0),
                owner: None,
                definition_kind: FRUSTUM,
                volume: Some(LightVolume::Projected {
                    kind: FRUSTUM,
                    origin: [at[0], at[1], at[2] + 1.0],
                    axis: [0.0, 0.0, -1.0],
                    near: 0.0,
                    far: 10.0,
                    far_extent: [5.0, 5.0],
                }),
                view_eligible: Some(true),
                priority: Some(priority),
                weight: 1.0,
                gel_bitmap: None,
                gel_shader: None,
                constants: None,
            }),
            ..Default::default()
        }
    }

    fn apply(m: [[f32; 4]; 4], p: [f32; 3]) -> [f32; 4] {
        let q = [p[0], p[1], p[2], 1.0];
        m.map(|r| r[0] * q[0] + r[1] * q[1] + r[2] * q[2] + r[3] * q[3])
    }

    /// The tile's projection: the far corners at the tile's corners, the
    /// near depth at 0 and the far at 1, and depth growing away from the
    /// light.
    #[test]
    fn the_projection_spans_the_cone() {
        let cone = Cone::of(&cone_light(1, 1.0, [0.0, 0.0, 10.0])).unwrap();
        assert_eq!(cone.apex, [0.0, 0.0, 11.0]);
        assert!((cone.far - 11.0).abs() < 1e-5);
        assert!((cone.slopes[0] - 5.0 / 11.0).abs() < 1e-6);
        let rows = cone.rows();
        let ndc = |p| {
            let c = apply(rows, p);
            [c[0] / c[3], c[1] / c[3], c[2] / c[3]]
        };
        let far_corner = ndc([5.0, 5.0, 0.0]);
        assert!(
            far_corner[2] > 0.999 && far_corner[2] < 1.001,
            "{far_corner:?}"
        );
        assert!(
            (far_corner[0].abs() - 1.0).abs() < 1e-4 && (far_corner[1].abs() - 1.0).abs() < 1e-4
        );
        let centre = ndc([0.0, 0.0, 5.0]);
        assert!(centre[0].abs() < 1e-6 && centre[1].abs() < 1e-6);
        let near = ndc(add(cone.apex, scale(cone.axis, cone.near)));
        assert!(near[2].abs() < 1e-4, "{near:?}");
        assert!(ndc([0.0, 0.0, 4.0])[2] < ndc([0.0, 0.0, 2.0])[2]);
    }

    /// Spheres in the cone meet it; one beside it, above the apex or past
    /// the far depth does not.
    #[test]
    fn spheres_meet_the_cone() {
        let cone = Cone::of(&cone_light(1, 1.0, [0.0, 0.0, 10.0])).unwrap();
        assert!(cone.meets([0.0, 0.0, 5.0], 0.5));
        assert!(cone.meets([4.8, 0.0, 0.5], 0.5), "near the far edge");
        assert!(cone.meets([6.0, 0.0, 0.0], 1.0), "overlapping a side");
        assert!(!cone.meets([9.0, 0.0, 0.0], 1.0), "beside the cone");
        assert!(!cone.meets([0.0, 0.0, 14.0], 1.0), "behind the apex");
        assert!(!cone.meets([0.0, 0.0, -5.0], 1.0), "past the far depth");
        assert!(!cone.meets([0.0, 0.0, 5.0], f32::NAN));
        assert!(cone.holds_apex([0.0, 0.0, 10.5], 1.0));
    }
}
