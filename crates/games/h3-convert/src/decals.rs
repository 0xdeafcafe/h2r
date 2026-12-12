//! Halo 3's scenario decals as projected geometry in the structure
//! (docs/games/h3/decals.md).
//!
//! A structure BSP lists its decals (`sbsp.runtime_decals`: a palette
//! index into the scenario's `decal_palette`, a rotation and a position).
//! Each palette entry is a `decs` whose `decal_system` elements each hold
//! a render method of the `rmd ` family (`shaders\decal`) inline, with the
//! decal's size and its projection angles. default.xex builds a decal at
//! load (0x8222efd8 over each cluster's decals, 0x8222f218 for one):
//!
//! | Step | default.xex | Here |
//! |---|---|---|
//! | Frame | rotation to a matrix (0x8209d0d0); projected along minus its up, minus its forward the decal's up | [`Basis::of`] |
//! | Find the surface | a ray from [`RAY_BACK`] behind the position along the projection, `runtime_maximum_radius` long (0x8222f808) | [`project`]: the nearest facing render triangle the ray meets |
//! | Size | `radius` (a random pick in its range) high, times `runtime_bitmap_aspect` wide (0x82230150) | the range's middle |
//! | Coordinates | `u = left / (2 width) + 0.5`, `v = up / (2 height) + 0.5` about the hit (0x82231038) | the same, per vertex |
//! | Surfaces | those near the hit within `cull_angle` of facing the projection (0x8222e0a8), clipped to the rectangle | the render triangles, clipped in `u, v` |
//!
//! The geometry is the level's render triangles (Halo 3 clips its
//! collision surfaces), so every vertex takes the lighting coordinates of
//! the surface it lies on: the decal is lit as that surface is.

use std::collections::BTreeMap;
use std::io::{Read, Seek};

use h1_convert::structure as h1s;
use h3_map::tag::Struct;
use h3_map::{FourCc, H3Map, TagId};
use h3_tags::shader::Family;

use crate::shader::{self, Chart, RenderMethod, Stored};
use crate::{Result, invalid};

/// The group of a decal system.
pub const GROUP: &str = "decs";

/// How far behind its position a decal's ray starts, along the
/// projection: the `f32` at default.xex 0x820349a8 (0x3f2f3e8a), read by
/// 0x8222f808.
pub const RAY_BACK: f32 = f32::from_bits(0x3f2f_3e8a);

/// `decs.flags` bit 0: a random rotation about the projection.
pub const RANDOM_ROTATION: u32 = 1 << 0;
/// `decs.flags` bits 1 and 2: a random mirror of `u`, of `v`.
pub const RANDOM_MIRROR: u32 = 0b110;
/// `decs.flags` bit 5: only the hit surface's material.
pub const SINGLE_MATERIAL: u32 = 1 << 5;
/// `decs.flags` bit 7: not on the structure.
pub const NOT_STRUCTURE: u32 = 1 << 7;
/// `decs.flags` bit 8: not on instanced geometry.
pub const NOT_INSTANCES: u32 = 1 << 8;

/// The picks the [`Family::Decal`] family draws: category and the options
/// it covers. A category not listed takes any option; what is lost of
/// those is [`render_pass_loss`] and [`approximations`].
pub const DECAL: &[(&str, &[&str])] = &[
    ("albedo", &["diffuse_only", "change_color"]),
    ("blend_mode", &["opaque", "additive", "multiply", "alpha_blend", "double_multiply", "pre_multiplied_alpha"]),
    ("bump_mapping", &["leave", "standard", "standard_mask"]),
    ("tinting", &["none", "fully_modulated"]),
];

