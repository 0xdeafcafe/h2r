//! The running game's screen as a person works it, on answers the tests
//! hand it: no game runs.

use serde_json::{Value, json};

use super::*;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::engine::Ask;
use crate::play::engine::live::{Answer, Job, Query};
use crate::play::testing::Temp;
use crate::script::{Button, Step};

const TOOLS: &str = "tools-running>";
const DOC: &str = "screen-running>";

pub(super) fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn key(h: &mut Headless, app: &mut App, key: Key) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

pub(super) fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Button::Left)).unwrap();
    frames(h, app, 3);
}

fn ok(method: &'static str, v: Value) -> Answer {
    Answer { method, result: Ok(v) }
}

/// A game with two objects of 600, half its decals and little memory left.
pub(super) fn answered(app: &mut App) {
    let objects = json!([
        {"id": "weapon.e0000002", "kind": "weapon", "tag_name": "objects\\weapons\\rifle", "pos": [1.0, 2.0, 3.5], "team": 0},
        {"id": "scenery.e0000001", "kind": "scenery", "tag": "00001234"},
    ]);
    let live = &mut app.pairing.engine_live;
    live.answer_for_test(1, Job::Objects(Query::default()), vec![
        ok("world.pools", json!({"actors": 12, "decals": 512, "particles": null, "capacity": {"decals": 1024, "particles": 2048}})),
        ok("host.memory", json!({"footprint_bytes": 3_400_000, "peak_bytes": 4_000_000, "soft": 3_500_000, "probes": {"native.decoded_image_bytes": 1_048_576}})),
        ok("world.query", json!({"at": {"tick": 9}, "total": 600, "offset": 0, "more": true, "objects": objects})),
    ]);
    live.answer_for_test(
        1,
        Job::Session,
        vec![
            ok("session.status", json!({"at": {"map": "ascension", "phase": "gameplay", "tick": 4}})),
            ok("world.query", json!({"objects": [{"id": "player.0", "name": "Tester"}]})),
        ],
    );
    live.answer_for_test(
        1,
        Job::Rendering,
        vec![ok("host.memory.gpu", json!({"native.display_target_bytes": 8_388_608, "pipelines": 40}))],
    );
    app.pairing.engine.passes = Some(crate::play::engine::tests_stub::passes());
    app.pairing.engine.capture = Some(
        json!({"frames": 60, "fps": 59.9, "frame_ms": {"mean": 16.6, "p95": 17.0, "max": 20.0}, "phases": {"cpu": {"mean": 4.0, "p95": 5.0, "max": 6.0}}}),
    );
}

/// `test` on `page` with no game.
fn page(name: &str, page: LinkPage, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(dir.0.join("data"));
    app.dispatch(Action::Go(crate::app::shell::Dest::Key(page.key().into())));
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app);
}

/// The same with a game that has answered.
pub(super) fn filled(name: &str, of: LinkPage, test: impl FnOnce(&mut Headless, &mut App)) {
    page(name, of, |h, app| {
        answered(app);
        frames(h, app, 4);
        test(h, app);
    });
}

#[test]
fn with_no_game_the_document_offers_one_and_the_panes_stay_useful() {
    page("running-none", LinkPage::Session, |h, app| {
        for link in [LinkPage::Session, LinkPage::Rendering, LinkPage::Objects] {
            app.dispatch(Action::Go(crate::app::shell::Dest::Key(link.key().into())));
            frames(h, app, 4);
            for part in ["win:screen-running", "win:pane-running-session", "win:pane-running-properties"] {
                assert!(h.scene.find(part).is_ok(), "{link:?}: {part}");
            }
            assert!(h.scene.find(&format!("{DOC}###running-none")).is_ok(), "{link:?}: a way to get a game");
            for pane in ["session", "properties", "memory", "timing", "passes"] {
                assert!(!crate::probe::says(&format!("pane-running-{pane}"), "No game is running"));
            }
        }
        press(h, app, "pane-running-properties>###running-find-vehicle");
        assert_eq!(app.pairing.engine_live.filter, "vehicle");
        press(h, app, "pane-running-memory>###running-memory-view-2");
        assert!(crate::probe::says("pane-running-memory", "GPU memory"));
        let it = instead(app, Which::Objects, Instant::now()).unwrap();
        assert_eq!(
            (it.words.as_str(), it.act),
            ("Inspect a running game", Some(Fix::PairGame)),
            "no level to start one on"
        );
        app.pairing.engine_live.rekey(Some(1));
        assert_eq!(app.pairing.engine_live.query.kinds, ["vehicle"]);
    });
}

