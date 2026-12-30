//! A shared map's recipe (docs/apps/studio/shared-recipes.md): the player's
//! own documents of a map whose bytes hold what is on their disc. Another
//! player builds the map from theirs.
//!
//! ```text
//! {"build":{...},"discs":{...},...,"parts":[{"bytes":9,"file":"structure.glb",...}]}\n
//! <the bytes of each part, end to end>
//! ```
//!
//! The first line is canonical JSON, so the same content has one spelling
//! and [`MapRecipe::hash`] names it. Nothing here builds anything, and
//! [`MapRecipe::decode`] takes a file from a stranger: only the names below,
//! nothing that leaves the map's folder, nothing with the disc mark in it.

use std::collections::BTreeMap;

use content_hash::Sha256;
use serde::{Deserialize, Serialize};

use crate::level_doc::LevelDoc;
use crate::manifest::is_map_name;
use crate::{canonicalize, disc_mark};

pub const FORMAT: u32 = 1;
/// What a recipe's file name ends in.
pub const EXTENSION: &str = "h2recipe";
/// The most a recipe is, parts and all: the service reads one whole to check it.
pub const MAX_BYTES: usize = 32 << 20;
/// The most characters of a title.
const MAX_TITLE: usize = 64;
/// The most maps of the disc a build reads.
const MAX_DISCS: usize = 64;

/// The documents a recipe may hold.
pub const TEXTS: [&str; 7] = [
    "blockout.yaml",
    crate::fog_doc::MADE_FILE,
    "placed.toml",
    "sky.json",
    "structure.yaml",
    "terrain.json",
    "water.json",
];
/// What the file of a building of the player's ends in.
pub const BUILDING: &str = ".building.yaml";
/// The most documents a recipe holds, buildings and all.
const MAX_TEXTS: usize = 128;
/// The player's own mesh.
pub const MESHES: [&str; 2] = ["structure.glb", "structure.gltf"];
/// The folder of the sky's own pictures and meshes.
const PICTURES: &str = "sky/";

/// Whether a document may have this name: one of [`TEXTS`], or a building.
pub fn is_text(file: &str) -> bool {
    TEXTS.contains(&file) || is_building(file)
}

/// Whether `file` is the name of a building's file
/// (docs/apps/studio/building-tool.md, "In Studio").
pub fn is_building(file: &str) -> bool {
    file.strip_suffix(BUILDING).is_some_and(is_building_name)
}

/// Whether `name` is the plain name a building has: small letters, digits and
/// dashes.
pub fn is_building_name(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    (1..=64).contains(&name.len()) && !name.starts_with('-') && name.chars().all(plain)
}

/// Whether a part may have this name: a mesh, or a picture of the sky.
pub fn is_part(file: &str) -> bool {
    let picture = || {
        let name = file.strip_prefix(PICTURES)?;
        name.strip_suffix(".png").or_else(|| name.strip_suffix(".glb"))
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ');
    MESHES.contains(&file) || picture().is_some_and(|name| (1..=64).contains(&name.len()) && name.chars().all(plain))
}

/// Why something is no recipe this build takes.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct BadRecipe(pub String);

fn bad(why: impl Into<String>) -> BadRecipe {
    BadRecipe(why.into())
}

/// The versions of what builds a map. The same recipe gives the same bytes
/// only with the same ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Builders {
    /// `starter_map::VERSION`.
    pub starter: u32,
    /// `content_kit::stage::version()`.
    pub stage: u32,
}

/// A shared map's recipe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapRecipe {
    pub build: Builders,
    /// The map's name, `maps\<name>.map`.
    pub name: String,
    pub title: String,
    /// `multiplayer` or `campaign`.
    pub kind: String,
    /// The template New map made it from.
    pub template: String,
    /// Every map of the disc the build reads, by name.
    pub discs: BTreeMap<String, Sha256>,
    /// The documents, by file name ([`is_text`]).
    pub texts: BTreeMap<String, String>,
    /// Files that are not text, by name ([`is_part`]).
    pub parts: BTreeMap<String, Vec<u8>>,
    /// What the player changed of the placements: a [`LevelDoc`].
    pub level: Option<String>,
    /// The folder of the tags made for the level
    /// ([`crate::manifest::Package::space`]), which the level's own tag is in.
    pub space: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    format: u32,
    build: Builders,
    name: String,
    title: String,
    kind: String,
    template: String,
    discs: BTreeMap<String, Sha256>,
    texts: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    parts: Vec<Part>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    level: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    space: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    file: String,
    bytes: u64,
    sha256: Sha256,
}

