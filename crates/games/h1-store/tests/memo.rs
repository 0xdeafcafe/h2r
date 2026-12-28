//! The conversion memo (docs/games/h1/asset-store.md, "Conversion memo"):
//! a hit gives the outcomes a conversion would, a stale entry is no hit,
//! the file outlives the store and drops other converters' lines. Invented
//! tags.

use h1_store::{
    Built, Converter, Fingerprint, LevelKind, MemoOut, Need, Outcome, Refs, Source, SourceKind, Store, key,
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

/// A map asked for nothing beside its fingerprint.
fn none(what: &str) -> Option<[u8; 32]> {
    panic!("asked for {what}")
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
    s.memo_put(Converter::Assets, fp(1), Vec::new(), outs.clone());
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
    let done = s.memo_apply(Converter::Assets, &fp(1), &b, &mut none).unwrap().expect("a hit");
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
        s.memo_apply(Converter::Assets, &fp(2), &b, &mut none).unwrap(),
        None,
        "an unknown fingerprint"
    );
}

#[test]
fn an_entry_whose_keys_the_store_lacks_from_its_inputs_is_no_hit() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, mut outs) = recorded(d.path(), &[built("x\\one", 1)]);
    outs[0].inputs = h1_store::Inputs::new(9).source(b"other").finish();
    s.memo_put(Converter::Assets, fp(3), Vec::new(), outs);
    assert_eq!(
        s.memo_apply(Converter::Assets, &fp(3), &source(SourceKind::Disc, "b"), &mut none)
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
    let done = s.memo_apply(Converter::Assets, &fp(1), &ce, &mut none).unwrap().expect("a hit");
    assert_eq!(done, [(t.tag.key.clone(), Outcome::DiscWins)]);
}

#[test]
fn the_memo_outlives_the_store_and_drops_other_converters_lines() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, outs) = recorded(d.path(), &[built("x\\one", 1)]);
    s.commit().unwrap();
    drop(s);
    let mut s = Store::open(d.path()).unwrap();
    assert_eq!(s.memo(Converter::Assets, &fp(1), &mut none), None, "outside an import nothing is read");
    s.start_import(RUN, false);
    assert_eq!(s.memo(Converter::Assets, &fp(1), &mut none), Some(outs.as_slice()));
    drop(s);
    let mut s = Store::open(d.path()).unwrap();
    s.start_import("12.14.6", false);
    assert_eq!(s.memo(Converter::Assets, &fp(1), &mut none), None);
    s.commit().unwrap();
    drop(s);
    let mut s = Store::open(d.path()).unwrap();
    s.start_import(RUN, false);
    assert_eq!(
        s.memo(Converter::Assets, &fp(1), &mut none),
        None,
        "the other converters' line is gone from the file"
    );
}

#[test]
fn outside_an_import_nothing_is_recorded() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Store::open(d.path()).unwrap();
    s.memo_put(Converter::Assets, fp(1), Vec::new(), Vec::new());
    s.start_import(RUN, false);
    assert_eq!(s.memo(Converter::Assets, &fp(1), &mut none), None);
    // A conversion that put nothing is a hit with nothing to put.
    s.memo_put(Converter::Assets, fp(2), Vec::new(), Vec::new());
    assert_eq!(
        s.memo_apply(Converter::Assets, &fp(2), &source(SourceKind::Disc, "a"), &mut none)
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
    assert_eq!(s.memo(Converter::Assets, &fp(1), &mut none), Some(outs.as_slice()));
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
    assert_eq!(s.memo(Converter::Assets, &fp(1), &mut none), None);
    s.commit().unwrap();
    drop(s);
    let mut s = Store::open(d.path()).unwrap();
    s.start_import(RUN, false);
    assert_eq!(s.memo(Converter::Assets, &fp(1), &mut none), None);
}

/// What each converter put for a tag of its own, under the converters `run`.
fn each(dir: &std::path::Path, run: &str) -> Store {
    let mut s = Store::open(dir).unwrap();
    s.start_import(run, false);
    for (n, c) in [(1, Converter::Assets), (2, Converter::Objects)] {
        s.trace_begin();
        s.put_built(&source(SourceKind::Disc, "a"), n.into(), &built(&format!("x\\{n}"), n)).unwrap();
        let outs = s.trace_end();
        s.memo_put(c, fp(n), Vec::new(), outs);
    }
    s.commit().unwrap();
    s
}

fn known(s: &Store) -> [bool; 2] {
    [(1, Converter::Assets), (2, Converter::Objects)].map(|(n, c)| s.memo(c, &fp(n), &mut none).is_some())
}

