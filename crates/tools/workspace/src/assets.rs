//! The asset hashes of a base level: what a mod's `was` and `replaces`
//! name (docs/tools/workspace/asset-store.md, "Mods and packages").
//!
//! An asset hash is `tag_repo_build::normal::hash` over a tag's normal form,
//! read for its map. The form depends on the map (its sound gestalt, its
//! low-detail region, the raw files a padded resource is cut by), so a
//! hash is always taken with the base level's tables. [`OfMap`] gives them
//! to a build ([`crate::build_map_settled`]). The store's catalogue
//! (`<store>/assets.idx`, `tag_repo_build::catalogue`) answers for the base's
//! own tags; a base with no catalogue, and a tag a package wrote
//! ([`Assets::hash_of`]), are read from the map's bytes and given their
//! forms.
use std::collections::BTreeMap;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use content_hash::Sha256;
use map::build::TagSet;
use map::{FourCC, Map, ResourceFile};
use tags::repo::{Origin, TagRepo, TagSource};
use tag_repo_build::extract::{MapSource, SharedFiles};
use tags::repo::{Error, LooseTag, TagKey};
use tag_repo_build::{catalogue, normal};
use tags::schema::Schema;

use crate::base::{Base, BaseReader};
use crate::take;

/// The asset hashes of a base level.
pub trait Assets {
    /// The asset hash of the base's tag `key`: `None` when the base has no
    /// such tag, `Err` saying why it cannot be given its form.
    fn hash(&mut self, key: &TagKey) -> Result<Option<Sha256>, String>;
    /// The asset hash of `tag`, a loose form of what a package wrote, read
    /// for the base level.
    fn hash_of(&mut self, tag: &LooseTag) -> Result<Sha256, String>;
    /// Add `key` to `set`, the map `map`, as the map `from` holds it, with
    /// what it names that the map lacks: a `take` item, a vehicle on the
    /// Halo 2 vehicle `drive`'s physics. `brought` is what the build's
    /// earlier takes brought.
    fn take(&mut self, _set: &mut TagSet, key: &TagKey, from: &str, _drive: Option<&TagKey>, _map: &str, _brought: &mut take::Brought) -> Result<take::Added, take::Why> {
        Err(take::Why::Refused(format!("taking {key} from {from}: this build has no tag tree to read it from")))
    }
    /// The tags of the map `map`, for what is cut out of it: a sky's pieces.
    fn another(&mut self, map: &str) -> Result<Box<dyn TagSource>, String> {
        Err(format!("this build has no tag tree to read {map} from"))
    }
    /// The first available donor key in preference order and the disc map
    /// that has it. Used only when the level itself has none of the keys.
    fn donor_map(&mut self, _keys: &[TagKey]) -> Result<Option<(TagKey, String)>, String> {
        Ok(None)
    }
    /// The bytes `place` (a file the levels share, where in it, and how
    /// many) that `key` names in the map `map`: a level's own copy of a
    /// picture is made from them ([`crate::colours`]).
    fn shared(&mut self, _key: &TagKey, _map: &str, _place: SharedPlace) -> Result<Vec<u8>, String> {
        Err(NO_TREE.into())
    }
}

/// A place in a file the levels share: which, the offset and the length.
pub type SharedPlace = (ResourceFile, u32, u32);

pub(crate) const NO_TREE: &str = "its pixels are in a file the levels share, and this build has no tag tree to read them from";

/// The bytes at `place` as the tag tree at `tree` keeps them.
fn shared(tree: &Path, key: &TagKey, map: &str, (file, offset, len): SharedPlace) -> Result<Vec<u8>, String> {
    let open = TagRepo::for_map(tree, map).or_else(|_| TagRepo::open(tree));
    let mut repo = open.map_err(|e| format!("this machine has no tag tree ({e})"))?;
    let tag = repo.read(key).map_err(|e| e.to_string())?;
    let want = Origin::External { file, offset };
    let raw = tag
        .as_ref()
        .and_then(LooseTag::tree)
        .and_then(|t| t.raws.iter().find(|r| r.origin == want))
        .ok_or("the tag tree has other pixels for it than the map names")?;
    let mut bytes = repo.raw(raw).map_err(|e| format!("reading its pixels: {e}"))?;
    // The tree leaves off what is only padding at the end.
    bytes.resize(len as usize, 0);
    Ok(bytes)
}

/// A tag tree to take other maps' tags from, for a build with no asset
/// hashes: a tag's own hash stands for its asset's, as with no [`Assets`].
pub struct Takes(pub PathBuf);

fn donor_map(tree: &Path, keys: &[TagKey]) -> Result<Option<(TagKey, String)>, String> {
    match hostfs::metadata(tree.join("maps")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("opening the disc tag tree: {e}")),
        Ok(_) => {}
    }
    let repo = TagRepo::open(tree).map_err(|e| format!("opening the disc tag tree: {e}"))?;
    let maps = repo.maps().map_err(|e| format!("listing disc maps: {e}"))?;
    find_donor(keys, maps, |map, candidates| {
        let manifest = repo.manifest(map).map_err(|e| format!("reading disc map {map}: {e}"))?;
        Ok(candidates.iter().enumerate().find_map(|(i, key)| {
            manifest.tags.iter()
                .find(|(held, _)| held.group == key.group && held.path.eq_ignore_ascii_case(&key.path))
                .map(|(held, _)| (i, held.clone()))
        }))
    })
}