/// What a `pre_lighting` decal of `blend_mode` loses by being drawn after
/// the surface's light, or `None` when the draw is the pre-lighting one.
///
/// Halo 3 blends a pre-lighting decal into the albedo (and normal)
/// buffers, then lights the result once. The surface and the decal here
/// share the same lightmap coordinates and the lighting is linear in the
/// albedo, so `lit(A * D) = lit(A) * D` and `lit(D)` over `A` replaced
/// by `D`: `multiply`, `double_multiply` (the frame multiplied by the
/// albedo's gamma-2 root, `standard.wgsl`) and `opaque` come out the
/// same. A mix (`alpha_blend`), a sum (`additive`) and a premultiplied
/// mix are taken in the frame's tone-mapped gamma space after lighting,
/// where `lit(mix(A, D, a))` would be taken in linear light; the frame
/// cannot be read inside the sorted pass (fixed-function blend only), so
/// a mid-alpha decal's edge is lighter than retail's.
pub fn render_pass_loss(picks: &[(String, String)]) -> Option<&'static str> {
    let pick = |c: &str| picks.iter().find(|(pc, _)| pc == c).map_or("", |(_, o)| o.as_str());
    if pick("render_pass") != "pre_lighting" {
        return None;
    }
    match pick("blend_mode") {
        "alpha_blend" | "additive" | "pre_multiplied_alpha" => Some(
            "render_pass: a pre_lighting mix or sum is blended in the frame's tone-mapped gamma space after lighting, not in linear albedo before it (a partly transparent decal reads lighter)",
        ),
        _ => None,
    }
}

/// The family that draws a decal's render method with `picks`, or why
/// none does (the first category it does not cover).
pub fn family(picks: &[(String, String)]) -> std::result::Result<Family, String> {
    for (category, allowed) in DECAL {
        let picked = picks.iter().find(|(c, _)| c == category).map_or("", |(_, o)| o.as_str());
        if !allowed.contains(&picked) {
            return Err(format!("{category}={picked}"));
        }
    }
    // The two options are each one albedo entry point of the family: a
    // change colour decal tinted too is neither.
    let pick = |c: &str| picks.iter().find(|(pc, _)| pc == c).map_or("", |(_, o)| o.as_str());
    if pick("albedo") == "change_color" && pick("tinting") == "fully_modulated" {
        return Err("albedo=change_color with tinting=fully_modulated".into());
    }
    Ok(Family::Decal)
}

/// What the family draws of `picks` as a simpler option.
pub fn approximations(picks: &[(String, String)]) -> Vec<&'static str> {
    let mut out = Vec::new();
    if picks.iter().any(|(c, o)| c == "bump_mapping" && o == "standard_mask") {
        out.push("bump_mapping=standard_mask: drawn as standard (the mask not read)");
    }
    if picks.iter().any(|(c, o)| c == "render_pass" && o == "post_lighting") {
        out.push("render_pass=post_lighting: lit by the surface's light as pre_lighting is");
    }
    out
}

/// A decal system: its first element's render method and shape.
#[derive(Clone, Debug, PartialEq)]
pub struct System {
    /// The `decs` path.
    pub path: String,
    /// `decs.flags`.
    pub flags: u32,
    /// The first `decal_system` element's render method.
    pub method: RenderMethod,
    /// Its family, or why none draws it.
    pub family: std::result::Result<Family, String>,
    pub shape: Shape,
    /// `distance_fade_range`: start and end.
    pub fade: [f32; 2],
    /// Why the system is drawn with less than it has (named losses).
    pub lost: Vec<String>,
}

/// A decal's size and projection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Half the height (`radius`).
    pub radius: f32,
    /// Width over height (`runtime_bitmap_aspect`).
    pub aspect: f32,
    /// `clamp_angle` and `cull_angle`, degrees.
    pub clamp: f32,
    pub cull: f32,
    /// `runtime_maximum_radius`: the ray's length and the surfaces' reach.
    pub reach: f32,
    /// Only the hit surface's material ([`SINGLE_MATERIAL`]).
    pub single_material: bool,
}

/// Reads decal system `id`.
pub fn system<R: Read + Seek>(m: &mut H3Map<R>, id: TagId) -> Result<System> {
    read(m, id, 0)
}

/// Every `decal_system` element of decal system `id`, each as a [`System`]
/// (an effect's decal draws them all, `effects::decal`); the "more
/// elements" loss is [`system`]'s alone.
pub fn elements<R: Read + Seek>(m: &mut H3Map<R>, id: TagId) -> Result<Vec<System>> {
    let n = m.read_typed(id)?.root.block("decal_system").map_or(0, <[Struct]>::len);
    (0..n).map(|i| read(m, id, i)).collect()
}

