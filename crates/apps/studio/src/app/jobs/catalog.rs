//! The forms and job.start share this catalogue. Each child argument is a
//! separate OS argument. Studio operations use the same method as the editor.
use serde_json::{Value, json};
use studio_proto::method as m;

#[derive(Clone, Copy)]
pub struct Param {
    pub name: &'static str,
    pub hint: &'static str,
    pub required: bool,
    flag: Option<&'static str>,
    /// A flag with no value: `"true"` passes it, `"false"` leaves it out.
    pub(crate) switch: bool,
}

const fn arg(name: &'static str, hint: &'static str) -> Param {
    Param {
        name,
        hint,
        required: true,
        flag: None,
        switch: false,
    }
}

const fn optional(name: &'static str, hint: &'static str) -> Param {
    Param {
        required: false,
        ..arg(name, hint)
    }
}

const fn flag(flag: &'static str, field: Param) -> Param {
    Param {
        flag: Some(flag),
        ..field
    }
}

/// A flag with no value, passed when its field is `"true"`.
const fn switch(flag: &'static str, field: Param) -> Param {
    Param {
        flag: Some(flag),
        switch: true,
        ..field
    }
}

pub struct JobSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub params: &'static [Param],
    pub(super) action: Action,
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Child(&'static [&'static str]),
    Studio(&'static str),
    Model,
    /// `h2 ark`'s installer over one disc folder source, in Studio
    /// (`jobs::install`).
    Install,
}

use Action::{Child, Install, Studio};

const fn job(
    key: &'static str,
    label: &'static str,
    action: Action,
    params: &'static [Param],
) -> JobSpec {
    JobSpec {
        key,
        label,
        params,
        action,
    }
}

const TAG: Param = arg("tag", "Tag path");
const PACKAGE: Param = arg("package", "Local package ID");
const FILE: Param = arg("file", "Source file");
const MAP: Param = arg("map", "Map name or file");
const DISC: Param = flag("--disc", optional("disc", "Disc image"));
const OUT_MAP: Param = flag("--out", arg("out", "Output .map file"));
const OUT_DIR: Param = flag("--out", arg("out", "Output directory"));

pub const CATALOG: &[JobSpec] = &[
    job(
        "build-level",
        "Build level",
        Child(&["tags", "build"]),
        &[
            arg("repo", "Tags tree directory"),
            arg("scenario", "Scenario tag path"),
            OUT_MAP,
            flag("--map", optional("map", "Map name")),
        ],
    ),
    job(
        "build-project",
        "Build project",
        Child(&["tags", "project", "build"]),
        &[arg("project", "Project or package/level")],
    ),
    job(
        "import-bitmap",
        "Import bitmap",
        Studio(m::IMPORT_BITMAP),
        &[FILE, PACKAGE, TAG],
    ),
    job(
        "import-model",
        "Import model",
        Studio(m::IMPORT_MODEL),
        &[FILE, PACKAGE, TAG],
    ),
    job(
        "collision-from-render",
        "Collision from render",
        Studio(m::MODEL_COLLISION_FROM_RENDER),
        &[
            arg("render", "Open render section"),
            optional("target", "Collision BSP target"),
        ],
    ),
    job(
        "open-geometry",
        "Open level geometry",
        Studio(m::GEOMETRY_OPEN),
        &[arg("target", "Geometry target in the open scenario")],
    ),
    job(
        "split-lighting",
        "Split lightmap",
        Child(&["lighting", "split"]),
        &[
            MAP,
            flag("--bsp", optional("bsp", "BSP index")),
            flag("--light", optional("light", "Lamp ID")),
            OUT_DIR,
            DISC,
        ],
    ),
    job(
        "import-sound",
        "Import sound",
        Studio(m::IMPORT_SOUND),
        &[FILE, PACKAGE, TAG, optional("class", "Sound class")],
    ),
    job(
        "read-strings",
        "Read strings",
        Child(&["strings"]),
        &[
            MAP,
            flag("--lang", optional("lang", "Language")),
            flag("--tag", optional("tag", "Tag name")),
            DISC,
        ],
    ),
    job(
        "extract-disc",
        "Extract disc",
        Child(&["tags", "extract"]),
        &[
            arg("disc", "Disc image"),
            OUT_DIR,
            flag("--maps", optional("maps", "Comma-separated maps")),
        ],
    ),
    job(
        "import-tags",
        "Import tags",
        Child(&["tags", "import"]),
        &[
            FILE,
            flag("--into", arg("into", "Package or tags tree")),
            flag("--tag", optional("tag", "Tag path")),
        ],
    ),
    job(
        "check-package",
        "Check package",
        Studio(m::PACKAGE_CHECK),
        &[optional("id", "Package ID (defaults to edit target)")],
    ),
    job(
        "check-level",
        "Check level",
        Studio(m::CHECK_RUN),
        &[optional("what", "Check area"), optional("target", "Target")],
    ),
    job(
        "convert-halo1",
        "Convert Halo 1 level",
        Child(&["h1", "convert"]),
        &[
            arg("source", "Halo 1 map or ISO"),
            optional("map", "Map in the ISO"),
            OUT_DIR,
            flag("--base", optional("base", "Halo 2 base map")),
        ],
    ),
    job(
        "build-package",
        "Build package",
        Child(&["package", "build"]),
        &[
            arg("package", "Package directory"),
            flag("--base", arg("base", "Base map")),
            flag("-o", arg("out", "Output .map file")),
        ],
    ),
    job(
        "build-image",
        "Build game image",
        Child(&["build", "--tier", "fast"]),
        &[arg("source", "Disc image or default.xbe")],
    ),
    // The Light tool's Bake (`lighting.bake`, docs/apps/studio/light-lens.md,
    // "Bake"); `start_job` adds the data root.
    job(
        BAKE_LIGHTMAPS,
        "Bake lightmaps",
        Child(&["lighting", "lightmaps"]),
        &[
            MAP,
            flag("--bsp", optional("bsp", "BSP index")),
            switch("--all", optional("all", "true: every BSP")),
            flag("--tier", optional("tier", "draft, standard or final")),
            flag("--pages", optional("pages", "lightmap pages of the BSP, comma separated")),
            flag("--gpu-share", optional("gpu_share", "full or low: low runs niced, beside the editor")),
            flag("--memory", optional("memory", "low, balanced or high")),
            switch("--resume", optional("resume", "true: also keep a bundle of the same tier")),
        ],
    ),
    job(
        INSTALL_CONTENT,
        "Install content",
        Install,
        &[
            arg("source", "Source id or kind (content.sources)"),
            optional("force", "true: convert every unit again, though up to date"),
            optional("levels", "Only these levels of a Halo or Halo 3 source, by map name, comma separated"),
        ],
    ),
    job("asset-model", "Build it with AI", Action::Model, &[arg("asset", "Asset name"), optional("package", "Local package ID"), optional("source", "codex, claude or recipe"), optional("recipe", "Local YAML recipe file")]),
    job("h2-help", "h2 command help", Child(&["--help"]), &[]),
];

