//! Four made between two invented floors, by programs that are lists of
//! lines. No test here reaches an AI account, and nothing is from a disc.

use std::sync::Arc;
use std::time::{Duration, Instant};

use building_kit::MaterialKind;
use join_pieces::{APPROACHES, Area, Ticked};
use serde_json::{Value, json};
use starter_map::placed::Wear;

use super::super::Action;
use super::super::shell_tests::{Temp, level_app};
use super::four::TURNS;
use super::*;
use crate::ai::{AiError, budget};
use crate::assistant::once::tests::{Programs, Reply, shaped};
use crate::assistant::tests::{done, init, sent_text, text};

const WAIT: Duration = Duration::from_secs(20);
/// What `pictures::read` takes for a PNG.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nnot really";
const FLOOR: &str = r"scenarios\shaders\yard\metal_floor";

/// A level floor from `x` to `x + 4`, 4 wide, a unit a square.
fn floor(x: f32) -> Vec<HandFace> {
    let wear = Wear { shader: FLOOR.into(), kind: MaterialKind::of_name(FLOOR, false), picture: None, cut_out: false, own: false };
    let at = |x: f32, y: f32| [x, y, 0.0, 2.0 * x, 2.0 * y];
    let mut out = Vec::new();
    for (i, j) in (0..4).flat_map(|i| (0..4).map(move |j| (i as f32, j as f32))) {
        let (x, y) = (x + i, j - 2.0);
        let [a, b, c, d] = [at(x, y), at(x + 1.0, y), at(x + 1.0, y + 1.0), at(x, y + 1.0)];
        out.extend([[a, b, c], [a, c, d]].map(|corners| HandFace { wear: wear.clone(), corners }));
    }
    out
}