fn read<R: Read + Seek>(m: &mut H3Map<R>, id: TagId, index: usize) -> Result<System> {
    let path = m.tag_name(id).ok_or_else(|| invalid("a decal system with no name"))?.to_owned();
    let tag = m.read_typed(id)?;
    let root = &tag.root;
    let flags = root.int("flags").unwrap_or(0) as u32;
    let systems = root.block("decal_system").unwrap_or(&[]);
    let first = systems.get(index).ok_or_else(|| invalid(format!("{path}: no decal_system element {index}")))?;
    let group = FourCc::new(GROUP).expect("fourcc");
    let method = shader::read_method(m, group, first)?;
    let range = |name: &str| -> [f32; 2] {
        let f = first.floats(name).unwrap_or(&[]);
        [f.first().copied().unwrap_or(0.0), f.get(1).copied().unwrap_or(0.0)]
    };
    let radius = range("radius");
    let mut lost = Vec::new();
    if index == 0 && systems.len() > 1 {
        lost.push(format!("{} more decal_system element(s): only the first is drawn", systems.len() - 1));
    }
    if radius[0] != radius[1] {
        lost.push(format!("radius {}..{}: drawn at the middle (default.xex picks at random)", radius[0], radius[1]));
    }
    if flags & (RANDOM_ROTATION | RANDOM_MIRROR) != 0 {
        lost.push("a random rotation or mirror: drawn as placed".into());
    }
    let animated = first
        .block("parameters")
        .unwrap_or(&[])
        .iter()
        .any(|p| !p.block("animated_parameters").unwrap_or(&[]).is_empty());
    let mut family = family(&method.picks);
    if animated && family.is_ok() {
        // An animated parameter (Riverworld's datedecal: its frame by
        // the date) changes what is drawn; none is evaluated.
        family = Err("an animated parameter (a function of time or date)".into());
    }
    let fade = root.floats("distance_fade_range").unwrap_or(&[]);
    Ok(System {
        path,
        flags,
        family,
        shape: Shape {
            radius: 0.5 * (radius[0] + radius[1]),
            aspect: first.float("runtime_bitmap_aspect").unwrap_or(1.0),
            clamp: first.float("clamp_angle").unwrap_or(0.0),
            cull: first.float("cull_angle").unwrap_or(90.0),
            reach: root.float("runtime_maximum_radius").unwrap_or(radius[1]),
            single_material: flags & SINGLE_MATERIAL != 0,
        },
        fade: [fade.first().copied().unwrap_or(0.0), fade.get(1).copied().unwrap_or(0.0)],
        method,
        lost,
    })
}

/// The stored material of decal system `id` drawn through `chart`, and
/// what it draws as a simpler option.
pub fn stored<R: Read + Seek>(m: &mut H3Map<R>, id: TagId, chart: Chart) -> std::result::Result<(Stored, Vec<String>), String> {
    let s = system(m, id).map_err(|e| e.to_string())?;
    let family = s.family.clone()?;
    let mut out = shader::stored(family, &s.method.picks, &s.method.params, chart);
    out.shader.fade = Some(s.fade);
    let lost = render_pass_loss(&s.method.picks)
        .into_iter()
        .chain(approximations(&s.method.picks))
        .chain(shader::value_approximations(&s.method.params))
        .map(str::to_owned)
        .chain(s.lost)
        .collect();
    Ok((out, lost))
}

/// The decal system of `path` in `m`, case folded.
pub fn find<R: Read + Seek>(m: &H3Map<R>, path: &str) -> Option<TagId> {
    m.find_tag(path, FourCc::new(GROUP).expect("fourcc"))
}

/// The scenario's decal palette: each entry's decal system, `None` for
/// an entry with none.
pub fn palette<R: Read + Seek>(m: &H3Map<R>, scnr: &Struct) -> Vec<Option<TagId>> {
    scnr.block("decal_palette")
        .unwrap_or(&[])
        .iter()
        .map(|e| e.tag_ref("decal").filter(|r| !r.datum.is_none()).map(|r| r.datum).filter(|&id| m.tag_name(id).is_some()))
        .collect()
}

/// One decal of a structure BSP (`sbsp.runtime_decals`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub palette: i16,
    /// A quaternion, `i, j, k, w`.
    pub rotation: [f32; 4],
    pub position: [f32; 3],
}

