//! Bytes set beside another copy on the invented weapon of `tag_tests`:
//! speed 2.5, and two parts, a kit with 7 and none with 9.

use super::*;
use crate::app::tag_doc::BlockOp;
use crate::app::tag_structure::{self as structure, Command, Op};
use crate::app::tag_tests::{self, PARTS, WEAP, weap_id};

struct Temp(std::path::PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2studio-place-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn weapon(name: &str) -> (App, Temp) {
    let t = Temp::new(name);
    let (app, ..) = tag_tests::app(&t.0);
    (app, t)
}

fn list(app: &mut App, op: BlockOp) {
    structure::apply(&mut app.tags, &Command { tag: weap_id(), path: "parts".into(), op: Op::Block(op) }).unwrap();
}

fn map(app: &App) -> ByteMap {
    ByteMap::build(app.shown_tags(), weap_id())
}

/// Where the value of the first part is, from the tag's start.
const VALUE: u32 = PARTS - WEAP + 8;

/// The second part, moved up by the first's removal, is itself still.
#[test]
fn an_entry_that_moved_is_beside_itself() {
    let (mut app, _t) = weapon("moved");
    list(&mut app, BlockOp::Remove(0));
    let m = map(&app);
    assert_eq!(app.shown_tags().read(weap_id(), WEAP + VALUE, 4).unwrap(), 9u32.to_le_bytes());
    for against in [Against::Disc, Against::Saved] {
        let b = app.bytes_beside(&m, &against);
        assert_eq!(b.read(VALUE, 4).unwrap(), 9u32.to_le_bytes(), "{against:?}");
        let part = PARTS - WEAP..PARTS - WEAP + 0xc;
        assert!(!b.differs.iter().any(|(from, len)| *from < part.end && part.start < from + len), "{against:?}: {:?}", b.differs);
        assert!(b.differs.iter().any(|(from, _)| *from == 8), "its list is shorter");
    }
}

#[test]
fn an_entry_the_copy_lacks_differs_and_reads_as_nothing() {
    let (mut app, _t) = weapon("new");
    list(&mut app, BlockOp::Remove(1));
    app.checkpoint_add(weap_id(), "one").unwrap();
    list(&mut app, BlockOp::Duplicate(0));
    let m = map(&app);
    let second = PARTS - WEAP + 0xc;
    for against in [Against::Saved, Against::Kept("one".into())] {
        let b = app.bytes_beside(&m, &against);
        assert_eq!(b.read(second, 4), None, "{against:?}");
        assert_eq!(b.read(VALUE, 4).unwrap(), 7u32.to_le_bytes(), "{against:?}");
        assert!(b.differs.iter().any(|(from, len)| *from <= second && second + 0xc <= from + len), "{against:?}: {:?}", b.differs);
    }
}

/// A kept point has its own order of the entries.
#[test]
fn an_entry_is_beside_where_it_was_when_kept() {
    let (mut app, _t) = weapon("kept");
    list(&mut app, BlockOp::Remove(0));
    app.checkpoint_add(weap_id(), "second alone").unwrap();
    app.dispatch(crate::app::Action::Undo);
    let m = map(&app);
    let b = app.bytes_beside(&m, &Against::Kept("second alone".into()));
    assert_eq!(b.read(VALUE + 0xc, 4).unwrap(), 9u32.to_le_bytes(), "it was the first then");
    assert_eq!(b.read(VALUE, 4), None, "the first had been taken out");
    assert_eq!(app.bytes_beside(&m, &Against::Kept("gone".into())), Beside::default());
}

#[test]
fn runs_are_read_together_or_not_at_all() {
    let run = |from, bytes: Option<&[u8]>, len| Run { from, len, place: Place::Unsaid, then: bytes.map(<[u8]>::to_vec) };
    let b = Beside { runs: vec![run(0, Some(&[1, 2]), 2), run(2, Some(&[3, 4]), 2), run(4, None, 2)], differs: Vec::new() };
    assert_eq!(b.read(1, 2), Some(vec![2, 3]));
    assert_eq!(b.read(0, 4), Some(vec![1, 2, 3, 4]));
    assert_eq!(b.read(3, 2), None);
    assert_eq!(b.read(5, 4), None);
}
