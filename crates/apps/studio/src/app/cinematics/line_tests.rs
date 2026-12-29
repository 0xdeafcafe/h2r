//! The page's edits of a package cinematic's timeline, and a level's own
//! cutscene copied into one, over an invented script.
use super::*;
use crate::app::cinematics::authored::{Template, apply, empty, fill};
use crate::app::cinematics::set_piece::read;
use ::workspace::cinematic::{Watcher, Watching};
use hs::cinematic::level::{CameraPoint, Flag as MapFlag};

use crate::app::cinematics::named::{Named, TitleWords};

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
    let level = Level::new(0, points.to_vec(), flags.to_vec(), Vec::new());
    let found = Found { level: &level, lenses: &[], cameras: &Cameras::new(), picture: false };
    copied(&mut doc, &piece, SRC, &found).unwrap();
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

/// A scene as the campaign's are: the camera and everybody in it play an
/// animation from one place, and its lights and its lines are elsewhere.
const SCENE: &str = "(script static void scene\n  (begin\n    (fade_out 0 0 0 0)\n    (camera_set_field_of_view 40 0)\n    \
    (camera_set_animation_relative \"cam\\\\graph\" shot_one none flag_one)\n    (object_create_anew guide)\n    \
    (object_create_anew watcher)\n    \
    (custom_animation_relative guide \"guide\\\\graph\" walk false middle)\n    \
    (scenery_animation_start_relative ship \"ship\\\\graph\" fly middle)\n    (fade_in 0 0 0 10)\n    \
    (sound_impulse_start says\\\\hello guide 1)\n    (sleep 20)\n    (camera_set_field_of_view 60 0)\n    (sleep 20)\n    \
    (cinematic_set_title title_one)\n    (camera_set_animation_relative \"cam\\\\graph\" shot_two none flag_one)\n    \
    (custom_animation_relative guide \"guide\\\\graph\" sit false middle)\n    (sleep 60)))\n";

/// The level of [`SCENE`]: what it names, and where that is.
fn scene_level() -> Level {
    let flags = vec![MapFlag { name: "flag_one".into(), position: [1.0, 2.0, 3.0], facing: [0.0; 2] }];
    let mut level = Level::new(0, Vec::new(), flags, Vec::new());
    let named = |name: &str, x: f32, person| Named { name: name.into(), object: None, position: [x, 0.0, 0.0], yaw: 0.25, person };
    level.named = vec![named("guide", 5.0, true), named("watcher", 6.0, true), named("ship", 7.0, false), named("middle", 8.0, false)];
    level.words = vec![TitleWords { name: "title_one".into(), text: "One".into(), seconds: [0.5, 1.0, 0.5] }];
    level
}

/// [`SCENE`] as a document.
fn scene(picture: bool) -> (Cinematic, SetPiece) {
    scene_of(SCENE, picture)
}

fn scene_of(source: &str, picture: bool) -> (Cinematic, SetPiece) {
    let level = scene_level();
    let mut piece = read(source, "scene", &|_| false).unwrap();
    for a in &mut piece.actors {
        a.placed = level.object(&a.name).map(|n| n.position);
    }
    let key = |x: usize| Key { position: [x as f32, 0.0, 0.0], orientation: [0.0; 3] };
    let shot = |n: &str| (("cam\\graph".to_owned(), n.to_owned()), (0..40).map(key).collect::<Vec<Key>>());
    let cameras = Cameras::from([shot("shot_one"), shot("shot_two")]);
    let lenses = told::lenses(&[], &piece.calls);
    let mut doc = Cinematic::new("scene", "example");
    copied(&mut doc, &piece, source, &Found { level: &level, lenses: &lenses, cameras: &cameras, picture }).unwrap();
    (doc, piece)
}

