//! Lighting Dynamic's irradiance probe volume
//! (docs/engine/native-render/lighting/dynamic-cluster-light.md, "Probe
//! volume"): the light the environment bounces into a level's interiors,
//! computed at load from the world's own geometry and its materials, with
//! no lightmap read.
//!
//! A grid of probes covers the BSP's bounds. Each probe traces
//! [`RAYS`] rays over the sphere against the opaque world
//! ([`super::sky_view::Occluders`]) and keeps three terms, each an L1
//! spherical harmonic, so the draw re-weights them by the live light:
//!
//! | Term | A ray that... | Stored as | Live weight |
//! |---|---|---|---|
//! | Sky | escapes | the sky's visibility, one L1 (4 numbers) | the open sky's colour |
//! | Sun bounce | hits a surface the sun reaches | albedo times `N.L`, RGB L1 | the sun's colour and strength |
//! | Emissive | hits a glowing material, or a surface a placed light reaches | the radiance, RGB L1 | 1 |
//!
//! A probe most of whose rays hit back faces is inside solid and is filled
//! from its neighbours. The sun bounce is recomputed in the background when
//! the sun moves ([`GiVolume::poll`]).
//!
//! The draw reads the volume as one RGBA16F 3D texture ([`GiGpu`]): the nine
//! [`SLOTS`] of a probe side by side along x, so a trilinear fetch of one
//! slot never reaches another's.

use std::io::{Read, Seek};
use std::sync::{Arc, Mutex, mpsc};

use assets::ResourceFiles;
use map::{Map, TagId};

use super::materials::MaterialLook;
use super::sky_view::Occluders;
use crate::cluster_light::PlacedLight;
use crate::world::{Owner, World};

/// Rays a probe traces, Fibonacci-spread over the sphere.
pub const RAYS: usize = 64;
/// The probe spacing wanted, world units (wider where the cap needs it).
pub const SPACING: f32 = 1.5;
/// The most probes a volume holds.
pub const MAX_PROBES: usize = 65_536;
/// The most probes along one axis (the texture is [`SLOTS`] times as wide).
pub const MAX_AXIS: usize = 128;
/// The texture's slots: the sky's L1 (1), the sun bounce's four RGB
/// coefficients, the emissive's four.
pub const SLOTS: usize = 9;
/// A probe is inside solid when more than this share of the rays it hits
/// meet a back face.
const INSIDE_SHARE: f32 = 0.5;
/// A probe with fewer hits than this is in the open, whatever they are.
const INSIDE_MIN_HITS: usize = 8;
/// How far a hit point is lifted off its surface before a shadow ray.
const LIFT: f32 = 0.05;
/// How far past a light's range a probe still counts it (a hit this much
/// further than the probe is lit by it).
const LIGHT_REACH: f32 = 30.0;
/// Neighbour passes that fill the probes inside solid.
const FILL_PASSES: usize = 4;
/// A cluster gets a grid only where it is shut enough for the hemisphere to
/// be wrong: below this openness (portal openness or measured sky view).
pub const INTERIOR_OPENNESS: f32 = 0.8;
/// A cluster grid's spacing wanted, world units.
pub const CLUSTER_SPACING: f32 = 0.4;
/// How far a cluster's bounds are grown before its grid is laid, so a
/// doorway's outside floor is inside the grid.
pub const CLUSTER_MARGIN: f32 = 1.0;
/// The most probes along one axis of a cluster grid.
pub const CLUSTER_AXIS: usize = 40;
/// The most probes in a level; over it every cluster's spacing widens.
pub const LEVEL_PROBES: usize = 120_000;
/// The most grids stacked in the atlas (z), a limit of the 3D texture.
pub const ATLAS_DEPTH: usize = 1024;
/// The cosine of the angle the sun moves before the sun bounce is baked
/// again (3 degrees).
pub const SUN_MOVED_COS: f32 = 0.998_629_5;

const Y0: f32 = 0.282_094_8;
const Y1: f32 = 0.488_602_5;

/// An L1 spherical harmonic of an RGB radiance: four coefficients, in the
/// order `1, x, y, z`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sh(pub [[f32; 3]; 4]);

impl Sh {
    /// Adds the radiance `rgb` arriving from unit direction `dir`, over the
    /// solid angle `w`.
    pub fn add(&mut self, dir: [f32; 3], rgb: [f32; 3], w: f32) {
        let basis = [Y0, Y1 * dir[0], Y1 * dir[1], Y1 * dir[2]];
        for (c, b) in self.0.iter_mut().zip(basis) {
            for k in 0..3 {
                c[k] += rgb[k] * b * w;
            }
        }
    }

    /// The diffuse light a surface of unit normal `n` takes, in radiance
    /// units: a uniform radiance `L` gives `L`, and `L` over the
    /// hemisphere about `n` gives `L` too. Never negative.
    pub fn lit(&self, n: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|k| {
            (self.0[0][k] * Y0 + (2.0 / 3.0) * Y1 * (self.0[1][k] * n[0] + self.0[2][k] * n[1] + self.0[3][k] * n[2])).max(0.0)
        })
    }

    fn weighted(&self, w: f32) -> Self {
        Self(self.0.map(|c| c.map(|v| v * w)))
    }

    fn plus(&self, o: &Self) -> Self {
        Self(std::array::from_fn(|i| std::array::from_fn(|k| self.0[i][k] + o.0[i][k])))
    }
}

/// The diffuse response of a scalar L1 (the sky's visibility), as
/// [`Sh::lit`].
pub fn lit_scalar(c: [f32; 4], n: [f32; 3]) -> f32 {
    (c[0] * Y0 + (2.0 / 3.0) * Y1 * (c[1] * n[0] + c[2] * n[1] + c[3] * n[2])).max(0.0)
}

fn add_scalar(c: &mut [f32; 4], dir: [f32; 3], v: f32, w: f32) {
    let basis = [Y0, Y1 * dir[0], Y1 * dir[1], Y1 * dir[2]];
    for (c, b) in c.iter_mut().zip(basis) {
        *c += v * b * w;
    }
}

/// [`RAYS`] unit vectors spread over the sphere (a Fibonacci spiral): fixed,
/// so a load is repeatable.
pub fn sphere_directions() -> [[f32; 3]; RAYS] {
    let golden = std::f32::consts::PI * (3.0 - 5f32.sqrt());
    std::array::from_fn(|i| {
        let z = 1.0 - 2.0 * (i as f32 + 0.5) / RAYS as f32;
        let r = (1.0 - z * z).max(0.0).sqrt();
        let a = golden * i as f32;
        [r * a.cos(), r * a.sin(), z]
    })
}

/// The probes' lattice: probe `(x, y, z)` stands at `origin + (x, y, z) *
/// spacing`, stored at index `x + dims.x * (y + dims.y * z)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub origin: [f32; 3],
    pub spacing: f32,
    pub dims: [usize; 3],
}

impl Grid {
    /// The lattice over the box `lo..hi`: [`SPACING`], widened until it
    /// holds at most [`MAX_PROBES`] and [`MAX_AXIS`] along an axis.
    pub fn fit(lo: [f32; 3], hi: [f32; 3]) -> Self {
        Self::fit_in(lo, hi, SPACING, MAX_AXIS, MAX_PROBES)
    }

    /// The lattice over `lo..hi` at `spacing` or wider, with at most
    /// `max_axis` probes along an axis and `max_total` in all.
    pub fn fit_in(lo: [f32; 3], hi: [f32; 3], spacing: f32, max_axis: usize, max_total: usize) -> Self {
        let mut spacing = spacing;
        loop {
            let dims: [usize; 3] = std::array::from_fn(|k| {
                let extent = (hi[k] - lo[k]).max(0.0);
                ((extent / spacing).ceil() as usize).saturating_add(1)
            });
            let count = dims[0].saturating_mul(dims[1]).saturating_mul(dims[2]);
            if dims.iter().all(|&d| d <= max_axis) && count <= max_total {
                return Self { origin: lo, spacing, dims };
            }
            spacing *= 1.08;
        }
    }

    /// The number of probes.
    pub fn count(&self) -> usize {
        self.dims[0] * self.dims[1] * self.dims[2]
    }

    /// The index of probe `(x, y, z)`.
    pub fn index(&self, x: usize, y: usize, z: usize) -> usize {
        x + self.dims[0] * (y + self.dims[1] * z)
    }

    /// The position of probe `i`.
    pub fn position(&self, i: usize) -> [f32; 3] {
        let x = i % self.dims[0];
        let y = (i / self.dims[0]) % self.dims[1];
        let z = i / (self.dims[0] * self.dims[1]);
        let at = [x, y, z];
        std::array::from_fn(|k| self.origin[k] + at[k] as f32 * self.spacing)
    }

    /// The texture's size in texels: the slots side by side along x.
    pub fn texture_size(&self) -> [usize; 3] {
        [self.dims[0] * SLOTS, self.dims[1], self.dims[2]]
    }
}

/// One interior cluster's grid and its place in the atlas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClusterBox {
    /// The cluster's index.
    pub cluster: u32,
    pub grid: Grid,
    /// The grid's first z slice in the atlas.
    pub z: usize,
    /// The index of the grid's first probe among the volume's probes.
    pub first: usize,
}

/// The cluster grids and how they pack into the one atlas texture: the
/// grids stack along z, each at x and y 0, and the nine slots lie along x
/// `atlas[0]` probes apart, so a trilinear fetch clamped inside its grid
/// never reaches another grid or slot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub boxes: Vec<ClusterBox>,
    /// The atlas in probes: the widest grid, the deepest, and the grids'
    /// depths summed.
    pub atlas: [usize; 3],
    /// The probes in all.
    pub total: usize,
}

