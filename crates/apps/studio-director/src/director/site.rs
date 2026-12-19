//! The Director's site builder: a small spec of rooms, walls, cover, ramps,
//! towers and rocks in, live convex instances out (`director.site`;
//! docs/apps/studio/director.md, "Sites"). The sibling of `terrain.rs`.
//!
//! Each part becomes convex hulls (`parts.rs`); every hull is closed, its
//! faces wound counter-clockwise seen from outside, with its planes. With
//! the paired game's ground read (`world.ground`, live) a part's base sits
//! `sink` wu under the lowest ground of its footprint. The wire is
//! `world.instance.set` (docs/extensions/agent/agent-api-edit.md, "Live
//! instances"). World units throughout.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::obs::GameLink;
use super::terrain::{Fail, Ground, WORLD_GROUND};

mod parts;

pub use parts::{Door, Part, Side};
use parts::{Ctx, Frame, Probe, Role, Solid};

/// The most parts one spec has.
pub const MAX_PARTS: usize = 32;
/// The game keeps up to 16 hulls an instance, 64 faces a hull.
pub const MAX_HULLS: usize = 16;
/// Instances in one `world.instance.set`.
const CHUNK: usize = 16;
/// The game's methods this module calls.
const EDIT_MAP: &str = "edit.map";
const INSTANCE_SET: &str = "world.instance.set";
const INSTANCE_REMOVE: &str = "world.instance.remove";
const INSTANCES: &str = "world.instances";

/// What to build. Every field has a default but `parts`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Spec {
    pub seed: u64,
    /// The site's origin in the world, wu.
    pub at: [f32; 2],
    /// Turns the whole site about its origin.
    pub yaw_deg: f32,
    pub parts: Vec<Part>,
    pub materials: Materials,
    /// How far a part's base goes under the lowest ground of its footprint.
    pub sink: f32,
}

impl Default for Spec {
    fn default() -> Spec {
        Spec {
            seed: 0,
            at: [0.0, 0.0],
            yaw_deg: 0.0,
            parts: Vec::new(),
            materials: Materials::default(),
            sink: 0.15,
        }
    }
}

/// The material names the parts use: `starter/<name>`, `dev` or `shad:<path>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Materials {
    pub wall: String,
    pub floor: String,
    pub trim: String,
    pub rock: String,
}

impl Default for Materials {
    fn default() -> Materials {
        let dev = || "dev".to_owned();
        Materials { wall: dev(), floor: dev(), trim: dev(), rock: dev() }
    }
}

