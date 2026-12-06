//! The conversion memo (docs/games/h1/asset-store.md, "Conversion memo"):
//! a hit gives the outcomes a conversion would, a stale entry is no hit,
//! the file outlives the store and drops other converters' lines. Invented
//! tags.

use h1_store::{
    Built, Fingerprint, LevelKind, MemoOut, Outcome, Refs, Source, SourceKind, Store, key,
};
use map::FourCC;
use map::build::Block;

const RUN: &str = "11.14.6";

fn source(kind: SourceKind, stem: &str) -> Source {
    Source {
        kind,
        stem: stem.into(),
        level: LevelKind::Multiplayer,
        file: None,
    }
}

fn built(path: &str, fill: u8) -> Built {
    let me = key::key(FourCC(*b"bitm"), path).unwrap();
    let root = Block::new(vec![fill; 16]);
    Built::new(me, &root, &[], None, &Refs::new(), None).unwrap()
}

fn fp(n: u8) -> Fingerprint {
    Fingerprint([n; 32])
}

/// A store with an import running, `tags` put from the disc's `a` while
/// tracing, and what they put recorded under `fp(1)`.
fn recorded(dir: &std::path::Path, tags: &[Built]) -> (Store, Vec<MemoOut>) {
    let mut s = Store::open(dir).unwrap();
    s.start_import(RUN, false);
    s.trace_begin();
    for b in tags {
        assert_eq!(
            s.put_built(&source(SourceKind::Disc, "a"), 1, b).unwrap(),
            Outcome::New
        );
    }
    let outs = s.trace_end();
    s.memo_put(fp(1), outs.clone());
    (s, outs)
}

#[test]
fn tracing_records_each_tag_handed_to_the_store_in_order() {
    let d = tempfile::tempdir().unwrap();
    let tags = [built("x\\one", 1), built("x\\two", 2)];
    let (mut s, outs) = recorded(d.path(), &tags);
    let keys: Vec<_> = outs.iter().map(|o| o.key.clone()).collect();
    assert_eq!(keys, [tags[0].tag.key.clone(), tags[1].tag.key.clone()]);
    let encoded = tags::repo::format::encode(&tags[0].tag);
    assert_eq!(
        outs[0].content,
        tags::repo::sha256(&encoded),
        "the stored bytes' hash"
    );
    assert_ne!(outs[0].content, outs[1].content);
    // Not tracing: nothing is recorded.
    s.put_built(&source(SourceKind::Disc, "b"), 1, &built("x\\three", 3))
        .unwrap();
    assert!(s.trace_end().is_empty());
}

#[test]
fn a_hit_gives_the_outcomes_a_conversion_would_and_converts_nothing() {
    let d = tempfile::tempdir().unwrap();
    let tags = [built("x\\one", 1), built("x\\two", 2)];
    let (mut s, _) = recorded(d.path(), &tags);
    let b = source(SourceKind::Disc, "b");
    let done = s.memo_apply(&fp(1), &b).unwrap().expect("a hit");
    // What converting again would have given.
    let other = tempfile::tempdir().unwrap();
    let (mut again, _) = recorded(other.path(), &tags);
    let converted: Vec<_> = tags
        .iter()
        .map(|t| (t.tag.key.clone(), again.put_built(&b, 1, t).unwrap()))
        .collect();
    assert_eq!(done, converted);
    assert!(
        done.iter()
            .all(|(_, o)| *o == Outcome::Reused { variant: None })
    );
    assert_eq!(
        s.memo_apply(&fp(2), &b).unwrap(),
        None,
        "an unknown fingerprint"
    );
}

#[test]
fn an_entry_whose_keys_the_store_lacks_from_its_inputs_is_no_hit() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, mut outs) = recorded(d.path(), &[built("x\\one", 1)]);
    outs[0].inputs = h1_store::Inputs::new(9).source(b"other").finish();
    s.memo_put(fp(3), outs);
    assert_eq!(
        s.memo_apply(&fp(3), &source(SourceKind::Disc, "b"))
            .unwrap(),
        None
    );
}

#[test]
fn a_disc_key_a_community_map_reaches_through_the_memo_stays_the_discs() {
    let d = tempfile::tempdir().unwrap();
    let t = built("x\\one", 1);
    let (mut s, _) = recorded(d.path(), std::slice::from_ref(&t));
    let ce = source(SourceKind::CustomEdition, "c");
    let done = s.memo_apply(&fp(1), &ce).unwrap().expect("a hit");
    assert_eq!(done, [(t.tag.key.clone(), Outcome::DiscWins)]);
}

#[test]
fn the_memo_outlives_the_store_and_drops_other_converters_lines() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, outs) = recorded(d.path(), &[built("x\\one", 1)]);
    s.commit().unwrap();
    drop(s);
    let mut s = Store::open(d.path()).unwrap();
    assert_eq!(s.memo(&fp(1)), None, "outside an import nothing is read");
    s.start_import(RUN, false);
    assert_eq!(s.memo(&fp(1)), Some(outs.as_slice()));
    drop(s);
    let mut s = Store::open(d.path()).unwrap();
    s.start_import("12.14.6", false);
    assert_eq!(s.memo(&fp(1)), None);
    s.commit().unwrap();
    drop(s);
    let mut s = Store::open(d.path()).unwrap();
    s.start_import(RUN, false);
    assert_eq!(
        s.memo(&fp(1)),
        None,
        "the other converters' line is gone from the file"
    );
}

#[test]
fn outside_an_import_nothing_is_recorded() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Store::open(d.path()).unwrap();
    s.memo_put(fp(1), Vec::new());
    s.start_import(RUN, false);
    assert_eq!(s.memo(&fp(1)), None);
    // A conversion that put nothing is a hit with nothing to put.
    s.memo_put(fp(2), Vec::new());
    assert_eq!(
        s.memo_apply(&fp(2), &source(SourceKind::Disc, "a"))
            .unwrap(),
        Some(Vec::new())
    );
}

#[test]
fn a_memo_line_that_does_not_read_is_named_and_left_out() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, outs) = recorded(d.path(), &[built("x\\one", 1)]);
    s.commit().unwrap();
    drop(s);
    let file = d.path().join("halo1").join("memo");
    let mut text = std::fs::read_to_string(&file).unwrap();
    // A second line cut off mid-write.
    let cut = text.clone();
    text.push_str(&cut[..cut.len() / 2]);
    std::fs::write(&file, text).unwrap();
    let mut s = Store::open(d.path()).unwrap();
    assert_eq!(s.memo_bad_lines().len(), 1, "{:?}", s.memo_bad_lines());
    assert!(
        s.memo_bad_lines()[0].contains("line 2"),
        "{:?}",
        s.memo_bad_lines()
    );
    s.start_import(RUN, false);
    assert_eq!(s.memo(&fp(1)), Some(outs.as_slice()));
    s.commit().unwrap();
    drop(s);
    assert_eq!(
        Store::open(d.path()).unwrap().memo_bad_lines().len(),
        0,
        "written again whole"
    );
}

#[test]
fn clearing_the_memo_empties_its_file() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, _) = recorded(d.path(), &[built("x\\one", 1)]);
    s.commit().unwrap();
    s.memo_clear();
    assert_eq!(s.memo(&fp(1)), None);
    s.commit().unwrap();
    drop(s);
    let mut s = Store::open(d.path()).unwrap();
    s.start_import(RUN, false);
    assert_eq!(s.memo(&fp(1)), None);
}