#[test]
fn a_game_that_does_not_answer_is_not_waited_for_in_silence() {
    let mut app = App::new();
    app.pairing.engine_live.in_flight_for_test(1, Which::Objects);
    let now = Instant::now();
    let early = instead(&app, Which::Objects, now).unwrap();
    assert_eq!((early.words.as_str(), early.act), ("Waiting for the game to answer", None));
    let nowhere =
        agent_proto::Endpoint::Unix(std::env::temp_dir().join(format!("h2e-running-mute-{}.sock", std::process::id())));
    app.pairing.engine_live.want(Which::Session);
    app.pairing.engine_live.pump(Some((1, nowhere)), now);
    let late = instead(&app, Which::Session, now + Duration::from_secs(12)).unwrap();
    assert_eq!((late.words.as_str(), late.act), ("The game has not answered for 12 s", Some(Fix::PairGame)));
}

/// A game that says nothing at all is said to load for a minute, and no
/// longer. One that says it is loading is, however long that takes.
#[test]
fn a_game_silent_for_a_minute_is_not_said_to_load() {
    use crate::play::engine::live::Failed;
    let failed = |code, late| vec![Answer { method: "session.status", result: Err(Failed { code, message: "session.status: busy".into(), late }) }];
    let mut app = App::new();
    let nowhere =
        agent_proto::Endpoint::Unix(std::env::temp_dir().join(format!("h2e-running-hung-{}.sock", std::process::id())));
    let now = Instant::now();
    let at = |s| now + Duration::from_secs(s);
    let live = &mut app.pairing.engine_live;
    live.want(Which::Session);
    live.pump(Some((1, nowhere.clone())), now);
    live.answer_for_test(1, Job::Session, failed(None, true));
    assert_eq!(instead(&app, Which::Session, at(59)).unwrap().words, LOADING);
    let late = instead(&app, Which::Session, at(61)).unwrap();
    assert_eq!((late.words.as_str(), late.act), ("The game has not answered for 61 s", Some(Fix::PairGame)));

    // What it said before stays, and the same is said over it.
    app.pairing.engine_live.answer_for_test(1, Job::Session, vec![ok("session.status", json!({"at": {}}))]);
    let live = &mut app.pairing.engine_live;
    live.want(Which::Session);
    live.pump(Some((1, nowhere)), at(100));
    live.answer_for_test(1, Job::Session, failed(None, true));
    assert_eq!(instead(&app, Which::Session, at(170)), None);
    assert_eq!(lacks(&app, Which::Session, at(150)).len(), 1);
    assert!(lacks(&app, Which::Session, at(150))[0].1.starts_with(LOADING));
    assert_eq!(lacks(&app, Which::Session, at(170)), [(Level::Warning, "The game has not answered for 70 s".to_owned())]);

    app.pairing.engine_live.answer_for_test(1, Job::Session, failed(Some(agent_proto::code::LOADING), false));
    assert!(lacks(&app, Which::Session, at(400))[0].1.starts_with(LOADING), "it says so itself");
}

/// Whatever the game answers, the buttons and the bands of the panes are
/// where they were.
#[test]
fn what_the_game_answers_moves_no_button() {
    let object = |fields: usize| {
        let fields = (0..fields).map(|n| (format!("field_{n}"), json!(n)));
        Value::Object(fields.chain([("id".to_owned(), json!("weapon.e0000002"))]).collect())
    };
    filled("running-still", LinkPage::Objects, |h, app| {
        press(h, app, &format!("{DOC}###running-object-weapon.e0000002"));
        let parts = [
            format!("{DOC}###running-object-weapon.e0000002"),
            "screen-running>###object-go".to_owned(),
            "screen-running>###object-leave".to_owned(),
        ];
        let find = |h: &Headless| parts.each_ref().map(|part| h.scene.find(part).unwrap().0);
        let mut at = vec![find(h)];
        let [object_row, go, leave] = at[0];
        assert!(go[3] <= object_row[1] && go[2] <= leave[0], "the actions sit above the table");
        assert!(h.scene.find("pane-running-properties>##object-copy").is_ok());
        assert!(h.scene.find("###running-find-vehicle").is_err());
        let passes = h.scene.find("win:pane-running-passes").unwrap().0;
        let memory = h.scene.find("win:pane-running-memory").unwrap().0;
        assert!(passes[1] < memory[1], "the list of passes has room for more rows than Memory");
        for fields in [0, 1, 30] {
            let live = &mut app.pairing.engine_live;
            let query = live.query.clone();
            let page = json!({"at": {"tick": 9}, "total": 2, "offset": 0, "more": false, "objects": [
                {"id": "weapon.e0000002", "kind": "weapon", "tag_name": "objects\\weapons\\rifle"},
            ]});
            live.answer_for_test(1, Job::Objects(query), vec![
                ok("world.query", page),
                ok("world.object", json!({"object": object(fields)})),
            ]);
            frames(h, app, 2);
            at.push(find(h));
        }
        assert!(at.iter().all(|a| *a == at[0]), "{at:#?}");
    });
    filled("running-still-session", LinkPage::Session, |h, app| {
        let mut at = Vec::new();
        for load in [json!(null), json!({"stage": "copy", "fraction": 0.2})] {
            let status = json!({"at": {"map": "ascension", "phase": "gameplay", "tick": 4}, "load": load});
            app.pairing.engine_live.answer_for_test(1, Job::Session, vec![ok("session.status", status)]);
            frames(h, app, 2);
            at.push(["process", "code", "players"].map(|band| h.scene.find(&format!("pane-running-session>###running-{band}")).unwrap().0));
        }
        assert!(at.iter().all(|a| *a == at[0]), "{at:#?}");
    });
}

