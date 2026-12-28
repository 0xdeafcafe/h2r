//! The grip inspector against the invented game: drag to `vr.grip.set`, undo
//! to `vr.grip.reset`, save to the package file
//! (docs/apps/studio/game-view.md, "The grip edit").
#![cfg(unix)]

use std::sync::{Arc, Mutex};

use agent::Access;
use agent_proto::sim::{REFUSED, SessionKind};
use agent_proto::{RpcError, method};
use vr_grip::VrGripReply;
use serde_json::{Value, json};

use super::grip::{CM_PER_UNIT, Outcome};
use super::testing::Temp;
use super::testing::fake::{Game, until};
use super::tests::paired_with;
use super::*;
use crate::app::App;

const ITEM: &str = include_str!("../../../../../content/vr/grips/shotgun.grip.yaml");

/// What the invented game's grip methods hold and were sent.
#[derive(Default)]
struct Fake {
    generation: u64,
    contact: Option<[f32; 3]>,
    calls: Vec<(String, Value)>,
    /// The reason the next call is refused with, if any.
    refuse: Option<&'static str>,
    /// If set, answer the next call with a different weapon's receipt.
    other_weapon: Option<String>,
}

type Shared = Arc<Mutex<Fake>>;

fn install(game: &Game, fake: &Shared) {
    for name in [method::VR_GRIP_SET, method::VR_GRIP_RESET] {
        let fake = Arc::clone(fake);
        game.agent.add_method(name, Access::Act, move |params| {
            let mut f = fake.lock().unwrap();
            f.calls.push((name.to_owned(), params.clone()));
            let refuse = |reason: &str, message: &str, generation: u64| RpcError {
                code: REFUSED,
                message: message.into(),
                data: Some(json!({"reason": reason, "generation": generation})),
            };
            if let Some(reason) = f.refuse.take() {
                return Err(refuse(reason, "refused by the invented game", f.generation));
            }
            if params["base"]
                .as_u64()
                .is_some_and(|base| base != f.generation)
            {
                return Err(refuse(
                    "stale_generation",
                    "the grip changed since base",
                    f.generation,
                ));
            }
            f.generation += 1;
            f.contact = (name == method::VR_GRIP_SET)
                .then(|| serde_json::from_value(params["contact"].clone()).unwrap());
            Ok(serde_json::to_value(VrGripReply {
                generation: f.generation,
                map: params["map"].as_str().unwrap().into(),
                weapon: f.other_weapon.take().unwrap_or_else(|| params["weapon"].as_str().unwrap().into()),
                datum: 1,
                contact: f.contact.unwrap_or([0.0; 3]),
                stock: f.contact.is_none(),
            })
            .unwrap())
        });
    }
}

fn setup(tag: &str) -> (Temp, Game, App, Play, Shared) {
    let fake = Shared::default();
    let (t, game, app, mut play) =
        paired_with(tag, "example", SessionKind::Local, |g| install(g, &fake));
    let path = t.0.join("shotgun.grip.yaml");
    std::fs::write(&path, ITEM).unwrap();
    play.grip_open(&path).unwrap();
    (t, game, app, play, fake)
}

fn edit(play: &mut Play, app: &mut App) {
    play.apply_edits(app, Apply::Send).unwrap();
    until(play, app, "the edit lease", |p, a| {
        p.live_edits && p.grip_blocked(a).is_none()
    });
}

fn drag(play: &mut Play, app: &mut App, steps: &[[f32; 3]]) {
    play.grip_begin_drag();
    for s in steps {
        play.grip_drag(app, *s);
    }
    play.grip_end_drag(app);
}

fn calls(fake: &Shared) -> Vec<(String, Value)> {
    fake.lock().unwrap().calls.clone()
}

fn bits(v: [f32; 3]) -> [u32; 3] {
    v.map(f32::to_bits)
}

#[test]
fn a_drag_in_view_keeps_the_value_and_sends_nothing() {
    let (_t, game, mut app, mut play, fake) = setup("grip-view");
    let stock = play.grip.contact();
    drag(&mut play, &mut app, &[[-0.2, -0.01, -0.05]]);
    assert!(
        matches!(play.grip.outcome(), Outcome::Local(why) if why.contains("View mode")),
        "{:?}",
        play.grip.outcome()
    );
    assert_eq!(bits(play.grip.contact()), bits([-0.2, -0.01, -0.05]));
    assert!(play.grip.dirty());
    play.grip_undo(&mut app);
    assert_eq!(bits(play.grip.contact()), bits(stock));
    assert!(calls(&fake).is_empty(), "no grip call left ick");
    assert!(game.calls("edit.batch").is_empty(), "and no pending flush");
    assert!(!play.live_edits, "a drag never turns View into Edit");
}

