//! The lightmap recipe and the state hash a bundle is named by
//! (docs/engine/native-render/lighting/gpu-lightmaps.md, "Install").
//!
//! A `lightmap` package item names a recipe file,
//! `lightmaps/<name>.lightmap.yaml`, scoped to maps by its `maps` like any
//! other item. A recipe sets some of [`Recipe`]'s fields; [`resolve`] lays
//! every item that takes a map over the defaults, in the stack's order
//! (packages in load order, items in file order), so a later item changes
//! only the fields it names.
//!
//! The state hash ([`state_hash`]) is what a bundle's file is named by and
//! what the game matches it by: the resolved recipe (all but its tier), the
//! BSP's light state after patches (the scenario's skies and light
//! fixtures with their `ligh` fields, as `tags::bake_lights` reads them),
//! the map and structure checksums and the bake's version. A tier is how
//! well a state was baked, not a different state: Standard and Final of
//! one state share the hash and the file, and a lower tier never replaces a
//! higher one ([`Tier::rank`]).
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use content::package::{MANIFEST_FILE, Manifest, SET_FILE, SetFile};
use content_hash::{Hasher, Sha256};

/// The recipe format this build reads.
pub const FORMAT: u32 = 1;
/// Bumped whenever the bake's output changes for the same inputs; part of
/// the state hash (`light_bake::BAKE_VERSION` is this). The bake writes
/// the live sun's bounce (`<state hash>.h2lb`, `crate::live_bounce`)
/// beside the bundle.
pub const BAKE_VERSION: u32 = 26;
/// The folder of the built-in package that holds the default recipe,
/// under the checkout's top.
pub const BUILT_IN: &str = "content/lighting";
/// Where a package keeps its recipes, and their suffix.
pub const RECIPE_DIR: &str = "lightmaps";
pub const RECIPE_SUFFIX: &str = ".lightmap.yaml";

/// How good a bake is and how long it takes ("Tiers and times").
/// `preview` is the first look, about a second a BSP, which a `standard`
/// bake of the same state then replaces ("Progressive bakes").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Draft,
    Preview,
    Standard,
    #[default]
    Final,
}

impl Tier {
    pub const ALL: [Tier; 4] = [Tier::Draft, Tier::Preview, Tier::Standard, Tier::Final];

    /// The recipe's word for it, and the bundle manifest's.
    pub fn name(self) -> &'static str {
        match self {
            Tier::Draft => "draft",
            Tier::Preview => "preview",
            Tier::Standard => "standard",
            Tier::Final => "final",
        }
    }

    pub fn parse(s: &str) -> Option<Tier> {
        Tier::ALL.into_iter().find(|t| t.name() == s)
    }

    /// Order of quality: a bundle of a higher rank is never replaced by one
    /// of a lower rank of the same state. A manifest tier this build does
    /// not know (`import`) ranks below Draft.
    pub fn rank(name: &str) -> u8 {
        match Tier::parse(name) {
            Some(Tier::Draft) => 1,
            Some(Tier::Preview) => 2,
            Some(Tier::Standard) => 3,
            Some(Tier::Final) => 4,
            None => 0,
        }
    }

    /// Texels a retail texel gives on each axis: Draft, Preview and
    /// Standard 1x, Final the recipe's density.
    pub fn density(self, recipe: &Recipe) -> u8 {
        match self {
            Tier::Draft | Tier::Preview | Tier::Standard => 1,
            Tier::Final => recipe.density,
        }
    }
}

/// Whether the bake fits its sources to the retail lightmap first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Calibrate {
    #[default]
    Retail,
    None,
}

impl Calibrate {
    pub fn name(self) -> &'static str {
        match self {
            Calibrate::Retail => "retail",
            Calibrate::None => "none",
        }
    }
}

/// A BSP's recipe, every field resolved.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    /// Final's texels per retail texel on each axis: 1, 2 or 4.
    pub density: u8,
    /// The most shade texels a base texel the `shade` layer may take on
    /// each axis: 1, 2, 4 or 8 (lighting-tiers.md, "Density per page").
    /// Each page takes the least density that brings a shade texel under
    /// 0.02 world units, up to this.
    pub shade_density: u8,
    /// The sun disc's angular radius, in degrees.
    pub sun_radius_deg: f32,
    /// What the sky's fitted radiance is multiplied by.
    pub sky_gain: f32,
    /// What the fitted fill is multiplied by before the bake adds it to
    /// each texel's `ambient` (`light_bake::page_fill`).
    pub fill: f32,
    pub calibrate: Calibrate,
    /// The tier the CLI bakes at when it is given none. A player's first
    /// bake is Standard whatever this says; the queue then bakes it.
    pub tier: Tier,
    /// Final's target texels per metre for the repacked charts
    /// (gpu-lightmaps.md, "Repacked charts"): each chart is drawn at this
    /// over its retail texels per metre, clamped to 0.5x to 4x. `None`
    /// takes the value that fills the pages' bytes (`light_bake::repack`).
    /// A lower tier takes it times its density over Final's.
    pub texels_per_metre: Option<f32>,
}