/// The decals structure BSP `sbsp` lists.
pub fn placed(sbsp: &Struct) -> Vec<Placed> {
    sbsp.block("runtime_decals")
        .unwrap_or(&[])
        .iter()
        .map(|d| {
            let f = |name: &str, k: usize| d.floats(name).and_then(|v| v.get(k).copied()).unwrap_or(0.0);
            Placed {
                palette: d.int("palette_index").unwrap_or(-1) as i16,
                rotation: [f("rotation", 0), f("rotation", 1), f("rotation", 2), f("rotation", 3)],
                position: [f("position", 0), f("position", 1), f("position", 2)],
            }
        })
        .collect()
}

type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(a: V3) -> Option<V3> {
    let l = dot(a, a).sqrt();
    (l > 1e-12).then(|| scale(a, 1.0 / l))
}

/// Unpacks Halo 2's 11:11:10 unit vector ([`crate::structure::pack_normal`]).
pub fn unpack_normal(w: u32) -> V3 {
    let s = |v: u32, bits: u32, k: f32| (((v << (32 - bits)) as i32) >> (32 - bits)) as f32 / k;
    let n = [s(w & 0x7ff, 11, 1023.0), s((w >> 11) & 0x7ff, 11, 1023.0), s(w >> 22, 10, 511.0)];
    unit(n).unwrap_or([0.0, 0.0, 1.0])
}

/// A decal's frame: the projection and the two axes of its rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Basis {
    /// The projection: minus the rotation's up.
    pub along: V3,
    /// Across, `u`: (minus forward) cross the projection.
    pub u: V3,
    /// Up the bitmap, `v`: the projection cross `u`.
    pub v: V3,
}

impl Basis {
    /// The frame of quaternion `q` (`i, j, k, w`), as default.xex's
    /// 0x8209d0d0 makes its rows (forward, left, up) and 0x8222f218 its
    /// axes; `None` for a degenerate rotation.
    pub fn of(q: [f32; 4]) -> Option<Self> {
        let [x, y, z, w] = q;
        let n = x * x + y * y + z * z + w * w;
        if n <= 1e-12 {
            return None;
        }
        let s = 2.0 / n;
        let forward = [1.0 - s * (y * y + z * z), s * (x * y + w * z), s * (x * z - w * y)];
        let up = [s * (x * z + w * y), s * (y * z - w * x), 1.0 - s * (x * x + y * y)];
        let along = unit(scale(up, -1.0))?;
        let u = unit(cross(scale(forward, -1.0), along))?;
        let v = cross(along, u);
        Some(Self { along, u, v })
    }
}

/// One source mesh the decals may land on.
pub struct Target<'a> {
    pub mesh: &'a h1s::Mesh,
    pub material: u16,
    /// The mesh's lightmap coordinates name per-vertex atlas texels, so
    /// a new vertex takes its nearest corner's instead of a blend.
    pub per_vertex: bool,
}

/// One decal's geometry on one source mesh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Piece {
    /// The [`Target`] it lies on.
    pub target: usize,
    pub vertices: Vec<h1s::Vertex>,
    pub triangles: Vec<[u32; 3]>,
}

/// Why a decal made no geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Miss {
    /// A degenerate rotation.
    NoFrame,
    /// Its ray meets no surface it may land on.
    NoSurface,
}

/// A clipped polygon's corner: barycentric weights on its source
/// triangle and the decal coordinates.
#[derive(Clone, Copy, Debug)]
struct Corner {
    b: [f32; 3],
    uv: [f32; 2],
}

fn lerp(a: Corner, b: Corner, t: f32) -> Corner {
    Corner {
        b: std::array::from_fn(|k| a.b[k] + (b.b[k] - a.b[k]) * t),
        uv: std::array::from_fn(|k| a.uv[k] + (b.uv[k] - a.uv[k]) * t),
    }
}

/// Clips `poly` to `0 <= u, v <= 1` (Sutherland-Hodgman).
fn clip(mut poly: Vec<Corner>) -> Vec<Corner> {
    let planes: [(usize, f32, f32); 4] = [(0, 1.0, 0.0), (0, -1.0, 1.0), (1, 1.0, 0.0), (1, -1.0, 1.0)];
    for (axis, sign, offset) in planes {
        if poly.is_empty() {
            break;
        }
        let d = |c: &Corner| sign * c.uv[axis] + offset;
        let mut out = Vec::with_capacity(poly.len() + 2);
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            let (da, db) = (d(&a), d(&b));
            if da >= 0.0 {
                out.push(a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                out.push(lerp(a, b, da / (da - db)));
            }
        }
        poly = out;
    }
    poly
}

