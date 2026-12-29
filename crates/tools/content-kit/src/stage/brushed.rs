//! A structure made of brushes instead of the stage's floor
//! (docs/apps/studio/blockout.md, "From brushes to a structure"): the
//! faces to draw, the collision compiled from the solids, and the materials
//! the faces are drawn with. `blockout-build` makes one; [`kit::install_with`]
//! writes it as the level's structure BSP and lightmap.
//!
//! The faces are a [`Mesh`] of one bay. [`Brushed::lighting`] says how the
//! page is lit: [`Lighting::Quick`] has [`crate::stage::light::bake`] light
//! them with the layout's sun and sky fill, shadows included, as it does
//! the stage's (the block-out build); [`Lighting::Flat`] gives every face
//! its own grey chart and casts no ray (the structure import, whose
//! level Studio's GPU bake lights). Each face's `surface` is a
//! placeholder; its material is `material[i]`.
//!
//! [`kit::install_with`]: crate::stage::kit::install_with

use std::sync::Arc;

use collision_build::material_fits;
use h1_convert::clusters::MAX_PORTALS;
/// Faces the collision of a placed object stays under.
pub use tag_writers::instances::DEFINITION_SURFACES;
use tags::collision::Bsp;
use tags::repo::TagKey;

use crate::stage::kit::{BITM, Keys, SHAD};
use crate::stage::mesh::{Mesh, Surface};
use crate::stage::texture::Image;
use crate::stage::{Error, Result};

/// What a material is: a shader the stage makes, or one the base holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Material {
    /// The stage's own: its grid or ruler.
    Stage(Surface),
    /// A `shad` of the base, by key; the build keeps it in the map.
    Base(TagKey),
    /// A material drawn with a picture of its own: the build makes a `bitm`
    /// and a `shad` from it.
    Picture(Picture),
    /// Open ground: two pictures that repeat, and one laid once over all of
    /// it that says where each shows.
    Blend(Blend),
}

/// Ground as Halo 2 draws its own (`tex_bump_detail_blend_detail`): `over`
/// lies once over the whole ground, at the faces' coordinates; the two
/// pictures repeat. A place looks like the picture its alpha picks, times
/// twice `over`'s colour, and where the alpha is between it is between.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blend {
    /// The leaf of `over`'s bitmap and of the shader's tag path.
    pub name: String,
    pub over: Image,
    /// Shown where `over`'s alpha is 0, and where it is 1. Materials that
    /// share a picture share its bitmap, by its name.
    pub pictures: [Arc<Picture>; 2],
    /// How often each repeats along both coordinates from 0 to 1.
    pub times: [[u32; 2]; 2],
    /// Its bumps; without them it is lit as smooth as its faces are.
    pub relief: Option<Relief>,
    /// The global material it is made of, by name: footsteps, impacts and
    /// what a wheel throws up. The stage's stone when the base has no such.
    pub made_of: String,
}

/// A bump map that repeats: directions, red along the coordinates, green down
/// them and blue out of the face, 0 to 255 for -1 to 1. Blends that share one
/// share its bitmap, by its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relief {
    pub picture: Arc<Picture>,
    pub times: [u32; 2],
}

/// Faces lit as one: their light is one picture laid over them from above, so
/// no edge between two of them shows. For ground, which is nowhere steeper
/// than a height sheet can be.
#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    /// Indices of `mesh`'s faces.
    pub faces: Vec<u32>,
    /// The corner with the least x and y, and how far it reaches from there.
    pub from: [f32; 2],
    pub size: [f32; 2],
    pub columns: u32,
    /// `rows` of `columns` points, along +x first; the first and the last of
    /// each stand on the chart's edges.
    pub points: Vec<ChartPoint>,
}

/// One point of a [`Chart`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChartPoint {
    pub z: f32,
    pub normal: [f32; 3],
    /// The share of the open sky it sees, and of the sun, past the chart's own
    /// ground. What else stands in the sun's way is found with rays.
    pub sky: f32,
    pub sun: f32,
}

impl Chart {
    pub fn rows(&self) -> u32 {
        self.points.len() as u32 / self.columns.max(1)
    }