#[test]
fn a_drag_in_edit_sends_the_latest_value_and_one_undo_resets() {
    let (_t, game, mut app, mut play, fake) = setup("grip-edit");
    let stock = play.grip.contact();
    edit(&mut play, &mut app);
    let steps: Vec<[f32; 3]> = (1..=5)
        .map(|i| [-0.1 - 0.01 * i as f32, -0.01, -0.05])
        .collect();
    drag(&mut play, &mut app, &steps);
    until(
        &mut play,
        &mut app,
        "the drag's last value in the game",
        |p, _| *p.grip.outcome() == Outcome::Applied(2),
    );
    let sent = calls(&fake);
    assert_eq!(
        sent.len(),
        2,
        "one in flight, the newest queued behind it: {sent:?}"
    );
    assert_eq!(sent[0].0, method::VR_GRIP_SET);
    assert_eq!(
        sent[0].1["base"],
        Value::Null,
        "the first call has no generation to name"
    );
    assert_eq!(
        sent[1].1["base"], 1,
        "the next names the generation the answer gave"
    );
    let last: [f32; 3] = serde_json::from_value(sent[1].1["contact"].clone()).unwrap();
    assert_eq!(
        bits(last),
        bits(steps[4]),
        "the newest value, not an intermediate one"
    );
    assert_eq!(
        sent[1].1["weapon"],
        r"objects\weapons\rifle\shotgun\shotgun"
    );
    assert_eq!(sent[1].1["map"], "example");
    assert_eq!(bits(fake.lock().unwrap().contact.unwrap()), bits(steps[4]));

    // The whole drag is one undo step, and it returns to the stock contact: a reset.
    assert_eq!(play.grip.view()["undo"], 1);
    play.grip_undo(&mut app);
    until(&mut play, &mut app, "the reset answered", |p, _| {
        *p.grip.outcome() == Outcome::Applied(3)
    });
    let sent = calls(&fake);
    assert_eq!(sent.last().unwrap().0, method::VR_GRIP_RESET);
    assert_eq!(sent.last().unwrap().1["base"], 2);
    assert_eq!(
        fake.lock().unwrap().contact,
        None,
        "the game draws its stock grip again"
    );
    assert_eq!(bits(play.grip.contact()), bits(stock));
    assert!(!play.grip.can_undo());
    assert!(game.calls("edit.batch").is_empty(), "no pending flush");
    assert!(game.calls("sim.give").is_empty(), "no equip");
}

#[test]
fn an_undo_to_a_value_that_is_not_stock_sets_it() {
    let (_t, _game, mut app, mut play, fake) = setup("grip-undo-set");
    edit(&mut play, &mut app);
    let (a, b) = ([-0.2, -0.01, -0.05], [-0.25, -0.02, -0.06]);
    drag(&mut play, &mut app, &[a]);
    until(&mut play, &mut app, "first drag", |p, _| {
        *p.grip.outcome() == Outcome::Applied(1)
    });
    drag(&mut play, &mut app, &[b]);
    until(&mut play, &mut app, "second drag", |p, _| {
        *p.grip.outcome() == Outcome::Applied(2)
    });
    play.grip_undo(&mut app);
    until(&mut play, &mut app, "undo", |p, _| {
        *p.grip.outcome() == Outcome::Applied(3)
    });
    let sent = calls(&fake);
    assert_eq!(sent.last().unwrap().0, method::VR_GRIP_SET);
    assert_eq!(bits(fake.lock().unwrap().contact.unwrap()), bits(a));
}