impl MapRecipe {
    /// The recipe's file.
    pub fn encode(&self) -> Result<Vec<u8>, BadRecipe> {
        self.check()?;
        let part = |(file, bytes): (&String, &Vec<u8>)| Part {
            file: file.clone(),
            bytes: bytes.len() as u64,
            sha256: Sha256::of(bytes),
        };
        let header = Header {
            format: FORMAT,
            build: self.build,
            name: self.name.clone(),
            title: self.title.clone(),
            kind: self.kind.clone(),
            template: self.template.clone(),
            discs: self.discs.clone(),
            texts: self.texts.clone(),
            parts: self.parts.iter().map(part).collect(),
            level: self.level.clone(),
            space: self.space.clone(),
        };
        let mut out = line_of(&header)?.into_bytes();
        out.push(b'\n');
        for bytes in self.parts.values() {
            out.extend_from_slice(bytes);
        }
        if out.len() > MAX_BYTES {
            return Err(bad(format!(
                "the recipe is {} MiB, and one is shared up to {} MiB",
                out.len().div_ceil(1 << 20),
                MAX_BYTES >> 20
            )));
        }
        Ok(out)
    }

    /// Reads a recipe's file, wherever it came from.
    pub fn decode(file: &[u8]) -> Result<MapRecipe, BadRecipe> {
        if file.len() > MAX_BYTES {
            return Err(bad(format!("a recipe is up to {} MiB", MAX_BYTES >> 20)));
        }
        let end = file.iter().position(|b| *b == b'\n').ok_or_else(|| bad("it is not a map's recipe"))?;
        let (line, mut rest) = (&file[..end], &file[end + 1..]);
        let line = std::str::from_utf8(line).map_err(|_| bad("it is not a map's recipe"))?;
        let format = serde_json::from_str::<serde_json::Value>(line).ok().and_then(|v| v["format"].as_u64());
        match format {
            Some(n) if n == u64::from(FORMAT) => {}
            Some(n) => return Err(bad(format!("it is a recipe of format {n}, and this build reads {FORMAT}"))),
            None => return Err(bad("it is not a map's recipe")),
        }
        let header: Header = serde_json::from_str(line).map_err(|e| bad(e.to_string()))?;
        if line_of(&header)? != line {
            return Err(bad("it is not written the way a recipe is"));
        }
        let mut parts = BTreeMap::new();
        for part in header.parts {
            let len = usize::try_from(part.bytes).ok().filter(|n| *n <= rest.len());
            let (bytes, after) = rest.split_at(len.ok_or_else(|| bad(format!("{} is cut short", part.file)))?);
            if Sha256::of(bytes) != part.sha256 {
                return Err(bad(format!("{} is not the file the recipe names", part.file)));
            }
            if parts.last_key_value().is_some_and(|(last, _)| *last >= part.file) {
                return Err(bad(format!("{} is out of its order", part.file)));
            }
            parts.insert(part.file, bytes.to_vec());
            rest = after;
        }
        if !rest.is_empty() {
            return Err(bad(format!("{} bytes follow its last part", rest.len())));
        }
        let out = MapRecipe {
            build: header.build,
            name: header.name,
            title: header.title,
            kind: header.kind,
            template: header.template,
            discs: header.discs,
            texts: header.texts,
            parts,
            level: header.level,
            space: header.space,
        };
        out.check()?;
        Ok(out)
    }

    /// The name of a recipe's file: its SHA-256.
    pub fn hash(file: &[u8]) -> Sha256 {
        Sha256::of(file)
    }