/// The nearest hit of the ray `from + t dir`, `0 <= t <= len`, on
/// triangle `[a, b, c]`, either side.
fn ray_hit(from: V3, dir: V3, len: f32, [a, b, c]: [V3; 3]) -> Option<f32> {
    let (e1, e2) = (sub(b, a), sub(c, a));
    let p = cross(dir, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let s = sub(from, a);
    let u = dot(s, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(dir, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(e2, q) * inv;
    (0.0..=len).contains(&t).then_some(t)
}

/// Projects one decal of `shape` at `at` onto `targets` (those `eligible`
/// says it may land on): the ray finds the surface, then every facing
/// triangle near the hit is clipped to the decal's rectangle
/// (docs/games/h3/decals.md, "Geometry").
pub fn project(shape: &Shape, at: &Placed, targets: &[Target], eligible: &dyn Fn(usize) -> bool) -> std::result::Result<Vec<Piece>, Miss> {
    let basis = Basis::of(at.rotation).ok_or(Miss::NoFrame)?;
    let d = basis.along;
    let cull = shape.cull.to_radians().cos() - 1e-4;
    let corners = |t: &Target, tri: [u32; 3]| tri.map(|i| t.mesh.vertices[i as usize].position);
    let facing = |t: &Target, tri: [u32; 3]| {
        let n = tri.iter().fold([0.0; 3], |s, &i| add(s, unpack_normal(t.mesh.vertices[i as usize].frame[0])));
        unit(n).map_or(-1.0, |n| -dot(n, d))
    };

    // The surface: the nearest facing triangle the ray meets.
    let from = sub(at.position, scale(d, RAY_BACK));
    let mut hit: Option<(f32, usize, u16)> = None;
    for (k, t) in targets.iter().enumerate().filter(|(k, _)| eligible(*k)) {
        for &tri in &t.mesh.triangles {
            if let Some(s) = ray_hit(from, d, shape.reach, corners(t, tri))
                && hit.is_none_or(|(h, ..)| s < h)
                && facing(t, tri) >= cull
            {
                hit = Some((s, k, t.material));
            }
        }
    }
    let (s, _, hit_material) = hit.ok_or(Miss::NoSurface)?;
    let centre = add(from, scale(d, s));
    let (half_u, half_v) = (shape.radius * shape.aspect, shape.radius);
    let near = (half_u * half_u + half_v * half_v).sqrt() + 2.0 * shape.reach;
    let (cos_clamp, sin_clamp) = (shape.clamp.to_radians().cos(), shape.clamp.to_radians().sin());

    // A vertex's decal coordinates: projected onto the decal's plane
    // along the projection, turned to within the clamp angle of the
    // vertex's normal.
    let uv_of = |p: V3, n: V3| -> [f32; 2] {
        let c0 = -dot(n, d);
        let mut toward = scale(d, -1.0);
        if c0 < cos_clamp
            && let Some(perp) = unit(sub(toward, scale(n, c0)))
        {
            toward = add(scale(n, cos_clamp), scale(perp, sin_clamp));
        }
        let eff = scale(toward, -1.0);
        let denom = dot(eff, d).max(1e-3);
        let r = sub(p, centre);
        let flat = sub(r, scale(eff, dot(r, d) / denom));
        [dot(flat, basis.u) / (2.0 * half_u) + 0.5, dot(flat, basis.v) / (2.0 * half_v) + 0.5]
    };

    let mut out: Vec<Piece> = Vec::new();
    for (k, t) in targets.iter().enumerate().filter(|(k, _)| eligible(*k)) {
        if shape.single_material && t.material != hit_material {
            continue;
        }
        let mut piece = Piece { target: k, ..Default::default() };
        for &tri in &t.mesh.triangles {
            let p = corners(t, tri);
            // Near the hit: the triangle's box against the reach.
            let close = (0..3).all(|a| {
                let lo = p.iter().map(|v| v[a]).fold(f32::MAX, f32::min);
                let hi = p.iter().map(|v| v[a]).fold(f32::MIN, f32::max);
                lo <= centre[a] + near && hi >= centre[a] - near
            });
            if !close || facing(t, tri) < cull {
                continue;
            }
            let verts = tri.map(|i| &t.mesh.vertices[i as usize]);
            let n = verts.map(|v| unpack_normal(v.frame[0]));
            let poly: Vec<Corner> = (0..3)
                .map(|i| Corner { b: std::array::from_fn(|j| f32::from(u8::from(i == j))), uv: uv_of(p[i], n[i]) })
                .collect();
            let poly = clip(poly);
            if poly.len() < 3 {
                continue;
            }
            let at_b = |b: [f32; 3]| (0..3).fold([0.0; 3], |s, i| add(s, scale(p[i], b[i])));
            if poly.iter().all(|c| dot(sub(at_b(c.b), centre), d).abs() > shape.reach) {
                continue;
            }
            let first = piece.vertices.len() as u32;
            for c in &poly {
                piece.vertices.push(vertex(c, &verts, &basis, t.per_vertex));
            }
            for i in 1..poly.len() as u32 - 1 {
                piece.triangles.push([first, first + i, first + i + 1]);
            }
        }
        if !piece.triangles.is_empty() {
            out.push(piece);
        }
    }
    Ok(out)
}

/// The vertex at corner `c` of a source triangle: position, normal and
/// lightmap coordinates blended from its corners (the nearest corner's
/// coordinates when they name per-vertex texels), the decal coordinates,
/// and a tangent frame along the decal's `u` and `v`.
fn vertex(c: &Corner, verts: &[&h1s::Vertex; 3], basis: &Basis, per_vertex: bool) -> h1s::Vertex {
    let b = c.b;
    let position = (0..3).fold([0.0; 3], |s, i| add(s, scale(verts[i].position, b[i])));
    let normal = unit((0..3).fold([0.0; 3], |s, i| add(s, scale(unpack_normal(verts[i].frame[0]), b[i])))).unwrap_or(scale(basis.along, -1.0));
    let along = |a: V3, fallback: V3| unit(sub(a, scale(normal, dot(a, normal)))).unwrap_or(fallback);
    let tangent = along(basis.u, basis.u);
    let binormal = along(basis.v, cross(normal, tangent));
    let lightmap = if per_vertex {
        let near = (0..3).max_by(|&i, &j| b[i].total_cmp(&b[j])).unwrap_or(0);
        verts[near].lightmap
    } else {
        (0..3).fold([0.0; 2], |s, i| [s[0] + verts[i].lightmap[0] * b[i], s[1] + verts[i].lightmap[1] * b[i]])
    };
    let n = crate::structure::pack_normal(normal);
    h1s::Vertex {
        position,
        frame: [n, crate::structure::pack_normal(binormal), crate::structure::pack_normal(tangent)],
        texcoord: c.uv,
        lightmap,
        incident: n,
    }
}

/// What the decals of a structure BSP became.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Decals the BSP lists.
    pub listed: usize,
    /// Decals drawn (with at least one triangle).
    pub placed: usize,
    /// Triangles made.
    pub triangles: usize,
    /// Each loss, with the decals it took: `<decs path>: why`.
    pub losses: BTreeMap<String, usize>,
}

/// Every decal of `sbsp` as projected geometry over the converted meshes
/// `meshes` (each with its material slot; the first `instances_from` are
/// the clusters', the rest the instances'), appended to them as meshes of
/// the decal's own material ([`Family::Decal`], one slot a chart, added
/// to `materials` after every other so its parts draw after the surfaces
/// they lie on).
pub fn place<R: Read + Seek>(
    m: &mut H3Map<R>,
    scnr: &Struct,
    sbsp: &Struct,
    prefix: &str,
    materials: &mut Vec<crate::structure::Material>,
    meshes: &mut Vec<(u16, h1s::Mesh)>,
    instances_from: usize,
) -> Result<Report> {
    let palette = palette(m, scnr);
    let mut systems: BTreeMap<i16, std::result::Result<System, String>> = BTreeMap::new();
    let decals = placed(sbsp);
    let mut report = Report { listed: decals.len(), ..Default::default() };
    // The meshes a decal may land on: the opaque ones.
    let opaque: Vec<bool> = meshes
        .iter()
        .map(|(mat, _)| materials.get(usize::from(*mat)).is_some_and(|x| x.part_kind == h1s::PART_KIND))
        .collect();
    let targets: Vec<Target> = meshes
        .iter()
        .map(|(mat, mesh)| Target {
            mesh,
            material: *mat,
            per_vertex: materials.get(usize::from(*mat)).is_some_and(|x| x.chart == Chart::Vertex),
        })
        .collect();
    let mut slots: BTreeMap<String, u16> = BTreeMap::new();
    let mut made: Vec<(u16, Piece)> = Vec::new();
    for at in &decals {
        let sys = systems.entry(at.palette).or_insert_with(|| {
            let id = usize::try_from(at.palette)
                .ok()
                .and_then(|i| palette.get(i).copied())
                .ok_or_else(|| format!("palette entry {}: none", at.palette))?
                .ok_or_else(|| format!("palette entry {}: no decal system", at.palette))?;
            system(m, id).map_err(|e| e.to_string())
        });
        let sys = match sys {
            Ok(s) => s,
            Err(why) => {
                *report.losses.entry(format!("decal palette {}: {why}", at.palette)).or_default() += 1;
                continue;
            }
        };
        if let Err(why) = &sys.family {
            *report.losses.entry(format!("{}: no native family ({why}); not drawn", sys.path)).or_default() += 1;
            continue;
        }
        let flags = sys.flags;
        let eligible = |k: usize| {
            opaque[k] && if k < instances_from { flags & NOT_STRUCTURE == 0 } else { flags & NOT_INSTANCES == 0 }
        };
        let pieces = match project(&sys.shape, at, &targets, &eligible) {
            Ok(p) => p,
            Err(Miss::NoFrame) => {
                *report.losses.entry(format!("{}: a degenerate rotation; not drawn", sys.path)).or_default() += 1;
                continue;
            }
            Err(Miss::NoSurface) => {
                *report.losses.entry(format!("{}: its ray meets no surface it may land on; not drawn (as in Halo 3)", sys.path)).or_default() += 1;
                continue;
            }
        };
        if pieces.is_empty() {
            *report.losses.entry(format!("{}: no surface inside its rectangle; not drawn", sys.path)).or_default() += 1;
            continue;
        }
        report.placed += 1;
        // The decal's material: made at its first decal, so the order of
        // the slots (and of their parts' draws) is the decals' order.
        let base = *slots.entry(sys.path.clone()).or_insert_with(|| {
            materials.push(crate::structure::Material {
                key: shader::chart_key(prefix, &sys.path, Chart::None),
                group: FourCc::new(GROUP).expect("fourcc"),
                part_kind: h1s::PART_KIND_DECAL,
                path: sys.path.clone(),
                native: Ok(Family::Decal),
                chart: Chart::None,
            });
            (materials.len() - 1) as u16
        });
        made.extend(pieces.into_iter().map(|p| (base, p)));
    }
    drop(targets);
    for (base, p) in made {
        let (source_mat, source) = &meshes[p.target];
        let chart = materials[usize::from(*source_mat)].chart;
        let cluster = source.cluster;
        let slot = crate::structure::chart_slot(materials, usize::from(base), chart, prefix);
        report.triangles += p.triangles.len();
        meshes.push((
            slot,
            h1s::Mesh {
                shader: materials[usize::from(slot)].key.path.clone(),
                page: None,
                cluster,
                vertices: p.vertices,
                triangles: p.triangles,
            },
        ));
    }
    Ok(report)
}

/// The scenario's decal systems a native family draws, by path: the
/// render methods whose maps the texture pack carries.
pub fn methods<R: Read + Seek>(m: &mut H3Map<R>) -> Result<Vec<(String, Stored)>> {
    let scnr_id = m.singleton(FourCc::new("scnr").expect("fourcc"))?;
    let scnr = m.read_typed(scnr_id)?;
    let mut out = Vec::new();
    for id in palette(m, &scnr.root).into_iter().flatten() {
        let Ok((s, _)) = stored(m, id, Chart::None) else { continue };
        let path = m.tag_name(id).unwrap_or_default().to_owned();
        if !out.iter().any(|(p, _): &(String, Stored)| *p == path) {
            out.push((path, s));
        }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "decals_tests.rs"]
mod tests;