/// Search the maps in a fixed order, keeping the first map for each key.
/// A preferred key in a later map takes precedence over another key.
pub(crate) fn find_donor(
    keys: &[TagKey],
    maps: Vec<String>,
    mut first_in: impl FnMut(&str, &[TagKey]) -> Result<Option<(usize, TagKey)>, String>,
) -> Result<Option<(TagKey, String)>, String> {
    let (mut best, mut found) = (keys.len(), None);
    for map in maps {
        if best == 0 {
            break;
        }
        if let Some((i, held)) = first_in(&map, &keys[..best])? {
            best = i;
            found = Some((held, map));
        }
    }
    Ok(found)
}

impl Assets for Takes {
    fn hash(&mut self, _key: &TagKey) -> Result<Option<Sha256>, String> {
        Ok(None)
    }

    fn hash_of(&mut self, _tag: &LooseTag) -> Result<Sha256, String> {
        Err("the build was given no asset hashes".into())
    }

    fn take(&mut self, set: &mut TagSet, key: &TagKey, from: &str, drive: Option<&TagKey>, map: &str, brought: &mut take::Brought) -> Result<take::Added, take::Why> {
        take::add(&self.0, set, key, from, drive, map, brought)
    }

    fn shared(&mut self, key: &TagKey, map: &str, place: SharedPlace) -> Result<Vec<u8>, String> {
        shared(&self.0, key, map, place)
    }

    fn another(&mut self, map: &str) -> Result<Box<dyn TagSource>, String> {
        take::another(&self.0, map)
    }

    fn donor_map(&mut self, keys: &[TagKey]) -> Result<Option<(TagKey, String)>, String> {
        donor_map(&self.0, keys)
    }
}

/// The assets of one map: its catalogue when its store has one, and its
/// bytes.
pub struct OfMap<'a> {
    catalogue: Option<(catalogue::Catalogue, String)>,
    base: Base<'a>,
    /// The tag tree a `take` reads other maps' tags from.
    tree: Option<PathBuf>,
    /// What was asked and answered.
    known: BTreeMap<TagKey, Sha256>,
}

impl<'a> OfMap<'a> {
    /// The assets of the store's map `map` (its stem), whose file is
    /// `base`. A catalogue that does not read is none.
    pub fn in_store(store: &Path, map: &str, base: impl Into<Base<'a>>) -> Self {
        let catalogue = catalogue::read(store)
            .ok()
            .flatten()
            .map(|c| (c, map.to_owned()));
        Self::new(catalogue, base.into()).with_tree(Some(store))
    }

    /// The same, with other maps' tags read from the tag tree at `tree`.
    pub fn with_tree(self, tree: Option<&Path>) -> Self {
        Self { tree: tree.map(Path::to_owned), ..self }
    }

    /// The assets of the map whose bytes are `base`, with no catalogue.
    #[allow(clippy::self_named_constructors)] // `OfMap::of_map(base)` reads as the map's own assets.
    pub fn of_map(base: impl Into<Base<'a>>) -> Self {
        Self::new(None, base.into())
    }

    fn new(catalogue: Option<(catalogue::Catalogue, String)>, base: Base<'a>) -> Self {
        Self {
            catalogue,
            base,
            tree: None,
            known: BTreeMap::new(),
        }
    }

    /// The map's bytes as the extractor reads them, for one question.
    fn read<T>(
        &mut self,
        ask: impl FnOnce(&mut MapSource<'_, BaseReader<'a>>) -> Result<T, String>,
    ) -> Result<T, String> {
        let schema = Schema::builtin();
        let mut shared: SharedFiles<BaseReader<'a>> = SharedFiles::default();
        let map =
            Map::from_reader(self.base.reader()).map_err(|e| format!("not a map: {e}"))?;
        let mut source = MapSource::new(schema, map, &mut shared).map_err(|e| e.to_string())?;
        ask(&mut source)
    }
}

/// The normal form of `tag` read for the map `source` gives, hashed.
fn form_hash<R: Read + Seek>(
    source: &mut MapSource<'_, R>,
    tag: &LooseTag,
) -> Result<Sha256, String> {
    let schema = Schema::builtin();
    let gestalt = source
        .keys()
        .into_iter()
        .find(|k| k.group == FourCC(*b"ugh!"))
        .and_then(|key| source.read(&key).ok().flatten());
    let low_detail = source.low_detail().unwrap_or_default();
    let mut raw = move |hash: &[u8; 32]| -> tags::repo::Result<Vec<u8>> {
        let (file, offset, len) = source.raw_place(hash).ok_or_else(|| {
            Error::Invalid(format!(
                "raw resource {} was not read from this map",
                tags::repo::hex(hash)
            ))
        })?;
        source.read_raw(file, offset, len)
    };
    let mut tables = normal::Tables {
        gestalt: gestalt.as_ref(),
        low_detail: &low_detail,
        raw: Some(&mut raw),
        schema: Some(schema),
    };
    let form = normal::form(tag, &mut tables).map_err(|e| e.to_string())?;
    Ok(Sha256(normal::hash(&form)))
}

