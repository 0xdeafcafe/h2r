//! The Environment tool's recipe editor (docs/apps/studio/light-lens.md,
//! "Recipe"): a map's lightmap recipe fields (`sun_radius_deg`,
//! `shade_density`, `sky_gain`, `fill`) read and written through one
//! trait, [`RecipeStore`], so where a save lands can be repointed without
//! touching the lens or the API.
//!
//! [`PackageStore`], the store in use, reads the recipe as the bake
//! resolves it (`level_packs::lightmap_recipe::resolve` over
//! `content/lighting` and the packages under the data root) and writes the
//! file of the last `lightmap` item that takes the map: only the changed
//! fields' lines change, comments stay. A file whose item takes other maps
//! too (`maps = "all"`) is `shared`: an edit there changes their recipe.
use std::path::{Path, PathBuf};

use content::package::{Kind, MANIFEST_FILE, Manifest, Maps};
use level_packs::lightmap_recipe::{self as recipe, Recipe, RecipeDoc};
use serde_json::{Value, json};

/// The fields the editor shows, in its order.
pub const FIELDS: [&str; 4] = ["sun_radius_deg", "shade_density", "sky_gain", "fill"];
/// The shade densities a recipe takes (`RecipeDoc::check`).
pub const SHADE_DENSITIES: [u8; 4] = [1, 2, 4, 8];

/// The editable fields' values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecipeValues {
    pub sun_radius_deg: f32,
    pub shade_density: u8,
    pub sky_gain: f32,
    pub fill: f32,
}

impl RecipeValues {
    pub fn of(r: &Recipe) -> Self {
        Self { sun_radius_deg: r.sun_radius_deg, shade_density: r.shade_density, sky_gain: r.sky_gain, fill: r.fill }
    }

    pub fn json(&self) -> Value {
        json!({"sun_radius_deg": self.sun_radius_deg, "shade_density": self.shade_density,
               "sky_gain": self.sky_gain, "fill": self.fill})
    }

    /// `self` with the fields `v` names; an unknown field or a value of
    /// the wrong kind says which.
    pub fn with_json(mut self, v: &Value) -> Result<Self, String> {
        let o = v.as_object().ok_or("values is an object of fields")?;
        for (k, x) in o {
            let n = x.as_f64().ok_or_else(|| format!("{k} is a number"))?;
            match k.as_str() {
                "sun_radius_deg" => self.sun_radius_deg = n as f32,
                "sky_gain" => self.sky_gain = n as f32,
                "fill" => self.fill = n as f32,
                "shade_density" => {
                    self.shade_density = u8::try_from(x.as_u64().ok_or("shade_density is 1, 2, 4 or 8")?)
                        .map_err(|_| "shade_density is 1, 2, 4 or 8")?;
                }
                _ => return Err(format!("unknown field {k} (it takes {})", FIELDS.join(", "))),
            }
        }
        Ok(self)
    }

    /// Each field whose value differs from `other`'s, as the line's text.
    fn changed_from(&self, other: &RecipeValues) -> Vec<(&'static str, String)> {
        let mut out = Vec::new();
        if self.sun_radius_deg != other.sun_radius_deg {
            out.push(("sun_radius_deg", number(self.sun_radius_deg)));
        }
        if self.shade_density != other.shade_density {
            out.push(("shade_density", self.shade_density.to_string()));
        }
        if self.sky_gain != other.sky_gain {
            out.push(("sky_gain", number(self.sky_gain)));
        }
        if self.fill != other.fill {
            out.push(("fill", number(self.fill)));
        }
        out
    }
}

/// A float as a recipe line writes it: three decimals at most, always a
/// decimal point (`2.0`, `0.27`).
fn number(v: f32) -> String {
    format!("{:?}", (v * 1000.0).round() / 1000.0)
}

/// One map's recipe as read: the resolved recipe and the file a save writes.
#[derive(Clone, Debug, PartialEq)]
pub struct RecipeFile {
    /// The map's bare name.
    pub map: String,
    /// The file a save writes, and its package's id.
    pub path: PathBuf,
    pub package: String,
    /// Its item takes other maps too: a save changes their recipe.
    pub shared: bool,
    /// Every field resolved over the stack (`lightmap_recipe::resolve`).
    pub resolved: Recipe,
    /// `<package>:<source>` of each item laid over the defaults.
    pub from: Vec<String>,
    /// The file's text as read: a save refuses when it changed since.
    pub text: String,
}

impl RecipeFile {
    pub fn values(&self) -> RecipeValues {
        RecipeValues::of(&self.resolved)
    }
}

/// Where a map's recipe is read from and written to. The lens, the API
/// and the tests go through this alone.
pub trait RecipeStore: Send + Sync {
    /// `map`'s recipe and the file a save writes; `data` is the data root.
    fn read(&self, map: &str, data: &Path) -> Result<RecipeFile, String>;
    /// Writes the fields of `values` that differ from `file`'s; false when
    /// none did. Refused when the file changed since `file` was read, or
    /// when a value is out of the recipe's range.
    fn write(&self, file: &RecipeFile, values: &RecipeValues) -> Result<bool, String>;
    /// The checkout whose recipe the bake reads (its built-in layer), when
    /// the store has one: the native worlds take their bakes' state hash
    /// over it (`Session::bake_roots`).
    fn checkout(&self) -> Option<PathBuf> {
        None
    }
}