#[test]
fn the_views_are_one_tab_and_the_keys_go_between_them() {
    filled("running-views", LinkPage::Objects, |h, app| {
        press(h, app, &format!("{DOC}###running-object-scenery.e0000001"));
        key(h, app, Key::Key2);
        assert_eq!(app.front_page(), Page::Link(LinkPage::Rendering));
        assert!(h.scene.find(&format!("{DOC}###running-pass-pass.post")).is_ok());
        assert!(h.scene.find("win:pane-running-timing").is_ok(), "the frames' times are with their passes");
        press(h, app, &format!("{TOOLS}###running-view-0"));
        assert_eq!(app.front_page(), Page::Link(LinkPage::Objects));
        assert!(h.scene.find("win:pane-running-memory").is_ok());
        for link in ["session", "rendering"] {
            assert!(
                h.scene.find(&format!("##document-tabs>###page-{link}")).is_err(),
                "{link} has no tab beside this one"
            );
        }
        assert!(h.scene.find("##document-tabs>###page-objects").is_ok());
    });
}

#[test]
fn a_world_pick_opens_the_one_table_and_does_not_trap_the_selection() {
    filled("running-pick", LinkPage::Session, |h, app| {
        app.pairing.shown = Some(live_mirror::Sample {
            tick: 9, epoch: 1, stale: false, players: vec![], cameras: vec![],
            objects: vec![agent_proto::live::Object { id: 0xe0000002, kind: 2, ..Default::default() }],
        });
        app.hop_to(crate::app::places::game_address(0xe0000002), "primary");
        frames(h, app, 3);
        assert_eq!(app.front_page(), Page::Link(LinkPage::Objects));
        assert_eq!(app.pairing.engine_live.query.selected.as_deref(), Some("weapon.e0000002"));
        press(h, app, &format!("{DOC}###running-object-scenery.e0000001"));
        assert_eq!(app.pairing.engine_live.query.selected.as_deref(), Some("scenery.e0000001"));
        assert!(h.scene.find("screen-running>###object-go").is_ok());
    });
}

#[test]
fn an_object_is_picked_with_the_arrows_found_by_its_name_and_let_go() {
    filled("running-objects", LinkPage::Objects, |h, app| {
        press(h, app, &format!("{DOC}###running-object-weapon.e0000002"));
        let picked = |app: &App| app.pairing.engine_live.query.selected.clone();
        assert_eq!(picked(app).as_deref(), Some("weapon.e0000002"));
        assert!(h.scene.find("screen-running>###object-go").is_ok());
        key(h, app, Key::DownArrow);
        assert_eq!(picked(app).as_deref(), Some("scenery.e0000001"));
        key(h, app, Key::J);
        assert_eq!(app.profiler.jump.as_ref().map(|j| (j.object.as_str(), j.tag)), Some(("scenery.e0000001", false)));
        key(h, app, Key::Escape);
        assert_eq!(picked(app), None);
        key(h, app, Key::Period);
        assert_eq!(app.pairing.engine_live.query.offset, PAGE);
        key(h, app, Key::Comma);
        assert_eq!(app.pairing.engine_live.query.offset, 0);
        key(h, app, Key::H);
        assert!(app.pairing.engine_live.hold);
        key(h, app, Key::F);
        h.step(app, &Step::Type("weapon rif".into())).unwrap();
        frames(h, app, 3);
        assert_eq!(
            (app.pairing.engine_live.query.kinds.clone(), app.pairing.engine_live.query.tag.as_str()),
            (vec!["weapon".to_owned()], "rif")
        );
    });
}

#[test]
fn the_object_dock_and_rendering_share_pass_changes() {
    filled("running-compact", LinkPage::Objects, |h, app| {
        let part = "pane-running-passes>###running-compact-pass.post";
        press(h, app, part);
        let post = |mode: &str| Ask::Set { id: "pass.post".into(), mode: mode.into() };
        assert_eq!(app.pairing.engine.asks, [post("off")]);
        key(h, app, Key::Y);
        assert_eq!(app.pairing.engine.asks, [post("off"), post("on")]);
        assert!(h.scene.find(part).is_ok());
    });
}

