//! Level geometry (multiplayer and campaign) for the stats site:
//! `map/<stem>/map.glb`, the pre-drawn views in `map/<stem>/views/` and
//! `views.json` (docs/live/live-server/art/live-art.md, the map geometry contract).
//!
//! Runs inside the art extraction (`live_art::extract`), from the owner's own
//! disc, once per disc. The level is the structure BSP's render geometry as
//! the engine draws it: every cluster and every placed instance, through the
//! shared section decoder in `tags::structure` (docs/formats/tags/structure-bsp.md). No
//! layout is re-derived here except the scenario's BSP list (as the `bsp`
//! viewer reads it) and the BSP material element (0x20 bytes, shader
//! reference at +8, the render-model material layout; checked against the
//! disc by the ignored test, and ignored on a map where it does not hold).
//!
//! Nothing from the game is named in the code. A surface's class comes from
//! the facing of the triangle (up-facing is floor) and from generic English
//! words in its shader's tag name read at run time (`glass`, `water`, ...).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::BufReader;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use assets::ResourceFiles;
use map::{CacheType, FourCC, Map, RawPointer, TagId};
use serde::{Deserialize, Serialize};
use tags::anim::{AnimationGraph, AnimationType};
use tags::anim_sample::{Mat4, NodeTransform};
use tags::geometry::{RawSource, Section, TagView};
use level_geo::store::StructureSections;
use tags::structure::StructureRender;

use crate::live_art::{Disc, MapFile};
use crate::live_features::{Features, read_features};
pub use crate::live_layers::{Blend, Layer};
use crate::live_layers::{LayerMaterial, LayerPrim, LayerTri};
use crate::live_looks::Looks;
use crate::live_models::{self, Bone};
use crate::live_render::{self, Camera, ShadowMap, VIEWS};

/// The geometry files' format (contract `GEOMETRY_VERSION`).
pub const GEOMETRY_VERSION: u32 = 1;
/// `asset.generator` and `asset.extras.generator` of every `map.glb`.
pub const GENERATOR: &str = "h2 live art";
/// WebP quality of the pre-drawn views (libwebp's 0 to 100): flat-shaded
/// renders, indistinguishable from the lossless picture at this quality and
/// a tenth of its size.
pub const VIEW_WEBP_QUALITY: f32 = 85.0;

const SHAD: FourCC = FourCC(*b"shad");
const MACH: FourCC = FourCC(*b"mach");

/// A surface class: the glTF material and the colour it is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Class {
    Floor,
    Wall,
    Metal,
    Glass,
    Water,
    Foliage,
    Default,
}

impl Class {
    pub const ALL: [Class; 7] = [
        Class::Floor,
        Class::Wall,
        Class::Metal,
        Class::Glass,
        Class::Water,
        Class::Foliage,
        Class::Default,
    ];

    /// The material name (contract).
    pub fn name(self) -> &'static str {
        match self {
            Class::Floor => "floor",
            Class::Wall => "wall",
            Class::Metal => "metal",
            Class::Glass => "glass",
            Class::Water => "water",
            Class::Foliage => "foliage",
            Class::Default => "default",
        }
    }

    /// Base colour (sRGB). Our own calm palette: light warm grey where you
    /// walk, cool slate walls, muted accents.
    pub fn srgb(self) -> [u8; 3] {
        match self {
            Class::Floor => [0x9e, 0xa1, 0x97],
            Class::Wall => [0x7c, 0x86, 0x93],
            Class::Metal => [0x6b, 0x7f, 0x96],
            Class::Glass => [0xa9, 0xd2, 0xe3],
            Class::Water => [0x47, 0x80, 0x8f],
            Class::Foliage => [0x72, 0x8c, 0x5c],
            Class::Default => [0x8e, 0x92, 0x99],
        }
    }

    /// Opacity; below 1 the material blends.
    pub fn alpha(self) -> f32 {
        match self {
            Class::Glass => 0.35,
            Class::Water => 0.75,
            _ => 1.0,
        }
    }

    pub fn transparent(self) -> bool {
        self.alpha() < 1.0
    }

    /// Base colour in linear RGB.
    pub fn linear(self) -> [f32; 3] {
        self.srgb().map(|c| srgb_to_linear(f32::from(c) / 255.0))
    }

    fn metallic_roughness(self) -> (f32, f32) {
        match self {
            Class::Metal => (0.6, 0.45),
            Class::Glass => (0.0, 0.1),
            Class::Water => (0.0, 0.2),
            _ => (0.0, 0.9),
        }
    }
}

pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// What a shader's name says about the surfaces drawn with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// A class the name is specific about.
    Class(Class),
    /// Sky, clouds or fog: not part of the level.
    Sky,
    /// A layer drawn over the level or into the air, not solid level:
    /// decals and overlays, glows, light volumes, waterfalls
    /// ([`crate::live_layers`]).
    Layer(Layer),
    /// Additive plasma with a textured pass and a glass class for static views.
    Plasma,
    /// Nothing; the triangle's facing decides.
    Unknown,
}

impl Surface {
    /// Whether triangles of this surface are solid level geometry (not
    /// sky, not a layer).
    pub fn is_level(self) -> bool {
        !matches!(self, Surface::Sky | Surface::Layer(_))
    }
}

/// The surface a shader's tag name describes, by generic words in its last
/// path component only.
pub fn surface_from_name(name: &str) -> Surface {
    // Only the last path component: folders are named after the level.
    let own = name.rsplit(['\\', '/']).next().unwrap_or(name);
    let lower = own.to_ascii_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| !w.is_empty())
        .collect();
    // Whole words, or for `prefixes` the start of a word ("rusted").
    // Folder names and level names (which may contain "water") never count.
    let has = |exact: &[&str], prefixes: &[&str]| {
        words
            .iter()
            .any(|w| exact.contains(w) || prefixes.iter().any(|p| w.starts_with(p)))
    };
    if has(
        &[
            "sky", "skybox", "skies", "cloud", "clouds", "fog", "mist", "haze",
        ],
        &[],
    ) {
        Surface::Sky
    } else if has(&["glass"], &[]) {
        Surface::Class(Class::Glass)
    } else if has(
        &[
            "water",
            "waterfall",
            "ocean",
            "sea",
            "river",
            "lake",
            "pool",
            "pond",
        ],
        &[],
    ) {
        Surface::Class(Class::Water)
    } else if has(
        &[
            "grass", "plant", "plants", "tree", "trees", "leaf", "leaves", "bush", "bushes",
            "vine", "vines", "fern", "ferns", "hedge", "ivy", "shrub", "shrubs", "palm", "palms",
        ],
        &["foliage"],
    ) {
        Surface::Class(Class::Foliage)
    } else if has(
        &["iron", "pipe", "pipes", "chrome"],
        &["metal", "steel", "grate", "grating", "rust", "alumin"],
    ) {
        Surface::Class(Class::Metal)
    } else {
        Surface::Unknown
    }
}

/// What a shader's template says about the surfaces drawn with it, from
/// generic rendering words in the template's tag name (its folder and last
/// path component), read at run time. Decides before the shader's own name:
///
/// - decal or overlay layers (named for it first: an opaque
///   `..._detail_overlay` blends its detail map and is a solid surface)
///   are [`Layer`]s of the `decal` group ([`crate::live_layers`]);
/// - additive templates (`add`: glows, light shafts and volumes, electric
///   arcs, gas) are `effect` layers drawn added to what is behind them;
/// - sky templates (named `sky...` first, and not additive) are the sky:
///   [`Surface::Sky`], not drawn;
/// - other cloud templates (`..._clouds`: waterfalls, spray, smoke cards)
///   are alpha-blended `effect` layers;
/// - templates in a `water` folder or named for water or waves are water;
/// - the plasma template uses its own additive pass;
/// - other templates in a `transparent` folder blend over what is behind
///   them: glass, unless the shader's name says otherwise.
pub fn surface_from_template(template: &str) -> Option<Surface> {
    if crate::live_plasma::is_template(template) {
        return Some(Surface::Plasma);
    }
    let mut parts = template.rsplit(['\\', '/']);
    let own = parts.next().unwrap_or(template).to_ascii_lowercase();
    let folder = parts.next().unwrap_or_default().to_ascii_lowercase();
    let words: Vec<&str> = own
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| !w.is_empty())
        .collect();
    let has = |set: &[&str]| words.iter().any(|w| set.contains(w));
    if let Some(layer) = Layer::from_template_words(&words) {
        Some(Surface::Layer(layer))
    } else if words.first() == Some(&"sky") || has(&["sky"]) {
        Some(Surface::Sky)
    } else if has(&["cloud", "clouds"]) {
        Some(Surface::Layer(Layer::effect(Blend::Alpha)))
    } else if folder == "water" || has(&["water", "waves"]) {
        Some(Surface::Class(Class::Water))
    } else if folder == "transparent" {
        Some(Surface::Class(Class::Glass))
    } else {
        None
    }
}

/// A surface from its shader's name and template: sky by either; then
/// the template's verdict on layers (decals, effects) and water; the
/// name's on anything else; then the template's on transparency.
pub fn surface_of(name: Option<&str>, template: Option<&str>) -> Surface {
    let by_template = template.and_then(surface_from_template);
    let by_name = name.map_or(Surface::Unknown, surface_from_name);
    match (by_template, by_name) {
        (Some(Surface::Sky), _) | (_, Surface::Sky) => Surface::Sky,
        (Some(t @ (Surface::Layer(_) | Surface::Plasma | Surface::Class(Class::Water))), _) => t,
        (_, n @ Surface::Class(_)) => n,
        (Some(t), _) => t,
        (None, n) => n,
    }
}

/// The class a triangle is drawn as: water, foliage and glass by name; then
/// anything facing up is floor; metal by name; other steep faces are walls;
/// overhangs and ceilings are `default`.
pub fn classify(surface: Surface, face_normal: [f32; 3]) -> Class {
    match surface {
        Surface::Plasma => return Class::Glass,
        Surface::Class(c @ (Class::Water | Class::Foliage | Class::Glass)) => return c,
        _ if face_normal[2] >= 0.6 => return Class::Floor,
        Surface::Class(c) => return c,
        _ => {}
    }
    if face_normal[2] > -0.6 {
        Class::Wall
    } else {
        Class::Default
    }
}

/// One world-space triangle (game coordinates, z up) with vertex normals.
#[derive(Clone, Copy, Debug)]
pub struct Tri {
    pub p: [[f32; 3]; 3],
    pub n: [[f32; 3]; 3],
    pub surface: Surface,
    /// Texture coordinates, as stored (used when `look` is set).
    pub uv: [[f32; 2]; 3],
    /// The level's textured look for its shader ([`crate::live_looks`]),
    /// if it has one.
    pub look: Option<u32>,
}

/// Every drawn triangle of a BSP: clusters as stored, instances placed. A
/// section that fails to load is counted in the second value, not fatal.
#[cfg(test)]
pub fn bsp_triangles(
    bsp: &StructureRender,
    raw: &mut dyn RawSource,
    surfaces: &[Surface],
) -> (Vec<Tri>, usize) {
    let (tris, _, failed) = bsp_geometry(bsp, &StructureSections::retail(), raw, surfaces, &[]);
    (tris, failed)
}

/// [`bsp_triangles`], and the triangles of its layers (decals and effects,
/// [`Surface::Layer`]) with their texture coordinates and BSP material.
/// `looks[m]` is BSP material `m`'s textured look, if any.
pub fn bsp_geometry(
    bsp: &StructureRender,
    sections: &StructureSections,
    raw: &mut dyn RawSource,
    surfaces: &[Surface],
    looks: &[Option<u32>],
) -> (Vec<Tri>, Vec<LayerTri>, usize) {
    let materials = Some(bsp.material_count as usize);
    let mut out = Vec::new();
    let mut layers = Vec::new();
    let mut failed = 0;
    let push = |s: &Section,
                place: &dyn Fn([f32; 3]) -> [f32; 3],
                rotate: &dyn Fn([f32; 3]) -> [f32; 3],
                out: &mut Vec<Tri>,
                layers: &mut Vec<LayerTri>|
     -> Result<()> {
        let v = s.vertices(None)?;
        if v.positions.len() != s.vertex_count() {
            return Err(anyhow!("section without float positions"));
        }
        let placed: Vec<[f32; 3]> = v.positions.iter().map(|&p| place(p)).collect();
        let normals: Vec<[f32; 3]> = if v.normals.len() == placed.len() {
            v.normals.iter().map(|&n| rotate(n)).collect()
        } else {
            vec![[0.0; 3]; placed.len()]
        };
        for part in s.parts.iter().filter(|p| p.is_drawn()) {
            let surface = surfaces
                .get(usize::from(part.material))
                .copied()
                .unwrap_or(Surface::Unknown);
            if let Surface::Layer(_) = surface {
                for t in s.part_triangles(part) {
                    let i = t.map(usize::from);
                    layers.push(LayerTri {
                        p: i.map(|i| placed[i]),
                        n: i.map(|i| normals[i]),
                        uv: i.map(|i| v.texcoords.get(i).copied().unwrap_or([0.0; 2])),
                        material: usize::from(part.material),
                    });
                }
                continue;
            }
            if !surface.is_level() {
                continue;
            }
            let look = looks.get(usize::from(part.material)).copied().flatten();
            for t in s.part_triangles(part) {
                let i = t.map(usize::from);
                out.push(Tri {
                    p: i.map(|i| placed[i]),
                    n: i.map(|i| normals[i]),
                    surface,
                    uv: i.map(|i| v.texcoords.get(i).copied().unwrap_or([0.0; 2])),
                    look,
                });
            }
        }
        Ok(())
    };
    let same = |p: [f32; 3]| p;
    for (ci, c) in bsp.clusters.iter().enumerate() {
        match sections.cluster(ci, &c.geometry, raw, materials) {
            Ok(Some(s)) => {
                if push(&s, &same, &same, &mut out, &mut layers).is_err() {
                    failed += 1;
                }
            }
            Ok(None) => {}
            Err(_) => failed += 1,
        }
    }
    let defs: Vec<Option<Section>> = bsp
        .instance_definitions
        .iter()
        .enumerate()
        .map(|(di, d)| match sections.definition(di, &d.geometry, raw, materials) {
            Ok(s) => s,
            Err(_) => {
                failed += 1;
                None
            }
        })
        .collect();
    for inst in &bsp.instances {
        let Some(Some(s)) = defs.get(inst.definition as usize) else {
            continue;
        };
        if !inst.is_rigid() || inst.scale <= 0.0 {
            failed += 1;
            continue;
        }
        let (place, rotate) = (|p| inst.transform(p), |n| inst.rotate(n));
        if push(s, &place, &rotate, &mut out, &mut layers).is_err() {
            failed += 1;
        }
    }
    (out, layers, failed)
}

/// Axis-aligned bounds in game coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Bounds {
    pub const EMPTY: Bounds = Bounds {
        min: [f32::INFINITY; 3],
        max: [f32::NEG_INFINITY; 3],
    };

    pub fn add(&mut self, p: [f32; 3]) {
        for (k, v) in p.into_iter().enumerate() {
            self.min[k] = self.min[k].min(v);
            self.max[k] = self.max[k].max(v);
        }
    }

    pub fn corners(&self) -> [[f32; 3]; 8] {
        std::array::from_fn(|i| {
            [
                if i & 1 == 0 { self.min[0] } else { self.max[0] },
                if i & 2 == 0 { self.min[1] } else { self.max[1] },
                if i & 4 == 0 { self.min[2] } else { self.max[2] },
            ]
        })
    }

    /// Grown by `f` of its size on every side.
    pub fn grown(&self, f: f32) -> Bounds {
        let mut b = *self;
        for k in 0..3 {
            let pad = (self.max[k] - self.min[k]) * f;
            b.min[k] -= pad;
            b.max[k] += pad;
        }
        b
    }
}

