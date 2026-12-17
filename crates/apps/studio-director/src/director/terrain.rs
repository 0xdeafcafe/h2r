//! The Director's terrain builder: a small spec in, live terrain patches
//! out (`director.terrain`; docs/apps/studio/director.md, "Terrain").
//!
//! One global height function (noise, then the features in order) is read
//! at every sample of every patch, so two cells that meet agree sample for
//! sample. Near the outer boundary of the cell set the height is eased to
//! the level's own ground, read with `world.ground`, so the place meets the
//! level with no lip. The patch wire is `world.patch.set`
//! (docs/extensions/agent/agent-api-edit.md, "Live terrain patches"; the
//! grid is docs/engine/sim-collision/terrain-patches.md). World units
//! throughout; heights are held in 1/512 wu.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use base64::{Engine, engine::general_purpose::STANDARD};
use forge_shapes::noise::fbm;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::obs::GameLink;

/// A patch is this many wu a side, 64 grid cells of 0.5 wu, 65 samples.
pub const SIZE: f32 = 32.0;
pub const CELLS: usize = 64;
pub const SAMPLES: usize = 65;
/// Height units in a world unit.
pub const Z_UNITS: f32 = 512.0;
/// The most patches one spec builds.
pub const MAX_CELLS: usize = 64;
/// The game keeps `[i, j]` within this.
const LATTICE: i32 = 3125;
/// The most patches the game takes in one `world.patch.set`.
const CHUNK: usize = 16;
/// The ground read the builder asks the game for, in samples.
const MAX_GROUND: usize = 262_144;
/// How far under the level's ground the outer edge sits.
const SINK: f32 = 0.25;
/// A grid cell steeper than this, in a group over 2 wu high, is a wall.
const WALL_DEG: f32 = 75.0;
/// The game's methods this module calls.
const EDIT_MAP: &str = "edit.map";
pub(super) const WORLD_GROUND: &str = "world.ground";
const PATCH_SET: &str = "world.patch.set";

/// What to build. Every field has a default but `cells`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Spec {
    pub seed: u32,
    /// A stamped template keeps its checked relief when moved. Raw terrain
    /// specs share the world origin so separately built neighbours agree.
    #[serde(skip)]
    pub(super) noise_origin: [f32; 2],
    /// Lattice cells `[i, j]`; cell `[i, j]` covers x `32i..32i+32`, y `32j..32j+32`.
    pub cells: Vec<[i32; 2]>,
    /// The height the noise rises and falls about, in wu.
    pub base: f32,
    pub relief: Relief,
    pub features: Vec<Feature>,
    /// Width in wu of the band at the outer boundary that meets the ground.
    pub blend: f32,
    pub materials: Materials,
    /// The most, in wu, the level's ground may differ from the shaped height
    /// for the blend band to meet it (0.5 to 20).
    pub join_limit: f32,
    /// Apply a build that has walls anyway.
    pub allow_walls: bool,
}

impl Default for Spec {
    fn default() -> Spec {
        Spec {
            seed: 0,
            noise_origin: [0.0; 2],
            cells: Vec::new(),
            base: 0.0,
            relief: Relief::default(),
            features: Vec::new(),
            blend: 6.0,
            materials: Materials::default(),
            join_limit: 3.0,
            allow_walls: false,
        }
    }
}

/// The noise: `amplitude * fbm(x / scale, y / scale)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Relief {
    pub amplitude: f32,
    pub scale: f32,
    pub octaves: u32,
    /// Ridged multifractal: `1 - |noise|` per octave sum, for rocky ground.
    pub ridged: bool,
    /// Domain warp, 0 to 1: the sample point moves by a second noise.
    pub warp: f32,
}

impl Default for Relief {
    fn default() -> Relief {
        Relief {
            amplitude: 3.0,
            scale: 40.0,
            octaves: 4,
            ridged: false,
            warp: 0.0,
        }
    }
}

/// The material names a patch weighs between: flat, steep, and optionally
/// road and peak.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Materials {
    pub flat: String,
    pub steep: String,
    /// A grid cell steeper than this many degrees takes `steep`.
    pub steep_deg: f32,
    /// Cells inside a road bed take this.
    pub road: Option<String>,
    /// Cells above `peak_z` (and not steep) take this.
    pub peak: Option<String>,
    pub peak_z: Option<f32>,
}

impl Default for Materials {
    fn default() -> Materials {
        Materials {
            flat: "dev".to_owned(),
            steep: "dev".to_owned(),
            steep_deg: 35.0,
            road: None,
            peak: None,
            peak_z: None,
        }
    }
}

/// A change to the height or the holes, applied in order after the noise.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Feature {
    /// A smooth bump; a negative `height` is a basin.
    Hill { at: [f32; 2], radius: f32, height: f32 },
    /// Flat at `z` inside `radius`, eased back over a quarter radius.
    Pad { at: [f32; 2], radius: f32, z: f32 },
    /// Flat across `width`, linear from `from` to `to`, eased sides and ends.
    Ramp { from: [f32; 3], to: [f32; 3], width: f32 },
    /// Grid cells whose centre is within `radius` of `at` have no ground.
    Hole { at: [f32; 2], radius: f32 },
    /// A drivable bed along a smoothed polyline: flat across `width`, grade
    /// limited along it, eased over `shoulder` wu each side. `z` pins the ends.
    Road {
        points: Vec<[f32; 2]>,
        width: f32,
        #[serde(default = "default_shoulder")]
        shoulder: f32,
        #[serde(default = "default_grade")]
        grade_deg: f32,
        #[serde(default)]
        z: Option<[f32; 2]>,
    },
    /// A raised spine, `height` along the line, gone at half `width`.
    Ridge { from: [f32; 2], to: [f32; 2], width: f32, height: f32 },
    /// A bowl `depth` under the ground at `at`, flat within `floor`, back to
    /// the terrain at `radius`.
    Basin { at: [f32; 2], radius: f32, depth: f32, floor: f32 },
    /// `steps` concentric flat treads, `rise` apart, the outer one at `z`.
    Terrace { at: [f32; 2], radius: f32, z: f32, steps: u32, rise: f32 },
}

