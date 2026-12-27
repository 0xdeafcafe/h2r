//! A tag taken from another map (`take: '<map>'` in a `tag` item's file,
//! docs/tools/workspace/tag-workspace.md, "New from this and Bring into"),
//! on a build over the map itself: the tag and what it names that the map
//! lacks are read from the tag tree ([`crate::assets::OfMap`]) and laid in
//! as new tags (`tag_repo_build::build::add_closure`), the map's own used
//! where it holds one.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use map::build::TagSet;
use tag_repo_build::build::add_closure;
use tags::repo::{TagKey, TagRepo, TagSource};

use crate::edits::key_text;
use crate::{donor, reach};

/// Why a take added nothing.
#[derive(Debug)]
pub enum Why {
    /// It cannot be read here or cannot be laid in this map. The set is as
    /// it was.
    Refused(String),
    /// The set is part written, and the build stops.
    Broke(String),
}

/// The tags of the map `map` of `tree`, one of the game's own.
pub(crate) fn another(tree: &Path, map: &str) -> Result<Box<dyn TagSource>, String> {
    let repo = TagRepo::open(tree).map_err(|e| format!("this machine has no tag tree ({e})"))?;
    if !repo.has_manifest(map) {
        return Err(format!("the tag tree has no map {map}"));
    }
    Ok(Box::new(TagRepo::for_map(tree, map).map_err(|e| format!("{map}: {e}"))?))
}

