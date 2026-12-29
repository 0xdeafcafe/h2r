//! The stage's own tags, added to a tag set: the grid and ruler bitmaps,
//! their two shaders, the lightmap bitmap ([`crate::stage::light`]), the sky
//! ([`crate::stage::sky`]: its picture, shader, model and tag, named by the
//! scenario), and the structure BSP and lightmap written over the two
//! placeholder tags the set holds for them.
//!
//! What the tags take from the base is read first ([`Facts::read`]) from
//! the base's tags, never from a figure in the repository: the player's
//! size from the multiplayer biped, the floor's global material by name
//! from the globals, the opaque stem and the default bitmaps the stem
//! binds, with each default bitmap's LOD offset from its size.
//!
//! The structure is written by `h1_convert::structure::Structure::write`,
//! the writer every converted Halo 1 level goes through: one cluster, the
//! render geometry of [`crate::stage::mesh`] packed into sections of one lightmap
//! page, the collision compiled from the same faces with its MOPP, the
//! stage's sky (cluster sky 0), no portals and no ambient sound.

use std::collections::HashMap;

use h1_convert::clusters::{self, Portal, Visibility};
use h1_convert::shad::{
    self, Bound, Fixed, Library, Role, SKY_PICTURE, TEX_BUMP, TEX_BUMP_ALPHA_TEST, TEX_BUMP_DETAIL_BLEND_DETAIL,
};
use h1_convert::structure::{
    self, COLLISION_MATERIAL, Mesh as Part, Sound, Structure, Templates, Vertex,
};
use h1_map::bitmap::{
    Bitmap, FLAG_POWER_OF_TWO, FLAG_SWIZZLED, IMAGE_LEN, Image, ImageKind, PixelFormat, Sequence,
};
use map::build::{TagPayload, TagSet};
use map::{FourCC, TagId};
use tag_writers::bsp_physics::bsp_box;
use tag_writers::instances::{Definition, Instances, Placement};
use tags::collision::Bsp;
use tags::repo::{LooseTag, TagKey, TagSource, Tree, Value};

use crate::stage::bitmaps::{self, Use};
use crate::stage::brushed::{Brushed, Lighting, Material as BrushMaterial, Zones};
use crate::stage::layout::{Layout, Player};
use crate::stage::light::{self, Baked};
use crate::stage::mesh::{Mesh, Surface, V3};
use crate::stage::sky;
use crate::stage::texture::{self, Image as Picture};
use crate::stage::timing::{self, Timing};
use crate::stage::{Error, Result};

pub const BITM: FourCC = FourCC(*b"bitm");
pub const SHAD: FourCC = FourCC(*b"shad");
pub const SBSP: FourCC = FourCC(*b"sbsp");
pub const LTMP: FourCC = FourCC(*b"ltmp");
pub const SCNR: FourCC = FourCC(*b"scnr");
pub const STEM: FourCC = FourCC(*b"stem");
pub const BIPD: FourCC = FourCC(*b"bipd");
pub const SKY: FourCC = FourCC(*b"sky ");
pub const MODE: FourCC = FourCC(*b"mode");

/// The multiplayer player's biped, whose size the scale references take
/// (`biped` in `content/stage/kit.yaml`).
pub fn biped() -> &'static str {
    &crate::stage::data::data().biped
}
/// `bipd +0x268`: standing height (tag-defs-data/defs/unit.txt).
const HEIGHT_STANDING: usize = 0x268;
/// `bipd +0x270`: radius (tag-defs-data/defs/unit.txt).
const RADIUS: usize = 0x270;

/// The global material every stage surface is made of: footsteps, impacts
/// and decals as on stone (`floor_material` in `content/stage/kit.yaml`).
pub fn floor_material() -> &'static str {
    &crate::stage::data::data().floor_material
}
/// `matg +0x150`: the global materials, `0xb4` each, the name's string ID
/// at `+0` (`h1_convert::materials::GLOBAL_MATERIALS`).
const GLOBAL_MATERIALS: u32 = 0x150;
const GLOBAL_MATERIAL: u32 = 0xb4;

/// `bitm +0x44`: the images; an image's width and height at `+4`, `+6`.
const BITMAP_IMAGES: u32 = 0x44;

/// The default bitmaps a shader binds where it gives none: [`TEX_BUMP`]'s
/// flat bump, base colour, detail and fade ramp, and what the sky's
/// [`SKY_PICTURE`] takes beside its picture.
pub const FIXED: [Fixed; 7] = [
    Fixed::DefaultVector,
    Fixed::ColorWhite,
    Fixed::DefaultDetail,
    Fixed::CornerFade,
    Fixed::DefaultCube,
    Fixed::DefaultMultiplicative,
    Fixed::DefaultAdditive,
];

/// `what` in the folder of `path` (a tag path with `\\` separators).
fn beside_path(path: &str, what: &str) -> String {
    match path.rsplit_once('\\') {
        Some((dir, _)) if !dir.is_empty() => format!("{dir}\\{what}"),
        _ => what.to_owned(),
    }
}

/// Where the stage's own tags live, beside the scenario.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    pub scenario: TagKey,
    pub sbsp: TagKey,
    pub ltmp: TagKey,
    /// The lightmap bitmap.
    pub lightmap: TagKey,
    /// The sky: its tag, model, picture and shader.
    pub sky: TagKey,
    pub sky_model: TagKey,
    pub sky_bitmap: TagKey,
    pub sky_shader: TagKey,
    /// Per [`Surface`], its bitmap and shader.
    pub bitmaps: [TagKey; 2],
    pub shaders: [TagKey; 2],
}