#[test]
fn a_pass_is_left_out_and_drawn_again() {
    filled("running-passes", LinkPage::Rendering, |h, app| {
        press(h, app, &format!("{DOC}###running-pass-pass.post"));
        key(h, app, Key::O);
        key(h, app, Key::DownArrow);
        key(h, app, Key::O);
        key(h, app, Key::R);
        let set = |id: &str, mode: &str| Ask::Set { id: id.into(), mode: mode.into() };
        assert_eq!(
            app.pairing.engine.asks,
            [set("pass.post", "off"), set("pass.fog", "on"), Ask::Reset],
            "fog was out already"
        );
    });
}

#[test]
fn the_passes_held_by_h_say_so_and_go_on_from_the_status_bar() {
    filled("running-passes-held", LinkPage::Rendering, |h, app| {
        press(h, app, &format!("{DOC}###running-pass-pass.post"));
        key(h, app, Key::H);
        assert!(app.pairing.engine_live.hold);
        press(h, app, "##status-row>###held");
        assert!(!app.pairing.engine_live.hold);
    });
}

/// While a level loads the pane says so, with the age of what it shows, and
/// a line comes only once the game has given its value.
#[test]
fn a_load_is_said_as_one_and_no_line_stands_without_its_value() {
    use crate::play::engine::live::Failed;
    let late = |method: &'static str| {
        let message = format!("{method}: Resource temporarily unavailable (os error 35)");
        Answer { method, result: Err(Failed { code: None, message, late: true }) }
    };
    page("running-load", LinkPage::Session, |h, app| {
        let line = |h: &Headless, id: &str| h.scene.find(&format!("pane-running-session>###running-{id}")).is_ok();
        let loading = json!({"at": {"map": "ascension", "phase": "loading"}, "load": {"stage": "copy", "fraction": 0.2}});
        let live = &mut app.pairing.engine_live;
        live.answer_for_test(1, Job::Session, vec![ok("session.status", loading), late("session.takeover_info")]);
        frames(h, app, 4);
        assert_eq!(lacks(app, Which::Session, Instant::now()), [(Level::Info, "The game is loading".to_owned())]);
        assert!(line(h, "map") && line(h, "load"), "what it said");
        for id in ["pid", "window", "uptime", "footprint", "tier", "build", "background"] {
            assert!(!line(h, id), "{id}: the game has not said");
        }

        let live = &mut app.pairing.engine_live;
        live.answer_for_test(1, Job::Session, vec![
            ok("session.status", json!({"at": {"map": "ascension", "phase": "gameplay"}})),
            ok("session.takeover_info", json!({"window": true, "pid": 4242})),
        ]);
        live.answer_for_test(1, Job::Session, vec![late("session.status")]);
        let later = Instant::now() + Duration::from_secs(9);
        let said = lacks(app, Which::Session, later);
        assert_eq!(said.len(), 1);
        assert!(said[0].1.starts_with("The game is loading: read ") && said[0].1.ends_with(" s ago"), "{said:?}");
        frames(h, app, 4);
        assert!(line(h, "pid") && line(h, "window"), "its last answers stay");
    });
}

/// A call that fails with the game up is said without its name or the
/// system's code, and the raw text is kept for the Log.
#[test]
fn a_failed_call_is_said_in_plain_words() {
    use crate::play::engine::live::Failed;
    let raw = "game.code: Broken pipe (os error 32)";
    let mut app = App::new();
    let failed = Failed { code: None, message: raw.into(), late: false };
    let absent = Failed { code: Some(agent_proto::code::METHOD_NOT_FOUND), message: "host.memory: no such method".into(), late: false };
    app.pairing.engine_live.answer_for_test(1, Job::Session, vec![
        ok("session.status", json!({"at": {}})),
        Answer { method: "host.memory", result: Err(absent) },
        Answer { method: "game.code", result: Err(failed) },
    ]);
    plain::taken();
    let said = lacks(&app, Which::Session, Instant::now());
    assert_eq!(said, [
        (Level::Warning, "The connection was lost".to_owned()),
        (Level::Info, "This game does not say how much memory it holds".to_owned()),
    ]);
    assert!(plain::taken().iter().any(|line| line == raw));
}

#[test]
fn going_between_objects_and_rendering_keeps_hold_in_its_place() {
    use crate::ui::screens::steady::{Sides, hold};
    page("running-steady", LinkPage::Objects, |h, app| {
        hold(h, app, &Sides { window: "tools-running", switch: "running-view", count: 2, shared: &["##running-hold"], last: None });
    });
}
