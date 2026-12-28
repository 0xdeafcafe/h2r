use short_film::{ActionKind, Animation, AudioSource, Backdrop, CameraMove, Recording, ShotCamera, Starter, Suggestion, Target};

use crate::*;

fn clip(name: &str) -> Animation {
    Animation::Clip { graph: "people".to_owned(), name: name.to_owned(), looped: true }
}

fn cast(name: &str) -> Cast {
    Cast { name: name.to_owned(), model: format!("bipd:{name}"), map: None, variant: None, head_height: 0.6, idle: Some(clip("idle")), walk: Some(clip("walk")), dance: Some(clip("dance")) }
}

/// The soda film as Start makes it.
fn desk() -> Desk {
    let at = |x: f64| short_film::Place { position: [x, 0.0, 0.0], facing: 0.0 };
    let people = vec![cast("Johnson").person(1, at(-0.5)), cast("Grunt").person(2, at(0.5))];
    let film = short_film::starting_film(Starter::TwoPeopleTalking, "soda", 10.0, Backdrop::NeonGrid, people).unwrap();
    Desk::new(film)
}

fn people(desk: &Desk) -> [Id; 2] {
    [desk.film().people[0].id, desk.film().people[1].id]
}

/// Four shots of 2.5 seconds.
fn four() -> (Desk, Vec<Id>) {
    let mut desk = desk();
    desk.edit(&Edit::CutsOnWords { on: false }, None).unwrap();
    while desk.film().shots.len() > 1 {
        let id = desk.film().shots[1].id;
        desk.edit(&Edit::Remove { id }, None).unwrap();
    }
    for (kind, at) in [(Suggestion::Wide, 0.0), (Suggestion::OverShoulder, 2.5), (Suggestion::CloseUp, 5.0), (Suggestion::PushIn, 7.5)] {
        desk.edit(&Edit::AddShot { kind, at }, None).unwrap();
    }
    let ids = laid(desk.film()).iter().map(|s| s.id).collect::<Vec<_>>();
    assert_eq!(ids.len(), 4, "{:?}", laid(desk.film()));
    (desk, ids)
}

fn starts(desk: &Desk) -> Vec<(Id, f64)> {
    laid(desk.film()).iter().map(|s| (s.id, s.from)).collect()
}

#[test]
fn a_drag_is_one_step_however_far_it_went() {
    let mut desk = desk();
    let was = desk.film().clone();
    let id = people(&desk)[0];
    for x in [0.1, 0.2, 0.3] {
        desk.edit(&Edit::Put { id, at: [x, 1.0, 0.0], facing: None }, Some(7)).unwrap();
    }
    assert_eq!(desk.film().people[0].place.position, [0.3, 1.0, 0.0]);
    assert!(desk.dirty());
    assert_eq!(desk.undo().as_deref(), Some("Move"));
    assert_eq!(*desk.film(), was);
    desk.redo();
    desk.edit(&Edit::Put { id, at: [0.4, 1.0, 0.0], facing: None }, Some(8)).unwrap();
    desk.undo();
    assert_eq!(desk.film().people[0].place.position, [0.3, 1.0, 0.0], "the next drag is a step of its own");
}

#[test]
fn a_drag_that_goes_where_it_cannot_keeps_the_last_place_it_could() {
    let mut desk = desk();
    let id = people(&desk)[0];
    desk.edit(&Edit::Put { id, at: [0.2, 0.0, 0.0], facing: None }, Some(1)).unwrap();
    assert!(desk.edit(&Edit::Put { id, at: [f64::NAN, 0.0, 0.0], facing: None }, Some(1)).is_err());
    assert_eq!(desk.film().people[0].place.position, [0.2, 0.0, 0.0]);
}

#[test]
fn a_shot_dragged_past_another_takes_its_length_along() {
    let (mut desk, ids) = four();
    desk.edit(&Edit::ShotEnds { id: ids[0], at: 3.0 }, None).unwrap();
    assert_eq!(starts(&desk), [(ids[0], 0.0), (ids[1], 3.0), (ids[2], 5.0), (ids[3], 7.5)]);
    desk.edit(&Edit::MoveShot { id: ids[0], from: 1.6 }, None).unwrap();
    assert_eq!(starts(&desk), [(ids[1], 0.0), (ids[0], 2.0), (ids[2], 5.0), (ids[3], 7.5)]);
    desk.edit(&Edit::MoveShot { id: ids[1], from: 100.0 }, None).unwrap();
    assert_eq!(starts(&desk).last().unwrap().0, ids[1]);
    desk.edit(&Edit::MoveShot { id: ids[1], from: -100.0 }, None).unwrap();
    assert_eq!(starts(&desk)[0], (ids[1], 0.0));
}