    /// The name of the file a package keeps it in.
    pub fn file_name(&self) -> String {
        format!("{}.{EXTENSION}", self.name)
    }

    fn check(&self) -> Result<(), BadRecipe> {
        if let Some(space) = self.space.as_ref().filter(|s| !crate::package::valid_space(s)) {
            return Err(bad(format!("{space:?} is no folder for a level's own tags")));
        }
        if !is_map_name(&self.name) || self.name != self.name.to_ascii_lowercase() {
            return Err(bad(format!("{:?} is not a map's name", self.name)));
        }
        let title = self.title.trim();
        if title.is_empty() || title.chars().count() > MAX_TITLE || title.chars().any(char::is_control) {
            return Err(bad(format!("a title is 1 to {MAX_TITLE} characters on one line")));
        }
        if !matches!(self.kind.as_str(), "multiplayer" | "campaign") {
            return Err(bad(format!("kind {:?} is neither multiplayer nor campaign", self.kind)));
        }
        if !is_map_name(&self.template) {
            return Err(bad(format!("{:?} is not a template's name", self.template)));
        }
        if self.discs.is_empty() || self.discs.len() > MAX_DISCS {
            return Err(bad(format!("it names {} maps of the disc: 1 to {MAX_DISCS}", self.discs.len())));
        }
        if let Some(name) = self.discs.keys().find(|n| !is_map_name(n) || **n != n.to_ascii_lowercase()) {
            return Err(bad(format!("{name:?} is not a map of the disc")));
        }
        if self.texts.len() > MAX_TEXTS {
            return Err(bad(format!("a recipe has up to {MAX_TEXTS} documents, and this one {}", self.texts.len())));
        }
        if let Some(file) = self.texts.keys().find(|f| !is_text(f)) {
            return Err(bad(format!("a recipe has no document called {file:?}")));
        }
        if let Some(file) = self.parts.keys().find(|f| !is_part(f)) {
            return Err(bad(format!("a recipe has no file called {file:?}")));
        }
        let texts = self.texts.iter().map(|(file, text)| (file.as_str(), text.as_bytes()));
        let level = self.level.iter().map(|text| ("the placements", text.as_bytes()));
        let parts = self.parts.iter().map(|(file, bytes)| (file.as_str(), &bytes[..]));
        if let Some((file, _)) = texts.chain(level).chain(parts).find(|(_, bytes)| disc_mark::holds(bytes)) {
            return Err(bad(format!("{file} was made from a disc, so it can't be shared")));
        }
        if let Some(text) = &self.level {
            let doc = LevelDoc::parse(text).map_err(|e| bad(format!("the placements: {e}")))?;
            if !doc.map.eq_ignore_ascii_case(&self.name) {
                return Err(bad(format!("the placements are those of {}", doc.map)));
            }
            // A build of a recipe reads neither.
            for (there, what) in [(doc.scripts.is_some(), "scripts"), (doc.recordings.is_some(), "recordings")] {
                if there {
                    return Err(bad(format!("the level's own {what} are changed, and a shared map can't have that yet")));
                }
            }
        }
        Ok(())
    }
}

