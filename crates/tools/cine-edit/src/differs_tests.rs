use crate::change::Change;
use crate::differs::{Part, Way, differs, put_back};
use crate::doc::{Cinematic, Point};
use crate::edit::Ripple;
use crate::timeline::{Camera, Fade, Kind, Stand, What};

/// Two shots from a camera point, 60 ticks each.
fn doc() -> (Cinematic, [u64; 2]) {
    let mut doc = Cinematic::new("Lake", "example");
    doc.points.push(Point { name: "gate".into(), position: [1.0, 2.0, 3.0], orientation: [0.0; 3] });
    let shot = |at| Change::AddClip {
        track: None,
        actor: None,
        name: Some(format!("shot {at}")),
        at,
        len: 60,
        fade_in: Fade::default(),
        fade_out: Fade::default(),
        ripple: Ripple::Off,
        what: What::Camera(Camera::new(Stand::Point { point: "gate".into() })),
    };
    let doc = changed(&doc, &[shot(0), shot(60)]);
    let line = doc.to_timeline();
    let ids: Vec<u64> = line.main.tracks.iter().filter(|t| t.kind == Kind::Camera).flat_map(|t| &t.clips).map(|c| c.id).collect();
    (doc, [ids[0], ids[1]])
}

fn changed(doc: &Cinematic, changes: &[Change]) -> Cinematic {
    let mut line = doc.to_timeline();
    line.apply(changes).unwrap();
    doc.with_timeline(line)
}

#[test]
fn the_same_document_differs_in_nothing() {
    let (doc, _) = doc();
    assert_eq!(differs(&doc, &doc), []);
}

#[test]
fn a_part_is_put_back_alone() {
    let (saved, [first, second]) = doc();
    let name = Change::SetClip { clip: first, name: Some("gate_wide".into()), mute: None, fade_in: None, fade_out: None, what: None };
    let mut now = changed(&saved, &[name, Change::RemoveClips { clips: vec![second], ripple: Ripple::Off }]);
    now.title = "The arrival".into();
    now.points[0].position[0] = 9.0;
    let all = differs(&saved, &now);
    assert_eq!(all, [
        (Part::Title, Way::Changed),
        (Part::Clip(first), Way::Changed),
        (Part::Clip(second), Way::Gone),
        (Part::Point("gate".into()), Way::Changed),
    ]);
    put_back(&mut now, &saved, &Part::Clip(second)).unwrap();
    assert_eq!(now.title, "The arrival");
    assert_eq!(differs(&saved, &now).len(), 3);
    for (part, _) in differs(&saved, &now) {
        put_back(&mut now, &saved, &part).unwrap();
    }
    assert_eq!(differs(&saved, &now), []);
    assert_eq!(now.to_timeline().main, saved.to_timeline().main);
}

#[test]
fn what_is_new_goes_and_a_track_comes_back_with_its_clips() {
    let (saved, [first, second]) = doc();
    let track = saved.to_timeline().main.track_of(first).unwrap().id;
    let mut now = changed(&saved, &[Change::RemoveTrack { track }]);
    assert_eq!(differs(&saved, &now), [(Part::Track(track), Way::Gone)]);
    put_back(&mut now, &saved, &Part::Track(track)).unwrap();
    assert!([first, second].iter().all(|id| now.to_timeline().main.clip(*id).is_ok()));

    let mut now = changed(&saved, &[Change::Duplicate { clips: vec![second] }]);
    let added = differs(&saved, &now);
    assert!(matches!(added[..], [(Part::Clip(_), Way::Added)]), "{added:?}");
    put_back(&mut now, &saved, &added[0].0).unwrap();
    assert_eq!(differs(&saved, &now), []);
}

#[test]
fn a_point_a_shot_stands_on_is_not_taken_away() {
    let (now, _) = doc();
    let saved = Cinematic { points: Vec::new(), ..Cinematic::new("Lake", "example") };
    let mut doc = now.clone();
    assert!(put_back(&mut doc, &saved, &Part::Point("gate".into())).is_err());
    assert_eq!(doc, now, "a refusal changes nothing");
}