impl Assets for OfMap<'_> {
    fn hash(&mut self, key: &TagKey) -> Result<Option<Sha256>, String> {
        if let Some(h) = self.known.get(key) {
            return Ok(Some(*h));
        }
        let hash = match self
            .catalogue
            .as_ref()
            .and_then(|(c, map)| c.hash_in(map, key))
        {
            Some(h) => h.parse().ok(),
            None => self.read(|source| match source.read(key) {
                Ok(Some(tag)) => form_hash(source, &tag).map(Some),
                Ok(None) => Ok(None),
                Err(e) => Err(e.to_string()),
            })?,
        };
        if let Some(h) = hash {
            self.known.insert(key.clone(), h);
        }
        Ok(hash)
    }

    fn hash_of(&mut self, tag: &LooseTag) -> Result<Sha256, String> {
        self.read(|source| form_hash(source, tag))
    }

    fn take(&mut self, set: &mut TagSet, key: &TagKey, from: &str, drive: Option<&TagKey>, map: &str, brought: &mut take::Brought) -> Result<take::Added, take::Why> {
        match &self.tree {
            Some(tree) => take::add(tree, set, key, from, drive, map, brought),
            None => Err(take::Why::Refused(format!("taking {key} from {from}: this build has no tag tree to read it from"))),
        }
    }

    fn shared(&mut self, key: &TagKey, map: &str, place: SharedPlace) -> Result<Vec<u8>, String> {
        match &self.tree {
            Some(tree) => shared(tree, key, map, place),
            None => Err(NO_TREE.into()),
        }
    }

    fn another(&mut self, map: &str) -> Result<Box<dyn TagSource>, String> {
        let tree = self.tree.as_ref().ok_or_else(|| format!("this build has no tag tree to read {map} from"))?;
        take::another(tree, map)
    }

    fn donor_map(&mut self, keys: &[TagKey]) -> Result<Option<(TagKey, String)>, String> {
        match &self.tree {
            Some(tree) => donor_map(tree, keys),
            None => Ok(None),
        }
    }
}

/// Reborrow an optional asset table for one call: the trait object's
/// lifetime is shortened to the reborrow's, so a loop can lend it again.
pub(crate) fn lend<'r>(assets: &'r mut Option<&mut dyn Assets>) -> Option<&'r mut dyn Assets> {
    match assets {
        Some(a) => Some(&mut **a),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{A, base, cc};
    use std::io::Cursor;

    fn key() -> TagKey {
        TagKey::new(cc(b"jpt!"), A)
    }

    /// The invented map, kept in a store as the extractor leaves it, with
    /// its catalogue.
    #[test]
    fn the_catalogue_and_the_map_give_one_asset_hash() {
        let bytes = base().build().expect("the invented map builds").0;
        let schema = Schema::builtin();
        let root = std::env::temp_dir().join(format!("workspace-assets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut shared = SharedFiles::default();
        let map = Map::from_reader(Cursor::new(bytes.as_slice())).unwrap();
        let mut source = MapSource::new(schema, map, &mut shared).unwrap();
        let mut repo = tags::repo::TagRepo::create(&root).unwrap();
        tag_repo_build::extract::store_map(&mut repo, &mut source, "tiny", false).unwrap();
        let (c, _) = catalogue::build(&root, schema).unwrap();
        let listed = c.of_map("tiny");
        assert!(listed.iter().any(|(k, _)| **k == key()), "{c:?}");

        // Each side of the store: the catalogue, and the map's own bytes.
        let mut by_catalogue = OfMap::in_store(&root, "tiny", &bytes);
        let mut by_map = OfMap::of_map(&bytes);
        for (k, h) in listed {
            assert_eq!(by_catalogue.hash(k).unwrap(), h.parse().ok(), "{k}");
            assert_eq!(by_map.hash(k).unwrap(), h.parse().ok(), "{k}");
        }
        // A tag the map lacks; a tag a package wrote is another asset.
        let nowhere = TagKey::new(cc(b"jpt!"), "invented\\dmg\\nowhere");
        assert!(by_map.hash(&nowhere).unwrap().is_none());
        let set = base();
        let id = set.find(cc(b"jpt!"), A).unwrap();
        let map::build::TagPayload::Built(block) = &set.tag(id).unwrap().payload else {
            panic!("built");
        };
        let def = crate::edit::def_of(cc(b"jpt!")).unwrap();
        let mut rec = tags::defs::from_built(def, block).unwrap();
        rec.set("damage_lower_bound", tags::defs::Val::Float(3.0))
            .unwrap();
        let written = tags::defs::encode(def, key(), &rec, tags::repo::Region::Metadata).unwrap();
        let changed = by_map.hash_of(&written).unwrap();
        assert_eq!(changed, by_catalogue.hash_of(&written).unwrap());
        assert_ne!(Some(changed), by_map.hash(&key()).unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }
}
