//! A line's words and its mouth over the invented sound (a 52-tick curve on
//! its first take, none on its second).
use serde_json::json;

use super::*;
use crate::api::sound::tests::mouth_map;
use crate::app::shell_tests::Temp;
use crate::app::{Action, Doc, tag_tests};

const TICKS: usize = 52;

/// The invented sound on the bench.
fn bench(t: &Temp) -> App {
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, mouth_map(), tag_tests::registry());
    app.audition.headless = true;
    let id = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"snd!").expect("the invented sound").id;
    app.lips_follow(id);
    app
}

fn shown(app: &mut App) -> Arc<Showing> {
    match app.lips_front() {
        Front::Here(s) => s,
        other => panic!("a line is shown: {other:?}"),
    }
}

fn act(app: &mut App, act: serde_json::Value) -> Result<String, String> {
    let act: Act = serde_json::from_value(act).unwrap();
    app.lips_act(&act)
}

fn undo(app: &mut App) {
    let id = app.lips_sound().unwrap();
    app.dispatch(Action::UndoDoc(Doc::Tag(id)));
}

#[test]
fn a_line_opens_on_the_take_that_has_a_mouth_with_the_curve_it_came_with() {
    let t = Temp::new("lips-open");
    let mut app = bench(&t);
    let s = shown(&mut app);
    assert_eq!((s.take, s.takes.clone(), s.ticks()), ((0, 0), vec![(0, 0)], TICKS));
    assert_eq!((s.sheet.by, s.sheet.words.len()), (By::Sound, 0), "nothing in the level says its words");
    assert_eq!(s.why, None);
    assert!(s.length > 1.7 && s.wave.is_ok());
    app.lips.show((0, 1));
    assert!(matches!(app.lips_front(), Front::Silent));
}

#[test]
fn words_are_fitted_as_they_are_written_and_the_mouth_follows_once_it_is_theirs() {
    let t = Temp::new("lips-words");
    let mut app = bench(&t);
    let came = shown(&mut app).curve.clone();
    assert!(act(&mut app, json!({"do": "from_words"})).is_err(), "there are none");
    act(&mut app, json!({"do": "words", "text": "Open up"})).unwrap();
    let s = shown(&mut app);
    assert_eq!(s.sheet.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["Open", "up"]);
    assert_eq!(s.curve, came, "the curve is still the one it came with");
    act(&mut app, json!({"do": "from_words"})).unwrap();
    let drawn = shown(&mut app);
    assert_eq!((drawn.sheet.by, drawn.sheet.softer), (By::Words, SOFTER));
    assert_ne!(drawn.curve, came);
    let to = drawn.sheet.words[0].to - 2.0;
    act(&mut app, json!({"do": "word", "word": 0, "to": to})).unwrap();
    let moved = shown(&mut app);
    assert_eq!(moved.sheet.words[0].to, to);
    assert_ne!(moved.curve, drawn.curve, "a word takes its shapes with it");
    // Each was a step, the words and the curve together.
    undo(&mut app);
    assert_eq!(shown(&mut app).curve, drawn.curve);
    assert_eq!(shown(&mut app).sheet.words, drawn.sheet.words);
    undo(&mut app);
    assert_eq!((shown(&mut app).curve.clone(), shown(&mut app).sheet.words.len()), (came, 2));
    undo(&mut app);
    assert_eq!(shown(&mut app).sheet.words.len(), 0);
}

#[test]
fn a_shape_can_be_another_and_less_of_it() {
    let t = Temp::new("lips-shape");
    let mut app = bench(&t);
    act(&mut app, json!({"do": "words", "text": "Open up"})).unwrap();
    act(&mut app, json!({"do": "from_words"})).unwrap();
    act(&mut app, json!({"do": "shape", "word": 1, "piece": 0, "shape": "closed", "much": 0.5})).unwrap();
    let piece = shown(&mut app).sheet.words[1].pieces[0].clone();
    assert_eq!((piece.shape, piece.much), (Shape::Closed, 0.5));
    assert!(act(&mut app, json!({"do": "shape", "word": 1, "piece": 0, "much": 2})).is_err());
    assert!(act(&mut app, json!({"do": "shape", "word": 9, "piece": 0})).is_err());
}

#[test]
fn a_key_a_hand_gives_stays_though_the_line_through_it_is_straight() {
    let t = Temp::new("lips-keys");
    let mut app = bench(&t);
    act(&mut app, json!({"do": "keys", "keys": [{"tick": 0, "value": 0.0}, {"tick": 10, "value": 0.5}, {"tick": 20, "value": 1.0}]})).unwrap();
    let s = shown(&mut app);
    assert_eq!(s.keys.iter().map(|k| k.tick).collect::<Vec<_>>(), [0, 10, 20]);
    assert_eq!((s.sheet.by, s.curve[10], s.curve[TICKS - 1]), (By::Hand, 128, 255));
    app.lips.head = 15.0 / 30.0;
    act(&mut app, json!({"do": "open", "open": 0.0})).unwrap();
    assert_eq!(shown(&mut app).curve[15], 0);
    assert_eq!(app.lips.keys, BTreeSet::from([15]), "the new one is picked");
    act(&mut app, json!({"do": "unkey"})).unwrap();
    assert_eq!(shown(&mut app).curve, s.curve);
    assert!(act(&mut app, json!({"do": "unkey"})).is_err(), "none is picked");
}