/// The recipe in the checkout's `content/lighting` and the packages under
/// the data root, as the bake reads it.
#[derive(Clone, Debug, Default)]
pub struct PackageStore {
    /// The checkout; `None`: the first folder above Studio's working
    /// directory that holds `content/lighting/package.toml`.
    pub checkout: Option<PathBuf>,
}

impl PackageStore {
    fn checkout(&self) -> Result<PathBuf, String> {
        if let Some(c) = &self.checkout {
            return Ok(c.clone());
        }
        let here = std::env::current_dir().map_err(|e| e.to_string())?;
        let found = here
            .ancestors()
            .find(|d| d.join(recipe::BUILT_IN).join(MANIFEST_FILE).is_file())
            .map(Path::to_owned)
            .ok_or_else(|| format!("no checkout above {} holds {}", here.display(), recipe::BUILT_IN))?;
        // A test never writes the checkout's recipe: it gets a copy.
        #[cfg(test)]
        let found = test_checkout(&found)?;
        Ok(found)
    }
}

/// A copy of the checkout's `content/lighting` for this test process.
#[cfg(test)]
fn test_checkout(real: &Path) -> Result<PathBuf, String> {
    let to = std::env::temp_dir().join(format!("studio-recipe-checkout-{}", std::process::id()));
    let src = real.join(recipe::BUILT_IN);
    let dst = to.join(recipe::BUILT_IN);
    if !dst.join(MANIFEST_FILE).is_file() {
        copy_dir(&src, &dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    }
    Ok(to)
}

#[cfg(test)]
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()))?;
        } else {
            std::fs::copy(&path, to.join(entry.file_name()))?;
        }
    }
    Ok(())
}

impl RecipeStore for PackageStore {
    fn checkout(&self) -> Option<PathBuf> {
        PackageStore::checkout(self).ok()
    }

    fn read(&self, map: &str, data: &Path) -> Result<RecipeFile, String> {
        let map = recipe::bare_map(map);
        let stack = recipe::stack(&self.checkout()?, data);
        let resolved = recipe::resolve(&stack, &map);
        if let Some(problem) = resolved.problems.first() {
            return Err(format!("the recipe does not read: {problem}"));
        }
        // The last item that takes the map: its fields win.
        let mut last = None;
        for dir in &stack {
            let Ok(text) = std::fs::read_to_string(dir.join(MANIFEST_FILE)) else { continue };
            let Ok(manifest) = Manifest::from_toml(&text) else { continue };
            for item in &manifest.items {
                if item.kind != Kind::Lightmap || !item.maps.takes(&map) {
                    continue;
                }
                let Some(source) = item.source.as_deref() else { continue };
                let shared = match &item.maps {
                    Maps::Names(names) => names.iter().any(|n| recipe::bare_map(n) != map),
                    Maps::Scope(_) => true,
                };
                last = Some((dir.join(source), manifest.package.id.clone(), shared));
            }
        }
        let (path, package, shared) = last.ok_or_else(|| format!("no lightmap item takes {map}"))?;
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(RecipeFile { map, path, package, shared, resolved: resolved.recipe, from: resolved.from, text })
    }

    fn write(&self, file: &RecipeFile, values: &RecipeValues) -> Result<bool, String> {
        let changes = values.changed_from(&file.values());
        if changes.is_empty() {
            return Ok(false);
        }
        let now = std::fs::read_to_string(&file.path).map_err(|e| format!("{}: {e}", file.path.display()))?;
        if now != file.text {
            return Err(format!("{} changed since it was read: read it again", file.path.display()));
        }
        let mut text = now;
        for (field, value) in &changes {
            text = set_line(&text, field, value);
        }
        RecipeDoc::parse(&text).map_err(|e| format!("not written: {e}"))?;
        let staged = file.path.with_extension("yaml.saving");
        std::fs::write(&staged, &text).map_err(|e| format!("{}: {e}", staged.display()))?;
        std::fs::rename(&staged, &file.path).map_err(|e| format!("{}: {e}", file.path.display()))?;
        Ok(true)
    }
}

/// `text` with the top-level `field:` line set to `value`, its trailing
/// comment kept; appended when the file has no such line.
pub fn set_line(text: &str, field: &str, value: &str) -> String {
    let mut found = false;
    let mut out: Vec<String> = text
        .lines()
        .map(|line| {
            let is_field = line
                .strip_prefix(field)
                .is_some_and(|rest| rest.trim_start().starts_with(':'));
            if found || !is_field {
                return line.to_owned();
            }
            found = true;
            let comment = line.find(" #").map(|at| &line[at..]).unwrap_or("");
            format!("{field}: {value}{comment}")
        })
        .collect();
    if !found {
        out.push(format!("{field}: {value}"));
    }
    let mut joined = out.join("\n");
    joined.push('\n');
    joined
}

/// The lens's editor over one map's recipe: what was read and the values
/// as edited.
#[derive(Clone, Debug, PartialEq)]
pub struct RecipeEdit {
    pub file: RecipeFile,
    pub values: RecipeValues,
}

impl RecipeEdit {
    pub fn new(file: RecipeFile) -> Self {
        let values = file.values();
        Self { file, values }
    }

    /// Edited and not yet saved.
    pub fn dirty(&self) -> bool {
        self.values != self.file.values()
    }

    pub fn json(&self, rebake_needed: bool) -> Value {
        json!({
            "map": self.file.map,
            "file": self.file.path,
            "package": self.file.package,
            "shared": self.file.shared,
            "from": self.file.from,
            "values": self.file.values().json(),
            "recipe": serde_json::to_value(self.file.resolved).ok(),
            "rebake_needed": rebake_needed,
        })
    }
}
