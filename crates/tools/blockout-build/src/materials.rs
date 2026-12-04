//! The starter materials (docs/apps/studio/blockout.md, "Base textures" and
//! Decisions 2): the disc's own shaders, picked into three sets, Human,
//! Covenant and Forerunner. `content/blockout/materials.yaml` holds the
//! picks by tag path and no pixels; a pick that is not made, or that the
//! base does not hold, stops the build naming it.
//!
//! A brush names a material one of three ways:
//!
//! | Name | Is |
//! |---|---|
//! | `dev` | the stage's own measured grid (`stage::texture::ruler`); needs no disc |
//! | `starter/<name>` | the shader `<name>` is picked as, a member of a set |
//! | `shad:<path>` | a shader of the base by tag path |

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{Error, Result};

/// The picks shipped with the repository.
pub const SOURCE: &str = include_str!("../../../../content/blockout/materials.yaml");

/// The starter set.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Starter {
    /// Each set's materials: `human`, `covenant`, `forerunner`.
    pub sets: BTreeMap<String, Vec<String>>,
    /// Each material's shader as a `shad` tag path of the base; `null`
    /// until it is picked from a disc.
    pub picks: BTreeMap<String, Option<String>>,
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
        for (name, path) in &self.picks {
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

    /// The set a material is a member of.
    pub fn set_of(&self, name: &str) -> Option<&str> {
        self.sets
            .iter()
            .find(|(_, m)| m.iter().any(|n| n == name))
            .map(|(s, _)| s.as_str())
    }

    /// What `name` comes to, or why it comes to nothing.
    pub fn resolve(&self, name: &str) -> Result<Resolved> {
        let name = name.trim();
        if name == "dev" {
            return Ok(Resolved::Dev);
        }
        if let Some(path) = name.strip_prefix("shad:") {
            if path.is_empty() || path.contains('/') {
                return Err(Error::Material(format!("{name:?} is not shad:<tag path>")));
            }
            return Ok(Resolved::Base(path.to_owned()));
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
            "{name:?}: dev, starter/<name> or shad:<tag path>"
        )))
    }
}