    fn check(&self, faces: usize) -> Result<()> {
        let whole = self.columns >= 2 && self.rows() >= 2 && self.points.len() as u32 == self.columns * self.rows();
        if !whole || !self.size.iter().all(|s| s.is_finite() && *s > 0.0) {
            return Err(Error::Build(format!("a chart of {} points in rows of {}", self.points.len(), self.columns)));
        }
        match self.faces.iter().find(|f| **f as usize >= faces) {
            Some(f) => Err(Error::Build(format!("a chart over face {f} of {faces}"))),
            None => Ok(()),
        }
    }
}

/// A material drawn with a picture of its own. `name` is the leaf of its
/// bitmap and shader tag paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub name: String,
    pub image: Image,
    /// Its clear texels are holes. Without this it is drawn whole, whatever
    /// alpha the image has.
    pub cut_out: bool,
}

/// How one material is drawn beyond its shader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MaterialProps {
    /// The faces cast no real-time shadow (the part kind that does not).
    pub no_shadow: bool,
}

/// A portal between two rooms of a structure.
#[derive(Clone, Debug, PartialEq)]
pub struct ZonePortal {
    /// The cluster behind the plane and the one in front.
    pub clusters: [u16; 2],
    /// Its plane, an index into `collision.planes`.
    pub plane: u32,
    /// Its polygon.
    pub points: Vec<[f32; 3]>,
    /// The portal flags (`h1_convert::clusters::Portal::flags`).
    pub flags: u32,
}

/// The rooms of a structure: its clusters, the one each face and collision
/// leaf is in, and the portals between them.
#[derive(Clone, Debug, PartialEq)]
pub struct Zones {
    /// The cluster count, 1 to 512.
    pub clusters: usize,
    /// Per face of `mesh`, its cluster.
    pub face: Vec<u16>,
    /// Per collision leaf, its cluster.
    pub leaves: Vec<u16>,
    pub portals: Vec<ZonePortal>,
    /// Per cluster, whether it has sky faces. Empty: every cluster shows
    /// the sky.
    pub sky: Vec<bool>,
}

impl Zones {
    fn check(&self, faces: usize, collision: &Bsp) -> Result<()> {
        let n = self.clusters;
        if !(1..=512).contains(&n) {
            return Err(Error::Build(format!("{n} clusters, not 1 to 512")));
        }
        if self.face.len() != faces {
            return Err(Error::Build(format!(
                "{faces} faces and {} face clusters",
                self.face.len()
            )));
        }
        if self.leaves.len() != collision.leaves.len() {
            return Err(Error::Build(format!(
                "{} collision leaves and {} leaf clusters",
                collision.leaves.len(),
                self.leaves.len()
            )));
        }
        if let Some(c) = self.face.iter().chain(&self.leaves).find(|c| usize::from(**c) >= n) {
            return Err(Error::Build(format!("cluster {c} of {n}")));
        }
        if self.portals.len() > MAX_PORTALS {
            return Err(Error::Build(format!(
                "{} portals, at most {MAX_PORTALS}",
                self.portals.len()
            )));
        }
        for (i, p) in self.portals.iter().enumerate() {
            let [a, b] = p.clusters;
            if a == b || usize::from(a) >= n || usize::from(b) >= n {
                return Err(Error::Build(format!("portal {i} joins clusters {a} and {b} of {n}")));
            }
            if p.plane as usize >= collision.planes.len() {
                return Err(Error::Build(format!(
                    "portal {i} lies in plane {} of {}",
                    p.plane,
                    collision.planes.len()
                )));
            }
            if !(3..=64).contains(&p.points.len()) {
                return Err(Error::Build(format!(
                    "portal {i} has {} points, not 3 to 64",
                    p.points.len()
                )));
            }
        }
        if !self.sky.is_empty() && self.sky.len() != n {
            return Err(Error::Build(format!("{n} clusters and {} sky flags", self.sky.len())));
        }
        Ok(())
    }
}

/// How a brushed structure's lightmap page is lit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lighting {
    /// The content stage's quick light: the layout's sun, shadow rays cast
    /// on the CPU, and the sky fill ([`crate::stage::light::bake`]).
    #[default]
    Quick,
    /// Every face has its own chart filled with `lights.flat` for a later
    /// GPU bake. The import casts no rays.
    Flat,
}

/// The collision of a placed object, kept out of the structure's own: an
/// instanced geometry definition and its one collidable placement. What it
/// draws is in the structure's `mesh`.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedSolid {
    /// Where the origin of `collision` stands in the level.
    pub at: [f32; 3],
    /// Its faces about `at`, their materials the indices of `materials`.
    pub collision: Bsp,
}

