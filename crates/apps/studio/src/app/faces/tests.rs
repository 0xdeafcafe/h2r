//! A made-up face acts the invented line of `sound.mouth`'s own tests: the
//! points come from numbers, so nobody is in it and no camera is opened.
use serde_json::json;

use super::*;
use crate::api::sound::tests::mouth_map;
use crate::app::shell_tests::Temp;
use crate::app::{Doc as Of, tag_tests};

/// The invented line with nothing recorded.
fn bench(t: &Temp) -> App {
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, mouth_map(), tag_tests::registry());
    app.audition.headless = true;
    let id = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"snd!").expect("the invented sound").id;
    app.lips_follow(id);
    app
}

fn act(app: &mut App, act: Value) -> Result<String, String> {
    app.faces_act(&serde_json::from_value(act).unwrap())
}

/// What Record does with a camera that is on, without one: the face counts
/// in, says a line of `seconds` and is quiet. The pictures are flat colours.
pub(crate) fn act_out(app: &mut App, seconds: f64) {
    app.faces_line().expect("a line is in front");
    app.faces.from = Some(From::Camera(CameraInfo { id: "made-up".to_owned(), name: "A made-up face".to_owned() }));
    app.faces.step = Step::Record;
    app.faces.roll();
    for (observation, audio) in face_desk::made_up::heard(seconds, 2.0) {
        let (width, height) = (160, 120);
        let rgba = face_desk::made_up::picture(observation.face.as_ref().unwrap(), [width, height]);
        app.faces_event(Event::Audio(audio));
        app.faces_event(Event::Frame { observation, picture: Picture { width, height, rgba } });
        if !app.faces.busy() {
            break;
        }
    }
}

