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

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn key(h: &mut Headless, app: &mut App, key: Key) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Button::Left)).unwrap();
    frames(h, app, 3);
}

fn ok(method: &'static str, v: Value) -> Answer {
    Answer { method, result: Ok(v) }
}

/// A game with two objects of 600, half its decals and little memory left.
fn answered(app: &mut App) {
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
    app.dispatch(Action::OpenPage(page.key().into()));
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app);
}

/// The same with a game that has answered.
fn filled(name: &str, of: LinkPage, test: impl FnOnce(&mut Headless, &mut App)) {
    page(name, of, |h, app| {
        answered(app);
        frames(h, app, 4);
        test(h, app);
    });
}

#[test]
fn with_no_game_every_part_says_so_and_offers_one() {
    page("running-none", LinkPage::Session, |h, app| {
        for link in [LinkPage::Session, LinkPage::Rendering, LinkPage::Objects] {
            app.dispatch(Action::OpenPage(link.key().into()));
            frames(h, app, 4);
            for part in ["win:screen-running", "win:pane-running-session", "win:pane-running-properties"] {
                assert!(h.scene.find(part).is_ok(), "{link:?}: {part}");
            }
            assert!(h.scene.find(&format!("{DOC}###running-none")).is_ok(), "{link:?}: a way to get a game");
        }
        let it = instead(app, Which::Objects, Instant::now()).unwrap();
        assert_eq!(
            (it.words.as_str(), it.act),
            ("No game is running", Some(Fix::PairGame)),
            "no level to start one on"
        );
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
fn an_object_is_picked_with_the_arrows_found_by_its_name_and_let_go() {
    filled("running-objects", LinkPage::Objects, |h, app| {
        press(h, app, &format!("{DOC}###running-object-weapon.e0000002"));
        let picked = |app: &App| app.pairing.engine_live.query.selected.clone();
        assert_eq!(picked(app).as_deref(), Some("weapon.e0000002"));
        assert!(h.scene.find("pane-running-properties>###object-go").is_ok());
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
