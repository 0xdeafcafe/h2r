//! Trying a tag against the invented game: which calls go, in what order,
//! and that all of it is put back.
use std::sync::{Arc, Mutex};

use agent::Access;
use agent_proto::Endpoint;
use agent_proto::sim::SessionKind;

use super::*;
use crate::play::testing::Temp;
use crate::play::testing::fake::{Game, until};
use crate::play::tests::paired_with;
use crate::play::warm::PlayState;

const TAG: TagId = TagId(0xe123_0004);
const GUN: TagId = TagId(0xe124_0005);
const SPOT: Spot = Spot { at: [100.0, 200.0, 40.0], quarter: 1, built: true };

type Calls = Arc<Mutex<Vec<(String, Value)>>>;

/// The invented game as Studio's own and playing, with the calls a try
/// makes. Its live instances hold things up if `holds`.
fn playing(name: &str, holds: bool) -> (Temp, Game, App, Play, Calls) {
    let log = Calls::default();
    let keep = Arc::clone(&log);
    let (t, game, mut app, mut play) = paired_with(name, "example", SessionKind::Local, move |game| {
        for (method, reply) in [
            (sim::PLAYER_MARK, json!({})),
            (sim::PLAYER_RECALL, json!({})),
            (sim::SPAWN, json!({"object": "0000abcd"})),
            (sim::OBJECT_DELETE, json!({})),
            (sim::OBJECT_SET, json!({})),
            (sim::UNIT_ENTER, json!({})),
            (sim::GIVE, json!({})),
            (hot::WORLD_INSTANCE_SET, json!({"collides": holds, "bodies": holds})),
            (hot::WORLD_INSTANCE_REMOVE, json!({})),
        ] {
            let log = Arc::clone(&keep);
            game.agent.add_method(method, Access::Act, move |params| {
                log.lock().unwrap().push((method.to_owned(), params));
                Ok(reply.clone())
            });
        }
    });
    play.child_endpoint = Some(Endpoint::Unix(game.path.clone()));
    play.own_game = Some(("example".into(), true));
    play.child = Some(std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap().into());
    play.live_edits = true;
    app.pairing.play_state = PlayState::Playing;
    app.pairing.trial_options.place = Place::Level;
    (t, game, app, play, log)
}

fn names_of(log: &Calls) -> Vec<String> {
    log.lock().unwrap().iter().map(|(m, _)| m.clone()).collect()
}

fn last(log: &Calls, method: &str) -> Value {
    log.lock().unwrap().iter().rev().find(|(m, _)| m == method).map(|(_, v)| v.clone()).unwrap_or(Value::Null)
}

/// Starts one at [`SPOT`], whatever room the invented level has.
fn begin(app: &mut App, play: &mut Play, kind: Kind) {
    let make = (kind != Kind::Fire).then_some((TAG, Made::Vehicle));
    let weapon = (kind == Kind::Fire).then_some(GUN);
    play.try_begin(app, kind, TAG, make, weapon, None).unwrap();
    let on = play.trying.on.as_mut().unwrap();
    on.spot = SPOT;
    on.seats = vec!["driver".into(), "gunner".into()];
    on.seat = Some("driver".into());
    on.queue = VecDeque::from([Step::Mark, Step::Lay, Step::Walk, Step::Arrive, Step::Stand]);
    on.queue.extend(fresh(kind, &SPOT, weapon));
    on.queue.push_back(Step::Keys);
}

fn ready(app: &mut App, play: &mut Play) {
    until(play, app, "it is ready", |_, a| a.pairing.trying.on.is_some() && a.pairing.trying.busy.is_none());
    assert_eq!(app.pairing.trying.why, None);
}

#[test]
fn a_drive_lays_the_stage_then_makes_it_then_gets_in() {
    let (_t, game, mut app, mut play, log) = playing("try-drive", true);
    begin(&mut app, &mut play, Kind::Drive);
    ready(&mut app, &mut play);
    assert_eq!(names_of(&log), [sim::PLAYER_MARK, hot::WORLD_INSTANCE_SET, sim::SPAWN, sim::UNIT_ENTER]);
    // The walk there, and the exact place beside it.
    assert_eq!(game.calls("sim.state.set").len(), 2);
    assert_eq!(last(&log, sim::SPAWN)["tag"], format!("{:#010x}", TAG.0));
    assert_eq!(last(&log, sim::UNIT_ENTER), json!({"unit": "player.0", "vehicle": "vehicle.0000abcd", "seat": "driver"}));
    let view = &app.pairing.trying;
    assert!(view.is(Kind::Drive, TAG) && view.stage);
    assert_eq!(view.thing.as_deref(), Some("vehicle.0000abcd"));
    assert!(!app.pairing.input.captured(), "no pane has drawn it, so nobody holds the keys");
}

