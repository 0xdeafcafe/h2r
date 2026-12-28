//! The starter materials (docs/apps/studio/blockout.md, "Base textures" and
//! Decisions 2): the disc's own shaders, picked into three sets, Human,
//! Covenant and Forerunner. `content/blockout/materials.yaml` holds the
//! picks by tag path and no pixels; a pick that is not made, or that the
//! base does not hold, stops the build naming it.
//!
//! A brush names a material one of four ways:
//!
//! | Name | Is |
//! |---|---|
//! | `dev` | the stage's own measured grid (`stage::texture::ruler`); needs no disc |
//! | `starter/<name>` | the shader `<name>` is picked as, a member of a set |
//! | `ground/<name>` | the ground or cliff of a level (`crate::sources`) |
//! | `shad:<path>` | a shader of the base by tag path |

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{Error, Result};

/// The picks shipped with the repository.
pub const SOURCE: &str = include_str!("../../../../content/blockout/materials.yaml");

/// The world units one repeat of a material's texture spans unless the
/// starter set says otherwise (`repeats`): the build's tile.
pub const REPEAT: f64 = 2.56;

/// The widest repeat a pick may take: past it a face of an ordinary room
/// shows less than one plate, and the texture reads as a smear.
pub const MAX_REPEAT: f64 = 8.0;

/// The roles a face takes its material by, as a block-out names them.
pub const ROLES: [&str; 4] = ["floor", "wall", "ceiling", "trim"];

/// The starter set.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Starter {
    /// Each set's materials: `human`, `covenant`, `forerunner`.
    pub sets: BTreeMap<String, Vec<String>>,
    /// Each material's shader as a `shad` tag path of the base; `null`
    /// until it is picked from a disc.
    pub picks: BTreeMap<String, Option<String>>,
    /// A line for what each material is for.
    pub roles: BTreeMap<String, String>,
    /// Per set, the disc map its picks were made from: the textured
    /// preview reads a shader the document's base lacks from there.
    pub maps: BTreeMap<String, String>,
    /// Per role (`floor`, `wall`, `ceiling`, `trim`), the picks the look
    /// flow may rank for it (docs/apps/studio/concepts.md, "Flow 3",
    /// "Rank"): a curated list, not every pick.
    #[serde(default)]
    pub fits: BTreeMap<String, Vec<String>>,
    /// Per pick, the world units one repeat of its texture spans, where it
    /// is not [`REPEAT`]: a large plate (a Forerunner floor) tiled at the
    /// default reads as a fine grid of small tiles. Between [`REPEAT`] and
    /// [`MAX_REPEAT`].
    #[serde(default)]
    pub repeats: BTreeMap<String, f64>,
}

/// What a material name comes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    /// The stage's measured grid.
    Dev,
    /// A shader of the base, by tag path.
    Base(String),
}

impl Starter {
    pub fn parse(yaml: &str) -> Result<Starter> {
        let s: Starter =
            serde_yaml_ng::from_str(yaml).map_err(|e| Error::Material(e.to_string()))?;
        s.check()?;
        Ok(s)
    }

    /// The picks shipped with the repository ([`SOURCE`]).
    pub fn builtin() -> Result<Starter> {
        Self::parse(SOURCE)
    }

    fn check(&self) -> Result<()> {
        for (set, members) in &self.sets {
            for m in members {
                if !self.picks.contains_key(m) {
                    return Err(Error::Material(format!(
                        "set {set}: {m} has no entry under picks"
                    )));
                }
            }
        }
        for set in self.sets.keys() {
            if !self.maps.contains_key(set) {
                return Err(Error::Material(format!("set {set}: no entry under maps")));
            }
        }
        for (role, names) in &self.fits {
            if !ROLES.contains(&role.as_str()) {
                return Err(Error::Material(format!(
                    "fits: {role} is not a role ({})",
                    ROLES.join(", ")
                )));
            }
            for n in names {
                if !self.picks.contains_key(n) {
                    return Err(Error::Material(format!("fits.{role}: {n} has no entry under picks")));
                }
            }
        }
        for (name, units) in &self.repeats {
            if !self.picks.contains_key(name) {
                return Err(Error::Material(format!("repeats: {name} has no entry under picks")));
            }
            if !(REPEAT..=MAX_REPEAT).contains(units) {
                return Err(Error::Material(format!(
                    "repeats.{name}: {units} is not between {REPEAT} and {MAX_REPEAT} world units"
                )));
            }
        }
        for name in self.roles.keys() {
            if !self.picks.contains_key(name) {
                return Err(Error::Material(format!("roles: {name} has no entry under picks")));
            }
        }
        for (name, path) in &self.picks {
            if !self.roles.contains_key(name) {
                return Err(Error::Material(format!("{name} has no role")));
            }
            if !self.sets.values().any(|m| m.contains(name)) {
                return Err(Error::Material(format!("{name} is in no set")));
            }
            if let Some(p) = path
                && (p.is_empty() || p.contains('/') || p.starts_with("shad:"))
            {
                return Err(Error::Material(format!(
                    "{name}: {p:?} is not a tag path (backslashes, no group)"
                )));
            }
        }
        Ok(())
    }