fn default_shoulder() -> f32 {
    2.0
}

fn default_grade() -> f32 {
    12.0
}

/// The reply of the game's `world.ground`: `size[0] * size[1]` heights,
/// row-major `r * nx + c`, `at` the first sample, `null` for a miss.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ground {
    pub at: [f32; 2],
    pub step: f32,
    pub size: [usize; 2],
    pub z: Vec<Option<f32>>,
}

impl Ground {
    /// Read at 1 wu, within the game's limit of 4,225 samples per call.
    /// Terrain joins the level alone. Sites also stand on live patches.
    pub(super) fn read(
        link: &mut dyn GameLink,
        at: [f32; 2],
        [nx, ny]: [usize; 2],
        live: bool,
    ) -> Result<Self, Fail> {
        const TILE: usize = 65;
        let count = nx.saturating_mul(ny);
        if count > MAX_GROUND {
            return Err(Fail::Invalid(format!(
                "the bounding box needs {count} ground samples, over {MAX_GROUND}"
            )));
        }
        let mut z = vec![None; count];
        for ty in (0..ny).step_by(TILE) {
            for tx in (0..nx).step_by(TILE) {
                let origin = [at[0] + tx as f32, at[1] + ty as f32];
                let (w, h) = (TILE.min(nx - tx), TILE.min(ny - ty));
                let reply = link
                    .call(WORLD_GROUND, json!({"at": origin, "step": 1, "size": [w, h], "live": live}))
                    .map_err(Fail::Game)?;
                let tile: Ground = serde_json::from_value(reply)
                    .map_err(|e| Fail::Game(format!("{WORLD_GROUND} answered something else: {e}")))?;
                // A final tile can have a single row or column. Only the
                // assembled grid must support bilinear sampling.
                if tile.at != origin || tile.step != 1.0 || tile.size != [w, h] || tile.z.len() != w * h {
                    return Err(Fail::Game(format!(
                        "{WORLD_GROUND} expected a {w} x {h} tile at {origin:?} with step 1, got {:?} at {:?} with step {} and {} heights",
                        tile.size, tile.at, tile.step, tile.z.len()
                    )));
                }
                for (r, row) in tile.z.chunks_exact(w).enumerate() {
                    let start = (ty + r) * nx + tx;
                    z[start..start + w].copy_from_slice(row);
                }
            }
        }
        let ground = Ground { at, step: 1.0, size: [nx, ny], z };
        ground.check().map_err(Fail::Game)?;
        Ok(ground)
    }

    /// Why this is not a ground, if it is not.
    pub fn check(&self) -> Result<(), String> {
        let [nx, ny] = self.size;
        if !(self.step.is_finite() && self.step > 0.0) {
            return Err("ground: step must be a positive number".to_owned());
        }
        if nx < 2 || ny < 2 || self.z.len() != nx.saturating_mul(ny) {
            return Err(format!(
                "ground: size {nx} x {ny} does not match its {} heights",
                self.z.len()
            ));
        }
        Ok(())
    }

    /// The ground's height at `(x, y)`, bilinear; `None` outside it or
    /// where a corner it reads is a miss.
    pub fn sample(&self, x: f32, y: f32) -> Option<f32> {
        let [nx, ny] = self.size;
        if self.check().is_err() {
            return None;
        }
        let fx = (x - self.at[0]) / self.step;
        let fy = (y - self.at[1]) / self.step;
        if !(fx >= 0.0 && fy >= 0.0 && fx <= (nx - 1) as f32 && fy <= (ny - 1) as f32) {
            return None;
        }
        let c0 = (fx.floor() as usize).min(nx - 2);
        let r0 = (fy.floor() as usize).min(ny - 2);
        let (tx, ty) = (fx - c0 as f32, fy - r0 as f32);
        let at = |c: usize, r: usize| self.z[r * nx + c];
        let (a, b) = (at(c0, r0)?, at(c0 + 1, r0)?);
        let (c, d) = (at(c0, r0 + 1)?, at(c0 + 1, r0 + 1)?);
        Some(lerp(lerp(a, b, tx), lerp(c, d, tx), ty))
    }
}

/// One built patch, in the grid's own units.
#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    pub id: String,
    pub at: [i32; 2],
    /// In 1/512 wu.
    pub z0: i32,
    /// 4,225 samples above `z0`, index `r * 65 + c`.
    pub heights: Vec<u16>,
    /// 512 bytes, bit `r * 64 + c`.
    pub holes: Vec<u8>,
    pub materials: Vec<String>,
    /// 16,384 bytes, `(r * 64 + c) * 4 + k`.
    pub weights: Vec<u8>,
}

impl Patch {
    /// The height of sample `(c, r)` in wu.
    pub fn z(&self, c: usize, r: usize) -> f32 {
        (self.z0 + i32::from(self.heights[r * SAMPLES + c])) as f32 / Z_UNITS
    }

    fn lowest(&self) -> f32 {
        self.z0 as f32 / Z_UNITS
    }

    fn highest(&self) -> f32 {
        let top = self.heights.iter().copied().max().unwrap_or(0);
        (self.z0 + i32::from(top)) as f32 / Z_UNITS
    }

    /// `{id, at, z0, min, max}`.
    pub fn summary(&self) -> Value {
        json!({
            "id": self.id, "at": self.at, "z0": self.z0 as f32 / Z_UNITS,
            "min": self.lowest(), "max": self.highest(),
        })
    }

    /// One patch of a `world.patch.set`.
    pub fn wire(&self) -> Value {
        let heights: Vec<u8> = self.heights.iter().flat_map(|h| h.to_le_bytes()).collect();
        json!({
            "id": self.id,
            "at": self.at,
            "z0": f64::from(self.z0) / 512.0,
            "heights": STANDARD.encode(heights),
            "holes": STANDARD.encode(&self.holes),
            "materials": self.materials,
            "weights": STANDARD.encode(&self.weights),
        })
    }
}