/// The catalogue key of a disc folder source's install (Home's Install).
pub const INSTALL_CONTENT: &str = "install-content";

/// The catalogue key of `h2 lighting lightmaps`.
pub const BAKE_LIGHTMAPS: &str = "bake-lightmaps";

impl JobSpec {
    pub(super) fn validate(&self, params: &Value) -> Result<(), String> {
        let fields = params.as_object().ok_or("job params must be an object")?;
        for name in fields.keys() {
            if !self.params.iter().any(|p| p.name == name) {
                return Err(format!("{}: unknown parameter {name}", self.key));
            }
        }
        for p in self.params {
            match fields.get(p.name) {
                Some(Value::String(s)) if p.switch && s != "true" && s != "false" => {
                    return Err(format!("{}: {} is \"true\" or \"false\"", self.key, p.name));
                }
                Some(Value::String(s)) if !s.trim().is_empty() && !s.contains('\0') => {}
                None if !p.required => {}
                _ => return Err(format!("{}: {} needs a non-empty string", self.key, p.name)),
            }
        }
        Ok(())
    }

    pub(super) fn words(&self, prefix: &[&str], params: &Value) -> Vec<String> {
        let mut words: Vec<String> = prefix.iter().map(|word| word.to_string()).collect();
        for p in self.params {
            if let Some(value) = params[p.name].as_str() {
                if p.switch {
                    if value == "true"
                        && let Some(flag) = p.flag
                    {
                        words.push(flag.into());
                    }
                    continue;
                }
                if let Some(flag) = p.flag {
                    words.push(flag.into());
                }
                words.push(value.into());
            }
        }
        words
    }
}

pub fn catalog_json() -> Value {
    Value::Array(CATALOG.iter().map(|s| json!({
        "key": s.key, "label": s.label,
        "params": s.params.iter().map(|p| json!({"name":p.name,"hint":p.hint,"required":p.required})).collect::<Vec<_>>()
    })).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_argv_preserves_paths_and_rejects_unknown_parameters() {
        let spec = CATALOG.iter().find(|s| s.key == "build-package").unwrap();
        let params = json!({"package":"a package","base":"base map","out":"new map"});
        spec.validate(&params).unwrap();
        assert_eq!(
            spec.words(&["package", "build"], &params),
            [
                "package",
                "build",
                "a package",
                "--base",
                "base map",
                "-o",
                "new map"
            ]
        );
        assert!(spec.validate(&json!({"command":"anything"})).is_err());
        assert!(spec.validate(&json!({"package":"x"})).is_err());
    }

    #[test]
    fn a_switch_is_a_bare_flag() {
        let spec = CATALOG.iter().find(|s| s.key == BAKE_LIGHTMAPS).unwrap();
        let all = json!({"map":"ascension","all":"true","tier":"standard"});
        spec.validate(&all).unwrap();
        assert_eq!(
            spec.words(&["lighting", "lightmaps"], &all),
            ["lighting", "lightmaps", "ascension", "--all", "--tier", "standard"]
        );
        let one = json!({"map":"ascension","bsp":"2","all":"false"});
        assert_eq!(
            spec.words(&["lighting", "lightmaps"], &one),
            ["lighting", "lightmaps", "ascension", "--bsp", "2"]
        );
        assert!(spec.validate(&json!({"map":"ascension","all":"yes"})).is_err());
    }
}