fn line_of(header: &Header) -> Result<String, BadRecipe> {
    let value = serde_json::to_value(header).map_err(|e| bad(e.to_string()))?;
    canonicalize(&value).map_err(|e| bad(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipe() -> MapRecipe {
        MapRecipe {
            build: Builders { starter: 12, stage: 3 },
            name: "field".into(),
            title: "Field".into(),
            kind: "multiplayer".into(),
            template: "ground".into(),
            discs: BTreeMap::from([("example".into(), Sha256([1; 32]))]),
            texts: BTreeMap::from([("terrain.json".into(), "{\n\"z\": 1.5}\n".into())]),
            parts: BTreeMap::from([
                ("sky/my clouds.png".into(), b"\x89PNG\nnot one".to_vec()),
                ("sky/my ship.glb".into(), b"glTF\nnot one".to_vec()),
                ("structure.glb".into(), b"glTF\n\n".to_vec()),
            ]),
            level: None,
            space: Some("field-0123abcd".into()),
        }
    }

    #[test]
    fn a_recipe_reads_back_and_has_one_spelling() {
        let r = recipe();
        let file = r.encode().unwrap();
        assert_eq!(MapRecipe::decode(&file).unwrap(), r);
        assert_eq!(file, recipe().encode().unwrap());
        assert_eq!(r.file_name(), "field.h2recipe");
        // The same words spaced otherwise would be another hash.
        let text = String::from_utf8_lossy(&file[..file.iter().position(|b| *b == b'\n').unwrap()]).into_owned();
        let mut spaced = text.replacen("\":", "\": ", 1).into_bytes();
        spaced.extend_from_slice(&file[text.len()..]);
        assert!(MapRecipe::decode(&spaced).unwrap_err().0.contains("not written the way"));
    }

    #[test]
    fn a_changed_or_cut_file_is_no_recipe() {
        let file = recipe().encode().unwrap();
        for wrong in [&b""[..], b"PATCH\n", &file[..file.len() - 1], &[&file[..], b"x"].concat()] {
            assert!(MapRecipe::decode(wrong).is_err());
        }
        let mut changed = file.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(MapRecipe::decode(&changed).unwrap_err().0.contains("structure.glb"));
        let newer = String::from_utf8_lossy(&file).replacen("\"format\":1", "\"format\":2", 1).into_bytes();
        assert!(MapRecipe::decode(&newer).unwrap_err().0.contains("format 2"));
    }

    #[test]
    fn only_the_player_s_own_files_go_in() {
        let mut r = recipe();
        r.texts.insert("delta-stone-1.building.yaml".into(), "format: 1\n".into());
        assert_eq!(MapRecipe::decode(&r.encode().unwrap()).unwrap(), r);
        for file in [
            "field.map",
            "../terrain.json",
            "sky-worn.json",
            "report.json",
            "../hall.building.yaml",
            ".building.yaml",
            "Hall.building.yaml",
        ] {
            let mut r = recipe();
            r.texts.insert(file.into(), String::new());
            assert!(r.encode().is_err(), "{file}");
        }
        for file in ["sky/../../x.png", "sky/../x.glb", "sky/.png", "sky/.glb", "sky/x.gltf", "sky/a/b.png", "structure.bin", "/structure.glb"] {
            let mut r = recipe();
            r.parts.insert(file.into(), Vec::new());
            assert!(r.encode().is_err(), "{file}");
        }
        let mut r = recipe();
        r.parts.insert("structure.glb".into(), disc_mark::seal(b"walls"));
        assert!(r.encode().unwrap_err().0.contains("structure.glb was made from a disc"));
        let mut r = recipe();
        r.name = "../field".into();
        assert!(r.encode().is_err());
    }

    #[test]
    fn its_placements_are_for_its_map() {
        let doc = |map: &str| LevelDoc {
            version: crate::level_doc::VERSION,
            map: map.into(),
            scenario: r"scnr:scenarios\test\field".into(),
            ..LevelDoc::default()
        };
        let mut r = recipe();
        r.level = Some(doc("field").to_toml().unwrap());
        assert_eq!(MapRecipe::decode(&r.encode().unwrap()).unwrap(), r);
        r.level = Some(doc("other").to_toml().unwrap());
        assert!(r.encode().unwrap_err().0.contains("those of other"));
    }

    #[test]
    fn a_level_with_scripts_or_recordings_is_refused_with_why() {
        use crate::level_doc::scripts::{DefineDoc, SCRIPT, ScriptsDoc};
        let mut doc = LevelDoc::blank("field", r"scnr:scenarios\test\field", 0);
        let define = DefineDoc {
            kind: SCRIPT.into(),
            name: "one".into(),
            source: "(script static void one\n  (sleep 1))\n".into(),
            ..DefineDoc::default()
        };
        doc.scripts = Some(ScriptsDoc { defines: vec![define], calls: Vec::new() });
        let mut r = recipe();
        r.level = Some(doc.to_toml().unwrap());
        let why = r.encode().unwrap_err().0;
        assert!(why.contains("the level's own scripts are changed, and a shared map can't have that yet"), "{why}");
    }
}
