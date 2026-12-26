//! Another tag's grown block with blocks inside it
//! ([`Scenario::set_tag_trees`]), on the invented cache.
use std::io::Cursor;

use map::Map;

use crate::fixture::*;
use crate::save::{self, MapSource};
use crate::scenario::Scenario;
use crate::session::{GROWTH_OFF, GROWTH_REFUSAL};
use crate::{Error, Session, TagGrown, TreeGrown};

/// A pair in the weapon tag's payload (slot 2, at metadata `+0x1100`).
const PAIR: u32 = META + 0x1100 + 0x10;

fn open(bytes: Vec<u8>) -> Map<Cursor<Vec<u8>>> {
    Map::from_reader(Cursor::new(bytes)).unwrap()
}
fn read(bytes: Vec<u8>) -> Scenario {
    Scenario::read(&mut open(bytes)).unwrap()
}
fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// Two elements of 12 bytes, a value and a pair: the first holds one
/// element of 12, the same shape, whose pair names one word. Three levels.
fn tree() -> TreeGrown {
    let words: [u32; 10] = [
        0xa1, 1, 0x18, // element 0, its list at 0x18
        0xa2, 0, 0, // element 1, no list
        0xb1, 1, 0x24, // element 0's list, its own at 0x24
        0xc1,
    ];
    TreeGrown {
        root: PAIR,
        count: 2,
        bytes: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        rebase: vec![0x08, 0x20],
    }
}

fn refused(r: crate::Result<()>) -> &'static str {
    match r {
        Err(Error::Refused(why)) => why,
        other => panic!("not refused: {other:?}"),
    }
}