#[test]
fn stop_puts_the_level_back_in_order() {
    let (_t, _game, mut app, mut play, log) = playing("try-stop", true);
    let camera = *app.session.camera();
    let asked = app.frame.world.asked;
    assert_eq!(wire(&app)["phase"], "still");
    begin(&mut app, &mut play, Kind::Drive);
    assert_eq!(wire(&app)["phase"], "starting");
    ready(&mut app, &mut play);
    assert_eq!(wire(&app)["phase"], "running");
    assert_eq!(wire(&app)["range_effects"], "off");
    assert!(play.trying.on.as_ref().unwrap().range.is_none());
    assert!(play.package_preview.is_none());
    log.lock().unwrap().clear();
    request(&mut app, Op::Stop).unwrap();
    until(&mut play, &mut app, "it is put away", |p, a| !p.trying.is_on() && a.pairing.trying.on.is_none());
    assert_eq!(wire(&app)["phase"], "still");
    assert_eq!(names_of(&log), [sim::PLAYER_RECALL, sim::OBJECT_DELETE, hot::WORLD_INSTANCE_REMOVE]);
    assert_eq!(last(&log, sim::OBJECT_DELETE)["id"], "vehicle.0000abcd");
    assert_eq!(last(&log, hot::WORLD_INSTANCE_REMOVE)["ids"], json!(stage::ids(false)));
    assert_eq!(app.session.camera().target, camera.target);
    assert_eq!(app.frame.world.asked, asked);
    assert!(play.is_playing(&app), "it played before, so it plays after");
}

#[test]
fn a_visible_trial_needs_a_picture_after_setup() {
    use crate::play::picture::{Frame, Picture};
    let (_t, _game, mut app, mut play, _) = playing("try-first-frame", true);
    begin(&mut app, &mut play, Kind::Drive);
    let mut at = play.status.as_ref().unwrap().at.clone();
    at.mode = Some("multiplayer".into());
    at.phase = agent_proto::Phase::Gameplay;
    play.world_cut.reset();
    play.world_cut.observe(&at, false);
    let picture = |present| Picture::still(Frame {
        camera: None, width: 1, height: 1, rgba: vec![255; 4],
        number: present, tick: None, present, rev: present, surface: None, own: None,
    });
    let now = Instant::now();
    play.trying.on.as_mut().unwrap().queue = VecDeque::from([Step::Keys]);
    app.pairing.trying.seen();
    app.pairing.picture = Some(picture(at.present + 1));
    for _ in 0..2 {
        play.try_steps(&mut app, now);
        play.try_publish(&mut app);
        assert_eq!(wire(&app)["phase"], "starting");
        assert_eq!(wire(&app)["ready"], false);
    }
    app.pairing.picture = Some(picture(at.present + 2));
    play.try_steps(&mut app, now);
    play.try_publish(&mut app);
    assert_eq!(wire(&app)["phase"], "running");
    assert_eq!(wire(&app)["ready"], true);
}

#[test]
fn a_failed_level_start_leaves_the_reason_with_the_still() {
    let mut app = App::new();
    let mut play = Play::new();
    let drive = Request::Try(Op::Try { kind: Kind::Drive, tag: TAG, seat: None });
    app.pairing.play_due = Some((app.session.world_rev(), drive));
    app.pairing.start_failure = Some("No disc".into());
    play.drive_play_due(&mut app, Instant::now());
    assert_eq!(wire(&app)["phase"], "still");
    assert_eq!(app.pairing.trying.ended(Kind::Drive, TAG), Some("No disc"));
}

/// Whatever ends the wait for the game, the pane has a reason to show.
#[test]
fn a_trial_let_go_before_the_game_is_ready_says_why() {
    let mut app = App::new();
    let mut play = Play::new();
    let world = app.session.world_rev();
    let fire = Request::Try(Op::Try { kind: Kind::Fire, tag: TAG, seat: None });

    app.pairing.play_due = Some((world, fire.clone()));
    app.pairing.held = true;
    app.pairing.play_state = PlayState::Booting;
    play.drive_play_due(&mut app, Instant::now());
    assert_eq!(wire(&app)["phase"], "starting", "its game is on its way");

    app.pairing.held = false;
    play.drive_play_due(&mut app, Instant::now());
    assert_eq!(wire(&app)["phase"], "still");
    assert!(app.pairing.trying.ended(Kind::Fire, TAG).is_some(), "played by something else");

    app.pairing.play_state = PlayState::Idle;
    app.pairing.trying = Default::default();
    app.pairing.play_due = Some((world + 1, fire));
    play.drive_play_due(&mut app, Instant::now());
    assert!(app.pairing.trying.ended(Kind::Fire, TAG).is_some_and(|why| why.contains("Another level")));
}

