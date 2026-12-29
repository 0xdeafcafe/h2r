//! `device.*` over devices that are nobody's (docs/apps/studio/design/devices.md).
use super::*;
use crate::app::device_hub::stand_in;
use crate::devices::{Ask, Play};

/// Six devices; on the Apple TV a game that is paused.
pub(super) fn setup(app: &mut App) -> std::rc::Rc<std::cell::RefCell<Vec<Ask>>> {
    let mut live = stand_in::live("tv", stand_in::LIVE);
    live.paused = true;
    let board = crate::devices::Board { live: vec![live], ..stand_in::board() };
    stand_in::give(app, board)
}

#[test]
fn the_devices_are_listed_by_their_own_names_with_what_they_do() {
    let t = Temp::new("devices-list");
    let (mut app, mut api) = (app(&t), Api::new());
    app.device_build.scan.set_for_test(crate::device_discovery::Found::default());
    setup(&mut app);
    let said = call(&mut api, &mut app, m::DEVICES_LIST, json!({}));
    let yours = said["yours"].as_array().unwrap();
    assert_eq!(yours.len(), 6);
    assert_eq!((yours[0]["name"].as_str(), yours[0]["state"].as_str(), yours[0]["code"].as_str()), (Some("Living Room"), Some("paused"), Some("AppleTV14,1")));
    assert_eq!(said["live"]["tv"]["plays"], "Coagulation, Slayer");
    assert!(said["content"].is_array(), "what device.build picks from is still there");
}

#[test]
fn inspecting_a_device_leaves_play_where_it_was() {
    let t = Temp::new("device-inspect");
    let (mut app, mut api) = (app(&t), Api::new());
    let asked = setup(&mut app);
    call(&mut api, &mut app, m::DEVICE_TARGET, json!({"device":"phone"}));
    let before = asked.borrow().len();
    call(&mut api, &mut app, m::DEVICE_TARGET, json!({"device":"tv","view":"performance"}));
    assert_eq!(app.devices.target_name(), Some("Sam's iPhone"));
    assert_eq!(app.devices.performance.as_deref(), Some("tv"));
    assert_eq!(asked.borrow().len(), before);
}

#[test]
fn play_goes_where_it_is_told_and_says_why_it_cannot() {
    let t = Temp::new("devices-play");
    let (mut app, mut api) = (app(&t), Api::new());
    let asked = setup(&mut app);
    let said = call(&mut api, &mut app, m::DEVICE_TARGET, json!({"device": "phone"}));
    assert_eq!(said["name"], "Sam's iPhone");
    call(&mut api, &mut app, m::DEVICE_PLAY, json!({"what": "game"}));
    assert_eq!(asked.borrow().last(), Some(&Ask::Play { device: "phone".into(), play: Play::Game }));
    app.poll_devices();
    let again = api.call(&mut app, m::DEVICE_PLAY, json!({"what": "game"}));
    assert_eq!(code_of(again), code::REFUSED, "one is on its way there");
    assert_eq!(code_of(api.call(&mut app, m::DEVICE_PLAY, json!({"device": "xbox", "what": "game"}))), code::REFUSED, "it is not here");
    assert_eq!(code_of(api.call(&mut app, m::DEVICE_PLAY, json!({"device": "quest", "tag": 7}))), code::REFUSED, "no game there to show it");
    let here = call(&mut api, &mut app, m::DEVICE_TARGET, json!({"device": "here"}));
    assert!(here["device"].is_null());
}

#[test]
fn the_game_there_is_held_and_stepped_and_its_log_read_on() {
    let t = Temp::new("devices-live");
    let (mut app, mut api) = (app(&t), Api::new());
    let asked = setup(&mut app);
    let tv = json!({"device": "tv"});
    call(&mut api, &mut app, m::DEVICE_STEP, tv.clone());
    call(&mut api, &mut app, m::DEVICE_PAUSE, json!({"device": "tv", "paused": false}));
    assert!(matches!(asked.borrow().last(), Some(Ask::Resume { .. })));
    app.poll_devices();
    assert_eq!(code_of(api.call(&mut app, m::DEVICE_STEP, tv.clone())), code::REFUSED, "it runs");
    let log = call(&mut api, &mut app, m::DEVICE_LOG, tv);
    let lines = log["lines"].as_array().unwrap();
    let last = lines.last().unwrap()["n"].as_u64().unwrap();
    let rest = call(&mut api, &mut app, m::DEVICE_LOG, json!({"device": "tv", "after": last}));
    assert_eq!(rest["lines"], json!([]), "nothing new since the last line read");
    assert_eq!(code_of(api.call(&mut app, m::DEVICE_LOG, json!({"device": "phone"}))), code::REFUSED);
}