/// What a build measured.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub min: f32,
    pub max: f32,
    pub steepest_deg: f32,
    /// Grid cells steeper than `steep_deg`, over every patch.
    pub steep_cells: usize,
    /// Patches.
    pub cells: usize,
    /// Every shared edge matches sample for sample.
    pub seams_ok: bool,
    /// The steepest step between neighbouring samples, in degrees.
    pub max_slope_deg: f32,
    /// Every road met its `grade_deg` (true with no roads).
    pub drivable: bool,
    pub roads: Vec<RoadReport>,
    /// Samples of the outer edge that meet the level's ground.
    pub joined: usize,
    /// Edge samples left under higher ground (or where the ground has none).
    pub tucked: usize,
    /// Edge samples over a drop of more than `join_limit`, eased down by it.
    pub overhang: usize,
    /// Some cell is steeper than 75 degrees over more than 2 wu of rise.
    pub walls: bool,
}

/// What a road measured.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RoadReport {
    pub length: f32,
    pub max_grade_deg: f32,
    /// The narrowest the bed is left by holes: `width` when none cuts in.
    pub min_width_clear: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    pub patches: Vec<Patch>,
    pub report: Report,
    /// The worst cell of the walls, when `report.walls`.
    pub wall: Option<String>,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// A cubic from 0 at 0 to 1 at 1, held outside.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn finite(name: &str, values: &[f32]) -> Result<(), String> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(format!("{name}: numbers must be finite"))
    }
}

fn positive(name: &str, v: f32) -> Result<(), String> {
    if v.is_finite() && v > 0.0 {
        Ok(())
    } else {
        Err(format!("{name}: must be a number above 0"))
    }
}

/// Why a spec or a prefix cannot be built, if it cannot.
pub fn validate(spec: &Spec, prefix: &str) -> Result<(), String> {
    if prefix.is_empty()
        || prefix.len() > 40
        || !prefix.bytes().all(|b| (0x20..0x7f).contains(&b))
    {
        return Err("prefix: 1 to 40 printable ASCII characters".to_owned());
    }
    if spec.cells.is_empty() {
        return Err("cells: name at least one cell".to_owned());
    }
    if spec.cells.len() > MAX_CELLS {
        return Err(format!(
            "cells: {} cells is over the most a spec builds, {MAX_CELLS}",
            spec.cells.len()
        ));
    }
    let mut seen = BTreeSet::new();
    for &[i, j] in &spec.cells {
        if i.unsigned_abs() > LATTICE as u32 || j.unsigned_abs() > LATTICE as u32 {
            return Err(format!("cells: [{i}, {j}] is outside +-{LATTICE}"));
        }
        if !seen.insert([i, j]) {
            return Err(format!("cells: [{i}, {j}] is named twice"));
        }
    }
    finite("base", &[spec.base])?;
    finite("relief.amplitude", &[spec.relief.amplitude])?;
    positive("relief.scale", spec.relief.scale)?;
    if !(1..=8).contains(&spec.relief.octaves) {
        return Err("relief.octaves: 1 to 8".to_owned());
    }
    finite("blend", &[spec.blend])?;
    if spec.blend < 0.0 {
        return Err("blend: 0 or more".to_owned());
    }
    if !(spec.join_limit.is_finite() && (0.5..=20.0).contains(&spec.join_limit)) {
        return Err("join_limit: 0.5 to 20".to_owned());
    }
    let m = &spec.materials;
    if !(m.steep_deg.is_finite() && m.steep_deg > 0.0 && m.steep_deg < 90.0) {
        return Err("materials.steep_deg: above 0 and below 90".to_owned());
    }
    for (what, name) in [("flat", &m.flat), ("steep", &m.steep)] {
        if name.is_empty() || name.len() > 128 {
            return Err(format!("materials.{what}: 1 to 128 characters"));
        }
    }
    for (n, f) in spec.features.iter().enumerate() {
        let name = |what: &str| format!("features[{n}].{what}");
        match f {
            Feature::Hill { at, radius, height } => {
                finite(&name("hill"), &[at[0], at[1], *height])?;
                positive(&name("radius"), *radius)?;
            }
            Feature::Pad { at, radius, z } => {
                finite(&name("pad"), &[at[0], at[1], *z])?;
                positive(&name("radius"), *radius)?;
            }
            Feature::Ramp { from, to, width } => {
                finite(&name("ramp"), &[from[0], from[1], from[2], to[0], to[1], to[2]])?;
                positive(&name("width"), *width)?;
                if (to[0] - from[0]).hypot(to[1] - from[1]) <= 0.0 {
                    return Err(name("ramp: from and to must differ in x or y"));
                }
            }
            Feature::Hole { at, radius } => {
                finite(&name("hole"), &[at[0], at[1]])?;
                positive(&name("radius"), *radius)?;
            }
            Feature::Road { points, width, shoulder, grade_deg, z } => {
                if !(2..=16).contains(&points.len()) {
                    return Err(name("points: 2 to 16 points"));
                }
                for p in points {
                    finite(&name("points"), p)?;
                }
                if points.windows(2).any(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]) <= 0.0) {
                    return Err(name("points: neighbouring points must differ"));
                }
                finite(&name("width"), &[*width])?;
                if !(2.0..=16.0).contains(width) {
                    return Err(name("width: 2 to 16"));
                }
                finite(&name("shoulder"), &[*shoulder])?;
                if !(0.0..=32.0).contains(shoulder) {
                    return Err(name("shoulder: 0 to 32"));
                }
                finite(&name("grade_deg"), &[*grade_deg])?;
                if !(*grade_deg > 0.0 && *grade_deg <= 30.0) {
                    return Err(name("grade_deg: above 0 and at most 30"));
                }
                if let Some(z) = z {
                    finite(&name("z"), z)?;
                }
            }
            Feature::Ridge { from, to, width, height } => {
                finite(&name("ridge"), &[from[0], from[1], to[0], to[1], *height])?;
                positive(&name("width"), *width)?;
            }
            Feature::Basin { at, radius, depth, floor } => {
                finite(&name("basin"), &[at[0], at[1], *depth, *floor])?;
                positive(&name("radius"), *radius)?;
                if !(*floor >= 0.0 && floor < radius) {
                    return Err(name("floor: 0 or more and under radius"));
                }
            }
            Feature::Terrace { at, radius, z, steps, rise } => {
                finite(&name("terrace"), &[at[0], at[1], *z, *rise])?;
                positive(&name("radius"), *radius)?;
                if !(1..=6).contains(steps) {
                    return Err(name("steps: 1 to 6"));
                }
            }
        }
    }
    for (what, name) in [("road", &m.road), ("peak", &m.peak)] {
        if let Some(name) = name
            && (name.is_empty() || name.len() > 128)
        {
            return Err(format!("materials.{what}: 1 to 128 characters"));
        }
    }
    match (&m.peak, m.peak_z) {
        (Some(_), None) => return Err("materials.peak_z: needed with peak".to_owned()),
        (None, Some(_)) => return Err("materials.peak_z: needs materials.peak".to_owned()),
        (_, Some(z)) if !z.is_finite() => return Err("materials.peak_z: must be finite".to_owned()),
        _ => {}
    }
    if !(spec.relief.warp.is_finite() && (0.0..=1.0).contains(&spec.relief.warp)) {
        return Err("relief.warp: 0 to 1".to_owned());
    }
    Ok(())
}

