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
//! the one shared flat cell and casts no ray (the structure import, whose
//! level Studio's GPU bake lights). Each face's `surface` is a
//! placeholder; its material is `material[i]`.
//!
//! [`kit::install_with`]: crate::stage::kit::install_with

use h1_convert::clusters::MAX_PORTALS;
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
}

/// A material drawn with a picture of its own. `name` is the leaf of its
/// bitmap and shader tag paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub name: String,
    pub image: Image,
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
    /// Every face reads one shared flat cell (`lights.flat`, as a bay of
    /// `Light::Flat`); no ray is cast. For a level a later bake lights.
    Flat,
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
    /// Its rooms; `None`: one cluster, no portals.
    pub zones: Option<Zones>,
    /// How its lightmap page is lit.
    pub lighting: Lighting,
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
        for m in &self.materials {
            let Material::Picture(p) = m else { continue };
            let ok_side = |s: u32| (4..=2048).contains(&s) && s.is_power_of_two();
            if !ok_side(p.image.width) || !ok_side(p.image.height) {
                return Err(Error::Build(format!(
                    "picture {}: {} by {} is not a power of two from 4 to 2048",
                    p.name, p.image.width, p.image.height
                )));
            }
            if p.image.pixels.len() != p.image.width as usize * p.image.height as usize * 4 {
                return Err(Error::Build(format!(
                    "picture {}: {} bytes of pixels for {} by {}",
                    p.name,
                    p.image.pixels.len(),
                    p.image.width,
                    p.image.height
                )));
            }
            if p.name.is_empty()
                || !p
                    .name
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
            {
                return Err(Error::Build(format!(
                    "picture name {:?} is not a-z, 0-9 and _",
                    p.name
                )));
            }
            if names.contains(&p.name.as_str()) {
                return Err(Error::Build(format!("two pictures named {}", p.name)));
            }
            names.push(&p.name);
        }
        if let Some(z) = &self.zones {
            z.check(self.mesh.faces.len(), &self.collision)?;
        }
        Ok(())
    }
}
