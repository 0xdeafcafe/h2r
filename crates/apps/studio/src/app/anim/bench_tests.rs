//! What the Clip screen does to a clip, over the invented two-bone body of
//! `anim.*`'s own tests: `combat:idle` turns the arm (1) over three frames,
//! `combat:arm_over` lies on top.

use super::*;
use crate::api::anim::tests::anim_map;
use crate::app::tag_tests;

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-bench-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const ARM: usize = 1;

fn opened(t: &Temp) -> App {
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, anim_map(true), tags::registry::Registry::builtin());
    let tag = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"jmad").expect("the invented graph").id;
    app.dispatch(Action::SetAllowGrowth(true));
    app.clip_follow(tag);
    app
}

/// A new clip of ten frames, in front.
fn fresh(t: &Temp) -> (App, u64) {
    let mut app = opened(t);
    act(&mut app, &Act::New { name: "wave".to_owned(), frames: 10 });
    let doc = app.clip_showing().unwrap().doc.unwrap();
    (app, doc)
}

fn act(app: &mut App, act: &Act) -> String {
    app.clip_act(act).unwrap_or_else(|e| panic!("{act:?}: {e}"))
}

fn frames(app: &App, doc: u64, kind: Kind) -> Vec<usize> {
    app.anim_doc(doc).unwrap().keys(ARM, kind).iter().map(|k| k.frame).collect()
}

fn put(app: &mut App, frame: usize, x: f32) {
    app.anim.bench.head.scrub(frame as f32, 10);
    act(app, &Act::Put { bone: Bone::Number(ARM), tool: Tool::Turn, to: vec![x, 0.0, 0.0] });
}

fn degrees(app: &App, doc: u64, frame: usize) -> f32 {
    let value = app.anim_doc(doc).unwrap().value_at(ARM, Kind::Rotation, frame as f32).unwrap();
    grab::shown(Kind::Rotation, value, None)[0]
}

#[test]
fn a_graph_opens_on_its_first_clip_and_stays_on_the_one_picked() {
    let t = Temp::new("opens");
    let mut app = opened(&t);
    let s = app.clip_showing().unwrap();
    assert_eq!((s.clip, s.frames, s.model.is_some()), (Clip::Retail(0), 3, true));
    app.clip_pick(Clip::Retail(1));
    app.clip_follow(s.tag);
    let over = app.clip_showing().unwrap();
    assert_eq!((over.clip, over.overlay(), over.base), (Clip::Retail(1), true, Some(0)), "an overlay is seen over a clip");
}

#[test]
fn a_bone_that_is_turned_keys_itself_at_the_playhead() {
    let t = Temp::new("turned");
    let (mut app, doc) = fresh(&t);
    put(&mut app, 0, 0.0);
    put(&mut app, 6, 40.0);
    assert_eq!(frames(&app, doc, Kind::Rotation), [0, 6]);
    assert!((degrees(&app, doc, 6) - 40.0).abs() < 0.1, "{}", degrees(&app, doc, 6));
    assert!((degrees(&app, doc, 3) - 20.0).abs() < 0.5, "half way there: {}", degrees(&app, doc, 3));
}

#[test]
fn with_key_as_i_go_off_a_turn_is_for_the_whole_clip() {
    let t = Temp::new("whole");
    let (mut app, doc) = fresh(&t);
    put(&mut app, 0, 0.0);
    put(&mut app, 6, 40.0);
    app.anim.bench.hands.key_as_i_go = false;
    put(&mut app, 6, 50.0);
    assert_eq!(frames(&app, doc, Kind::Rotation), [0, 6], "no key more");
    assert!((degrees(&app, doc, 0) - 10.0).abs() < 0.1, "the first goes with it: {}", degrees(&app, doc, 0));
    app.anim.bench.head.scrub(3.0, 10);
    act(&mut app, &Act::Put { bone: Bone::Number(ARM), tool: Tool::Move, to: vec![2.0, 0.0, 0.0] });
    assert_eq!(frames(&app, doc, Kind::Translation), [0], "one that had none is held from the start");
}

