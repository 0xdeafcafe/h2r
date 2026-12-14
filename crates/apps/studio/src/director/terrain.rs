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

use std::collections::BTreeSet;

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
/// The game's methods this module calls.
const EDIT_MAP: &str = "edit.map";
const WORLD_GROUND: &str = "world.ground";
const PATCH_SET: &str = "world.patch.set";

/// What to build. Every field has a default but `cells`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Spec {
    pub seed: u32,
    /// Lattice cells `[i, j]`; cell `[i, j]` covers x `32i..32i+32`, y `32j..32j+32`.
    pub cells: Vec<[i32; 2]>,
    /// The height the noise rises and falls about, in wu.
    pub base: f32,
    pub relief: Relief,
    pub features: Vec<Feature>,
    /// Width in wu of the band at the outer boundary that meets the ground.
    pub blend: f32,
    pub materials: Materials,
}

impl Default for Spec {
    fn default() -> Spec {
        Spec {
            seed: 0,
            cells: Vec::new(),
            base: 0.0,
            relief: Relief::default(),
            features: Vec::new(),
            blend: 6.0,
            materials: Materials::default(),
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
}

impl Default for Relief {
    fn default() -> Relief {
        Relief {
            amplitude: 3.0,
            scale: 40.0,
            octaves: 4,
        }
    }
}

/// The two material names a patch weighs between.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Materials {
    pub flat: String,
    pub steep: String,
    /// A grid cell steeper than this many degrees takes `steep`.
    pub steep_deg: f32,
}

impl Default for Materials {
    fn default() -> Materials {
        Materials {
            flat: "dev".to_owned(),
            steep: "dev".to_owned(),
            steep_deg: 35.0,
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    pub patches: Vec<Patch>,
    pub report: Report,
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
        if i.abs() > LATTICE || j.abs() > LATTICE {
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
        }
    }
    Ok(())
}

/// The terrain before the ground's blend: noise, then the features.
fn shaped(spec: &Spec, x: f32, y: f32) -> f32 {
    let r = &spec.relief;
    let mut z = spec.base
        + r.amplitude * fbm(spec.seed, [x / r.scale, y / r.scale, 0.0], r.octaves);
    for f in &spec.features {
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

/// Builds the patches of `spec`, ids `"<prefix>:<i>,<j>"`. With a `ground`,
/// the band of `blend` wu inside the outer boundary eases to the ground
/// minus a quarter of a wu; where the ground has no sample the height is
/// kept.
pub fn build(spec: &Spec, prefix: &str, ground: Option<&Ground>) -> Result<Built, String> {
    validate(spec, prefix)?;
    if let Some(g) = ground {
        g.check()?;
    }
    let edges = outer_edges(&spec.cells);
    let blend = ground.filter(|_| spec.blend > 0.0 && !edges.is_empty());
    let mut patches = Vec::with_capacity(spec.cells.len());
    let (mut steepest, mut steep_cells) = (0.0f32, 0usize);
    for &[i, j] in &spec.cells {
        let (ox, oy) = (i as f32 * SIZE, j as f32 * SIZE);
        let mut zs = Vec::with_capacity(SAMPLES * SAMPLES);
        for r in 0..SAMPLES {
            for c in 0..SAMPLES {
                let (x, y) = (ox + c as f32 * 0.5, oy + r as f32 * 0.5);
                let mut z = shaped(spec, x, y);
                if let Some(g) = blend
                    && let Some(gz) = g.sample(x, y)
                {
                    let d = edge_distance(&edges, x, y);
                    if d < spec.blend {
                        z = lerp(gz - SINK, z, smooth(d / spec.blend));
                    }
                }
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
        let materials = if two {
            vec![spec.materials.flat.clone(), spec.materials.steep.clone()]
        } else {
            vec![spec.materials.flat.clone()]
        };
        let mut weights = vec![0u8; CELLS * CELLS * 4];
        for r in 0..CELLS {
            for c in 0..CELLS {
                let h = |dc: usize, dr: usize| f32::from(heights[(r + dr) * SAMPLES + c + dc]);
                let dzdx = (h(1, 0) + h(1, 1) - h(0, 0) - h(0, 1)) / 2.0 / Z_UNITS / 0.5;
                let dzdy = (h(0, 1) + h(1, 1) - h(0, 0) - h(1, 0)) / 2.0 / Z_UNITS / 0.5;
                let slope = dzdx.hypot(dzdy).atan().to_degrees();
                steepest = steepest.max(slope);
                let steep = slope > spec.materials.steep_deg;
                steep_cells += usize::from(steep);
                weights[(r * CELLS + c) * 4 + usize::from(steep && two)] = 255;
            }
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
    let report = Report {
        min: patches.iter().map(Patch::lowest).fold(f32::INFINITY, f32::min),
        max: patches.iter().map(Patch::highest).fold(f32::NEG_INFINITY, f32::max),
        steepest_deg: steepest,
        steep_cells,
        cells: patches.len(),
        seams_ok: seams_ok(&patches),
    };
    Ok(Built { patches, report })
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
    let (nx, ny) = (size(0), size(1));
    if nx * ny > MAX_GROUND {
        return Err(Fail::Invalid(format!(
            "cells: their bounding box needs {} ground samples, over {MAX_GROUND}",
            nx * ny
        )));
    }
    let reply = link
        .call(
            WORLD_GROUND,
            json!({"at": [lo(0) as f32 * SIZE, lo(1) as f32 * SIZE], "step": 1, "size": [nx, ny]}),
        )
        .map_err(Fail::Game)?;
    let ground: Ground = serde_json::from_value(reply)
        .map_err(|e| Fail::Game(format!("{WORLD_GROUND} answered something else: {e}")))?;
    ground.check().map_err(Fail::Game)?;
    Ok(ground)
}

#[cfg(test)]
mod tests;