/// The worker has read every take.
fn read(app: &mut App) {
    for _ in 0..1000 {
        app.faces_tick(0.0);
        if app.faces.takes().all(|t| t.heard.is_some()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the take was never read");
}

fn sheet(app: &mut App) -> Arc<Showing> {
    app.faces_line().unwrap()
}

#[test]
fn a_recording_counts_in_and_stops_when_nobody_talks() {
    let t = Temp::new("faces-record");
    let mut app = bench(&t);
    act_out(&mut app, 2.0);
    assert!(!app.faces.busy(), "it stopped by itself: {:?}", app.faces.said);
    let taken = app.faces.taken().expect("the take is in front");
    assert_eq!(taken.id, 1);
    assert!((2.0..3.6).contains(&taken.length()), "the count is not in it: {}", taken.length());
    assert!(!taken.pictures.is_empty());
    read(&mut app);
    let taken = app.faces.taken().unwrap();
    assert!(taken.heard().is_some(), "{}", taken.words());
    assert!(!taken.guesses.is_empty(), "it turns away once");
}

#[test]
fn it_goes_on_when_it_is_told_not_to_stop_by_itself() {
    let t = Temp::new("faces-hush");
    let mut app = bench(&t);
    act(&mut app, json!({"do": "hush", "on": false})).unwrap();
    act_out(&mut app, 1.8);
    assert!(app.faces.recording());
    act(&mut app, json!({"do": "stop"})).unwrap();
    assert_eq!(app.faces.takes().count(), 1);
}

#[test]
fn a_recording_that_is_thrown_away_leaves_nothing() {
    let t = Temp::new("faces-discard");
    let mut app = bench(&t);
    act(&mut app, json!({"do": "hush", "on": false})).unwrap();
    act_out(&mut app, 1.0);
    act(&mut app, json!({"do": "discard"})).unwrap();
    assert!(!app.faces.busy() && app.faces.takes().next().is_none());
    assert!(!app.data_root().join("studio/faces").exists());
}

#[test]
fn a_part_comes_from_the_sound_and_goes_back() {
    let t = Temp::new("faces-from");
    let mut app = bench(&t);
    act_out(&mut app, 2.0);
    read(&mut app);
    let seen = app.faces_made().unwrap();
    act(&mut app, json!({"do": "from", "from": 10, "to": 30, "source": "sound", "weights": null})).unwrap();
    assert_ne!(app.faces_made().unwrap().mouth_curve(), seen.mouth_curve());
    act(&mut app, json!({"do": "slice", "at": 20})).unwrap();
    assert_eq!(app.faces.settings().unwrap().stretches.len(), 2);
    app.faces_history(true);
    assert_eq!(app.faces.settings().unwrap().stretches.len(), 1);
    app.faces_history(true);
    assert_eq!(app.faces_made().unwrap(), seen);
    app.faces_history(false);
    assert_eq!(app.faces.settings().unwrap().stretches.len(), 1);
    let ticks = app.faces.taken().unwrap().ticks();
    assert!(act(&mut app, json!({"do": "from", "from": 0, "to": ticks + 1, "source": "face", "weights": null})).is_err());
}

#[test]
fn a_take_goes_into_the_line_as_one_step_and_comes_out_again() {
    let t = Temp::new("faces-put");
    let mut app = bench(&t);
    let came = sheet(&mut app).curve.clone();
    act_out(&mut app, 2.0);
    read(&mut app);
    assert_eq!(app.faces_put_off(), None);
    act(&mut app, json!({"do": "put"})).unwrap();
    let line = sheet(&mut app);
    assert_eq!(line.ticks(), came.len(), "the line keeps its length");
    assert_ne!(line.curve, came);
    assert!(app.doc_dirty(Of::Tag(line.id)) && app.faces.doc().unwrap().edits.now().is_put());
    app.faces_history(true);
    assert_eq!(sheet(&mut app).curve, came);
    app.faces_history(false);
    assert_eq!(sheet(&mut app).curve, line.curve);
}

#[test]
fn a_change_on_lips_is_not_lost_when_the_take_is_taken_back() {
    let t = Temp::new("faces-put-lips");
    let mut app = bench(&t);
    act_out(&mut app, 2.0);
    read(&mut app);
    act(&mut app, json!({"do": "put"})).unwrap();
    app.lips_act(&serde_json::from_value(json!({"do": "open", "at": 5, "open": 1.0})).unwrap()).unwrap();
    let drawn = sheet(&mut app).curve.clone();
    app.faces_history(true);
    assert_eq!(sheet(&mut app).curve, drawn);
    assert!(matches!(app.faces.said, Some(Err(_))));
    assert!(app.faces.doc().unwrap().edits.now().is_put(), "and it can be taken back later");
}

#[test]
fn your_own_voice_says_why_it_does_not_go_in() {
    let t = Temp::new("faces-voice");
    let mut app = bench(&t);
    act_out(&mut app, 2.0);
    read(&mut app);
    act(&mut app, json!({"do": "voice", "voice": "yours"})).unwrap();
    let why = act(&mut app, json!({"do": "put"})).unwrap_err();
    assert_eq!(app.faces_put_off(), Some(why));
}

#[test]
fn what_was_chosen_is_there_another_day_without_the_pictures() {
    let t = Temp::new("faces-kept");
    let mut app = bench(&t);
    act_out(&mut app, 2.0);
    read(&mut app);
    act(&mut app, json!({"do": "from", "from": 5, "to": 12, "source": "sound", "weights": null})).unwrap();
    act(&mut app, json!({"do": "set", "set": {"smooth": 0.25, "lead": 40.0}})).unwrap();
    act(&mut app, json!({"do": "best", "take": 1})).unwrap();
    let was = (app.faces.settings().cloned(), app.faces_made().unwrap());
    // The page starts as it does with another ick.
    app.faces = Bench::default();
    app.faces_line().unwrap();
    assert_eq!(app.faces.step, Step::CleanUp);
    read(&mut app);
    assert_eq!((app.faces.settings().cloned(), app.faces_made().unwrap()), was);
    assert!(app.faces.taken().unwrap().pictures.is_empty(), "no picture was ever written");
    let folders = std::fs::read_dir(app.data_root().join("studio/faces")).unwrap().flatten();
    let mut files: Vec<_> = folders.flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten()).map(|f| f.file_name().into_string().unwrap()).collect();
    files.sort();
    assert_eq!(files, ["1.take", "capture.json"]);
}

#[test]
fn undo_brings_a_take_back() {
    let t = Temp::new("faces-undo-take");
    let mut app = bench(&t);
    act_out(&mut app, 1.8);
    act_out(&mut app, 1.8);
    assert_eq!(app.faces.taken().map(|t| t.id), Some(2));
    act(&mut app, json!({"do": "remove", "take": 2})).unwrap();
    assert_eq!(app.faces.taken().map(|t| t.id), Some(1));
    app.faces_history(true);
    assert_eq!(app.faces.takes().count(), 2);
}

#[test]
fn the_page_says_only_what_is_known_of_the_game() {
    let proven: Vec<_> = PLAYS.iter().filter(|p| p.2).map(|p| p.0).collect();
    assert_eq!(proven, ["Mouth open"]);
    assert_eq!(PLAYS[4], ("Looks at", "Not found yet", false));
    assert!(TRACKS.contains("Not tried in the game yet"));
}