/// What `prepare` works out once per feature before any sample is read.
enum Prep {
    None,
    Road(RoadPlan),
    /// A basin's floor height.
    Floor(f32),
}

/// A road: the smoothed polyline, its bed height at each vertex, and what
/// it measured.
struct RoadPlan {
    pts: Vec<[f32; 2]>,
    z: Vec<f32>,
    half: f32,
    shoulder: f32,
    /// x0, y0, x1, y1 of the bed and its shoulders.
    reach: [f32; 4],
    report: RoadReport,
    drivable: bool,
}

fn seg_dist(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> (f32, f32) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy), t)
}

impl RoadPlan {
    /// The distance to the centreline and the bed height at its nearest
    /// point; `None` beyond the shoulders.
    fn nearest(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let [x0, y0, x1, y1] = self.reach;
        if x < x0 || x > x1 || y < y0 || y > y1 {
            return None;
        }
        let mut best = (f32::INFINITY, 0.0);
        for (i, w) in self.pts.windows(2).enumerate() {
            let (d, t) = seg_dist([x, y], w[0], w[1]);
            if d < best.0 {
                best = (d, lerp(self.z[i], self.z[i + 1], t));
            }
        }
        Some(best)
    }
}

/// A uniform Catmull-Rom through `points`, about a wu between vertices.
fn spline(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let n = points.len();
    let at = |i: isize| -> [f32; 2] {
        if i < 0 {
            [2.0 * points[0][0] - points[1][0], 2.0 * points[0][1] - points[1][1]]
        } else if i as usize >= n {
            [
                2.0 * points[n - 1][0] - points[n - 2][0],
                2.0 * points[n - 1][1] - points[n - 2][1],
            ]
        } else {
            points[i as usize]
        }
    };
    let mut out = vec![points[0]];
    for s in 0..n - 1 {
        let (p0, p1, p2, p3) = (at(s as isize - 1), at(s as isize), at(s as isize + 1), at(s as isize + 2));
        let len = (p2[0] - p1[0]).hypot(p2[1] - p1[1]);
        let steps = (len.ceil() as usize).max(6);
        for k in 1..=steps {
            let t = k as f32 / steps as f32;
            let (t2, t3) = (t * t, t * t * t);
            let f = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (3.0 * b - a - 3.0 * c + d) * t3)
            };
            out.push([f(p0[0], p1[0], p2[0], p3[0]), f(p0[1], p1[1], p2[1], p3[1])]);
        }
    }
    out
}

/// The bed height along a road: the ground smoothed, the ends pinned when
/// `pins` is given, then limited to `tan` of the grade forward and back.
/// Answers the heights and whether the pins allowed the grade.
fn limit_grade(raw: &[f32], ds: &[f32], grade: f32, pins: Option<[f32; 2]>) -> (Vec<f32>, bool) {
    let n = raw.len();
    let mut z = raw.to_vec();
    for _ in 0..2 {
        let src = z.clone();
        for (i, v) in z.iter_mut().enumerate() {
            let (lo, hi) = (i.saturating_sub(4), (i + 4).min(n - 1));
            *v = src[lo..=hi].iter().sum::<f32>() / (hi - lo + 1) as f32;
        }
    }
    let g = grade.to_radians().tan();
    let total: f32 = ds.iter().sum();
    let mut feasible = true;
    if let Some([p0, pl]) = pins {
        z[0] = p0;
        z[n - 1] = pl;
        feasible = (pl - p0).abs() <= g * total + 1.0e-4;
        if feasible {
            let mut s = 0.0;
            for i in 0..n {
                let lo = (p0 - g * s).max(pl - g * (total - s));
                let hi = (p0 + g * s).min(pl + g * (total - s));
                z[i] = z[i].max(lo).min(hi.max(lo));
                if i < n - 1 {
                    s += ds[i];
                }
            }
        }
    }
    for i in 1..n {
        z[i] = z[i].max(z[i - 1] - g * ds[i - 1]).min(z[i - 1] + g * ds[i - 1]);
    }
    for i in (0..n - 1).rev() {
        z[i] = z[i].max(z[i + 1] - g * ds[i]).min(z[i + 1] + g * ds[i]);
    }
    if let Some([p0, pl]) = pins {
        z[0] = p0;
        z[n - 1] = pl;
    }
    (z, feasible)
}

