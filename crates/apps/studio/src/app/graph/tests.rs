//! The graph over an invented tree of three maps: addresses, `resolve`,
//! `links` both ways, `reach`, and the Index kept and read again. Every tag
//! is a real tag file of invented bytes; no game data.
use std::path::{Path, PathBuf};

use map::FourCC;
use ::tags::repo::store::{Manifest, Stored};
use ::tags::repo::{Body, LooseTag, Node, Origin, RawRes, TagKey, TagRepo, Tree, Value, hex};

use super::*;

pub(crate) struct Temp(PathBuf);
impl Temp {
    pub(crate) fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-graph-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn key(g: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(FourCC(*g), path)
}

/// The hash of the raw resource `seed` names.
pub(crate) fn raw(seed: u8) -> String {
    hex(&[seed; 32])
}

/// A tag of one word that names `names` and holds the raw resource `seed`.
pub(crate) fn tag(group: &[u8; 4], path: &str, word: u32, names: &[&TagKey], seed: Option<u8>) -> LooseTag {
    let mut bytes = word.to_le_bytes().to_vec();
    let mut fields = Vec::new();
    for k in names {
        fields.push((bytes.len() as u32, Value::Ref((*k).clone())));
        bytes.extend([0; 4]);
    }
    let mut raws = Vec::new();
    if let Some(s) = seed {
        fields.push((bytes.len() as u32, Value::Raw(0)));
        bytes.extend([0; 4]);
        raws.push(RawRes {
            origin: Origin::Local,
            len: 16,
            hash: [s; 32],
        });
    }
    LooseTag {
        key: key(group, path),
        body: Body::Tree(Tree {
            nodes: vec![Node {
                size: bytes.len() as u32,
                bytes,
                count: 1,
                align: 4,
                fields,
            }],
            raws,
            ..Default::default()
        }),
    }
}

/// Three maps over the files:
///
/// ```text
/// alpha: rifle, pixels,    scenario alpha     rifle  -> pixels, holds raw 1
/// beta:  rifle, pixels~v2, scenario beta      pixels -> holds raw 2; ~v2 holds raw 3
/// gamma:        pixels,    scenario gamma     alpha -> rifle; beta -> rifle, pixels;
///                                             gamma -> pixels
/// ```
pub(crate) fn tree(root: &Path) {
    let mut repo = TagRepo::create(root).unwrap();
    let pixels = key(b"bitm", "objects\\pixels");
    let rifle = key(b"weap", "objects\\weapons\\rifle");
    let (sa, sb, sg) = (
        key(b"scnr", "scenarios\\alpha"),
        key(b"scnr", "scenarios\\beta"),
        key(b"scnr", "scenarios\\gamma"),
    );
    repo.put(&tag(b"bitm", "objects\\pixels", 1, &[], Some(2)))
        .unwrap();
    let Stored::Variant(v2) = repo
        .put(&tag(b"bitm", "objects\\pixels", 2, &[], Some(3)))
        .unwrap()
    else {
        panic!("the second pixels is a variant")
    };
    for t in [
        tag(b"weap", "objects\\weapons\\rifle", 1, &[&pixels], Some(1)),
        tag(b"scnr", "scenarios\\alpha", 1, &[&rifle], None),
        tag(b"scnr", "scenarios\\beta", 1, &[&rifle, &pixels], None),
        tag(b"scnr", "scenarios\\gamma", 1, &[&pixels], None),
    ] {
        repo.put(&t).unwrap();
    }
    let maps: [(&str, Vec<(TagKey, Option<String>)>, &TagKey); 3] = [
        (
            "alpha",
            vec![
                (rifle.clone(), None),
                (pixels.clone(), None),
                (sa.clone(), None),
            ],
            &sa,
        ),
        (
            "beta",
            vec![
                (rifle.clone(), None),
                (pixels.clone(), Some(v2)),
                (sb.clone(), None),
            ],
            &sb,
        ),
        (
            "gamma",
            vec![(pixels.clone(), None), (sg.clone(), None)],
            &sg,
        ),
    ];
    for (name, tags, scenario) in maps {
        repo.put_manifest(
            &Manifest {
                map: name.into(),
                name: name.into(),
                scenario: Some(scenario.clone()),
                tags,
                ..Default::default()
            },
            b"header",
        )
        .unwrap();
    }
}

fn built(t: &Temp) -> Index {
    let root = t.path("tags");
    tree(&root);
    build(&root, &|_, _| {}).unwrap()
}

fn a(text: &str) -> Address {
    Address::parse(text).unwrap()
}

fn items(l: &Links, edge: &str, ty: &str) -> Vec<String> {
    l.json(None)[edge][ty]["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn addresses_parse_and_print_the_same_text() {
    for text in [
        "map:lockout",
        "tag:weap:objects\\weapons\\rifle",
        "tag:weap:objects\\weapons\\rifle@lockout",
        "tag:bitm:objects\\pixels#image/0",
        "tag:bitm:objects\\pixels@beta#image/0",
        "tag:snd!:sound\\a",
        "tag:bitm:#17",
        &format!("raw:{}", raw(7)),
        "place:lockout/crates/7",
        "pkg:br-tuning",
        "game:object/12",
    ] {
        assert_eq!(a(text).to_string(), text, "{text}");
    }
    assert_eq!(a("tag:weap:x@m").kind(), "tag");
    assert_eq!(a("tag:bitm:x#image/0").kind(), "resource");
    for bad in [
        "lockout",
        "map:",
        "tag:weap",
        "tag:toolong:x",
        "tag:weap:",
        "raw:abc",
        "nope:x",
        "tag:weap:x#",
    ] {
        assert!(Address::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn resolve_finds_maps_tags_copies_and_raws() {
    let t = Temp::new("resolve");
    let ix = built(&t);
    assert!(ix.exists(&a("map:alpha")) && !ix.exists(&a("map:nowhere")));
    assert_eq!(ix.maps["beta"].tags.len(), 3);
    assert!(ix.exists(&a("tag:weap:objects\\weapons\\rifle")));
    assert!(!ix.exists(&a("tag:weap:objects\\weapons\\nothing")));
    // One map's copy: the rifle is in alpha, not in gamma.
    assert!(ix.exists(&a("tag:weap:objects\\weapons\\rifle@alpha")));
    assert!(!ix.exists(&a("tag:weap:objects\\weapons\\rifle@gamma")));
    // The pixels have two files: the main one and beta's.
    let v = ix.variants(&key(b"bitm", "objects\\pixels"));
    assert_eq!(v.len(), 2);
    assert_eq!(v[0], (None, vec!["alpha".to_owned(), "gamma".to_owned()]));
    assert_eq!(v[1].1, vec!["beta".to_owned()]);
    // A raw resource is a node once a tag holds it.
    assert!(ix.exists(&Address::Raw(raw(1))));
    assert!(!ix.exists(&Address::Raw(raw(9))));
    // A kind the Index does not hold is never found.
    assert!(!ix.exists(&a("pkg:br-tuning")));
    assert!(ix.problems.is_empty(), "{:?}", ix.problems);
}

#[test]
fn links_are_walked_both_ways() {
    let t = Temp::new("links");
    let ix = built(&t);
    let rifle = a("tag:weap:objects\\weapons\\rifle");
    let (uses, used_by) = ix.links(&rifle, 50).unwrap();
    // Out: the bitmap it uses, the raw it holds, the maps it is in.
    assert_eq!(items(&uses, "uses", "bitm"), ["tag:bitm:objects\\pixels"]);
    assert_eq!(items(&uses, "holds", "raw"), [format!("raw:{}", raw(1))]);
    assert_eq!(items(&uses, "in", "map"), ["map:alpha", "map:beta"]);
    // In: the scenarios that use it.
    assert_eq!(
        items(&used_by, "uses", "scnr"),
        ["tag:scnr:scenarios\\alpha", "tag:scnr:scenarios\\beta"]
    );

    // The same tags, whichever levels they are in.
    let Address::Tag { key, .. } = &rifle else { panic!("a tag") };
    let users: Vec<String> = ix.users_of(key).iter().map(|k| k.path.clone()).collect();
    assert_eq!(users, ["scenarios\\alpha", "scenarios\\beta"]);
    assert_eq!(ix.users(key), 2);

    // The other end sees the same edge from its side.
    let pixels = a("tag:bitm:objects\\pixels");
    let (uses, used_by) = ix.links(&pixels, 50).unwrap();
    assert_eq!(used_by.json(None)["uses"]["weap"]["count"], 1);
    assert_eq!(
        items(&used_by, "uses", "scnr"),
        ["tag:scnr:scenarios\\beta", "tag:scnr:scenarios\\gamma"]
    );
    // Both files' raws, both copies' maps.
    assert_eq!(
        items(&uses, "holds", "raw"),
        [format!("raw:{}", raw(2)), format!("raw:{}", raw(3))]
    );
    assert_eq!(items(&uses, "in", "map").len(), 3);

    // One map's copy: its own file's raw, and the referrers that map holds.
    let (uses, used_by) = ix.links(&a("tag:bitm:objects\\pixels@beta"), 50).unwrap();
    assert_eq!(items(&uses, "holds", "raw"), [format!("raw:{}", raw(3))]);
    assert_eq!(items(&uses, "in", "map"), ["map:beta"]);
    assert_eq!(
        items(&used_by, "uses", "scnr"),
        ["tag:scnr:scenarios\\beta@beta"]
    );
    assert_eq!(
        items(&used_by, "uses", "weap"),
        ["tag:weap:objects\\weapons\\rifle@beta"]
    );

    // A raw's holders, and a map's tags, are the reverse of `holds` and `in`.
    let (_, held) = ix.links(&Address::Raw(raw(3)), 50).unwrap();
    assert_eq!(items(&held, "holds", "bitm"), ["tag:bitm:objects\\pixels"]);
    let (_, inn) = ix.links(&a("map:gamma"), 50).unwrap();
    assert_eq!(items(&inn, "in", "bitm"), ["tag:bitm:objects\\pixels@gamma"]);
    assert_eq!(
        items(&inn, "in", "scnr"),
        ["tag:scnr:scenarios\\gamma@gamma"]
    );

    // A list names `limit` nodes and counts the rest.
    let (uses, _) = ix.links(&pixels, 1).unwrap();
    assert_eq!(uses.json(None)["in"]["map"]["count"], 3);
    assert_eq!(
        uses.json(None)["in"]["map"]["items"].as_array().unwrap().len(),
        1
    );
    // A node not in the tree has no links.
    assert!(ix.links(&a("map:nowhere"), 5).is_none());
}

#[test]
fn reach_names_the_maps_that_hold_a_tag() {
    let t = Temp::new("reach");
    let ix = built(&t);
    assert_eq!(
        ix.reach(&a("tag:weap:objects\\weapons\\rifle")).unwrap(),
        ["alpha", "beta"]
    );
    assert_eq!(
        ix.reach(&a("tag:bitm:objects\\pixels")).unwrap(),
        ["alpha", "beta", "gamma"]
    );
    // One map's copy reaches that map alone, and only if it holds it.
    assert_eq!(
        ix.reach(&a("tag:bitm:objects\\pixels@beta")).unwrap(),
        ["beta"]
    );
    assert!(
        ix.reach(&a("tag:weap:objects\\weapons\\rifle@gamma"))
            .is_none()
    );
    // A map is its own reach; a raw reaches the maps of the tags holding it.
    assert_eq!(ix.reach(&a("map:gamma")).unwrap(), ["gamma"]);
    assert_eq!(ix.reach(&Address::Raw(raw(2))).unwrap(), ["alpha", "gamma"]);
    assert_eq!(ix.reach(&Address::Raw(raw(3))).unwrap(), ["beta"]);
    assert!(
        ix.reach(&a("tag:weap:objects\\weapons\\nothing"))
            .is_none()
    );
}

#[test]
fn the_index_is_kept_and_read_again_until_the_tree_changes() {
    let t = Temp::new("kept");
    let root = t.path("tags");
    tree(&root);
    let dir = t.path("data/workspace/index");
    let progress = Mutex::new(Vec::new());
    let note = |d: usize, n: usize| progress.lock().unwrap().push((d, n));
    let follow = Follow { progress: &note, ..Follow::default() };
    let first = load_or_build(&root, &dir, &follow).unwrap();
    // Maps read, in order, of three.
    assert_eq!(*progress.lock().unwrap(), [(0, 3), (1, 3), (2, 3), (3, 3)]);
    assert!(dir.join(FILE).is_file());
    // Read, not built: one report, and the same Index.
    progress.lock().unwrap().clear();
    let again = load_or_build(&root, &dir, &follow).unwrap();
    assert_eq!(*progress.lock().unwrap(), [(3, 3)]);
    assert_eq!(first, again);
    // A manifest that changes is another stamp: built again.
    let repo = TagRepo::open(&root).unwrap();
    let mut m = repo.manifest("gamma").unwrap();
    m.tags.pop();
    repo.write_manifest(&m).unwrap();
    progress.lock().unwrap().clear();
    let third = load_or_build(&root, &dir, &follow).unwrap();
    assert_eq!(progress.lock().unwrap().len(), 4);
    assert_eq!(third.maps["gamma"].tags.len(), 1);
}

/// The repository lists a tag once by its path, whatever the number of maps
/// that hold it: three maps, two reading one content and one another, are one
/// row of "3 maps" with two variants and how many maps share each.
#[test]
fn a_tag_in_three_maps_is_one_row_with_two_variants() {
    let t = Temp::new("library-row");
    let ix = built(&t);
    let rows = ix.library();
    let pixels: Vec<_> = rows
        .iter()
        .filter(|r| r.key == key(b"bitm", "objects\\pixels"))
        .collect();
    assert_eq!(pixels.len(), 1);
    let r = pixels[0];
    assert_eq!((r.maps.len(), r.variants), (3, 2));
    let shared: Vec<(&str, usize)> = r
        .copies
        .iter()
        .map(|c| (c.maps[0].as_str(), c.maps.len()))
        .collect();
    assert_eq!(shared, [("alpha", 2), ("beta", 1)]);
    // Every tag of the tree is one row: 5 paths for 3 maps.
    assert_eq!(rows.len(), 5);
}

/// Files that differ only in what ties them to their map are one asset in
/// the catalogue, so one variant: here the two files of the pixels are one
/// asset, read by all three maps.
#[test]
fn files_that_are_one_asset_are_one_variant() {
    let t = Temp::new("library-assets");
    let mut ix = built(&t);
    let pixels = key(b"bitm", "objects\\pixels");
    assert_eq!(ix.variants(&pixels).len(), 2);
    for m in ["alpha", "beta", "gamma"] {
        ix.assets.insert((m.to_owned(), pixels.clone()), "ab12".repeat(16));
    }
    ix.derive();
    let v = ix.copies(&pixels);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].maps, ["alpha", "beta", "gamma"]);
    assert_eq!(v[0].variant, None);
    let row = ix.library().into_iter().find(|r| r.key == pixels).unwrap();
    assert_eq!((row.maps.len(), row.variants), (3, 1));
    // The hashes are kept with the Index and read again.
    let text = ix.write("stamp");
    let again = Index::read(&text, "stamp").unwrap();
    assert_eq!(again.copies(&pixels), v);
}

#[test]
fn a_tag_file_that_does_not_read_is_a_problem_and_a_node() {
    let t = Temp::new("problem");
    let root = t.path("tags");
    tree(&root);
    let repo = TagRepo::open(&root).unwrap();
    std::fs::write(
        repo.path_of(&key(b"scnr", "scenarios\\gamma"), None),
        b"junk",
    )
    .unwrap();
    let ix = build(&root, &|_, _| {}).unwrap();
    assert_eq!(ix.problems.len(), 1, "{:?}", ix.problems);
    assert!(ix.problems[0].contains("gamma"), "{:?}", ix.problems);
    assert!(ix.exists(&a("tag:scnr:scenarios\\gamma")));
}

#[test]
fn the_app_builds_the_index_on_a_thread_and_reports_it() {
    let t = Temp::new("app");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    // No tree: no Index, and the state says so.
    assert!(app.index().is_err());
    assert_eq!(app.index_status()["state"], "none");
    tree(&app.tags_root());
    app.start_index();
    app.wait_index();
    let s = app.index_status();
    assert_eq!(s["state"], "ready");
    assert_eq!((s["maps"].as_u64(), s["tags"].as_u64()), (Some(3), Some(5)));
    assert!(app.index().is_ok());
    // A new extraction makes it read again.
    app.invalidate_index();
    assert_eq!(app.index_status()["state"], "none");
}

#[test]
fn a_superseded_build_stops_at_the_next_map_and_writes_nothing() {
    let t = Temp::new("superseded");
    let root = t.path("tags");
    tree(&root);
    let dir = t.path("data/workspace/index");
    // Wanted for the first map only: the second is never read.
    let read = Mutex::new(Vec::new());
    let note = |d: usize, n: usize| read.lock().unwrap().push((d, n));
    let wanted = || read.lock().unwrap().len() < 2;
    let stopped = load_or_build(&root, &dir, &Follow { progress: &note, wanted: &wanted, ..Follow::default() });
    assert_eq!(stopped, Err(SUPERSEDED.to_owned()));
    assert_eq!(*read.lock().unwrap(), [(0, 3), (1, 3)]);
    assert!(!dir.join(FILE).exists());
}

#[test]
fn a_level_opened_lately_is_read_first_and_the_index_is_the_same() {
    let t = Temp::new("read-first");
    let root = t.path("tags");
    tree(&root);
    let said = Mutex::new(Vec::new());
    let begins = |stems: &[String]| said.lock().unwrap().push(stems.to_vec());
    let plain = build_while(&root, &Follow { begins: &begins, ..Follow::default() }).unwrap();
    let first = ["gamma".to_owned(), "not a map here".to_owned()];
    let lately = build_while(&root, &Follow { begins: &begins, first: &first, ..Follow::default() }).unwrap();
    assert_eq!(*said.lock().unwrap(), [["alpha", "beta", "gamma"], ["gamma", "alpha", "beta"]]);
    assert_eq!(plain, lately);
}

#[test]
fn invalidating_the_index_abandons_its_running_build() {
    let mut state = GraphState { job: Some(Arc::new(Job::default())), ..Default::default() };
    let job = state.job.clone().unwrap();
    state.reset();
    assert!(job.abandoned.load(Ordering::Acquire));
    assert!(state.job.is_none());
}

#[test]
fn likely_links_keep_field_paths_and_count_a_peer_once() {
    let source = key(b"weap", "source");
    let peer = key(b"weap", "peer");
    let other = key(b"weap", "other");
    let sound = key(b"snd!", "impact");
    let another = key(b"snd!", "fire");
    let mut builder = super::Builder::default();
    let impact = builder.key(&sound);
    let fire = builder.key(&another);
    let a = builder.paths.id(&[0, 4, 12][..], || vec![0, 4, 12]);
    let b = builder.paths.id(&[0, 8, 12][..], || vec![0, 8, 12]);
    let alt = builder.variant(&Some("alt".into()));
    for (peer, variant, links) in [
        (&source, None, vec![(a, 1)]),
        (&peer, None, vec![(a, 0), (a, 0), (b, 1)]),
        (&peer, alt, vec![(a, 0), (b, 1)]),
        (&other, None, vec![(a, 0), (a, 1)]),
    ] {
        let id = (builder.key(peer), variant);
        builder.uses.insert(id, (vec![impact, fire], Vec::new()));
        builder.links.insert(id, links);
    }
    let index = builder.finish();
    let cached = super::Index::read(&index.write("test"), "test").unwrap();
    assert_eq!(cached, index);
    assert_eq!(cached.likely_links(&source, &[0, 4, 12]), [(sound, 2), (another.clone(), 1)]);
    assert_eq!(cached.likely_links(&source, &[0, 8, 12]), [(another, 1)]);
    assert!(cached.likely_links(&source, &[1, 4, 12]).is_empty());
}