impl Recipe {
    /// The repack's target at `tier`: [`Self::texels_per_metre`] times the
    /// tier's density over Final's; `None` fills the pages.
    pub fn texels_per_metre_at(&self, tier: Tier) -> Option<f32> {
        self.texels_per_metre.map(|t| t * f32::from(tier.density(self)) / f32::from(self.density.max(1)))
    }
}

impl Default for Recipe {
    /// The built-in item's recipe ("Risks and decisions": 2x, fitted with
    /// the fill, Final; the sun disc `light_bake::sun::DISC_DEGREES`).
    fn default() -> Self {
        Self {
            density: 2,
            shade_density: 1,
            sun_radius_deg: 2.0,
            sky_gain: 1.0,
            fill: 1.0,
            calibrate: Calibrate::Retail,
            tier: Tier::Final,
            texels_per_metre: None,
        }
    }
}

/// One recipe file: the fields it sets. Every field is known by name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeDoc {
    #[serde(default)]
    pub format: Option<u32>,
    #[serde(default)]
    pub density: Option<u8>,
    #[serde(default)]
    pub shade_density: Option<u8>,
    #[serde(default)]
    pub sun_radius_deg: Option<f32>,
    #[serde(default)]
    pub sky_gain: Option<f32>,
    #[serde(default)]
    pub fill: Option<f32>,
    #[serde(default)]
    pub calibrate: Option<Calibrate>,
    #[serde(default)]
    pub tier: Option<Tier>,
    #[serde(default)]
    pub texels_per_metre: Option<f32>,
}

impl RecipeDoc {
    /// Reads one recipe's text and checks its values.
    pub fn parse(text: &str) -> Result<Self, String> {
        let doc: Self = if text.trim().is_empty() {
            Self::default()
        } else {
            serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?
        };
        doc.check()?;
        Ok(doc)
    }

    pub fn check(&self) -> Result<(), String> {
        if let Some(f) = self.format
            && f != FORMAT
        {
            return Err(format!("format {f} is not {FORMAT}"));
        }
        if let Some(d) = self.density
            && !matches!(d, 1 | 2 | 4)
        {
            return Err(format!("density must be 1, 2 or 4, not {d}"));
        }
        if let Some(d) = self.shade_density
            && !matches!(d, 1 | 2 | 4 | 8)
        {
            return Err(format!("shade_density must be 1, 2, 4 or 8, not {d}"));
        }
        if let Some(r) = self.sun_radius_deg
            && !(r.is_finite() && r > 0.0 && r <= 10.0)
        {
            return Err(format!("sun_radius_deg must be above 0 and at most 10, not {r}"));
        }
        if let Some(t) = self.texels_per_metre
            && !(t.is_finite() && t > 0.0)
        {
            return Err(format!("texels_per_metre must be above 0, not {t}"));
        }
        for (name, v) in [("sky_gain", self.sky_gain), ("fill", self.fill)] {
            if let Some(v) = v
                && !(v.is_finite() && v >= 0.0)
            {
                return Err(format!("{name} must be a number not below 0, not {v}"));
            }
        }
        Ok(())
    }

    /// `recipe` with the fields this file sets.
    pub fn over(&self, mut recipe: Recipe) -> Recipe {
        if let Some(v) = self.density {
            recipe.density = v;
        }
        if let Some(v) = self.shade_density {
            recipe.shade_density = v;
        }
        if let Some(v) = self.sun_radius_deg {
            recipe.sun_radius_deg = v;
        }
        if let Some(v) = self.sky_gain {
            recipe.sky_gain = v;
        }
        if let Some(v) = self.fill {
            recipe.fill = v;
        }
        if let Some(v) = self.calibrate {
            recipe.calibrate = v;
        }
        if let Some(v) = self.tier {
            recipe.tier = v;
        }
        if let Some(v) = self.texels_per_metre {
            recipe.texels_per_metre = Some(v);
        }
        recipe
    }
}

/// A map's recipe over the stack, and what made it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resolved {
    pub recipe: Recipe,
    /// `<package>:<source>` of each item laid over the defaults, in order.
    pub from: Vec<String>,
    /// Why a package or an item did not read; the item is skipped.
    pub problems: Vec<String>,
}

pub use content::package::bare_map;

