//! The page's edits of a package cinematic's timeline, and a level's own
//! cutscene copied into one, over an invented script.
use super::*;
use crate::app::cinematics::authored::{Template, apply, empty, fill};
use crate::app::cinematics::set_piece::read;
use ::workspace::cinematic::{Watcher, Watching};

const SRC: &str = "(script static void intro\n  (begin\n    (cinematic_start)\n    (camera_control true)\n    \
    (camera_set cam_a 0)\n    (object_create chief)\n    (object_teleport chief flag_one)\n    \
    (recording_play chief chief_walk)\n    (sound_impulse_start sound\\music\\intro none 1)\n    \
    (sleep 30)\n    (camera_set cam_b 60)\n    (cinematic_set_title title_one)\n    \
    (sleep 90)\n    (cinematic_set_title title_one)\n    (fade_out 1 1 1 15)\n    (camera_control false)\n    (cinematic_stop)))\n";

/// Two shots of 75 ticks from points `a` and `b`.
fn two() -> Cinematic {
    let mut doc = Cinematic::new("Intro", "example");
    fill(&mut doc, Template::TwoShot, [0.0; 3], [1.0, 0.0, 0.0]);
    doc
}

fn shots(doc: &Cinematic) -> Vec<(String, u32, u32)> {
    let line = doc.to_timeline();
    clips(&line, Kind::Camera).iter().map(|c| (c.name.clone(), c.at, c.end())).collect()
}

fn named(all: &[(&str, u32, u32)]) -> Vec<(String, u32, u32)> {
    all.iter().map(|(n, a, b)| ((*n).to_owned(), *a, *b)).collect()
}

#[test]
fn a_document_of_shots_takes_a_change_in_one_step() {
    let mut doc = two();
    let ids: Vec<u64> = clips(&doc.to_timeline(), Kind::Camera).iter().map(|c| c.id).collect();
    change(&mut doc, &[Change::Roll { left: ids[0], right: ids[1], to: 60 }]).unwrap();
    assert!(doc.shots.is_empty() && doc.timeline.is_some());
    let at: Vec<(u32, u32)> = shots(&doc).iter().map(|(_, a, b)| (*a, *b)).collect();
    assert_eq!(at, [(0, 60), (60, 150)]);
}

#[test]
fn the_older_edits_work_on_a_timeline() {
    let mut doc = two();
    let line = doc.to_timeline();
    doc = doc.with_timeline(line);
    apply(&mut doc, &Edit::ShotSet { index: 0, ticks: Some(30), travel: None }).unwrap();
    apply(&mut doc, &Edit::ShotSet { index: 1, ticks: None, travel: Some(15) }).unwrap();
    let shot = Shot::Cut { point: "a".into(), ticks: 20, travel: 5 };
    let at = apply(&mut doc, &Edit::ShotAdd { after: Some(0), shot }).unwrap();
    assert_eq!(at, 1);
    let when: Vec<(u32, u32)> = shots(&doc).iter().map(|(_, a, b)| (*a, *b)).collect();
    assert_eq!(when, [(0, 30), (30, 50), (50, 125)]);
    let line = doc.to_timeline();
    let come: Vec<u32> = clips(&line, Kind::Camera).iter().map(|c| c.fade_in.ticks).collect();
    assert_eq!(come, [0, 5, 15]);
    let title = |index, tick, seconds| Edit::TitleSet { index, name: None, text: Some("The lake".into()), tick, seconds };
    let i = apply(&mut doc, &title(None, Some(10), None)).unwrap();
    apply(&mut doc, &title(Some(i), Some(40), Some([0.5, 1.0, 0.5]))).unwrap();
    let line = doc.to_timeline();
    let t = clips(&line, Kind::Title)[0];
    assert_eq!((t.at, t.len, t.fade_in.ticks, t.fade_out.ticks), (40, 60, 15, 15));
    apply(&mut doc, &Edit::TitleRemove(0)).unwrap();
    assert!(clips(&doc.to_timeline(), Kind::Title).is_empty());
    // A point a shot of the timeline stands on stays.
    assert!(matches!(apply(&mut doc, &Edit::PointRemove(0)), Err(Refusal::Refused(_))));
}