impl Keys {
    /// The keys of a stage whose scenario is at `path`.
    pub fn new(path: &str) -> Keys {
        let at = |what: &str| beside_path(path, what);
        let surface = |group: FourCC, kind: &str| {
            Surface::ALL.map(|s| TagKey::new(group, at(&format!("{kind}\\{}", s.name()))))
        };
        Keys {
            scenario: TagKey::new(SCNR, path),
            sbsp: TagKey::new(SBSP, path),
            ltmp: TagKey::new(LTMP, format!("{path}_lightmap")),
            lightmap: TagKey::new(BITM, format!("{path}_lightmap")),
            sky: TagKey::new(SKY, at("sky\\stage")),
            sky_model: TagKey::new(MODE, at("sky\\stage")),
            sky_bitmap: TagKey::new(BITM, at("sky\\stage")),
            sky_shader: TagKey::new(SHAD, at("sky\\stage")),
            bitmaps: surface(BITM, "bitmaps"),
            shaders: surface(SHAD, "shaders"),
        }
    }

    /// A path `what` in the folder of the scenario path.
    pub fn beside(&self, what: &str) -> String {
        beside_path(&self.scenario.path, what)
    }

    /// The folder of what a sky with pieces in it is made of.
    pub fn sky_pieces(&self) -> String {
        self.beside("sky\\own")
    }

    /// Every key the stage adds, in the order [`install`] adds them, the
    /// scenario, structure and lightmap first.
    pub fn all(&self) -> Vec<TagKey> {
        let mut out = vec![self.scenario.clone(), self.sbsp.clone(), self.ltmp.clone()];
        for i in 0..Surface::ALL.len() {
            out.push(self.bitmaps[i].clone());
            out.push(self.shaders[i].clone());
        }
        out.push(self.lightmap.clone());
        out.extend([
            self.sky_bitmap.clone(),
            self.sky_shader.clone(),
            self.sky_model.clone(),
            self.sky.clone(),
        ]);
        out
    }
}

/// What the stage takes from the base's tags.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub player: Player,
    /// [`floor_material`]'s index in the globals.
    pub material: u16,
    /// The globals' material names, by index.
    pub material_names: Vec<String>,
    /// What the base's shaders say of how they are drawn and what they are
    /// made of ([`Facts::read_shaders`]); a shader not here is drawn as the
    /// opaque stem and made of [`Facts::material`].
    pub shaders: HashMap<TagKey, ShaderFacts>,
    /// The opaque stem.
    pub stem: TagKey,
    /// The transparent stem the sky's dome is drawn with: the game draws
    /// only what has a pass in the sky's layer, as this has.
    pub sky_stem: TagKey,
    /// The stem two pictures of open ground are blended with
    /// ([`crate::stage::brushed::Blend`]); `None` when the base has none.
    pub blend: Option<TagKey>,
    /// The stem a picture with holes is drawn with
    /// ([`crate::stage::brushed::Picture::cut_out`]); `None` when the base
    /// has none.
    pub cutout: Option<TagKey>,
    /// Each of [`FIXED`]: its bitmap and LOD offset.
    pub fixed: Vec<(Fixed, TagKey, f32)>,
}

/// `shad +0x4`: the template's datum (the reference's second word).
const SHAD_TEMPLATE: u32 = 0x4;
/// `shad +0x8`: the material name, a string ID.
const SHAD_MATERIAL_NAME: u32 = 0x8;

/// What a base shader says of its own drawing and make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShaderFacts {
    /// The part kind its template gives
    /// ([`h1_convert::structure::part_kind`]).
    pub part_kind: u16,
    /// The index in the globals of the material its name gives, when the
    /// globals have one of that name.
    pub material: Option<u16>,
}

fn read_tree(src: &mut dyn TagSource, key: &TagKey) -> Result<Tree> {
    let tag: LooseTag = src
        .read(key)?
        .ok_or_else(|| Error::Base(format!("the base has no {key}")))?;
    match tag.body {
        tags::repo::Body::Tree(t) => Ok(t),
        tags::repo::Body::Alias { owner, .. } => Err(Error::Base(format!(
            "{key} is an alias of {owner}, not a tag of its own"
        ))),
    }
}

fn child(tree: &Tree, node: u32, offset: u32) -> Option<u32> {
    tree.nodes
        .get(node as usize)?
        .fields
        .iter()
        .find_map(|(o, v)| match v {
            Value::Block(c) if *o == offset => Some(*c),
            _ => None,
        })
}

