//! Whole tags read from the draft and written back, on the invented map
//! of `api::effect`'s tests: two effects and two weapons.

use std::path::{Path, PathBuf};

use ::effect_edit::{CurveId, CurveName, Edit, EffectTag, ItemId, List, Shape};

use super::*;
use crate::api::effect::tests::burst_map;
use crate::app::{Action, tag_tests};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-tagrecord-{tag}-{}", std::process::id()));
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

fn open(t: &Path) -> App {
    let (mut app, ..) =
        tag_tests::app_with_registry(t, burst_map(), tags::registry::Registry::builtin());
    app.dispatch(Action::SetAllowGrowth(true));
    app
}

fn find(app: &App, name: &str) -> TagId {
    tag_api::find_tag(&app.tags, name).unwrap_or_else(|| panic!("no {name}"))
}

/// Edits an effect whole, and says what it should be.
fn edit(app: &mut App, tag: TagId, edits: &[Edit]) -> EffectTag {
    app.edit_loose(tag, "edits".into(), None, |loose| {
        let mut effect = EffectTag::open(loose).unwrap();
        for e in edits {
            effect.apply(e).unwrap();
        }
        Ok((effect.write().unwrap(), effect))
    })
    .unwrap()
}

fn decoded(tag: &LooseTag) -> Record {
    defs::decode(definition(tag.key.group).unwrap(), tag).unwrap()
}

/// Whether the draft's tag is `want`, field by field.
fn assert_is(app: &App, tag: TagId, want: &EffectTag) {
    let want = want.write().unwrap();
    let def = definition(want.key.group).unwrap();
    let now = app.loose_tag(tag).unwrap();
    let off = defs::diff(def, &decoded(&want), &decoded(&now));
    assert!(off.is_empty(), "{off:?}");
}

#[test]
fn a_tag_written_as_it_was_changes_nothing() {
    let t = Temp::new("same");
    let mut app = open(&t.0);
    for name in [
        r"effe:invented\burst",
        r"effe:invented\plume",
        r"weap:invented\rifle",
        r"weap:invented\pistol",
    ] {
        let tag = find(&app, name);
        let whole = app.loose_tag(tag).unwrap();
        write(&mut app.tags, tag, &whole).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    assert_eq!((app.tags.undo_len(), app.tags.patches()), (0, Vec::new()));
}

/// What a tag was is read whole, its lists where they were.
#[test]
fn a_tag_is_read_as_it_was_saved_beside_what_it_is() {
    let t = Temp::new("before");
    let mut app = open(&t.0);
    let tag = find(&app, r"effe:invented\burst");
    let was = app.loose_tag(tag).unwrap();
    edit(&mut app, tag, &[Edit::MoveEvent { event: 0, to: 1 }]);
    let def = definition(was.key.group).unwrap();
    let same = |a: &LooseTag, b: &LooseTag| defs::diff(def, &decoded(a), &decoded(b)).is_empty();
    assert!(!same(&was, &app.loose_tag(tag).unwrap()));
    for state in [State::Saved, State::Disc] {
        let before = loose_in(&app.tags, tag, state).unwrap();
        assert!(same(&was, &before), "{state:?}");
    }
}

/// The game has tags no longer than their root: they are edited as any other,
/// and have none of what only a tag from another game has.
#[test]
fn a_tag_as_short_as_the_games_shortest_is_edited() {
    let t = Temp::new("short");
    let app = open(&t.0);
    let tag = find(&app, r"weap:invented\rifle");
    let entry = app.tags.tag(tag).unwrap();
    assert_eq!(entry.access, crate::app::tag_doc::Access::Edit);
    let def = definition(entry.group).unwrap();
    let layout = app.tags.layout(tag).unwrap();
    assert!(layout.size < def.size && layout.size == def.retail.unwrap());
    assert!(layout.fields.iter().all(|f| f.name != "extension_signature"));
    tag_api::resolve(&app.tags, tag, "h3_triggers").unwrap_err();
}

/// A list's entries move, go and come with the lists and curves in them,
/// and one undo leaves nothing behind.
#[test]
fn entries_move_with_everything_inside_them() {
    let t = Temp::new("move");
    let mut app = open(&t.0);
    let tag = find(&app, r"effe:invented\burst");
    let first = |index| ItemId {
        event: 0,
        list: List::Particles,
        index,
    };
    let want = edit(&mut app, tag, &[Edit::MoveEvent { event: 0, to: 1 }]);
    assert_is(&app, tag, &want);
    let want = edit(
        &mut app,
        tag,
        &[
            Edit::AddEmitter {
                item: first(0),
                like: Some(0),
            },
            Edit::AddEvent {
                before: 0,
                wait: 0.5,
                length: 0.5,
            },
        ],
    );
    assert_is(&app, tag, &want);
    let want = edit(
        &mut app,
        tag,
        &[Edit::RemoveEvent {
            event: 2,
            hold: false,
        }],
    );
    assert_is(&app, tag, &want);
    assert_eq!(app.tags.undo_len(), 3);
    for _ in 0..3 {
        app.dispatch(Action::Undo);
    }
    assert!(app.tags.patches().is_empty(), "{:x?}", app.tags.patches());
    assert!(app.tags.grown().is_empty() && app.tags.grown_trees().is_empty());
}

/// The game's maps keep equal lists once, for several tags. An edit of one
/// of them leaves the others' alone.
#[test]
fn a_list_another_tag_holds_gets_room_of_its_own() {
    let t = Temp::new("shared");
    let mut app = open(&t.0);
    let (burst, plume) = (
        find(&app, r"effe:invented\burst"),
        find(&app, r"effe:invented\plume"),
    );
    let pair = |app: &App, tag| {
        let (at, _, f) = tag_api::resolve(&app.tags, tag, "events[0].particle_systems").unwrap();
        at + f.offset
    };
    // The smoke's one particle system becomes the first of the explosion's.
    let (from, to) = (pair(&app, burst), pair(&app, plume));
    let (_, systems) = app.tags.pair(burst, from).unwrap();
    app.tags
        .write(TagWrite {
            tag: plume,
            address: to,
            bytes: [1u32.to_le_bytes(), systems.to_le_bytes()].concat(),
            label: "share".into(),
            merge: None,
        })
        .unwrap();
    let was = app.loose_tag(burst).unwrap();
    let item = ItemId {
        event: 0,
        list: List::Particles,
        index: 0,
    };
    let at = CurveId {
        item,
        emitter: Some(0),
        curve: CurveName::Size,
    };
    let shape = Shape::number(3.0);
    let want = edit(&mut app, plume, &[Edit::Curve { at, shape }]);
    assert_is(&app, plume, &want);
    assert_ne!(app.tags.pair(plume, to).unwrap().1, systems);
    assert!(app.loose_tag(burst).unwrap() == was);
}
