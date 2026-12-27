//! The sounds a take brings (`crate::take`,
//! docs/tools/workspace/tag-workspace.md, "Sounds of a take"). A `snd!` is
//! 20 bytes of indices into its map's sound gestalt, so each one that comes
//! takes its rows with it into the gestalt of the map being built:
//!
//! | The sound | Its rows and samples are read from |
//! |---|---|
//! | a converted game's | the payload its stored tag carries (`tag_writers::sounds::payload`) |
//! | Halo 2's | the gestalt of a map that has it ([`Homes`]) |
//!
//! What has neither is named before anything is written ([`Homes::of`],
//! `crate::reach`), and the take is refused.
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use map::FourCC;
use map::build::{Block, TagSet};
use tag_repo_build::build::SoundAnswer;
use tag_writers::sounds::convert::snd;
use tag_writers::sounds::gestalt::{DEFAULT_NAME, SoundGestalt, UGH};
use tag_writers::sounds::payload::SamplePool;
use tag_writers::sounds::repo::RepoSounds;
use tags::repo::{Error, LooseTag, RawRes, TagKey, TagRepo, TagSource};

pub(crate) const SND: FourCC = FourCC(*b"snd!");

/// The map a Halo 2 sound's rows are read from, and its gestalt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Home {
    pub map: String,
    pub ugh: TagKey,
}

/// The sounds each map of a tag tree lists, for the maps with a gestalt.
pub(crate) struct Homes(Vec<(Home, HashSet<(TagKey, Option<String>)>)>);

impl Homes {
    /// Every map of `tree`.
    pub fn read(tree: &Path) -> Result<Self, String> {
        let repo = TagRepo::open(tree).map_err(|e| e.to_string())?;
        let maps = repo.maps().map_err(|e| format!("the maps of the tag tree: {e}"))?;
        let mut homes = Vec::new();
        for map in maps {
            homes.extend(Self::list(&repo, &map)?);
        }
        Ok(Self(homes))
    }

    /// The one map `map`.
    pub fn of_map(tree: &Path, map: &str) -> Result<Self, String> {
        let repo = TagRepo::open(tree).map_err(|e| e.to_string())?;
        Ok(Self(Self::list(&repo, map)?.into_iter().collect()))
    }

    fn list(repo: &TagRepo, map: &str) -> Result<Option<(Home, HashSet<(TagKey, Option<String>)>)>, String> {
        let manifest = repo.manifest(map).map_err(|e| e.to_string())?;
        let Some(ugh) = manifest.tags.iter().map(|(k, _)| k).find(|k| k.group == UGH).cloned() else {
            return Ok(None);
        };
        let sounds = manifest.tags.into_iter().filter(|(k, _)| k.group == SND).collect();
        Ok(Some((Home { map: map.to_owned(), ugh }, sounds)))
    }

    /// The first map that has `key`, at whatever copy it reads.
    pub fn any(&self, key: &TagKey) -> Option<&Home> {
        self.0.iter().find(|(_, sounds)| sounds.iter().any(|(k, _)| k == key)).map(|(home, _)| home)
    }

    /// The first map that has `key` at the copy `copy` (`None`: the main
    /// file). A sound's indices are one map's, so another copy will not do.
    pub fn of(&self, key: &TagKey, copy: Option<&str>) -> Option<&Home> {
        let asked = (key.clone(), copy.map(str::to_owned));
        self.0.iter().find(|(_, sounds)| sounds.contains(&asked)).map(|(home, _)| home)
    }
}

/// Places a take's sounds in the map being built. [`Self::finish`] writes
/// the gestalt once they are in.
pub(crate) struct TakeSounds<'t> {
    tree: &'t Path,
    /// Where each Halo 2 sound of the closure is read from.
    homes: BTreeMap<TagKey, Home>,
    repos: BTreeMap<String, TagRepo>,
    samples: SamplePool,
    /// The map's gestalt with converted sounds added, not yet written.
    converted: Option<SoundGestalt>,
    /// The map's gestalt with Halo 2 sounds added, not yet written. Only
    /// one of the two holds anything: each writes before the other reads.
    halo2: RepoSounds,
    /// Sounds placed.
    pub placed: usize,
}

impl<'t> TakeSounds<'t> {
    pub fn new(tree: &'t Path, homes: BTreeMap<TagKey, Home>) -> Self {
        Self {
            tree,
            homes,
            repos: BTreeMap::new(),
            samples: SamplePool::default(),
            converted: None,
            halo2: RepoSounds::default(),
            placed: 0,
        }
    }

    pub fn finish(mut self, set: &mut TagSet) -> Result<(), String> {
        self.write_converted(set)
            .and_then(|()| self.write_halo2(set))
            .map_err(|e| format!("the sound gestalt: {e}"))
    }

    fn write_converted(&mut self, set: &mut TagSet) -> tag_writers::sounds::Result<()> {
        if let Some(gestalt) = self.converted.take() {
            gestalt.install(set, DEFAULT_NAME)?;
        }
        Ok(())
    }

    fn write_halo2(&mut self, set: &mut TagSet) -> tag_writers::sounds::Result<()> {
        std::mem::take(&mut self.halo2).finish(set)
    }

    fn place_converted(&mut self, set: &mut TagSet, src: &mut dyn TagSource, tag: &LooseTag, payload: &RawRes) -> tags::repo::Result<Vec<u8>> {
        let invalid = |e: tag_writers::sounds::Error| Error::Invalid(format!("{}: {e}", tag.key));
        let bytes = src.raw(payload)?;
        self.write_halo2(set).map_err(invalid)?;
        let mut gestalt = match self.converted.take() {
            Some(gestalt) => gestalt,
            None => SoundGestalt::from_set(set).map_err(invalid)?,
        };
        let root = tag.tree().and_then(|t| t.nodes.first()).map(|n| n.bytes.clone()).unwrap_or_default();
        let mut header = Block::new(root);
        self.samples.place(&bytes, &mut gestalt, set, &mut header).map_err(invalid)?;
        self.converted = Some(gestalt);
        header.bytes.truncate(snd::LEN);
        Ok(header.bytes)
    }

    fn place_halo2(&mut self, set: &mut TagSet, tag: &LooseTag) -> tags::repo::Result<Vec<u8>> {
        let invalid = |e: tag_writers::sounds::Error| Error::Invalid(format!("{}: {e}", tag.key));
        let Some(home) = self.homes.get(&tag.key).cloned() else {
            return Err(Error::Invalid(format!("{}: no map with a sound gestalt has it", tag.key)));
        };
        self.write_converted(set).map_err(invalid)?;
        if !self.repos.contains_key(&home.map) {
            self.repos.insert(home.map.clone(), TagRepo::for_map(self.tree, &home.map)?);
        }
        let repo = self.repos.get_mut(&home.map).expect("opened above");
        self.halo2.from_donor(&home.map, home.ugh);
        self.halo2.place(set, repo, tag)
    }
}

impl SoundAnswer for TakeSounds<'_> {
    fn place(&mut self, set: &mut TagSet, src: &mut dyn TagSource, tag: &LooseTag) -> tags::repo::Result<Vec<u8>> {
        let header = match level_store::payload_of(tag) {
            Some(payload) => self.place_converted(set, src, tag, payload)?,
            None => self.place_halo2(set, tag)?,
        };
        self.placed += 1;
        Ok(header)
    }
}