#[test]
fn a_shot_from_here_takes_over_goes_before_or_fills() {
    // In the middle of the first.
    let mut doc = two();
    let first = shots(&doc)[0].0.clone();
    let second = shots(&doc)[1].0.clone();
    let made = shot_here(&mut doc, 30, [1.0; 3], [0.0; 3]).unwrap();
    assert_eq!(made.len(), 1);
    assert_eq!(shots(&doc), named(&[(&first, 0, 30), ("shot_1", 30, 75), (&second, 75, 150)]));
    assert_eq!(doc.points.last().map(|p| p.position), Some([1.0; 3]));
    // At the first tick of one, before it.
    shot_here(&mut doc, 75, [2.0; 3], [0.0; 3]).unwrap();
    assert_eq!(shots(&doc)[2..], named(&[("shot_2", 75, 165), (&second, 165, 240)]));
    // After them all.
    shot_here(&mut doc, 240, [3.0; 3], [0.0; 3]).unwrap();
    assert_eq!(shots(&doc).last(), named(&[("shot_3", 240, 330)]).last());
    // Into nothing.
    let mut doc = Cinematic::new("Empty", "example");
    shot_here(&mut doc, 0, [0.0; 3], [0.0; 3]).unwrap();
    assert_eq!(shots(&doc), named(&[("shot_1", 0, PUT_IN)]));
}

#[test]
fn an_empty_document_is_filled_once() {
    let mut doc = Cinematic::new("Intro", "example");
    let fill = Edit::Fill { template: Template::Orbit, eye: [0.0; 3], forward: [1.0, 0.0, 0.0] };
    assert!(empty(&doc));
    apply(&mut doc, &fill).unwrap();
    assert_eq!(doc.shots.len(), 4);
    assert!(matches!(apply(&mut doc, &fill), Err(Refusal::Refused(_))));
    let watching = Watching { player: Watcher::Hidden, bars: true };
    let about = Edit::About { title: Some("  The lake ".into()), start: None, watching: Some(watching) };
    apply(&mut doc, &about).unwrap();
    assert_eq!((doc.title.as_str(), doc.watching), ("The lake", watching));
}

#[test]
fn a_levels_own_cutscene_is_copied_with_nothing_guessed() {
    let mut piece = read(SRC, "intro", &|_| false).unwrap();
    piece.time_recordings(&|n| (n == "chief_walk").then_some(45));
    let points = ["cam_a", "cam_b", "cam_c"].map(|n| CameraPoint { name: n.into(), position: [1.0, 2.0, 3.0], orientation: [0.0; 3] });
    let flags = [MapFlag { name: "flag_one".into(), position: [7.0, 8.0, 9.0], facing: [0.5, 0.0] }];
    let mut doc = Cinematic::new("intro", "example");
    copied(&mut doc, &piece, SRC, &Found { points: &points, flags: &flags }).unwrap();
    // Only the points it goes to.
    let names: Vec<&str> = doc.points.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["cam_a", "cam_b"]);
    let line = doc.to_timeline();
    assert_eq!(line.main.tracks[0].kind, Kind::Camera);
    assert_eq!(doc.ticks(), piece.ticks);
    let cam_b = clips(&line, Kind::Camera)[1];
    assert_eq!((cam_b.name.as_str(), cam_b.at, cam_b.fade_in.ticks), ("cam_b", 30, 60));
    // The chief stands where the first teleport puts him, and the document
    // makes him: neither call is there twice.
    assert_eq!(line.cast[0].position, [7.0, 8.0, 9.0]);
    assert_eq!(line.cast[0].yaw, 0.5);
    let walk = clips(&line, Kind::Body)[0];
    assert_eq!((walk.name.as_str(), walk.at, walk.len), ("chief_walk", 0, 45));
    assert_eq!(clips(&line, Kind::Sound)[0].name, "intro");
    // One title by a name: the second stays a call, as the fade does.
    assert_eq!(clips(&line, Kind::Title).len(), 1);
    let calls: Vec<String> = clips(&line, Kind::Event)
        .iter()
        .filter_map(|c| match &c.what {
            What::Event(e) => Some(e.call.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(calls, ["(cinematic_set_title title_one)", "(fade_out 1 1 1 15)"]);
}
