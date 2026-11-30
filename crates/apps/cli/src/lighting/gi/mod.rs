//! Live GI's offline half (docs/rewrites/native-render/lighting/live-gi.md,
//! slice G1): the transport cache of one BSP traced on the CPU, the
//! converged solve per source group, the fit of the groups' strengths to
//! the retail lightmap, the fill and the report.
//!
//! The core (`bvh`, `transport`, `solve`, `fit`, `cache`) knows nothing of
//! the disc: it takes triangles, materials and receivers, so its tests
//! build invented rooms. `disc` reads a BSP into those inputs and `bake`
//! is the `h2 lighting bake` verb. Nothing here draws or runs at play time.
pub(super) mod bake;
mod bvh;
pub(super) mod cache;
pub(super) mod disc;
pub(super) mod fit;
pub(super) mod solve;
pub(super) mod transport;

#[cfg(test)]
mod tests;

pub(super) type V3 = [f32; 3];

pub(super) fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub(super) fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub(super) fn scale(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub(super) fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(super) fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub(super) fn length(a: V3) -> f32 {
    dot(a, a).sqrt()
}
pub(super) fn unit(a: V3) -> Option<V3> {
    let l = length(a);
    (l.is_finite() && l > 0.0).then(|| scale(a, 1.0 / l))
}
pub(super) fn mul(a: V3, b: V3) -> V3 {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}
/// Rec. 709 luminance, the report's measure.
pub(super) fn luminance(c: V3) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// A static surface's look in the transport: its bounce colour, what it
/// emits at unit strength, and the emission group (one per glowing
/// material) that the fit scales.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Material {
    pub albedo: V3,
    pub emission: V3,
    pub glow: Option<u32>,
}

/// One render triangle of the level: positions, the material's own UV
/// (for its cutout) and the cluster it is drawn in.
#[derive(Clone, Copy, Debug)]
pub(super) struct Tri {
    pub p: [V3; 3],
    pub uv: [[f32; 2]; 3],
    pub material: u32,
    pub cluster: u32,
}

impl Tri {
    pub fn normal(&self) -> Option<V3> {
        unit(cross(sub(self.p[1], self.p[0]), sub(self.p[2], self.p[0])))
    }
    pub fn area(&self) -> f32 {
        0.5 * length(cross(sub(self.p[1], self.p[0]), sub(self.p[2], self.p[0])))
    }
}

/// A material's alpha test at a hit: rays pass where it does not cover.
pub(super) trait Cutout: Sync {
    fn covers(&self, material: u32, uv: [f32; 2]) -> bool;
}

/// Every material covers everywhere.
pub(super) struct Solid;
impl Cutout for Solid {
    fn covers(&self, _: u32, _: [f32; 2]) -> bool {
        true
    }
}

/// A sky light: the sun's direction towards the sky and the sky (index
/// into the level's skies) whose clusters it lights.
#[derive(Clone, Copy, Debug)]
pub(super) struct SunLight {
    pub direction: V3,
    pub sky: u32,
}

/// A placed light that may have been in the bake: a sphere with linear
/// radial falloff (the split's hypothesis, `solver::lamp`), grouped by its
/// definition.
#[derive(Clone, Copy, Debug)]
pub(super) struct PointLight {
    pub position: V3,
    pub radius: f32,
    pub definition: u32,
}

/// What the level is lit by, before the fit gives each group a strength.
#[derive(Clone, Debug, Default)]
pub(super) struct Sources {
    pub suns: Vec<SunLight>,
    /// Sky of each cluster (`None`: its rays that leave are dark).
    pub cluster_sky: Vec<Option<u32>>,
    pub skies: u32,
    pub lights: Vec<PointLight>,
    /// Glow groups (`Material::glow` indexes these).
    pub glows: u32,
    /// Light definitions (`PointLight::definition` indexes these).
    pub definitions: u32,
}

/// The static level the bake traces.
pub(super) struct World<'a> {
    pub tris: Vec<Tri>,
    pub materials: Vec<Material>,
    pub cutout: &'a dyn Cutout,
    pub bvh: bvh::Bvh,
}

impl<'a> World<'a> {
    pub fn new(tris: Vec<Tri>, materials: Vec<Material>, cutout: &'a dyn Cutout) -> Self {
        let bvh = bvh::Bvh::new(&tris);
        Self {
            tris,
            materials,
            cutout,
            bvh,
        }
    }

    pub fn closest(&self, origin: V3, dir: V3, limit: f32) -> Option<bvh::Hit> {
        self.bvh
            .closest(&self.tris, self.cutout, origin, dir, limit)
    }

    pub fn blocked(&self, origin: V3, dir: V3, limit: f32) -> bool {
        self.closest(origin, dir, limit).is_some()
    }
}

/// One source group the fit scales: the solve is linear in each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
pub(super) enum Group {
    Sun(u32),
    Sky(u32),
    Glow(u32),
    Light(u32),
}

impl Group {
    pub fn all(s: &Sources) -> Vec<Group> {
        let mut g: Vec<Group> = (0..s.suns.len() as u32).map(Group::Sun).collect();
        g.extend((0..s.skies).map(Group::Sky));
        g.extend((0..s.glows).map(Group::Glow));
        g.extend((0..s.definitions).map(Group::Light));
        g
    }
}
