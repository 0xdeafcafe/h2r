//! A level's entry, `<store>/halo1/levels/<stem>.toml`.

use std::collections::BTreeMap;

use map::FourCC;
use serde::{Deserialize, Serialize};
use tags::repo::TagKey;

use crate::key::Game;
use crate::sources::{LevelKind, SourceKind};
use crate::{Error, Result};

/// One level the store holds: what the build on load starts from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelEntry {
    /// The map's stem, lower case.
    pub stem: String,
    /// Campaign or multiplayer.
    pub kind: LevelKind,
    /// The source the level was imported from.
    pub source: SourceKind,
    /// The level's native sandbox (the sandbox table's id).
    pub sandbox: String,
    /// The scenario's key.
    pub scenario: TagKey,
    /// Keys this level reads from a variant file instead of the main file,
    /// with the variant's name.
    pub variants: BTreeMap<TagKey, String>,
}

#[derive(Serialize, Deserialize)]
struct File {
    stem: String,
    kind: LevelKind,
    source: String,
    sandbox: String,
    scenario: String,
    #[serde(default)]
    variants: BTreeMap<String, String>,
}

/// File-name form of a group: its four characters, or eight hex digits.
pub(crate) fn group_text(g: FourCC) -> String {
    if g.0
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || b"!_-+.".contains(b))
    {
        String::from_utf8_lossy(&g.0).into_owned()
    } else {
        format!("{:08x}", g.as_u32())
    }
}

pub(crate) fn parse_group(s: &str) -> Option<FourCC> {
    match s.len() {
        4 if s.is_ascii() => Some(FourCC(s.as_bytes().try_into().ok()?)),
        8 => u32::from_str_radix(s, 16).ok().map(FourCC::from_u32),
        _ => None,
    }
}

pub(crate) fn key_text(k: &TagKey) -> String {
    format!("{}:{}", group_text(k.group), k.path)
}

pub(crate) fn parse_key(s: &str) -> Option<TagKey> {
    let (g, p) = s.split_once(':')?;
    Some(TagKey::new(parse_group(g)?, p))
}

impl LevelEntry {
    /// The entry of level `stem` in the store at `root`, read with nothing
    /// opened or created; `None` when the store has no such level.
    pub fn read(root: &std::path::Path, stem: &str) -> Result<Option<Self>> {
        Self::read_in(Game::Halo1, root, stem)
    }

    /// [`LevelEntry::read`] of `game`'s store folder.
    pub fn read_in(game: Game, root: &std::path::Path, stem: &str) -> Result<Option<Self>> {
        let file = root.join(game.dir()).join("levels").join(format!("{stem}.toml"));
        match std::fs::read_to_string(&file) {
            Ok(text) => Self::from_toml(&file.display().to_string(), &text).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Error::Corrupt {
                file: file.display().to_string(),
                why: e.to_string(),
            }),
        }
    }

    /// Every level entry of the store at `root` that reads, by stem, with
    /// nothing opened or created: what the game lists as levels. An entry
    /// that does not read is left out.
    pub fn list(root: &std::path::Path) -> Vec<Self> {
        Self::list_in(Game::Halo1, root)
    }

    /// [`LevelEntry::list`] of `game`'s store folder.
    pub fn list_in(game: Game, root: &std::path::Path) -> Vec<Self> {
        let Ok(dir) = std::fs::read_dir(root.join(game.dir()).join("levels")) else {
            return Vec::new();
        };
        let mut out: Vec<Self> = dir
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let stem = name.strip_suffix(".toml")?;
                Self::read_in(game, root, stem).ok().flatten()
            })
            .collect();
        out.sort_by(|a, b| a.stem.cmp(&b.stem));
        out
    }

    pub(crate) fn to_toml(&self) -> String {
        let f = File {
            stem: self.stem.clone(),
            kind: self.kind,
            source: self.source.as_str().into(),
            sandbox: self.sandbox.clone(),
            scenario: key_text(&self.scenario),
            variants: self
                .variants
                .iter()
                .map(|(k, v)| (key_text(k), v.clone()))
                .collect(),
        };
        toml::to_string(&f).expect("a level entry serializes")
    }

    pub(crate) fn from_toml(file: &str, text: &str) -> Result<Self> {
        let corrupt = |why: String| Error::Corrupt {
            file: file.into(),
            why,
        };
        let f: File = toml::from_str(text).map_err(|e| corrupt(e.to_string()))?;
        let scenario = parse_key(&f.scenario)
            .ok_or_else(|| corrupt(format!("bad scenario key {:?}", f.scenario)))?;
        let source = SourceKind::parse(&f.source)
            .ok_or_else(|| corrupt(format!("bad source {:?}", f.source)))?;
        let mut variants = BTreeMap::new();
        for (k, v) in f.variants {
            let key = parse_key(&k).ok_or_else(|| corrupt(format!("bad variant key {k:?}")))?;
            variants.insert(key, v);
        }
        Ok(LevelEntry {
            stem: f.stem,
            kind: f.kind,
            source,
            sandbox: f.sandbox,
            scenario,
            variants,
        })
    }
}