#[test]
fn a_drag_is_one_step_of_undo_and_the_next_is_another() {
    let t = Temp::new("drag");
    let (mut app, doc) = fresh(&t);
    let s = app.clip_showing().unwrap();
    for x in [1.0, 2.0, 3.0] {
        app.clip_put(&s, "gizmo", &[(ARM, Kind::Translation, [x, 0.0, 0.0, 0.0])], false).unwrap();
        assert!(app.clip_goes_on("gizmo"));
    }
    app.clip_let_go();
    app.clip_put(&s, "gizmo", &[(ARM, Kind::Translation, [9.0, 0.0, 0.0, 0.0])], false).unwrap();
    app.clip_let_go();
    let clip = app.anim_doc_mut(doc).unwrap();
    assert_eq!(clip.step_label(), Some("Move arm"));
    assert!(clip.undo());
    assert_eq!(clip.key(ARM, Kind::Translation, 0).unwrap().value[0], 3.0);
    assert!(clip.undo());
    assert!(clip.keys(ARM, Kind::Translation).is_empty() && !clip.can_undo());
}

#[test]
fn key_with_nothing_picked_keys_the_whole_body() {
    let t = Temp::new("key");
    let (mut app, doc) = fresh(&t);
    assert_eq!(act(&mut app, &Act::Key {}), "Keyed the whole body at frame 0");
    let clip = app.anim_doc(doc).unwrap();
    assert!((0..2).all(|n| clip.key(n, Kind::Rotation, 0).is_some()));
    let place = clip.key(0, Kind::Translation, 0);
    assert!(place.is_some(), "and where he stands");
    assert!(clip.key(ARM, Kind::Translation, 0).is_none(), "a bone's own place is the model's");
}

#[test]
fn an_act_is_done_to_what_is_picked() {
    let t = Temp::new("picked");
    let (mut app, doc) = fresh(&t);
    for f in [0, 2, 4, 6, 8] {
        put(&mut app, f, f as f32);
    }
    assert!(app.clip_act(&Act::Clear {}).is_err(), "no bone is picked");
    app.anim.bench.pick_bone(Some(ARM));
    act(&mut app, &Act::Thin {});
    assert_eq!(frames(&app, doc, Kind::Rotation), [0, 4, 8]);
    app.anim.bench.keys = BTreeSet::from([(ARM, Kind::Rotation, 4)]);
    act(&mut app, &Act::Between { shape: Interp::Step });
    assert_eq!(app.anim_doc(doc).unwrap().key(ARM, Kind::Rotation, 4).unwrap().interp, Interp::Step);
    act(&mut app, &Act::Shift { by: 2 });
    assert_eq!(frames(&app, doc, Kind::Rotation), [0, 6, 8]);
    assert_eq!(app.anim.bench.keys, BTreeSet::from([(ARM, Kind::Rotation, 6)]), "still picked where it went");
    act(&mut app, &Act::Unkey {});
    assert_eq!(frames(&app, doc, Kind::Rotation), [0, 8]);
    act(&mut app, &Act::Clear {});
    assert!(frames(&app, doc, Kind::Rotation).is_empty());
}

#[test]
fn keys_are_copied_to_the_playhead() {
    let t = Temp::new("copied");
    let (mut app, doc) = fresh(&t);
    put(&mut app, 0, 5.0);
    put(&mut app, 2, 25.0);
    assert!(app.clip_act(&Act::Paste { across: false }).is_err(), "nothing is copied yet");
    app.anim.bench.keys = BTreeSet::from([(ARM, Kind::Rotation, 0), (ARM, Kind::Rotation, 2)]);
    act(&mut app, &Act::Copy {});
    app.anim.bench.head.scrub(5.0, 10);
    act(&mut app, &Act::Paste { across: false });
    assert_eq!(frames(&app, doc, Kind::Rotation), [0, 2, 5, 7]);
    assert!((degrees(&app, doc, 7) - 25.0).abs() < 0.1);
    app.anim.bench.head.scrub(9.0, 10);
    act(&mut app, &Act::Paste { across: false });
    assert_eq!(frames(&app, doc, Kind::Rotation), [0, 2, 5, 7, 9], "what is past the end stays out");
    let why = app.clip_act(&Act::Paste { across: true }).unwrap_err();
    assert_eq!(why, "None of them has a bone on the other side");
}

#[test]
fn a_clip_gets_longer_at_its_end_and_shorter_from_it() {
    let t = Temp::new("length");
    let (mut app, doc) = fresh(&t);
    put(&mut app, 0, 0.0);
    put(&mut app, 9, 90.0);
    act(&mut app, &Act::Length { frames: 20 });
    assert_eq!(app.anim_doc(doc).unwrap().frames(), 20);
    assert!((degrees(&app, doc, 19) - 90.0).abs() < 0.5, "it holds its last pose");
    act(&mut app, &Act::Length { frames: 5 });
    assert_eq!(app.anim_doc(doc).unwrap().frames(), 5);
    assert!((degrees(&app, doc, 4) - 40.0).abs() < 1.0, "{}", degrees(&app, doc, 4));
    for bad in [0, LONGEST + 1] {
        assert!(app.clip_act(&Act::Length { frames: bad }).is_err());
    }
}