#[test]
fn a_stage_that_holds_nothing_gives_way_to_the_ground() {
    let (_t, _game, mut app, mut play, log) = playing("try-ground", false);
    begin(&mut app, &mut play, Kind::Drive);
    ready(&mut app, &mut play);
    assert_eq!(
        names_of(&log),
        [sim::PLAYER_MARK, hot::WORLD_INSTANCE_SET, hot::WORLD_INSTANCE_REMOVE, sim::SPAWN, sim::UNIT_ENTER]
    );
    assert!(!app.pairing.trying.stage);
    let ramp = request(&mut app, Op::Go(Part::Ramp)).unwrap_err();
    assert!(ramp.contains("no ramp"), "{ramp}");
    request(&mut app, Op::Go(Part::Drop)).unwrap();
}

#[test]
fn it_is_put_upright_moved_and_sat_in_again() {
    let (_t, game, mut app, mut play, log) = playing("try-acts", true);
    begin(&mut app, &mut play, Kind::Drive);
    ready(&mut app, &mut play);
    request(&mut app, Op::Go(Part::Slope)).unwrap();
    until(&mut play, &mut app, "the slope", |_, _| !last(&log, sim::OBJECT_SET).is_null());
    let slope = SPOT.pose(Part::Slope).unwrap();
    assert_eq!(last(&log, sim::OBJECT_SET), json!({"id": "vehicle.0000abcd", "pos": slope.pos, "forward": slope.forward, "up": slope.up}));
    ready(&mut app, &mut play);
    request(&mut app, Op::Upright).unwrap();
    until(&mut play, &mut app, "upright", |_, _| last(&log, sim::OBJECT_SET)["up"] == json!([0.0, 0.0, 1.0]));
    ready(&mut app, &mut play);
    let stood = game.calls("sim.state.set").len();
    assert!(request(&mut app, Op::Seat("passenger".into())).unwrap_err().contains("driver, gunner"));
    request(&mut app, Op::Seat("gunner".into())).unwrap();
    until(&mut play, &mut app, "the other seat", |_, _| last(&log, sim::UNIT_ENTER)["seat"] == "gunner");
    assert_eq!(game.calls("sim.state.set").len(), stood + 1, "out of the first seat, then in");
}

#[test]
fn a_shot_needs_no_object_and_changes_hands() {
    let (_t, _game, mut app, mut play, log) = playing("try-fire", true);
    begin(&mut app, &mut play, Kind::Fire);
    ready(&mut app, &mut play);
    assert_eq!(names_of(&log), [sim::PLAYER_MARK, hot::WORLD_INSTANCE_SET, sim::GIVE]);
    assert_eq!(last(&log, sim::GIVE), json!({"player": "player.0", "weapon": format!("{:#010x}", GUN.0)}));
    let laid = last(&log, hot::WORLD_INSTANCE_SET)["instances"].as_array().unwrap().len();
    assert_eq!(laid, 4 + stage::BOARDS.len());
    assert!(request(&mut app, Op::Upright).unwrap_err().contains("vehicle"));
}

#[test]
fn leaving_the_pane_ends_it() {
    let (_t, _game, mut app, mut play, _log) = playing("try-left", true);
    begin(&mut app, &mut play, Kind::Fire);
    app.pairing.trying.seen();
    until(&mut play, &mut app, "it ends by itself", |p, _| !p.trying.is_on());
}

#[test]
fn a_level_loaded_again_ends_it_and_says_so() {
    let (_t, _game, mut app, mut play, _log) = playing("try-gone", true);
    begin(&mut app, &mut play, Kind::Drive);
    ready(&mut app, &mut play);
    play.trying.on.as_mut().unwrap().epoch = Some(Some(u64::MAX));
    play.update(&mut app);
    assert!(!play.trying.is_on());
    assert!(app.pairing.trying.ended(Kind::Drive, TAG).unwrap().contains("loaded again"));
    assert_eq!(app.pairing.trying.ended(Kind::Drive, GUN), None);
}

#[test]
fn with_no_game_it_says_so() {
    let t = Temp::new("try-none");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    assert!(off(&app, Kind::Drive, TAG).is_some());
    assert_eq!(request(&mut app, Op::Stop).unwrap_err(), "Nothing is being tried");
    assert_eq!(wire(&app)["on"], false);
}
