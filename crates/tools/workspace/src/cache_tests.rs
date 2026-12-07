//! The project build's incremental cache on invented tags (`cache`): no
//! tree, no build; `project_tests` builds through it.
use std::collections::BTreeMap;
use std::path::PathBuf;

use map::FourCC;
use tags::repo::{Body, LooseTag, Node, Region, TagKey, Tree};
use tag_repo_build::lay;

use crate::cache::{BuildCache, CACHE_VERSION, INDEX_FILE, Kept, OUTPUT_FILE, TREES_DIR};
use crate::edits::key_text;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("workspace-cache-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    Dir(d)
}

/// A tag of no definition: one 4-byte element of `byte`s.
fn tag(group: &[u8; 4], path: &str, byte: u8) -> LooseTag {
    LooseTag {
        key: TagKey::new(FourCC(*group), path),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![Node {
                bytes: vec![byte; 4],
                count: 1,
                size: 4,
                align: 4,
                fields: Default::default(),
            }],
            raws: Vec::new(),
            losses: Vec::new(),
        }),
    }
}

/// The layout hashes of `matg` and `jpt!`.
fn layouts(jpt: &str) -> BTreeMap<String, String> {
    [("matg", "m"), ("jpt!", jpt)]
        .into_iter()
        .map(|(g, h)| (g.to_owned(), h.to_owned()))
        .collect()
}

fn open(d: &Dir, jpt: &str) -> BuildCache {
    BuildCache::open(
        d.0.clone(),
        layouts(jpt),
        "kits".into(),
        Some("inputs".into()),
    )
}

fn three(a: u8) -> [LooseTag; 3] {
    [
        tag(b"matg", "globals\\globals", 0),
        tag(b"jpt!", "invented\\a", a),
        tag(b"jpt!", "invented\\b", 2),
    ]
}

#[test]
fn a_one_tag_change_rebuilds_one_entry() {
    let d = dir("one");
    let mut c = open(&d, "j");
    for t in &three(1) {
        c.note(t);
    }
    // A tag read twice counts once.
    c.note(&three(1)[0]);
    let r = c.save().unwrap();
    assert_eq!((r.rebuilt, r.reused, r.dropped), (3, 0, 0));
    assert!(d.0.join(INDEX_FILE).is_file());

    let mut c = open(&d, "j");
    for t in &three(1) {
        c.note(t);
    }
    let r = c.save().unwrap();
    assert_eq!((r.rebuilt, r.reused), (0, 3));
    assert!(r.changed.is_empty());

    let changed = three(9);
    let mut c = open(&d, "j");
    for t in &changed {
        c.note(t);
    }
    let r = c.save().unwrap();
    assert_eq!((r.rebuilt, r.reused), (1, 2));
    assert_eq!(r.changed, vec![key_text(&changed[1].key)]);

    // Other kits are other inputs.
    let mut c = BuildCache::open(d.0.clone(), layouts("j"), "other kits".into(), None);
    for t in &changed {
        c.note(t);
    }
    assert_eq!(c.save().unwrap().rebuilt, 3);
}

#[test]
fn a_changed_layout_hash_drops_that_groups_entries() {
    let d = dir("layout");
    let mut c = open(&d, "j");
    for t in &three(1) {
        c.note(t);
    }
    c.keep_output("build", Kept::default(), b"map").unwrap();
    c.save().unwrap();

    let mut c = open(&d, "moved");
    assert!(
        c.output("build").is_none(),
        "a moved layout drops the output"
    );
    for t in &three(1) {
        c.note(t);
    }
    let r = c.save().unwrap();
    assert_eq!(r.dropped, 2, "{r:?}");
    assert_eq!((r.rebuilt, r.reused), (2, 1));
    assert_eq!(
        r.changed,
        vec![key_text(&three(1)[1].key), key_text(&three(1)[2].key)]
    );

    // An index of another version is dropped whole.
    let text = std::fs::read_to_string(d.0.join(INDEX_FILE)).unwrap();
    let old = text.replacen(
        &format!("\"version\": {CACHE_VERSION}"),
        &format!("\"version\": {}", CACHE_VERSION + 1),
        1,
    );
    std::fs::write(d.0.join(INDEX_FILE), old).unwrap();
    let c = open(&d, "moved");
    assert_eq!(c.save().unwrap().dropped, 3);
}