impl Layout {
    /// The grids stacked in order.
    pub fn from_grids(grids: Vec<(u32, Grid)>) -> Self {
        let (mut z, mut first) = (0usize, 0usize);
        let mut atlas = [1usize, 1, 1];
        let boxes = grids
            .into_iter()
            .map(|(cluster, grid)| {
                let b = ClusterBox { cluster, grid, z, first };
                z += grid.dims[2];
                first += grid.count();
                atlas[0] = atlas[0].max(grid.dims[0]);
                atlas[1] = atlas[1].max(grid.dims[1]);
                b
            })
            .collect();
        atlas[2] = z.max(1);
        Self { boxes, atlas, total: first }
    }

    /// A grid for each of `clusters` (index and axis bounds, min x, max x,
    /// min y, max y, min z, max z): the bounds grown by [`CLUSTER_MARGIN`],
    /// at [`CLUSTER_SPACING`] and wider only where an axis would pass
    /// [`CLUSTER_AXIS`]; the spacing of every cluster widens together while
    /// the level holds over [`LEVEL_PROBES`] or the atlas is deeper than
    /// [`ATLAS_DEPTH`]. A cluster with unusable bounds has none.
    pub fn plan(clusters: &[(u32, [f32; 6])]) -> Self {
        let usable: Vec<&(u32, [f32; 6])> = clusters.iter().filter(|(_, b)| b.iter().all(|v| v.is_finite())).collect();
        let mut spacing = CLUSTER_SPACING;
        loop {
            let grids: Vec<(u32, Grid)> = usable
                .iter()
                .map(|(c, b)| {
                    let m = CLUSTER_MARGIN;
                    (*c, Grid::fit_in([b[0] - m, b[2] - m, b[4] - m], [b[1] + m, b[3] + m, b[5] + m], spacing, CLUSTER_AXIS, usize::MAX))
                })
                .collect();
            let total: usize = grids.iter().map(|(_, g)| g.count()).sum();
            let depth: usize = grids.iter().map(|(_, g)| g.dims[2]).sum();
            if (total <= LEVEL_PROBES && depth <= ATLAS_DEPTH) || spacing > 64.0 {
                return Self::from_grids(grids);
            }
            spacing *= 1.08;
        }
    }

    /// The texture's size in texels.
    pub fn texture_size(&self) -> [usize; 3] {
        [self.atlas[0] * SLOTS, self.atlas[1], self.atlas[2]]
    }

    /// Cluster `cluster`'s grid.
    pub fn box_of(&self, cluster: u32) -> Option<&ClusterBox> {
        self.boxes.iter().find(|b| b.cluster == cluster)
    }

    /// The texel of slot `slot` of probe `(x, y, z)` of `b`.
    pub fn texel(&self, b: &ClusterBox, slot: usize, x: usize, y: usize, z: usize) -> [usize; 3] {
        [slot * self.atlas[0] + x, y, b.z + z]
    }

    /// The texture coordinate the stage fetches slot `slot` at for the grid
    /// coordinate `g` (probe units, probe 0 at 0) of `b`, clamped inside the
    /// grid: the twin of `xps_gi_slot`.
    pub fn uvw(&self, b: &ClusterBox, g: [f32; 3], slot: usize) -> [f32; 3] {
        let c: [f32; 3] = std::array::from_fn(|k| (g[k] + 0.5).clamp(0.5, b.grid.dims[k] as f32 - 0.5));
        [
            (c[0] + (slot * self.atlas[0]) as f32) / (self.atlas[0] * SLOTS) as f32,
            c[1] / self.atlas[1] as f32,
            (c[2] + b.z as f32) / self.atlas[2] as f32,
        ]
    }

    /// Each grid's two cluster-record rows: its origin and spacing, then its
    /// size in probes and its first atlas slice.
    pub fn records(&self) -> Vec<(u32, [[f32; 4]; 2])> {
        self.boxes
            .iter()
            .map(|b| {
                let (o, d) = (b.grid.origin, b.grid.dims);
                (b.cluster, [[o[0], o[1], o[2], b.grid.spacing], [d[0] as f32, d[1] as f32, d[2] as f32, b.z as f32]])
            })
            .collect()
    }
}

/// What the rays trace: the world's opaque triangles tagged by their
/// material slot, the materials' looks and the placed lights.
pub struct Scene {
    pub occluders: Occluders,
    pub looks: Vec<MaterialLook>,
    pub lights: Vec<PlacedLight>,
    /// The glowing surfaces in patches ([`emitters`]), which light a probe
    /// directly with a shadow ray each.
    pub emitters: Vec<Emitter>,
}

impl Scene {
    /// The scene of `tris` (tagged by their material slot in `looks`), its
    /// glowing triangles cut into [`emitters`].
    pub fn new(tris: Vec<([[f32; 3]; 3], u32)>, looks: Vec<MaterialLook>, lights: Vec<PlacedLight>) -> Self {
        let emitters = emitters(&tris, &looks);
        Self { occluders: Occluders::tagged(tris), looks, lights, emitters }
    }
}

/// A patch of glowing surface: pieces of one material's triangles within
/// one [`EMITTER_PATCH`] cell, facing one way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Emitter {
    /// A point on the patch: the piece nearest its area-weighted centre.
    pub at: [f32; 3],
    /// The pieces' areas times their unit normals, summed: the patch seen
    /// along unit `d` covers `dot(area, -d) / r²` steradians.
    pub area: [f32; 3],
    /// The material's emitted radiance.
    pub radiance: [f32; 3],
}

/// An emitter piece's longest edge and the cell patches gather in, world
/// units: a probe 0.4 apart sees a strip lamp as a row of these.
pub const EMITTER_PATCH: f32 = 0.5;
/// The most patches a scene keeps; past it the cell widens.
pub const MAX_EMITTERS: usize = 4096;
/// A patch's light at a probe under this luma (radiance times solid
/// angle) is not traced.
const EMITTER_MIN: f32 = 1e-3;

/// The glowing triangles of `tris` (a material whose look in `looks` has an
/// emission) cut along their longest edge until no edge passes the cell,
/// then gathered by material, cell and facing into patches. Sampling them
/// directly, rather than counting which of a probe's rays happen to hit a
/// small bright strip, gives a probe their light falling off smoothly
/// with distance, and a shadow ray each keeps it behind walls.
pub fn emitters(tris: &[([[f32; 3]; 3], u32)], looks: &[MaterialLook]) -> Vec<Emitter> {
    let glows = |tag: u32| looks.get(tag as usize).filter(|l| l.emission.iter().any(|&e| e > 0.0)).map(|l| l.emission);
    let mut cell = EMITTER_PATCH;
    loop {
        let mut pieces: Vec<([f32; 3], [f32; 3], u32)> = Vec::new();
        for (t, tag) in tris {
            if glows(*tag).is_none() {
                continue;
            }
            let mut stack = vec![*t];
            while let Some(t) = stack.pop() {
                let edges = [(0, 1), (1, 2), (2, 0)].map(|(a, b)| norm(std::array::from_fn(|k| t[b][k] - t[a][k])));
                let (long, &len) = edges.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap();
                if len > cell && stack.len() + pieces.len() < 16 * MAX_EMITTERS {
                    let (a, b) = (long, (long + 1) % 3);
                    let mid: [f32; 3] = std::array::from_fn(|k| 0.5 * (t[a][k] + t[b][k]));
                    let mut one = t;
                    one[b] = mid;
                    let mut two = t;
                    two[a] = mid;
                    stack.push(one);
                    stack.push(two);
                    continue;
                }
                let e1: [f32; 3] = std::array::from_fn(|k| t[1][k] - t[0][k]);
                let e2: [f32; 3] = std::array::from_fn(|k| t[2][k] - t[0][k]);
                let n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
                let area = n.map(|v| 0.5 * v);
                if !(norm(area) > 0.0) || !area.iter().all(|v| v.is_finite()) {
                    continue;
                }
                let centre: [f32; 3] = std::array::from_fn(|k| (t[0][k] + t[1][k] + t[2][k]) / 3.0);
                pieces.push((centre, area, *tag));
            }
        }
        let mut patches: std::collections::HashMap<(u32, [i32; 3], usize), Vec<([f32; 3], [f32; 3])>> = std::collections::HashMap::new();
        for (centre, area, tag) in pieces {
            let axis = (0..3).max_by(|&a, &b| area[a].abs().total_cmp(&area[b].abs())).unwrap();
            let facing = 2 * axis + usize::from(area[axis] < 0.0);
            let key = (tag, centre.map(|v| (v / cell).floor() as i32), facing);
            patches.entry(key).or_default().push((centre, area));
        }
        if patches.len() > MAX_EMITTERS && cell < 64.0 {
            cell *= 2.0;
            continue;
        }
        let mut out: Vec<Emitter> = patches
            .into_iter()
            .filter_map(|((tag, _, _), pieces)| {
                let area: [f32; 3] = std::array::from_fn(|k| pieces.iter().map(|p| p.1[k]).sum());
                let weight: f32 = pieces.iter().map(|p| norm(p.1)).sum();
                let mean: [f32; 3] = std::array::from_fn(|k| pieces.iter().map(|p| p.0[k] * norm(p.1)).sum::<f32>() / weight);
                let at = pieces.iter().map(|p| p.0).min_by(|a, b| {
                    let d = |q: &[f32; 3]| (0..3).map(|k| (q[k] - mean[k]).powi(2)).sum::<f32>();
                    d(a).total_cmp(&d(b))
                })?;
                Some(Emitter { at, area, radiance: glows(tag)? })
            })
            .collect();
        // A fixed order, so a load is repeatable.
        out.sort_by(|a, b| a.at.iter().zip(&b.at).map(|(x, y)| x.total_cmp(y)).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal));
        return out;
    }
}