#[test]
fn a_stale_refusal_adopts_the_games_generation_and_sends_once_more_and_other_refusals_stop() {
    let (_t, _game, mut app, mut play, fake) = setup("grip-stale");
    edit(&mut play, &mut app);
    drag(&mut play, &mut app, &[[-0.2, -0.01, -0.05]]);
    until(&mut play, &mut app, "first drag", |p, _| {
        *p.grip.outcome() == Outcome::Applied(1)
    });
    // Another writer moved the generation.
    fake.lock().unwrap().generation = 9;
    drag(&mut play, &mut app, &[[-0.3, -0.01, -0.05]]);
    until(&mut play, &mut app, "the resend", |p, _| {
        *p.grip.outcome() == Outcome::Applied(10)
    });
    let sent = calls(&fake);
    let bases: Vec<Value> = sent.iter().map(|(_, p)| p["base"].clone()).collect();
    assert_eq!(
        bases,
        [Value::Null, json!(1), json!(9)],
        "stale once, then the game's generation"
    );
    assert_eq!(play.grip.generation(), Some(10));

    // Any other refusal stops the queue and shows why; the game keeps its last good grip.
    fake.lock().unwrap().refuse = Some("not_equipped");
    drag(&mut play, &mut app, &[[-0.4, -0.01, -0.05]]);
    until(&mut play, &mut app, "the refusal", |p, _| {
        matches!(p.grip.outcome(), Outcome::Refused(_))
    });
    assert_eq!(play.grip.generation(), Some(10));
    assert_eq!(calls(&fake).len(), 4, "a refusal is not retried");
    assert_eq!(
        fake.lock().unwrap().contact.unwrap()[0],
        -0.3,
        "the last good grip stands"
    );
}

#[test]
fn save_writes_the_package_file_and_it_reads_back_bit_for_bit() {
    let (t, _game, mut app, mut play, _fake) = setup("grip-save");
    let moved = [-0.2, -0.01234567, -0.05];
    drag(&mut play, &mut app, &[moved]);
    assert!(play.grip.dirty());
    let path = play.grip_save().unwrap();
    assert_eq!(path, t.0.join("shotgun.grip.yaml"));
    assert!(!play.grip.dirty(), "saved");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.starts_with("# The shotgun's grip"),
        "the item's comment stays"
    );
    let doc = workspace::vr_grip::parse(&text).unwrap();
    assert_eq!(bits(doc.grip.p), bits(moved));
    assert_eq!(
        doc.barrel.tip,
        workspace::vr_grip::parse(ITEM).unwrap().barrel.tip,
        "nothing else moved"
    );
    // A new inspector opens the saved contact.
    let mut fresh = Play::new();
    fresh.grip_open(&path).unwrap();
    assert_eq!(bits(fresh.grip.contact()), bits(moved));
    assert!(!fresh.grip.dirty());
}

#[test]
fn the_api_drags_in_centimetres_and_refuses_what_is_not_a_contact() {
    use crate::api::Api;
    let (_t, _game, mut app, mut play, _fake) = setup("grip-api");
    play.update(&mut app);
    let mut api = Api::new();
    let method = studio_proto::method::GAME_GRIP;
    api.call(
        &mut app,
        method,
        json!({"op": "drag", "contact_cm": [-30.48, -3.048, -15.24]}),
    )
    .unwrap();
    let queued = app.pairing.requests.last().cloned().unwrap();
    assert_eq!(
        queued,
        pair::Request::Grip(pair::GripOp::Drag([
            -30.48 / CM_PER_UNIT,
            -3.048 / CM_PER_UNIT,
            -15.24 / CM_PER_UNIT
        ]))
    );
    for bad in [
        json!({"op": "drag"}),
        json!({"op": "drag", "contact_cm": [1, 2]}),
        json!({"op": "drag", "contact_cm": [1, 2, "x"]}),
        json!({"op": "nope"}),
    ] {
        assert_eq!(
            api.call(&mut app, method, bad).unwrap_err().code,
            studio_proto::code::INVALID_PARAMS
        );
    }
    let status = api.call(&mut app, method, json!({"op": "status"})).unwrap();
    assert_eq!(status["open"], true);
    assert_eq!(status["weapon"], r"objects\weapons\rifle\shotgun\shotgun");
}