#[test]
fn a_disc_scene_has_its_camera_and_its_people_where_they_play() {
    use ::workspace::cinematic::Player;
    for picture in [true, false] {
        let (doc, _) = scene(picture);
        assert_eq!(shots(&doc), named(&[("shot_one", 0, 40), ("shot_two", 40, 100)]));
        assert_eq!(doc.flags.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["flag_one"]);
        let player = Player::new(&doc).unwrap();
        let seen = |t: f64| player.at(t).camera.unwrap();
        // In the frame of the flag, a key a tick.
        assert_eq!(seen(10.0).position, [11.0, 2.0, 3.0]);
        assert_eq!(seen(41.0).position, [2.0, 2.0, 3.0]);
        assert_eq!([0.0, 19.0, 20.0, 39.0, 41.0].map(|t| seen(t).fov), [40.0, 40.0, 60.0, 60.0, 60.0].map(Some));
        let guide = |t: f64| player.at(t).actors.into_iter().find(|a| a.actor == "guide").unwrap();
        assert_eq!((guide(10.0).position, guide(10.0).yaw), ([8.0, 0.0, 0.0], 0.25));
        // Black, and gone a third of a second later.
        assert_eq!(player.at(0.0).fades[0].amount, 1.0);
        assert!(player.at(10.0).fades.is_empty());
        let title = &player.at(60.0).titles[0];
        assert_eq!((title.title.as_str(), title.opacity), ("title_one", 1.0));
        assert!(player.at(86.0).titles.is_empty());
    }
}