impl Materials {
    fn of(&self, role: Role) -> &str {
        match role {
            Role::Wall => &self.wall,
            Role::Floor => &self.floor,
            Role::Trim => &self.trim,
            Role::Rock => &self.rock,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Face {
    pub ring: Vec<[f32; 3]>,
    pub material: String,
}

/// One convex hull of an instance: faces to draw, planes to collide with.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Hull {
    pub faces: Vec<Face>,
    pub planes: Vec<[f32; 4]>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Instance {
    pub id: String,
    pub hulls: Vec<Hull>,
}

impl Instance {
    fn summary(&self) -> Value {
        json!({
            "id": self.id,
            "hulls": self.hulls.len(),
            "faces": self.hulls.iter().map(|h| h.faces.len()).sum::<usize>(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Bounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

/// What a build measured.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub parts: usize,
    pub instances: usize,
    pub hulls: usize,
    pub faces: usize,
    pub bounds: Bounds,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    pub instances: Vec<Instance>,
    pub report: Report,
}

fn finite(name: &str, values: &[f32]) -> Result<(), String> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(format!("{name}: numbers must be finite"))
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
    if spec.parts.is_empty() {
        return Err("parts: name at least one part".to_owned());
    }
    if spec.parts.len() > MAX_PARTS {
        return Err(format!(
            "parts: {} parts is over the most a spec builds, {MAX_PARTS}",
            spec.parts.len()
        ));
    }
    finite("at", &spec.at)?;
    finite("yaw_deg", &[spec.yaw_deg, spec.sink])?;
    if spec.at.iter().any(|v| v.abs() > 1.0e5) {
        return Err("at: within 100000 wu of the origin".to_owned());
    }
    if !(0.0..=3.0).contains(&spec.sink) {
        return Err("sink: 0 to 3 wu".to_owned());
    }
    let m = &spec.materials;
    for (what, name) in [("wall", &m.wall), ("floor", &m.floor), ("trim", &m.trim), ("rock", &m.rock)] {
        if name.is_empty() || name.len() > 128 {
            return Err(format!("materials.{what}: 1 to 128 characters"));
        }
    }
    for (i, part) in spec.parts.iter().enumerate() {
        part.check().map_err(|e| format!("parts[{i}] ({}): {e}", part.name()))?;
    }
    Ok(())
}

/// The seed as the noise's 32 bits.
fn fold(seed: u64) -> u32 {
    (seed ^ (seed >> 32)) as u32
}

/// A broad submerged shelf. A single convex support avoids wheel contacts
/// with the side walls of a succession of abutting floor slabs.
pub(super) fn seabed(x: f32, side: f32, island: bool) -> Result<Hull, String> {
    use agent_proto::hot::{BEACH_SAND, COAST_BOUNDS, ISLAND_HALF, ISLAND_V, SHOAL_Z};
    let (x, side, top) = (f64::from(x), f64::from(side), f64::from(SHOAL_Z));
    let near = f64::from(COAST_BOUNDS[3]);
    let far = if island { f64::from(ISLAND_V - ISLAND_HALF) } else { near + 16. };
    let outer = if island { f64::from(ISLAND_V + ISLAND_HALF) } else { far };
    let limit = outer + 48.;
    let mut poly = parts::Poly::cuboid(
        [x, side * (near + limit) * 0.5, top - 8.], 0.,
        [112., (limit - near) * 0.5, 8.],
    );
    // Clip a fan of tangent planes around the end of the sandbank. Keep
    // the whole width up to landfall, then curve the shoulders beyond it.
    // Six units of run per unit of depth soften the transition to open sea.
    let radius = if island { 30. } else { 14. };
    for i in -5..=5 {
        let (u, v) = (f64::from(i) * std::f64::consts::PI / 10.).sin_cos();
        let d = x * u + (64. - radius) * u.abs() + (outer - radius) * v + radius;
        let len = 37_f64.sqrt();
        poly = poly.clip([u / len, side * v / len, 6. / len], (d + 6. * top) / len)
            .ok_or("seabed clip removed the whole shelf")?;
    }
    if island {
        // The beach apron meets the shelf at the near edge, then sinks
        // through it at the outer perimeter to hide the square tile seam.
        let run = f64::from(agent_proto::hot::ISLAND_BED_RUN);
        let len = run.hypot(1.);
        poly = poly.clip([0., side / len, run / len], (far + run * top) / len)
            .ok_or("island clip removed the whole shelf")?;
    }
    let solid = Solid { poly, role: Role::Floor };
    hull(&solid, &Materials { floor: BEACH_SAND.into(), ..Default::default() })
}

/// A peninsula's spit of sand, one convex slice per pair of `sections`
/// (world centre, crown half width). The crown is level at `top`. Each
/// side shelves into the sea at one in `run`, down to a unit below the
/// shoal, and neighbouring slices share their crown corners and a
/// vertical joint on the bisector of their bend. Both end slices ramp
/// down at one in six past the last section, burying themselves in the
/// rising beaches.
pub(super) fn causeway(sections: &[([f32; 2], f32)], top: f32, run: f32) -> Result<Vec<Hull>, String> {
    use agent_proto::hot::{BEACH_SAND, SHOAL_Z};
    if sections.len() < 2 {
        return Err("a causeway needs two sections".into());
    }
    let unit = |v: [f64; 2]| {
        let l = v[0].hypot(v[1]);
        [v[0] / l, v[1] / l]
    };
    let dot = |a: [f64; 2], b: [f64; 2]| a[0] * b[0] + a[1] * b[1];
    let points: Vec<([f64; 2], f64)> = sections
        .iter()
        .map(|&([u, v], h)| ([f64::from(u), f64::from(v)], f64::from(h)))
        .collect();
    let (top, run, bottom) = (f64::from(top), f64::from(run), f64::from(SHOAL_Z) - 1.);
    let last = points.len() - 1;
    let along = |i: usize| unit([points[i + 1].0[0] - points[i].0[0], points[i + 1].0[1] - points[i].0[1]]);
    let axis = |k: usize| match k {
        0 => along(0),
        k if k == last => along(last - 1),
        k => unit([along(k - 1)[0] + along(k)[0], along(k - 1)[1] + along(k)[1]]),
    };
    let corner = |k: usize, sign: f64| {
        let a = axis(k);
        let (c, h) = points[k];
        [c[0] + sign * a[1] * h, c[1] - sign * a[0] * h]
    };
    let ramp = 6. * (top - bottom);
    let widest = points.iter().map(|p| p.1).fold(0., f64::max);
    let mut hulls = Vec::with_capacity(last);
    for i in 0..last {
        let (p, q) = (points[i].0, points[i + 1].0);
        let d = along(i);
        let length = (q[0] - p[0]).hypot(q[1] - p[1]);
        let mut poly = parts::Poly::cuboid(
            [(p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5, (top + bottom) * 0.5],
            d[1].atan2(d[0]),
            [length * 0.5 + ramp + 1., widest + run * (top - bottom) + 1., (top - bottom) * 0.5],
        );
        let mut cuts = Vec::new();
        if i == 0 {
            cuts.push(([-d[0] / 6., -d[1] / 6., 1.], top - dot(d, p) / 6.));
        } else {
            let a = axis(i);
            cuts.push(([-a[0], -a[1], 0.], -dot(a, p)));
        }
        if i + 1 == last {
            cuts.push(([d[0] / 6., d[1] / 6., 1.], top + dot(d, q) / 6.));
        } else {
            let a = axis(i + 1);
            cuts.push(([a[0], a[1], 0.], dot(a, q)));
        }
        for sign in [1., -1.] {
            let (from, to) = (corner(i, sign), corner(i + 1, sign));
            let e = unit([to[0] - from[0], to[1] - from[1]]);
            let out = [sign * e[1], -sign * e[0]];
            cuts.push(([out[0] / run, out[1] / run, 1.], top + dot(out, from) / run));
        }
        for (normal, d) in cuts {
            poly = poly.clip(normal, d).ok_or("causeway clip removed a whole slice")?;
        }
        let solid = Solid { poly, role: Role::Floor };
        hulls.push(hull(&solid, &Materials { floor: BEACH_SAND.into(), ..Default::default() })?);
    }
    Ok(hulls)
}

/// A box hull centred at `centre`, turned `yaw` radians about z, with half
/// sizes `half` along its own axes, every face of `material`.
pub fn cuboid(centre: [f32; 3], yaw: f32, half: [f32; 3], material: &str) -> Result<Hull, String> {
    let v = |a: [f32; 3]| a.map(f64::from);
    let solid = Solid { poly: parts::Poly::cuboid(v(centre), f64::from(yaw), v(half)), role: Role::Wall };
    hull(&solid, &Materials { wall: material.to_owned(), ..Default::default() })
}

fn hull(solid: &Solid, materials: &Materials) -> Result<Hull, String> {
    let material = materials.of(solid.role);
    let mut faces = Vec::with_capacity(solid.poly.faces.len());
    for ring in &solid.poly.faces {
        if ring.iter().flatten().any(|v| !v.is_finite() || v.abs() > 1.0e6) {
            return Err("it left the world".to_owned());
        }
        faces.push(Face {
            ring: ring.iter().map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect(),
            material: material.to_owned(),
        });
    }
    let planes = solid.poly.planes().iter().map(|p| [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32]).collect();
    Ok(Hull { faces, planes })
}

/// Builds the instances of `spec`, ids `"<prefix>:<part>"`, or
/// `"<prefix>:<part>.<k>"` for a part of over 16 hulls. Without a `ground`
/// every ground height is 0.
pub fn build(spec: &Spec, prefix: &str, ground: Option<&Ground>) -> Result<Built, String> {
    validate(spec, prefix)?;
    if let Some(g) = ground {
        g.check()?;
    }
    let ctx = Ctx {
        frame: Frame {
            at: [f64::from(spec.at[0]), f64::from(spec.at[1])],
            yaw: f64::from(spec.yaw_deg).to_radians(),
        },
        sink: f64::from(spec.sink),
        seed: fold(spec.seed),
        probe: Probe(ground),
    };
    let mut instances = Vec::new();
    let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for (i, part) in spec.parts.iter().enumerate() {
        let at = |e: String| format!("parts[{i}] ({}): {e}", part.name());
        let solids = parts::solids(part, i, &ctx).map_err(at)?;
        for solid in &solids {
            for p in solid.poly.points() {
                for k in 0..3 {
                    min[k] = min[k].min(p[k]);
                    max[k] = max[k].max(p[k]);
                }
            }
        }
        let split = solids.len() > MAX_HULLS;
        for (k, chunk) in solids.chunks(MAX_HULLS).enumerate() {
            let id = if split { format!("{prefix}:{i}.{k}") } else { format!("{prefix}:{i}") };
            let hulls = chunk
                .iter()
                .map(|s| hull(s, &spec.materials))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("parts[{i}] ({}): {e}", part.name()))?;
            instances.push(Instance { id, hulls });
        }
    }
    let hulls = instances.iter().map(|i| i.hulls.len()).sum();
    let faces = instances.iter().flat_map(|i| &i.hulls).map(|h| h.faces.len()).sum();
    let report = Report {
        parts: spec.parts.len(),
        instances: instances.len(),
        hulls,
        faces,
        bounds: Bounds {
            min: [min[0] as f32, min[1] as f32, min[2] as f32],
            max: [max[0] as f32, max[1] as f32, max[2] as f32],
        },
    };
    Ok(Built { instances, report })
}

/// The `world.instance.set` params for `built`, 16 instances a call.
pub fn wire(built: &Built, epoch: u64) -> Vec<Value> {
    built
        .instances
        .chunks(CHUNK)
        .map(|chunk| json!({"instances": chunk, "epoch": epoch}))
        .collect()
}

/// `director.site`: builds, and with a `link` applies. Answers
/// `{report, instances}` and, applied, `{applied, removed, ground, game}`.
pub fn run(link: Option<&mut dyn GameLink>, spec: &Spec, prefix: &str) -> Result<Value, Fail> {
    validate(spec, prefix).map_err(Fail::Invalid)?;
    let Some(link) = link else {
        let built = build(spec, prefix, None).map_err(Fail::Invalid)?;
        return Ok(answer(&built));
    };
    if !link.has(EDIT_MAP) || !link.has(INSTANCE_SET) {
        return Err(Fail::Game(format!(
            "the paired game does not list {EDIT_MAP} and {INSTANCE_SET}"
        )));
    }
    let map = link.call(EDIT_MAP, json!({})).map_err(Fail::Game)?;
    let epoch = map["epoch"]
        .as_u64()
        .ok_or_else(|| Fail::Game(format!("{EDIT_MAP} answered no epoch")))?;
    // A site set before under this prefix would be read as ground.
    let removed = remove_old(link, prefix, epoch)?;
    let ground = if link.has(WORLD_GROUND) {
        Some(read_ground(link, spec, prefix)?)
    } else {
        None
    };
    let built = build(spec, prefix, ground.as_ref()).map_err(Fail::Invalid)?;
    let calls = wire(&built, epoch);
    let mut replies = Vec::with_capacity(calls.len());
    for (n, call) in calls.iter().enumerate() {
        let reply = link.call(INSTANCE_SET, call.clone()).map_err(|e| {
            Fail::Game(format!("{e} (after {n} of {} calls)", calls.len()))
        })?;
        replies.push(reply);
    }
    let mut v = answer(&built);
    v["applied"] = json!(built.instances.len());
    v["removed"] = json!(removed);
    v["ground"] = json!(ground.is_some());
    v["game"] = Value::Array(replies);
    Ok(v)
}

fn answer(built: &Built) -> Value {
    json!({
        "report": built.report,
        "instances": built.instances.iter().map(Instance::summary).collect::<Vec<_>>(),
    })
}

/// Removes the instances the game holds under `<prefix>:`; how many.
fn remove_old(link: &mut dyn GameLink, prefix: &str, epoch: u64) -> Result<usize, Fail> {
    if !link.has(INSTANCES) || !link.has(INSTANCE_REMOVE) {
        return Ok(0);
    }
    let reply = link.call(INSTANCES, json!({})).map_err(Fail::Game)?;
    let stem = format!("{prefix}:");
    let ids: Vec<String> = reply["instances"]
        .as_array()
        .map(|all| {
            all.iter()
                .filter_map(|i| i["id"].as_str())
                .filter(|id| id.starts_with(&stem))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    for chunk in ids.chunks(256) {
        link.call(INSTANCE_REMOVE, json!({"ids": chunk, "epoch": epoch})).map_err(Fail::Game)?;
    }
    Ok(ids.len())
}

/// The live ground over the spec's bounding rectangle at 1 wu, read in
/// tiles of 65 x 65 samples.
fn read_ground(link: &mut dyn GameLink, spec: &Spec, prefix: &str) -> Result<Ground, Fail> {
    let flat = build(spec, prefix, None).map_err(Fail::Invalid)?;
    let (lo, hi) = (flat.report.bounds.min, flat.report.bounds.max);
    let x0 = lo[0].floor() - 1.0;
    let y0 = lo[1].floor() - 1.0;
    let nx = (hi[0].ceil() + 1.0 - x0) as usize + 1;
    let ny = (hi[1].ceil() + 1.0 - y0) as usize + 1;
    Ground::read(link, [x0, y0], [nx, ny], true)
}


/// Place a straight site on a chord of the road. The shear keeps both ends
/// in planes of constant x, so a bend leaves no wedge between wall panels.
/// Apply the inverse transpose to the collision normals and keep them unit.
pub fn place_on_chord(
    instances: &mut [Instance],
    origin: [f32; 3],
    slope: [f32; 2],
) {
    let [x, y, z] = origin;
    let [dy, dz] = slope;
    for hull in instances.iter_mut().flat_map(|i| &mut i.hulls) {
        for p in hull.faces.iter_mut().flat_map(|f| &mut f.ring) {
            p[1] += y + dy * p[0];
            p[2] += z + dz * p[0];
            p[0] += x;
        }
        for plane in &mut hull.planes {
            let [a, b, c, d] = *plane;
            let a = a - dy * b - dz * c;
            let d = d + a * x + b * y + c * z;
            let len = a.hypot(b).hypot(c);
            *plane = [a, b, c, d].map(|v| v / len);
        }
    }
}

#[cfg(test)]
mod tests;
