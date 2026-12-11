//! The document (docs/apps/studio/blockout.md, "The data"): `blockout.yaml`,
//! a level's brushes. Parsing refuses what the build cannot take and names
//! the brush and the field.

use std::collections::{BTreeMap, BTreeSet};

use forge_shapes::units::GRIDS;
use forge_shapes::{PieceDef, Role, Shape};
use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// The roles a face takes its material by, in the document's spelling.
pub const ROLES: [&str; 4] = ["floor", "wall", "ceiling", "trim"];

/// How a brush is made part of the map.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    /// Faces of the level's structure BSP: lit, one body with the level.
    #[default]
    Structure,
    /// A Forge block-out crate with a fixed body.
    Piece,
    /// Collision only.
    Clip,
    /// Subtracts: its volume is removed from the structure and the clip
    /// brushes before it in the list.
    Cut,
    /// Water: a flat surface at the top of the brush's bounds, drawn with
    /// the water look (`faces.water`, else `materials.water`, else dev) and
    /// no collision. Nothing is cut from it and nothing is laid under it.
    Water,
}

/// The material key a water brush's look is named by, beside the roles.
pub const WATER_ROLE: &str = "water";

impl Form {
    pub fn name(self) -> &'static str {
        match self {
            Form::Structure => "structure",
            Form::Piece => "piece",
            Form::Clip => "clip",
            Form::Cut => "cut",
            Form::Water => "water",
        }
    }
}

/// One brush: a definition, a place and a form.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brush {
    /// Names the brush in the outline and in problems; unique, 1 to 31
    /// characters.
    pub id: String,
    /// The tool that made it (`ramp`, `platform`, `cover`), for the
    /// outline; the shape is what builds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub shape: Shape,
    /// x, y, z in block-out units (a hundredth of a world unit).
    pub size: [u16; 3],
    /// Steps, sides, voussoirs or seed by shape.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub param: u16,
    /// World units: the lowest corner of the bounds before it is turned.
    pub at: [f32; 3],
    /// Degrees counter-clockwise about +z, about the middle of the
    /// bounds' plan.
    #[serde(default, skip_serializing_if = "is_zero_f")]
    pub yaw: f32,
    #[serde(default, skip_serializing_if = "is_structure")]
    pub form: Form,
    /// A material by role (`floor`, `wall`, `ceiling`, `trim`) of this
    /// brush's own.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub faces: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

fn is_zero(v: &u16) -> bool {
    *v == 0
}
fn is_zero_f(v: &f32) -> bool {
    *v == 0.0
}
fn is_structure(f: &Form) -> bool {
    *f == Form::Structure
}

impl Brush {
    /// The definition (every face Dev: the materials are the build's).
    pub fn def(&self) -> PieceDef {
        PieceDef::dev(self.shape, self.size, self.param)
    }

    /// The bounds before the turn: `[min, max]` per axis in world units.
    pub fn bounds(&self) -> [[f32; 2]; 3] {
        std::array::from_fn(|a| [self.at[a], self.at[a] + f32::from(self.size[a]) / 100.0])
    }
}

/// A level's block-out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    /// The map's name.
    #[serde(default)]
    pub map: String,
    /// The disc map whose globals, shaders and objects the build reads.
    #[serde(default)]
    pub base: String,
    /// The block-out grid in units: a power of two, 1 to 64.
    #[serde(default = "default_grid")]
    pub grid: u16,
    /// The level's defaults by role.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub materials: BTreeMap<String, String>,
    /// The sun, the sky fill and the sky over the template's
    /// ([`crate::mood`]); absent, the level lights as the template does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mood: Option<crate::mood::Mood>,
    pub brushes: Vec<Brush>,
}

fn default_grid() -> u16 {
    forge_shapes::units::DEFAULT_GRID
}

fn finite(what: &str, v: &[f32]) -> Result<()> {
    if v.iter().all(|x| x.is_finite() && x.abs() < 1.0e4) {
        Ok(())
    } else {
        Err(Error::Document(format!("{what}: not a finite point")))
    }
}

fn check_roles(what: &str, m: &BTreeMap<String, String>) -> Result<()> {
    for (role, name) in m {
        if !ROLES.contains(&role.as_str()) && role != WATER_ROLE {
            return Err(Error::Document(format!(
                "{what}: {role:?} is not a face role ({}, {WATER_ROLE})",
                ROLES.join(", ")
            )));
        }
        if name.trim().is_empty() {
            return Err(Error::Document(format!("{what}: the {role} material is empty")));
        }
    }
    Ok(())
}

impl Document {
    /// Parses and checks a document.
    pub fn parse(yaml: &str) -> Result<Document> {
        let d: Document =
            serde_yaml_ng::from_str(yaml).map_err(|e| Error::Document(e.to_string()))?;
        d.check()?;
        Ok(d)
    }

    /// The document as YAML: the same document gives the same text.
    pub fn to_yaml(&self) -> Result<String> {
        serde_yaml_ng::to_string(self).map_err(|e| Error::Document(e.to_string()))
    }

    pub fn brush(&self, id: &str) -> Option<&Brush> {
        self.brushes.iter().find(|b| b.id == id)
    }

    /// The brushes of one form, in order.
    pub fn of_form(&self, form: Form) -> impl Iterator<Item = &Brush> {
        self.brushes.iter().filter(move |b| b.form == form)
    }

    /// Whether anything is drawn or collides in the structure.
    pub fn has_structure(&self) -> bool {
        self.brushes
            .iter()
            .any(|b| matches!(b.form, Form::Structure | Form::Clip))
    }

    /// Everything that needs no map (module docs).
    pub fn check(&self) -> Result<()> {
        if !GRIDS.contains(&self.grid) {
            return Err(Error::Document(format!(
                "grid {}: one of {GRIDS:?} units",
                self.grid
            )));
        }
        check_roles("materials", &self.materials)?;
        if let Some((field, why)) = self.mood.as_ref().and_then(|m| m.problems().into_iter().next()) {
            return Err(Error::Document(format!("{field}: {why}")));
        }
        let mut ids = BTreeSet::new();
        for b in &self.brushes {
            if b.id.is_empty() || b.id.len() > 31 || !b.id.is_ascii() {
                return Err(Error::Document(format!(
                    "brush {:?}: an id of 1 to 31 ASCII characters",
                    b.id
                )));
            }
            if !ids.insert(b.id.as_str()) {
                return Err(Error::Document(format!("two brushes are named {:?}", b.id)));
            }
            b.def()
                .validate()
                .map_err(|e| Error::Document(format!("brush {}: {e}", b.id)))?;
            finite(&format!("brush {}", b.id), &b.at)?;
            finite(&format!("brush {}: yaw", b.id), &[b.yaw])?;
            check_roles(&format!("brush {}", b.id), &b.faces)?;
        }
        Ok(())
    }
}

/// The material role a face of normal `n` takes its material by.
pub fn role_name(n: [f32; 3]) -> &'static str {
    match Role::of_normal(n) {
        Role::Floor => "floor",
        Role::Wall => "wall",
        Role::Ceiling => "ceiling",
        Role::Trim => "trim",
    }
}