/// The map `yard`, which New map made, with a floor that ends at x 0 and
/// one that begins at x 8, and their numbers.
pub(crate) fn yard(name: &str) -> (Temp, App, [u32; 2]) {
    let t = Temp::new(name);
    let mut app = level_app(&t.0);
    app.set_data_root(t.0.join("data"));
    app.ai.set_root(t.0.join("data/ai"));
    let dir = app.structure_package_dir("yard").unwrap();
    std::fs::create_dir_all(dir.join("sources/yard")).unwrap();
    std::fs::write(dir.join("report.json"), r#"{"kind":"multiplayer"}"#).unwrap();
    app.open_package_for_test("yard");
    let ids = [("West", -4.0), ("East", 8.0)].map(|(name, x)| app.stand_handmade(name, &floor(x)).unwrap());
    (t, app, ids)
}

/// Two rough areas, each over the end of its floor and past it.
fn sides([west, east]: [u32; 2]) -> [Side; 2] {
    let side = |id, a, b| Side { id: Some(id), area: Area { within: Some([a, b]), ..Area::default() } };
    [side(west, [-1.5, -1.0, -0.5], [0.7, 0.4, 0.5]), side(east, [7.0, -0.3, -0.5], [9.2, 1.0, 0.5])]
}

fn asked(ids: [u32; 2]) -> Asked {
    Asked { sides: sides(ids), words: "A plank".into(), ..Asked::default() }
}

/// A floor from edge to edge, called `name`.
pub(crate) fn plank(name: &str) -> Value {
    json!({"name": name, "shapes": [
        {"what": "floor", "from": [0, 0, 0], "to": [8, 0, 0], "size": [2, 0.2], "slope": 0, "material": "metal_floor"},
    ]})
}

/// One with a wall across the middle of it.
fn shut() -> Value {
    let mut out = plank("A shut plank");
    let wall = json!({"what": "wall", "from": [4, -1, 0], "to": [4, 1, 0], "size": [0.2, 2], "slope": 0, "material": "metal_floor"});
    out["shapes"].as_array_mut().unwrap().push(wall);
    out
}

/// Which of the four `line` asks for. None for a second try.
fn approach(line: &Value) -> Option<usize> {
    APPROACHES.iter().position(|way| sent_text(line).contains(way))
}

fn wait_for(app: &mut App, until: impl Fn(&Run) -> bool) {
    let began = Instant::now();
    while !until(app.join_run().unwrap()) {
        assert!(began.elapsed() < WAIT, "{:?}", app.join_run().unwrap().turns);
        std::thread::sleep(Duration::from_millis(5));
        app.poll_join();
    }
}

fn is_in(turn: &Turn, name: &str) -> bool {
    matches!(turn, Turn::In(made) if made.answer.name == name)
}

#[test]
fn four_come_in_each_asked_for_its_own_way() {
    let (t, mut app, ids) = yard("join-four");
    let programs = Programs::install(&mut app, Arc::new(|_, line| shaped(&plank(&format!("Plank {}", approach(line).unwrap())))));
    app.join_make_window(asked(ids)).unwrap();
    wait_for(&mut app, |run| !run.is_working());
    for (n, turn) in app.join_run().unwrap().turns.iter().enumerate() {
        assert!(is_in(turn, &format!("Plank {n}")), "{n}: {turn:?}");
    }
    assert_eq!(programs.started().len(), TURNS);
    let ledger = std::fs::read_to_string(t.0.join("data/ai/ledger.jsonl")).unwrap();
    assert_eq!(ledger.lines().filter(|l| l.contains(r#""kind":"join""#)).count(), TURNS, "{ledger}");
    assert_eq!(budget::spent(&app.ai.root(), None, ""), 0.0, "a sign-in is paid for already");
}

#[test]
fn one_that_does_not_pass_is_asked_for_once_more_with_why() {
    let (_t, mut app, ids) = yard("join-again");
    let reply: Reply = Arc::new(|_, line| match approach(line) {
        // The first two cannot be walked, and the third is no JSON.
        Some(0 | 1) => shaped(&shut()),
        Some(2) => vec![init("s1"), text("m1", "Here is a plank."), done()],
        Some(_) => shaped(&plank("At once")),
        None => shaped(&plank("Mended")),
    });
    let programs = Programs::install(&mut app, reply);
    app.join_make_window(asked(ids)).unwrap();
    wait_for(&mut app, |run| !run.is_working());
    let turns = &app.join_run().unwrap().turns;
    assert!(turns[..3].iter().all(|t| is_in(t, "Mended")) && is_in(&turns[3], "At once"), "{turns:?}");
    let lines: Vec<usize> = (0..TURNS).map(|n| programs.told(n).len()).collect();
    assert_eq!(lines.iter().sum::<usize>(), 7, "{lines:?}: three were told why, and one was not");
    let again = (0..TURNS).flat_map(|n| programs.told(n).into_iter().skip(1)).next().unwrap();
    assert!(sent_text(&again).starts_with("That cannot be used: "), "{again}");
}

#[test]
fn one_that_fails_twice_says_why_and_the_others_stay() {
    let (_t, mut app, ids) = yard("join-twice");
    let reply: Reply = Arc::new(|_, line| match approach(line) {
        Some(1) | None => shaped(&shut()),
        _ => shaped(&plank("A plank")),
    });
    Programs::install(&mut app, reply);
    app.join_make_window(asked(ids)).unwrap();
    wait_for(&mut app, |run| !run.is_working());
    let turns = &app.join_run().unwrap().turns;
    let Turn::Not(why) = &turns[1] else { panic!("{:?}", turns[1]) };
    assert!(why.contains("in the way"), "{why}");
    assert_eq!(turns.iter().filter(|t| is_in(t, "A plank")).count(), 3);
    assert_eq!(app.join_keep_turn(1), Err("That one is not there to keep".into()));
}

#[test]
fn stop_keeps_those_that_are_in() {
    let (t, mut app, ids) = yard("join-stop");
    // The last two never answer.
    let reply: Reply = Arc::new(|_, line| match approach(line) {
        Some(0 | 1) => shaped(&plank("A plank")),
        _ => Vec::new(),
    });
    Programs::install(&mut app, reply);
    app.join_make_window(asked(ids)).unwrap();
    wait_for(&mut app, |run| run.turns[..2].iter().all(|t| is_in(t, "A plank")));
    let more = app.join_make_window(asked(ids)).unwrap_err();
    assert!(matches!(more, AiError::BadRequest(_)), "{more}: one press at a time");
    app.join_stop();
    let turns = &app.join_run().unwrap().turns;
    assert!(is_in(&turns[0], "A plank") && is_in(&turns[1], "A plank"));
    assert_eq!(turns[2..], [Turn::Stopped, Turn::Stopped]);
    assert!(app.join_keep_turn(0).is_ok());
    // One that was stopped may have been paid for.
    let ledger = t.0.join("data/ai/ledger.jsonl");
    let began = Instant::now();
    while std::fs::read_to_string(&ledger).unwrap().lines().count() < TURNS {
        assert!(began.elapsed() < WAIT, "the two that were stopped are not in the ledger");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn only_a_press_in_the_window_sends_a_discs_edges() {
    let (_t, mut app, ids) = yard("join-send");
    let programs = Programs::install(&mut app, Arc::new(|_, _| shaped(&plank("A plank"))));
    for ticked in [Ticked::default(), Ticked { picture: false, edges: false, around: None, materials: false }] {
        let refused = app.join_make_api(Asked { ticked, ..asked(ids) }).unwrap_err();
        assert!(matches!(refused, AiError::DiscUpload(_)), "{refused}");
    }
    assert!(programs.started().is_empty() && app.join_run().is_none(), "nothing left for a program");

    app.join_make_window(asked(ids)).unwrap();
    wait_for(&mut app, |run| !run.is_working());
    assert_eq!(programs.started().len(), TURNS);
}

#[test]
fn what_goes_is_what_is_ticked() {
    let (t, mut app, ids) = yard("join-ticked");
    let programs = Programs::install(&mut app, Arc::new(|_, line| {
        let mut answer = plank("A plank");
        if sent_text(line).contains("Leave each \"material\" empty") {
            answer["shapes"][0]["material"] = json!("");
        }
        shaped(&answer)
    }));
    let all = Asked { picture: Some(PNG.to_vec()), ..asked(ids) };
    app.join_make_window(all.clone()).unwrap();
    wait_for(&mut app, |run| !run.is_working());
    let sent = programs.told(0).remove(0);
    let words = sent_text(&sent);
    for part in ["The points of both edges", "Points of the level near them", "metal_floor", "The picture is the same place"] {
        assert!(words.contains(part), "{part} in {words}");
    }
    assert_eq!(sent["message"]["content"][1]["type"], "image");
    assert!(app.join_run().unwrap().ticked.picture);

    let none = Ticked { picture: false, edges: false, around: None, materials: false };
    app.join_make_window(Asked { ticked: none, ..all }).unwrap();
    wait_for(&mut app, |run| !run.is_working());
    let sent = programs.told(TURNS).remove(0);
    let words = sent_text(&sent);
    for part in ["The points of both edges", "Points of the level near them", "metal_floor", "The picture"] {
        assert!(!words.contains(part), "{part} in {words}");
    }
    assert_eq!(sent["message"]["content"].as_array().unwrap().len(), 1);

    // The last thread lets go of the picture just after its answer is in.
    let shots = t.0.join("data/studio/join");
    let began = Instant::now();
    while std::fs::read_dir(&shots).unwrap().next().is_some() {
        assert!(began.elapsed() < WAIT, "the picture is still there");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_program_that_sees_no_pictures_is_given_none() {
    let choice = |id: &str| Choice::of(id).unwrap();
    assert!(picture_off(choice("ollama")).is_some());
    assert!(["claude", "codex"].iter().all(|id| picture_off(choice(id)).is_none()));
}

#[test]
fn past_the_months_limit_it_asks_first() {
    let (_t, mut app, ids) = yard("join-budget");
    let programs = Programs::install(&mut app, Arc::new(|_, _| shaped(&plank("A plank"))));
    let root = app.ai.root();
    budget::set_cap(&root, "claude", 1.0).unwrap();
    let spent = budget::Entry { t: budget::now(), day: budget::today(), provider: "claude".into(), kind: "join".into(), usd: 2.0, job: 1 };
    budget::record(&root, &spent).unwrap();
    let ask = Asked { choice: Choice::of("claude"), ..asked(ids) };
    let refused = app.join_make_window(ask.clone()).unwrap_err();
    assert!(matches!(refused, AiError::OverBudget(_)), "{refused}");
    assert!(programs.started().is_empty());
    app.join_make_window(Asked { confirm: true, ..ask }).unwrap();
    wait_for(&mut app, |run| !run.is_working());
}

#[test]
fn one_that_is_kept_stands_as_one_thing_in_one_step() {
    let (_t, mut app, ids) = yard("join-keep");
    Programs::install(&mut app, Arc::new(|_, _| shaped(&plank("Service bridge"))));
    app.join_make_window(asked(ids)).unwrap();
    wait_for(&mut app, |run| !run.is_working());
    let id = app.join_keep_turn(2).unwrap();
    assert_eq!(app.structure_name(id).unwrap(), "Service bridge");
    assert_eq!(app.session.stood().len(), 3);
    app.dispatch(Action::Undo);
    let left: Vec<u32> = app.session.stood().iter().map(|s| s.id).collect();
    assert_eq!(left, ids, "Undo takes all of it");
}

#[test]
fn a_rough_area_is_enough_and_an_empty_one_is_not() {
    let (_t, mut app, ids) = yard("join-rough");
    let looked = app.join_looked(&sides(ids)).unwrap();
    assert!((looked.join.frame.length - 8.0).abs() < 0.01, "{}", looked.join.frame.length);
    let straight = looked.join.straight().unwrap();
    let id = app.join_keep(&looked, &straight).unwrap();
    assert_eq!(app.structure_name(id).unwrap(), "Straight across");
    assert!(hand_faces(&looked, &straight).iter().all(|f| f.wear.shader == FLOOR), "it wears what the two sides do");

    // All of both things gives the same edges.
    let whole = |id| Side { id: Some(id), area: Area { within: Some([[-1e6; 3], [1e6; 3]]), ..Area::default() } };
    let all = app.join_looked(&ids.map(whole)).unwrap();
    assert!((all.join.frame.length - 8.0).abs() < 0.01, "{}", all.join.frame.length);

    let mut none = sides(ids);
    none[1].area.within = Some([[50.0, 50.0, 50.0], [51.0, 51.0, 51.0]]);
    let why = app.join_looked(&none).unwrap_err();
    assert_eq!(why.to_string(), "Nothing to join to here");
    none[1].id = Some(99);
    assert!(app.join_looked(&none).is_err(), "there is no number 99");
}