/// One glTF primitive: the welded triangles of one class and look (game
/// coordinates).
#[derive(Clone, Debug, Default)]
pub struct Primitive {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Texture coordinates per vertex when `look` is set, else empty.
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    /// The textured look its triangles share ([`crate::live_looks`]).
    pub look: Option<u32>,
    /// Joint indices and normalized weights for an animated machine mesh.
    skin: Vec<([u16; 4], [f32; 4])>,
}

impl Primitive {
    fn simplify(&mut self, ratio: f32) {
        let target = ((self.indices.len() as f32 * ratio) as usize / 3 * 3).max(3);
        if target >= self.indices.len() || !self.skin.is_empty() {
            return;
        }
        // Across seams and dropping small parts; where the topology still
        // holds it far over, the sloppy pass (clustering) reaches the count.
        let mut indices = meshopt::simplify_decoder(
            &self.indices,
            &self.positions,
            target,
            1.0,
            meshopt::SimplifyOptions::Permissive | meshopt::SimplifyOptions::Prune,
            None,
        );
        if indices.len() > target * 3 / 2 {
            indices =
                meshopt::simplify_sloppy_decoder(&self.indices, &self.positions, target, 1.0, None);
        }
        let mut remap = vec![u32::MAX; self.positions.len()];
        let mut kept = Primitive {
            look: self.look,
            ..Primitive::default()
        };
        for &i in &indices {
            let v = i as usize;
            if remap[v] == u32::MAX {
                remap[v] = kept.positions.len() as u32;
                kept.positions.push(self.positions[v]);
                kept.normals.push(self.normals[v]);
                if let Some(uv) = self.uvs.get(v) {
                    kept.uvs.push(*uv);
                }
            }
            kept.indices.push(remap[v]);
        }
        *self = kept;
    }
}

/// The level, welded, one primitive per class present.
#[derive(Clone, Debug)]
pub struct LevelMesh {
    pub primitives: Vec<(Class, Primitive)>,
    pub bounds: Bounds,
    /// Placed objects (machines), a primitive per class: drawn in the views
    /// and casting shadows, but never cut away by the top view's cutaway
    /// and not part of `bounds`, the frame or the counts.
    pub objects: Vec<(Class, Primitive)>,
}

impl LevelMesh {
    /// Simplifies every primitive to about `ratio` of its triangles
    /// (meshoptimizer, bounded by count rather than error) and drops the
    /// vertices no triangle uses.
    pub fn simplify(&mut self, ratio: f32) {
        for (_, p) in &mut self.primitives {
            p.simplify(ratio);
        }
    }
    pub fn triangles(&self) -> usize {
        self.primitives
            .iter()
            .map(|(_, p)| p.indices.len() / 3)
            .sum()
    }
    pub fn vertices(&self) -> usize {
        self.primitives.iter().map(|(_, p)| p.positions.len()).sum()
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn normalize(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt();
    if l > 0.0 { a.map(|v| v / l) } else { a }
}

/// Most triangles a level's `map.glb` carries, BSPs and backdrops together;
/// Halo 2's largest campaign level has about 380,000.
pub const LEVEL_TRIANGLE_BUDGET: usize = 600_000;
/// Smallest triangle kept: twice its area, in square world units.
const MIN_DOUBLE_AREA: f32 = 1e-6;
/// Welding grid: 1/1024 world unit; normals to 1/64.
const WELD: f32 = 1024.0;

/// Classify, drop degenerate and duplicate triangles, and weld vertices that
/// share a position and normal (and texture coordinate, 1/4096, when
/// textured) within a class and look. A vertex normal that is missing or
/// points against its triangle is replaced by the face normal. Glass and
/// water keep their class colours. Plasma shares the static glass class
/// and carries a look for the web viewer.
pub fn build_mesh(tris: &[Tri]) -> LevelMesh {
    /// Grid position, normal and texture coordinate.
    type WeldKey = ([i32; 3], [i8; 3], [i32; 2]);
    struct Builder {
        prim: Primitive,
        index: HashMap<WeldKey, u32>,
        seen: HashSet<[u32; 3]>,
    }
    let mut builders: BTreeMap<(Class, Option<u32>), Builder> = BTreeMap::new();
    let mut bounds = Bounds::EMPTY;
    for t in tris {
        if !t.p.iter().flatten().all(|v| v.is_finite()) {
            continue;
        }
        let face = cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0]));
        let len = dot(face, face).sqrt();
        if len.is_nan() || len < MIN_DOUBLE_AREA {
            continue;
        }
        let face = face.map(|v| v / len);
        let class = classify(t.surface, face);
        let look = t.look.filter(|_| !class.transparent() || t.surface == Surface::Plasma);
        let uv_ok = t.uv.iter().flatten().all(|v| v.is_finite());
        let b = builders.entry((class, look)).or_insert_with(|| Builder {
            prim: Primitive {
                look,
                ..Primitive::default()
            },
            index: HashMap::new(),
            seen: HashSet::new(),
        });
        let mut idx = [0u32; 3];
        for (k, slot) in idx.iter_mut().enumerate() {
            let n = t.n[k];
            let l = dot(n, n).sqrt();
            let n = if l > 0.5 && n.iter().all(|v| v.is_finite()) && dot(n, face) > 0.0 {
                n.map(|v| v / l)
            } else {
                face
            };
            let p = t.p[k];
            let uv = if look.is_some() && uv_ok {
                t.uv[k]
            } else {
                [0.0; 2]
            };
            let key = (
                p.map(|v| (v * WELD).round() as i32),
                n.map(|v| (v * 64.0).round() as i8),
                uv.map(|v| (v * 4096.0).round() as i32),
            );
            *slot = *b.index.entry(key).or_insert_with(|| {
                b.prim.positions.push(p);
                b.prim.normals.push(n);
                if look.is_some() {
                    b.prim.uvs.push(uv);
                }
                (b.prim.positions.len() - 1) as u32
            });
        }
        if idx[0] == idx[1] || idx[1] == idx[2] || idx[0] == idx[2] {
            continue;
        }
        // The same triangle twice (same winding) is drawn once.
        let r = idx.iter().enumerate().min_by_key(|(_, v)| **v).unwrap().0;
        let canon = [idx[r], idx[(r + 1) % 3], idx[(r + 2) % 3]];
        if !b.seen.insert(canon) {
            continue;
        }
        b.prim.indices.extend(idx);
        for p in t.p {
            bounds.add(p);
        }
    }
    LevelMesh {
        primitives: builders
            .into_iter()
            .filter(|(_, b)| !b.prim.indices.is_empty())
            .map(|((c, _), b)| (c, b.prim))
            .collect(),
        bounds,
        objects: Vec::new(),
    }
}

/// Grid cells per side for [`frame`].
const FRAME_GRID: usize = 64;

/// The region the views frame and clip to: where the level is detailed, not
/// its far backdrop. Triangle centroids are counted on a grid over the
/// level's x/y bounds; cells with at least a tenth of the 90th-percentile
/// count are dense. Each 8-connected group of dense cells is a candidate;
/// every group with at least 15% of the largest group's triangles is kept,
/// grown by a cell. z spans the kept centroids, less a few outliers cut off
/// by a wide gap ([`z_range`]). Everything is padded by 3% and kept inside
/// the bounds. A cell needs at least 3 triangles to be dense.
pub fn frame(mesh: &LevelMesh) -> Bounds {
    frame_with(mesh, DENSE_LEAST)
}

/// [`frame`]'s least triangles in a dense cell.
const DENSE_LEAST: usize = 3;
/// The same for a low-poly level (Halo 1's): any triangle, so its large
/// terrain triangles (a canyon floor in a few dozen) are not framed out.
pub const SPARSE_LEAST: usize = 1;

/// [`frame`] with `least` triangles making a cell dense (when a tenth of
/// the 90th percentile is fewer).
pub fn frame_with(mesh: &LevelMesh, least: usize) -> Bounds {
    let b = mesh.bounds;
    let centroids: Vec<[f32; 3]> = mesh
        .primitives
        .iter()
        .flat_map(|(_, p)| {
            p.indices.as_chunks::<3>().0.iter().map(|t| {
                let [a, b, c] = t.map(|i| p.positions[i as usize]);
                std::array::from_fn(|k| (a[k] + b[k] + c[k]) / 3.0)
            })
        })
        .collect();
    if centroids.len() < 64 {
        return b;
    }
    let g = FRAME_GRID;
    let cell = ((b.max[0] - b.min[0]).max(b.max[1] - b.min[1]) / g as f32).max(1e-3);
    let at = |c: &[f32; 3]| {
        let x = (((c[0] - b.min[0]) / cell) as usize).min(g - 1);
        let y = (((c[1] - b.min[1]) / cell) as usize).min(g - 1);
        y * g + x
    };
    let mut count = vec![0usize; g * g];
    for c in &centroids {
        count[at(c)] += 1;
    }
    let mut filled: Vec<usize> = count.iter().copied().filter(|&n| n > 0).collect();
    filled.sort_unstable();
    let p90 = filled[filled.len() * 9 / 10];
    let dense = |i: usize| count[i] >= (p90 / 10).max(least);
    // 8-connected groups of dense cells, with their triangle counts.
    let mut group = vec![usize::MAX; g * g];
    let mut sizes = Vec::new();
    for start in 0..g * g {
        if group[start] != usize::MAX || !dense(start) {
            continue;
        }
        let id = sizes.len();
        let mut total = 0;
        let mut stack = vec![start];
        group[start] = id;
        while let Some(i) = stack.pop() {
            total += count[i];
            let (x, y) = ((i % g) as i64, (i / g) as i64);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (nx, ny) = (x + dx, y + dy);
                    if !(0..g as i64).contains(&nx) || !(0..g as i64).contains(&ny) {
                        continue;
                    }
                    let j = ny as usize * g + nx as usize;
                    if group[j] == usize::MAX && dense(j) {
                        group[j] = id;
                        stack.push(j);
                    }
                }
            }
        }
        sizes.push(total);
    }
    let Some(&largest) = sizes.iter().max() else {
        return b;
    };
    let kept = |i: usize| group[i] != usize::MAX && sizes[group[i]] * 100 >= largest * 15;
    let (mut x0, mut x1, mut y0, mut y1) = (g, 0, g, 0);
    for i in (0..g * g).filter(|&i| kept(i)) {
        let (x, y) = (i % g, i / g);
        x0 = x0.min(x.saturating_sub(1));
        x1 = x1.max((x + 1).min(g - 1));
        y0 = y0.min(y.saturating_sub(1));
        y1 = y1.max((y + 1).min(g - 1));
    }
    let mut z: Vec<f32> = centroids
        .iter()
        .filter(|c| kept(at(c)))
        .map(|c| c[2])
        .collect();
    z.sort_unstable_by(f32::total_cmp);
    let (z0, z1) = z_range(&z);
    let mut out = Bounds {
        min: [b.min[0] + x0 as f32 * cell, b.min[1] + y0 as f32 * cell, z0],
        max: [
            b.min[0] + (x1 + 1) as f32 * cell,
            b.min[1] + (y1 + 1) as f32 * cell,
            z1,
        ],
    }
    .grown(0.03);
    for k in 0..3 {
        out.min[k] = out.min[k].max(b.min[k]);
        out.max[k] = out.max[k].min(b.max[k]);
    }
    out
}

/// The z span of sorted heights: the whole range, except that a sparse tail
/// (under 5% of the values at either end) separated from the rest by a gap
/// of more than 10% of the range is left out, such as a ground plane far
/// below a floating level.
pub fn z_range(z: &[f32]) -> (f32, f32) {
    let n = z.len();
    let (mut lo, mut hi) = (0, n - 1);
    let span = z[n - 1] - z[0];
    let tail = n / 20;
    for i in 0..tail {
        if z[i + 1] - z[i] > 0.1 * span {
            lo = i + 1;
        }
    }
    for i in (n - 1 - tail..n - 1).rev() {
        if z[i + 1] - z[i] > 0.1 * span {
            hi = i;
        }
    }
    (z[lo], z[hi])
}

/// A game position as a glTF point: `(x, y, z)` -> `(x, z, -y)`.
pub fn to_gltf(p: [f32; 3]) -> [f32; 3] {
    [p[0], p[2], -p[1]]
}

/// Most vertices one primitive may have, so its indices fit in u16.
pub const MAX_PRIMITIVE_VERTICES: usize = 1 << 16;

/// A primitive cut into pieces of at most [`MAX_PRIMITIVE_VERTICES`]
/// vertices each, triangles in order (a small one is returned whole).
pub fn split_u16(p: &Primitive) -> Vec<Primitive> {
    if p.positions.len() <= MAX_PRIMITIVE_VERTICES {
        return vec![p.clone()];
    }
    let mut out = Vec::new();
    let empty = Primitive {
        look: p.look,
        ..Primitive::default()
    };
    let mut cur = empty.clone();
    let mut remap: HashMap<u32, u32> = HashMap::new();
    for t in p.indices.as_chunks::<3>().0 {
        let new = t.iter().filter(|i| !remap.contains_key(i)).count();
        if cur.positions.len() + new > MAX_PRIMITIVE_VERTICES {
            out.push(std::mem::replace(&mut cur, empty.clone()));
            remap.clear();
        }
        for &i in t {
            let j = *remap.entry(i).or_insert_with(|| {
                cur.positions.push(p.positions[i as usize]);
                cur.normals.push(p.normals[i as usize]);
                if let Some(uv) = p.uvs.get(i as usize) {
                    cur.uvs.push(*uv);
                }
                if let Some(skin) = p.skin.get(i as usize) {
                    cur.skin.push(*skin);
                }
                (cur.positions.len() - 1) as u32
            });
            cur.indices.push(j);
        }
    }
    if !cur.indices.is_empty() {
        out.push(cur);
    }
    out
}

/// One node of `map.glb`: an optional mesh (its primitives, game
/// coordinates), placement transform, `extras`, and child nodes.
pub struct GlbNode<'a> {
    pub name: String,
    /// Its mesh; a mesh given to several nodes (the same slice) is written
    /// once, named by the first node that has it.
    pub mesh: Option<&'a [(Class, Primitive)]>,
    /// Layer primitives (decals, effects), added to its mesh, with the
    /// level's layer materials.
    pub layers: &'a [LayerPrim],
    /// Column-major glTF transform (placed objects only).
    pub matrix: Option<[f32; 16]>,
    pub extras: Option<serde_json::Value>,
    pub children: Vec<GlbNode<'a>>,
    rig: Option<(&'a MachineRig, usize)>,
}

impl<'a> GlbNode<'a> {
    pub fn mesh(name: impl Into<String>, mesh: &'a LevelMesh) -> Self {
        GlbNode {
            name: name.into(),
            mesh: Some(&mesh.primitives),
            layers: &[],
            matrix: None,
            extras: None,
            children: Vec::new(),
            rig: None,
        }
    }

    /// A node holding only layer primitives.
    pub fn layers(
        name: impl Into<String>,
        layers: &'a [LayerPrim],
        extras: serde_json::Value,
    ) -> Self {
        GlbNode {
            name: name.into(),
            mesh: None,
            layers,
            matrix: None,
            extras: Some(extras),
            children: Vec::new(),
            rig: None,
        }
    }

    pub fn named(self, name: String) -> Self {
        GlbNode { name, ..self }
    }
}

/// `map.glb` of a single mesh: one node and mesh named `structure` (the
/// multiplayer contract), its bounds and [`frame`].
#[cfg(test)]
pub fn write_glb(mesh: &LevelMesh) -> Vec<u8> {
    write_nodes(
        &[GlbNode::mesh("structure", mesh)],
        mesh.bounds,
        frame(mesh),
        serde_json::Map::new(),
    )
}