/// Add `key` to `set`, the map `map`, as the map `from` of `tree` holds it.
/// Answers the tags added, the asked one first.
pub(crate) fn add(tree: &Path, set: &mut TagSet, key: &TagKey, from: &str, map: &str) -> Result<Vec<TagKey>, Why> {
    let what = |why: String| Why::Refused(format!("taking {} from {from}: {why}", key_text(key)));
    let held: BTreeSet<TagKey> = set
        .slots
        .iter()
        .filter_map(|s| Some(TagKey::new(s.tag.as_ref()?.group, s.name.as_deref()?)))
        .collect();
    let repo = TagRepo::open(tree).map_err(|e| what(format!("this machine has no tag tree ({e})")))?;
    let mut src: Box<dyn TagSource> = if repo.has_manifest(from) {
        Box::new(TagRepo::for_map(tree, from).map_err(|e| what(e.to_string()))?)
    } else {
        // A converted level's: at the copies that level reads.
        let held: BTreeMap<TagKey, Option<String>> = held.iter().map(|k| (k.clone(), None)).collect();
        match donor::take_layer(tree, from, key, map, &held).map_err(Why::Refused)? {
            Some((layer, _)) => Box::new(layer),
            None => return Err(what("the tag tree has no such map".into())),
        }
    };
    let closure = reach::reach(src.as_mut(), std::slice::from_ref(key), &held).map_err(what)?;
    if !closure.ok() {
        return Err(what(closure.blockers.join("; ")));
    }
    add_closure(set, src.as_mut(), std::slice::from_ref(key), None)
        .map(|added| added.keys)
        .map_err(|e| Why::Broke(format!("taking {} from {from}: {e}", key_text(key))))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use map::Map;
    use tags::defs::{Defs, default_record, encode};
    use tags::repo::store::Manifest;
    use tags::repo::{Body, LooseTag, Node, Region, Tree, Value};

    use crate::assets::OfMap;
    use crate::tests::{base, cc, pkg, target};
    use crate::{Loaded, build_map_settled, build_map_streamed};

    use super::*;

    const HIT: &str = "invented\\taken\\hit";
    const PART: &str = "invented\\taken\\part";
    const LOUD: &str = "invented\\taken\\loud";
    const FILE: &str = "taken.effe.yaml";

    fn plain(key: TagKey, refs: &[TagKey]) -> LooseTag {
        let n = refs.len().max(1) as u32 * 4;
        let fields = refs.iter().enumerate().map(|(i, k)| (i as u32 * 4, Value::Ref(k.clone()))).collect();
        let node = Node { bytes: vec![0; n as usize], count: 1, size: n, align: 4, fields };
        LooseTag { key, body: Body::Tree(Tree { nodes: vec![node], ..Tree::default() }) }
    }

    /// A tree whose map `other` holds HIT, which names PART and the
    /// invented map's own `a`, and LOUD, which names a sound.
    fn tree(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("workspace-take-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let jpt = |path: &str| TagKey::new(cc(b"jpt!"), path);
        let eff = |path: &str| TagKey::new(cc(b"effe"), path);
        let snd = TagKey::new(cc(b"snd!"), "invented\\taken\\bang");
        let def = Defs::builtin().group(cc(b"jpt!")).unwrap();
        let part = encode(def, jpt(PART), &default_record(def), Region::Metadata).unwrap();
        let tags = [
            plain(eff(HIT), &[jpt(PART), jpt(crate::tests::A)]),
            part,
            plain(eff(LOUD), std::slice::from_ref(&snd)),
            plain(snd, &[]),
        ];
        let mut repo = TagRepo::create(&root).unwrap();
        for t in &tags {
            repo.put(t).unwrap();
        }
        let manifest = Manifest {
            map: "other".into(),
            name: "other".into(),
            tags: tags.iter().map(|t| (t.key.clone(), None)).collect(),
            ..Default::default()
        };
        repo.put_manifest(&manifest, b"header").unwrap();
        root
    }

    fn takes(id: &str, path: &str, from: &str) -> Loaded {
        let text = format!("take: '{from}'\n");
        pkg(id, &[], &[("tag", FILE, Some(path), "[\"tiny\"]")], &[(FILE, text.as_bytes())])
    }

    fn names(bytes: &[u8]) -> Vec<String> {
        let map = Map::from_reader(std::io::Cursor::new(bytes.to_vec())).unwrap();
        map.tags().iter().filter_map(|t| t.name.clone()).filter(|n| n.contains("taken")).collect()
    }

    /// Two packages take one tag: it and what it names go in once, and the
    /// tag it shares with the map is the map's.
    #[test]
    fn a_take_brings_the_tag_and_what_it_names_into_the_map() {
        let root = tree("adds");
        let bytes = base().build().unwrap().0;
        let packages = [takes("one", HIT, "other"), takes("two", HIT, "other")];
        let mut assets = OfMap::of_map(&bytes).with_tree(Some(&root));
        let built = build_map_settled(&bytes, &packages, &target(), &BTreeSet::new(), Some(&mut assets)).unwrap();
        assert!(built.report.refused.is_empty(), "{:?}", built.report.refused);
        assert_eq!(names(&built.bytes), [HIT, PART]);
        assert_eq!(built.report.added.len(), 2, "{:?}", built.report.added);

        let mut assets = OfMap::of_map(&bytes).with_tree(Some(&root));
        let streamed = build_map_streamed((&bytes).into(), &packages, &target(), Some(&BTreeSet::new()), Some(&mut assets));
        assert!(streamed.unwrap().report.refused.is_empty(), "the game's own path takes it too");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// What cannot be taken puts its package off for the map, by name, and
    /// the map is still built.
    #[test]
    fn a_take_that_cannot_be_made_leaves_its_package_off() {
        let root = tree("refused");
        let bytes = base().build().unwrap().0;
        let packages = [takes("loud", LOUD, "other"), takes("gone", HIT, "nowhere"), crate::tests::adds_c("fine")];
        let build = |tree: Option<&Path>| {
            let mut assets = OfMap::of_map(&bytes).with_tree(tree);
            build_map_settled(&bytes, &packages, &target(), &BTreeSet::new(), Some(&mut assets)).unwrap()
        };
        let built = build(Some(&root));
        let why = |id: &str| built.report.refused.iter().find(|r| r.package == id).map(|r| r.why.clone()).unwrap();
        assert!(why("loud").contains("bang"), "{}", why("loud"));
        assert!(why("gone").contains("nowhere"), "{}", why("gone"));
        assert_eq!(built.report.refused.len(), 2);
        assert!(names(&built.bytes).is_empty());

        let none = build(None).report.refused;
        assert!(none.iter().all(|r| r.why.contains("tag tree")) && none.len() == 2, "{none:?}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
