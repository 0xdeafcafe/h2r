//! The fog document of a map made here: beside its other documents in its
//! package, `sources/<map>/fog.toml`. A map shared as its recipe has it in
//! that. Its air is its sky's (`sky.json`), so it has none of its own.
use std::io::ErrorKind;
use std::path::Path;

use super::{FogDoc, LevelFog};
use crate::map_recipe::MapRecipe;

/// What the document of a map made here is called.
pub const MADE_FILE: &str = "fog.toml";

impl FogDoc {
    /// The one in `sources` (`sources/<map>` of a package); `None` when the
    /// map has no mist of its own.
    pub fn made_here(sources: &Path) -> Result<Option<Self>, String> {
        let at = sources.join(MADE_FILE);
        let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", at.display());
        match hostfs::read_to_string(&at) {
            Ok(text) => Self::without_air(&text).map(Some).map_err(|e| fail(&e)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(fail(&e)),
        }
    }

    fn without_air(text: &str) -> Result<Self, String> {
        let doc = Self::parse(text)?;
        let fog = LevelFog {
            air: None,
            ..doc.fog
        };
        Ok(Self { fog, ..doc })
    }
}

impl crate::Package {
    /// The mist of a map made here, from its own documents or from the
    /// recipe it was shared as: what a renderer draws as volumes
    /// ([`super::Volumes`]).
    pub fn fog(&self) -> Result<Option<FogDoc>, String> {
        let sources = self.dir.join("sources").join(&self.manifest.base.map);
        if let Some(doc) = FogDoc::made_here(&sources)? {
            return Ok(Some(doc));
        }
        let Some(recipe) = &self.manifest.recipe else {
            return Ok(None);
        };
        let at = self.dir.join(&recipe.file);
        let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", at.display());
        let bytes = hostfs::read(&at).map_err(|e| fail(&e))?;
        let recipe = MapRecipe::decode(&bytes).map_err(|e| fail(&e))?;
        let text = recipe.texts.get(MADE_FILE);
        text.map(|t| FogDoc::without_air(t).map_err(|e| fail(&e)))
            .transpose()
    }
}