/// `map.glb` from nodes: a mesh per node that has triangles, named like
/// its node, with a primitive per class (POSITION, NORMAL, u16 indices; a
/// class over [`MAX_PRIMITIVE_VERTICES`] vertices gets several) and
/// one material per class shared by every mesh. `asset.extras` carries
/// `bounds` and the views' `frame` (game coordinates), then the keys in
/// `more`.
#[cfg(test)]
pub fn write_nodes(
    roots: &[GlbNode],
    bounds: Bounds,
    frame: Bounds,
    more: serde_json::Map<String, serde_json::Value>,
) -> Vec<u8> {
    write_nodes_with(roots, bounds, frame, more, &[], &Pictures::default())
}

/// The level's textured looks and their pictures, encoded
/// ([`Looks::encode`]), for [`write_nodes_with`].
#[derive(Default)]
pub struct Pictures<'a> {
    pub looks: &'a [crate::live_looks::Look],
    pub encoded: HashMap<(u32, crate::live_looks::Cutout), crate::live_looks::Encoded>,
    /// Pictures are files beside the glb ([`Pictures::file`], under
    /// [`TEXTURE_DIR`]) that its images name by `uri`, not part of its
    /// binary chunk: a viewer can draw the level before they arrive.
    pub external: bool,
}

/// The directory beside `map.glb` that holds its surface pictures.
pub const TEXTURE_DIR: &str = "tex";

impl<'a> Pictures<'a> {
    pub fn new(looks: &'a Looks, budget: usize) -> Self {
        Pictures {
            looks: &looks.looks,
            encoded: looks.encode(budget),
            external: false,
        }
    }

    /// Bytes of pictures.
    pub fn bytes(&self) -> usize {
        self.encoded.values().map(|e| e.bytes.len()).sum()
    }

    /// A picture's file, relative to the glb: `tex/<bitmap>.webp` (eight
    /// hex digits, with an `m` suffix for cutouts and `p` for plasma).
    pub fn file(key: (u32, crate::live_looks::Cutout), e: &crate::live_looks::Encoded) -> String {
        let cut = match key.1 {
            crate::live_looks::Cutout::Opaque => "",
            crate::live_looks::Cutout::Mask => "m",
            crate::live_looks::Cutout::Plasma => "p",
        };
        let ext = match e.mime {
            "image/webp" => "webp",
            "image/jpeg" => "jpg",
            _ => "png",
        };
        format!("{TEXTURE_DIR}/{:08x}{cut}.{ext}", key.0)
    }
}

/// [`write_nodes`] with the materials the nodes' layer primitives use: a
/// glTF material each (written once, when first used), their textures as
/// embedded PNGs (one per bitmap), TEXCOORD_0 and u32 indices on layer
/// primitives. A primitive with a look in `pictures` gets that look's
/// material (one per shader, its picture embedded once per bitmap) and
/// TEXCOORD_0, and `extras` naming its class and its class material
/// (`class`, `flat`), so a reader can draw it untextured.
pub fn write_nodes_with(
    roots: &[GlbNode],
    bounds: Bounds,
    frame: Bounds,
    more: serde_json::Map<String, serde_json::Value>,
    layer_materials: &[LayerMaterial],
    pictures: &Pictures,
) -> Vec<u8> {
    use serde_json::{Value, json};
    struct RigAccessors {
        inverse_bind: usize,
        time: usize,
        tracks: Vec<Option<[usize; 2]>>,
    }

    struct Out<'m> {
        layer_materials: &'m [LayerMaterial],
        pictures: &'m Pictures<'m>,
        look_material_of: HashMap<u32, usize>,
        picture_of: HashMap<(u32, crate::live_looks::Cutout), usize>,
        layer_material_of: HashMap<usize, usize>,
        images: Vec<Value>,
        textures: Vec<Value>,
        texture_of: HashMap<u32, usize>,
        unlit: bool,
        transform: bool,
        bin: Vec<u8>,
        views: Vec<Value>,
        accessors: Vec<Value>,
        materials: Vec<Value>,
        material_of: BTreeMap<Class, usize>,
        meshes: Vec<Value>,
        mesh_of: HashMap<*const (Class, Primitive), usize>,
        nodes: Vec<Value>,
        skins: Vec<Value>,
        animations: Vec<Value>,
        rig_accessors: HashMap<*const MachineRig, RigAccessors>,
    }
    impl Out<'_> {
        fn view(&mut self, bytes: &[u8], target: u32) -> usize {
            while !self.bin.len().is_multiple_of(4) {
                self.bin.push(0);
            }
            let mut view = json!({
                "buffer": 0, "byteOffset": self.bin.len(), "byteLength": bytes.len()
            });
            if target != 0 {
                view["target"] = json!(target);
            }
            self.views.push(view);
            self.bin.extend_from_slice(bytes);
            self.views.len() - 1
        }
        fn accessor(
            &mut self,
            bytes: &[u8],
            component: u32,
            count: usize,
            kind: &str,
            target: u32,
        ) -> usize {
            let view = self.view(bytes, target);
            let index = self.accessors.len();
            self.accessors.push(json!({
                "bufferView": view, "componentType": component, "count": count, "type": kind
            }));
            index
        }

        fn rig_accessors(&mut self, rig: &MachineRig) -> &RigAccessors {
            let key = std::ptr::from_ref(rig);
            if !self.rig_accessors.contains_key(&key) {
                let floats = |items: &[[f32; 4]]| -> Vec<u8> {
                    items
                        .iter()
                        .flatten()
                        .flat_map(|v| v.to_le_bytes())
                        .collect()
                };
                let inverse_bind = self.accessor(
                    &floats(rig.inverse_bind.as_flattened()),
                    5126,
                    rig.bones.len(),
                    "MAT4",
                    0,
                );
                let times: Vec<u8> = (0..rig.frames)
                    .flat_map(|frame| (frame as f32 / (rig.frames - 1) as f32).to_le_bytes())
                    .collect();
                let time = self.accessor(&times, 5126, rig.frames, "SCALAR", 0);
                self.accessors[time]["min"] = json!([0]);
                self.accessors[time]["max"] = json!([1]);
                let tracks = rig
                    .bones
                    .iter()
                    .map(|bone| {
                        let track = bone.track.as_ref()?;
                        let translations: Vec<u8> = track
                            .iter()
                            .flat_map(|(t, _)| t.iter())
                            .flat_map(|v| v.to_le_bytes())
                            .collect();
                        let rotations: Vec<_> =
                            live_models::continuous(track.iter().map(|(_, q)| *q));
                        Some([
                            self.accessor(&translations, 5126, rig.frames, "VEC3", 0),
                            self.accessor(&floats(&rotations), 5126, rig.frames, "VEC4", 0),
                        ])
                    })
                    .collect();
                self.rig_accessors.insert(
                    key,
                    RigAccessors {
                        inverse_bind,
                        time,
                        tracks,
                    },
                );
            }
            &self.rig_accessors[&key]
        }

        /// Each placement has its own joints and clip targets. The model's
        /// vertex data, animation samples and inverse binds are shared.
        fn add_rig(&mut self, at: usize, rig: &MachineRig, placement: usize) {
            let first = self.nodes.len();
            let mut children = vec![Vec::new(); rig.bones.len()];
            let mut roots = Vec::new();
            for (j, bone) in rig.bones.iter().enumerate() {
                if let Some(parent) = bone.parent {
                    children[parent].push(first + j);
                } else {
                    roots.push(first + j);
                }
            }
            for (bone, children) in rig.bones.iter().zip(children) {
                let (translation, rotation) = bone.rest;
                let mut node = json!({
                    "name": bone.name, "translation": translation, "rotation": rotation,
                });
                if !children.is_empty() {
                    node["children"] = json!(children);
                }
                self.nodes.push(node);
            }
            self.nodes[at]["children"] = json!(roots);

            let data = self.rig_accessors(rig);
            let mut channels = Vec::new();
            let mut samplers = Vec::new();
            for (j, track) in data.tracks.iter().enumerate() {
                if let Some([t, r]) = *track {
                    for (path, output) in [("translation", t), ("rotation", r)] {
                        channels.push(json!({
                            "sampler": samplers.len(), "target": {"node": first + j, "path": path}
                        }));
                        samplers.push(json!({"input": data.time, "output": output}));
                    }
                }
            }
            let joints: Vec<_> = (first..first + rig.bones.len()).collect();
            let skin = json!({"joints": joints, "inverseBindMatrices": data.inverse_bind});
            self.nodes[at]["skin"] = json!(self.skins.len());
            self.skins.push(skin);
            self.animations.push(json!({
                "name": format!("device_position_{placement}"),
                "channels": channels, "samplers": samplers,
            }));
        }

        fn layer_material(&mut self, i: usize) -> usize {
            if let Some(&m) = self.layer_material_of.get(&i) {
                return m;
            }
            let lm = &self.layer_materials[i];
            let texture = lm.texture.clone().map(|t| {
                if let Some(&k) = self.texture_of.get(&t.bitmap) {
                    return k;
                }
                let mut png = Vec::new();
                assets::png::write_rgba_fast(
                    &mut png,
                    t.image.width,
                    t.image.height,
                    &t.image.rgba,
                )
                .expect("PNG into memory");
                while !self.bin.len().is_multiple_of(4) {
                    self.bin.push(0);
                }
                self.views.push(json!({
                    "buffer": 0, "byteOffset": self.bin.len(), "byteLength": png.len()
                }));
                self.bin.extend_from_slice(&png);
                self.images
                    .push(json!({"bufferView": self.views.len() - 1, "mimeType": "image/png"}));
                self.textures
                    .push(json!({"sampler": 0, "source": self.images.len() - 1}));
                self.texture_of.insert(t.bitmap, self.textures.len() - 1);
                self.textures.len() - 1
            });
            let lm = &self.layer_materials[i];
            let m = crate::live_layers::gltf_material(lm, texture);
            self.unlit |= m.get("extensions").is_some();
            self.materials.push(m);
            self.layer_material_of.insert(i, self.materials.len() - 1);
            self.materials.len() - 1
        }
        fn layer_primitive(&mut self, p: &LayerPrim) -> Value {
            let (pos, nrm) = crate::live_layers::gltf_vertices(p);
            let mut lo = [f32::INFINITY; 3];
            let mut hi = [f32::NEG_INFINITY; 3];
            for v in &pos {
                for k in 0..3 {
                    lo[k] = lo[k].min(v[k]);
                    hi[k] = hi[k].max(v[k]);
                }
            }
            let floats = |v: &mut dyn Iterator<Item = f32>| -> Vec<u8> {
                v.flat_map(f32::to_le_bytes).collect()
            };
            let pv = self.view(&floats(&mut pos.iter().flatten().copied()), 34962);
            let nv = self.view(&floats(&mut nrm.iter().flatten().copied()), 34962);
            let tv = self.view(&floats(&mut p.uvs.iter().flatten().copied()), 34962);
            let indices: Vec<u8> = p.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
            let iv = self.view(&indices, 34963);
            let base = self.accessors.len();
            self.accessors.push(json!({
                "bufferView": pv, "componentType": 5126, "count": pos.len(), "type": "VEC3",
                "min": lo, "max": hi
            }));
            self.accessors.push(json!({
                "bufferView": nv, "componentType": 5126, "count": nrm.len(), "type": "VEC3"
            }));
            self.accessors.push(json!({
                "bufferView": tv, "componentType": 5126, "count": p.uvs.len(), "type": "VEC2"
            }));
            self.accessors.push(json!({
                "bufferView": iv, "componentType": 5125, "count": p.indices.len(), "type": "SCALAR"
            }));
            json!({
                "attributes": {"POSITION": base, "NORMAL": base + 1, "TEXCOORD_0": base + 2},
                "indices": base + 3,
                "material": self.layer_material(p.material),
                "mode": 4
            })
        }
        /// A picture shared by every material that samples it.
        fn picture(&mut self, key: (u32, crate::live_looks::Cutout)) -> Option<usize> {
            let texture = match self.picture_of.get(&key) {
                Some(&t) => t,
                None => {
                    let e = self.pictures.encoded.get(&key)?;
                    if self.pictures.external {
                        self.images.push(json!({
                            "uri": Pictures::file(key, e), "mimeType": e.mime,
                            "extras": {"width": e.width, "height": e.height}
                        }));
                    } else {
                        while !self.bin.len().is_multiple_of(4) {
                            self.bin.push(0);
                        }
                        self.views.push(json!({
                            "buffer": 0, "byteOffset": self.bin.len(), "byteLength": e.bytes.len()
                        }));
                        self.bin.extend_from_slice(&e.bytes);
                        self.images
                            .push(json!({"bufferView": self.views.len() - 1, "mimeType": e.mime}));
                    }
                    self.textures
                        .push(json!({"sampler": 0, "source": self.images.len() - 1}));
                    self.picture_of.insert(key, self.textures.len() - 1);
                    self.textures.len() - 1
                }
            };
            Some(texture)
        }

        /// The material of look `k`, written the first time.
        fn look_material(&mut self, k: u32) -> Option<usize> {
            if let Some(&m) = self.look_material_of.get(&k) {
                return Some(m);
            }
            let pictures = self.pictures;
            let look = pictures.looks.get(k as usize)?;
            let texture = self.picture((look.texture.bitmap, look.cutout))?;
            let mut base = json!({"index": texture});
            if look.scale != [1.0, 1.0] {
                base["extensions"] = json!({"KHR_texture_transform": {"scale": look.scale}});
                self.transform = true;
            }
            let mut m = json!({
                "name": look.name,
                "pbrMetallicRoughness": {
                    "baseColorTexture": base,
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.85
                },
                "extras": {"look": true}
            });
            if look.cutout == crate::live_looks::Cutout::Mask {
                m["alphaMode"] = json!("MASK");
                m["alphaCutoff"] = json!(0.5);
                m["doubleSided"] = json!(true);
            }
            if let Some((plasma, [a, b])) = &look.plasma {
                let noise = [
                    self.picture((a.bitmap, look.cutout))?,
                    self.picture((b.bitmap, look.cutout))?,
                ];
                m["alphaMode"] = json!("BLEND");
                m["extensions"] = json!({"KHR_materials_unlit": {}});
                m["pbrMetallicRoughness"]["baseColorFactor"] = json!([
                    srgb_to_linear(plasma.colors[0][0]),
                    srgb_to_linear(plasma.colors[0][1]),
                    srgb_to_linear(plasma.colors[0][2]),
                    1.0
                ]);
                m["extras"] = json!({"plasma": plasma, "noise": noise});
                self.unlit = true;
            }
            self.materials.push(m);
            self.look_material_of.insert(k, self.materials.len() - 1);
            Some(self.materials.len() - 1)
        }
        fn material(&mut self, class: Class) -> usize {
            if let Some(&m) = self.material_of.get(&class) {
                return m;
            }
            let [r, g, b] = class.linear();
            let (metallic, roughness) = class.metallic_roughness();
            let mut m = json!({
                "name": class.name(),
                "pbrMetallicRoughness": {
                    "baseColorFactor": [r, g, b, class.alpha()],
                    "metallicFactor": metallic,
                    "roughnessFactor": roughness
                }
            });
            if class.transparent() {
                m["alphaMode"] = json!("BLEND");
            }
            self.materials.push(m);
            self.material_of.insert(class, self.materials.len() - 1);
            self.materials.len() - 1
        }
        fn primitive(&mut self, class: Class, p: &Primitive) -> Value {
            let pos: Vec<[f32; 3]> = p.positions.iter().map(|&v| to_gltf(v)).collect();
            let nrm: Vec<[f32; 3]> = p.normals.iter().map(|&v| to_gltf(v)).collect();
            let mut lo = [f32::INFINITY; 3];
            let mut hi = [f32::NEG_INFINITY; 3];
            for v in &pos {
                for k in 0..3 {
                    lo[k] = lo[k].min(v[k]);
                    hi[k] = hi[k].max(v[k]);
                }
            }
            let floats = |v: &[[f32; 3]]| -> Vec<u8> {
                v.iter().flatten().flat_map(|f| f.to_le_bytes()).collect()
            };
            let pv = self.view(&floats(&pos), 34962);
            let nv = self.view(&floats(&nrm), 34962);
            let flat = self.material(class);
            let look = p
                .look
                .filter(|_| p.uvs.len() == p.positions.len())
                .and_then(|k| self.look_material(k));
            let tv = look.map(|_| {
                let uvs: Vec<u8> = p
                    .uvs
                    .iter()
                    .flatten()
                    .flat_map(|f| f.to_le_bytes())
                    .collect();
                self.view(&uvs, 34962)
            });
            let indices: Vec<u8> = p
                .indices
                .iter()
                .flat_map(|&i| (i as u16).to_le_bytes())
                .collect();
            let iv = self.view(&indices, 34963);
            let base = self.accessors.len();
            self.accessors.push(json!({
                "bufferView": pv, "componentType": 5126, "count": pos.len(), "type": "VEC3",
                "min": lo, "max": hi
            }));
            self.accessors.push(json!({
                "bufferView": nv, "componentType": 5126, "count": nrm.len(), "type": "VEC3"
            }));
            self.accessors.push(json!({
                "bufferView": iv, "componentType": 5123, "count": p.indices.len(), "type": "SCALAR"
            }));
            let mut out = json!({
                "attributes": {"POSITION": base, "NORMAL": base + 1},
                "indices": base + 2,
                "material": flat,
                "mode": 4
            });
            if let (Some(m), Some(tv)) = (look, tv) {
                self.accessors.push(json!({
                    "bufferView": tv, "componentType": 5126, "count": p.uvs.len(), "type": "VEC2"
                }));
                out["attributes"]["TEXCOORD_0"] = json!(base + 3);
                out["material"] = json!(m);
                if self.materials[m]["extras"]["plasma"].is_null() {
                    out["extras"] = json!({"class": class.name(), "flat": flat});
                }
            }
            if !p.skin.is_empty() {
                let joints: Vec<_> = p
                    .skin
                    .iter()
                    .flat_map(|(j, _)| j)
                    .flat_map(|v| v.to_le_bytes())
                    .collect();
                let weights: Vec<_> = p
                    .skin
                    .iter()
                    .flat_map(|(_, w)| w)
                    .flat_map(|v| v.to_le_bytes())
                    .collect();
                out["attributes"]["JOINTS_0"] =
                    json!(self.accessor(&joints, 5123, pos.len(), "VEC4", 34962));
                out["attributes"]["WEIGHTS_0"] =
                    json!(self.accessor(&weights, 5126, pos.len(), "VEC4", 34962));
            }
            out
        }
        /// Adds a node and its children; returns its index.
        fn node(&mut self, n: &GlbNode) -> usize {
            let at = self.nodes.len();
            self.nodes.push(json!({"name": n.name}));
            let src = n.mesh.unwrap_or(&[]);
            let layer_prims: Vec<Value> = n
                .layers
                .iter()
                .filter(|p| !p.indices.is_empty() && p.material < self.layer_materials.len())
                .map(|p| self.layer_primitive(p))
                .collect();
            let mesh = if !layer_prims.is_empty() {
                self.meshes
                    .push(json!({"name": n.name, "primitives": layer_prims}));
                Some(self.meshes.len() - 1)
            } else {
                match self.mesh_of.get(&src.as_ptr()) {
                    Some(&m) if !src.is_empty() => Some(m),
                    _ => {
                        let prims: Vec<Value> = src
                            .iter()
                            .filter(|(_, p)| !p.indices.is_empty())
                            .flat_map(|(c, p)| split_u16(p).into_iter().map(|p| (*c, p)))
                            .map(|(c, p)| self.primitive(c, &p))
                            .collect();
                        (!prims.is_empty()).then(|| {
                            self.meshes
                                .push(json!({"name": n.name, "primitives": prims}));
                            self.mesh_of.insert(src.as_ptr(), self.meshes.len() - 1);
                            self.meshes.len() - 1
                        })
                    }
                }
            };
            if let Some(m) = mesh {
                self.nodes[at]["mesh"] = json!(m);
            }
            if let Some(m) = n.matrix {
                self.nodes[at]["matrix"] = json!(m);
            }
            if let Some(e) = &n.extras {
                self.nodes[at]["extras"] = e.clone();
            }
            if !n.children.is_empty() {
                let kids: Vec<usize> = n.children.iter().map(|c| self.node(c)).collect();
                self.nodes[at]["children"] = json!(kids);
            }
            if let Some((rig, placement)) = n.rig {
                self.add_rig(at, rig, placement);
            }
            at
        }
    }
    let mut o = Out {
        layer_materials,
        pictures,
        look_material_of: HashMap::new(),
        picture_of: HashMap::new(),
        layer_material_of: HashMap::new(),
        images: Vec::new(),
        textures: Vec::new(),
        texture_of: HashMap::new(),
        unlit: false,
        transform: false,
        bin: Vec::new(),
        views: Vec::new(),
        accessors: Vec::new(),
        materials: Vec::new(),
        material_of: BTreeMap::new(),
        meshes: Vec::new(),
        mesh_of: HashMap::new(),
        nodes: Vec::new(),
        skins: Vec::new(),
        animations: Vec::new(),
        rig_accessors: HashMap::new(),
    };
    let top: Vec<usize> = roots.iter().map(|n| o.node(n)).collect();
    while !o.bin.len().is_multiple_of(4) {
        o.bin.push(0);
    }
    let mut doc = json!({
        "asset": {
            "version": "2.0",
            "generator": GENERATOR,
            "extras": {
                "generator": GENERATOR,
                "geometry_version": GEOMETRY_VERSION,
                "bounds": {"min": bounds.min, "max": bounds.max},
                "frame": {"min": frame.min, "max": frame.max}
            }
        },
        "scene": 0,
        "scenes": [{"nodes": top}],
        "nodes": o.nodes,
    });
    if !o.skins.is_empty() {
        doc["skins"] = json!(o.skins);
        doc["animations"] = json!(o.animations);
    }
    for (k, v) in more {
        doc["asset"]["extras"][k] = v;
    }
    // A file with no geometry has no meshes and no buffer.
    if !o.meshes.is_empty() {
        doc["meshes"] = json!(o.meshes);
        doc["materials"] = json!(o.materials);
        doc["accessors"] = json!(o.accessors);
        doc["bufferViews"] = json!(o.views);
        doc["buffers"] = json!([{"byteLength": o.bin.len()}]);
        if !o.textures.is_empty() {
            doc["images"] = json!(o.images);
            doc["textures"] = json!(o.textures);
            // Linear filtering with mipmaps, repeating.
            doc["samplers"] =
                json!([{"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497}]);
        }
        let used: Vec<&str> = [
            (o.unlit, "KHR_materials_unlit"),
            (o.transform, "KHR_texture_transform"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
        if !used.is_empty() {
            doc["extensionsUsed"] = json!(used);
        }
    } else {
        o.bin.clear();
    }
    let bin = o.bin;
    let mut json = serde_json::to_vec(&doc).expect("glTF JSON");
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let total = 12 + 8 + json.len() + if bin.is_empty() { 0 } else { 8 + bin.len() };
    let mut out = Vec::with_capacity(total);
    out.extend(0x4654_6c67u32.to_le_bytes()); // "glTF"
    out.extend(2u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(0x4e4f_534au32.to_le_bytes()); // "JSON"
    out.extend(&json);
    if !bin.is_empty() {
        out.extend((bin.len() as u32).to_le_bytes());
        out.extend(0x004e_4942u32.to_le_bytes()); // "BIN\0"
        out.extend(&bin);
    }
    out
}

/// One pre-drawn view in `views.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewEntry {
    pub id: String,
    pub kind: String,
    pub width: u32,
    pub height: u32,
    /// `px = M[0]·(x, y, z, 1)`, `py = M[1]·(x, y, z, 1)`, game coordinates,
    /// pixel origin top-left (pixel `i` spans `[i, i + 1)`).
    pub world_to_pixel: [[f64; 4]; 2],
    /// The image, relative to `views.json`.
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth_sorted: Option<bool>,
    /// Roofs and ceilings over walkable space are cut away, so the picture
    /// shows the floors players stand on (the top view).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutaway: Option<bool>,
    /// Compass direction the camera looks from (degrees from +x towards +y);
    /// absent for the top view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub azimuth_deg: Option<f32>,
    pub elevation_deg: f32,
    /// Pixels per world unit.
    pub scale: f32,
    /// Unit vector the camera looks along (game coordinates).
    pub forward: [f32; 3],
}

/// `views.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewsFile {
    pub geometry_version: u32,
    pub map: String,
    pub bounds: Bounds,
    /// The part of the level the views are fitted to.
    pub frame: Bounds,
    pub views: Vec<ViewEntry>,
}

/// Which kind of level a map is (manifest `kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MapKind {
    Campaign,
    Multiplayer,
}

/// The manifest's entry for one map (contract: `geometry`, `views`, `kind`
/// and `bsps`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub views: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<MapKind>,
    /// Structure BSPs in `map.glb` (one node each).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bsps: Option<usize>,
    /// `halo1` for a converted Halo 1 map (`crate::live_halo1`); absent for
    /// Halo 2's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    /// Its display name, when the catalog does not have it (Halo 1 maps,
    /// mods: the package's name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// An installed mod (`crate::live_mods`): its `MapId` (as games report
    /// it), the map it is played as, and the SHA-256 of its patched map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

impl MapEntry {
    /// The entry's mod fields from its package.
    pub fn with_mod(mut self, info: &crate::live_mods::ModInfo) -> MapEntry {
        self.name = Some(info.name.clone()).filter(|n| !n.is_empty());
        self.map_id = Some(info.map_id.to_string());
        self.base = Some(info.base.clone());
        self.sha256 = Some(info.sha256.to_string());
        self
    }
}

/// Counts and timings for one map.
#[derive(Clone, Debug, Default)]
pub struct MapStats {
    pub stem: String,
    pub kind: Option<MapKind>,
    /// BSPs in the scenario, and how many made it into `map.glb`.
    pub scenario_bsps: usize,
    pub bsps: usize,
    /// Backdrop triangles split off the level (not in `triangles`).
    pub backdrop_triangles: usize,
    /// Machines placed, and their triangles (not in `triangles`).
    pub machines: usize,
    pub machine_triangles: usize,
    pub source_triangles: usize,
    pub triangles: usize,
    pub vertices: usize,
    pub failed_sections: usize,
    pub glb_bytes: usize,
    /// Layer (decal and effect) triangles kept, their materials, and the
    /// triangles dropped for want of a picture.
    pub layer_triangles: usize,
    pub layer_materials: usize,
    pub layers_dropped: usize,
    /// `sky.glb`'s size, when written.
    pub sky_bytes: usize,
    /// Textured looks (shaders with a picture) and the bytes of their
    /// pictures in `map.glb`.
    pub looks: usize,
    pub texture_bytes: usize,
    /// Scenario objects placed (not machines), their distinct models, and
    /// the models' triangles.
    pub objects: usize,
    pub object_models: usize,
    pub object_model_triangles: usize,
    /// Placements a script creates, and effects a script plays
    /// (`crate::live_scripted`).
    pub scripted_objects: usize,
    pub spawners: usize,
    pub classes: BTreeMap<&'static str, usize>,
    pub shaders_named: usize,
    pub materials: usize,
    pub load: Duration,
    pub render: Duration,
}

/// What [`extract`] wrote.
#[derive(Default)]
pub struct Extracted {
    pub maps: BTreeMap<String, MapEntry>,
    pub skipped: BTreeMap<String, String>,
    pub stats: Vec<MapStats>,
}

/// Raw blocks through the art extractor's resource files.
pub struct Raw<'a>(pub &'a mut ResourceFiles);
impl RawSource for Raw<'_> {
    fn read_raw(&mut self, p: RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        self.0.read(p.file, p.offset, size).map_err(|e| match e {
            assets::Error::Map(e) => tags::Error::Map(e),
            assets::Error::Io(e) => tags::Error::Map(e.into()),
            assets::Error::MissingResource(f) => tags::Error::MissingResource(f),
            _ => tags::Error::Invalid("raw block read rejected"),
        })
    }
}