/// Plans feature `n`, a road, from the ground the earlier features give.
fn plan_road(spec: &Spec, prep: &[Prep], n: usize) -> Result<RoadPlan, String> {
    let Feature::Road { points, width, shoulder, grade_deg, z } = &spec.features[n] else {
        unreachable!("plan_road is called for roads");
    };
    let half = 0.5 * width;
    let pts = spline(points);
    let ds: Vec<f32> = pts.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).collect();
    for i in 1..pts.len() - 1 {
        let (a, b) = (ds[i - 1], ds[i]);
        if a < 1.0e-4 || b < 1.0e-4 {
            continue;
        }
        let (v1, v2) = ([pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]], [pts[i + 1][0] - pts[i][0], pts[i + 1][1] - pts[i][1]]);
        let turn = (v1[0] * v2[1] - v1[1] * v2[0]).atan2(v1[0] * v2[0] + v1[1] * v2[1]).abs();
        let radius = 0.5 * (a + b) / turn.max(1.0e-6);
        if turn > 1.0e-4 && radius < half + shoulder {
            return Err(format!(
                "features[{n}].points: a bend of radius {radius:.1} wu is under half the width plus the shoulder, {:.1}; space the points further apart or narrow the road",
                half + shoulder
            ));
        }
    }
    let raw: Vec<f32> = pts.iter().map(|p| shaped_to(spec, prep, n, p[0], p[1])).collect();
    let (zs, feasible) = limit_grade(&raw, &ds, *grade_deg, *z);
    let max_grade = zs
        .windows(2)
        .zip(&ds)
        .filter(|(_, d)| **d > 1.0e-6)
        .map(|(w, d)| ((w[1] - w[0]).abs() / d).atan().to_degrees())
        .fold(0.0f32, f32::max);
    let mut clear = *width;
    for p in &pts {
        for f in &spec.features {
            if let Feature::Hole { at, radius } = f {
                let gap = (p[0] - at[0]).hypot(p[1] - at[1]) - radius;
                clear = clear.min(2.0 * gap.max(0.0));
            }
        }
    }
    let reach = half + shoulder;
    let fold = |k: usize, f: fn(f32, f32) -> f32, init: f32| pts.iter().map(|p| p[k]).fold(init, f);
    Ok(RoadPlan {
        reach: [
            fold(0, f32::min, f32::INFINITY) - reach,
            fold(1, f32::min, f32::INFINITY) - reach,
            fold(0, f32::max, f32::NEG_INFINITY) + reach,
            fold(1, f32::max, f32::NEG_INFINITY) + reach,
        ],
        pts,
        z: zs,
        half,
        shoulder: *shoulder,
        report: RoadReport {
            length: ds.iter().sum(),
            max_grade_deg: max_grade,
            min_width_clear: clear,
        },
        drivable: feasible && max_grade <= *grade_deg + 0.01,
    })
}

/// Works out every road's bed and every basin's floor, in feature order.
fn prepare(spec: &Spec) -> Result<Vec<Prep>, String> {
    let mut prep = Vec::with_capacity(spec.features.len());
    for (n, f) in spec.features.iter().enumerate() {
        let p = match f {
            Feature::Road { .. } => Prep::Road(plan_road(spec, &prep, n)?),
            Feature::Basin { at, depth, .. } => {
                Prep::Floor(shaped_to(spec, &prep, n, at[0], at[1]) - depth)
            }
            _ => Prep::None,
        };
        prep.push(p);
    }
    Ok(prep)
}

/// The noise alone: base plus amplitude times fbm, warped or ridged when asked.
fn noise(spec: &Spec, x: f32, y: f32) -> f32 {
    let r = &spec.relief;
    let (x, y) = (x - spec.noise_origin[0], y - spec.noise_origin[1]);
    let (mut px, mut py) = (x, y);
    if r.warp > 0.0 {
        let k = r.warp * r.scale * 0.5;
        let s = spec.seed.wrapping_add(0x9E37_79B9);
        px += k * fbm(s, [x / r.scale, y / r.scale, 3.7], 2);
        py += k * fbm(s.wrapping_add(17), [x / r.scale, y / r.scale, 9.1], 2);
    }
    let n = fbm(spec.seed, [px / r.scale, py / r.scale, 0.0], r.octaves);
    spec.base + r.amplitude * if r.ridged { 1.0 - n.abs() } else { n }
}

/// The terrain before the ground's blend: noise, then the features.
fn shaped(spec: &Spec, prep: &[Prep], x: f32, y: f32) -> f32 {
    shaped_to(spec, prep, spec.features.len(), x, y)
}

/// The terrain after the first `upto` features.
fn shaped_to(spec: &Spec, prep: &[Prep], upto: usize, x: f32, y: f32) -> f32 {
    let mut z = noise(spec, x, y);
    for (n, f) in spec.features[..upto].iter().enumerate() {
        match f {
            Feature::Hill { at, radius, height } => {
                let d = (x - at[0]).hypot(y - at[1]);
                z += height * smooth(1.0 - d / radius);
            }
            Feature::Pad { at, radius, z: pz } => {
                let d = (x - at[0]).hypot(y - at[1]);
                z = lerp(*pz, z, smooth((d - radius) / (0.25 * radius)));
            }
            Feature::Ramp { from, to, width } => {
                let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
                let len = dx.hypot(dy);
                let (ux, uy) = (dx / len, dy / len);
                let (px, py) = (x - from[0], y - from[1]);
                let along = px * ux + py * uy;
                let across = (px * uy - py * ux).abs();
                let beyond = (-along).max(along - len).max(0.0);
                let aside = (across - 0.5 * width).max(0.0);
                let weight = 1.0 - smooth(beyond.hypot(aside) / (0.25 * width));
                let ramp = lerp(from[2], to[2], (along / len).clamp(0.0, 1.0));
                z = lerp(z, ramp, weight);
            }
            Feature::Hole { .. } => {}
            Feature::Road { .. } => {
                if let Prep::Road(plan) = &prep[n]
                    && let Some((d, bed)) = plan.nearest(x, y)
                {
                    if d <= plan.half {
                        z = bed;
                    } else if d < plan.half + plan.shoulder {
                        z = lerp(bed, z, smooth((d - plan.half) / plan.shoulder));
                    }
                }
            }
            Feature::Ridge { from, to, width, height } => {
                let (d, _) = seg_dist([x, y], *from, *to);
                let q = 0.25 * width;
                z += height * (1.0 - smooth((d - q) / q));
            }
            Feature::Basin { at, radius, floor, .. } => {
                if let Prep::Floor(fz) = &prep[n] {
                    let d = (x - at[0]).hypot(y - at[1]);
                    z = lerp(*fz, z, smooth((d - floor) / (radius - floor)));
                }
            }
            Feature::Terrace { at, radius, z: tz, steps, rise } => {
                let d = (x - at[0]).hypot(y - at[1]);
                let band = radius / *steps as f32;
                let riser = 0.5 * band;
                let mut t = *tz;
                for b in 1..*steps {
                    t += rise * (1.0 - smooth((d - b as f32 * band + 0.5 * riser) / riser));
                }
                z = lerp(z, t, 1.0 - smooth((d - radius + riser) / riser));
            }
        }
    }
    z
}