#[test]
fn the_picture_has_everybody_and_the_copy_keeps_what_it_cannot_make() {
    let cast = |doc: &Cinematic| doc.to_timeline().cast.iter().map(|a| a.name.clone()).collect::<Vec<_>>();
    let (shown, _) = scene(true);
    assert_eq!(cast(&shown), ["guide", "watcher", "ship"]);
    let line = shown.to_timeline();
    assert!(clips(&line, Kind::Event).is_empty(), "nobody runs its calls");
    let what = |k| clips(&line, k).iter().map(|c| (c.name.clone(), c.at, c.end())).collect::<Vec<_>>();
    // What ends stays at its last frame until its actor does something else.
    assert_eq!(what(Kind::Body), named(&[("walk", 0, 40), ("fly", 0, 100), ("sit", 40, 100)]));
    assert!(matches!(&clips(&line, Kind::Dialogue)[0].what, What::Dialogue(l) if l.speaker.as_deref() == Some("guide")));

    let (mine, _) = scene(false);
    assert_eq!(cast(&mine), ["guide", "ship"]);
    let calls = clips(&mine.to_timeline(), Kind::Event).iter().map(|c| c.name.clone()).collect::<Vec<_>>();
    assert_eq!(calls, ["object_create_anew", "scenery_animation_start_relative", "sound_impulse_start"]);
    let source = mine.compiled().source;
    assert!(source.contains(r#"(custom_animation_relative guide "guide\\graph" "walk" false middle)"#), "{source}");
}

#[test]
fn the_copy_goes_on_making_the_scenery_it_has_no_clip_for() {
    let at = "(object_create_anew guide)";
    let source = SCENE.replace(at, &format!("{at}\n    (object_create_anew ship)\n    (object_teleport ship flag_one)"));
    let (mine, _) = scene_of(&source, false);
    let events = clips(&mine.to_timeline(), Kind::Event).iter().map(|c| c.name.clone()).collect::<Vec<_>>();
    assert_eq!(events[..2], ["object_create_anew", "object_teleport"], "{events:?}");
    let built = mine.compiled().source;
    let [made, put, flies] = ["(object_create_anew ship)", "(object_teleport ship flag_one)", "(scenery_animation_start_relative ship"]
        .map(|call| built.find(call).unwrap_or_else(|| panic!("no {call} in {built}")));
    assert!(made < put && put < flies, "{built}");
    assert_eq!(built.matches("(object_create guide)").count(), 1, "the guide has a clip, so the build makes him: {built}");
    assert!(!built.contains("(object_create_anew guide)"), "{built}");
}

/// What the calls of `doc` do as clips, read from the script a build makes.
fn called(doc: &Cinematic) -> Cinematic {
    let level = scene_level();
    let (calls, made) = calls_of(doc).expect("it makes calls");
    assert_eq!(made, ["guide"], "a build makes who has a clip");
    let mut piece = read(&calls.compiled().source, "scene", &|_| false).unwrap();
    for a in &mut piece.actors {
        a.placed = level.object(&a.name).map(|n| n.position);
    }
    let mut theirs = Cinematic { timeline: None, ..calls };
    let found = Found { level: &level, lenses: &[], cameras: &Cameras::new(), picture: true };
    copied(&mut theirs, &piece, "", &found).unwrap();
    theirs
}

#[test]
fn a_copy_shows_what_its_calls_do_as_the_levels_own_does() {
    use ::workspace::cinematic::Player;
    let (disc, _) = scene(true);
    let (mine, _) = scene(false);
    let shown = doing(&mine, &called(&mine));
    assert_eq!(shown.ticks(), mine.ticks());
    let [disc, copy, bare] = [&disc, &shown, &mine].map(|doc| Player::new(doc).unwrap());
    for t in [0.0, 10.0, 50.0, 99.0] {
        assert_eq!(copy.at(t).camera, bare.at(t).camera, "the shots are its own");
        for who in ["ship", "watcher"] {
            let him = |player: &Player| {
                let him = player.at(t).actors.into_iter().find(|a| a.actor == who).unwrap_or_else(|| panic!("no {who} at {t}"));
                let body: Vec<_> = him.body.into_iter().map(|b| (b.body, b.time)).collect();
                (him.position, him.yaw, body)
            };
            assert_eq!(him(&copy), him(&disc), "{who} at {t}");
        }
    }
    let ship = copy.at(50.0).actors.into_iter().find(|a| a.actor == "ship").unwrap();
    assert_eq!((ship.body.len(), ship.position), (1, [8.0, 0.0, 0.0]), "she flies, from the middle");
    // What it holds itself is there once, by its own ids.
    let was = mine.to_timeline();
    let now = shown.to_timeline();
    assert!(was.main.tracks.iter().flat_map(|t| &t.clips).all(|c| now.main.clip(c.id).is_ok()));
    assert_eq!(now.cast.iter().filter(|a| a.object == "guide").count(), 1);
}

#[test]
fn one_that_calls_nothing_is_shown_as_it_is() {
    let doc = Cinematic::new("scene", "example");
    assert!(calls_of(&doc).is_none());
    let (mine, _) = scene(false);
    let mut line = mine.to_timeline();
    for t in &mut line.main.tracks {
        t.clips.retain(|c| !matches!(c.what, What::Event(_)));
    }
    assert!(calls_of(&mine.with_timeline(line)).is_none());
}

/// A helper often makes the people right before they play: run after their
/// animations have started, it would leave them standing.
#[test]
fn a_build_of_a_copy_runs_a_helper_before_who_plays_after_it() {
    let source = SCENE.replace("(object_create_anew guide)", "(set_up)").replace("(object_create_anew watcher)", "");
    let (mine, _) = scene_of(&source, false);
    let built = mine.compiled().source;
    let [set_up, plays] = ["(set_up)", "(custom_animation_relative guide"]
        .map(|call| built.find(call).unwrap_or_else(|| panic!("no {call} in {built}")));
    assert!(set_up < plays, "{built}");
}

#[test]
fn a_shot_with_no_camera_to_be_had_stays_a_call() {
    let level = scene_level();
    let piece = read(SCENE, "scene", &|_| false).unwrap();
    let mut doc = Cinematic::new("scene", "example");
    let lenses = told::lenses(&[], &piece.calls);
    copied(&mut doc, &piece, SCENE, &Found { level: &level, lenses: &lenses, cameras: &Cameras::new(), picture: false }).unwrap();
    let line = doc.to_timeline();
    assert!(clips(&line, Kind::Camera).is_empty());
    let kept = clips(&line, Kind::Event).iter().filter(|c| c.name.starts_with("camera_set")).count();
    assert_eq!(kept, 4, "both cameras and both lenses");
}

#[test]
fn a_lens_has_a_key_where_it_turns() {
    let on = |tick, degrees, ticks| Lens { tick, degrees, ticks };
    let of = |all: &[Lens], t: f64| lens(all, 10, 50).unwrap().at(t);
    assert_eq!(lens(&[on(0, 40.0, 0)], 10, 50), Some(Keyed::Fixed(40.0)));
    let all = [on(0, 40.0, 0), on(30, 60.0, 10)];
    assert_eq!([0.0, 20.0, 25.0, 30.0, 49.0].map(|t| of(&all, t)), [40.0, 40.0, 50.0, 60.0, 60.0]);
    // A move that is still on its way when the shot ends.
    let all = [on(0, 40.0, 0), on(50, 60.0, 20)];
    assert_eq!([40.0, 50.0].map(|t| of(&all, t)), [40.0, 50.0]);
}