pub type MapReader = Map<BufReader<File>>;

/// The scenario's BSP tags: block at +0x210, stride 0x44, BSP tag ID at
/// +0x14.
pub fn scenario_bsps(map: &mut MapReader) -> Result<Vec<TagId>> {
    let scenario = map.scenario().context("no scenario")?.clone();
    let location = scenario.location.context("scenario has no payload")?;
    let bytes = map.read_tag_bytes(scenario.id)?;
    let view = TagView::new(&bytes, location.address);
    Ok(view
        .block(view.at(0, 0x218)?, 0x210, 0x44)?
        .into_iter()
        .map(|b| TagId(u32::from_le_bytes([b[0x14], b[0x15], b[0x16], b[0x17]])))
        .collect())
}

/// Per BSP material, its shader's tag name. Element 0x20 bytes, shader tag
/// ID at +0xc (the render-model material layout, docs/formats/map/map-format.md). If any
/// element's ID is neither null nor a `shad` tag, the layout does not hold
/// here and the answer is `None`.
fn material_shaders(map: &mut MapReader, bsp: TagId) -> Result<Option<Vec<Option<String>>>> {
    let tag = map.tag(bsp)?.clone();
    let location = tag.location.context("BSP has no payload")?;
    let bytes = map.read_tag_bytes(bsp)?;
    let view = TagView::new(&bytes, location.address);
    let mut out = Vec::new();
    for e in view.block(view.at(0, 0xac)?, 0xa4, 0x20)? {
        let id = u32::from_le_bytes([e[0xc], e[0xd], e[0xe], e[0xf]]);
        if id == u32::MAX {
            out.push(None);
            continue;
        }
        match map.tag(TagId(id)) {
            Ok(t) if t.group == SHAD => out.push(Some(t.name.clone().unwrap_or_default())),
            _ => return Ok(None),
        }
    }
    Ok(Some(out))
}

/// A shader's template tag name (`shad +0`, tag reference; ID at +4).
pub fn shader_template(map: &mut MapReader, shader: TagId) -> Option<String> {
    let bytes = map.read_tag_bytes(shader).ok()?;
    let id = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?);
    map.tag(TagId(id)).ok().and_then(|t| t.name.clone())
}

/// Per BSP material, its shader's tag ID, or null.
fn material_shader_ids(map: &mut MapReader, bsp: TagId) -> Result<Vec<TagId>> {
    let tag = map.tag(bsp)?.clone();
    let location = tag.location.context("BSP has no payload")?;
    let bytes = map.read_tag_bytes(bsp)?;
    let view = TagView::new(&bytes, location.address);
    Ok(view
        .block(view.at(0, 0xac)?, 0xa4, 0x20)?
        .into_iter()
        .map(|e| TagId(u32::from_le_bytes([e[0xc], e[0xd], e[0xe], e[0xf]])))
        .collect())
}

/// Per BSP material, what its shader's name says, and how many shaders
/// were found.
fn material_surfaces(map: &mut MapReader, bsp: TagId) -> (Vec<Surface>, usize) {
    let (Ok(Some(names)), Ok(ids)) = (material_shaders(map, bsp), material_shader_ids(map, bsp))
    else {
        return (Vec::new(), 0);
    };
    let surfaces = names
        .iter()
        .zip(ids)
        .map(|(n, id)| {
            let template = (id != TagId::NULL)
                .then(|| shader_template(map, id))
                .flatten();
            surface_of(n.as_deref(), template.as_deref())
        })
        .collect();
    (surfaces, names.iter().flatten().count())
}

