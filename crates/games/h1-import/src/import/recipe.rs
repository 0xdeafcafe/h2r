//! What each level is made from, gathered before it is converted
//! (docs/games/h1/asset-store.md, "What makes a level unchanged").
//!
//! | Part | Levels | Hashed |
//! |---|---|---|
//! | the asset, the object and the level converter | all | each one's version in [`super::converter_version`] |
//! | its map | all | the kind of source and the file's SHA-256 |
//! | its name and text in Halo 1's menu | all | the menu card |
//! | Halo 2's tags | all | `extract.toml`, the mode's tag list, and the length and time of each file the list names |
//! | the Halo 1 disc's program | disc, Halo PC | its `default.xbe`: the bump palette, and the campaign's script tables |
//! | the Halo 2 disc's program | campaign | its `default.xbe`: the script tables |
//! | the disc's campaign maps | multiplayer | each one's SHA-256: the shared Elite comes from the first that has it |
//! | the maps beside it | Halo PC, community | each folder's `bitmaps`, `sounds`, `loc` and `ui` maps: length and time |
//! | the disc's menu map | Halo PC, community | its SHA-256: it stands in for missing text |
//! | the disc's tags | Halo PC, community | [`h1_store::Store::disc_state`]: the disc wins a key both have |
//!
//! Each is read once a run. One that does not read leaves the level with no
//! recipe, so it is converted and not recorded as made.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use h1_map::disc::CAMPAIGN_LEVELS;
use h1_store::{LevelKind, Recipe, Source, SourceKind, Store};
use sha2::{Digest, Sha256};
use tags::repo::TagRepo;

use super::DiscIndex;
use crate::disc::DiscRef;

/// The part for what the disc's tags say.
pub(super) const DISC_TAGS: &str = "the Halo 1 disc's tags";

type Hash = [u8; 32];
/// A part read once: its hash, or why it did not read.
type Once = Option<std::result::Result<Hash, String>>;

/// What the levels of a run share, each hashed the first time a level needs
/// it.
pub(super) struct Ingredients<'a> {
    root: &'a Path,
    disc: Option<&'a DiscIndex>,
    halo2: &'a DiscRef,
    ce_dirs: &'a [PathBuf],
    templates: HashMap<LevelKind, std::result::Result<Hash, String>>,
    program: Once,
    halo2_program: Once,
    campaign: Once,
    menu_map: Once,
    beside: Once,
    disc_tags: HashMap<LevelKind, Hash>,
}

fn once(kept: &mut Once, read: impl FnOnce() -> Result<Hash>) -> Result<Hash> {
    kept.get_or_insert_with(|| read().map_err(|e| format!("{e:#}"))).clone().map_err(|e| anyhow!(e))
}

impl<'a> Ingredients<'a> {
    pub(super) fn new(root: &'a Path, disc: Option<&'a DiscIndex>, halo2: &'a DiscRef, ce_dirs: &'a [PathBuf]) -> Self {
        Self {
            root,
            disc,
            halo2,
            ce_dirs,
            templates: HashMap::new(),
            program: None,
            halo2_program: None,
            campaign: None,
            menu_map: None,
            beside: None,
            disc_tags: HashMap::new(),
        }
    }

    /// A disc level was converted, so what the disc's tags say is read again.
    pub(super) fn converted(&mut self, kind: SourceKind) {
        if kind == SourceKind::Disc {
            self.disc_tags.clear();
        }
    }

    /// What `s` is made from, its map's file hashing to `sha`.
    pub(super) fn recipe(
        &mut self,
        s: &Source,
        sha: &Hash,
        card: Option<&h1_convert::ui::Card>,
        store: &Store,
    ) -> Result<Recipe> {
        let menu = card.map_or_else(|| "none".to_owned(), |c| format!("{:?}", (&c.name, &c.description)));
        let mut map = s.kind.as_str().as_bytes().to_vec();
        map.extend_from_slice(sha);
        let mut recipe = Recipe::new()
            .with_converters(&super::converter_version())
            .with("its map", &map)
            .with("its name and text in Halo 1's menu", menu.as_bytes())
            .with("Halo 2's tags", &self.templates(s.level)?);
        if s.kind != SourceKind::CustomEdition {
            recipe = recipe.with("the Halo 1 disc's program", &self.program()?);
        }
        recipe = match s.level {
            LevelKind::Campaign => recipe.with("the Halo 2 disc's program", &self.halo2_program()?),
            LevelKind::Multiplayer => recipe.with("the Halo 1 disc's campaign maps", &self.campaign()?),
        };
        if s.kind.is_pc_file() {
            let tags = *self.disc_tags.entry(s.level).or_insert_with(|| store.disc_state(s.level));
            recipe = recipe
                .with("the maps beside it", &self.beside()?)
                .with("the Halo 1 disc's menu map", &self.menu_map()?)
                .with(DISC_TAGS, &tags);
        }
        Ok(recipe)
    }