impl PlacedSolid {
    fn check(&self, i: usize, materials: usize) -> Result<()> {
        if !self.at.iter().all(|v| v.is_finite()) {
            return Err(Error::Build(format!("placed object {i} stands nowhere")));
        }
        let faces = self.collision.surfaces.len();
        if !(1..DEFINITION_SURFACES).contains(&faces) {
            return Err(Error::Build(format!(
                "placed object {i} has {faces} solid faces, not 1 to {}",
                DEFINITION_SURFACES - 1
            )));
        }
        match self.collision.surfaces.iter().find(|s| !material_fits(s.material, materials)) {
            Some(s) => Err(Error::Build(format!("placed object {i}: material {} of {materials}", s.material))),
            None => Ok(()),
        }
    }
}

/// A structure made of brushes.
#[derive(Clone, Debug, PartialEq)]
pub struct Brushed {
    /// The faces drawn, all in bay 0.
    pub mesh: Mesh,
    /// Per face of `mesh`, its index in `materials`.
    pub material: Vec<u16>,
    pub materials: Vec<Material>,
    /// Per material, how it is drawn beyond its shader. Empty: every material
    /// has the defaults ([`MaterialProps::default`]); else one for each of
    /// `materials`.
    pub props: Vec<MaterialProps>,
    /// Per face of `mesh`, a unit normal per corner. An inner list that is
    /// empty is a flat face, drawn with its `Face::normal` at every corner;
    /// the outer list is empty when every face is flat.
    pub normals: Vec<Vec<[f32; 3]>>,
    /// The level's collision, its materials the indices of `materials`.
    pub collision: Bsp,
    /// The solid objects that keep collision of their own.
    pub placed: Vec<PlacedSolid>,
    /// Its rooms; `None`: one cluster, no portals.
    pub zones: Option<Zones>,
    /// How its lightmap page is lit.
    pub lighting: Lighting,
    /// The faces that are open ground, and their light.
    pub chart: Option<Chart>,
}

impl Brushed {
    /// The base's shaders the structure names, once each, in material order.
    pub fn base_keys(&self) -> Vec<TagKey> {
        let mut out: Vec<TagKey> = Vec::new();
        for m in &self.materials {
            if let Material::Base(k) = m
                && !out.contains(k)
            {
                out.push(k.clone());
            }
        }
        out
    }

    /// The bitmap and shader keys of each picture material, in material
    /// order: `<dir>\bitmaps\import\<name>` and `<dir>\shaders\import\<name>`,
    /// `<dir>` the scenario path's folder.
    pub fn picture_keys(&self, keys: &Keys) -> Vec<(TagKey, TagKey)> {
        self.materials
            .iter()
            .filter_map(|m| match m {
                Material::Picture(p) => Some((
                    TagKey::new(BITM, keys.beside(&format!("bitmaps\\import\\{}", p.name))),
                    TagKey::new(SHAD, keys.beside(&format!("shaders\\import\\{}", p.name))),
                )),
                _ => None,
            })
            .collect()
    }

    /// The keys of a [`Blend`]: its own bitmap and shader, beside the
    /// pictures' ([`Self::picture_keys`]).
    pub fn blend_keys(blend: &Blend, keys: &Keys) -> [TagKey; 2] {
        [
            Self::bitmap_key(&blend.name, keys),
            TagKey::new(SHAD, keys.beside(&format!("shaders\\import\\{}", blend.name))),
        ]
    }

    /// The key of the bitmap of the picture `name`.
    pub fn bitmap_key(name: &str, keys: &Keys) -> TagKey {
        TagKey::new(BITM, keys.beside(&format!("bitmaps\\import\\{name}")))
    }

    /// The key of the bump that cuts out the picture `name`, in a folder no
    /// picture is in.
    pub fn cut_key(name: &str, keys: &Keys) -> TagKey {
        TagKey::new(BITM, keys.beside(&format!("bitmaps\\import\\cut\\{name}")))
    }

    /// Every tag the build makes for the materials.
    pub fn made_keys(&self, keys: &Keys) -> Vec<TagKey> {
        let mut out: Vec<TagKey> = self.picture_keys(keys).into_iter().flat_map(|(b, s)| [b, s]).collect();
        for m in &self.materials {
            let b = match m {
                Material::Picture(p) if p.cut_out => {
                    out.push(Self::cut_key(&p.name, keys));
                    continue;
                }
                Material::Blend(b) => b,
                _ => continue,
            };
            out.extend(Self::blend_keys(b, keys));
            for p in b.pictures.iter().chain(b.relief.as_ref().map(|r| &r.picture)) {
                let key = Self::bitmap_key(&p.name, keys);
                if !out.contains(&key) {
                    out.push(key);
                }
            }
        }
        out
    }