// ---- Machines ------------------------------------------------------------

/// Scenario machine placements (`scnr+0xa8`, stride 0x48) and their palette
/// (`scnr+0xb0`, stride 0x28, tag reference first): the object type table's
/// `mach` entry (docs/formats/tags/objects.md).
const MACHINES: usize = 0xa8;
const MACHINE_STRIDE: usize = 0x48;
const MACHINE_PALETTE: usize = 0xb0;
const PALETTE_STRIDE: usize = 0x28;

/// Where a scenario object sits: the common head of every placement record
/// (palette index at +0, position at +8, yaw/pitch/roll in radians at
/// +0x14, scale at +0x20). The rotation order and the scale-zero-is-one rule
/// follow the public scenario object definition; the disc check confirms
/// that the records read this way land on the level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub palette: i16,
    pub position: [f32; 3],
    /// Yaw about +z, then pitch (positive tips forward up), then roll about
    /// the forward axis.
    pub rotation: [f32; 3],
    pub scale: f32,
}

impl Placement {
    pub fn parse(b: &[u8]) -> Option<Placement> {
        let f = |o: usize| Some(f32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?));
        Some(Placement {
            palette: i16::from_le_bytes(b.get(0..2)?.try_into().ok()?),
            position: [f(8)?, f(0xc)?, f(0x10)?],
            rotation: [f(0x14)?, f(0x18)?, f(0x1c)?],
            scale: f(0x20)?,
        })
    }

    /// The object's forward, left and up axes in the world:
    /// `Rz(yaw) · Ry(−pitch) · Rx(roll)` applied to +x, +y and +z.
    pub fn axes(&self) -> [[f32; 3]; 3] {
        let [yaw, pitch, roll] = self.rotation;
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let (sr, cr) = roll.sin_cos();
        let rot = |v: [f32; 3]| {
            // Roll about x.
            let v = [v[0], cr * v[1] - sr * v[2], sr * v[1] + cr * v[2]];
            // Pitch: +x tips towards +z.
            let v = [cp * v[0] - sp * v[2], v[1], sp * v[0] + cp * v[2]];
            // Yaw about z.
            [cy * v[0] - sy * v[1], sy * v[0] + cy * v[1], v[2]]
        };
        [
            rot([1.0, 0.0, 0.0]),
            rot([0.0, 1.0, 0.0]),
            rot([0.0, 0.0, 1.0]),
        ]
    }

    /// A scale of zero (or less, or not a number) means 1.
    pub fn scale(&self) -> f32 {
        if self.scale > 0.0 { self.scale } else { 1.0 }
    }

    /// A model-space point in the world.
    pub fn transform(&self, p: [f32; 3]) -> [f32; 3] {
        let [f, l, u] = self.axes();
        let s = self.scale();
        std::array::from_fn(|k| self.position[k] + s * (p[0] * f[k] + p[1] * l[k] + p[2] * u[k]))
    }

    /// The placement as a column-major glTF node matrix, for a mesh whose
    /// points are glTF `(x, z, -y)` of model space: columns
    /// `C(s·forward)`, `C(s·up)`, `C(−s·left)` and `C(position)`, where
    /// `C` is [`to_gltf`].
    pub fn gltf_matrix(&self) -> [f32; 16] {
        let [f, l, u] = self.axes();
        let s = self.scale();
        let c0 = to_gltf(f.map(|v| s * v));
        let c1 = to_gltf(u.map(|v| s * v));
        let c2 = to_gltf(l.map(|v| -s * v));
        let t = to_gltf(self.position);
        [
            c0[0], c0[1], c0[2], 0.0, c1[0], c1[1], c1[2], 0.0, c2[0], c2[1], c2[2], 0.0, t[0],
            t[1], t[2], 1.0,
        ]
    }

    /// A model-space direction in the world (unscaled).
    pub fn rotate(&self, n: [f32; 3]) -> [f32; 3] {
        let [f, l, u] = self.axes();
        std::array::from_fn(|k| n[0] * f[k] + n[1] * l[k] + n[2] * u[k])
    }
}

/// A machine's model, model space, ready to place.
#[derive(Clone, Debug)]
pub struct MachineModel {
    /// The last path component of the `mach` tag's name.
    pub stem: String,
    /// Model space, welded; see [`object_mesh`].
    pub mesh: LevelMesh,
    rig: Option<MachineRig>,
}

type BoneFrame = ([f32; 3], [f32; 4]);

#[derive(Clone, Debug)]
struct MachineBone {
    name: String,
    parent: Option<usize>,
    rest: BoneFrame,
    track: Option<Vec<BoneFrame>>,
}

#[derive(Clone, Debug)]
struct MachineRig {
    primitives: Vec<(Class, Primitive)>,
    bones: Vec<MachineBone>,
    inverse_bind: Vec<Mat4>,
    frames: usize,
    loops: bool,
}

/// A placed object's mesh: welded like the level, but every surface is
/// `metal` unless its shader names it glass, water or foliage (facing does
/// not make an object's top a floor).
pub fn object_mesh(tris: &[Tri]) -> LevelMesh {
    let mesh = build_mesh(tris);
    let bounds = mesh.bounds;
    let mut by: BTreeMap<(Class, Option<u32>), Vec<LevelMesh>> = BTreeMap::new();
    for (c, p) in mesh.primitives {
        let c = match c {
            Class::Glass | Class::Water | Class::Foliage => c,
            _ => Class::Metal,
        };
        by.entry((c, p.look)).or_default().push(LevelMesh {
            primitives: vec![(c, p)],
            bounds,
            objects: Vec::new(),
        });
    }
    LevelMesh {
        primitives: by.values().flat_map(|m| merge(m).primitives).collect(),
        bounds,
        objects: Vec::new(),
    }
}

/// A mesh's primitives moved from model space to where `at` puts them.
pub fn place_mesh(mesh: &LevelMesh, at: &Placement) -> Vec<(Class, Primitive)> {
    mesh.primitives
        .iter()
        .map(|(c, p)| {
            (
                *c,
                Primitive {
                    positions: p.positions.iter().map(|&v| at.transform(v)).collect(),
                    normals: p.normals.iter().map(|&n| at.rotate(n)).collect(),
                    uvs: p.uvs.clone(),
                    indices: p.indices.clone(),
                    look: p.look,
                    ..Primitive::default()
                },
            )
        })
        .collect()
}

/// One machine placement: its node name (`<tag stem>_<placement index>`),
/// which of the level's machine models it shows, and where.
#[derive(Clone, Debug)]
pub struct PlacedMachine {
    pub name: String,
    pub index: usize,
    pub model: usize,
    pub at: Placement,
}

/// What a machine's shader name says: as for the level, except an
/// unnamed surface is metal.
fn machine_surface(name: Option<&str>, template: Option<&str>) -> Surface {
    match surface_of(name, template) {
        Surface::Unknown => Surface::Class(Class::Metal),
        s => s,
    }
}

/// Highest detail level drawn for a placed object (0 lowest, 5 highest):
/// high enough to read as the object, low enough to keep a level's
/// `map.glb` small.
pub const OBJECT_LOD: usize = 3;

/// Each region's first permutation at the highest detail level up to
/// [`OBJECT_LOD`] it has (or its lowest above that), without repeats.
pub fn object_sections(model: &tags::model::RenderModelGeometry) -> Vec<usize> {
    let mut out = Vec::new();
    for r in &model.regions {
        let Some(p) = r.permutations.first() else {
            continue;
        };
        let pick = p.lod_sections[..=OBJECT_LOD]
            .iter()
            .rev()
            .chain(&p.lod_sections[OBJECT_LOD + 1..])
            .flatten()
            .next();
        if let Some(&s) = pick
            && !out.contains(&s)
        {
            out.push(s);
        }
    }
    out
}

/// The drawn triangles of a render model's [`object_sections`], in model
/// space; `looks[m]` is material `m`'s textured look, if any.
pub fn model_triangles(
    model: &tags::model::RenderModelGeometry,
    surfaces: &[Surface],
    looks: &[Option<u32>],
) -> Vec<Tri> {
    let mut out = Vec::new();
    for si in object_sections(model) {
        let Some(s) = model.sections.get(si) else {
            continue;
        };
        let v = &s.vertices;
        for part in s.geometry.parts.iter().filter(|p| p.is_drawn()) {
            let surface = surfaces
                .get(usize::from(part.material))
                .copied()
                .unwrap_or(Surface::Class(Class::Metal));
            // Decals and ordinary effect layers are separate from the model.
            // Plasma travels with its placement like the rest of its mesh.
            if !surface.is_level() {
                continue;
            }
            let look = looks.get(usize::from(part.material)).copied().flatten();
            for t in s.geometry.part_triangles(part) {
                let i = t.map(usize::from);
                let Some(p) = i
                    .iter()
                    .map(|&i| v.positions.get(i).copied())
                    .collect::<Option<Vec<_>>>()
                else {
                    continue;
                };
                out.push(Tri {
                    p: [p[0], p[1], p[2]],
                    n: i.map(|i| v.normals.get(i).copied().unwrap_or([0.0; 3])),
                    surface,
                    uv: i.map(|i| v.texcoords.get(i).copied().unwrap_or([0.0; 2])),
                    look,
                });
            }
        }
    }
    out
}

/// A `mach` tag's model: object `model` (`hlmt`) -> `render_model`
/// (`mode`), through the typed object decoder.
/// `Ok(None)` for a machine with no model (nothing to draw).
fn machine_model(
    map: &mut MapReader,
    ctx: &tags::object::Context,
    files: &mut ResourceFiles,
    mach: TagId,
    looks: &mut Looks,
) -> Result<Option<MachineModel>> {
    if ctx.decode(mach)?.group != MACH {
        return Err(anyhow!("palette entry is not a machine"));
    }
    object_model(map, ctx, files, mach, Some(looks))
}

/// Why [`object_model`] has nothing to draw for an object that has a model
/// (no render model, or none of its triangles drawn): invisible helpers,
/// cinematic anchors. Machines list these as skipped; scenario objects are
/// left out quietly.
#[derive(Debug)]
pub struct NothingDrawn(pub String);

impl std::fmt::Display for NothingDrawn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NothingDrawn {}

/// Any object's model, as [`machine_model`] reads a machine's: textured
/// from `looks` when given.
pub fn object_model(
    map: &mut MapReader,
    ctx: &tags::object::Context,
    files: &mut ResourceFiles,
    object: TagId,
    looks: Option<&mut Looks>,
) -> Result<Option<MachineModel>> {
    let mut looks = looks;
    let tag = ctx.decode(object)?;
    let obje = tag.layer("obje").context("no object header")?;
    let header = tags::object::ObjectHeader::from_record(obje)?;
    if header.model.id == TagId::NULL {
        return Ok(None);
    }
    let name = tag.name.clone().unwrap_or_default();
    let hlmt = ctx
        .decode(header.model.id)
        .with_context(|| format!("{name}: object model"))?;
    let mode = hlmt
        .layer("hlmt")
        .and_then(|r| r.tag_ref("render_model"))
        .filter(|r| r.id != TagId::NULL)
        .ok_or_else(|| anyhow::Error::new(NothingDrawn("no render model".into())))?;
    let model = tags::model::RenderModelGeometry::read_in(map, mode.id, &mut Raw(files), Some(&ctx.meta))
        .with_context(|| format!("{name}: render model"))?;
    let surfaces: Vec<Surface> = model
        .materials
        .iter()
        .map(|m| {
            let name = map.tag(m.shader.id).ok().and_then(|t| t.name.clone());
            let template = shader_template(map, m.shader.id);
            machine_surface(name.as_deref(), template.as_deref())
        })
        .collect();
    let material_looks: Vec<Option<u32>> = match &mut looks {
        Some(l) => model
            .materials
            .iter()
            .map(|m| l.look_of(map, files, m.shader.id))
            .collect(),
        None => Vec::new(),
    };
    let stem = name.rsplit(['\\', '/']).next().unwrap_or(&name).to_string();
    let tris = model_triangles(&model, &surfaces, &material_looks);
    if tris.is_empty() {
        return Err(anyhow::Error::new(NothingDrawn(format!(
            "{name}: no drawn triangles in {} sections ({} regions)",
            model.sections.len(),
            model.regions.len()
        ))));
    }
    let mesh = object_mesh(&tris);
    let rig = if tag.group == MACH {
        let animation = hlmt.layer("hlmt").and_then(|r| r.tag_ref("animation"));
        let loops = map
            .read_tag_bytes(object)
            .ok()
            .and_then(|b| b.get(0x11c..0x11e).map(|v| v == [2, 0]))
            .unwrap_or(false);
        animation.filter(|r| r.id != TagId::NULL).and_then(|r| {
            match machine_rig(
                map,
                files,
                r.id,
                &model,
                &surfaces,
                &material_looks,
                loops,
            ) {
                Ok(rig) => rig,
                Err(e) => {
                    eprintln!("live art: {name}: device animation: {e:#}");
                    None
                }
            }
        })
    } else {
        None
    };
    Ok(Some(MachineModel { stem, mesh, rig }))
}