/// The outer boundary of the cell set: the cell sides no other cell shares.
fn outer_edges(cells: &[[i32; 2]]) -> Vec<[f32; 4]> {
    let set: BTreeSet<[i32; 2]> = cells.iter().copied().collect();
    let mut edges = Vec::new();
    for &[i, j] in cells {
        let (x0, y0) = (i as f32 * SIZE, j as f32 * SIZE);
        let (x1, y1) = (x0 + SIZE, y0 + SIZE);
        if !set.contains(&[i - 1, j]) {
            edges.push([x0, y0, x0, y1]);
        }
        if !set.contains(&[i + 1, j]) {
            edges.push([x1, y0, x1, y1]);
        }
        if !set.contains(&[i, j - 1]) {
            edges.push([x0, y0, x1, y0]);
        }
        if !set.contains(&[i, j + 1]) {
            edges.push([x0, y1, x1, y1]);
        }
    }
    edges
}

/// The distance from `(x, y)` to the nearest of the axis-aligned `edges`.
fn edge_distance(edges: &[[f32; 4]], x: f32, y: f32) -> f32 {
    edges
        .iter()
        .map(|e| {
            let nx = x.clamp(e[0], e[2]);
            let ny = y.clamp(e[1], e[3]);
            (x - nx).hypot(y - ny)
        })
        .fold(f32::INFINITY, f32::min)
}

/// A sample of the blend band: the shaped height, the level's ground there
/// and the distance to the outer boundary.
#[derive(Clone, Copy)]
struct Band {
    z: f32,
    gz: Option<f32>,
    d: f32,
}

/// The grid key of a world point on the 0.5 wu sample grid.
type Key = (i32, i32);

fn key(x: f32, y: f32) -> Key {
    ((x * 2.0).round() as i32, (y * 2.0).round() as i32)
}

/// Whether the ground is a cliff or a gap for a patch at `z`: out of reach
/// above, or missing.
fn is_cliff(z: f32, gz: Option<f32>, join: f32) -> bool {
    gz.is_none_or(|g| g - z > join)
}

/// How far a sample is left at its shaped height, 1 within 2 wu of a sample
/// that meets a cliff, falling to 0 at 4 wu (so the join does not jump).
fn tuck(cliffs: &HashSet<Key>, at: Key) -> f32 {
    if cliffs.is_empty() {
        return 0.0;
    }
    let mut nearest = f32::INFINITY;
    for dy in -8i32..=8 {
        for dx in -8i32..=8 {
            if cliffs.contains(&(at.0 + dx, at.1 + dy)) {
                nearest = nearest.min((dx as f32).hypot(dy as f32) * 0.5);
            }
        }
    }
    1.0 - smooth((nearest - 2.0) / 2.0)
}

/// The height of a band sample after the join.
fn joined_z(b: Band, blend: f32, join: f32, tuck: f32) -> f32 {
    let Some(gz) = b.gz else {
        return b.z;
    };
    let target = (gz - SINK).max(b.z - join);
    let eased = lerp(target, b.z, smooth(b.d / blend));
    lerp(eased, b.z, tuck)
}

/// A steep grid cell, by world cell.
struct Steep {
    low: f32,
    high: f32,
    deg: f32,
    at: [f32; 2],
}

/// Whether the cells steeper than 75 degrees form a wall: a connected group
/// with over 2 wu of rise. Answers the group's worst cell.
fn find_wall(steep: &BTreeMap<(i64, i64), Steep>) -> Option<String> {
    let mut seen = BTreeSet::new();
    let mut worst: Option<(f32, String)> = None;
    for &start in steep.keys() {
        if !seen.insert(start) {
            continue;
        }
        let mut group = vec![start];
        let mut next = 0;
        while next < group.len() {
            let (a, b) = group[next];
            next += 1;
            for n in [(a - 1, b), (a + 1, b), (a, b - 1), (a, b + 1)] {
                if steep.contains_key(&n) && seen.insert(n) {
                    group.push(n);
                }
            }
        }
        let low = group.iter().map(|k| steep[k].low).fold(f32::INFINITY, f32::min);
        let high = group.iter().map(|k| steep[k].high).fold(f32::NEG_INFINITY, f32::max);
        if high - low <= 2.0 {
            continue;
        }
        let top = group.iter().map(|k| (&steep[k], k)).max_by(|a, b| a.0.deg.total_cmp(&b.0.deg))?;
        if worst.as_ref().is_none_or(|w| top.0.deg > w.0) {
            let (i, j) = (top.1.0.div_euclid(CELLS as i64), top.1.1.div_euclid(CELLS as i64));
            worst = Some((
                top.0.deg,
                format!(
                    "cell [{i}, {j}] at ({:.1}, {:.1}) is {:.1} degrees, in a wall {:.1} wu high",
                    top.0.at[0],
                    top.0.at[1],
                    top.0.deg,
                    high - low
                ),
            ));
        }
    }
    worst.map(|w| w.1)
}