#[test]
fn an_edge_stops_at_the_next_shot_and_the_last_edge_is_the_films() {
    let (mut desk, ids) = four();
    desk.edit(&Edit::ShotEnds { id: ids[1], at: 9.0 }, None).unwrap();
    assert!((starts(&desk)[2].1 - (7.5 - LEAST)).abs() < 1e-9);
    desk.edit(&Edit::Ends { with: Edge::Black }, None).unwrap();
    desk.edit(&Edit::ShotEnds { id: ids[3], at: 12.0 }, None).unwrap();
    assert_eq!(desk.length(), 12.0);
    assert_eq!(edges(desk.film()), [Edge::Nothing, Edge::Black], "it still ends in black");
}

#[test]
fn the_first_shot_removed_leaves_no_gap() {
    let (mut desk, ids) = four();
    desk.edit(&Edit::Remove { id: ids[0] }, None).unwrap();
    assert_eq!(starts(&desk)[0], (ids[1], 0.0));
}

#[test]
fn a_shot_goes_where_the_playhead_is() {
    let (mut desk, ids) = four();
    desk.edit(&Edit::AddShot { kind: Suggestion::FromBelow, at: 5.0 }, None).unwrap();
    assert_eq!(desk.film().shots.len(), 4, "in place of the one that starts there");
    assert_eq!(starts(&desk)[2].0, ids[2]);
    desk.edit(&Edit::AddShot { kind: Suggestion::Follow, at: 6.0 }, None).unwrap();
    assert_eq!(desk.film().shots.len(), 5);
    desk.edit(&Edit::CutHere { at: 1.0 }, None).unwrap();
    assert!(desk.edit(&Edit::CutHere { at: 1.0 }, None).is_err());
}

#[test]
fn a_suggested_shot_stays_one_when_it_is_changed() {
    let (mut desk, ids) = four();
    let set = ShotSet { lens: Some(26.0), handheld: Some(0.25), moves: Some(CameraMove::Closer), blur: Some(0.6), follows_talker: Some(true), ..ShotSet::default() };
    desk.edit(&Edit::Shot { id: ids[2], set }, None).unwrap();
    let shot = desk.film().shots.iter().find(|s| s.id == ids[2]).unwrap();
    let ShotCamera::Suggested { changes, .. } = &shot.camera else { panic!("it is by hand") };
    assert_eq!((changes.fov, changes.moves), (Some(26.0), Some(CameraMove::Closer)));
    assert!((handheld(changes.shake) - 0.25).abs() < 1e-9);
    assert!(changes.focus.unwrap().follows_talker);
}

#[test]
fn a_walk_reaches_its_mark_whatever_is_moved_after() {
    let mut desk = desk();
    let id = people(&desk)[1];
    desk.edit(&Edit::Walk { person: id, to: [2.0, 0.0, 0.0], from: 1.0 }, None).unwrap();
    let walk = |desk: &Desk| desk.film().people[1].actions.iter().position(|a| matches!(a.what, ActionKind::Walk { .. })).unwrap();
    let n = walk(&desk);
    let span = desk.film().people[1].actions[n].span;
    desk.edit(&Edit::Put { id, at: [-3.0, 0.0, 0.0], facing: None }, None).unwrap();
    desk.edit(&Edit::Action { person: id, n, from: span.from, to: span.from + 0.5 }, None).unwrap();
    assert_eq!(stands(&desk.film().people[1], 9.0), [2.0, 0.0, 0.0]);
    // Dragging the mark about is one walk and not many.
    for x in [2.1, 2.2] {
        desk.edit(&Edit::Walk { person: id, to: [x, 0.0, 0.0], from: span.from }, Some(3)).unwrap();
    }
    assert_eq!(desk.film().people[1].actions.iter().filter(|a| matches!(a.what, ActionKind::Walk { .. })).count(), 1);
}