/// The engine installs a device's position channel using the "position"
/// overlay (0x00107815 -> 0x001086e0, lookup at 0x001dbd12). Placed devices
/// use the generic mode, class and type.
fn machine_rig(
    map: &mut MapReader,
    files: &mut ResourceFiles,
    id: TagId,
    model: &tags::model::RenderModelGeometry,
    surfaces: &[Surface],
    material_looks: &[Option<u32>],
    loops: bool,
) -> Result<Option<MachineRig>> {
    let graph = AnimationGraph::read(map, id)?;
    let strings = map.strings();
    let any = |name: tags::wire::StringId| name.resolve(strings).ok().flatten() == Some("any");
    let Some(action) = graph
        .modes
        .iter()
        .filter(|m| any(m.name))
        .flat_map(|m| &m.classes)
        .filter(|c| any(c.name))
        .flat_map(|c| &c.types)
        .filter(|t| any(t.name))
        .flat_map(|t| &t.overlays)
        .find(|a| a.name.resolve(strings).ok().flatten() == Some("position"))
        .copied()
    else {
        return Ok(None);
    };
    let graph = if let Ok(inherited) = usize::try_from(action.graph_index) {
        let inherited = graph
            .inheritance
            .get(inherited)
            .context("bad device graph index")?;
        AnimationGraph::read(map, inherited.graph.id)?
    } else {
        graph
    };
    let index = usize::try_from(action.animation_index).context("bad device animation index")?;
    let clip = graph.load_clip(index, &mut live_models::Res(files))?;
    let frames = clip.frame_count();
    anyhow::ensure!(
        !clip.is_aim_grid() && (2..=1024).contains(&frames),
        "bad device animation length"
    );
    let names: Vec<String> = graph
        .nodes
        .iter()
        .map(|n| {
            n.name
                .resolve(map.strings())
                .ok()
                .flatten()
                .unwrap_or("")
                .to_owned()
        })
        .collect();
    let bones: Vec<_> = model
        .nodes
        .iter()
        .map(|n| Bone {
            name: n.name.clone().unwrap_or_default(),
            parent: usize::try_from(n.wire.parent_index).ok(),
            translation: n.wire.translation,
            rotation: n.wire.orientation,
        })
        .collect();
    if bones.is_empty() {
        return Ok(None);
    }
    let parents: Vec<_> = bones.iter().map(|b| b.parent).collect();
    for (i, parent) in parents.iter().enumerate() {
        let mut p = *parent;
        for _ in 0..bones.len() {
            let Some(j) = p else { break };
            anyhow::ensure!(i != j, "cyclic device skeleton");
            p = *parents.get(j).context("bad device joint parent")?;
        }
    }
    let base: Vec<_> = bones.iter().map(|b| (b.translation, b.rotation)).collect();
    let first = clip.sample_frame(0)?;
    let overlay = (graph.animations[index].anim_type == AnimationType::Overlay).then_some(&first);
    let mut tracks = vec![Vec::with_capacity(frames); bones.len()];
    for frame in 0..frames {
        let pose = clip.sample_frame(frame)?;
        let locals = live_models::clip_locals(&bones, &names, &pose, &base, overlay);
        for (track, m) in tracks.iter_mut().zip(locals) {
            track.push(live_models::gltf_trs(&m));
        }
    }
    let inverse_bind = live_models::rest_world(&bones)
        .iter()
        .map(|m| live_models::to_gltf_frame(&live_models::invert_rigid(m)))
        .collect();
    let joints: Vec<_> = bones
        .iter()
        .zip(tracks)
        .map(|(bone, track)| {
            let rest = NodeTransform {
                translation: bone.translation,
                rotation: bone.rotation,
                ..NodeTransform::default()
            };
            MachineBone {
                name: bone.name.clone(),
                parent: bone.parent,
                rest: live_models::gltf_trs(&rest.matrix()),
                track: (track.windows(2).any(|w| w[0] != w[1]) || overlay.is_none())
                    .then_some(track),
            }
        })
        .collect();
    if joints.iter().all(|j| j.track.is_none()) {
        return Ok(None);
    }

    let skip: Vec<_> = surfaces.iter().map(|s| !s.is_level()).collect();
    let mut primitives = BTreeMap::<_, Primitive>::new();
    for piece in live_models::pieces(model, &object_sections(model), &skip) {
        let class = match surfaces.get(piece.material) {
            Some(Surface::Class(c @ (Class::Glass | Class::Water | Class::Foliage))) => *c,
            _ => Class::Metal,
        };
        let look = material_looks
            .get(piece.material)
            .copied()
            .flatten()
            .filter(|_| !class.transparent());
        let p = primitives
            .entry((class, look))
            .or_insert_with(|| Primitive {
                look,
                ..Primitive::default()
            });
        let start = p.positions.len() as u32;
        p.positions.extend(piece.positions);
        p.normals.extend(piece.normals.into_iter().map(|n| {
            let len = dot(n, n).sqrt();
            if len > 0.0 {
                n.map(|v| v / len)
            } else {
                [0.0, 0.0, 1.0]
            }
        }));
        p.uvs.extend(piece.uvs);
        p.indices
            .extend(piece.triangles.into_iter().flatten().map(|i| i + start));
        p.skin.extend(
            piece
                .nodes
                .into_iter()
                .zip(piece.weights)
                .map(|(n, w)| live_models::joint_weights(n, w, bones.len())),
        );
    }
    if primitives.is_empty() {
        return Ok(None);
    }
    Ok(Some(MachineRig {
        primitives: primitives
            .into_iter()
            .map(|((class, _), p)| (class, p))
            .collect(),
        bones: joints,
        inverse_bind,
        frames,
        loops,
    }))
}

/// The scenario's machine models (each read once) and placements. A
/// placement that cannot be read goes to `skipped` under
/// `map/<stem>/machine_<index>`; one whose machine has no model is not
/// drawn.
fn load_machines(
    map: &mut MapReader,
    files: &mut ResourceFiles,
    stem: &str,
    skipped: &mut BTreeMap<String, String>,
    looks: &mut Looks,
) -> Result<(Vec<MachineModel>, Vec<PlacedMachine>)> {
    let scenario = map.scenario().context("no scenario")?.clone();
    let location = scenario.location.context("scenario has no payload")?;
    let bytes = map.read_tag_bytes(scenario.id)?;
    let view = TagView::new(&bytes, location.address);
    let root = view.at(0, MACHINE_PALETTE + 8)?;
    let placements = view.block(root, MACHINES, MACHINE_STRIDE)?;
    if placements.is_empty() {
        return Ok(Default::default());
    }
    let palette: Vec<TagId> = view
        .block(root, MACHINE_PALETTE, PALETTE_STRIDE)?
        .into_iter()
        .map(|e| TagId(u32::from_le_bytes([e[4], e[5], e[6], e[7]])))
        .collect();
    let ctx = tags::object::Context::read(map)?;
    // Palette index -> index into `models`, or why not.
    let mut loaded: HashMap<i16, Result<Option<usize>, String>> = HashMap::new();
    let mut models = Vec::new();
    let mut out = Vec::new();
    for (i, rec) in placements.into_iter().enumerate() {
        let key = format!("map/{stem}/machine_{i}");
        let Some(at) = Placement::parse(rec) else {
            skipped.insert(key, "short placement record".into());
            continue;
        };
        let Some(&id) = usize::try_from(at.palette)
            .ok()
            .and_then(|p| palette.get(p))
        else {
            // No palette entry: nothing is placed (the engine skips these).
            continue;
        };
        if id == TagId::NULL {
            continue;
        }
        if !at
            .position
            .iter()
            .chain(&at.rotation)
            .all(|v| v.is_finite())
        {
            skipped.insert(key, "placement is not finite".into());
            continue;
        }
        let model = loaded.entry(at.palette).or_insert_with(|| {
            match machine_model(map, &ctx, files, id, looks) {
                Ok(Some(m)) => {
                    models.push(m);
                    Ok(Some(models.len() - 1))
                }
                Ok(None) => Ok(None),
                Err(e) => Err(format!("{e:#}")),
            }
        });
        match model {
            Ok(None) => {}
            Ok(Some(m)) => out.push(PlacedMachine {
                name: format!("{}_{i}", models[*m].stem),
                index: i,
                model: *m,
                at,
            }),
            Err(why) => {
                skipped.insert(key, why.clone());
            }
        }
    }
    Ok((models, out))
}

/// A loaded map, ready to draw.
pub struct Level {
    pub stem: String,
    pub kind: MapKind,
    /// How many structure BSPs the scenario lists.
    pub bsp_count: usize,
    /// Every BSP that loaded: its index in the scenario and its mesh.
    pub bsps: Vec<(usize, LevelMesh)>,
    /// Per BSP index, its backdrop: the huge triangles split off the level
    /// ([`is_backdrop`]). In `map.glb`, not in the views.
    pub backdrops: BTreeMap<usize, LevelMesh>,
    /// BSPs only cinematics use ([`gameplay_bsps`]); empty when unknown or
    /// for a single-BSP scenario.
    pub cinematic: BTreeSet<usize>,
    /// Teleporters and lifts (`asset.extras.features` when not empty).
    pub features: Features,
    /// The scenario's machine models (model space) and placements.
    pub machine_models: Vec<MachineModel>,
    pub machines: Vec<PlacedMachine>,
    /// All BSPs together, with the machines as `objects`, for the views.
    pub mesh: LevelMesh,
    pub frame: Bounds,
    pub shadow: ShadowMap,
    /// What was left out of this level, by manifest `skipped` key.
    pub skipped: BTreeMap<String, String>,
    /// Per BSP index, its layers (decals and effects), a primitive per
    /// material, into `layer_materials`.
    pub layers: BTreeMap<usize, Vec<LayerPrim>>,
    pub layer_materials: Vec<LayerMaterial>,
    /// Per BSP index, its tag's file name (`extras.name`).
    pub bsp_names: BTreeMap<usize, String>,
    /// The level's sky (`asset.extras.sky`), when it has one, and its
    /// model's glb (`sky.glb`).
    pub sky: Option<crate::live_sky::SkyInfo>,
    pub sky_glb: Option<Vec<u8>>,
    /// Where it rains or snows (`asset.extras.weather`).
    pub weather: Vec<crate::live_weather::Weather>,
    /// The textured looks of the level's and its objects' surfaces.
    pub looks: Looks,
    /// The scenario's other objects (scenery, crates, weapons, ...): their
    /// models (model space) and placements, for the `scenario` node.
    pub object_models: Vec<MachineModel>,
    pub objects: Vec<crate::live_scenario::PlacedObject>,
    /// Effects the scenario's scripts play, where and how often
    /// (`asset.extras.spawners`; `crate::live_scripted`).
    pub spawners: Vec<crate::live_scripted::EffectSpawner>,
}

impl Level {
    /// The level from its BSP meshes (scenario index, mesh or why it failed).
    /// Fails only when no BSP has drawn geometry.
    pub fn build(
        stem: &str,
        kind: MapKind,
        bsps: Vec<(usize, Result<LevelMesh>)>,
    ) -> Result<Level> {
        let bsp_count = bsps.len();
        let mut skipped = BTreeMap::new();
        let mut kept = Vec::new();
        for (i, m) in bsps {
            match m {
                Ok(m) if !m.primitives.is_empty() => kept.push((i, m)),
                Ok(_) => {
                    skipped.insert(
                        format!("map/{stem}/bsp_{i}"),
                        "no drawn level geometry".into(),
                    );
                }
                Err(e) => {
                    skipped.insert(format!("map/{stem}/bsp_{i}"), format!("{e:#}"));
                }
            }
        }
        if kept.is_empty() {
            return Err(match skipped.into_values().next() {
                Some(why) if bsp_count == 1 => anyhow!(why),
                _ => anyhow!("no drawn level geometry"),
            });
        }
        let mesh = merge(kept.iter().map(|(_, m)| m));
        let frame = frame(&mesh);
        let shadow = live_render::shadow_map(&mesh, &frame);
        Ok(Level {
            stem: stem.to_string(),
            kind,
            bsp_count,
            bsps: kept,
            backdrops: BTreeMap::new(),
            cinematic: BTreeSet::new(),
            features: Features::default(),
            machine_models: Vec::new(),
            machines: Vec::new(),
            mesh,
            frame,
            shadow,
            skipped,
            layers: BTreeMap::new(),
            layer_materials: Vec::new(),
            bsp_names: BTreeMap::new(),
            sky: None,
            sky_glb: None,
            weather: Vec::new(),
            looks: Looks::default(),
            object_models: Vec::new(),
            objects: Vec::new(),
            spawners: Vec::new(),
        })
    }

    /// Marks the BSPs only cinematics use: flagged in `map.glb` and left
    /// out of the views and their frame, unless that would leave nothing.
    /// Call before [`Level::with_machines`].
    pub fn with_cinematic(mut self, cinematic: BTreeSet<usize>) -> Level {
        let gameplay: Vec<&LevelMesh> = self
            .bsps
            .iter()
            .filter(|(i, _)| !cinematic.contains(i))
            .map(|(_, m)| m)
            .collect();
        if !gameplay.is_empty() && gameplay.len() < self.bsps.len() {
            self.mesh = merge(gameplay);
            self.frame = frame(&self.mesh);
            self.shadow = live_render::shadow_map(&self.mesh, &self.frame);
        }
        self.cinematic = cinematic;
        self
    }

    /// Frames the views for a low-poly level ([`SPARSE_LEAST`]): a
    /// converted Halo 1 map. Call after [`Level::with_cinematic`].
    pub fn with_sparse_frame(mut self) -> Level {
        self.frame = frame_with(&self.mesh, SPARSE_LEAST);
        self.shadow = live_render::shadow_map(&self.mesh, &self.frame);
        self
    }

    /// Adds placed machines: kept for `map.glb` and drawn in the views.
    pub fn with_machines(mut self, models: Vec<MachineModel>, placed: Vec<PlacedMachine>) -> Level {
        let world: Vec<LevelMesh> = placed
            .iter()
            .map(|m| LevelMesh {
                primitives: place_mesh(&models[m.model].mesh, &m.at),
                bounds: Bounds::EMPTY,
                objects: Vec::new(),
            })
            .collect();
        self.mesh.objects = merge(&world).primitives;
        self.shadow = live_render::shadow_map(&self.mesh, &self.frame);
        self.machine_models = models;
        self.machines = placed;
        self
    }