    fn templates(&mut self, level: LevelKind) -> Result<Hash> {
        let root = self.root;
        self.templates
            .entry(level)
            .or_insert_with(|| halo2_tags(root, level).map_err(|e| format!("{e:#}")))
            .clone()
            .map_err(|e| anyhow!(e))
    }

    fn program(&mut self) -> Result<Hash> {
        let disc = self.disc;
        once(&mut self.program, || disc.map_or(Ok(none()), |d| program(&d.src)))
    }

    fn halo2_program(&mut self) -> Result<Hash> {
        let halo2 = self.halo2;
        once(&mut self.halo2_program, || program(halo2))
    }

    fn campaign(&mut self) -> Result<Hash> {
        let disc = self.disc;
        once(&mut self.campaign, || disc.map_or(Ok(none()), |d| maps(d, &CAMPAIGN_LEVELS)))
    }

    fn menu_map(&mut self) -> Result<Hash> {
        let disc = self.disc;
        once(&mut self.menu_map, || disc.map_or(Ok(none()), |d| maps(d, &["ui"])))
    }

    fn beside(&mut self) -> Result<Hash> {
        let dirs = self.ce_dirs;
        once(&mut self.beside, || {
            let mut h = Sha256::new();
            for dir in dirs {
                h.update(b"folder\0");
                for name in h1_store::sources::CE_RESOURCE_MAPS.iter().chain(&["ui"]) {
                    stat(&mut h, name, &dir.join(format!("{name}.map")))?;
                }
            }
            Ok(h.finalize().into())
        })
    }
}

/// The part of a level with no disc to read it from.
fn none() -> Hash {
    [0; 32]
}

/// The Halo 2 tags a level of `level`'s kind is built with.
fn halo2_tags(root: &Path, level: LevelKind) -> Result<Hash> {
    let kind = match level {
        LevelKind::Campaign => map::CacheType::Campaign,
        LevelKind::Multiplayer => map::CacheType::Multiplayer,
    };
    let extract = root.join("extract.toml");
    let mut h = Sha256::new();
    h.update(hostfs::read(&extract).with_context(|| extract.display().to_string())?);
    let repo = TagRepo::open(root)?;
    let list = repo.gameplay_manifest(kind)?;
    h.update(list.to_text().as_bytes());
    for (k, variant) in &list.tags {
        stat(&mut h, &k.to_string(), &repo.path_of(k, variant.as_deref()))?;
    }
    Ok(h.finalize().into())
}

/// Adds `path`'s length and time under `name`; a file that is not there is
/// its own state.
fn stat(h: &mut Sha256, name: &str, path: &Path) -> Result<()> {
    h.update(name.as_bytes());
    let meta = match hostfs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            h.update(b"\0none\0");
            return Ok(());
        }
        Err(e) => return Err(e).with_context(|| path.display().to_string()),
    };
    let time = meta.modified().with_context(|| path.display().to_string())?;
    let since = time.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    h.update(b"\0file\0");
    h.update(meta.len().to_le_bytes());
    h.update(since.as_nanos().to_le_bytes());
    Ok(())
}

fn program(disc: &DiscRef) -> Result<Hash> {
    let mut iso = disc.open()?;
    let e = iso.find("default.xbe").with_context(|| format!("no default.xbe on {}", disc.label()))?;
    Ok(Sha256::digest(iso.read(&e)?).into())
}

/// The maps `names` of the disc, as the file each is.
fn maps(d: &DiscIndex, names: &[&str]) -> Result<Hash> {
    let mut iso = d.src.open()?;
    let mut h = Sha256::new();
    for name in names {
        h.update(name.as_bytes());
        match d.disc.map(name) {
            Some(e) => h.update(Sha256::digest(iso.read(e)?)),
            None => h.update(none()),
        }
    }
    Ok(h.finalize().into())
}

#[cfg(test)]
#[path = "recipe_tests.rs"]
mod tests;
