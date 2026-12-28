//! A line's words and its mouth over the invented sound (a 52-tick curve on
//! its first take, none on its second).
use serde_json::json;

use super::*;
use crate::api::sound::tests::{SPOKEN_LATE, half_voiced_map, line_map, mouth_map, shared_mouth_map, spoken_map, two_spoken_map};
use crate::app::shell_tests::Temp;
use crate::app::{Action, Doc, tag_tests};

const TICKS: usize = 52;

/// The ticks of all its audio, 38,400 frames at 22.05 kHz.
const WHOLE: usize = 53;

/// The invented sound on the bench.
fn bench(t: &Temp) -> App {
    bench_of(t, mouth_map())
}

fn bench_of(t: &Temp, map: Vec<u8>) -> App {
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, map, tag_tests::registry());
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
}

#[test]
fn a_mouth_is_matched_to_its_sound_in_one_step_and_then_there_is_nothing_to_do() {
    let t = Temp::new("lips-match");
    let mut app = bench_of(&t, spoken_map());
    let came = shown(&mut app);
    assert_eq!(app.lips_behind(&came), Ok(SPOKEN_LATE as i32));
    assert_eq!(act(&mut app, json!({"do": "match_sound"})).unwrap(), "Moved the mouth 0.37 s earlier");
    let s = shown(&mut app);
    assert_eq!(s.ticks(), came.ticks(), "as long as it was");
    assert_eq!(s.curve[..TICKS - SPOKEN_LATE], came.curve[SPOKEN_LATE..]);
    assert_eq!((app.lips_behind(&s), s.sheet.by), (Ok(0), By::Hand));
    assert_eq!(act(&mut app, json!({"do": "match_sound"})), Err(matching::MATCHES.to_owned()));
    undo(&mut app);
    assert_eq!(shown(&mut app).curve, came.curve);
}

#[test]
fn the_picked_lines_are_matched_as_one_step() {
    let t = Temp::new("lips-match-many");
    let mut app = bench_of(&t, two_spoken_map());
    let lines: BTreeSet<TagId> = app.shown_tags().tags().iter().filter(|t| t.group.0 == *b"snd!").map(|t| t.id).collect();
    assert_eq!(lines.len(), 2);
    let curves = |app: &mut App| lines.iter().map(|id| app.sound_mouth(*id, 0, 0).unwrap().unwrap()).collect::<Vec<_>>();
    let came = curves(&mut app);
    app.lips_match(&lines);
    while app.lips_match_step() {}
    assert_eq!(app.lips.said, Some(Ok("Moved 2 mouths, 0.37 s earlier".to_owned())));
    let now = curves(&mut app);
    for (now, came) in now.iter().zip(&came) {
        assert_eq!(now[..TICKS - SPOKEN_LATE], came[SPOKEN_LATE..]);
    }
    undo(&mut app);
    assert_eq!(curves(&mut app), came, "both went back");
    let id = app.lips_sound().unwrap();
    app.dispatch(Action::RedoDoc(Doc::Tag(id)));
    assert_eq!(curves(&mut app), now, "and both came again");
    // One that was changed since keeps what it has.
    let other = *lines.iter().find(|line| **line != id).unwrap();
    app.sound_mouth_write(other, 0, 0, &[9; TICKS]).unwrap();
    undo(&mut app);
    assert_eq!(app.sound_mouth(other, 0, 0).unwrap().unwrap()[..], [9; TICKS]);
    app.lips_match(&lines);
    while app.lips_match_step() {}
    assert!(app.lips.said.as_ref().is_some_and(|s| s.as_ref().is_ok_and(|s| s.contains("was left as it is"))), "{:?}", app.lips.said);
}

/// Why the line in front has no mouth.
fn silent(app: &mut App) -> String {
    match app.lips_front() {
        Front::Silent(why) => why,
        other => panic!("nothing opens a mouth: {other:?}"),
    }
}

#[test]
fn a_sound_the_game_moves_no_mouth_to_says_why() {
    let t = Temp::new("lips-silent");
    let mut app = bench(&t);
    app.lips.show((0, 1));
    let why = silent(&mut app);
    assert!(why.contains("projectile_impact") && why.contains("mission_dialog"), "{why}");
    assert_eq!(act(&mut app, json!({"do": "from_sound"})), Err(why));
    // Of a class that speaks, and set to use none.
    let t = Temp::new("lips-silent-flag");
    let mut map = line_map();
    map[scenario_edit::fixture::META_FILE + 0x1100 + 1] |= 2;
    let mut app = bench_of(&t, map);
    let why = silent(&mut app);
    assert!(why.contains("dont_use_lipsync_data"), "{why}");
}