#[test]
fn raising_one_converter_redoes_what_it_made_and_no_more() {
    for (raised, left) in [("26.69.53", [true, false]), ("27.68.53", [false, true]), ("26.68.54", [true, true])] {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(known(&each(d.path(), "26.68.53")), [true, true]);
        let mut s = Store::open(d.path()).unwrap();
        s.start_import(raised, false);
        assert_eq!(known(&s), left, "{raised}");
        s.commit().unwrap();
        // Dropped from the file too: going back does not bring it back.
        let mut s = Store::open(d.path()).unwrap();
        s.start_import("26.68.53", false);
        assert_eq!(known(&s), left, "{raised}, and back");
    }
}

#[test]
fn an_older_line_with_one_version_for_all_is_that_version_of_each() {
    let d = tempfile::tempdir().unwrap();
    drop(each(d.path(), "26.68.53"));
    let file = d.path().join("halo1").join("memo");
    let new = std::fs::read_to_string(&file).unwrap();
    let old = new.replace("assets:26\t1/0", "26.68.53\t1").replace("objects:68\t1/0", "26.68.53\t1");
    assert_ne!(old, new);
    std::fs::write(&file, &old).unwrap();
    for (run, left) in [
        ("26.68.53", [true, true]),
        ("26.69.53", [true, false]),
        ("27.68.53", [false, true]),
        ("27.69.54", [false, false]),
    ] {
        let mut s = Store::open(d.path()).unwrap();
        assert!(s.memo_bad_lines().is_empty());
        s.start_import(run, false);
        assert_eq!(known(&s), left, "{run}");
        let texts = |c| s.memo_shared(c);
        let said = |on: bool| if on { vec!["26.68.53".to_owned()] } else { Vec::new() };
        assert_eq!([texts(Converter::Assets), texts(Converter::Objects)], left.map(said), "{run}");
    }
}

/// Two maps with other globals share a result that read none of the
/// difference, and each has its own of one that did.
#[test]
fn a_map_is_given_the_result_whose_needs_it_holds() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Store::open(d.path()).unwrap();
    s.start_import(RUN, false);
    let a = source(SourceKind::Disc, "a");
    let put = |s: &mut Store, n: u8, fill: u8, needs: &[(&str, u8)]| {
        s.trace_begin();
        s.put_built(&a, 1, &built(&format!("x\\{n}"), fill)).unwrap();
        let outs = s.trace_end();
        let needs = needs.iter().map(|(what, h)| Need { what: (*what).into(), hash: [*h; 32] }).collect();
        s.memo_put(Converter::Assets, fp(n), needs, outs.clone());
        outs
    };
    // A shader reading none of the globals; one reading a picture of them.
    let plain = put(&mut s, 1, 1, &[]);
    let night = put(&mut s, 2, 2, &[("picture", 7)]);
    let day = put(&mut s, 2, 3, &[("picture", 8)]);
    s.commit().unwrap();
    let mut s = Store::open(d.path()).unwrap();
    s.start_import(RUN, false);
    let map = |picture: Option<u8>| {
        move |what: &str| match what {
            "picture" => picture.map(|p| [p; 32]),
            _ => None,
        }
    };
    let of = |n: u8, picture| s.memo(Converter::Assets, &fp(n), &mut map(picture)).map(<[MemoOut]>::to_vec);
    for picture in [Some(7), Some(8), Some(9), None] {
        assert_eq!(of(1, picture), Some(plain.clone()));
    }
    assert_eq!(of(2, Some(7)), Some(night));
    assert_eq!(of(2, Some(8)), Some(day));
    assert_eq!(of(2, Some(9)), None, "a picture no result was made with");
    assert_eq!(of(2, None), None, "one that does not read");
}

/// A line that lost its needs would be served to every map.
#[test]
fn a_line_cut_off_before_its_needs_does_not_read() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Store::open(d.path()).unwrap();
    s.start_import(RUN, false);
    s.memo_put(Converter::Assets, fp(1), vec![Need { what: "picture".into(), hash: [7; 32] }], Vec::new());
    s.commit().unwrap();
    let file = d.path().join("halo1").join("memo");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, &text[..text.find("\tpicture").unwrap()]).unwrap();
    assert_eq!(Store::open(d.path()).unwrap().memo_bad_lines().len(), 1);
}

#[test]
fn a_step_traced_around_others_records_what_they_put_and_what_the_memo_gave() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, first) = recorded(d.path(), &[built("x\\one", 1)]);
    let a = source(SourceKind::Disc, "a");
    s.trace_begin();
    s.memo_apply(Converter::Assets, &fp(1), &a, &mut none).unwrap().unwrap();
    s.trace_begin();
    s.put_built(&a, 1, &built("x\\two", 2)).unwrap();
    let inner = s.trace_end();
    s.put_built(&a, 1, &built("x\\three", 3)).unwrap();
    let step = s.trace_end();
    assert_eq!(step.len(), 3);
    assert_eq!((&step[..1], &step[1..2]), (&first[..], &inner[..]));
    assert!(!s.tracing());
}