/// The fixture open in a session, with `room` bytes of tag memory free.
fn session(name: &str, room: u32) -> (Session, std::path::PathBuf) {
    let limit = map::writer::max_metadata_size(map::CacheType::Multiplayer).unwrap();
    let dir =
        std::env::temp_dir().join(format!("scenario-edit-trees-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("fixture.map");
    let mut b = fixture_at_end();
    b[0x1c..0x20].copy_from_slice(&(limit - room).to_le_bytes());
    std::fs::write(&path, b).unwrap();
    let mut ed = Session::new();
    ed.open(MapSource::file(&path)).unwrap();
    assert_eq!(ed.growth_room(), Some(i64::from(room)));
    (ed, dir)
}

#[test]
fn a_saved_tree_points_every_nested_pair_into_its_copy() {
    let src = fixture_at_end();
    let mut s = read(src.clone());
    s.set_tag_trees(vec![tree()]).unwrap();
    let mut out = Cursor::new(Vec::new());
    save::write_patched(&mut open(src.clone()), &s, &mut out).unwrap();
    let out = out.into_inner();
    let root = META_FILE + 0x1100 + 0x10;
    let copy = word(&out, root + 4);
    assert_eq!((word(&out, root), copy), (2, META + 0x2000));
    let at = src.len();
    assert_eq!(
        word(&out, at + 0x08),
        copy + 0x18,
        "the first element's list"
    );
    assert_eq!(word(&out, at + 0x20), copy + 0x24, "the list inside it");
    // Every other word is as it was given.
    for (i, given) in tree().bytes.chunks_exact(4).enumerate() {
        if ![0x08, 0x20].contains(&(i * 4)) {
            assert_eq!(&out[at + i * 4..at + i * 4 + 4], given, "word {i}");
        }
    }
    open(out).validate_checksum().unwrap();
}

#[test]
fn a_set_replaces_the_one_before_and_an_empty_one_clears_it() {
    let mut s = read(fixture_at_end());
    assert!(s.changes().is_empty());
    s.set_tag_trees(vec![tree()]).unwrap();
    let other = TreeGrown {
        root: PAIR + 0x10,
        ..tree()
    };
    s.set_tag_trees(vec![other.clone()]).unwrap();
    assert_eq!(s.tag_trees(), [other.clone()]);
    let c = s.changes();
    assert_eq!(c.tree_grown, [other]);
    assert!(!c.is_empty());
    assert_eq!(c.appended_bytes(), 0x1000);
    s.set_tag_trees(vec![]).unwrap();
    assert!(s.tag_trees().is_empty() && s.changes().is_empty());
    assert_eq!(s.changes().appended_bytes(), 0);
}

#[test]
fn a_tree_that_cannot_be_written_is_refused_and_changes_nothing() {
    let mut s = read(fixture_at_end());
    s.set_tag_trees(vec![tree()]).unwrap();
    let kept = vec![tree()];
    let refuse = |s: &mut Scenario, t: TreeGrown, why: &str| {
        let said = refused(s.set_tag_trees(vec![t]));
        assert!(said.contains(why), "{said}");
        assert_eq!(s.tag_trees(), kept);
    };
    let scnr = TreeGrown {
        root: META + SCNR as u32 + 0x10,
        ..tree()
    };
    refuse(&mut s, scnr, "belong to the Scenario tool");
    refuse(&mut s, TreeGrown { count: 0, ..tree() }, "no elements");
    refuse(
        &mut s,
        TreeGrown {
            bytes: vec![],
            rebase: vec![],
            ..tree()
        },
        "no elements",
    );
    // The last word of the bytes is the last a pointer can be.
    let len = tree().bytes.len() as u32;
    for at in [len - 3, len, u32::MAX] {
        refuse(
            &mut s,
            TreeGrown {
                rebase: vec![at],
                ..tree()
            },
            "past its bytes",
        );
    }
    // A pair a patch covers, and one a grown block without lists writes.
    let there = TreeGrown {
        root: PAIR + 0x40,
        ..tree()
    };
    s.set_tag_patches(vec![(there.root + 4, vec![1])]).unwrap();
    refuse(&mut s, there.clone(), "also patched");
    s.set_tag_patches(vec![]).unwrap();
    let grown = TagGrown {
        root: there.root + 4,
        count: 1,
        bytes: vec![0; 4],
    };
    s.set_tag_grown(vec![grown]).unwrap();
    refuse(&mut s, there.clone(), "written twice");
    s.set_tag_grown(vec![]).unwrap();
    s.set_tag_trees(vec![TreeGrown {
        rebase: vec![len - 4],
        ..there
    }])
    .unwrap();
}

#[test]
fn a_tree_makes_the_map_dirty_and_clearing_it_does_not() {
    let (mut ed, dir) = session("dirty", 0x10000);
    assert!(!ed.is_dirty());
    ed.set_tag_trees(vec![tree()]).unwrap();
    assert!(ed.is_dirty());
    assert_eq!(ed.tag_memory().unwrap().appended, 0x1000);
    ed.set_tag_trees(vec![]).unwrap();
    assert!(!ed.is_dirty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn with_no_room_the_trees_before_stay() {
    // Room for one page.
    let (mut ed, dir) = session("room", 0x1000);
    ed.set_tag_trees(vec![tree()]).unwrap();
    let big = TreeGrown {
        bytes: vec![0; 0x1000],
        rebase: vec![],
        ..tree()
    };
    assert_eq!(refused(ed.set_tag_trees(vec![big])), GROWTH_REFUSAL);
    assert_eq!(ed.scenario().unwrap().tag_trees(), [tree()]);
    // With growing off a set is refused, and clearing is not.
    ed.set_allow_growth(false);
    assert_eq!(refused(ed.set_tag_trees(vec![tree()])), GROWTH_OFF);
    assert_eq!(ed.scenario().unwrap().tag_trees(), [tree()]);
    ed.set_tag_trees(vec![]).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_block_moves_between_the_two_sets_in_one_call() {
    let (mut ed, dir) = session("move", 0x1000);
    let grown = TagGrown {
        root: PAIR,
        count: 1,
        bytes: vec![7; 12],
    };
    ed.set_tag_trees(vec![tree()]).unwrap();
    // The pair is the tree's: a grown block of its own is refused, and so
    // is one call that names it in both.
    let why = "written twice";
    assert!(refused(ed.set_tag_grown(vec![grown.clone()])).contains(why));
    assert!(refused(ed.set_tag_blocks(vec![grown.clone()], vec![tree()])).contains(why));
    let sets = |ed: &Session| {
        let s = ed.scenario().unwrap();
        (s.tag_grown().to_vec(), s.tag_trees().to_vec())
    };
    assert_eq!(sets(&ed), (vec![], vec![tree()]));
    ed.set_tag_blocks(vec![grown.clone()], vec![]).unwrap();
    assert_eq!(sets(&ed), (vec![grown.clone()], vec![]));
    ed.set_tag_blocks(vec![], vec![tree()]).unwrap();
    assert_eq!(sets(&ed), (vec![], vec![tree()]));
    // With no room neither set changes.
    let big = TagGrown {
        bytes: vec![0; 0x1000],
        ..grown
    };
    assert_eq!(refused(ed.set_tag_blocks(vec![big], vec![])), GROWTH_REFUSAL);
    assert_eq!(sets(&ed), (vec![], vec![tree()]));
    ed.set_allow_growth(false);
    assert_eq!(refused(ed.set_tag_blocks(vec![], vec![tree()])), GROWTH_OFF);
    ed.set_tag_blocks(vec![], vec![]).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}
