//! Mouths laid along a Face clip, and which clip and track they go on. The
//! lines are invented and nothing is heard: `api::tests::cinematic_authoring_tests`
//! has the sound.
use super::*;

const SOUND: &str = "d\\line";

fn says_it(who: Option<&str>) -> What {
    What::Dialogue(Line { sound: SOUND.into(), speaker: who.map(str::to_owned), subtitle: String::new() })
}

/// A cinematic with miranda in it.
fn lake() -> Cinematic {
    let mut doc = Cinematic::new("Lake", "example");
    let cast = acts::cast(&doc.to_timeline(), "miranda", [0.0; 3], 0.0).unwrap();
    line::change(&mut doc, &[cast]).unwrap();
    doc
}

/// Puts a clip in, on a track of `actor`'s or on anybody's: its id.
fn add(doc: &mut Cinematic, actor: Option<&str>, at: u32, len: u32, what: What) -> u64 {
    let mut put = line::put(None, "one", at, len, what);
    if let Change::AddClip { actor: a, .. } = &mut put {
        *a = actor.map(str::to_owned);
    }
    *line::change(doc, &[put]).unwrap().last().unwrap()
}

fn face(at: u32, len: u32) -> Clip {
    Clip::new(0, "mouth", at, len, What::Face(Face { mouth: None, expression: None }))
}

fn keys(all: &[(f64, f64)]) -> Keyed<f64> {
    Keyed::Curve(Curve::new(all.iter().map(|(at, v)| Key::eased(*at, *v, Ease::Linear)).collect()).unwrap())
}

fn one(at: u32, ticks: u32, shape: Shape, weight: Keyed<f64>) -> Said {
    let mut mouth = MouthKeys::default();
    mouth.set(shape, weight).unwrap();
    Said { at, ticks, mouth }
}

#[test]
fn lines_are_laid_where_they_are_said_and_shut_between() {
    let open = one(30, 20, Shape::Open, keys(&[(0.0, 0.5), (10.0, 1.0), (20.0, 0.5)]));
    let wide = one(60, 10, Shape::Wide, Keyed::Fixed(1.0));
    let mouth = laid(&face(20, 60), &[open.clone(), wide]).unwrap();
    // The face starts at 20: its content is that much behind.
    for (tick, open, wide) in [(20.0, 0.0, 0.0), (29.0, 0.0, 0.0), (30.0, 0.5, 0.0), (40.0, 1.0, 0.0), (55.0, 0.0, 0.0), (65.0, 0.0, 1.0), (75.0, 0.0, 0.0)] {
        let at = mouth.weights_at(tick - 20.0);
        for (shape, want) in [(Shape::Open, open), (Shape::Wide, wide)] {
            let made = at.get(shape);
            assert!((made - want).abs() < 1e-9, "{} at {tick}: {made}, want {want}", shape.name());
        }
    }
    assert!(mouth.get(Shape::Round).is_none(), "a shape nobody makes has no row");
    // At half speed its content passes half as fast, and the picture is the
    // same.
    let mut slow = face(20, 60);
    (slow.speed, slow.from) = (0.5, 8.0);
    let mouth = laid(&slow, &[open]).unwrap();
    let made = mouth.weights_at(slow.content(40.0)).get(Shape::Open);
    assert!((made - 1.0).abs() < 1e-9, "{made} at 40, want 1");
}

#[test]
fn of_two_lines_at_once_the_first_has_the_say() {
    let first = one(0, 20, Shape::Open, keys(&[(0.0, 1.0), (20.0, 1.0)]));
    let second = one(10, 30, Shape::Open, keys(&[(0.0, 0.2), (30.0, 0.2)]));
    let mouth = laid(&face(0, 40), &[first, second]).unwrap();
    assert_eq!(mouth.weights_at(15.0).get(Shape::Open), 1.0);
    assert!((mouth.weights_at(40.0).get(Shape::Open) - 0.2).abs() < 1e-9);
}

#[test]
fn a_line_is_said_by_whom_it_names_or_whose_track_it_is_on() {
    let mut doc = lake();
    let named = add(&mut doc, None, 10, 20, says_it(Some("miranda")));
    let hers = add(&mut doc, Some("miranda"), 40, 20, says_it(None));
    let nobodys = add(&mut doc, None, 70, 20, says_it(None));
    let line = doc.to_timeline();
    let who = |id| speaker(&line, line.main.clip(id).unwrap());
    assert_eq!((who(named), who(hers), who(nobodys)), (Some("miranda"), Some("miranda"), None));
    let ids = |from, to| says(&line, "miranda", from, to).iter().map(|c| c.id).collect::<Vec<_>>();
    assert_eq!(ids(0, 100), [named, hers]);
    assert!(ids(30, 40).is_empty(), "one has ended and the other has not started");
    assert_eq!(ids(29, 41), [named, hers]);
}

#[test]
fn a_mouth_goes_on_the_bar_that_waits_for_it_or_on_a_track_with_room() {
    let mut doc = lake();
    let say = add(&mut doc, Some("miranda"), 10, 20, says_it(None));
    let look = add(&mut doc, Some("miranda"), 0, 60, What::Face(Face { mouth: None, expression: Some("angry".into()) }));
    let line = doc.to_timeline();
    let of = line.main.clip(say).unwrap();
    assert_eq!(over(&line, "miranda", of).map(|c| c.id), Some(look), "her look has no mouth yet");
    // Once it has one, another line gets a bar beside it.
    let shaped = What::Face(Face { mouth: Some(MouthKeys::default()), expression: Some("angry".into()) });
    line::change(&mut doc, &[acts::with(look, shaped)]).unwrap();
    let line = doc.to_timeline();
    assert_eq!(over(&line, "miranda", of).map(|c| c.id), None);
    let first = place(&mut doc, "miranda", &face(10, 20)).unwrap();
    let after = place(&mut doc, "miranda", &face(30, 20)).unwrap();
    let line = doc.to_timeline();
    let track = |id| line.main.track_of(id).unwrap().id;
    assert_ne!(track(first), track(look), "that track is full");
    assert_eq!(track(first), track(after), "and this one has room");
    assert_eq!(line.main.actor_of(track(first)), Some("miranda"));
    let same = line.main.clip(first).unwrap();
    assert_eq!(over(&line, "miranda", same).map(|c| c.id), Some(first), "as long as the line is");
}

#[test]
fn what_follows_the_sound_alone_is_said() {
    let made = |by_sound: Vec<String>| Shaped { clip: 1, actor: "miranda".into(), by_sound }.says();
    assert!(!made(Vec::new()).contains("sound"));
    assert!(made(vec!["x05_mir".into()]).contains("x05_mir"));
}