/// One probe's three terms.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Probe {
    /// The sky's visibility, a scalar L1.
    pub sky: [f32; 4],
    /// The sun's bounce for unit sun light (albedo times `N.L`).
    pub sun: Sh,
    /// The glow and the placed lights' bounce.
    pub emissive: Sh,
    /// Whether the probe is in the open (not inside solid).
    pub valid: bool,
}

/// What a bake computes: the static terms, the sun bounce, or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Want {
    pub statics: bool,
    pub sun: bool,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

/// One probe at `p`: [`RAYS`] rays against the scene. `sun` is the unit
/// direction towards the sun.
pub fn trace_probe(scene: &Scene, p: [f32; 3], dirs: &[[f32; 3]; RAYS], sun: [f32; 3], want: Want) -> Probe {
    let w = 4.0 * std::f32::consts::PI / RAYS as f32;
    let near: Vec<&PlacedLight> = if want.statics {
        scene
            .lights
            .iter()
            .filter(|l| norm([l.position[0] - p[0], l.position[1] - p[1], l.position[2] - p[2]]) < l.range + LIGHT_REACH)
            .collect()
    } else {
        Vec::new()
    };
    let mut out = Probe { valid: true, ..Default::default() };
    let (mut hits, mut back) = (0usize, 0usize);
    for d in dirs {
        let Some(hit) = scene.occluders.nearest(p, *d) else {
            if want.statics {
                add_scalar(&mut out.sky, *d, 1.0, w);
            }
            continue;
        };
        hits += 1;
        if dot(hit.normal, *d) > 0.0 {
            back += 1;
            continue;
        }
        let look = scene.looks.get(hit.tag as usize).copied().unwrap_or_default();
        let at: [f32; 3] = std::array::from_fn(|k| p[k] + d[k] * hit.distance + hit.normal[k] * LIFT);
        if want.statics {
            // A glowing hit's own light comes from the emitters below.
            for l in &near {
                let to: [f32; 3] = std::array::from_fn(|k| l.position[k] - at[k]);
                let r = norm(to);
                if r >= l.range || r < 1e-3 {
                    continue;
                }
                let dir = to.map(|v| v / r);
                let nl = dot(hit.normal, dir);
                if nl <= 0.0 || scene.occluders.nearest(at, dir).is_some_and(|h| h.distance < r - 0.1) {
                    continue;
                }
                let a = 1.0 - r / l.range;
                let k = a * a * nl;
                out.emissive.add(*d, std::array::from_fn(|c| look.albedo[c] * l.colour[c] * k), w);
            }
        }
        if want.sun {
            let nl = dot(hit.normal, sun);
            if nl > 0.0 && !scene.occluders.blocked(at, sun) {
                out.sun.add(*d, look.albedo.map(|a| a * nl), w);
            }
        }
    }
    out.valid = !(hits >= INSIDE_MIN_HITS && back as f32 > INSIDE_SHARE * hits as f32);
    if want.statics && out.valid {
        for e in &scene.emitters {
            let v: [f32; 3] = std::array::from_fn(|k| e.at[k] - p[k]);
            let r2 = dot(v, v);
            if r2 < 1e-8 {
                continue;
            }
            let r = r2.sqrt();
            let dir = v.map(|x| x / r);
            let seen = -dot(e.area, dir);
            if seen <= 0.0 {
                continue;
            }
            // Within a patch's own size the point stands in for the patch:
            // its solid angle is held under one steradian or so.
            let omega = seen / r2.max(norm(e.area));
            let luma = 0.2126 * e.radiance[0] + 0.7152 * e.radiance[1] + 0.0722 * e.radiance[2];
            if luma * omega < EMITTER_MIN || scene.occluders.nearest(p, dir).is_some_and(|h| h.distance < r - 2.0 * LIFT) {
                continue;
            }
            out.emissive.add(dir, e.radiance, omega);
        }
    }
    out
}

/// The volume of a loaded level: the look of each of `shaders` (the world's
/// material slots, [`super::materials::looks`]) and the level's baked
/// `lights` ([`crate::cluster_light::ClusterSet::lights`]) traced from
/// `to_sun`, off the load where `background` ([`GiVolume::start`]). `None`
/// for a world with no structure triangle or no interior cluster
/// (`interiors`: [`crate::cluster_light::ClusterSet::interiors`]).
pub fn for_level<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    world: &World,
    shaders: &[TagId],
    interiors: Vec<(u32, [f32; 6])>,
    lights: Vec<PlacedLight>,
    to_sun: [f32; 3],
    background: bool,
) -> Option<GiVolume> {
    let looks = super::materials::looks(map, files, shaders);
    if background {
        return GiVolume::start(world, interiors, looks, lights, to_sun);
    }
    let volume = GiVolume::build(world, interiors, looks, lights, to_sun)?;
    logging::debug!(
        target: "native_world",
        "Dynamic's probe volume: {} probes in {} cluster grids ({} inside solid or untraced), baked in {:.2} s",
        volume.layout.total,
        volume.layout.boxes.len(),
        volume.inside,
        volume.seconds
    );
    Some(volume)
}