#[test]
fn the_output_comes_back_for_its_key_and_whole_bytes_only() {
    let d = dir("output");
    let mut c = open(&d, "j");
    let kept = Kept {
        closure: 3,
        memory_size: 0x40,
        ..Kept::default()
    };
    c.keep_output("build", kept, b"the map").unwrap();
    for t in &three(1) {
        c.note(t);
    }
    c.save().unwrap();

    let mut c = open(&d, "j");
    assert!(c.output("other build").is_none());
    let (kept, bytes) = c.output("build").unwrap();
    assert_eq!(
        (kept.closure, kept.memory_size, bytes.as_slice()),
        (3, 0x40, &b"the map"[..])
    );
    let r = c.save().unwrap();
    assert!(r.output_reused);
    assert_eq!(
        (r.reused, r.rebuilt),
        (3, 0),
        "a reused output keeps every entry"
    );

    // Other tree inputs, or none, give no output.
    let mut c = BuildCache::open(
        d.0.clone(),
        layouts("j"),
        "kits".into(),
        Some("re-extracted".into()),
    );
    assert!(c.output("build").is_none());
    let mut c = BuildCache::open(d.0.clone(), layouts("j"), "kits".into(), None);
    assert!(c.output("build").is_none());

    // Bytes that are not the kept ones are not the output.
    std::fs::write(d.0.join(OUTPUT_FILE), b"the mop").unwrap();
    let mut c = open(&d, "j");
    assert!(c.output("build").is_none());
}

/// Lay out what the cache holds no tree of, as a build does, and keep it.
fn lay_misses(c: &mut BuildCache, tags: &[LooseTag]) -> (usize, Vec<TagKey>) {
    let held = c.laid(tags);
    let fresh: Vec<(TagKey, tag_repo_build::Laid)> = tags
        .iter()
        .filter(|t| !held.contains_key(&t.key))
        .map(|t| (t.key.clone(), lay(&t.key, t.tree().unwrap()).unwrap()))
        .collect();
    for (k, l) in &held {
        let t = tags.iter().find(|t| &t.key == k).unwrap();
        assert_eq!(l, &lay(&t.key, t.tree().unwrap()).unwrap(), "{k}");
    }
    c.keep_laid(&fresh).unwrap();
    (held.len(), fresh.into_iter().map(|(k, _)| k).collect())
}

fn tree_files(d: &Dir) -> usize {
    std::fs::read_dir(d.0.join(TREES_DIR))
        .map(|r| r.count())
        .unwrap_or(0)
}

#[test]
fn a_one_tag_change_lays_out_one_tree() {
    let d = dir("laid");
    let mut c = open(&d, "j");
    for t in &three(1) {
        c.note(t);
    }
    assert_eq!(lay_misses(&mut c, &three(1)).0, 0);
    let r = c.save().unwrap();
    assert_eq!((r.laid_out, r.laid_reused), (3, 0));
    assert_eq!(tree_files(&d), 3);

    let changed = three(9);
    let mut c = open(&d, "j");
    for t in &changed {
        c.note(t);
    }
    let (held, fresh) = lay_misses(&mut c, &changed);
    assert_eq!((held, fresh), (2, vec![changed[1].key.clone()]));
    let r = c.save().unwrap();
    assert_eq!((r.laid_out, r.laid_reused), (1, 2));
    // The old tree of the changed tag is gone.
    assert_eq!(tree_files(&d), 3);

    // Other kits remake the entries; the trees still stand for the tags.
    let mut c = BuildCache::open(d.0.clone(), layouts("j"), "other kits".into(), None);
    for t in &changed {
        c.note(t);
    }
    assert_eq!(lay_misses(&mut c, &changed), (3, Vec::new()));
    c.save().unwrap();

    // A tree file that does not read is a miss.
    let f = std::fs::read_dir(d.0.join(TREES_DIR))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::write(&f, b"LAID").unwrap();
    let mut c = BuildCache::open(d.0.clone(), layouts("j"), "other kits".into(), None);
    for t in &changed {
        c.note(t);
    }
    assert_eq!(lay_misses(&mut c, &changed).0, 2);
}

#[test]
fn a_changed_layout_hash_drops_that_groups_trees() {
    let d = dir("laid-layout");
    let mut c = open(&d, "j");
    for t in &three(1) {
        c.note(t);
    }
    lay_misses(&mut c, &three(1));
    c.save().unwrap();
    assert_eq!(tree_files(&d), 3);

    let mut c = open(&d, "moved");
    for t in &three(1) {
        c.note(t);
    }
    // Only the globals' tree is held: `jpt!`'s went with its entries.
    let (held, fresh) = lay_misses(&mut c, &three(1));
    assert_eq!(held, 1);
    assert_eq!(
        fresh,
        vec![three(1)[1].key.clone(), three(1)[2].key.clone()]
    );
    let r = c.save().unwrap();
    assert_eq!((r.laid_out, r.laid_reused, r.dropped), (2, 1, 2));
    assert_eq!(tree_files(&d), 3);

    // Saved without laying out: the dropped group's trees are removed.
    let mut c = open(&d, "moved again");
    c.note(&three(1)[0]);
    let r = c.save().unwrap();
    assert_eq!(r.dropped, 2);
    assert_eq!(tree_files(&d), 1);
}
