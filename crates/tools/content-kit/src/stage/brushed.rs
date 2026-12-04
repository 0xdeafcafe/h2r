//! A structure made of brushes instead of the stage's floor
//! (docs/apps/studio/blockout.md, "From brushes to a structure"): the
//! faces to draw, the collision compiled from the solids, and the materials
//! the faces are drawn with. `blockout-build` makes one; [`kit::install_with`]
//! writes it as the level's structure BSP and lightmap.
//!
//! The faces are a [`Mesh`] of one bay, so [`crate::stage::light::bake`] lights
//! them with the layout's sun and sky fill, shadows included, as it does
//! the stage's. Each face's `surface` is a placeholder; its material is
//! `material[i]`.
//!
//! [`kit::install_with`]: crate::stage::kit::install_with

use tags::collision::Bsp;
use tags::repo::TagKey;

use crate::stage::mesh::{Mesh, Surface};
use crate::stage::{Error, Result};

/// What a material is: a shader the stage makes, or one the base holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Material {
    /// The stage's own: its grid or ruler.
    Stage(Surface),
    /// A `shad` of the base, by key; the build keeps it in the map.
    Base(TagKey),
}

/// A structure made of brushes.
#[derive(Clone, Debug, PartialEq)]
pub struct Brushed {
    /// The faces drawn, all in bay 0.
    pub mesh: Mesh,
    /// Per face of `mesh`, its index in `materials`.
    pub material: Vec<u16>,
    pub materials: Vec<Material>,
    /// The level's collision, its materials the indices of `materials`.
    pub collision: Bsp,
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

    /// Whether the parts agree: a material for each face, every index in range.
    pub fn check(&self) -> Result<()> {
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
        Ok(())
    }
}