#[test]
fn a_line_that_came_without_a_mouth_is_shut_until_something_draws_it() {
    let t = Temp::new("lips-give");
    let mut app = bench_of(&t, line_map());
    let id = app.lips_sound().unwrap();
    let s = shown(&mut app);
    assert_eq!((s.take, s.takes.clone(), s.ticks()), ((0, 0), vec![(0, 0)], WHOLE));
    assert_eq!((s.given, s.sheet.by, s.why.clone()), (true, By::Missing, None));
    assert!(s.curve.iter().all(|&open| open == 0));
    // Its words alone are no mouth.
    act(&mut app, json!({"do": "words", "text": "Open up"})).unwrap();
    assert_eq!((app.sound_mouth(id, 0, 0).unwrap(), app.doc_dirty(Doc::Tag(id))), (None, false));
    act(&mut app, json!({"do": "from_words"})).unwrap();
    let drawn = shown(&mut app);
    assert_eq!((drawn.sheet.by, app.sound_mouth(id, 0, 0).unwrap()), (By::Words, Some(drawn.curve.clone())));
    assert!(drawn.curve.iter().any(|&open| open > 0));
    assert!(app.doc_dirty(Doc::Tag(id)) && !app.session.is_dirty(), "it is the package's to save, not the map's");
    undo(&mut app);
    assert_eq!((shown(&mut app).sheet.by, app.sound_mouth(id, 0, 0).unwrap()), (By::Missing, None));
    assert!(!app.doc_dirty(Doc::Tag(id)));
    act(&mut app, json!({"do": "from_sound"})).unwrap();
    assert_eq!(shown(&mut app).sheet.by, By::Loudness);
    act(&mut app, json!({"do": "revert"})).unwrap();
    assert_eq!((shown(&mut app).sheet.by, app.sound_mouth(id, 0, 0).unwrap()), (By::Missing, None));
}

/// The patches of the package Studio saves to that give a mouth, by their
/// source.
fn given_in(app: &App) -> Vec<String> {
    let patches = app.patches_read(&app.patch_package(None)).unwrap();
    patches.into_iter().filter_map(|p| p.raw).map(|raw| raw.source).collect()
}