/// Builds the patches of `spec`, ids `"<prefix>:<i>,<j>"`. With a `ground`,
/// the band of `blend` wu inside the outer boundary meets it only where a
/// player could cross the join (see `joined_z`): it eases to the ground
/// minus a quarter of a wu when the ground is within `join_limit` of the
/// shaped height; keeps the shaped height under higher ground or where the
/// ground has no sample; and eases down by at most `join_limit` over a drop.
pub fn build(spec: &Spec, prefix: &str, ground: Option<&Ground>) -> Result<Built, String> {
    validate(spec, prefix)?;
    if let Some(g) = ground {
        g.check()?;
    }
    let prep = prepare(spec)?;
    let roads: Vec<&RoadPlan> = prep
        .iter()
        .filter_map(|p| if let Prep::Road(r) = p { Some(r) } else { None })
        .collect();
    let edges = outer_edges(&spec.cells);
    let blend = ground.filter(|_| spec.blend > 0.0 && !edges.is_empty());
    let join = spec.join_limit;
    // The band's samples, once each by world point, so a shared edge reads
    // the same on both sides, and the samples that meet a cliff.
    let mut band: HashMap<Key, Band> = HashMap::new();
    let mut cliffs: HashSet<Key> = HashSet::new();
    if let Some(g) = blend {
        for &[i, j] in &spec.cells {
            let (ox, oy) = (i as f32 * SIZE, j as f32 * SIZE);
            for r in 0..SAMPLES {
                for c in 0..SAMPLES {
                    let (x, y) = (ox + c as f32 * 0.5, oy + r as f32 * 0.5);
                    let d = edge_distance(&edges, x, y);
                    if d < spec.blend && !band.contains_key(&key(x, y)) {
                        let z = shaped(spec, &prep, x, y);
                        let gz = g.sample(x, y);
                        if is_cliff(z, gz, join) {
                            cliffs.insert(key(x, y));
                        }
                        band.insert(key(x, y), Band { z, gz, d });
                    }
                }
            }
        }
    }
    let (mut joined, mut tucked, mut overhang) = (0usize, 0usize, 0usize);
    for (&k, b) in band.iter().filter(|(_, b)| b.d == 0.0) {
        match b.gz {
            _ if tuck(&cliffs, k) > 0.5 => tucked += 1,
            Some(gz) if gz - b.z < -join => overhang += 1,
            _ => joined += 1,
        }
    }
    let mut patches = Vec::with_capacity(spec.cells.len());
    let mut steep_map: BTreeMap<(i64, i64), Steep> = BTreeMap::new();
    let (mut steepest, mut steep_cells, mut max_slope) = (0.0f32, 0usize, 0.0f32);
    for &[i, j] in &spec.cells {
        let (ox, oy) = (i as f32 * SIZE, j as f32 * SIZE);
        let mut zs = Vec::with_capacity(SAMPLES * SAMPLES);
        for r in 0..SAMPLES {
            for c in 0..SAMPLES {
                let (x, y) = (ox + c as f32 * 0.5, oy + r as f32 * 0.5);
                let z = match band.get(&key(x, y)) {
                    Some(b) => joined_z(*b, spec.blend, join, tuck(&cliffs, key(x, y))),
                    None => shaped(spec, &prep, x, y),
                };
                if !z.is_finite() || z.abs() > 1.0e6 {
                    return Err(format!("cell [{i}, {j}]: the terrain left the world"));
                }
                zs.push(z);
            }
        }
        let low = zs.iter().copied().fold(f32::INFINITY, f32::min);
        let z0 = (low * Z_UNITS).floor() as i32;
        let mut heights = Vec::with_capacity(zs.len());
        for z in &zs {
            let h = (z * Z_UNITS).round() as i64 - i64::from(z0);
            heights.push(u16::try_from(h).map_err(|_| {
                format!(
                    "cell [{i}, {j}]: relief past 127.998 wu in one patch; lower the amplitude, hills or ramps"
                )
            })?);
        }
        let two = spec.materials.flat != spec.materials.steep;
        let mut materials = vec![spec.materials.flat.clone()];
        if two {
            materials.push(spec.materials.steep.clone());
        }
        for r in 0..SAMPLES {
            for c in 0..SAMPLES {
                let h = f32::from(heights[r * SAMPLES + c]);
                if c + 1 < SAMPLES {
                    let dh = (f32::from(heights[r * SAMPLES + c + 1]) - h) / Z_UNITS / 0.5;
                    max_slope = max_slope.max(dh.abs().atan().to_degrees());
                }
                if r + 1 < SAMPLES {
                    let dh = (f32::from(heights[(r + 1) * SAMPLES + c]) - h) / Z_UNITS / 0.5;
                    max_slope = max_slope.max(dh.abs().atan().to_degrees());
                }
            }
        }
        let m = &spec.materials;
        let mut kinds = vec![0usize; CELLS * CELLS];
        let mut used = [false; 4];
        for r in 0..CELLS {
            for c in 0..CELLS {
                let h = |dc: usize, dr: usize| f32::from(heights[(r + dr) * SAMPLES + c + dc]);
                let dzdx = (h(1, 0) + h(1, 1) - h(0, 0) - h(0, 1)) / 2.0 / Z_UNITS / 0.5;
                let dzdy = (h(0, 1) + h(1, 1) - h(0, 0) - h(1, 0)) / 2.0 / Z_UNITS / 0.5;
                let slope = dzdx.hypot(dzdy).atan().to_degrees();
                steepest = steepest.max(slope);
                if slope > WALL_DEG {
                    let corners = [h(0, 0), h(1, 0), h(0, 1), h(1, 1)].map(|v| (z0 as f32 + v) / Z_UNITS);
                    steep_map.insert(
                        (i64::from(i) * CELLS as i64 + c as i64, i64::from(j) * CELLS as i64 + r as i64),
                        Steep {
                            low: corners.iter().copied().fold(f32::INFINITY, f32::min),
                            high: corners.iter().copied().fold(f32::NEG_INFINITY, f32::max),
                            deg: slope,
                            at: [ox + (c as f32 + 0.5) * 0.5, oy + (r as f32 + 0.5) * 0.5],
                        },
                    );
                }
                let steep =slope > spec.materials.steep_deg;
                steep_cells += usize::from(steep);
                let (cx, cy) = (ox + (c as f32 + 0.5) * 0.5, oy + (r as f32 + 0.5) * 0.5);
                // 0 flat, 1 steep, 2 road, 3 peak.
                let k = if m.road.is_some()
                    && roads.iter().any(|p| p.nearest(cx, cy).is_some_and(|(d, _)| d <= p.half))
                {
                    2
                } else if steep {
                    1
                } else if let (Some(_), Some(pz)) = (&m.peak, m.peak_z)
                    && z0 as f32 / Z_UNITS + (h(0, 0) + h(1, 0) + h(0, 1) + h(1, 1)) / 4.0 / Z_UNITS > pz
                {
                    3
                } else {
                    0
                };
                kinds[r * CELLS + c] = k;
                used[k] = true;
            }
        }
        // Road then peak follow flat and steep, each only where it is used.
        let mut index = [0, usize::from(two), 0, 0];
        for (k, name) in [(2, &m.road), (3, &m.peak)] {
            if let (true, Some(name)) = (used[k], name) {
                index[k] = materials.iter().position(|n| n == name).unwrap_or_else(|| {
                    materials.push(name.clone());
                    materials.len() - 1
                });
            }
        }
        let mut weights = vec![0u8; CELLS * CELLS * 4];
        for (cell, k) in kinds.iter().enumerate() {
            weights[cell * 4 + index[*k]] = 255;
        }
        let mut holes = vec![0u8; CELLS * CELLS / 8];
        for f in &spec.features {
            let Feature::Hole { at, radius } = f else {
                continue;
            };
            for r in 0..CELLS {
                for c in 0..CELLS {
                    let (x, y) = (ox + (c as f32 + 0.5) * 0.5, oy + (r as f32 + 0.5) * 0.5);
                    if (x - at[0]).hypot(y - at[1]) <= *radius {
                        let bit = r * CELLS + c;
                        holes[bit / 8] |= 1 << (bit % 8);
                    }
                }
            }
        }
        patches.push(Patch {
            id: format!("{prefix}:{i},{j}"),
            at: [i, j],
            z0,
            heights,
            holes,
            materials,
            weights,
        });
    }
    let wall = find_wall(&steep_map);
    let report = Report {
        min: patches.iter().map(Patch::lowest).fold(f32::INFINITY, f32::min),
        max: patches.iter().map(Patch::highest).fold(f32::NEG_INFINITY, f32::max),
        steepest_deg: steepest,
        steep_cells,
        cells: patches.len(),
        seams_ok: seams_ok(&patches),
        max_slope_deg: max_slope,
        drivable: roads.iter().all(|r| r.drivable),
        roads: roads.iter().map(|r| r.report.clone()).collect(),
        joined,
        tucked,
        overhang,
        walls: wall.is_some(),
    };
    Ok(Built { patches, report, wall })
}