#[test]
fn a_whole_picture_is_taken_when_it_is_asked_for_and_given_out_once() {
    let t = Temp::new("devices-picture");
    let (mut app, mut api) = (app(&t), Api::new());
    let asked = setup(&mut app);
    let path = t.0.join("tv.png");
    let ask = json!({"device": "tv", "path": path});
    let taken = Ask::Picture { device: "tv".into() };
    for _ in 0..2 {
        assert_eq!(code_of(api.call(&mut app, m::DEVICE_PICTURE, ask.clone())), code::NOT_YET);
        assert_eq!(*asked.borrow(), [taken.clone()], "asked once, however often it is asked after");
    }
    app.poll_devices();
    let said = call(&mut api, &mut app, m::DEVICE_PICTURE, ask.clone());
    assert_eq!(said["size"], json!([320, 180]));
    assert!(path.is_file());
    assert_eq!(code_of(api.call(&mut app, m::DEVICE_PICTURE, ask)), code::NOT_YET, "the next one is a new one");
    assert_eq!(asked.borrow().len(), 2);
    assert_eq!(code_of(api.call(&mut app, m::DEVICE_PICTURE, json!({"device": "phone", "path": "x.png"}))), code::REFUSED);
}

#[test]
fn a_save_that_is_only_there_is_not_removed_by_a_slip() {
    let t = Temp::new("devices-files");
    let (mut app, mut api) = (app(&t), Api::new());
    let asked = setup(&mut app);
    let remove = |sure: bool| json!({"device": "tv", "op": "remove", "items": ["s1"], "sure": sure});
    assert_eq!(code_of(api.call(&mut app, m::DEVICE_FILES, remove(false))), code::REFUSED);
    assert!(asked.borrow().is_empty());
    call(&mut api, &mut app, m::DEVICE_FILES, json!({"device": "tv", "op": "bring", "items": ["s1"]}));
    call(&mut api, &mut app, m::DEVICE_FILES, remove(true));
    assert_eq!(asked.borrow().len(), 2);
    assert_eq!(code_of(api.call(&mut app, m::DEVICE_FILES, json!({"device": "tv", "op": "send", "items": ["s1"]}))), code::REFUSED);
}

#[test]
fn a_game_in_the_background_is_said_and_opened() {
    let t = Temp::new("devices-open");
    let (mut app, mut api) = (app(&t), Api::new());
    app.device_build.scan.set_for_test(crate::device_discovery::Found::default());
    let board = crate::devices::Board { joins: vec![("tv".into(), stand_in::behind("Living Room"))], ..stand_in::board() };
    let asked = stand_in::give(&mut app, board);
    let said = call(&mut api, &mut app, m::DEVICES_LIST, json!({}));
    let tv = said["yours"].as_array().unwrap().iter().find(|d| d["id"] == "tv").unwrap();
    assert_eq!((tv["state"].as_str(), tv["joins"]["state"].as_str()), (Some("idle"), Some("background")));
    assert!(tv["joins"]["trouble"]["todo"].as_str().unwrap().contains("from here"));
    call(&mut api, &mut app, m::DEVICE_OPEN, json!({"device": "tv"}));
    assert_eq!(asked.borrow().last(), Some(&Ask::Open { device: "tv".into() }));
}

#[cfg(target_os = "macos")]
#[test]
fn an_apple_tv_is_paired_with_the_code_a_person_reads_on_it() {
    let t = Temp::new("devices-pair");
    let (mut app, mut api) = (app(&t), Api::new());
    let asked = setup(&mut app);
    let before = call(&mut api, &mut app, m::DEVICE_PAIR, json!({}));
    assert_eq!((&before["pairing"], &before["asks"]), (&json!(false), &json!(false)));
    call(&mut api, &mut app, m::DEVICE_PAIR, json!({"op": "start", "device": "tv"}));
    assert_eq!(asked.borrow().last(), Some(&Ask::Pair { device: "tv".into() }));
    app.poll_devices();
    app.poll_devices();
    let shows = call(&mut api, &mut app, m::DEVICE_PAIR, json!({"op": "status"}));
    assert_eq!((&shows["pairing"], &shows["asks"]), (&json!(true), &json!(true)), "no page has to be open for it");
    assert_eq!(code_of(api.call(&mut app, m::DEVICE_PAIR, json!({"op": "code", "code": "12;34"}))), code::INVALID_PARAMS);
    let sent = call(&mut api, &mut app, m::DEVICE_PAIR, json!({"op": "code", "code": "987654"}));
    assert!(!sent.to_string().contains("987654"));
    assert!(!format!("{:?}", asked.borrow()).contains("987654"), "nor where it is written out");
    app.poll_devices();
    let done = call(&mut api, &mut app, m::DEVICE_PAIR, json!({}));
    assert_eq!((&done["pairing"], &done["set_up"]["next"]), (&json!(false), &json!("developer-mode")));
    call(&mut api, &mut app, m::DEVICE_PAIR, json!({"op": "start"}));
    assert!(matches!(asked.borrow().last(), Some(Ask::Need { need: crate::devices::Need::PairCode, .. })));
}
