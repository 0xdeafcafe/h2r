//! The kept base against a fresh read of the invented map: the same tags,
//! the same canonical lines, the same resource bytes.

use std::io::Cursor;

use map::{FourCC, Map};
use tag_repo_build::SharedFiles;
use tags::repo::{RawRes, canonical, closure};
use tags::schema::Schema;

use super::*;

/// The fixture's bitmaps, which hold raw resources.
fn roots() -> Vec<TagKey> {
    [
        r"shaders\default_bitmaps\bitmaps\default_vector",
        r"shaders\default_bitmaps\bitmaps\color_white",
        r"rasterizer\linear_corner_fade",
    ]
    .into_iter()
    .map(|p| TagKey::new(FourCC(*b"bitm"), p))
    .collect()
}

/// Tags by key with their canonical lines, and raw resources by hash with
/// their bytes.
type Walk = (Vec<(TagKey, Vec<String>)>, Vec<([u8; 32], Vec<u8>)>);

/// The closure from [`roots`] through `src`, and each raw resource as
/// `src` gives it.
fn walk(src: &mut dyn TagSource) -> Walk {
    let c = closure(src, &roots()).unwrap();
    assert!(c.missing.is_empty(), "{:?}", c.missing);
    let raws: Vec<RawRes> = c.tags.iter().filter_map(|t| t.tree()).flat_map(|t| t.raws.clone()).collect();
    let bytes = raws.iter().map(|r| (r.hash, src.raw(r).unwrap())).collect();
    (c.tags.iter().map(|t| (t.key.clone(), canonical(t))).collect(), bytes)
}

#[test]
fn a_kept_base_gives_the_same_closure_as_a_fresh_read() {
    let bytes = crate::fixture::fixture(0);
    let schema = Schema::builtin();
    let open = || Map::from_reader(Cursor::new(bytes.clone())).unwrap();

    let mut none = SharedFiles::default();
    let plain = walk(&mut MapSource::new(schema, open(), &mut none).unwrap());
    assert!(plain.0.len() >= roots().len());
    assert!(!plain.1.is_empty(), "the bitmaps hold raw resources");

    // A memo of its own, not the process's.
    let memo: Arc<Mutex<Memo>> = Arc::default();
    let mut none = SharedFiles::default();
    let mut src = MapSource::new(schema, open(), &mut none).unwrap();
    let cold = walk(&mut Memoised::new(&mut src, memo.clone()));
    assert_eq!(cold, plain);
    assert_eq!(lock(&memo).len(), plain.0.len());

    // A source opened again over the same file: every tag from the memo,
    // every resource read by its place, nothing extracted or hashed.
    let mut none = SharedFiles::default();
    let mut src = MapSource::new(schema, open(), &mut none).unwrap();
    let warm = walk(&mut Memoised::new(&mut src, memo.clone()));
    assert_eq!(warm, plain);
    assert!(plain.1.iter().all(|(hash, _)| src.raw_place(hash).is_none()));
}

#[test]
fn a_base_is_known_by_its_bytes() {
    let map = vec![7u8; 1000];
    let shared = vec![9u8; 77];
    let id = BaseId::of([("court", &map[..]), ("shared", &shared[..])]);
    assert_eq!(id, BaseId::of([("court", &map[..]), ("shared", &shared[..])]));
    let mut changed = map.clone();
    changed[999] = 8;
    assert_ne!(id, BaseId::of([("court", &changed[..]), ("shared", &shared[..])]));
    assert_ne!(id, BaseId::of([("court", &map[..999]), ("shared", &shared[..])]));
    assert_ne!(id, BaseId::of([("lockout", &map[..]), ("shared", &shared[..])]));
    assert_ne!(id, BaseId::of([("court", &map[..])]));
}

#[test]
fn the_process_keeps_the_last_bases() {
    let id = |n: u8| BaseId::of([("memo test", &[n][..])]);
    let first = memo_for(id(1));
    assert!(Arc::ptr_eq(&first, &memo_for(id(1))));
    for n in 2..=(KEEP as u8 + 1) {
        memo_for(id(n));
    }
    assert!(!Arc::ptr_eq(&first, &memo_for(id(1))), "the oldest base goes");
}