    /// The `map.glb` nodes: `structure` when the scenario has one BSP,
    /// else `bsp_<index>` per BSP (scenario index) with `extras.bsp` (and
    /// `extras.cinematic` when only cinematics load it), each with a
    /// `backdrop_<index>` (`backdrop`) child when it has backdrop
    /// triangles; then,
    /// when there are any, a `machines` node with a child per placed
    /// machine.
    pub fn nodes(&self) -> Vec<GlbNode<'_>> {
        let mut nodes: Vec<GlbNode<'_>> = self
            .bsps
            .iter()
            .map(|(i, m)| {
                let name = if self.bsp_count == 1 {
                    "structure".to_string()
                } else {
                    format!("bsp_{i}")
                };
                let mut node = GlbNode::mesh(name.clone(), m);
                if self.bsp_count > 1 {
                    let mut e = serde_json::json!({ "bsp": i });
                    if self.cinematic.contains(i) {
                        e["cinematic"] = serde_json::json!(true);
                    }
                    if let Some(n) = self.bsp_names.get(i) {
                        e["name"] = serde_json::json!(n);
                    }
                    node.extras = Some(e);
                }
                if let Some(layers) = self.layers.get(i) {
                    let suffix = if self.bsp_count == 1 {
                        String::new()
                    } else {
                        format!("_{i}")
                    };
                    for (group, key, extras) in [
                        (
                            crate::live_layers::Group::Decal,
                            "decals",
                            serde_json::json!({"decals": true}),
                        ),
                        (
                            crate::live_layers::Group::Effect,
                            "effects",
                            serde_json::json!({"effects": true}),
                        ),
                    ] {
                        let start = layers.partition_point(|p| {
                            self.layer_materials[p.material].layer.group < group
                        });
                        let end = layers.partition_point(|p| {
                            self.layer_materials[p.material].layer.group <= group
                        });
                        if start < end {
                            node.children.push(GlbNode::layers(
                                format!("{key}{suffix}"),
                                &layers[start..end],
                                extras,
                            ));
                        }
                    }
                }
                if let Some(b) = self.backdrops.get(i) {
                    node.children.push(GlbNode {
                        extras: Some(serde_json::json!({ "backdrop": true })),
                        ..GlbNode::mesh(
                            if self.bsp_count == 1 {
                                "backdrop".to_string()
                            } else {
                                format!("backdrop_{i}")
                            },
                            b,
                        )
                    });
                }
                node
            })
            .collect();
        if !self.machines.is_empty() {
            nodes.push(GlbNode {
                name: "machines".into(),
                mesh: None,
                layers: &[],
                extras: None,
                matrix: None,
                rig: None,
                children: self
                    .machines
                    .iter()
                    .map(|m| {
                        let model = &self.machine_models[m.model];
                        let [forward, _, up] = m.at.axes();
                        let mut extras = serde_json::json!({
                            "pos": m.at.position,
                            "forward": forward,
                            "up": up,
                            "scale": m.at.scale(),
                        });
                        let mut node = GlbNode::mesh(&m.name, &model.mesh);
                        node.matrix = Some(m.at.gltf_matrix());
                        if let Some(rig) = &model.rig {
                            node.mesh = Some(&rig.primitives);
                            node.rig = Some((rig, m.index));
                            extras["device"] =
                                serde_json::json!({"index": m.index, "loop": rig.loops});
                        }
                        node.extras = Some(extras);
                        node
                    })
                    .collect(),
            });
        }
        if !self.objects.is_empty() {
            nodes.push(GlbNode {
                name: "scenario".into(),
                mesh: None,
                layers: &[],
                extras: None,
                matrix: None,
                rig: None,
                children: self
                    .objects
                    .iter()
                    .map(|o| {
                        let model = &self.object_models[o.model];
                        GlbNode {
                            matrix: Some(o.at.gltf_matrix()),
                            extras: Some(o.extras(&model.stem)),
                            ..GlbNode::mesh(model.stem.clone(), &model.mesh)
                        }
                        .named(o.name())
                    })
                    .collect(),
            });
        }
        nodes
    }

    #[cfg(test)]
    pub fn glb(&self) -> Vec<u8> {
        self.glb_and_pictures(false).0
    }

    /// `map.glb` with its surface pictures embedded, or (`external`)
    /// naming them as files beside it ([`Pictures::file`]), and the
    /// pictures.
    pub fn glb_and_pictures(&self, external: bool) -> (Vec<u8>, Pictures<'_>) {
        let mut pictures = Pictures::new(&self.looks, crate::live_looks::TEXTURE_BUDGET);
        pictures.external = external;
        let mut more = serde_json::Map::new();
        if !self.features.is_empty() {
            more.insert(
                "features".into(),
                serde_json::to_value(&self.features).expect("plain data"),
            );
        }
        if let Some(sky) = &self.sky {
            more.insert("sky".into(), serde_json::to_value(sky).expect("plain data"));
        }
        if !self.weather.is_empty() {
            more.insert(
                "weather".into(),
                serde_json::to_value(&self.weather).expect("plain data"),
            );
        }
        if !self.spawners.is_empty() {
            more.insert(
                "spawners".into(),
                serde_json::to_value(&self.spawners).expect("plain data"),
            );
        }
        let glb = write_nodes_with(
            &self.nodes(),
            self.mesh.bounds,
            self.frame,
            more,
            &self.layer_materials,
            &pictures,
        );
        (glb, pictures)
    }

    /// Writes `map.glb` into `dir` and its surface pictures under
    /// `dir/tex/`. Returns the glb's size and the pictures'.
    pub fn write_glb(&self, dir: &Path) -> Result<(usize, usize)> {
        let (glb, pictures) = self.glb_and_pictures(true);
        let tex = dir.join(TEXTURE_DIR);
        let _ = fs::remove_dir_all(&tex);
        if !pictures.encoded.is_empty() {
            fs::create_dir_all(&tex)?;
        }
        for (key, e) in &pictures.encoded {
            fs::write(dir.join(Pictures::file(*key, e)), &e.bytes)?;
        }
        fs::write(dir.join("map.glb"), &glb)?;
        // Geometry compresses to about a third; the art server sends this
        // copy to browsers that take gzip (docs/live/live-server/art/live-art.md, "Loading").
        fs::write(dir.join("map.glb.gz"), gzip(&glb)?)?;
        Ok((glb.len(), pictures.bytes()))
    }

    /// Adds a BSP's layer triangles: materials by shader (`shaders[m]` is
    /// the BSP material's shader and its tag name, `surfaces[m]` its surface), one per
    /// shader across the level, with `texture` giving each its picture.
    /// Layers without a picture are dropped unless they are glows. Returns
    /// how many triangles were dropped. Layer primitives are kept sorted
    /// by group (decals first).
    pub fn add_layers(
        &mut self,
        bsp: usize,
        tris: &[LayerTri],
        shaders: &[(TagId, String)],
        surfaces: &[Surface],
        mut texture: impl FnMut(TagId, Layer) -> Option<std::sync::Arc<crate::live_layers::Texture>>,
    ) -> usize {
        let mut of: HashMap<usize, Option<usize>> = HashMap::new();
        let mut kept = Vec::new();
        let mut dropped = 0;
        for t in tris {
            let slot = *of.entry(t.material).or_insert_with(|| {
                let Some(Surface::Layer(layer)) = surfaces.get(t.material).copied() else {
                    return None;
                };
                let (id, name) = shaders.get(t.material)?.clone();
                if let Some(k) = self.layer_materials.iter().position(|m| m.shader == id.0) {
                    return Some(k);
                }
                let tex = texture(id, layer);
                if tex.is_none() && !layer.drawn_without_texture() {
                    return None;
                }
                let layer = tex.as_ref().map_or(layer, |t| layer.with_picture(&t.image));
                self.layer_materials.push(LayerMaterial {
                    shader: id.0,
                    name: name.rsplit(['\\', '/']).next().unwrap_or(&name).to_string(),
                    layer,
                    texture: tex,
                });
                Some(self.layer_materials.len() - 1)
            });
            match slot {
                Some(k) => kept.push(LayerTri { material: k, ..*t }),
                None => dropped += 1,
            }
        }
        let mut prims = crate::live_layers::build_layer_prims(&kept);
        prims.sort_by_key(|p| (self.layer_materials[p.material].layer.group, p.material));
        if !prims.is_empty() {
            self.layers.insert(bsp, prims);
        }
        dropped
    }
}

/// Meshes concatenated, a primitive per class and look.
pub fn merge<'a>(meshes: impl IntoIterator<Item = &'a LevelMesh>) -> LevelMesh {
    let mut by: BTreeMap<(Class, Option<u32>), Primitive> = BTreeMap::new();
    let mut bounds = Bounds::EMPTY;
    for m in meshes {
        for k in [m.bounds.min, m.bounds.max] {
            bounds.add(k);
        }
        for (c, p) in &m.primitives {
            let out = by.entry((*c, p.look)).or_insert_with(|| Primitive {
                look: p.look,
                ..Primitive::default()
            });
            let base = out.positions.len() as u32;
            out.positions.extend(&p.positions);
            out.normals.extend(&p.normals);
            if p.look.is_some() {
                out.uvs.extend(&p.uvs);
            }
            out.indices.extend(p.indices.iter().map(|i| i + base));
        }
    }
    LevelMesh {
        primitives: by.into_iter().map(|((c, _), p)| (c, p)).collect(),
        bounds,
        objects: Vec::new(),
    }
}

/// A triangle at least this big (world units², half the cross product) is
/// backdrop: sea floor and distant terrain planes around a campaign level.
/// The biggest level triangle on a retail multiplayer map is about 1,500;
/// campaign backdrop planes run from about 5,000 to 100,000.
pub const BACKDROP_AREA: f32 = 4000.0;

/// Whether a triangle is big enough to seed a backdrop plane. Water is
/// never backdrop: a sea or lake surface is part of the picture.
pub fn is_backdrop(t: &Tri) -> bool {
    let f = cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0]));
    t.surface != Surface::Class(Class::Water) && dot(f, f).sqrt() / 2.0 >= BACKDROP_AREA
}