/// Whether every edge two patches share holds the same heights on both.
fn seams_ok(patches: &[Patch]) -> bool {
    let find = |at: [i32; 2]| patches.iter().find(|p| p.at == at);
    patches.iter().all(|p| {
        let east = find([p.at[0] + 1, p.at[1]])
            .is_none_or(|q| (0..SAMPLES).all(|r| p.z(SAMPLES - 1, r) == q.z(0, r)));
        let north = find([p.at[0], p.at[1] + 1])
            .is_none_or(|q| (0..SAMPLES).all(|c| p.z(c, SAMPLES - 1) == q.z(c, 0)));
        east && north
    })
}

/// The `world.patch.set` params for `built`, 16 patches a call.
pub fn wire(built: &Built, epoch: u64) -> Vec<Value> {
    built
        .patches
        .chunks(CHUNK)
        .map(|chunk| {
            json!({
                "patches": chunk.iter().map(Patch::wire).collect::<Vec<_>>(),
                "epoch": epoch,
            })
        })
        .collect()
}

/// Why `director.terrain` failed: the params, or the game.
#[derive(Debug, PartialEq)]
pub enum Fail {
    Invalid(String),
    Game(String),
}

/// `director.terrain`: builds, and with a `link` applies. Answers
/// `{report, patches}` and, applied, `{applied, ground, game}`.
pub fn run(
    link: Option<&mut dyn GameLink>,
    spec: &Spec,
    prefix: &str,
) -> Result<Value, Fail> {
    validate(spec, prefix).map_err(Fail::Invalid)?;
    let Some(link) = link else {
        let built = build(spec, prefix, None).map_err(Fail::Invalid)?;
        return Ok(answer(&built));
    };
    if !link.has(EDIT_MAP) || !link.has(PATCH_SET) {
        return Err(Fail::Game(format!(
            "the paired game does not list {EDIT_MAP} and {PATCH_SET}"
        )));
    }
    let map = link.call(EDIT_MAP, json!({})).map_err(Fail::Game)?;
    let epoch = map["epoch"]
        .as_u64()
        .ok_or_else(|| Fail::Game(format!("{EDIT_MAP} answered no epoch")))?;
    let ground = if link.has(WORLD_GROUND) {
        Some(read_ground(link, spec)?)
    } else {
        None
    };
    let built = build(spec, prefix, ground.as_ref()).map_err(Fail::Invalid)?;
    if let Some(wall) = &built.wall
        && !spec.allow_walls
    {
        return Err(Fail::Invalid(format!(
            "the build has walls: {wall}; nothing was applied. Move the cells off the cliff or lower the features, or set allow_walls to apply it anyway"
        )));
    }
    let calls = wire(&built, epoch);
    let mut replies = Vec::with_capacity(calls.len());
    for (n, call) in calls.iter().enumerate() {
        let reply = link.call(PATCH_SET, call.clone()).map_err(|e| {
            Fail::Game(format!("{e} (after {n} of {} calls)", calls.len()))
        })?;
        replies.push(reply);
    }
    let mut v = answer(&built);
    v["applied"] = json!(built.patches.len());
    v["ground"] = json!(ground.is_some());
    v["game"] = Value::Array(replies);
    Ok(v)
}

fn answer(built: &Built) -> Value {
    json!({
        "report": built.report,
        "patches": built.patches.iter().map(Patch::summary).collect::<Vec<_>>(),
    })
}

/// The ground over the bounding box of the cells, at 1 wu.
fn read_ground(link: &mut dyn GameLink, spec: &Spec) -> Result<Ground, Fail> {
    let lo = |k: usize| spec.cells.iter().map(|c| c[k]).min().unwrap_or(0);
    let hi = |k: usize| spec.cells.iter().map(|c| c[k]).max().unwrap_or(0);
    let size = |k: usize| (hi(k) - lo(k) + 1) as usize * SIZE as usize + 1;
    let at = [lo(0) as f32 * SIZE, lo(1) as f32 * SIZE];
    Ground::read(link, at, [size(0), size(1)], false)
}

#[cfg(test)]
mod tests;
