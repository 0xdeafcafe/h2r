//! The people of a package cinematic in Studio's own picture, and what is
//! heard while it plays here (docs/apps/studio/cinematics.md, "People in
//! the picture", "Playing here"): the invented biped of the animation
//! tests, whose mouth opens by raising its arm, and the invented sound.

use std::time::Duration;

use ::timeline::host_clock::Instant;

use super::*;
use crate::app::CinematicAction;
use crate::app::cinematics::troupe::Acted;

const BIPED: &str = r"bipd:invented\stickman";
const GRAPH: &str = r"invented\stickman";

fn near(what: &str, got: f32, want: f32) {
    assert!((got - want).abs() < 1e-3, "{what}: got {got}, want {want}, limit 0.001");
}

fn far(a: &Acted, b: &Acted, bone: usize) -> f32 {
    let (a, b) = (a.nodes[bone].position, b.nodes[bone].position);
    a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt()
}

/// The only one of the cast at a tick, once the model is read.
fn him(app: &mut App, tick: u32) -> Acted {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let people = app.cinematic_people(tick);
        if !people.reading {
            assert_eq!(people.cast.len(), 1);
            return people.cast.into_iter().next().unwrap();
        }
        assert!(Instant::now() < until, "the model was never read");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn change(api: &mut Api, app: &mut App, change: Value) -> u64 {
    let v = call(api, app, m::CINE_EDIT, json!({"changes": [change]}));
    v["made"].as_array().unwrap().last().map_or(0, |id| id.as_u64().unwrap())
}

/// `the_arrival` with the invented biped, idle from tick 0 to 60.
fn arrival(t: &Temp) -> (App, Api) {
    let map = crate::api::anim::tests::anim_map(true);
    let (mut app, ..) = crate::app::tag_tests::app_with_registry(&t.0, map, crate::app::tag_tests::registry());
    let mut api = Api::new();
    assert!(app.session.is_open(), "the invented biped's map opens as a level");
    call(&mut api, &mut app, m::PACKAGE_NEW, json!({"id": "cine-test", "name": "Cine test"}));
    call(&mut api, &mut app, m::PACKAGE_TARGET, json!({"id": "cine-test"}));
    crate::api::anim::mouth_tests::open_shape(&mut api, &mut app);
    call(&mut api, &mut app, m::CINE_NEW, json!({"title": "The arrival", "template": "empty"}));
    let who = json!({"name": "stick", "object": "stick", "tag": BIPED, "position": [10, 20, 0]});
    change(&mut api, &mut app, json!({"do": "add_actor", "actor": who}));
    let body = json!({"kind": "body", "by": "animation", "graph": GRAPH, "animation": "combat:idle", "looped": true});
    change(&mut api, &mut app, json!({"do": "add_clip", "actor": "stick", "at": 0, "len": 60, "what": body}));
    (app, api)
}

/// The window asks for the people in every frame. None of them reads the
/// animations, and who is drawn stands as he was while others are read.
#[test]
fn the_animations_of_a_scene_are_read_off_the_windows_thread() {
    use crate::perf::watched::watch;
    let t = Temp::new("cine-aside");
    let (mut app, _) = arrival(&t);
    app.loads.background = true;
    let frames = |app: &mut App, tick: u32| {
        let mut seen = Vec::new();
        for _ in 0..5_000 {
            let mut people = None;
            let frame = watch(|| people = Some(app.cinematic_people(tick)));
            assert_eq!(frame.reads, [""; 0]);
            let people = people.unwrap();
            let him = people.cast.into_iter().next().expect("he is in the scene");
            assert_eq!(him.notes, Vec::<String>::new());
            seen.push(him);
            if !people.reading {
                return seen;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("they were never read");
    };
    let first = frames(&mut app, 5);
    assert!(first.len() > 1, "they were read in the frame that asked");
    let him = first.last().unwrap();
    assert!(him.piece.is_some(), "he is drawn once they are in");
    assert!(first[0].piece.is_none(), "there was no picture of him before");

    // The same read again: the picture there was stands in every frame.
    app.cinematics.troupe.forget_animations();
    let again = frames(&mut app, 5);
    assert!(again.len() > 1, "they were read in the frame that asked");
    for now in &again {
        assert!(now.piece.is_some(), "he went away while they were read");
        assert_eq!(now.nodes.len(), him.nodes.len());
        for (bone, _) in now.nodes.iter().enumerate() {
            near("he stands as he did", far(now, him, bone), 0.0);
        }
    }

    // An agent's call has them in its answer.
    app.cinematics.troupe.forget_animations();
    let people = app.inline(|app| app.cinematic_people(5));
    assert!(!people.reading && people.cast[0].piece.is_some());
}

/// The picture has what the script calls of a cinematic do, as the level's
/// own cutscenes have.
#[test]
fn whom_a_call_takes_away_is_gone_from_the_picture() {
    let t = Temp::new("cine-called");
    let (mut app, mut api) = arrival(&t);
    let gone = json!({"kind": "event", "call": "(object_destroy stick)"});
    change(&mut api, &mut app, json!({"do": "add_clip", "at": 30, "len": 1, "what": gone}));
    assert!(him(&mut app, 29).piece.is_some());
    let after = app.cinematic_people(30);
    assert!(after.cast.is_empty(), "he is still there");
    assert_eq!(after.notes, Vec::<String>::new());
    // One step of Undo brings him back.
    app.dispatch(Action::Cinematic(CinematicAction::Undo { redo: false }));
    assert!(him(&mut app, 40).piece.is_some());
}

/// A key of a Face clip moves the mouth of whoever it is of, over what the
/// body plays, and its value shows at once.
#[test]
fn a_face_clip_moves_the_mouth_in_the_picture() {
    let t = Temp::new("cine-people");
    let (mut app, mut api) = arrival(&t);
    let face = json!({"kind": "face", "mouth": {"open": 1.0}});
    let face = change(&mut api, &mut app, json!({"do": "add_clip", "actor": "stick", "at": 30, "len": 20, "what": face}));

    let shut = him(&mut app, 29);
    assert_eq!(shut.notes, Vec::<String>::new());
    assert_eq!(shut.object.as_deref(), Some(BIPED));
    assert_eq!(shut.nodes.len(), 2);
    near("where he stands, across", shut.nodes[0].position[1], 20.0);
    assert_eq!(shut.amounts, Default::default());

    let wide = him(&mut app, 40);
    let mut half = json!({"do": "set_prop", "clip": face, "prop": "mouth_open", "at": 10, "value": [0.25]});
    change(&mut api, &mut app, half.clone());
    let less = him(&mut app, 40);
    near("the body stays", far(&wide, &less, 0), 0.0);
    // The shape raises the arm by one.
    near("three quarters less open", far(&wide, &less, 1), 0.75);
    half["value"] = json!([0.0]);
    change(&mut api, &mut app, half);
    near("shut again", far(&wide, &him(&mut app, 40), 1), 1.0);

    // The same by the API.
    let v = call(&mut api, &mut app, m::CINE_PEOPLE, json!({"tick": 40}));
    let stick = &v["people"][0];
    assert_eq!((v["reading"].clone(), stick["drawn"].clone()), (json!(false), json!(true)), "{v}");
    assert_eq!((stick["actor"].as_str(), stick["mouth"]["by"].as_str()), (Some("stick"), Some("face")), "{v}");
    assert_eq!(stick["mouth"]["shapes"]["open"], json!(0.0));

    // An animation nobody has is named, and he still stands there.
    let gone = json!({"kind": "body", "by": "animation", "graph": GRAPH, "animation": "combat:gone"});
    change(&mut api, &mut app, json!({"do": "add_clip", "actor": "stick", "at": 100, "len": 10, "what": gone}));
    let lost = him(&mut app, 105);
    assert!(lost.piece.is_some());
    assert!(lost.notes.iter().any(|n| n.contains("combat:gone")), "{:?}", lost.notes);
}

/// `the_arrival` on the map of the invented sound, with miranda, who is not
/// in the level, saying it from tick 0 to 52.
fn says(t: &Temp) -> (App, Api, u64) {
    let mut app = app(t);
    app.audition.headless = true;
    let mut api = Api::new();
    let map = t.path("mouth.map");
    std::fs::write(&map, crate::api::sound::tests::mouth_map()).unwrap();
    call(&mut api, &mut app, m::PACKAGE_NEW, json!({"id": "cine-test", "name": "Cine test"}));
    call(&mut api, &mut app, m::PACKAGE_TARGET, json!({"id": "cine-test"}));
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    call(&mut api, &mut app, m::CINE_NEW, json!({"title": "The arrival", "template": "empty"}));
    let who = json!({"name": "miranda", "object": "miranda", "position": [0, 0, 0]});
    change(&mut api, &mut app, json!({"do": "add_actor", "actor": who}));
    let what = json!({"kind": "dialogue", "sound": r"objects\test\blaster", "speaker": "miranda"});
    let line = change(&mut api, &mut app, json!({"do": "add_clip", "actor": "miranda", "at": 0, "len": 52, "what": what}));
    (app, api, line)
}

#[test]
fn somebody_the_level_has_not_got_is_not_drawn_and_says_why() {
    let t = Temp::new("cine-nobody");
    let (mut app, mut api, line) = says(&t);
    let v = call(&mut api, &mut app, m::CINE_PEOPLE, json!({"tick": 10}));
    let miranda = &v["people"][0];
    assert_eq!((miranda["drawn"].clone(), miranda["object"].clone()), (json!(false), Value::Null), "{v}");
    assert_eq!((miranda["mouth"]["by"].as_str(), miranda["mouth"]["clip"].as_u64()), (Some("sound"), Some(line)), "{v}");
    assert!(miranda["notes"][0].as_str().unwrap().contains("nobody by that name"), "{v}");
}

/// Play here is heard, the playhead goes by it, a pause stops it, and a
/// line that is off is not heard.
#[test]
fn playing_here_is_heard() {
    let t = Temp::new("cine-heard");
    let (mut app, mut api, line) = says(&t);
    call(&mut api, &mut app, m::CINE_SET, json!({"preview": true}));
    assert!(app.sound_state().playing);
    let until = Instant::now() + Duration::from_secs(20);
    while app.cinematics.playhead < 3 {
        assert!(Instant::now() < until, "the playhead stood at {}", app.cinematics.playhead);
        std::thread::sleep(Duration::from_millis(5));
        // The clock would be at the end: what is heard has the say.
        app.cinematic_preview_tick(Instant::now() + Duration::from_secs(60));
    }
    assert!(app.cinematics.playhead < 52, "{}", app.cinematics.playhead);
    assert!(app.cinematics.preview.is_some());
    call(&mut api, &mut app, m::CINE_SET, json!({"preview": false}));
    assert!(!app.sound_state().playing);

    call(&mut api, &mut app, m::CINEMATIC_SCRUB, json!({"tick": 0}));
    change(&mut api, &mut app, json!({"do": "set_clip", "clip": line, "mute": true}));
    call(&mut api, &mut app, m::CINE_SET, json!({"preview": true}));
    assert!(!app.sound_state().playing);
    let (started, from) = app.cinematics.preview.unwrap();
    app.cinematic_preview_tick(started + Duration::from_millis(500));
    assert_eq!(app.cinematics.playhead, from + 15, "by the clock");
}
