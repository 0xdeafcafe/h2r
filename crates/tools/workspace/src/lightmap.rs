//! The `lightmap` builder: a BSP's lightmap recipe
//! (docs/engine/native-render/lighting/gpu-lightmaps.md, "Install").
//!
//! A `lightmap` item adds no tag and changes no map. Its source must be a
//! `*.lightmap.yaml` that reads as a [`level_packs::lightmap_recipe::RecipeDoc`]
//! (every field known by name, each value in range); the bake and the
//! game's loader resolve the items that take a map over the package stack.
use level_packs::lightmap_recipe::{RECIPE_SUFFIX, RecipeDoc};

use crate::build::{Cx, Failure};
use crate::builders::Job;

fn read(job: &Job<'_>) -> Result<RecipeDoc, Failure> {
    if job.item.tag.is_some() {
        return Err("a lightmap item adds no tag: drop `tag`".into());
    }
    if let Some(source) = job.item.source.as_deref()
        && !source.ends_with(RECIPE_SUFFIX)
    {
        return Err(Failure::from(format!(
            "a lightmap item's source is a `*{RECIPE_SUFFIX}` recipe, not {source:?}"
        )));
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    RecipeDoc::parse(text).map_err(Failure::from)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Changes nothing in the map: the bake and the loader read the recipe.
/// The source is read again so a build stops on a bad one.
pub fn apply(_cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}