#[test]
fn two_things_of_one_part_of_him_are_never_at_once() {
    let mut desk = desk();
    let id = people(&desk)[0];
    desk.edit(&Edit::Play { person: id, animation: clip("wave"), from: 0.0, to: 6.0 }, None).unwrap();
    desk.edit(&Edit::Play { person: id, animation: clip("point"), from: 2.0, to: 3.0 }, None).unwrap();
    let body: Vec<_> = desk.film().people[0].actions.iter().filter(|a| lane_of(&a.what) == Lane::Body).map(|a| (a.span.from, a.span.to)).collect();
    assert_eq!(body, [(0.0, 2.0), (2.0, 3.0), (3.0, 6.0)]);
    let other = people(&desk)[1];
    let target = Some(Target::Person { id: other, offset: [0.0; 3] });
    desk.edit(&Edit::LooksAt { person: id, target, from: 0.0, to: 10.0 }, None).unwrap();
    assert_eq!(desk.film().people[0].actions.iter().filter(|a| lane_of(&a.what) == Lane::Body).count(), 3, "he looks while he waves");
    assert!(desk.edit(&Edit::LooksAt { person: id, target: Some(Target::Person { id, offset: [0.0; 3] }), from: 0.0, to: 1.0 }, None).is_err());
}

#[test]
fn a_take_sets_the_line_and_can_be_changed_for_another() {
    let mut desk = desk();
    let person = people(&desk)[0];
    let id = match desk.film().lines.iter().find(|l| l.person == person) {
        Some(line) => line.id,
        None => {
            desk.edit(&Edit::AddLine { person, at: 0.7 }, None).unwrap();
            desk.picked().unwrap()
        }
    };
    desk.edit(&Edit::Line { id, set: LineSet { text: Some("That thing just ate my dollar.".to_owned()), ..LineSet::default() } }, None).unwrap();
    let take = |seconds: usize| Recording { id: 0, name: "Take".to_owned(), sample_rate: 1000, channels: 1, samples: vec![1i16; seconds * 1000].into() };
    desk.edit(&Edit::AddTake { id, recording: take(1), mouth: None, words: None }, None).unwrap();
    desk.edit(&Edit::AddTake { id, recording: take(2), mouth: None, words: None }, None).unwrap();
    let line = |desk: &Desk| desk.film().lines.iter().find(|l| l.id == id).unwrap().clone();
    let two = line(&desk);
    assert_eq!((two.takes.len(), two.words.len()), (2, 6));
    assert!((two.span.to - two.span.from - 2.0).abs() < 1e-9);
    desk.edit(&Edit::Take { id, take: two.takes[0] }, None).unwrap();
    assert!((line(&desk).span.to - two.span.from - 1.0).abs() < 1e-9);
    desk.edit(&Edit::LineSpan { id, from: 0.0, to: 9.0 }, None).unwrap();
    assert!((line(&desk).span.to - 1.0).abs() < 1e-9, "a sound is not stretched");
    desk.edit(&Edit::RemoveTake { id, take: two.takes[0] }, None).unwrap();
    assert_eq!(line(&desk).audio, Some(AudioSource::Recording { id: two.takes[1] }));
    let text = desk.film().save().unwrap();
    assert_eq!(short_film::Film::open(&text).unwrap(), *desk.film());
    desk.edit(&Edit::Remove { id }, None).unwrap();
    assert!(desk.film().recordings.is_empty(), "what was recorded for a line goes with it");
}

#[test]
fn everything_can_be_removed_and_brought_back() {
    let mut desk = desk();
    let was = desk.film().clone();
    let film = desk.film();
    let ids: Vec<Id> = film.lines.iter().map(|l| l.id).chain(film.lights.iter().map(|l| l.id)).chain(film.people.iter().map(|p| p.id)).collect();
    for id in &ids {
        desk.edit(&Edit::Remove { id: *id }, None).unwrap();
    }
    assert!(desk.film().people.is_empty() && desk.film().lines.is_empty());
    for _ in &ids {
        desk.undo().unwrap();
    }
    assert_eq!(*desk.film(), was);
}

#[test]
fn it_plays_round_or_stops_at_the_end() {
    let mut desk = desk();
    desk.toggle();
    desk.tick(9.5);
    desk.tick(1.0);
    assert!((desk.head - 0.5).abs() < 1e-9 && desk.playing);
    desk.looping = false;
    desk.tick(20.0);
    assert!(!desk.playing && desk.head == desk.length());
    desk.toggle();
    assert_eq!(desk.head, 0.0);
}