fn f32_at(bytes: &[u8], at: usize) -> Option<f32> {
    Some(f32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

impl Facts {
    /// Reads the facts (module docs) from `src`, whose globals are
    /// `globals`. Anything missing is an error naming it.
    pub fn read(src: &mut dyn TagSource, globals: &TagKey) -> Result<Facts> {
        Self::read_for(src, globals, biped())
    }

    /// [`Facts::read`] with the player's size taken from the biped at
    /// `biped`: a campaign base has the campaign biped, not
    /// [`biped`] (starter-map, docs/apps/studio/editor.md, "New maps").
    pub fn read_for(src: &mut dyn TagSource, globals: &TagKey, biped: &str) -> Result<Facts> {
        let biped = TagKey::new(BIPD, biped);
        let tree = read_tree(src, &biped)?;
        let root = &tree.nodes[0].bytes;
        let (Some(height), Some(radius)) = (f32_at(root, HEIGHT_STANDING), f32_at(root, RADIUS))
        else {
            return Err(Error::Base(format!(
                "{biped}: the root is too short for its size"
            )));
        };
        if !(height > 0.0 && radius > 0.0) {
            return Err(Error::Base(format!(
                "{biped}: standing height {height} and radius {radius} are not a size"
            )));
        }
        let player = Player { height, radius };

        let matg = read_tree(src, globals)?;
        let list = child(&matg, 0, GLOBAL_MATERIALS)
            .ok_or_else(|| Error::Base(format!("{globals}: no global materials")))?;
        let material = matg.nodes[list as usize]
            .fields
            .iter()
            .find_map(|(o, v)| match v {
                Value::String(s) if s == floor_material() && o % GLOBAL_MATERIAL == 0 => {
                    Some(o / GLOBAL_MATERIAL)
                }
                _ => None,
            })
            .ok_or_else(|| {
                Error::Base(format!("{globals}: no global material {:?}", floor_material()))
            })?;
        let material = u16::try_from(material)
            .map_err(|_| Error::Base(format!("{globals}: global material {material}")))?;
        let mut material_names: Vec<String> = Vec::new();
        for (o, v) in &matg.nodes[list as usize].fields {
            if let Value::String(s) = v
                && o % GLOBAL_MATERIAL == 0
            {
                let i = (o / GLOBAL_MATERIAL) as usize;
                if material_names.len() <= i {
                    material_names.resize(i + 1, String::new());
                }
                material_names[i] = s.clone();
            }
        }

        let stem = TagKey::new(STEM, TEX_BUMP.stem);
        if src.read(&stem)?.is_none() {
            return Err(Error::Base(format!("the base has no {stem}")));
        }
        let sky_stem = TagKey::new(STEM, SKY_PICTURE.stem);
        if src.read(&sky_stem)?.is_none() {
            return Err(Error::Base(format!("the base has no {sky_stem}")));
        }
        let mut had = |stem: &str| -> Result<Option<TagKey>> {
            let key = TagKey::new(STEM, stem);
            Ok(src.read(&key)?.is_some().then_some(key))
        };
        let blend = had(TEX_BUMP_DETAIL_BLEND_DETAIL.stem)?;
        let cutout = had(TEX_BUMP_ALPHA_TEST.stem)?;
        let mut fixed = Vec::new();
        for f in FIXED {
            let key = TagKey::new(BITM, f.path());
            let tree = read_tree(src, &key)?;
            let images = child(&tree, 0, BITMAP_IMAGES)
                .ok_or_else(|| Error::Base(format!("{key}: no images")))?;
            let first = &tree.nodes[images as usize].bytes;
            let (Some(w), Some(h)) = (u16_at(first, 4), u16_at(first, 6)) else {
                return Err(Error::Base(format!("{key}: no first image")));
            };
            fixed.push((f, key, shad::lod_offset(w, h)));
        }
        Ok(Facts {
            player,
            material,
            material_names,
            shaders: HashMap::new(),
            stem,
            sky_stem,
            blend,
            cutout,
            fixed,
        })
    }

    /// The index of the global material `name`, when the base has it.
    pub fn material_named(&self, name: &str) -> Option<u16> {
        self.material_names.iter().position(|m| m == name).and_then(|i| u16::try_from(i).ok())
    }

    /// Reads, for each of `keys` (base shaders), the part kind its
    /// template gives and the globals material its material name names,
    /// into [`Facts::shaders`]. A shader that does not read, or whose
    /// template it does not name, is left out: it keeps the opaque kind and
    /// the floor's material.
    pub fn read_shaders(&mut self, src: &mut dyn TagSource, keys: &[TagKey]) {
        for key in keys {
            let Some(tag) = src.read(key).ok().flatten() else { continue };
            let tags::repo::Body::Tree(tree) = tag.body else { continue };
            let Some(root) = tree.nodes.first() else { continue };
            let template = root.fields.iter().find_map(|(o, v)| match v {
                Value::Ref(k) if *o == SHAD_TEMPLATE => Some(k.path.clone()),
                _ => None,
            });
            let name = root.fields.iter().find_map(|(o, v)| match v {
                Value::String(s) if *o == SHAD_MATERIAL_NAME => Some(s.as_str()),
                _ => None,
            });
            let material = name
                .filter(|n| !n.is_empty())
                .and_then(|n| self.material_names.iter().position(|m| m == n))
                .and_then(|i| u16::try_from(i).ok());
            let Some(template) = template else {
                if material.is_some() {
                    self.shaders.insert(
                        key.clone(),
                        ShaderFacts { part_kind: structure::part_kind(TEX_BUMP.stem), material },
                    );
                }
                continue;
            };
            self.shaders.insert(
                key.clone(),
                ShaderFacts { part_kind: structure::part_kind(&template), material },
            );
        }
    }
}

/// What [`install`] added.
#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub sbsp: TagId,
    pub ltmp: TagId,
    /// The BSP section [`Structure::write`] added.
    pub section: usize,
    pub bitmaps: [TagId; 2],
    pub shaders: [TagId; 2],
    /// Per picture material of the brushed structure, in material order, its
    /// bitmap and shader; empty without pictures.
    pub pictures: Vec<[TagId; 2]>,
    pub lightmap: TagId,
    /// The lightmap page's side, texels, and its texels to the unit on a
    /// day face ([`light::Baked`]).
    pub lightmap_side: u32,
    pub lightmap_density: f32,
    /// The sky and its model.
    pub sky: TagId,
    pub sky_model: TagId,
    /// Render triangles and vertices, collision surfaces.
    pub triangles: usize,
    pub vertices: usize,
    pub surfaces: usize,
    /// Clusters (BSP sections, at least 1) and portals written.
    pub clusters: usize,
    pub portals: usize,
    /// Wall time of `light`, `bitmaps` (every bitmap converted, the lightmap
    /// page included, one call each), `render` and `structure`.
    pub timings: Vec<Timing>,
}

fn fail(what: &str, e: impl std::fmt::Display) -> Error {
    Error::Build(format!("{what}: {e}"))
}

/// A picture of ours as a DXT5 `bitm`, all of it opaque.
fn colour_bitmap(img: &Picture) -> Result<h1_assets::models::Converted> {
    bitmaps::bitmap(img, Use::Colour)
}

/// A picture of ours with holes: it with its alpha, and the bump that cuts
/// it out (`h1_assets::bitmaps::picture::cut_out`).
fn cut_out_bitmaps(img: &Picture) -> Result<[h1_assets::models::Converted; 2]> {
    h1_assets::bitmaps::picture::cut_out(img.width, img.height, &img.pixels).map_err(|e| fail("a picture with holes", e))
}

/// The baked lightmap page ([`light::bake`]) as a `bitm` laid out as a
/// converted Halo 1 level's lightmap is (`h1_assets::bitmaps::atlas::
/// compose`): one 2D image a page, 32-bit colour, swizzled, no mipmaps, a
/// sequence a page; usage 4 (light map), encoding 4 (32-bit colour).
fn lightmap_bitmap(baked: &Baked) -> Result<h1_assets::models::Converted> {
    let page = &baked.page;
    // X8R8G8B8 is B, G, R, A in memory; the Xbox stores the rows swizzled.
    let texels = gfx::swizzle::swizzle(&baked.texels(), page.width, page.height, 1, 4)
        .map_err(|e| fail("the lightmap bitmap", format!("{e:?}")))?;
    let image = Image {
        width: page.width as u16,
        height: page.height as u16,
        depth: 1,
        kind: ImageKind::D2,
        format: PixelFormat::X8R8G8B8,
        flags: FLAG_POWER_OF_TWO | FLAG_SWIZZLED,
        registration: [0, 0],
        mip_count: 0,
        pixel_offset: 0,
        pixel_size: texels.len() as u32,
        raw: [0; IMAGE_LEN],
    };
    let bitmap = Bitmap {
        kind: 0,
        encoding: 4,
        usage: 4,
        flags: 0,
        detail_fade: 0.0,
        sharpen: 0.0,
        bump_height: 0.0,
        sprite_budget: [0, 0],
        color_plate: [0, 0],
        blur: 0.0,
        alpha_bias: 0.0,
        mipmap_count: 0,
        sprite_usage: 0,
        sprite_spacing: 0,
        sequences: vec![Sequence {
            name: String::new(),
            first_image: 0,
            image_count: 1,
            sprites: Vec::new(),
        }],
        images: vec![image],
    };
    let (converted, _) = h1_assets::bitmaps::convert::convert_with(&bitmap, |_| Ok(texels.clone()))
        .map_err(|e| fail("the lightmap bitmap", e))?;
    Ok(converted)
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(a: V3) -> Option<V3> {
    let l = dot(a, a).sqrt();
    (l > 1e-6).then(|| scale(a, 1.0 / l))
}

/// A face's tangent frame from its first three corners and their
/// coordinates: the directions of increasing `u` (tangent) and `v`
/// (binormal), made square to the normal.
fn frame(points: &[V3], uvs: &[[f32; 2]], n: V3) -> (V3, V3) {
    let (e1, e2) = (sub(points[1], points[0]), sub(points[2], points[0]));
    let (du1, dv1) = (uvs[1][0] - uvs[0][0], uvs[1][1] - uvs[0][1]);
    let (du2, dv2) = (uvs[2][0] - uvs[0][0], uvs[2][1] - uvs[0][1]);
    let det = du1 * dv2 - du2 * dv1;
    let flat = |v: V3| sub(v, scale(n, dot(v, n)));
    let (t, b) = if det.abs() > 1e-12 {
        let r = 1.0 / det;
        (
            scale(sub(scale(e1, dv2), scale(e2, dv1)), r),
            scale(sub(scale(e2, du1), scale(e1, du2)), r),
        )
    } else {
        (e1, e2)
    };
    let t = unit(flat(t)).unwrap_or([1.0, 0.0, 0.0]);
    let b = unit(flat(b)).unwrap_or([0.0, 1.0, 0.0]);
    (t, b)
}

/// A tangent `t` and binormal `b` made square to the unit normal `n`
/// (Gram-Schmidt), each the given one when nothing is left of it.
fn square(n: V3, t: V3, b: V3) -> (V3, V3) {
    let nt = unit(sub(t, scale(n, dot(t, n)))).unwrap_or(t);
    let rest = sub(sub(b, scale(n, dot(b, n))), scale(nt, dot(b, nt)));
    (nt, unit(rest).unwrap_or(b))
}

/// The render meshes, one a surface (its material index), every vertex
/// at its place on the lightmap page `baked` and lit from the direction
/// `baked` gives it.
pub fn render_meshes(mesh: &Mesh, baked: &Baked) -> Vec<Part> {
    let names: Vec<String> = Surface::ALL.iter().map(|s| s.name().to_owned()).collect();
    render_by(mesh, baked, &[], &|_, f| f.surface.index() as usize, names)
}

/// The render meshes of a brushed structure: one a material, face `i` of
/// `mesh` drawn with material `material[i]`, of `count`. A face that has
/// `normals` (as [`Brushed::normals`]) takes a unit normal per corner.
pub fn render_brushed(
    mesh: &Mesh,
    baked: &Baked,
    material: &[u16],
    normals: &[Vec<[f32; 3]>],
    count: usize,
) -> Vec<Part> {
    let names = (0..count).map(|i| format!("material_{i}")).collect();
    render_by(mesh, baked, normals, &|i, _| usize::from(material[i]), names)
}

/// The render meshes of a brushed structure with rooms: one a (cluster,
/// material) that has faces, in cluster then material order, each with its
/// cluster set, and its material index beside it.
fn render_zoned(
    mesh: &Mesh,
    baked: &Baked,
    material: &[u16],
    normals: &[Vec<[f32; 3]>],
    count: usize,
    zones: &Zones,
) -> (Vec<Part>, Vec<u16>) {
    let names = (0..zones.clusters * count)
        .map(|g| format!("material_{}", g % count))
        .collect();
    let group = |i: usize, _: &crate::stage::mesh::Face| {
        usize::from(zones.face[i]) * count + usize::from(material[i])
    };
    let all = render_by(mesh, baked, normals, &group, names);
    let mut parts = Vec::new();
    let mut of = Vec::new();
    for (g, mut p) in all.into_iter().enumerate() {
        if p.triangles.is_empty() {
            continue;
        }
        p.cluster = (g / count) as u16;
        of.push((g % count) as u16);
        parts.push(p);
    }
    (parts, of)
}

/// The visibility of zones: each portal with its centre and radius, each
/// cluster's portal list and the sky it shows.
fn zoned_visibility(zones: &Zones) -> Visibility {
    let portals: Vec<Portal> = zones
        .portals
        .iter()
        .map(|p| {
            let n = p.points.len() as f32;
            let mut c = [0.0f32; 3];
            for q in &p.points {
                for a in 0..3 {
                    c[a] += q[a] / n;
                }
            }
            let radius = p
                .points
                .iter()
                .map(|q| ((q[0] - c[0]).powi(2) + (q[1] - c[1]).powi(2) + (q[2] - c[2]).powi(2)).sqrt())
                .fold(0.0, f32::max);
            Portal {
                clusters: p.clusters,
                plane: p.plane,
                centroid: c,
                radius,
                flags: p.flags,
                vertices: p.points.clone(),
            }
        })
        .collect();
    let mut lists = vec![Vec::new(); zones.clusters];
    for (i, p) in portals.iter().enumerate() {
        for c in p.clusters {
            lists[usize::from(c)].push(i as u16);
        }
    }
    let own: Vec<i8> = zones.sky.iter().map(|&s| if s { 0 } else { -1 }).collect();
    let skies = clusters::spread_skies(own, &portals, zones.clusters);
    Visibility { portals, clusters: lists, skies, pvs: Vec::new() }
}

/// One part a name: the faces `group` puts in it, in face order.
fn render_by(
    mesh: &Mesh,
    baked: &Baked,
    normals: &[Vec<[f32; 3]>],
    group: &dyn Fn(usize, &crate::stage::mesh::Face) -> usize,
    names: Vec<String>,
) -> Vec<Part> {
    use h1_assets::models::mode::pack_normal;
    names
        .into_iter()
        .enumerate()
        .map(|(g, name)| {
            let mut vertices = Vec::new();
            let mut triangles = Vec::new();
            for (face, f) in mesh
                .faces
                .iter()
                .enumerate()
                .filter(|(i, f)| group(*i, f) == g)
            {
                let (t, b) = frame(&f.points, &f.uvs, f.normal);
                let first = vertices.len() as u32;
                let corners = normals.get(face).filter(|n| !n.is_empty());
                for (c, (p, uv)) in f.points.iter().zip(&f.uvs).enumerate() {
                    let packed = match corners {
                        Some(n) => {
                            let (nt, nb) = square(n[c], t, b);
                            [pack_normal(n[c]), pack_normal(nb), pack_normal(nt)]
                        }
                        None => [pack_normal(f.normal), pack_normal(b), pack_normal(t)],
                    };
                    vertices.push(Vertex {
                        position: *p,
                        frame: packed,
                        texcoord: *uv,
                        lightmap: baked.uv(face, *p),
                        incident: pack_normal(baked.incident(face, f.normal)),
                    });
                }
                for k in 1..f.points.len() as u32 - 1 {
                    triangles.push([first, first + k, first + k + 1]);
                }
            }
            Part {
                shader: name,
                page: Some(0),
                cluster: 0,
                vertices,
                triangles,
            }
        })
        .collect()
}

/// FNV-1a over the positions: the structure checksum.
fn checksum(sections: &[structure::Section]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for s in sections {
        for v in &s.vertices {
            for c in v.position {
                for b in c.to_le_bytes() {
                    h ^= u32::from(b);
                    h = h.wrapping_mul(0x0100_0193);
                }
            }
        }
    }
    h
}

/// How far the structure's world box stands off the drawn faces, world
/// units.
pub const WORLD_MARGIN: f32 = 1.0;

/// The structure's world box (`sbsp +0x34` and `+0x1ec`), `[x min, x max,
/// y min, y max, z min, z max]`: the drawn faces' box `mesh` grown by
/// [`WORLD_MARGIN`], joined with `volume` when the map has a play volume
/// wider than its faces.
///
/// Havok's world is this box grown by 64 on every side, and a body that
/// leaves it is deleted (docs/games/h3/geometry.md, "World bounds"), so the
/// box says where a biped, a vehicle or a crate can be, whatever the
/// collision BSP's open leaves reach. A `volume` that is not a finite box
/// with a size on every axis is refused.
pub fn world_box(mesh: [f32; 6], volume: Option<[f32; 6]>) -> Result<[f32; 6]> {
    let mut bounds = mesh;
    for a in 0..3 {
        bounds[2 * a] -= WORLD_MARGIN;
        bounds[2 * a + 1] += WORLD_MARGIN;
    }
    let Some(v) = volume else {
        return Ok(bounds);
    };
    let ordered = (0..3).all(|a| v[2 * a] < v[2 * a + 1]);
    if !v.iter().all(|x| x.is_finite()) || !ordered {
        return Err(Error::Build(format!(
            "the play volume {v:?} is not a finite box with a size on every axis"
        )));
    }
    for a in 0..3 {
        bounds[2 * a] = bounds[2 * a].min(v[2 * a]);
        bounds[2 * a + 1] = bounds[2 * a + 1].max(v[2 * a + 1]);
    }
    Ok(bounds)
}

/// The level shape constructor (0x1eed40) takes its AABB from every
/// collision vertex, independently of the world's sbsp bounds. Give it
/// the play volume too, so bodies over live ground pair with the level.
/// The same goes for placed objects that stand past the structure's faces.
/// No edge references these points, so they add no faces or MOPP keys.
pub(super) fn extend_level_shape(bsp: &mut tags::collision::Bsp, bounds: [f32; 6]) -> Result<()> {
    if bsp.edges.is_empty() || bsp.vertices.len() > u16::MAX as usize - 2 {
        return Err(Error::Build(format!(
            "the level's body needs a collision edge and two spare vertices ({} edges, {} vertices)",
            bsp.edges.len(),
            bsp.vertices.len()
        )));
    }
    let [x0, x1, y0, y1, z0, z1] = bounds;
    for point in [[x0, y0, z0], [x1, y1, z1]] {
        // The format requires a valid edge index even on an unused point.
        bsp.vertices.push(tags::collision::Vertex { point, edge: 0 });
    }
    Ok(())
}

/// The placed objects' collision as instanced geometry: a definition each and
/// one placement of it, unturned and at its own size.
fn placed_objects(brushed: Option<&Brushed>) -> Instances<&Bsp> {
    let mut out = Instances { definitions: Vec::new(), placements: Vec::new() };
    for (i, p) in brushed.into_iter().flat_map(|b| &b.placed).enumerate() {
        let (centre, half) = bsp_box(&p.collision);
        let radius = half.iter().map(|h| h * h).sum::<f32>().sqrt();
        out.definitions.push(Definition { checksum: 0, centre, radius, collision: &p.collision });
        out.placements.push(Placement {
            scale: 1.0,
            basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            position: p.at,
            definition: i as i16,
            collidable: true,
            sphere: (std::array::from_fn(|a| p.at[a] + centre[a]), radius),
        });
    }
    out
}

/// Adds the stage's own tags to `set` (module docs). `set` holds the
/// base's tags, the scenario and placeholders for `keys.sbsp` and
/// `keys.ltmp`.
pub fn install(set: &mut TagSet, layout: &Layout, facts: &Facts, keys: &Keys) -> Result<Installed> {
    install_with(set, layout, facts, keys, None, None)
}

/// [`install`] with the structure made of `brushed` when given: its faces
/// are the render mesh and its compiled collision the level's, each
/// material a shader of the stage's or of the base's (`stage::brushed`).
/// The stage's own bitmaps, shaders and sky are added either way.
/// `volume` is the map's play volume ([`world_box`]); `None` keeps the
/// world box on the faces.
pub fn install_with(
    set: &mut TagSet,
    layout: &Layout,
    facts: &Facts,
    keys: &Keys,
    brushed: Option<&Brushed>,
    volume: Option<[f32; 6]>,
) -> Result<Installed> {
    install_with_surfaces(set, layout, facts, keys, brushed, volume, None)
}

/// Install extra indexed surfaces after compiling the static MOPP.
pub type LiveSurfaces = fn(&mut tags::collision::Bsp) -> std::result::Result<(), String>;

pub(super) fn install_with_surfaces(
    set: &mut TagSet,
    layout: &Layout,
    facts: &Facts,
    keys: &Keys,
    brushed: Option<&Brushed>,
    volume: Option<[f32; 6]>,
    live_surfaces: Option<LiveSurfaces>,
) -> Result<Installed> {
    let find = |set: &TagSet, k: &TagKey| {
        set.find(k.group, &k.path)
            .ok_or_else(|| Error::Build(format!("the set has no {k}")))
    };
    let sbsp = find(set, &keys.sbsp)?;
    let ltmp = find(set, &keys.ltmp)?;
    let stem = find(set, &facts.stem)?;
    let mut fixed = Vec::new();
    for (f, key, lod_offset) in &facts.fixed {
        fixed.push((
            *f,
            Bound {
                id: find(set, key)?,
                scale: [1.0, 1.0],
                lod_offset: *lod_offset,
            },
        ));
    }
    let sky_stem = find(set, &facts.sky_stem)?;
    let mut stems = vec![(TEX_BUMP.stem, stem), (SKY_PICTURE.stem, sky_stem)];
    if let Some(blend) = &facts.blend {
        stems.push((TEX_BUMP_DETAIL_BLEND_DETAIL.stem, find(set, blend)?));
    }
    if let Some(cutout) = &facts.cutout {
        stems.push((TEX_BUMP_ALPHA_TEST.stem, find(set, cutout)?));
    }
    let library = Library::new(&stems, &fixed);

    let mut rows: Vec<Timing> = Vec::new();
    let pictures = [texture::grid(layout), texture::ruler()];
    let mut bitmaps = [TagId::NULL; 2];
    let mut shaders = [TagId::NULL; 2];
    set.add_group(SHAD, None, None);
    for (i, s) in Surface::ALL.iter().enumerate() {
        let pic = &pictures[i];
        let id = timing::timed(&mut rows, "bitmaps", || colour_bitmap(pic))?
            .install(set, &keys.bitmaps[i].path)
            .map_err(|e| fail(s.name(), e))?;
        bitmaps[i] = id;
        let maps = HashMap::from([(
            Role::Base,
            Bound {
                id,
                scale: [1.0, 1.0],
                lod_offset: shad::lod_offset(pic.width as u16, pic.height as u16),
            },
        )]);
        let tree = library
            .build(&TEX_BUMP, &maps)
            .map_err(|e| fail(s.name(), e))?;
        shaders[i] = set
            .add_tag(SHAD, &keys.shaders[i].path, TagPayload::Built(tree))
            .map_err(|e| fail(s.name(), e))?;
    }
    // A brushed structure's pictures, each a bitmap and a shader built as
    // the stage's two surfaces are.
    let mut pictures: Vec<[TagId; 2]> = Vec::new();
    if let Some(b) = brushed {
        for (m, (bk, sk)) in b
            .materials
            .iter()
            .filter_map(|m| match m {
                BrushMaterial::Picture(p) => Some(p),
                _ => None,
            })
            .zip(b.picture_keys(keys))
        {
            let lod_offset = shad::lod_offset(m.image.width as u16, m.image.height as u16);
            let bound = |id| Bound { id, scale: [1.0, 1.0], lod_offset };
            let (id, maps, layout) = if m.cut_out {
                if facts.cutout.is_none() {
                    let stem = TEX_BUMP_ALPHA_TEST.stem;
                    return Err(Error::Base(format!("the base has no {stem}, which a picture with holes ({}) is drawn with", m.name)));
                }
                let [picture, bump] = timing::timed(&mut rows, "bitmaps", || cut_out_bitmaps(&m.image))?;
                let id = picture.install(set, &bk.path).map_err(|e| fail(&m.name, e))?;
                let bump = bump.install(set, &Brushed::cut_key(&m.name, keys).path).map_err(|e| fail(&m.name, e))?;
                (id, HashMap::from([(Role::Base, bound(id)), (Role::Bump, bound(bump))]), &TEX_BUMP_ALPHA_TEST)
            } else {
                let id = timing::timed(&mut rows, "bitmaps", || colour_bitmap(&m.image))?
                    .install(set, &bk.path)
                    .map_err(|e| fail(&m.name, e))?;
                (id, HashMap::from([(Role::Base, bound(id))]), &TEX_BUMP)
            };
            let tree = library
                .build(layout, &maps)
                .map_err(|e| fail(&m.name, e))?;
            let shader = set
                .add_tag(SHAD, &sk.path, TagPayload::Built(tree))
                .map_err(|e| fail(&m.name, e))?;
            pictures.push([id, shader]);
        }
    }
    // Its open ground: each picture's bitmap once, then a shader a blend.
    let mut blends: Vec<TagId> = Vec::new();
    let mut repeating: HashMap<&str, (TagId, f32)> = HashMap::new();
    for m in brushed.iter().flat_map(|b| &b.materials) {
        let BrushMaterial::Blend(b) = m else { continue };
        if facts.blend.is_none() {
            let stem = TEX_BUMP_DETAIL_BLEND_DETAIL.stem;
            return Err(Error::Base(format!("the base has no {stem}, which open ground is drawn with")));
        }
        let bitmap = |rows: &mut Vec<Timing>, set: &mut TagSet, name: &str, image: &Picture, what| -> Result<(TagId, f32)> {
            let id = timing::timed(rows, "bitmaps", || bitmaps::bitmap(image, what))?
                .install(set, &Brushed::bitmap_key(name, keys).path)
                .map_err(|e| fail(name, e))?;
            Ok((id, shad::lod_offset(image.width as u16, image.height as u16)))
        };
        // Its alpha says which picture shows: without it a whole face shows one.
        let (over, lod_offset) = bitmap(&mut rows, set, &b.name, &b.over, Use::Alpha)?;
        let mut maps = HashMap::from([(Role::Base, Bound { id: over, scale: [1.0, 1.0], lod_offset })]);
        let details = [Role::Detail, Role::OpaqueDetail].into_iter().zip(b.pictures.iter().zip(b.times));
        let details = details.map(|(role, (p, times))| (role, p, times, Use::Colour));
        let relief = b.relief.iter().map(|r| (Role::Bump, &r.picture, r.times, Use::Bump));
        for (role, p, times, what) in details.chain(relief) {
            let (id, lod_offset) = match repeating.get(p.name.as_str()) {
                Some(known) => *known,
                None => {
                    let made = bitmap(&mut rows, set, &p.name, &p.image, what)?;
                    repeating.insert(&p.name, made);
                    made
                }
            };
            maps.insert(role, Bound { id, scale: times.map(|t| t as f32), lod_offset });
        }
        let tree = library.build(&TEX_BUMP_DETAIL_BLEND_DETAIL, &maps).map_err(|e| fail(&b.name, e))?;
        let [_, key] = Brushed::blend_keys(b, keys);
        blends.push(set.add_tag(SHAD, &key.path, TagPayload::Built(tree)).map_err(|e| fail(&b.name, e))?);
    }
    let mesh = match brushed {
        Some(b) => b.mesh.clone(),
        None => Mesh::build(layout),
    };
    let lighting = brushed.map_or(Lighting::Quick, |b| b.lighting);
    let chart = brushed.and_then(|b| b.chart.as_ref());
    let baked = timing::timed(&mut rows, "light", || light::bake_charted(layout, &mesh, lighting, chart))?;
    let lightmap = timing::timed(&mut rows, "bitmaps", || lightmap_bitmap(&baked))?
        .install(set, &keys.lightmap.path)
        .map_err(|e| fail("the lightmap bitmap", e))?;

    // The sky: a map's own with pieces in it, or a picture on the dome that
    // draws it; the tag, and the scenario's skies block naming it.
    let of_pieces = layout.dome.as_ref().and_then(|d| d.sky.as_deref());
    let sky_model = match of_pieces {
        Some(own) => timing::timed(&mut rows, "bitmaps", || own.install(set, skybox::build::PAST_ANY_LEVEL))
            .map_err(|e| fail("the sky", e))?,
        None => {
            let picture = sky::picture(layout);
            let bitmap = timing::timed(&mut rows, "bitmaps", || colour_bitmap(&picture))?
                .install(set, &keys.sky_bitmap.path)
                .map_err(|e| fail("the sky's picture", e))?;
            let lod_offset = shad::lod_offset(picture.width as u16, picture.height as u16);
            let maps = HashMap::from([(Role::Base, Bound { id: bitmap, scale: [1.0, 1.0], lod_offset })]);
            let tree = library.build(&SKY_PICTURE, &maps).map_err(|e| fail("the sky's shader", e))?;
            let shader = set
                .add_tag(SHAD, &keys.sky_shader.path, TagPayload::Built(tree))
                .map_err(|e| fail("the sky's shader", e))?;
            let model = sky::convert(shader)?
                .install(set, &keys.sky_model.path)
                .map_err(|e| fail("the sky's model", e))?;
            skybox::Installed { model, scale: 1.0 }
        }
    };
    let sky_tag = sky::tag(layout, sky_model)?
        .install(set, &keys.sky.path)
        .map_err(|e| fail("the sky", e))?;
    let scenario = find(set, &keys.scenario)?;
    match set.tag_mut(scenario).map(|t| &mut t.payload) {
        Some(TagPayload::Built(root)) => sky::name_sky(root, sky_tag),
        _ => {
            return Err(Error::Build(format!(
                "{} is not a tag the stage can name its sky in",
                keys.scenario
            )));
        }
    }

    let mut bsp = match brushed {
        Some(b) => b.collision.clone(),
        None => mesh.collision()?.bsp,
    };
    if let Some(deep) = collision_build::too_deep(&bsp) {
        return Err(fail("the collision", deep));
    }
    let bounds = world_box(mesh.bounds(), volume)?;
    let objects = placed_objects(brushed);
    let mopp = objects
        .level_mopp_in(&bsp, volume.map(|_| bounds))
        .map_err(|e| fail("the collision's MOPP", e))?;
    let zones = brushed.and_then(|b| b.zones.as_ref());
    let mut in_clusters = objects
        .in_clusters(&bsp, zones.map_or(&[][..], |z| &z.leaves[..]), zones.map_or(1, |z| z.clusters))
        .map_err(|e| fail("the placed objects", e))?;
    // Collision staged into a running game has every leaf in the first
    // cluster (Studio's live ground), so that one names them all.
    in_clusters[0] = (0..objects.placements.len() as u16).collect();
    // Per material: the shader it is drawn and collides with, and the
    // name its part carries.
    let mut part_material: Option<Vec<u16>> = None;
    let (parts, shader_ids): (Vec<Part>, Vec<TagId>) = match brushed {
        None => (
            timing::timed(&mut rows, "render", || render_meshes(&mesh, &baked)),
            shaders.to_vec(),
        ),
        Some(b) => {
            let mut ids = Vec::new();
            let mut next = 0;
            let mut blends = blends.iter();
            for m in &b.materials {
                ids.push(match m {
                    BrushMaterial::Stage(s) => shaders[s.index() as usize],
                    BrushMaterial::Base(k) => find(set, k)?,
                    BrushMaterial::Picture(_) => {
                        let id = pictures[next][1];
                        next += 1;
                        id
                    }
                    BrushMaterial::Blend(b) => {
                        *blends.next().ok_or_else(|| Error::Build(format!("{} has no shader", b.name)))?
                    }
                });
            }
            let parts = match zones {
                Some(z) => {
                    let (parts, of) = timing::timed(&mut rows, "render", || {
                        render_zoned(&mesh, &baked, &b.material, &b.normals, b.materials.len(), z)
                    });
                    part_material = Some(of);
                    parts
                }
                None => timing::timed(&mut rows, "render", || {
                    render_brushed(&mesh, &baked, &b.material, &b.normals, b.materials.len())
                }),
            };
            (parts, ids)
        }
    };
    let material: Vec<u16> = part_material.unwrap_or_else(|| (0..shader_ids.len() as u16).collect());
    let sections = match zones {
        Some(z) => clusters::pack_clusters(&parts, &material, z.clusters)
            .map_err(|e| fail("the clusters", e))?,
        None => structure::pack(&parts, &material),
    };

    let mut templates = Templates::default();
    for (i, id) in shader_ids.iter().enumerate() {
        let shader = id.0.to_le_bytes();
        let mut head = [0u8; 16];
        head[4..8].copy_from_slice(&TagId::NULL.0.to_le_bytes());
        head[8..12].copy_from_slice(&SHAD.as_u32().to_le_bytes());
        head[12..16].copy_from_slice(&shader);
        templates.material_heads.push(head);
        // A base shader draws as its template says and is made of the
        // material it names; the rest are opaque stone.
        let known = match brushed.and_then(|b| b.materials.get(i)) {
            Some(BrushMaterial::Base(k)) => facts.shaders.get(k).copied(),
            _ => None,
        };
        let mut kind = known.map_or_else(|| structure::part_kind(TEX_BUMP.stem), |s| s.part_kind);
        if kind == structure::PART_KIND && brushed.is_some_and(|b| b.props_of(i).no_shadow) {
            kind = structure::PART_KIND_DECAL;
        }
        templates.part_kinds.push(kind);
        let made_of = match brushed.and_then(|b| b.materials.get(i)) {
            Some(BrushMaterial::Blend(b)) => facts.material_named(&b.made_of),
            _ => known.and_then(|s| s.material),
        };
        let material = made_of.unwrap_or(facts.material);
        let mut row = [0u8; COLLISION_MATERIAL];
        row[4..8].copy_from_slice(&TagId::NULL.0.to_le_bytes());
        row[8..10].copy_from_slice(&material.to_le_bytes());
        row[10..12].copy_from_slice(&(-1i16).to_le_bytes());
        row[12..16].copy_from_slice(&SHAD.as_u32().to_le_bytes());
        row[16..20].copy_from_slice(&shader);
        templates.collision_materials.push(row);
    }
    let materials: Vec<usize> = (0..shader_ids.len()).collect();
    if volume.is_some() {
        extend_level_shape(&mut bsp, bounds)?;
    }
    if let Some(reach) = objects.bounds() {
        extend_level_shape(&mut bsp, reach)?;
    }
    if let Some(append) = live_surfaces {
        append(&mut bsp).map_err(Error::Build)?;
    }
    let sound = match zones {
        Some(z) => Sound { leaves: z.leaves.clone(), ..Default::default() },
        None => Sound::default(),
    };
    let visibility = zones.map_or_else(Visibility::default, zoned_visibility);
    let structure = Structure {
        collision: &bsp,
        collision_materials: shader_ids.len(),
        sections: &sections,
        materials: &materials,
        bounds,
        mopp: &mopp,
        checksum: checksum(&sections),
        templates: &templates,
        lightmap_bitmap: lightmap,
        sound: &sound,
        visibility: &visibility,
        atmosphere: &[],
        // A kit level has no vehicle floor or ceiling.
        vehicle_limits: (0.0, 0.0),
    };
    let section = timing::timed(&mut rows, "structure", || structure.write(set, sbsp, ltmp))
        .map_err(|e| fail("the structure", e))?;
    if !objects.placements.is_empty() {
        let Some(TagPayload::Built(root)) = set.tag_mut(sbsp).map(|t| &mut t.payload) else {
            return Err(Error::Build(format!("{} is not a tag placed objects can go in", keys.sbsp)));
        };
        objects
            .write_instances(root, TagId::NULL, &in_clusters)
            .map_err(|e| fail("the placed objects", e))?;
    }
    let order = ["light", "bitmaps", "render", "structure"];
    rows.sort_by_key(|r| order.iter().position(|s| *s == r.stage));
    Ok(Installed {
        sbsp,
        ltmp,
        section,
        bitmaps,
        shaders,
        pictures,
        lightmap,
        lightmap_side: baked.side(),
        lightmap_density: baked.density,
        sky: sky_tag,
        sky_model: sky_model.model,
        triangles: parts.iter().map(|p| p.triangles.len()).sum(),
        vertices: parts.iter().map(|p| p.vertices.len()).sum(),
        surfaces: bsp.surfaces.len(),
        clusters: sections.len().max(1),
        portals: visibility.portals.len(),
        timings: rows,
    })
}