    /// The world units one repeat of `name`'s texture spans: a
    /// `starter/<pick>` its `repeats` entry, anything else [`REPEAT`].
    pub fn repeat(&self, name: &str) -> f64 {
        crate::lay::read(name.trim())
            .0
            .strip_prefix("starter/")
            .and_then(|pick| self.repeats.get(pick))
            .copied()
            .unwrap_or(REPEAT)
    }

    /// The set a material is a member of.
    pub fn set_of(&self, name: &str) -> Option<&str> {
        self.sets
            .iter()
            .find(|(_, m)| m.iter().any(|n| n == name))
            .map(|(s, _)| s.as_str())
    }

    /// A set's name as the picker shows it (`human` is Human).
    pub fn set_label(set: &str) -> String {
        let mut c = set.chars();
        c.next()
            .map(|f| f.to_uppercase().chain(c).collect())
            .unwrap_or_default()
    }

    /// A material's name as the picker shows it: `human_floor` is
    /// `Human floor`.
    pub fn label(&self, name: &str) -> String {
        match self.set_of(name) {
            Some(set) => {
                let rest = name.strip_prefix(set).unwrap_or(name).trim_start_matches('_');
                format!("{} {}", Self::set_label(set), rest.replace('_', " "))
            }
            None => name.to_owned(),
        }
    }

    /// The picks the look flow ranks for `role`, as `starter/<name>`.
    pub fn fitting(&self, role: &str) -> Vec<String> {
        self.fits
            .get(role)
            .into_iter()
            .flatten()
            .map(|n| format!("starter/{n}"))
            .collect()
    }

    /// The disc map the set of the material whose shader is `path` was
    /// picked from, or the one whose ground it is.
    pub fn map_of_path(&self, path: &str) -> Option<&str> {
        let picked = self.picks.iter().find(|(_, p)| p.as_deref() == Some(path));
        match picked {
            Some((name, _)) => self.maps.get(self.set_of(name)?).map(String::as_str),
            None => crate::sources::SOURCES.iter().find(|s| s.shader == path).map(|s| s.map),
        }
    }

    /// What `name` comes to, or why it comes to nothing.
    pub fn resolve(&self, name: &str) -> Result<Resolved> {
        let name = crate::lay::read(name.trim()).0;
        if name == "dev" {
            return Ok(Resolved::Dev);
        }
        if let Some(path) = name.strip_prefix("shad:") {
            if path.is_empty() || path.contains('/') {
                return Err(Error::Material(format!("{name:?} is not shad:<tag path>")));
            }
            return Ok(Resolved::Base(path.to_owned()));
        }
        if name.starts_with(crate::sources::PREFIX) {
            return match crate::sources::source(name) {
                Some(s) => Ok(Resolved::Base(s.shader.to_owned())),
                None => Err(Error::Material(format!("{name:?} is not in the list of ground materials"))),
            };
        }
        if let Some(pick) = name.strip_prefix("starter/") {
            return match self.picks.get(pick) {
                Some(Some(path)) => Ok(Resolved::Base(path.clone())),
                Some(None) => Err(Error::Material(format!(
                    "starter/{pick} ({} set) is not picked yet: name its shader under picks in content/blockout/materials.yaml, or use shad:<path>",
                    self.set_of(pick).unwrap_or("?")
                ))),
                None => Err(Error::Material(format!(
                    "{name:?} is not in the starter set ({})",
                    self.picks.keys().cloned().collect::<Vec<_>>().join(", ")
                ))),
            };
        }
        Err(Error::Material(format!(
            "{name:?}: dev, starter/<name>, ground/<name> or shad:<tag path>"
        )))
    }
}
