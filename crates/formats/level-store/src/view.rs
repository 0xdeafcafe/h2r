//! A tag view with a level's variant choices and unreferenced payloads.
use std::collections::BTreeMap;

use tags::repo::format::decode;
use tags::repo::{LooseTag, RawRes, TagKey, TagRepo, TagSource, Value};

/// A level's view of the repository: its variants read in place of the main
/// files when building a level on load.
pub struct View<'a> {
    repo: &'a mut TagRepo,
    variants: &'a BTreeMap<TagKey, String>,
}

impl<'a> View<'a> {
    /// `repo` with `variants` read in place of the main files.
    pub fn new(repo: &'a mut TagRepo, variants: &'a BTreeMap<TagKey, String>) -> Self {
        View { repo, variants }
    }
}

impl TagSource for View<'_> {
    fn keys(&self) -> Vec<TagKey> {
        self.repo.keys()
    }

    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        let Some(v) = self.variants.get(key) else {
            return self.repo.read(key);
        };
        match std::fs::read(self.repo.path_of(key, Some(v))) {
            Ok(b) => Ok(Some(decode(&b)?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn raw(&mut self, raw: &RawRes) -> tags::repo::Result<Vec<u8>> {
        self.repo.raw(raw)
    }

    fn groups(&self) -> Vec<map::TagGroup> {
        self.repo.groups()
    }

    /// The region of the map that lists the copy this view serves.
    fn low_detail_region(
        &mut self,
        key: &TagKey,
    ) -> tags::repo::Result<Option<tags::repo::LowDetail>> {
        let variant = self.variants.get(key).map(String::as_str);
        self.repo.low_detail_of(key, variant)
    }
}

/// The payload of a stored tag: its one raw resource no field names
/// (`h1_store::Built::new`'s `payload`), which the build on load reads. `None` for a
/// tag without one.
pub fn payload_of(tag: &LooseTag) -> Option<&RawRes> {
    let tree = tag.tree()?;
    let named: std::collections::HashSet<u32> = tree
        .nodes
        .iter()
        .flat_map(|n| n.fields.iter())
        .filter_map(|(_, v)| match v {
            Value::Raw(i) => Some(*i),
            _ => None,
        })
        .collect();
    tree.raws
        .iter()
        .enumerate()
        .rev()
        .find(|(i, _)| !named.contains(&(*i as u32)))
        .map(|(_, r)| r)
}