    /// The properties of material `i`.
    pub fn props_of(&self, i: usize) -> MaterialProps {
        self.props.get(i).copied().unwrap_or_default()
    }

    /// Whether the parts agree: a material for each face, every index in range.
    pub fn check(&self) -> Result<()> {
        if !self.props.is_empty() && self.props.len() != self.materials.len() {
            return Err(Error::Build(format!(
                "{} materials and {} sets of properties",
                self.materials.len(),
                self.props.len()
            )));
        }
        if self.material.len() != self.mesh.faces.len() {
            return Err(Error::Build(format!(
                "{} faces and {} materials",
                self.mesh.faces.len(),
                self.material.len()
            )));
        }
        if self.mesh.faces.is_empty() || self.materials.is_empty() {
            return Err(Error::Build("a structure of no faces".into()));
        }
        if let Some(m) = self
            .material
            .iter()
            .find(|m| usize::from(**m) >= self.materials.len())
        {
            return Err(Error::Build(format!(
                "material {m} of {}",
                self.materials.len()
            )));
        }
        if self.mesh.faces.iter().any(|f| f.bay != 0) {
            return Err(Error::Build("a brushed face is not in bay 0".into()));
        }
        if !self.normals.is_empty() {
            if self.normals.len() != self.mesh.faces.len() {
                return Err(Error::Build(format!(
                    "{} faces and {} lists of normals",
                    self.mesh.faces.len(),
                    self.normals.len()
                )));
            }
            for (i, (n, f)) in self.normals.iter().zip(&self.mesh.faces).enumerate() {
                if !n.is_empty() && n.len() != f.points.len() {
                    return Err(Error::Build(format!(
                        "face {i} has {} corners and {} normals",
                        f.points.len(),
                        n.len()
                    )));
                }
            }
        }
        let mut names: Vec<&str> = Vec::new();
        let mut shared: Vec<&Arc<Picture>> = Vec::new();
        for m in &self.materials {
            match m {
                Material::Picture(p) => check_picture(&p.name, &p.image, &mut names)?,
                Material::Blend(b) => {
                    check_picture(&b.name, &b.over, &mut names)?;
                    for p in b.pictures.iter().chain(b.relief.as_ref().map(|r| &r.picture)) {
                        // One picture may be in many blends.
                        if shared.iter().any(|q| Arc::ptr_eq(p, q) || q == &p) {
                            continue;
                        }
                        check_picture(&p.name, &p.image, &mut names)?;
                        shared.push(p);
                    }
                }
                Material::Stage(_) | Material::Base(_) => {}
            }
        }
        if let Some(c) = &self.chart {
            c.check(self.mesh.faces.len())?;
        }
        if let Some(z) = &self.zones {
            z.check(self.mesh.faces.len(), &self.collision)?;
        }
        if self.placed.len() > i16::MAX as usize {
            return Err(Error::Build(format!("{} placed objects, at most {}", self.placed.len(), i16::MAX)));
        }
        for (i, p) in self.placed.iter().enumerate() {
            p.check(i, self.materials.len())?;
        }
        Ok(())
    }
}

/// Whether a picture can be a bitmap named `name`, which none of `names` is.
fn check_picture<'a>(name: &'a str, image: &Image, names: &mut Vec<&'a str>) -> Result<()> {
    let Image { width, height, pixels } = image;
    let ok_side = |s: u32| (4..=2048).contains(&s) && s.is_power_of_two();
    if !ok_side(*width) || !ok_side(*height) {
        return Err(Error::Build(format!(
            "picture {name}: {width} by {height} is not a power of two from 4 to 2048"
        )));
    }
    if pixels.len() != *width as usize * *height as usize * 4 {
        let n = pixels.len();
        return Err(Error::Build(format!("picture {name}: {n} bytes of pixels for {width} by {height}")));
    }
    if name.is_empty() || !name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_') {
        return Err(Error::Build(format!("picture name {name:?} is not a-z, 0-9 and _")));
    }
    if names.contains(&name) {
        return Err(Error::Build(format!("two pictures named {name}")));
    }
    names.push(name);
    Ok(())
}