/// `f` of each of `0..n`, in order, on up to `threads` threads (at most 8)
/// below the game's own: no frame waits for a probe.
fn par_map<T: Send, F: Fn(usize) -> T + Sync>(n: usize, threads: usize, f: F) -> Vec<T> {
    let threads = threads.clamp(1, 8);
    let chunk = n.div_ceil(threads).max(1);
    // One thread is the caller's: the browser has no other, and std's
    // spawn panics there (docs/apps/web-runtime/wasm32-port.md).
    if threads == 1 || cfg!(target_arch = "wasm32") {
        return (0..n).map(f).collect();
    }
    std::thread::scope(|s| {
        let f = &f;
        let part = |from: usize| move || (from..(from + chunk).min(n)).map(f).collect::<Vec<T>>();
        let handles: std::io::Result<Vec<_>> = (0..n).step_by(chunk).map(|from| background::spawn_scoped(s, "gi-bake part", part(from))).collect();
        let Ok(handles) = handles else {
            return (0..n).map(f).collect();
        };
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

/// Probes inside solid take the mean of their valid neighbours (a few
/// passes outward), so a sample just off a wall never reads black.
fn fill_inside(grid: &Grid, probes: &mut [Probe]) {
    let [dx, dy, dz] = grid.dims;
    let mut ok: Vec<bool> = probes.iter().map(|p| p.valid).collect();
    for _ in 0..FILL_PASSES {
        let snapshot = ok.clone();
        let mut changed = false;
        for z in 0..dz {
            for y in 0..dy {
                for x in 0..dx {
                    let i = grid.index(x, y, z);
                    if snapshot[i] {
                        continue;
                    }
                    let mut near = Vec::with_capacity(6);
                    for (ox, oy, oz) in [(-1i64, 0i64, 0i64), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)] {
                        let (nx, ny, nz) = (x as i64 + ox, y as i64 + oy, z as i64 + oz);
                        if nx < 0 || ny < 0 || nz < 0 || nx >= dx as i64 || ny >= dy as i64 || nz >= dz as i64 {
                            continue;
                        }
                        let j = grid.index(nx as usize, ny as usize, nz as usize);
                        if snapshot[j] {
                            near.push(j);
                        }
                    }
                    if near.is_empty() {
                        continue;
                    }
                    let k = 1.0 / near.len() as f32;
                    let mut mean = Probe::default();
                    for &j in &near {
                        let p = probes[j];
                        mean.sky = std::array::from_fn(|c| mean.sky[c] + p.sky[c] * k);
                        mean.sun = mean.sun.plus(&p.sun.weighted(k));
                        mean.emissive = mean.emissive.plus(&p.emissive.weighted(k));
                    }
                    probes[i] = Probe { valid: false, ..mean };
                    ok[i] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
}

/// Which probes a surface's sample can reach: those within one cell of a
/// triangle's box. A drawn pixel lies on a surface and reads the eight
/// probes around it, so a probe out in the open air is never read; it is
/// not traced, and takes its neighbours' mean ([`fill_inside`]).
pub fn near_surfaces(scene: &Scene, grid: &Grid) -> Vec<bool> {
    let mut near = vec![false; grid.count()];
    let cell = |v: f32, k: usize, up: bool| -> usize {
        let c = (v - grid.origin[k]) / grid.spacing;
        let c = if up { c.ceil() + 1.0 } else { c.floor() - 1.0 };
        (c.max(0.0) as usize).min(grid.dims[k] - 1)
    };
    for t in scene.occluders.triangles() {
        let tlo: [f32; 3] = std::array::from_fn(|k| t[0][k].min(t[1][k]).min(t[2][k]));
        let thi: [f32; 3] = std::array::from_fn(|k| t[0][k].max(t[1][k]).max(t[2][k]));
        // A triangle clear of the grid marks nothing (the cells clamp).
        if (0..3).any(|k| thi[k] < grid.origin[k] - grid.spacing || tlo[k] > grid.origin[k] + (grid.dims[k] as f32 + 1.0) * grid.spacing) {
            continue;
        }
        let lo: [usize; 3] = std::array::from_fn(|k| cell(tlo[k], k, false));
        let hi: [usize; 3] = std::array::from_fn(|k| cell(thi[k], k, true));
        for z in lo[2]..=hi[2] {
            for y in lo[1]..=hi[1] {
                for x in lo[0]..=hi[0] {
                    near[grid.index(x, y, z)] = true;
                }
            }
        }
    }
    near
}

/// The probes of `grid` traced in `scene`, on up to `threads` threads
/// (at most 8). With `want.sun` alone only the sun term is computed.
pub fn bake_grid(scene: &Scene, grid: &Grid, sun: [f32; 3], want: Want, threads: usize) -> Vec<Probe> {
    let dirs = sphere_directions();
    let n = grid.count();
    let near = near_surfaces(scene, grid);
    let mut probes = par_map(n, threads, |i| {
        if near[i] { trace_probe(scene, grid.position(i), &dirs, sun, want) } else { Probe::default() }
    });
    probes.resize(n, Probe::default());
    fill_inside(grid, &mut probes);
    probes
}

/// Every cluster grid of `layout` traced, probes in the layout's order
/// ([`ClusterBox::first`]).
pub fn bake(scene: &Scene, layout: &Layout, sun: [f32; 3], want: Want, threads: usize) -> Vec<Probe> {
    let mut all = Vec::with_capacity(layout.total);
    for b in &layout.boxes {
        all.extend(bake_grid(scene, &b.grid, sun, want, threads));
    }
    all
}

/// The world's opaque structure triangles tagged by material slot, each
/// wound so its geometric normal agrees with its vertices' (so a back face
/// is told by its winding): the structure's and the placed instances'
/// (a base or a bridge is often a placement). Parts with no material are
/// left out.
pub fn world_triangles(world: &World) -> Vec<([[f32; 3]; 3], u32)> {
    let mut out = Vec::new();
    for d in &world.draws {
        push_part(world, d.owner, d.material, d.first_index, d.index_count, &mut out);
    }
    out
}

/// The world's transparent structure triangles whose material glows in
/// `looks` with an explicit lightmap emission strength (tagged and wound as
/// [`world_triangles`]'): the bake's emitter input. A lamp drawn as an
/// additive strip (Halo 1's lamps are `sotr`s with radiosity power) emits
/// into the probes as an opaque glowing wall does. Other transparents
/// (glass, water, decals, a glow with no strength) are left out, so they
/// neither block nor light.
pub fn glowing_transparents(world: &World, looks: &[MaterialLook]) -> Vec<([[f32; 3]; 3], u32)> {
    let glows = |m: u16| looks.get(usize::from(m)).is_some_and(|l| l.bake_power > 0.0 && l.emission.iter().any(|&e| e > 0.0));
    let mut out = Vec::new();
    for d in world.transparents.iter().filter(|d| glows(d.material)) {
        push_part(world, d.owner, d.material, d.first_index, d.index_count, &mut out);
    }
    out
}

/// The structure's and placed instances' triangles of one part, each wound
/// so its geometric normal agrees with its vertices'. A part with no
/// material is left out.
fn push_part(world: &World, owner: Owner, material: u16, first: u32, count: u32, out: &mut Vec<([[f32; 3]; 3], u32)>) {
    if !matches!(owner, Owner::Cluster(_) | Owner::Instance(_)) || material == u16::MAX {
        return;
    }
    let first = first as usize;
    let Some(idx) = world.indices.get(first..first + count as usize) else { return };
    for t in idx.chunks_exact(3) {
        let Some(v) = t.iter().map(|&i| world.vertices.get(i as usize)).collect::<Option<Vec<_>>>() else { continue };
        let mut tri = [v[0].position, v[1].position, v[2].position];
        let vn: [f32; 3] = std::array::from_fn(|k| v[0].normal[k] + v[1].normal[k] + v[2].normal[k]);
        let e1: [f32; 3] = std::array::from_fn(|k| tri[1][k] - tri[0][k]);
        let e2: [f32; 3] = std::array::from_fn(|k| tri[2][k] - tri[0][k]);
        let n = super::sky_view::cross(e1, e2);
        if dot(n, vn) < 0.0 {
            tri.swap(1, 2);
        }
        out.push((tri, u32::from(material)));
    }
}

/// What the probes trace: [`world_triangles`] and the
/// [`glowing_transparents`].
fn traced_triangles(world: &World, looks: &[MaterialLook]) -> Vec<([[f32; 3]; 3], u32)> {
    let mut tris = world_triangles(world);
    tris.extend(glowing_transparents(world, looks));
    tris
}

/// The box around `tris`, `None` when there are none.
pub fn bounds_of(tris: &[([[f32; 3]; 3], u32)]) -> Option<([f32; 3], [f32; 3])> {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for (t, _) in tris {
        for v in t {
            for k in 0..3 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k]);
            }
        }
    }
    (lo.iter().chain(&hi).all(|v| v.is_finite())).then_some((lo, hi))
}

/// The unit direction towards the sun, or up for a degenerate one.
pub fn unit(d: [f32; 3]) -> [f32; 3] {
    let l = norm(d);
    if l > 1e-6 && l.is_finite() { d.map(|v| v / l) } else { [0.0, 0.0, 1.0] }
}

/// Where the load's whole bake stands ([`GiVolume::start`]).
enum Full {
    /// No Dynamic frame has wanted it yet.
    Unasked,
    /// On its own thread, which sends the probes.
    Baking(mpsc::Receiver<Vec<Probe>>),
    /// Taken, or it could not run.
    Settled,
}

struct State {
    probes: Vec<Probe>,
    /// The unit direction towards the sun the sun term was last baked for.
    sun: [f32; 3],
    job: Option<mpsc::Receiver<(Vec<Probe>, [f32; 3])>>,
    full: Full,
    /// The probes hold a whole bake: until then the stage keeps the
    /// clusters' hemisphere.
    ready: bool,
    generation: u64,
    uploaded: u64,
}

/// A level's probe volume, baked at load.
pub struct GiVolume {
    /// The cluster grids and the atlas they pack into.
    pub layout: Layout,
    /// How long the load's bake took, seconds.
    pub seconds: f32,
    /// How many probes were inside solid.
    pub inside: usize,
    scene: Arc<Scene>,
    state: Mutex<State>,
}

impl std::fmt::Debug for GiVolume {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GiVolume").field("boxes", &self.layout.boxes.len()).field("probes", &self.layout.total).field("seconds", &self.seconds).field("inside", &self.inside).finish()
    }
}

impl GiVolume {
    /// A volume over `world`'s structure with a grid in each of `interiors`
    /// (cluster index and bounds): the materials' `looks` by slot, the placed
    /// `lights` (any; the baked ones count), `sun` the direction towards the
    /// sun. `None` for a world with no triangle or no grid.
    pub fn build(world: &World, interiors: Vec<(u32, [f32; 6])>, looks: Vec<MaterialLook>, lights: Vec<PlacedLight>, sun: [f32; 3]) -> Option<Self> {
        Self::from_triangles(traced_triangles(world, &looks), interiors, looks, lights, sun)
    }

    /// [`Self::build`] over triangles.
    pub fn from_triangles(
        tris: Vec<([[f32; 3]; 3], u32)>,
        interiors: Vec<(u32, [f32; 6])>,
        looks: Vec<MaterialLook>,
        lights: Vec<PlacedLight>,
        sun: [f32; 3],
    ) -> Option<Self> {
        let started = timeline::host_clock::Instant::now();
        let layout = Layout::plan(&interiors);
        if tris.is_empty() || layout.boxes.is_empty() {
            return None;
        }
        let scene = Arc::new(Scene::new(tris, looks, lights));
        let sun = unit(sun);
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        let probes = bake(&scene, &layout, sun, Want { statics: true, sun: true }, threads);
        let inside = probes.iter().filter(|p| !p.valid).count();
        Some(Self {
            layout,
            seconds: started.elapsed().as_secs_f32(),
            inside,
            scene,
            state: Mutex::new(State { probes, sun, job: None, full: Full::Settled, ready: true, generation: 1, uploaded: 0 }),
        })
    }

    /// [`Self::build`] without baking: the volume comes back at once with no
    /// light in it. The first [`Self::poll`], which only a Dynamic frame
    /// makes, starts the bake on its own thread, below the game's and on
    /// [`background::workers`]; a later one takes it when it lands and
    /// [`Self::ready`] turns true. A level never drawn under Dynamic bakes
    /// nothing. `None` in the browser, which has no thread for it.
    pub fn start(world: &World, interiors: Vec<(u32, [f32; 6])>, looks: Vec<MaterialLook>, lights: Vec<PlacedLight>, sun: [f32; 3]) -> Option<Self> {
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        Self::unbaked(traced_triangles(world, &looks), interiors, looks, lights, sun)
    }

    /// [`Self::start`] over triangles.
    fn unbaked(tris: Vec<([[f32; 3]; 3], u32)>, interiors: Vec<(u32, [f32; 6])>, looks: Vec<MaterialLook>, lights: Vec<PlacedLight>, sun: [f32; 3]) -> Option<Self> {
        let layout = Layout::plan(&interiors);
        if tris.is_empty() || layout.boxes.is_empty() {
            return None;
        }
        Some(Self {
            state: Mutex::new(State {
                probes: vec![Probe::default(); layout.total],
                sun: unit(sun),
                job: None,
                full: Full::Unasked,
                ready: false,
                generation: 0,
                uploaded: 0,
            }),
            layout,
            seconds: 0.0,
            inside: 0,
            scene: Arc::new(Scene::new(tris, looks, lights)),
        })
    }

    /// The whole bake for the unit direction `sun`, on its own thread.
    fn bake_all(&self, sun: [f32; 3]) -> Full {
        let (tx, rx) = mpsc::channel();
        let (scene, layout) = (Arc::clone(&self.scene), self.layout.clone());
        let spawned = std::thread::Builder::new().name("gi-bake".into()).spawn(move || {
            background::lower_current();
            let started = timeline::host_clock::Instant::now();
            let probes = bake(&scene, &layout, sun, Want { statics: true, sun: true }, background::workers());
            logging::debug!(
                target: "native_world",
                "Dynamic's probe volume: {} probes in {} cluster grids ({} inside solid or untraced), baked in {:.2} s off the load",
                layout.total,
                layout.boxes.len(),
                probes.iter().filter(|p| !p.valid).count(),
                started.elapsed().as_secs_f32()
            );
            let _ = tx.send(probes);
        });
        if spawned.is_ok() { Full::Baking(rx) } else { Full::Settled }
    }

    /// The probes hold a whole bake ([`Self::start`]'s has landed).
    pub fn ready(&self) -> bool {
        self.lock().ready
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A copy of the probes as they stand.
    pub fn probes(&self) -> Vec<Probe> {
        self.lock().probes.clone()
    }

    /// The unit direction towards the sun the sun term is baked for.
    pub fn baked_sun(&self) -> [f32; 3] {
        self.lock().sun
    }

    /// The texture's bytes as they stand (RGBA16F, [`Layout::texture_size`]),
    /// marked uploaded.
    pub fn take_texture(&self) -> Vec<u8> {
        let mut s = self.lock();
        s.uploaded = s.generation;
        pack(&self.layout, &s.probes)
    }

    /// The per-frame step for `to_sun`, the live direction towards the sun:
    /// starts the whole bake the first time ([`Self::start`]), takes a finished background bake of the sun term, starts one when the
    /// sun is more than three degrees from the baked one, and returns the
    /// texture's bytes when they changed since the last
    /// [`Self::take_texture`] or poll.
    pub fn poll(&self, to_sun: [f32; 3]) -> Option<Vec<u8>> {
        let to_sun = unit(to_sun);
        let mut guard = self.lock();
        let s = &mut *guard;
        match &s.full {
            Full::Unasked => {
                s.sun = to_sun;
                s.full = self.bake_all(to_sun);
                return None;
            }
            Full::Baking(rx) => match rx.try_recv() {
                Ok(probes) => {
                    s.probes = probes;
                    s.ready = true;
                    s.full = Full::Settled;
                    s.generation += 1;
                }
                Err(mpsc::TryRecvError::Disconnected) => s.full = Full::Settled,
                Err(mpsc::TryRecvError::Empty) => return None,
            },
            Full::Settled => {}
        }
        match s.job.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok((sun_probes, sun))) => {
                for (p, n) in s.probes.iter_mut().zip(sun_probes) {
                    p.sun = n.sun;
                }
                s.sun = sun;
                s.job = None;
                s.generation += 1;
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => s.job = None,
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
        }
        if s.job.is_none() && dot(to_sun, s.sun) < SUN_MOVED_COS {
            let (tx, rx) = mpsc::channel();
            let scene = Arc::clone(&self.scene);
            let layout = self.layout.clone();
            // The old sun stands until the new one arrives; a failed spawn
            // leaves it standing.
            let spawned = std::thread::Builder::new().name("gi-sun-bounce".into()).spawn(move || {
                background::lower_current();
                let probes = bake(&scene, &layout, to_sun, Want { statics: false, sun: true }, 2);
                let _ = tx.send((probes, to_sun));
            });
            if spawned.is_ok() {
                s.job = Some(rx);
            }
        }
        if s.uploaded == s.generation {
            return None;
        }
        s.uploaded = s.generation;
        Some(pack(&self.layout, &s.probes))
    }

    /// The light a surface of cluster `cluster` at `p` of unit normal `n`
    /// takes from the volume, the CPU twin of the stage's read: the sample
    /// point is lifted half a cell along `n`, and the probes around it in the
    /// cluster's grid are blended trilinearly. `sky` is the open sky's
    /// colour, `sun` the sun's colour times its strength, `bounce` and
    /// `emissive` the gains on those terms. `None` for a cluster with no grid.
    #[allow(clippy::too_many_arguments)]
    pub fn irradiance(&self, cluster: u32, p: [f32; 3], n: [f32; 3], sky: [f32; 3], sun: [f32; 3], bounce: f32, emissive: f32) -> Option<[f32; 3]> {
        let b = self.layout.box_of(cluster)?;
        let s = self.lock();
        let probes = s.probes.get(b.first..b.first + b.grid.count())?;
        Some(irradiance_at(&b.grid, probes, p, n, sky, sun, bounce, emissive))
    }

    /// The probes of cluster `cluster`'s grid as they stand.
    pub fn cluster_probes(&self, cluster: u32) -> Option<(Grid, Vec<Probe>)> {
        let b = self.layout.box_of(cluster)?;
        let s = self.lock();
        Some((b.grid, s.probes.get(b.first..b.first + b.grid.count())?.to_vec()))
    }
}

/// [`GiVolume::irradiance`] over explicit probes.
#[allow(clippy::too_many_arguments)]
pub fn irradiance_at(
    grid: &Grid,
    probes: &[Probe],
    p: [f32; 3],
    n: [f32; 3],
    sky: [f32; 3],
    sun: [f32; 3],
    bounce: f32,
    emissive: f32,
) -> [f32; 3] {
    let g: [f32; 3] = std::array::from_fn(|k| {
        let v = (p[k] + n[k] * 0.5 * grid.spacing - grid.origin[k]) / grid.spacing;
        v.clamp(0.0, (grid.dims[k] - 1) as f32)
    });
    let base: [usize; 3] = std::array::from_fn(|k| (g[k].floor() as usize).min(grid.dims[k] - 1));
    let t: [f32; 3] = std::array::from_fn(|k| g[k] - base[k] as f32);
    let mut out = [0.0f32; 3];
    for corner in 0..8usize {
        let (cx, cy, cz) = (corner & 1, (corner >> 1) & 1, (corner >> 2) & 1);
        let w = (if cx == 1 { t[0] } else { 1.0 - t[0] }) * (if cy == 1 { t[1] } else { 1.0 - t[1] }) * (if cz == 1 { t[2] } else { 1.0 - t[2] });
        if w <= 0.0 {
            continue;
        }
        let at = grid.index((base[0] + cx).min(grid.dims[0] - 1), (base[1] + cy).min(grid.dims[1] - 1), (base[2] + cz).min(grid.dims[2] - 1));
        let Some(probe) = probes.get(at) else { continue };
        let vis = lit_scalar(probe.sky, n);
        let b = probe.sun.lit(n);
        let e = probe.emissive.lit(n);
        for k in 0..3 {
            out[k] += w * (vis * sky[k] + bounce * b[k] * sun[k] + emissive * e[k]);
        }
    }
    out
}

/// A float as IEEE half bits (round towards zero; overflow clamps to the
/// largest finite value; NaN stays NaN).
pub fn f16_bits(v: f32) -> u16 {
    let b = v.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32;
    let man = b & 0x7f_ffff;
    if exp == 0xff {
        return sign | 0x7c00 | if man != 0 { 0x200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 31 {
        return sign | 0x7bff;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        return sign | (((man | 0x80_0000) >> (14 - e) as u32) as u16);
    }
    sign | ((e as u16) << 10) | ((man >> 13) as u16)
}

/// The probes as the atlas texture's bytes: slot `k` of probe `(x, y, z)` of
/// a grid is the texel [`Layout::texel`]; slot 0 holds the sky's L1, slots 1
/// to 4 the sun bounce's coefficients (RGB), slots 5 to 8 the emissive's.
pub fn pack(layout: &Layout, probes: &[Probe]) -> Vec<u8> {
    let [w, h, d] = layout.texture_size();
    let mut out = vec![0u8; w * h * d * 8];
    let mut put = |t: [usize; 3], v: [f32; 4]| {
        let at = ((t[2] * h + t[1]) * w + t[0]) * 8;
        for (i, c) in v.iter().enumerate() {
            out[at + 2 * i..at + 2 * i + 2].copy_from_slice(&f16_bits(*c).to_le_bytes());
        }
    };
    for b in &layout.boxes {
        let [dx, dy, dz] = b.grid.dims;
        for z in 0..dz {
            for y in 0..dy {
                for x in 0..dx {
                    let Some(p) = probes.get(b.first + b.grid.index(x, y, z)) else { continue };
                    put(layout.texel(b, 0, x, y, z), p.sky);
                    for i in 0..4 {
                        put(layout.texel(b, 1 + i, x, y, z), [p.sun.0[i][0], p.sun.0[i][1], p.sun.0[i][2], 0.0]);
                        put(layout.texel(b, 5 + i, x, y, z), [p.emissive.0[i][0], p.emissive.0[i][1], p.emissive.0[i][2], 0.0]);
                    }
                }
            }
        }
    }
    out
}

/// The texture group's two bindings (the volume and its sampler), after
/// `DYNAMIC_LIGHT_BINDINGS`' (`shaders::psh::DYNAMIC_GI_BINDINGS`).
pub use shaders::psh::DYNAMIC_GI_BINDINGS as BINDINGS;

/// The volume on the GPU: one RGBA16F 3D texture and a linear clamp
/// sampler.
#[derive(Debug)]
pub struct GiGpu {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    size: [u32; 3],
}

impl GiGpu {
    /// The layout entries (fragment): the 3D texture and its sampler.
    pub fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 2] {
        let [tex, smp] = BINDINGS;
        [
            wgpu::BindGroupLayoutEntry {
                binding: tex,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D3,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: smp,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ]
    }

    /// The group entries for these bindings.
    pub fn entries(&self) -> [wgpu::BindGroupEntry<'_>; 2] {
        let [tex, smp] = BINDINGS;
        [
            wgpu::BindGroupEntry { binding: tex, resource: wgpu::BindingResource::TextureView(&self.view) },
            wgpu::BindGroupEntry { binding: smp, resource: wgpu::BindingResource::Sampler(&self.sampler) },
        ]
    }

    /// A texture of `size` texels ([`Layout::texture_size`]), zero until
    /// written (a new texture reads as zero).
    pub fn new(device: &wgpu::Device, size: [usize; 3]) -> Self {
        let size = size.map(|v| v.max(1) as u32);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dynamic probe volume"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: size[2] },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("dynamic probe volume"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self { texture, view, sampler, size }
    }

    /// The texture of `volume`, filled.
    pub fn of(device: &wgpu::Device, queue: &wgpu::Queue, volume: &GiVolume) -> Self {
        let this = Self::new(device, volume.layout.texture_size());
        this.write(queue, &volume.take_texture());
        this
    }

    /// Writes the whole texture (`bytes` as [`pack`] gives them).
    pub fn write(&self, queue: &wgpu::Queue, bytes: &[u8]) {
        let [w, h, d] = self.size;
        if bytes.len() != (w * h * d) as usize * 8 {
            return;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 8), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: d },
        );
    }

    /// The texture's size in texels.
    pub fn size(&self) -> [u32; 3] {
        self.size
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(z: f32, half: f32, up: bool) -> Vec<([[f32; 3]; 3], u32)> {
        let a = [[-half, -half, z], [half, -half, z], [half, half, z]];
        let b = [[-half, -half, z], [half, half, z], [-half, half, z]];
        // Wound up (+z normal) or down.
        if up {
            vec![(a, 0), (b, 0)]
        } else {
            vec![([a[0], a[2], a[1]], 0), ([b[0], b[2], b[1]], 0)]
        }
    }

    fn scene(tris: Vec<([[f32; 3]; 3], u32)>, looks: Vec<MaterialLook>, lights: Vec<PlacedLight>) -> Scene {
        Scene::new(tris, looks, lights)
    }

    const WANT: Want = Want { statics: true, sun: true };

    #[test]
    fn the_spherical_harmonic_gives_uniform_light_back_and_a_hemisphere_its_own() {
        let dirs = sphere_directions();
        let w = 4.0 * std::f32::consts::PI / RAYS as f32;
        let mut uniform = Sh::default();
        for d in &dirs {
            uniform.add(*d, [1.0, 0.5, 0.25], w);
        }
        for n in [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]] {
            let l = uniform.lit(n);
            assert!((l[0] - 1.0).abs() < 0.03 && (l[1] - 0.5).abs() < 0.02 && (l[2] - 0.25).abs() < 0.01, "{n:?}: {l:?}");
        }
        // Light from the upper hemisphere only: the roof faces take it all,
        // the floor none, a wall half.
        let mut half = Sh::default();
        for d in dirs.iter().filter(|d| d[2] > 0.0) {
            half.add(*d, [1.0; 3], w);
        }
        let (up, down, side) = (half.lit([0.0, 0.0, 1.0])[0], half.lit([0.0, 0.0, -1.0])[0], half.lit([1.0, 0.0, 0.0])[0]);
        assert!((up - 1.0).abs() < 0.08, "{up}");
        assert!(down < 0.08, "{down}");
        assert!((side - 0.5).abs() < 0.08, "{side}");
    }

    #[test]
    fn the_grid_fits_the_cap_and_the_spacing() {
        let small = Grid::fit([0.0; 3], [15.0, 9.0, 6.0]);
        assert_eq!(small.spacing, SPACING);
        assert_eq!(small.dims, [11, 7, 5]);
        assert_eq!(small.position(small.index(2, 3, 1)), [3.0, 4.5, 1.5]);
        let big = Grid::fit([0.0; 3], [800.0, 600.0, 200.0]);
        assert!(big.count() <= MAX_PROBES && big.dims.iter().all(|&d| d <= MAX_AXIS), "{big:?}");
        assert!(big.spacing > SPACING);
        assert_eq!(Grid::fit([1.0; 3], [1.0; 3]).dims, [1, 1, 1], "a point is one probe");
        assert_eq!(small.texture_size(), [11 * SLOTS, 7, 5]);
    }

    #[test]
    fn a_probe_inside_solid_is_told_by_its_back_faces() {
        // A slab: a floor facing down at z = 0 and a ceiling facing up at
        // z = 1 (a plate seen from outside both faces).
        let mut tris = quad(0.0, 50.0, false);
        tris.extend(quad(1.0, 50.0, true));
        let s = scene(tris, vec![], vec![]);
        let dirs = sphere_directions();
        let inside = trace_probe(&s, [0.0, 0.0, 0.5], &dirs, [0.0, 0.0, 1.0], WANT);
        assert!(!inside.valid, "between a plate's two faces, every ray meets a back face");
        let above = trace_probe(&s, [0.0, 0.0, 3.0], &dirs, [0.0, 0.0, 1.0], WANT);
        assert!(above.valid, "above the plate it sees the front of the top face and the sky");
        let below = trace_probe(&s, [0.0, 0.0, -2.0], &dirs, [0.0, 0.0, 1.0], WANT);
        assert!(below.valid, "below it sees the front of the bottom face");
    }

    #[test]
    fn open_sky_gives_flat_irradiance_and_a_roof_shades_it() {
        let open = scene(quad(-100.0, 1.0, true), vec![], vec![]);
        let dirs = sphere_directions();
        let p = trace_probe(&open, [0.0, 0.0, 50.0], &dirs, [0.0, 0.0, 1.0], WANT);
        // A probe over nothing sees the sky on every side: the same light on
        // an up, a side and a down face.
        let l: Vec<f32> = [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]].iter().map(|n| lit_scalar(p.sky, *n)).collect();
        assert!(l.iter().all(|v| (v - 1.0).abs() < 0.05), "uniform sky is flat: {l:?}");
        let roofed = scene(quad(3.0, 100.0, false), vec![], vec![]);
        let q = trace_probe(&roofed, [0.0, 0.0, 0.0], &dirs, [0.0, 0.0, 1.0], WANT);
        assert!(lit_scalar(q.sky, [0.0, 0.0, 1.0]) < 0.1, "a wide roof shuts the sky off");
        assert!(lit_scalar(q.sky, [0.0, 0.0, -1.0]) > 0.8, "and leaves the open side");
    }

    #[test]
    fn only_probes_beside_a_surface_are_traced() {
        let s = scene(vec![([[4.6, 4.6, 4.6], [5.4, 4.6, 4.6], [4.6, 5.4, 4.6]], 0)], vec![], vec![]);
        let grid = Grid { origin: [0.0; 3], spacing: 1.0, dims: [10, 10, 10] };
        let near = near_surfaces(&s, &grid);
        assert!(near[grid.index(5, 5, 5)] && near[grid.index(4, 4, 4)] && near[grid.index(3, 3, 3)]);
        assert!(!near[grid.index(0, 0, 0)] && !near[grid.index(9, 9, 9)] && !near[grid.index(5, 5, 8)]);
        assert!(near.iter().filter(|&&b| b).count() <= 100, "a few cells round the triangle");
    }

    #[test]
    fn a_lit_wall_on_one_side_gives_a_gradient_across_the_room() {
        // A floor at z = 0 facing up and a wall at x = 10 facing -x, both
        // under a sun from -x, high: the wall is lit.
        let mut tris = quad(0.0, 40.0, true);
        // cross((0,0,20),(0,80,20)) = (-1600, 0, 0): faces -x.
        tris.push(([[10.0, -40.0, 0.0], [10.0, -40.0, 20.0], [10.0, 40.0, 20.0]], 0));
        tris.push(([[10.0, -40.0, 0.0], [10.0, 40.0, 20.0], [10.0, 40.0, 0.0]], 0));
        let looks = vec![MaterialLook { albedo: [0.8; 3], ..Default::default() }];
        let s = scene(tris, looks, vec![]);
        let dirs = sphere_directions();
        let sun = unit([-0.6, 0.0, 0.8]);
        let near = trace_probe(&s, [8.0, 0.0, 2.0], &dirs, sun, WANT);
        let far = trace_probe(&s, [-30.0, 0.0, 2.0], &dirs, sun, WANT);
        // Facing the wall, a probe beside it takes more of its bounce than
        // one across the room (both see the same lit floor below them).
        let (a, b) = (near.sun.lit([1.0, 0.0, 0.0])[0], far.sun.lit([1.0, 0.0, 0.0])[0]);
        assert!(a > 0.0 && a > 1.25 * b, "near {a}, far {b}");
        assert!(near.sun.lit([0.0, 0.0, -1.0])[0] > 0.0, "the lit floor lights a face turned to it");
    }

    #[test]
    fn an_emissive_surface_and_a_placed_light_light_the_probes_near_them() {
        // A floor and a wall at x = 6 facing -x that glows blue.
        let mut tris = quad(0.0, 40.0, true);
        tris.push(([[6.0, -40.0, 0.0], [6.0, -40.0, 20.0], [6.0, 40.0, 20.0]], 1));
        tris.push(([[6.0, -40.0, 0.0], [6.0, 40.0, 20.0], [6.0, 40.0, 0.0]], 1));
        let looks = vec![
            MaterialLook { albedo: [0.5; 3], ..Default::default() },
            MaterialLook { albedo: [0.5; 3], emission: [0.2, 0.4, 2.0], bake_power: 0.0 },
        ];
        let dirs = sphere_directions();
        let off = [0.0, 0.0, 1.0];
        let glow = scene(tris, looks.clone(), vec![]);
        let near = trace_probe(&glow, [4.0, 0.0, 2.0], &dirs, off, Want { statics: true, sun: false });
        let far = trace_probe(&glow, [-30.0, 0.0, 2.0], &dirs, off, Want { statics: true, sun: false });
        let toward_wall = [1.0, 0.0, 0.0];
        let e = near.emissive.lit(toward_wall);
        assert!(e[2] > e[0] * 5.0 && e[2] > 0.1, "the glowing wall's blue arrives from its side: {e:?}");
        assert!(e[2] > far.emissive.lit(toward_wall)[2], "and is stronger near it");
        // A lamp over a bare floor: the floor under it bounces its light up
        // into a probe near it, and a probe out of its reach gets none.
        let lamp = PlacedLight { id: 1, position: [-6.0, 0.0, 4.0], colour: [3.0, 3.0, 3.0], range: 12.0, bake_only: true };
        let lit = scene(quad(0.0, 40.0, true), looks, vec![lamp]);
        let by_lamp = trace_probe(&lit, [-6.0, 0.0, 2.0], &dirs, off, Want { statics: true, sun: false });
        assert!(by_lamp.emissive.lit([0.0, 0.0, -1.0])[0] > 0.0, "the floor under the lamp bounces its light");
        let away = trace_probe(&lit, [60.0, 0.0, 2.0], &dirs, off, Want { statics: true, sun: false });
        assert_eq!(away.emissive, Sh::default(), "out of the lamp's reach");
        // With the sun alone nothing of that is computed.
        let sun_only = trace_probe(&glow, [4.0, 0.0, 2.0], &dirs, off, Want { statics: false, sun: true });
        assert_eq!(sun_only.emissive, Sh::default());
        assert_eq!(sun_only.sky, [0.0; 4]);
    }

    /// A small, bright strip lamp (Hang 'Em High's: radiance near 24, a
    /// tenth of a unit wide) lights a row of probes in front of it falling
    /// off smoothly with distance, every probe some, none from a lucky ray
    /// alone; a wall between keeps it out, and a probe behind the strip
    /// gets nothing.
    #[test]
    fn a_small_bright_strip_lights_probes_smoothly_and_not_through_a_wall() {
        // A strip at x = 0 facing +x, 4 units long and 0.1 tall, on a floor.
        let mut tris = quad(0.0, 40.0, true);
        tris.push(([[0.0, -2.0, 1.0], [0.0, 2.0, 1.1], [0.0, -2.0, 1.1]], 1));
        tris.push(([[0.0, -2.0, 1.0], [0.0, 2.0, 1.0], [0.0, 2.0, 1.1]], 1));
        let looks = vec![
            MaterialLook { albedo: [0.5; 3], ..Default::default() },
            MaterialLook { albedo: [0.5; 3], emission: [15.6, 23.3, 24.5], bake_power: 50.0 },
        ];
        let s = scene(tris.clone(), looks.clone(), vec![]);
        assert!(s.emitters.len() >= 8, "the strip in patches along its length: {}", s.emitters.len());
        let dirs = sphere_directions();
        let off = [0.0, 0.0, 1.0];
        let lit = |s: &Scene, p: [f32; 3]| trace_probe(s, p, &dirs, off, Want { statics: true, sun: false }).emissive.lit([-1.0, 0.0, 0.0])[2];
        let row: Vec<f32> = (1..=12).map(|k| lit(&s, [0.4 * k as f32, 0.13 * k as f32, 1.0])).collect();
        assert!(row.iter().all(|&e| e > 0.0), "every probe in front is lit: {row:?}");
        assert!(row.windows(2).all(|w| w[1] < w[0]), "falling off with distance: {row:?}");
        // Neighbours differ by a smooth step, not a blotch.
        assert!(row.windows(2).all(|w| w[0] < 3.0 * w[1]), "{row:?}");
        assert_eq!(lit(&s, [-1.0, 0.0, 1.0]), 0.0, "behind the strip");
        // A wall 0.2 thick from x = 1 between the strip and the probes:
        // its near face towards -x, its far face towards +x.
        for (x, out) in [(1.0f32, false), (1.2, true)] {
            for t in [[[x, -40.0, 0.0], [x, 40.0, 20.0], [x, -40.0, 20.0]], [[x, -40.0, 0.0], [x, 40.0, 0.0], [x, 40.0, 20.0]]] {
                tris.push((if out { t } else { [t[0], t[2], t[1]] }, 0));
            }
        }
        let walled = scene(tris, looks, vec![]);
        assert_eq!(lit(&walled, [2.0, 0.0, 1.0]), 0.0, "the wall keeps it out");
        assert!(lit(&walled, [0.5, 0.0, 1.0]) > 0.0, "it still lights its side");
    }

    /// A lamp strip drawn as a transparent part (Halo 1's `sotr` lamps,
    /// glowing through their radiosity emission) is traced and lights the
    /// probes; a transparent that does not glow (glass) is not traced.
    #[test]
    fn a_glowing_transparent_strip_is_traced_and_plain_glass_is_not() {
        use crate::world::{Aabb, TransparentDraw, WorldVertex};
        let v = |x: f32, y: f32, z: f32| WorldVertex { position: [x, y, z], normal: [-1.0, 0.0, 0.0], ..Default::default() };
        let mut world = World::default();
        // Walls at x = 6, facing -x: a glowing strip (material 1), a pane of
        // glass (2) and a glow with no lightmap emission strength (3)
        // further along y.
        for (y, material) in [(0.0f32, 1u16), (30.0, 2), (60.0, 3)] {
            let base = world.vertices.len() as u32;
            world.vertices.extend([v(6.0, y - 2.0, 0.0), v(6.0, y - 2.0, 4.0), v(6.0, y + 2.0, 4.0)]);
            let first = world.indices.len() as u32;
            world.indices.extend([base, base + 1, base + 2]);
            world.transparents.push(TransparentDraw {
                owner: Owner::Cluster(0),
                part: 0,
                material,
                lightmap: None,
                first_index: first,
                index_count: 3,
                bounds: Aabb { min: [6.0, y - 2.0, 0.0], max: [6.0, y + 2.0, 4.0] },
                inputs: 0,
            });
        }
        let looks = vec![
            MaterialLook::default(),
            MaterialLook { albedo: [0.5; 3], emission: [0.6, 0.8, 0.9], bake_power: 50.0 },
            MaterialLook::default(),
            MaterialLook { albedo: [0.5; 3], emission: [1.0; 3], bake_power: 0.0 },
        ];
        let tris = glowing_transparents(&world, &looks);
        assert_eq!(tris.len(), 1, "the strip, not the glass nor the unpowered glow");
        assert_eq!(tris[0].1, 1);
        assert!(world_triangles(&world).is_empty(), "transparents are no opaque structure");
        let n = super::super::sky_view::cross(
            std::array::from_fn(|k| tris[0].0[1][k] - tris[0].0[0][k]),
            std::array::from_fn(|k| tris[0].0[2][k] - tris[0].0[0][k]),
        );
        assert!(n[0] < 0.0, "wound to face the room");
        let s = scene(traced_triangles(&world, &looks), looks, vec![]);
        let dirs = sphere_directions();
        let p = trace_probe(&s, [5.0, 0.0, 2.0], &dirs, [0.0, 0.0, 1.0], Want { statics: true, sun: false });
        assert!(p.emissive.lit([1.0, 0.0, 0.0])[2] > 0.0, "the strip lights a probe in front of it");
    }

    #[test]
    fn probes_inside_solid_take_their_neighbours_light() {
        let grid = Grid { origin: [0.0; 3], spacing: 1.0, dims: [3, 1, 1] };
        let lit = Probe { sky: [1.0, 0.0, 0.0, 0.0], valid: true, ..Default::default() };
        let mut probes = vec![lit, Probe::default(), lit];
        fill_inside(&grid, &mut probes);
        assert!(!probes[1].valid, "it stays marked inside");
        assert_eq!(probes[1].sky, [1.0, 0.0, 0.0, 0.0], "but holds the mean of the probes beside it");
    }

    #[test]
    fn a_volume_samples_trilinearly_with_the_normal_offset() {
        let grid = Grid { origin: [0.0; 3], spacing: 2.0, dims: [2, 1, 1] };
        let dark = Probe { valid: true, ..Default::default() };
        let mut bright = dark;
        // A uniform sky of visibility 1: the scalar L0 that lights any
        // normal 1 is 1 / Y0.
        bright.sky = [1.0 / Y0, 0.0, 0.0, 0.0];
        let probes = vec![dark, bright];
        let at = |x: f32| irradiance_at(&grid, &probes, [x, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0; 3], [0.0; 3], 1.0, 1.0)[0];
        assert!(at(0.0) < 1e-5, "on the dark probe");
        assert!((at(2.0) - 1.0).abs() < 1e-4, "on the bright one");
        assert!((at(1.0) - 0.5).abs() < 1e-4, "halfway, half");
        // A sky colour weights it; the gains weight the others.
        let blue = irradiance_at(&grid, &probes, [2.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.1, 0.2, 0.9], [0.0; 3], 1.0, 1.0);
        assert!((blue[2] - 0.9).abs() < 1e-4 && (blue[0] - 0.1).abs() < 1e-4);
    }

    #[test]
    fn half_floats_round_trip_the_values_the_texture_holds() {
        assert_eq!(f16_bits(0.0), 0);
        assert_eq!(f16_bits(1.0), 0x3c00);
        assert_eq!(f16_bits(-2.0), 0xc000);
        assert_eq!(f16_bits(0.5), 0x3800);
        assert_eq!(f16_bits(1.0e9), 0x7bff, "clamped to the largest finite half");
        assert_eq!(f16_bits(-1.0e9), 0xfbff);
        assert_eq!(f16_bits(1.0e-12), 0, "flushed");
        // A subnormal half: 2^-20 is 0x0010.
        assert_eq!(f16_bits(2.0f32.powi(-20)), 0x0010);
        assert_eq!(f16_bits(f32::NAN) & 0x7c00, 0x7c00);
    }

    #[test]
    fn the_texture_puts_each_term_in_its_own_slot() {
        let layout = Layout::from_grids(vec![(7, Grid { origin: [0.0; 3], spacing: 1.0, dims: [2, 1, 1] })]);
        let mut p = Probe { valid: true, ..Default::default() };
        p.sky = [1.0, 0.0, 0.0, 0.0];
        p.sun.0[2] = [2.0, 0.0, 0.0];
        p.emissive.0[3] = [0.0, 0.5, 0.0];
        let bytes = pack(&layout, &[p, Probe::default()]);
        let [w, h, d] = layout.texture_size();
        assert_eq!(bytes.len(), w * h * d * 8);
        let half = |x: usize, c: usize| u16::from_le_bytes([bytes[x * 8 + 2 * c], bytes[x * 8 + 2 * c + 1]]);
        assert_eq!(half(0, 0), 0x3c00, "slot 0, probe 0: the sky");
        assert_eq!(half(2 * 3, 0), 0x4000, "slot 3: the sun bounce's third coefficient (x is slot * 2 + probe)");
        assert_eq!(half(2 * 8, 1), 0x3800, "slot 8: the emissive's fourth");
        assert_eq!(half(1, 0), 0, "probe 1 is empty");
    }

    #[test]
    fn each_clusters_grid_is_laid_over_its_bounds_and_capped() {
        // A room 8 by 6 by 3 units: bounds grown a unit each way, 0.4 apart.
        let room = (3u32, [0.0, 8.0, 0.0, 6.0, 0.0, 3.0]);
        let layout = Layout::plan(&[room]);
        let b = layout.boxes[0];
        assert_eq!(b.cluster, 3);
        assert_eq!(b.grid.spacing, CLUSTER_SPACING);
        assert_eq!(b.grid.origin, [-1.0, -1.0, -1.0]);
        assert_eq!(b.grid.dims, [macro_dim(10.0), macro_dim(8.0), macro_dim(5.0)]);
        // A hall too long for 40 probes at 0.4 has its own spacing widened.
        let hall = Layout::plan(&[(0, [0.0, 40.0, 0.0, 4.0, 0.0, 3.0])]);
        let g = hall.boxes[0].grid;
        assert!(g.dims.iter().all(|&d| d <= CLUSTER_AXIS), "{:?}", g.dims);
        // Many rooms over the level's cap widen the spacing of all of them.
        let many: Vec<(u32, [f32; 6])> = (0..40).map(|i| (i, [0.0, 12.0, 0.0, 12.0, 0.0, 6.0])).collect();
        let layout = Layout::plan(&many);
        assert!(layout.total <= LEVEL_PROBES, "{}", layout.total);
        assert!(layout.boxes.iter().all(|b| b.grid.spacing > CLUSTER_SPACING));
        assert!(layout.boxes.windows(2).all(|w| w[0].grid.spacing == w[1].grid.spacing), "level-wide");
        assert_eq!(Layout::plan(&[(1, [f32::NAN, 1.0, 0.0, 1.0, 0.0, 1.0])]).boxes.len(), 0, "unusable bounds have no grid");
    }

    fn macro_dim(extent: f32) -> usize {
        (extent / CLUSTER_SPACING).ceil() as usize + 1
    }

    #[test]
    fn the_atlas_stacks_grids_and_a_probe_reads_back_at_its_texel() {
        let a = Grid { origin: [0.0; 3], spacing: 1.0, dims: [3, 2, 2] };
        let b = Grid { origin: [10.0; 3], spacing: 0.5, dims: [2, 4, 3] };
        let layout = Layout::from_grids(vec![(5, a), (9, b)]);
        assert_eq!(layout.atlas, [3, 4, 5], "widest, deepest, depths summed");
        assert_eq!((layout.boxes[1].z, layout.boxes[1].first), (2, 12));
        assert_eq!(layout.total, 12 + 24);
        // A probe of the second grid, written with a mark and found where the
        // stage's fetch lands.
        let mut probes = vec![Probe::default(); layout.total];
        let (x, y, z) = (1usize, 3usize, 2usize);
        let hit = &layout.boxes[1];
        probes[hit.first + hit.grid.index(x, y, z)].emissive.0[1] = [4.0, 0.0, 0.0];
        let bytes = pack(&layout, &probes);
        let [w, h, d] = layout.texture_size();
        let slot = 5 + 1;
        let t = layout.texel(hit, slot, x, y, z);
        let at = ((t[2] * h + t[1]) * w + t[0]) * 8;
        assert_eq!(u16::from_le_bytes([bytes[at], bytes[at + 1]]), 0x4400, "4.0 at the probe's texel");
        // The stage's coordinate for that probe's grid position is that texel's centre.
        let uvw = layout.uvw(hit, [x as f32, y as f32, z as f32], slot);
        let size = [w as f32, h as f32, d as f32];
        for k in 0..3 {
            assert!((uvw[k] * size[k] - 0.5 - t[k] as f32).abs() < 1e-4, "axis {k}: {uvw:?} vs {t:?}");
        }
        // Past the grid's edge the fetch stays inside the grid, never in the
        // grid beside it or the next slot.
        let past = layout.uvw(&layout.boxes[0], [-5.0, 9.0, 9.0], 0);
        assert!((past[0] * size[0] - 0.5).abs() < 1e-4, "x clamps to probe 0 of slot 0");
        assert!(past[2] * size[2] <= 2.0 - 0.5 + 1e-4, "z clamps inside the first grid's two slices");
        assert!(past[1] * size[1] <= 2.0, "y clamps to the grid's own rows");
        let rec = layout.records();
        assert_eq!(rec[1], (9, [[10.0, 10.0, 10.0, 0.5], [2.0, 4.0, 3.0, 2.0]]));
    }

    #[test]
    fn a_triangle_clear_of_a_grid_marks_none_of_its_cells() {
        let far = scene(vec![([[100.0, 0.0, 0.0], [101.0, 0.0, 0.0], [100.0, 1.0, 0.0]], 0)], vec![], vec![]);
        let grid = Grid { origin: [0.0; 3], spacing: 1.0, dims: [4, 4, 4] };
        assert!(near_surfaces(&far, &grid).iter().all(|&n| !n));
    }

    #[test]
    fn a_volume_bakes_when_a_frame_first_wants_it_and_for_that_sun() {
        let room = vec![(0, [-4.0, 4.0, -4.0, 4.0, 1.0, 3.0])];
        let looks = vec![MaterialLook { albedo: [0.5; 3], ..Default::default() }];
        let up = [0.0, 0.0, 1.0];
        // One that is its own unit to the last bit: a poll makes it one again.
        let low = unit([3.0, 0.0, 4.0]);
        let v = GiVolume::unbaked(quad(0.0, 20.0, true), room.clone(), looks.clone(), vec![], up).unwrap();
        assert!(matches!(v.lock().full, Full::Unasked), "nothing runs until a frame asks");
        assert!(!v.ready());
        assert!(v.poll(low).is_none(), "the first frame only starts it");
        let started = std::time::Instant::now();
        while !v.ready() {
            assert!(started.elapsed().as_secs() < 60, "the bake lands");
            std::thread::sleep(std::time::Duration::from_millis(2));
            v.poll(low);
        }
        assert_eq!(v.baked_sun(), low);
        let whole = GiVolume::from_triangles(quad(0.0, 20.0, true), room, looks, vec![], low).unwrap();
        assert_eq!(v.probes(), whole.probes(), "the same probes as a bake at once");
    }

    #[test]
    fn the_sun_bounce_follows_the_sun_without_a_reload() {
        // A lit floor under a sun straight up; the volume's sun term is
        // rebaked in the background once the sun is more than 3 degrees off.
        let tris = quad(0.0, 20.0, true);
        let looks = vec![MaterialLook { albedo: [0.5; 3], ..Default::default() }];
        let v = GiVolume::from_triangles(tris, vec![(0, [-4.0, 4.0, -4.0, 4.0, 1.0, 3.0])], looks, vec![], [0.0, 0.0, 1.0]).unwrap();
        assert!(v.poll([0.0, 0.0, 1.0]).is_some(), "the first poll hands the texture over");
        assert!(v.poll([0.0, 0.0, 1.0]).is_none(), "nothing changed: nothing to upload");
        let b = v.layout.boxes[0];
        let at = b.first + b.grid.index(5, 5, 4);
        let before = v.probes()[at].sun;
        // A grazing sun: the floor gets far less light.
        let low = unit([1.0, 0.0, 0.05]);
        let mut changed = None;
        for _ in 0..1000 {
            if let Some(bytes) = v.poll(low) {
                changed = Some(bytes);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(changed.is_some(), "the background bake lands");
        assert!(dot(v.baked_sun(), low) > 0.99);
        let after = v.probes()[at].sun;
        assert_ne!(before, after);
        assert!(after.lit([0.0, 0.0, -1.0])[0] < before.lit([0.0, 0.0, -1.0])[0], "a low sun lights the floor less");
    }
}