/// Splits a BSP's triangles into (level, backdrop). Backdrop is every
/// [`is_backdrop`] triangle and, grown from each, every triangle reached
/// through shared corners that has the same surface and lies in that
/// seed's plane (normal within about 6 degrees, corners within 0.5
/// units), so a backdrop plane goes whole, not leaving its smaller
/// triangles as shards.
pub fn split_backdrop(tris: Vec<Tri>) -> (Vec<Tri>, Vec<Tri>) {
    let key = |p: [f32; 3]| p.map(|v| (v * 64.0).round() as i64);
    let mut at: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    for (i, t) in tris.iter().enumerate() {
        for p in t.p {
            at.entry(key(p)).or_default().push(i);
        }
    }
    let face = |t: &Tri| normalize(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
    let mut backdrop = vec![false; tris.len()];
    for seed in 0..tris.len() {
        if backdrop[seed] || !is_backdrop(&tris[seed]) {
            continue;
        }
        let (n, origin, surface) = (face(&tris[seed]), tris[seed].p[0], tris[seed].surface);
        let in_plane = |t: &Tri| {
            t.surface == surface
                && dot(face(t), n) >= 0.995
                && t.p.iter().all(|&p| dot(sub(p, origin), n).abs() <= 0.5)
        };
        backdrop[seed] = true;
        let mut stack = vec![seed];
        while let Some(i) = stack.pop() {
            for p in tris[i].p {
                for &j in &at[&key(p)] {
                    if !backdrop[j] && in_plane(&tris[j]) {
                        backdrop[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
    }
    let (mut level, mut back) = (Vec::new(), Vec::new());
    for (t, b) in tris.into_iter().zip(backdrop) {
        if b { back.push(t) } else { level.push(t) }
    }
    (level, back)
}

/// How far past the netgame points' box the playable space reaches, as a
/// fraction of the box's longest side (and at least [`PLAYABLE_LEAST`]).
const PLAYABLE_MARGIN: f32 = 0.3;
/// The least margin (world units) past the netgame points' box.
const PLAYABLE_LEAST: f32 = 25.0;

/// The playable space of a multiplayer level whose structure carries its
/// out-of-bounds backdrop as ordinary small triangles (Halo 3's rings,
/// towers and far shells, which [`is_backdrop`] cannot tell by size): the
/// box of the scenario's netgame points (`live_features::netgame_points`),
/// grown by [`PLAYABLE_MARGIN`]. `None` with fewer than 8 points.
pub fn playable_box(points: &[[f32; 3]]) -> Option<Bounds> {
    if points.len() < 8 {
        return None;
    }
    let mut b = Bounds::EMPTY;
    for p in points {
        b.add(*p);
    }
    let side = (0..3).map(|k| b.max[k] - b.min[k]).fold(0.0, f32::max);
    let margin = (side * PLAYABLE_MARGIN).max(PLAYABLE_LEAST);
    for k in 0..3 {
        b.min[k] -= margin;
        b.max[k] += margin;
    }
    Some(b)
}

/// Splits triangles into (inside, outside) the box by centroid; the
/// outside is backdrop. Nothing is split when it would leave no level.
pub fn split_outside(tris: Vec<Tri>, playable: &Bounds) -> (Vec<Tri>, Vec<Tri>) {
    let inside = |t: &Tri| {
        (0..3).all(|k| {
            let c = (t.p[0][k] + t.p[1][k] + t.p[2][k]) / 3.0;
            c >= playable.min[k] && c <= playable.max[k]
        })
    };
    let (level, back): (Vec<Tri>, Vec<Tri>) = tris.into_iter().partition(|t| inside(t));
    if level.is_empty() {
        return (back, Vec::new());
    }
    (level, back)
}

/// The scenario's BSP switch trigger volumes (`scnr+0x130`, 0xe-byte
/// entries: trigger volume, source BSP, destination BSP as i16s).
const BSP_SWITCHES: usize = 0x130;
const BSP_SWITCH_STRIDE: usize = 0xe;

/// `(source, destination)` of every BSP switch trigger volume.
fn bsp_switches(map: &mut MapReader) -> Result<Vec<(i16, i16)>> {
    let scenario = map.scenario().context("no scenario")?.clone();
    let location = scenario.location.context("scenario has no payload")?;
    let bytes = map.read_tag_bytes(scenario.id)?;
    let view = TagView::new(&bytes, location.address);
    Ok(view
        .block(
            view.at(0, BSP_SWITCHES + 8)?,
            BSP_SWITCHES,
            BSP_SWITCH_STRIDE,
        )?
        .into_iter()
        .map(|e| {
            (
                i16::from_le_bytes([e[2], e[3]]),
                i16::from_le_bytes([e[4], e[5]]),
            )
        })
        .collect())
}

/// The BSP indices a script switches to by number: `(switch_bsp <n>)` in
/// the decompiled source. Cinematics switch by BSP name instead.
pub fn scripted_switches(source: &str) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    for (at, _) in source.match_indices("(switch_bsp ") {
        let rest = &source[at + "(switch_bsp ".len()..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let (Ok(n), Some(')' | ' ')) = (digits.parse(), rest[digits.len()..].chars().next()) {
            out.insert(n);
        }
    }
    out
}

/// The BSPs gameplay reaches: the first (where a level starts), every end
/// of a BSP switch trigger volume, and every BSP a script switches to by
/// number. The rest are only ever loaded by cinematics (by name).
pub fn gameplay_from(switches: &[(i16, i16)], scripted: &BTreeSet<usize>) -> BTreeSet<usize> {
    let mut out: BTreeSet<usize> = scripted.clone();
    out.insert(0);
    for &(a, b) in switches {
        out.extend([a, b].into_iter().filter_map(|v| usize::try_from(v).ok()));
    }
    out
}

/// A map's scripts, decompiled with the disc's own executable.
fn script_source(disc: &Disc, map: &mut MapReader) -> Result<String> {
    let bytes = disc.read("/default.xbe")?;
    let xbe = xbe::Xbe::parse(&bytes)?;
    let mut catalog = hs::Catalog::from_xbe(&xbe)?.with_host_builtins();
    let scripts = hs::Scenario::read(map)?;
    catalog.observe(&scripts)?;
    Ok(scripts.decompile(&catalog, None)?.source)
}

/// [`gameplay_from`] for a map: its switch volumes and its scripts' source.
fn gameplay_bsps(map: &mut MapReader, source: &Result<String>) -> Result<BTreeSet<usize>> {
    let switches = bsp_switches(map)?;
    let source = source.as_ref().map_err(|e| anyhow!("{e:#}"))?;
    Ok(gameplay_from(&switches, &scripted_switches(source)))
}

/// Opens one map and builds its level, one mesh per scenario BSP. A BSP
/// that cannot be read is left out (and listed in `Level::skipped`).
fn load_level(disc: &Disc, m: &MapFile, kind: MapKind, stats: &mut MapStats) -> Result<Level> {
    let (mut map, mut files) = disc.open(m)?;
    let mut bsps = Vec::new();
    // Per BSP: its layer triangles, its materials' shaders and surfaces.
    type BspLayers = (Vec<LayerTri>, Vec<(TagId, String)>, Vec<Surface>);
    let mut bsp_layers: BTreeMap<usize, BspLayers> = BTreeMap::new();
    let mut bsp_names = BTreeMap::new();
    let mut looks = Looks::default();
    // A store level's pictures are in its texture packs (`live_store_looks`).
    let packs = m.halo1.as_ref().map(|h| h.packs.as_slice()).unwrap_or_default();
    let _packs = crate::live_store_looks::activate(packs);
    // A Halo 3 level's backdrop is ordinary geometry: only where the game
    // is played tells it from the level; its Forerunner shaders are named
    // for their metal, which would draw the structures as dark slate.
    let halo3 = m.halo1.as_ref().and_then(|h| h.game.as_deref()) == Some("halo3");
    let playable = if halo3 && kind == MapKind::Multiplayer {
        crate::live_features::netgame_points(&mut map)
            .ok()
            .and_then(|p| playable_box(&p))
    } else {
        None
    };
    for (i, bsp_id) in scenario_bsps(&mut map)?.into_iter().enumerate() {
        if let Some(n) = map.tag(bsp_id).ok().and_then(|t| t.name.clone()) {
            bsp_names.insert(i, n.rsplit(['\\', '/']).next().unwrap_or(&n).to_string());
        }
        let mesh = (|| {
            if bsp_id == TagId::NULL {
                return Err(anyhow!("no BSP tag"));
            }
            let (mut surfaces, named) = material_surfaces(&mut map, bsp_id);
            if halo3 {
                for s in &mut surfaces {
                    if *s == Surface::Class(Class::Metal) {
                        *s = Surface::Unknown;
                    }
                }
            }
            stats.shaders_named += named;
            stats.materials += surfaces.len();
            let bsp = StructureRender::read(&mut map, bsp_id)
                .with_context(|| format!("reading BSP {bsp_id}"))?;
            // Pictures for solid surfaces and the plasma pass.
            let material_looks: Vec<Option<u32>> = material_shader_ids(&mut map, bsp_id)
                .unwrap_or_default()
                .into_iter()
                .enumerate()
                .map(|(m, id)| match surfaces.get(m) {
                    Some(Surface::Class(Class::Glass | Class::Water)) => None,
                    Some(s) if !s.is_level() => None,
                    _ => looks.look_of(&mut map, &mut files, id),
                })
                .collect();
            // A wide twin's sections are its `wgeo` tag's (docs/engine/wide-geometry.md).
            let sections = StructureSections::read(&mut map, &mut Raw(&mut files), bsp_id)
                .map_err(|e| anyhow!("BSP {bsp_id}: {e}"))?;
            let (t, layers, failed) =
                bsp_geometry(&bsp, &sections, &mut Raw(&mut files), &surfaces, &material_looks);
            stats.failed_sections += failed;
            stats.source_triangles += t.len();
            if !layers.is_empty() {
                let shaders = material_shader_ids(&mut map, bsp_id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|id| {
                        let name = map.tag(id).ok().and_then(|t| t.name.clone());
                        (id, name.unwrap_or_default())
                    })
                    .collect();
                bsp_layers.insert(i, (layers, shaders, surfaces));
            }
            let (level, mut backdrop) = split_backdrop(t);
            let level = match &playable {
                Some(p) => {
                    let (level, outside) = split_outside(level, p);
                    backdrop.extend(outside);
                    level
                }
                None => level,
            };
            Ok((build_mesh(&level), build_mesh(&backdrop)))
        })();
        bsps.push((i, mesh));
    }
    // A level over the web viewer's budget (Halo 3's campaign BSPs carry
    // millions of triangles) is simplified, every primitive alike.
    let total: usize = bsps
        .iter()
        .filter_map(|(_, r)| r.as_ref().ok())
        .map(|(l, b)| l.triangles() + b.triangles())
        .sum();
    if total > LEVEL_TRIANGLE_BUDGET {
        let ratio = LEVEL_TRIANGLE_BUDGET as f32 / total as f32;
        for (l, b) in bsps.iter_mut().filter_map(|(_, r)| r.as_mut().ok()) {
            l.simplify(ratio);
            b.simplify(ratio);
        }
    }
    let mut backdrops = BTreeMap::new();
    let bsps = bsps
        .into_iter()
        .map(|(i, r)| {
            (
                i,
                r.map(|(level, backdrop)| {
                    if !backdrop.primitives.is_empty() {
                        backdrops.insert(i, backdrop);
                    }
                    level
                }),
            )
        })
        .collect();
    let mut level = Level::build(m.name(), kind, bsps)?;
    level.looks = looks;
    level.backdrops = backdrops;
    level.bsp_names = bsp_names;
    // Layers of the BSPs that made it in, their pictures read once per bitmap.
    let mut cache = HashMap::new();
    for (i, (tris, shaders, surfaces)) in bsp_layers {
        if !level.bsps.iter().any(|(k, _)| *k == i) {
            continue;
        }
        stats.layers_dropped += level.add_layers(i, &tris, &shaders, &surfaces, |id, layer| {
            crate::live_layers::shader_texture(&mut map, &mut files, id, layer, &mut cache)
        });
    }
    stats.layer_triangles = level
        .layers
        .values()
        .flatten()
        .map(LayerPrim::triangles)
        .sum();
    stats.layer_materials = level.layer_materials.len();
    match crate::live_weather::read_level_weather(&mut map) {
        Ok(w) => level.weather = w,
        Err(e) => {
            level
                .skipped
                .insert(format!("map/{}/weather", m.name()), format!("{e:#}"));
        }
    }
    match crate::live_sky::read_level_sky(&mut map, &mut files) {
        Ok(Some((info, glb))) => {
            match glb {
                Ok(b) => level.sky_glb = Some(b),
                Err(e) => {
                    level
                        .skipped
                        .insert(format!("map/{}/sky", m.name()), format!("{e:#}"));
                }
            }
            level.sky = Some(info);
        }
        Ok(None) => {}
        Err(e) => {
            level
                .skipped
                .insert(format!("map/{}/sky", m.name()), format!("{e:#}"));
        }
    }
    stats.backdrop_triangles = level.backdrops.values().map(LevelMesh::triangles).sum();
    // The scripts, read once: for the BSPs gameplay reaches and for what
    // they spawn.
    let source = script_source(disc, &mut map);
    if level.bsp_count > 1 {
        match gameplay_bsps(&mut map, &source) {
            Ok(g) => {
                let cinematic = (0..level.bsp_count).filter(|i| !g.contains(i)).collect();
                level = level.with_cinematic(cinematic);
            }
            Err(e) => {
                level
                    .skipped
                    .insert(format!("map/{}/cinematic", m.name()), format!("{e:#}"));
            }
        }
    }
    if m.halo1.is_some() {
        level = level.with_sparse_frame();
    }
    let mut skipped = BTreeMap::new();
    let lifts = kind == MapKind::Multiplayer;
    match read_features(&mut map, &mut files, m.name(), lifts, &mut skipped) {
        Ok(f) => level.features = f,
        Err(e) => {
            skipped.insert(format!("map/{}/features", m.name()), format!("{e:#}"));
        }
    }
    match load_machines(
        &mut map,
        &mut files,
        m.name(),
        &mut skipped,
        &mut level.looks,
    ) {
        Ok((models, placed)) => {
            stats.machines = placed.len();
            stats.machine_triangles = placed
                .iter()
                .map(|p| models[p.model].mesh.triangles())
                .sum();
            level = level.with_machines(models, placed);
        }
        Err(e) => {
            skipped.insert(format!("map/{}/machines", m.name()), format!("{e:#}"));
        }
    }
    let scripted = match &source {
        Ok(src) => crate::live_scenario::read_scripted(&mut map, src).unwrap_or_else(|e| {
            skipped.insert(format!("map/{}/scripts", m.name()), format!("{e:#}"));
            Default::default()
        }),
        Err(e) => {
            skipped.insert(format!("map/{}/scripts", m.name()), format!("{e:#}"));
            Default::default()
        }
    };
    if !scripted.unresolved.is_empty() {
        let names: Vec<&str> = scripted.unresolved.iter().map(String::as_str).collect();
        skipped.insert(
            format!("map/{}/scripts", m.name()),
            format!("names the scenario does not have: {}", names.join(", ")),
        );
    }
    stats.scripted_objects = scripted.placements.len();
    stats.spawners = scripted.effects.len();
    level.spawners = scripted.effects.clone();
    match crate::live_scenario::load_objects(
        &mut map,
        &mut files,
        m.name(),
        level.bsp_count,
        &mut skipped,
        &mut level.looks,
        &scripted,
    ) {
        Ok((models, placed)) => {
            stats.objects = placed.len();
            stats.object_models = models.len();
            stats.object_model_triangles = models.iter().map(|m| m.mesh.triangles()).sum();
            level.object_models = models;
            level.objects = placed;
        }
        Err(e) => {
            skipped.insert(format!("map/{}/objects", m.name()), format!("{e:#}"));
        }
    }
    // Shaders the textured looks could not draw (a mod's own templates
    // among them): drawn in their surface class's colour, and named here.
    if let Some(note) = crate::live_looks::fallback_note(&level.looks.fallbacks) {
        skipped.insert(format!("map/{}/shaders", m.name()), note);
    }
    level.skipped.extend(skipped);
    stats.kind = Some(kind);
    stats.scenario_bsps = level.bsp_count;
    stats.bsps = level.bsps.len();
    stats.triangles = level.mesh.triangles();
    stats.vertices = level.mesh.vertices();
    for (c, p) in &level.mesh.primitives {
        stats.classes.insert(c.name(), p.indices.len() / 3);
    }
    Ok(level)
}

/// The view entries and cameras for a level.
pub fn cameras(mesh: &LevelMesh, level_frame: &Bounds) -> Vec<(ViewEntry, Camera)> {
    VIEWS
        .iter()
        .map(|spec| {
            let cam = live_render::fit(spec, mesh, level_frame);
            let entry = ViewEntry {
                id: spec.id.to_string(),
                kind: "ortho".into(),
                width: spec.width,
                height: spec.height,
                world_to_pixel: cam.world_to_pixel(),
                file: format!("views/{}.webp", spec.id),
                up: spec.azimuth.is_none().then(|| "north".to_string()),
                depth_sorted: spec.azimuth.is_some().then_some(true),
                cutaway: spec.azimuth.is_none().then_some(true),
                azimuth_deg: spec.azimuth,
                elevation_deg: spec.azimuth.map_or(90.0, |_| live_render::ELEVATION_DEG),
                scale: cam.scale,
                forward: cam.forward,
            };
            (entry, cam)
        })
        .collect()
}

/// Builds, draws and writes every multiplayer map's geometry under `out`
/// (`map/<stem>/...`). Maps load in parallel, then every view of every map
/// is drawn in parallel.
pub fn extract(disc: &Disc, out: &Path) -> Extracted {
    let maps: Vec<(&MapFile, MapKind)> = disc
        .maps_of(CacheType::Multiplayer)
        .map(|m| (m, MapKind::Multiplayer))
        .chain(
            disc.maps_of(CacheType::Campaign)
                .map(|m| (m, MapKind::Campaign)),
        )
        .chain(disc.halo1_maps().filter_map(|m| Some((m, halo1_kind(m)?))))
        .chain(disc.mod_maps().filter_map(|m| Some((m, halo1_kind(m)?))))
        .collect();
    extract_maps(disc, &maps, out)
}

/// A converted Halo 1 map's or a mod's kind, by its cache type.
fn halo1_kind(m: &MapFile) -> Option<MapKind> {
    match m.cache_type()? {
        CacheType::Multiplayer => Some(MapKind::Multiplayer),
        CacheType::Campaign => Some(MapKind::Campaign),
        _ => None,
    }
}

/// [`extract`] for the given maps only.
pub fn extract_maps(disc: &Disc, maps: &[(&MapFile, MapKind)], out: &Path) -> Extracted {
    // A Halo 1 map's manifest entry says so, and names it.
    // A store level (`crate::live_store_levels`) names its own game.
    let halo1: HashMap<String, (String, String)> = maps
        .iter()
        .filter_map(|(m, _)| {
            let h = m.halo1.as_ref()?;
            let game = h.game.clone().unwrap_or_else(|| crate::live_halo1::GAME.to_string());
            Some((m.name().to_string(), (h.name.clone(), game)))
        })
        .collect();
    // A mod's entry carries its package's name, MapId, base and hash.
    let mods: HashMap<String, crate::live_mods::ModInfo> = maps
        .iter()
        .filter_map(|(m, _)| Some((m.name().to_string(), m.package.clone()?)))
        .collect();
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
    let mut result = Extracted::default();

    // Load and write map.glb, one map per worker at a time.
    let loaded: Mutex<Vec<(Level, MapStats)>> = Mutex::new(Vec::new());
    let skipped: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..workers.min(maps.len()) {
            s.spawn(|| {
                while let Some(&(m, kind)) = maps.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let started = Instant::now();
                    let mut stats = MapStats {
                        stem: m.name().to_string(),
                        ..Default::default()
                    };
                    let key = format!("map/{}/geometry", m.name());
                    // A map in another game's tag formats (a store level) may
                    // hit a reader that assumes Halo 2's: that is a gap in
                    // the manifest's `skipped`, not a dead build.
                    let loaded_level = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        load_level(disc, m, kind, &mut stats)
                    }))
                    .unwrap_or_else(|p| {
                        let why = p
                            .downcast_ref::<String>()
                            .map(String::as_str)
                            .or_else(|| p.downcast_ref::<&str>().copied())
                            .unwrap_or("a reader panicked");
                        Err(anyhow::anyhow!("the extractor panicked: {why}"))
                    });
                    let done = loaded_level.and_then(|mut level| {
                        stats.looks = level.looks.looks.len();
                        let dir = out.join("map").join(&level.stem);
                        fs::create_dir_all(dir.join("views"))?;
                        (stats.glb_bytes, stats.texture_bytes) = level.write_glb(&dir)?;
                        if let Some(sky) = level.sky_glb.take() {
                            stats.sky_bytes = sky.len();
                            fs::write(dir.join("sky.glb"), sky)?;
                        }
                        Ok(level)
                    });
                    stats.load = started.elapsed();
                    match done {
                        Ok(level) => loaded.lock().unwrap().push((level, stats)),
                        Err(e) => {
                            skipped.lock().unwrap().insert(key, format!("{e:#}"));
                        }
                    }
                }
            });
        }
    });
    let mut loaded = loaded.into_inner().unwrap();
    loaded.sort_by(|a, b| a.0.stem.cmp(&b.0.stem));
    result.skipped = skipped.into_inner().unwrap();

    // Draw every (map, view).
    let plans: Vec<Vec<(ViewEntry, Camera)>> = loaded
        .iter()
        .map(|(l, _)| cameras(&l.mesh, &l.frame))
        .collect();
    let jobs: Vec<(usize, usize)> = plans
        .iter()
        .enumerate()
        .flat_map(|(i, p)| (0..p.len()).map(move |v| (i, v)))
        .collect();
    let times: Mutex<Vec<Duration>> = Mutex::new(vec![Duration::ZERO; loaded.len()]);
    let failed: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..workers.min(jobs.len()) {
            s.spawn(|| {
                while let Some(&(i, v)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let started = Instant::now();
                    let level = &loaded[i].0;
                    let (entry, cam) = &plans[i][v];
                    let rgba = live_render::render(
                        &level.mesh,
                        &level.frame,
                        &level.shadow,
                        cam,
                        entry.width as usize,
                        entry.height as usize,
                        entry.cutaway == Some(true),
                    );
                    let path = out.join("map").join(&level.stem).join(&entry.file);
                    let written = live_server::art_pack::webp(
                        &rgba,
                        entry.width,
                        entry.height,
                        VIEW_WEBP_QUALITY,
                    )
                    .map_err(|e| anyhow::anyhow!(e))
                    .and_then(|webp| Ok(fs::write(&path, webp)?));
                    if let Err(e) = written {
                        failed.lock().unwrap().insert(
                            format!("map/{}/views/{}", level.stem, entry.id),
                            format!("{e:#}"),
                        );
                    }
                    times.lock().unwrap()[i] += started.elapsed();
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap();
    let times = times.into_inner().unwrap();
    for (i, ((level, mut stats), plan)) in loaded.into_iter().zip(plans).enumerate() {
        stats.render = times[i];
        result.skipped.extend(level.skipped.clone());
        let mut entry = MapEntry {
            geometry: Some(format!("map/{}/map.glb", level.stem)),
            views: None,
            kind: Some(level.kind),
            bsps: Some(level.bsps.len()),
            game: halo1.get(&level.stem).map(|(_, game)| game.clone()),
            name: halo1
                .get(&level.stem)
                .map(|(name, _)| name)
                .filter(|n| !n.is_empty())
                .cloned(),
            ..Default::default()
        };
        if let Some(info) = mods.get(&level.stem) {
            entry = entry.with_mod(info);
        }
        let views: Vec<ViewEntry> = plan
            .into_iter()
            .map(|(e, _)| e)
            .filter(|e| !failed.contains_key(&format!("map/{}/views/{}", level.stem, e.id)))
            .collect();
        let file = ViewsFile {
            geometry_version: GEOMETRY_VERSION,
            map: level.stem.clone(),
            bounds: level.mesh.bounds,
            frame: level.frame,
            views,
        };
        let path = out.join("map").join(&level.stem).join("views.json");
        match serde_json::to_string_pretty(&file)
            .map_err(anyhow::Error::from)
            .and_then(|j| Ok(fs::write(&path, format!("{j}\n"))?))
        {
            Ok(()) if !file.views.is_empty() => {
                entry.views = Some(format!("map/{}/views.json", level.stem));
            }
            Ok(()) => {}
            Err(e) => {
                result
                    .skipped
                    .insert(format!("map/{}/views", level.stem), format!("{e:#}"));
            }
        }
        result.maps.insert(level.stem.clone(), entry);
        result.stats.push(stats);
    }
    result.skipped.extend(failed);
    result
}

#[cfg(test)]
#[path = "live_geometry_tests.rs"]
mod tests;

/// `bytes` gzipped (level 6).
pub fn gzip(bytes: &[u8]) -> Result<Vec<u8>> {
    use std::io::Write as _;
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6));
    z.write_all(bytes)?;
    Ok(z.finish()?)
}