#[test]
fn hold_confirms_only_the_accepted_right_hand_for_this_weapon_and_load() {
    let (t, _game, mut app, mut play, fake) = setup("grip-confirm");
    crate::api::vr_desk::test_setup(&mut app, &t.0);
    app.vr_desk.choose_weapon("smg").unwrap();
    edit(&mut play, &mut app);
    let move_hand = |app: &mut App, x: f32| {
        let mut docs = app.vr_desk.hold.docs().unwrap().clone();
        docs.grip.grip.p = [x, 0.0, 0.0];
        app.vr_desk.edit_docs("Move right hand", docs, false).unwrap();
    };
    let mut rolled = app.vr_desk.hold.docs().unwrap().clone();
    rolled.grip.barrel.roll_deg = 5.0;
    app.vr_desk.edit_docs("Roll", rolled, false).unwrap();
    play.update(&mut app);
    assert!(!play.vr_grip_confirmed(&app));
    assert!(calls(&fake).is_empty());

    move_hand(&mut app, 0.02);
    assert!(!play.vr_grip_confirmed(&app));
    until(&mut play, &mut app, "right hand accepted", |p, a| p.vr_grip_confirmed(a));
    app.vr_desk.choose_weapon("battle_rifle").unwrap();
    assert!(!play.vr_grip_confirmed(&app));
    app.vr_desk.choose_weapon("smg").unwrap();
    move_hand(&mut app, 0.03);
    app.vr_desk.step(true).unwrap();
    assert!(!play.vr_grip_confirmed(&app), "same coordinates, new edit");
    fake.lock().unwrap().refuse = Some("not_equipped");
    until(&mut play, &mut app, "refusal", |p, _| matches!(p.grip.outcome(), Outcome::Refused(_)));
    assert!(!play.vr_grip_confirmed(&app));

    fake.lock().unwrap().other_weapon = Some(r"objects\weapons\rifle\shotgun\shotgun".into());
    move_hand(&mut app, 0.035);
    play.update(&mut app);
    until(&mut play, &mut app, "wrong weapon refused", |p, _| matches!(p.grip.outcome(), Outcome::Refused(_)));
    assert!(!play.vr_grip_confirmed(&app));

    move_hand(&mut app, 0.04);
    until(&mut play, &mut app, "new position accepted", |p, a| p.vr_grip_confirmed(a));
    play.session = Some(SessionKind::CoopHost);
    assert!(!play.vr_grip_confirmed(&app));
    play.session = Some(SessionKind::Local);
    play.edits.epoch = Some(play.edits.epoch.unwrap() + 1);
    assert!(!play.vr_grip_confirmed(&app), "same map name, new load");
}

/// What the player's hands do in the headset comes back as steps here, once
/// each; one taken back goes to the game, and the end is told to it.
#[test]
fn a_hold_fitted_in_the_headset_is_a_step_and_an_undo_there_puts_the_gun_back() {
    let fake = Shared::default();
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let (t, _game, mut app, mut play) = paired_with("grip-fit", "example", SessionKind::Local, |game| {
        install(game, &fake);
        let asked = Arc::clone(&asked);
        game.agent.add_method(agent_proto_vr::method::VR_FIT, Access::Act, move |params| {
            let mut asked = asked.lock().unwrap();
            asked.push(params.clone());
            let done = [
                json!({"n": 1, "did": "right", "weapon": "objects\\weapons\\rifle\\smg\\smg", "at": [0.02, 0.0, 0.0]}),
                json!({"n": 2, "did": "undo", "weapon": "", "at": [0.0, 0.0, 0.0]}),
            ];
            // One more at each question after the first.
            let at = (asked.len() as u64 - 1).min(2);
            let since = params["since"].as_u64().unwrap_or(at);
            let edits: Vec<&Value> = done.iter().filter(|e| (since + 1..=at).contains(&e["n"].as_u64().unwrap())).collect();
            Ok(json!({"on": params["on"], "moving": false, "at": at, "edits": edits, "trouble": null}))
        });
    });
    crate::api::vr_desk::test_setup(&mut app, &t.0);
    app.vr_desk.discard();

    app.vr_desk.fitting.on = true;
    play.update(&mut app);
    assert!(!app.vr_desk.fitting.on && app.vr_desk.fitting.trouble.is_some(), "it needs the edit lease");
    assert!(asked.lock().unwrap().is_empty());

    play.apply_edits(&mut app, Apply::Send).unwrap();
    until(&mut play, &mut app, "the edit lease", |p, a| p.vr_fit_blocked(a).is_none());
    app.vr_desk.fitting.on = true;
    until(&mut play, &mut app, "the move", |_, a| a.vr_desk.step_name(true) == Some("Move right hand in the headset"));
    assert_eq!(app.vr_desk.hold.weapon.as_deref(), Some("smg"));
    assert!(play.vr_grip_confirmed(&app));
    assert!(calls(&fake).is_empty(), "the game has it already");
    until(&mut play, &mut app, "the step back", |_, a| a.vr_desk.step_name(false).is_some());
    assert!(!app.vr_desk.dirty());
    until(&mut play, &mut app, "the gun put back", |_, _| !calls(&fake).is_empty());

    app.vr_desk.fitting.on = false;
    until(&mut play, &mut app, "the end", |_, _| asked.lock().unwrap().last().unwrap()["on"] == false);
    let said = asked.lock().unwrap().clone();
    assert_eq!((&said[0]["since"], &said[1]["since"], &said[2]["since"]), (&Value::Null, &json!(0), &json!(1)));
}