#[test]
fn a_call_reads_as_an_edit() {
    let read = |text: &str| serde_json::from_str::<Edit>(text);
    assert_eq!(read(r#"{"do":"cut_for_me"}"#).unwrap(), Edit::CutForMe {});
    assert!(read(r#"{"do":"shot","id":4,"set":{"lens":26}}"#).is_ok());
    assert!(read(r#"{"do":"shot","id":4,"set":{"zoom":26}}"#).is_err());
    assert!(read(r#"{"do":"add_take"}"#).is_err(), "sound is never in a call");
    for name in Edit::NAMES {
        let why = read(&format!(r#"{{"do":"{name}"}}"#)).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(!why.contains("unknown variant"), "{name}: {why}");
    }
}

#[test]
fn a_lens_is_the_same_there_and_back_in_every_shape() {
    let desk = desk();
    for size in [[1920, 1080], [1080, 1080], [1080, 1920]] {
        let camera = short_film::evaluate(desk.film(), 1.0, size).camera;
        let back = moment::film_camera(&moment::stage_camera(&camera, size), size, Some(&camera));
        assert!((back.fov - camera.fov).abs() < 1e-3, "{size:?}: {} {}", back.fov, camera.fov);
        assert_eq!(back.focus, camera.focus);
    }
}

#[test]
fn the_stage_has_everybody_of_the_film_under_their_own_number() {
    let desk = desk();
    let stage = moment::moment(desk.film(), 0.5, [640, 360], &|_, _| None);
    assert_eq!(stage.people.iter().map(|p| p.id).collect::<Vec<_>>(), desk.film().people.iter().map(|p| p.id).collect::<Vec<_>>());
    assert_eq!(stage.lights.len(), desk.film().lights.len());
    assert!(stage.people.iter().all(|p| p.object.starts_with("bipd:")));
}

#[test]
fn a_drag_that_comes_back_leaves_no_step_and_takes_none_before_it() {
    let mut desk = desk();
    desk.edit(&Edit::BlackBars { on: true }, None).unwrap();
    let shots = desk.film().shots.len();
    let id = desk.film().people[0].id;
    let at = desk.film().people[0].place.position;
    for x in [0.5, 0.0, 0.25, 0.0, 0.0] {
        desk.edit(&Edit::Put { id, at: [at[0] + x, at[1], at[2]], facing: None }, Some(7)).unwrap();
    }
    assert_eq!(desk.steps(true).collect::<Vec<_>>(), ["Black bars"]);
    assert_eq!(desk.undo().as_deref(), Some("Black bars"));
    assert_eq!((desk.steps(false).count(), desk.film().black_bars, desk.film().shots.len()), (1, false, shots));
}

#[test]
fn two_looks_of_one_body_are_two_people() {
    let mut desk = desk();
    let marine = Cast { model: "bipd:marine".to_owned(), ..cast("Marine") };
    let johnson = Cast { variant: Some("johnson".to_owned()), ..marine.clone() };
    // The written form is taken for the body too.
    let dress = Cast { model: "bipd:marine#johnson_dress".to_owned(), ..marine.clone() };
    for who in [marine, johnson, dress] {
        desk.edit(&Edit::AddPerson { who, at: None }, None).unwrap();
    }
    let added: Vec<_> = desk.film().people[2..].iter().map(|p| (p.model.as_str(), p.variant.as_deref())).collect();
    assert_eq!(added, [("bipd:marine", None), ("bipd:marine", Some("johnson")), ("bipd:marine", Some("johnson_dress"))]);
    let size = [320, 180];
    let drawn = moment::moment(desk.film(), 0.0, size, &|_, _| None);
    let drawn: Vec<_> = drawn.people[2..].iter().map(|p| p.variant.as_deref()).collect();
    assert_eq!(drawn, [None, Some("johnson"), Some("johnson_dress")], "each is drawn as he is");
}

#[test]
fn a_film_that_names_only_bodies_still_opens() {
    let person = desk().film().people[0].clone();
    let mut old = serde_json::to_value(&person).unwrap();
    old.as_object_mut().unwrap().remove("variant");
    let read: short_film::Person = serde_json::from_value(old).unwrap();
    assert_eq!((read.model.as_str(), read.variant), ("bipd:Johnson", None));
}