/// The recipe of `map` over the package folders `stack`, first to load
/// first: every `lightmap` item whose `maps` take the map, laid over the
/// defaults in order.
pub fn resolve(stack: &[PathBuf], map: &str) -> Resolved {
    let map = bare_map(map);
    let mut out = Resolved::default();
    for dir in stack {
        let manifest = std::fs::read_to_string(dir.join(MANIFEST_FILE))
            .map_err(|e| e.to_string())
            .and_then(|text| Manifest::from_toml(&text).map_err(|e| e.to_string()));
        let manifest = match manifest {
            Ok(m) => m,
            Err(e) => {
                out.problems.push(format!("{}: {e}", dir.display()));
                continue;
            }
        };
        let id = manifest.package.id.clone();
        for item in &manifest.items {
            if item.kind != content::package::Kind::Lightmap || !item.maps.takes(&map) {
                continue;
            }
            let Some(source) = item.source.as_deref() else {
                out.problems.push(format!("{id}: a lightmap item has no source"));
                continue;
            };
            let read = std::fs::read_to_string(dir.join(source))
                .map_err(|e| e.to_string())
                .and_then(|text| RecipeDoc::parse(&text));
            match read {
                Ok(doc) => {
                    out.recipe = doc.over(out.recipe);
                    out.from.push(format!("{id}:{source}"));
                }
                Err(e) => out.problems.push(format!("{id}:{source}: {e}")),
            }
        }
    }
    out
}

/// The package folders a recipe resolves over: the built-in
/// `content/lighting` under `checkout` first, then the folders under
/// `<data>/packages/` that hold a manifest, in `set.toml`'s order and then
/// by name, less those it switches off.
pub fn stack(checkout: &Path, data_root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let built_in = checkout.join(BUILT_IN);
    if built_in.join(MANIFEST_FILE).is_file() {
        out.push(built_in);
    }
    out.extend(packages_under(data_root));
    out
}

/// The package folders under `<data>/packages/` that hold a manifest, in
/// `set.toml`'s order and then by name, less those it switches off: the
/// part of [`stack`] every package-carried item resolves over (the water
/// items too, `crate::water_authored`).
pub fn packages_under(data_root: &Path) -> Vec<PathBuf> {
    let root = data_root.join("packages");
    let set = std::fs::read_to_string(root.join(SET_FILE))
        .ok()
        .and_then(|t| SetFile::from_toml(&t).ok())
        .unwrap_or_default();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join(MANIFEST_FILE).is_file())
        .filter(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            !set.off.contains(&name)
        })
        .collect();
    let position = |p: &PathBuf| {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        (set.order.iter().position(|o| *o == name).unwrap_or(usize::MAX), name)
    };
    dirs.sort_by_key(position);
    dirs
}

/// Everything the state hash is taken over.
pub struct StateInputs<'a> {
    pub recipe: &'a Recipe,
    pub map_checksum: u32,
    pub structure_checksum: u32,
    /// The BSP's light state after patches, as named parts
    /// (`tags::bake_lights::read`): each sky and its lights, each light
    /// fixture and each `ligh` it places, in the map's order.
    pub lights: &'a [(String, Vec<u8>)],
    pub version: u32,
}

/// The state hash a bundle is named and matched by.
pub fn state_hash(s: &StateInputs) -> Sha256 {
    let mut h = Hasher::default();
    h.update(b"h2lm-state-1");
    for v in [s.map_checksum, s.structure_checksum, s.version] {
        h.update(&v.to_le_bytes());
    }
    let r = s.recipe;
    h.update(&[r.density, r.shade_density]);
    for v in [r.sun_radius_deg, r.sky_gain, r.fill] {
        h.update(&v.to_bits().to_le_bytes());
    }
    h.update(r.calibrate.name().as_bytes());
    // 0 is the default: the pages filled.
    h.update(&r.texels_per_metre.unwrap_or(0.0).to_bits().to_le_bytes());
    h.update(&(s.lights.len() as u64).to_le_bytes());
    for (name, bytes) in s.lights {
        h.update(&(name.len() as u64).to_le_bytes());
        h.update(name.as_bytes());
        h.update(&(bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    }
    h.finish()
}

/// The state hash of a bake fitted to a level's own lighting (a converted
/// level's imported bundle, gpu-lightmaps.md "Other games"): the BSP's
/// [`state_hash`] with the state of the bundle it is fitted to, so a new
/// import makes the bake stale. The bake and the game's loader both take
/// it here.
pub fn fitted_state(base: Sha256, fitted_to: Sha256) -> Sha256 {
    let mut h = Hasher::default();
    h.update(b"h2lm-fitted-1");
    h.update(&base.0);
    h.update(&fitted_to.0);
    h.finish()
}

/// What one bake for the game wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct BakeOutput {
    pub path: PathBuf,
    pub state_hash: Sha256,
    pub tier: Tier,
    pub seconds: f64,
    pub bytes: u64,
    /// The bake did not write: the file holds a higher tier of the same
    /// state (or, for `h2 lighting lightmaps --resume`, the same tier).
    pub kept_higher: bool,
}

#[cfg(test)]
mod tests;
