//! Levels taken out of an invented store.
use super::*;
use crate::sources::{LevelKind, Source, SourceKind};
use crate::{Inputs, InputsHash};
use level_store::LevelInfo;
use tags::repo::{Body, LooseTag, Node, Origin, RawRes, Tree, Value, sha256};

const G: Game = Game::Halo1;

fn k(group: &[u8; 4], p: &str) -> TagKey {
    crate::key::key(FourCC(*group), p).unwrap()
}

/// A tag naming `refs`, with `raw` as its bytes outside the tag.
fn tag(key: &TagKey, refs: &[&TagKey], raw: Option<&[u8]>) -> LooseTag {
    let fields = refs.iter().enumerate().map(|(i, r)| (4 * i as u32, Value::Ref((*r).clone()))).collect();
    let size = 4 * refs.len() as u32 + 4;
    let node = Node { bytes: vec![0; size as usize], count: 1, size, align: 4, fields };
    let raws = raw.map(|b| RawRes { origin: Origin::Local, len: b.len() as u32, hash: sha256(b) }).into_iter().collect();
    LooseTag { key: key.clone(), body: Body::Tree(Tree { nodes: vec![node], raws, ..Tree::default() }) }
}

fn hash(n: u8) -> InputsHash {
    Inputs::new(1).source(&[n]).finish()
}

fn source(stem: &str) -> Source {
    Source { kind: SourceKind::Disc, stem: stem.into(), level: LevelKind::Multiplayer, file: None }
}

/// Two levels. Each has effects of its own, one of them a package's, they
/// share one, and the second has a rifle whose effect only it reads.
fn store(dir: &Path) -> Store {
    let mut s = Store::open(dir.join("tags")).unwrap();
    let both = k(b"effe", "both");
    s.put(&source("yard"), 1, &tag(&both, &[], None), hash(1)).unwrap();
    for (n, stem) in [(10u8, "yard"), (20, "tower")] {
        let (own, theirs) = (k(b"effe", &format!("{stem}\\own")), k(b"effe", &format!("{stem}\\theirs")));
        let (rifle, flash) = (k(b"weap", &format!("{stem}\\rifle")), k(b"effe", &format!("{stem}\\flash")));
        let scnr = k(b"scnr", &format!("levels\\{stem}"));
        let raw = [n; 100];
        let from = source(stem);
        s.put(&from, 1, &tag(&own, &[], Some(&raw)), hash(n)).unwrap();
        s.put(&from, 1, &tag(&theirs, &[], None), hash(n + 1)).unwrap();
        s.put(&from, 1, &tag(&flash, &[], None), hash(n + 2)).unwrap();
        s.put(&from, 1, &tag(&rifle, &[&flash], None), hash(n + 3)).unwrap();
        s.put(&from, 1, &tag(&scnr, &[&both, &own, &theirs, &rifle], None), hash(n + 4)).unwrap();
        s.add_level(LevelEntry {
            stem: stem.into(),
            kind: LevelKind::Multiplayer,
            source: SourceKind::Disc,
            sandbox: "halo1".into(),
            scenario: scnr,
            variants: BTreeMap::new(),
            info: LevelInfo::default(),
        })
        .unwrap();
        s.add_source(&from, &format!("{stem}.map"), &[n; 32], &[stem.into()]).unwrap();
    }
    s
}

fn theirs(key: &TagKey) -> bool {
    key.path.ends_with("theirs")
}

fn some(stems: &[&str]) -> BTreeSet<String> {
    stems.iter().map(|s| (*s).to_owned()).collect()
}

fn named(going: &Going) -> Vec<String> {
    let mut out: Vec<String> = going.copies.iter().map(|(k, _)| k.path.trim_start_matches("halo1\\").to_owned()).collect();
    out.sort();
    out
}

#[test]
fn only_what_nothing_else_reads_goes() {
    let d = tempfile::tempdir().unwrap();
    let s = store(d.path());
    let w = s.weigh(&theirs, &|_| Vec::new()).unwrap();
    let one = w.going(&some(&["yard"]));
    assert_eq!(named(&one), ["levels\\yard", "yard\\own"], "not the rifle, nor what a package names");
    let on_disk: u64 = one.files.iter().map(|f| std::fs::metadata(f).unwrap().len()).sum();
    assert_eq!(one.bytes, on_disk + 100, "with the raw file only it names");
    let all = w.going(&some(&["yard", "tower"]));
    assert_eq!(named(&all), ["both", "levels\\tower", "levels\\yard", "tower\\own", "yard\\own"]);
    assert!(all.bytes > one.bytes);
    assert_eq!(w.going(&BTreeSet::new()), Going::default());
}

#[test]
fn a_level_put_aside_still_holds_what_it_reads() {
    let d = tempfile::tempdir().unwrap();
    drop(store(d.path()));
    let root = d.path().join("tags");
    away::hide(G, &root, &["tower".to_owned()]).unwrap();
    let w = Store::open(&root).unwrap().weigh(&|_| false, &|_| Vec::new()).unwrap();
    assert_eq!(w.levels().collect::<Vec<_>>(), ["tower", "yard"]);
    assert!(!named(&w.going(&some(&["yard"]))).contains(&"both".to_owned()));
}

#[test]
fn a_level_given_back_can_be_converted_again() {
    let d = tempfile::tempdir().unwrap();
    let mut s = store(d.path());
    let pack = d.path().join("materials/yard-bsp0/pack.bin");
    std::fs::create_dir_all(pack.parent().unwrap()).unwrap();
    std::fs::write(&pack, [0u8; 50]).unwrap();
    let also = |stem: &str| if stem == "yard" { vec![pack.clone()] } else { Vec::new() };
    let w = s.weigh(&theirs, &also).unwrap();
    let went = s.give_back(&some(&["yard"]), &w).unwrap();
    assert!(went.files.contains(&pack) && went.files.iter().all(|f| !f.exists()));
    assert!(!d.path().join("materials/yard-bsp0").exists());

    let mut s = Store::open(d.path().join("tags")).unwrap();
    assert_eq!(s.level_names(), ["tower"]);
    assert!(away::freed(G, s.root()).contains("yard"));
    assert!(s.sources().iter().all(|s| s.name != "yard.map") && s.retry_level("yard"));
    let entry = s.level("tower").unwrap().clone();
    let read = tags::repo::closure(&mut s.view(&entry), std::slice::from_ref(&entry.scenario)).unwrap();
    assert!(read.missing.is_empty(), "the other is whole");
    let own = k(b"effe", "yard\\own");
    assert!(s.entries(&own).is_empty() && !s.entries(&k(b"weap", "yard\\rifle")).is_empty());
    s.put(&source("yard"), 1, &tag(&own, &[], None), hash(10)).unwrap();
    assert_eq!(s.entries(&own).len(), 1);
}

#[test]
fn a_stop_part_way_is_gone_on_from_and_takes_nothing_new() {
    let d = tempfile::tempdir().unwrap();
    let s = store(d.path());
    let (own, left) = (k(b"effe", "yard\\own"), d.path().join("tags/tags/halo1/yard/left.effe"));
    std::fs::write(&left, b"x").unwrap();
    let still = s.repo.path_of(&own, None);
    let list = format!("{}\n{}\nmaterials/yard-bsp0/gone.bin\n", s.short(&left).display(), s.short(&still).display());
    std::fs::write(s.dir().join(GOING), list).unwrap();
    s.finish_going().unwrap();
    assert!(!left.exists() && still.exists(), "one the index has is a level's again");
    assert!(!s.dir().join(GOING).exists());
}