#[test]
fn a_moment_is_the_graphs_and_a_new_clip_has_none_yet() {
    let t = Temp::new("moment");
    let mut app = opened(&t);
    act(&mut app, &Act::Moment { starts: Starts::Event(2), frame: Some(1) });
    let tag = app.clip_graph().unwrap();
    app.clip_follow(tag);
    let events = app.clip_graph_read().unwrap().clips[0].events.clone();
    assert_eq!((events.len(), events[0].frame, &events[0].what), (1, 1, &What::Frame(2)));
    act(&mut app, &Act::MoveMoment { list: EventList::Frame, index: 0, frame: 2 });
    app.clip_follow(tag);
    assert_eq!(app.clip_graph_read().unwrap().clips[0].events[0].frame, 2);
    act(&mut app, &Act::New { name: "wave".to_owned(), frames: 10 });
    let why = app.clip_act(&Act::Moment { starts: Starts::Event(2), frame: None }).unwrap_err();
    assert!(why.contains("once it is saved"), "{why}");
}

#[test]
fn a_new_clip_has_a_name_and_a_time_it_plays() {
    let t = Temp::new("plays");
    let (mut app, doc) = fresh(&t);
    act(&mut app, &Act::Name { name: "salute".to_owned() });
    assert_eq!(app.anim_doc_info(doc).unwrap().name, "salute");
    act(&mut app, &Act::Plays { doing: None, holding: Some("rifle".to_owned()), weapon: None, when: Some("salute".to_owned()) });
    let place = app.clip_placement(doc);
    assert_eq!((place.class.as_str(), place.action.as_str()), ("rifle", "salute"));
    assert_eq!(place.mode, DraftPlacement::default().mode, "what is not said stays");
    let tag = app.clip_graph().unwrap();
    assert!(app.anim_undo_in(tag));
    assert_eq!(app.clip_placement(doc), DraftPlacement::default());
    assert!(app.anim_redo_in(tag, 0));
    assert_eq!(app.clip_placement(doc), place);
    app.clip_pick(Clip::Retail(0));
    assert!(app.clip_act(&Act::Name { name: "mine".to_owned() }).is_err(), "the game's own keeps its name");
}

#[test]
fn playback_undo_goes_in_order_with_the_keys() {
    let t = Temp::new("playback-undo");
    let (mut app, doc) = fresh(&t);
    let tag = app.clip_graph().unwrap();
    act(&mut app, &Act::Playback { kind: ClipKind::Overlay });
    assert_eq!(app.anim_doc_info(doc).unwrap().kind, "overlay");
    act(&mut app, &Act::Key {});
    assert!(app.clip_act(&Act::Playback { kind: ClipKind::Base }).is_err());
    assert!(app.anim_undo_in(tag));
    assert_eq!(app.anim_doc_info(doc).unwrap().kind, "overlay");
    assert!(app.anim_doc(doc).unwrap().channels().next().is_none());
    assert!(app.anim_undo_in(tag));
    assert_eq!(app.anim_doc_info(doc).unwrap().kind, "base");
    assert!(app.anim_redo_in(tag, 0));
    assert_eq!(app.anim_doc_info(doc).unwrap().kind, "overlay");
    assert!(app.anim_redo_in(tag, app.anim_step_serial(tag).unwrap()));
    assert!(app.anim_doc(doc).unwrap().channels().next().is_some());
}

#[test]
fn an_act_reads_from_what_an_agent_writes() {
    let read = |text: &str| serde_json::from_str::<Act>(text).unwrap_or_else(|e| panic!("{text}: {e}"));
    assert_eq!(read(r#"{"do":"key"}"#), Act::Key {});
    assert_eq!(read(r#"{"do":"paste"}"#), Act::Paste { across: false });
    assert_eq!(read(r#"{"do":"put","bone":"arm","tool":"turn","to":[10,0,0]}"#), Act::Put { bone: Bone::Name("arm".to_owned()), tool: Tool::Turn, to: vec![10.0, 0.0, 0.0] });
    assert_eq!(read(r#"{"do":"moment","starts":{"sound":"sound\\step"}}"#), Act::Moment { starts: Starts::Sound("sound\\step".to_owned()), frame: None });
    assert_eq!(read(r#"{"do":"edit","edit":{"do":"mirror"}}"#), Act::Edit { edit: ClipEdit::Mirror {} });
    assert!(serde_json::from_str::<Act>(r#"{"do":"key","frame":3}"#).is_err(), "what it does not take is refused");
}