#[test]
fn a_given_mouth_is_saved_in_the_package_and_can_be_taken_away_again() {
    let t = Temp::new("lips-give-save");
    let mut app = bench_of(&t, half_voiced_map());
    let id = app.lips_sound().unwrap();
    assert_eq!(app.lips.take, (0, 0), "the take that has one is first");
    app.lips.show((0, 1));
    assert_eq!(shown(&mut app).takes, [(0, 0), (0, 1)]);
    act(&mut app, json!({"do": "from_sound"})).unwrap();
    let drawn = shown(&mut app).curve.clone();
    app.dispatch(Action::Save);
    assert!(!app.doc_dirty(Doc::Tag(id)) && !app.sound_mouth_is_edited(id, 0, 1));
    let source = "sources/mouths/objects/test/blaster.mouth.yaml";
    assert_eq!(given_in(&app), [source]);
    let file = app.data_root().join(::workspace::PACKAGES_DIR).join(app.patch_package(None)).join(source);
    let mouths = sound_edit::Mouths::from_yaml(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!((mouths.takes.len(), mouths.get(0, 1)), (1, Some(&*drawn)));
    assert_eq!(shown(&mut app).curve, drawn, "it is still the one that is shown");
    // Undo goes back past the save, and the next one takes it out.
    undo(&mut app);
    assert_eq!((shown(&mut app).sheet.by, app.doc_dirty(Doc::Tag(id))), (By::Missing, true));
    app.dispatch(Action::Save);
    assert_eq!((given_in(&app), app.sound_mouth(id, 0, 1).unwrap()), (Vec::new(), None));
    assert!(!app.doc_dirty(Doc::Tag(id)));
}

/// Most lines of a campaign keep their mouth in a cache many levels share:
/// what is drawn is the package's, beside a copy of the sound's others.
#[test]
fn a_line_in_a_shared_cache_is_drawn_in_the_packages_own_copy() {
    let t = Temp::new("lips-shared");
    std::fs::write(t.0.join("shared.map"), half_voiced_map()).unwrap();
    let mut app = bench_of(&t, shared_mouth_map());
    let id = app.lips_sound().unwrap();
    let came = shown(&mut app);
    assert_eq!((came.given, came.copied, came.sheet.by, came.why.clone()), (false, true, By::Sound, None));
    act(&mut app, json!({"do": "from_sound"})).unwrap();
    let drawn = shown(&mut app).curve.clone();
    assert_eq!((drawn.len(), drawn == came.curve), (TICKS, false));
    assert!(app.doc_dirty(Doc::Tag(id)) && !app.session.is_dirty(), "it is the package's to save, not the map's");
    // The other take, which came without one, is given one beside it.
    app.lips.show((0, 1));
    act(&mut app, json!({"do": "from_sound"})).unwrap();
    let second = shown(&mut app).curve.clone();
    app.dispatch(Action::Save);
    let kept = |app: &App| {
        let source = given_in(app).pop()?;
        let file = app.data_root().join(::workspace::PACKAGES_DIR).join(app.patch_package(None)).join(source);
        Some(sound_edit::Mouths::from_yaml(&std::fs::read_to_string(file).unwrap()).unwrap())
    };
    let mouths = kept(&app).expect("the package has a copy");
    assert_eq!((mouths.whole, mouths.get(0, 0), mouths.get(0, 1)), (true, Some(&*drawn), Some(&*second)));
    app.lips.show((0, 0));
    assert_eq!((shown(&mut app).curve.clone(), app.doc_dirty(Doc::Tag(id))), (drawn, false), "it is still the one that is shown");

    // Shut from end to end is a mouth too, where it came with one.
    act(&mut app, json!({"do": "finish", "gain": 0.0})).unwrap();
    app.dispatch(Action::Save);
    assert_eq!(kept(&app).unwrap().get(0, 0), Some(&[0; TICKS][..]));
    assert!(app.sound_mouth(id, 0, 0).unwrap().is_some_and(|c| c.iter().all(|&open| open == 0)));

    // As it came with both takes, the copy goes.
    act(&mut app, json!({"do": "revert"})).unwrap();
    assert_eq!((shown(&mut app).curve.clone(), shown(&mut app).sheet.by), (came.curve.clone(), By::Sound));
    app.lips.show((0, 1));
    act(&mut app, json!({"do": "finish", "gain": 0.0})).unwrap();
    app.dispatch(Action::Save);
    assert!(kept(&app).is_none(), "nothing in it differs");
}

/// The browser draws over a mouth in the package alone, and the build lays
/// that over the map's: it is the one shown here too, and the one drawn on.
#[test]
fn a_mouth_the_package_has_for_a_take_goes_before_the_maps() {
    let t = Temp::new("lips-package-first");
    let mut app = bench_of(&t, half_voiced_map());
    app.edits_to_target();
    let id = app.lips_sound().unwrap();
    let came = shown(&mut app).curve.clone();
    app.lips.show((0, 1));
    act(&mut app, json!({"do": "from_sound"})).unwrap();
    app.dispatch(Action::Save);
    let source = given_in(&app).pop().expect("the second take's");
    let file = app.data_root().join(::workspace::PACKAGES_DIR).join(app.patch_package(None)).join(source);
    let kept = || sound_edit::Mouths::from_yaml(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let mut mouths = kept();
    mouths.put(0, 0, Some(&[40; TICKS]));
    std::fs::write(&file, mouths.to_yaml()).unwrap();
    app.packages_changed();
    assert_eq!(app.sound_mouth(id, 0, 0).unwrap().as_deref(), Some(&[40; TICKS][..]));

    app.lips.show((0, 0));
    act(&mut app, json!({"do": "from_sound"})).unwrap();
    let drawn = shown(&mut app).curve.clone();
    assert!(!app.session.is_dirty(), "the map keeps the one it has");
    app.dispatch(Action::Save);
    assert_eq!(kept().get(0, 0), Some(&*drawn));
    act(&mut app, json!({"do": "revert"})).unwrap();
    app.dispatch(Action::Save);
    assert_eq!((kept().get(0, 0), kept().get(0, 1).is_some()), (None, true));
    assert_eq!(app.sound_mouth(id, 0, 0).unwrap(), Some(came));
}

/// Another sound in a line's place has a mouth of its own, and what was
/// given to the old one goes with it.
#[test]
fn a_replaced_line_brings_its_own_mouth() {
    let t = Temp::new("lips-replaced");
    let mut app = bench_of(&t, line_map());
    let id = app.lips_sound().unwrap();
    act(&mut app, json!({"do": "from_sound"})).unwrap();
    app.dispatch(Action::Save);
    act(&mut app, json!({"do": "finish", "gain": 0.5})).unwrap();
    let tone = |i: i32| ((f64::from(i) * 0.2).sin() * 9_000.0) as i16;
    let wave = sound_edit::Wave { channels: 1, rate: 22_050, pcm: (0..22_050).map(tone).collect() };
    let file = t.0.join("again.wav");
    std::fs::write(&file, wave.to_wav()).unwrap();
    let done = app.sound_replace(id, 0, 0, &file, 0.0, None, None).unwrap();
    assert_eq!(done.mouth_ticks, Some(30));
    assert_eq!(given_in(&app), ["sources/sounds/blaster/blaster-0.wav"]);
    assert!(!app.doc_dirty(Doc::Tag(id)), "nothing is left to give the old audio");
    let why = silent(&mut app);
    assert!(why.contains("other audio"), "{why}");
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

/// What the map at `path` has for the first take, with no package beside it.
fn in_file(path: &std::path::Path) -> Arc<[u8]> {
    let beside = path.parent().and_then(|dir| dir.file_name()).unwrap().to_string_lossy();
    let t = Temp::new(&format!("in-{beside}"));
    let mut app = bench_of(&t, std::fs::read(path).unwrap());
    shown(&mut app).curve.clone()
}

/// A level that is saved in a package has the mouth its own sound came with
/// drawn over there too, and a whole map is written with it.
#[test]
fn a_mouth_the_map_has_is_drawn_over_in_the_package_and_exported() {
    let t = Temp::new("lips-over");
    let mut app = bench_of(&t, half_voiced_map());
    app.edits_to_target();
    let id = app.lips_sound().unwrap();
    let came = shown(&mut app);
    assert_eq!((came.given, came.copied, came.sheet.by, came.why.clone()), (false, false, By::Sound, None));
    act(&mut app, json!({"do": "from_sound"})).unwrap();
    let drawn = shown(&mut app).curve.clone();
    assert_ne!(drawn, came.curve);
    assert!(app.doc_dirty(Doc::Tag(id)) && !app.session.is_dirty(), "it is the package's to save, not the map's");

    // Exported before it is saved, and after.
    let copy = t.0.join("copy.map");
    app.dispatch(Action::ExportMap(copy.clone()));
    assert_eq!(in_file(&copy), drawn);
    assert!(app.doc_dirty(Doc::Tag(id)), "a copy is no save");
    app.dispatch(Action::Save);
    assert!(!app.doc_dirty(Doc::Tag(id)) && !app.sound_mouth_is_edited(id, 0, 0));
    let source = "sources/mouths/objects/test/blaster.mouth.yaml";
    assert_eq!(given_in(&app), [source]);
    let file = app.data_root().join(::workspace::PACKAGES_DIR).join(app.patch_package(None)).join(source);
    let mouths = sound_edit::Mouths::from_yaml(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!((mouths.whole, mouths.takes.len(), mouths.get(0, 0)), (false, 1, Some(&*drawn)), "only what is drawn");
    assert_eq!((shown(&mut app).curve.clone(), shown(&mut app).sheet.by == By::Sound), (drawn.clone(), false));
    std::fs::remove_file(&copy).unwrap();
    app.dispatch(Action::ExportMap(copy.clone()));
    assert_eq!(in_file(&copy), drawn);
    assert!(!app.session.is_dirty(), "the map itself is not changed by its copy");

    // A take that came without one has no place in the map's file.
    let left = |app: &App| app.log().iter().filter(|l| l.status.text().starts_with("The map is written without 1 mouth")).count();
    assert_eq!(left(&app), 0);
    app.lips.show((0, 1));
    act(&mut app, json!({"do": "from_sound"})).unwrap();
    std::fs::remove_file(&copy).unwrap();
    app.dispatch(Action::ExportMap(copy.clone()));
    assert_eq!((left(&app), in_file(&copy)), (1, drawn.clone()));
    undo(&mut app);
    app.lips.show((0, 0));

    // Shut from end to end is kept, for the sound would have its own.
    act(&mut app, json!({"do": "finish", "gain": 0.0})).unwrap();
    app.dispatch(Action::Save);
    assert_eq!(app.sound_mouth(id, 0, 0).unwrap().as_deref(), Some(&[0; TICKS][..]));

    // As it came, nothing of it is left in the package.
    act(&mut app, json!({"do": "revert"})).unwrap();
    assert_eq!((shown(&mut app).curve.clone(), shown(&mut app).sheet.by), (came.curve.clone(), By::Sound));
    app.dispatch(Action::Save);
    assert_eq!(given_in(&app), Vec::<String>::new());
    assert!(!app.doc_dirty(Doc::Tag(id)));
    std::fs::remove_file(&copy).unwrap();
    app.dispatch(Action::ExportMap(copy.clone()));
    assert_eq!(in_file(&copy), came.curve);
}

/// Saved as a file of its own, a map has its mouths in that file from then
/// on, those of the package among them.
#[test]
fn a_map_saved_as_a_file_takes_the_packages_mouths_with_it() {
    let t = Temp::new("lips-save-as");
    let mut app = bench_of(&t, half_voiced_map());
    app.edits_to_target();
    let id = app.lips_sound().unwrap();
    act(&mut app, json!({"do": "from_sound"})).unwrap();
    let drawn = shown(&mut app).curve.clone();
    app.dispatch(Action::Save);
    let own = t.0.join("own.map");
    app.dispatch(Action::SaveMapAs(own.clone()));
    assert_eq!((in_file(&own), app.session.is_dirty()), (drawn.clone(), false));
    assert_eq!(shown(&mut app).curve, drawn);
    // What is drawn next is that file's.
    app.sound_mouth_write(id, 0, 0, &[9; TICKS]).unwrap();
    assert!(app.session.is_dirty());
    app.dispatch(Action::Save);
    assert_eq!((&*in_file(&own), app.session.is_dirty()), (&[9; TICKS][..], false));
    assert_eq!(given_in(&app).len(), 1, "the package has the one it was given");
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

#[test]
fn a_face_payload_with_a_shut_jaw_saves_and_undoes_with_its_lips_sheet() {
    use mocap::face::{Channel, PoseBinding, Sample, Tracks};

    let t = Temp::new("lips-face-save");
    let mut app = bench_of(&t, line_map());
    let line = shown(&mut app);
    let mut sample = Sample::default();
    sample.track.set(Channel::LeftBrowUp, 0.8);
    let tracks = Tracks { start: 0.0, samples: vec![sample; line.ticks()] };
    let binding = vec![PoseBinding { frame: 2, channel: Channel::LeftBrowUp, gain: 1.0 }];
    let facial = tracks.facial(&binding).unwrap();

    let mut sheet = (*line.sheet).clone();
    sheet.capture(tracks, binding);
    app.lips_use_face(&line, sheet, Some(facial.clone().into())).unwrap();
    assert_eq!(shown(&mut app).sheet.by, By::Face);
    assert!(app.sound_mouth_is_edited(line.id, line.take.0, line.take.1));
    app.dispatch(Action::Save);

    let source = "sources/mouths/objects/test/blaster.mouth.yaml";
    let package = app.data_root().join(::workspace::PACKAGES_DIR).join(app.patch_package(None));
    let mouths = sound_edit::Mouths::from_yaml(&std::fs::read_to_string(package.join(source)).unwrap()).unwrap();
    assert_eq!(mouths.takes[0].facial, facial);
    assert_eq!(&mouths.takes[0].curve[..], &line.curve[..]);

    undo(&mut app);
    assert!(shown(&mut app).sheet.performance.is_none());
    app.dispatch(Action::Save);
    assert!(given_in(&app).is_empty());
    let sheet = read_sheet(&package.join(file_of(&line.path, line.take))).unwrap();
    assert!(sheet.performance.is_none());
}