#[test]
fn a_drag_of_keys_is_one_step_and_one_let_go_on_another_takes_its_place() {
    let t = Temp::new("lips-drag");
    let mut app = bench(&t);
    act(&mut app, json!({"do": "keys", "keys": [{"tick": 0, "value": 0.0}, {"tick": 10, "value": 0.5}, {"tick": 20, "value": 1.0}]})).unwrap();
    app.lips.let_go();
    let s = shown(&mut app);
    // Through the last one and back onto it.
    for (at, done) in [(20.0, false), (25.0, false), (20.0, true)] {
        let now = shown(&mut app);
        app.lips_keys_moved(&now, &[(10, at / 30.0, Some(0.25))], done).unwrap();
        if !done {
            assert_eq!(app.lips.keys_shown(&now).len(), 3, "none is lost while it is in hand");
        }
    }
    let moved = shown(&mut app);
    assert_eq!(moved.keys, [Key { tick: 0, value: 0.0 }, Key { tick: 20, value: 0.25 }]);
    undo(&mut app);
    assert_eq!(shown(&mut app).keys, s.keys, "one step of Undo");
}

#[test]
fn the_whole_line_opens_further_and_softer_and_goes_back_to_what_was_drawn() {
    let t = Temp::new("lips-finish");
    let mut app = bench(&t);
    let came = shown(&mut app).curve.clone();
    act(&mut app, json!({"do": "finish", "gain": 0.5})).unwrap();
    assert_eq!(shown(&mut app).curve[TICKS - 1], 128);
    act(&mut app, json!({"do": "finish", "gain": 1.0, "softer": 0.0})).unwrap();
    assert_eq!(shown(&mut app).curve, came);
    assert!(act(&mut app, json!({"do": "finish", "gain": 9.0})).is_err());
    act(&mut app, json!({"do": "from_sound"})).unwrap();
    assert_eq!(shown(&mut app).sheet.by, By::Loudness);
    act(&mut app, json!({"do": "revert"})).unwrap();
    assert_eq!((shown(&mut app).sheet.by, shown(&mut app).curve.clone()), (By::Sound, came));
}

#[test]
fn a_curve_another_call_draws_keeps_the_words() {
    let t = Temp::new("lips-other");
    let mut app = bench(&t);
    act(&mut app, json!({"do": "words", "text": "Open up"})).unwrap();
    let id = app.lips_sound().unwrap();
    app.sound_mouth_write(id, 0, 0, &[9; TICKS]).unwrap();
    let s = shown(&mut app);
    assert_eq!((s.sheet.by, s.sheet.words.len(), s.curve[0]), (By::Hand, 2, 9));
    undo(&mut app);
    assert_eq!(shown(&mut app).sheet.by, By::Sound);
}

#[test]
fn saved_words_are_there_when_the_line_is_opened_again() {
    let t = Temp::new("lips-save");
    let mut app = bench(&t);
    act(&mut app, json!({"do": "words", "text": "Open up"})).unwrap();
    let was = shown(&mut app).sheet.words.clone();
    assert_eq!(app.lips_keep(), Ok(1));
    assert_eq!(app.lips_keep(), Ok(0), "nothing changed since");
    let path = shown(&mut app).path.clone();
    let file = app.data_root().join(::workspace::PACKAGES_DIR).join(app.patch_package(None)).join(file_of(&path, (0, 0)));
    let read = read_sheet(&file).expect("the file reads");
    assert_eq!((read.text.as_str(), read.words), ("Open up", was));
}

#[test]
fn a_line_is_under_its_scene_and_who_says_it() {
    let path = r"sound\dialog\levels\05\mission\x05_0110_mir";
    assert_eq!((scene_of(path), who_of(path)), ("x05".to_owned(), "Commander Miranda Keyes".to_owned()));
    assert_eq!(scene_of(r"sound\dialog\combat\elite\seefoe"), "elite");
    assert_eq!(file_of(r"sound\Dialog\a b", (0, 2)), "lips/sound/dialog/a_b-0-2.yaml");
}

#[test]
fn a_time_is_in_the_tick_that_starts_there() {
    for tick in 0..2000 {
        assert_eq!(tick_at(secs(f64::from(tick))), tick as usize);
    }
    assert_eq!(tick_at(-1.0), 0);
}
