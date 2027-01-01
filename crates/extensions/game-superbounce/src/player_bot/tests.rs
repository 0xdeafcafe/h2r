use std::sync::atomic::{AtomicU8, AtomicU32};

use input::gamepad::{AnalogButton, Buttons};
use input::host::HostPadState;
use xapi::tap::{InputTap, PACKET};

use super::*;
use crate::superbounce_assist::AssistTap;

/// The seat state is process-wide: one test at a time drives it.
static SERIAL: Mutex<()> = Mutex::new(());

/// What the stand-in view says: 0 a multiplayer game at [`TICK`], 1 no
/// game, 2 the seat can't be played, 3 a campaign game at [`TICK`].
static MODE: AtomicU8 = AtomicU8::new(0);
static TICK: AtomicU32 = AtomicU32::new(100);
/// The seat's x, in hundredths (y and z are 0); negative: no unit.
static X: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

const MACHINE: [u8; 6] = [1, 2, 3, 4, 5, 6];

fn seat_key(port: u32) -> [u8; 6] {
    [1, 2, 3, 4, 5, 6 + port as u8]
}

fn fake_view(_: &dyn GuestMemory, port: u32) -> Result<Option<View>, String> {
    let mode = MODE.load(Ordering::Relaxed);
    match mode {
        0 | 3 => Ok(Some(View {
            tick: TICK.load(Ordering::Relaxed),
            machine: seat_key(port),
            name: "Chief".into(),
            map: None,
            campaign: mode == 3,
            position: match X.load(Ordering::Relaxed) {
                x if x < 0 => None,
                x => Some(route::Position::test_point([x as f32 / 100.0, 0.0, 0.0])),
            },
            aim: None,
        })),
        1 => Ok(None),
        _ => Err("split screen".into()),
    }
}

/// A source whose pad says which sample it is: the right stick's x is a
/// tenth of the frame, and it fires.
fn script_pad(frame: u64) -> HostPadState {
    HostPadState {
        left_stick: (0.0, 1.0),
        right_stick: (frame as f32 / 10.0, 0.0),
        right_trigger: 1.0,
        ..HostPadState::default()
    }
}

fn scripted(_: Ask, _: &str) -> Box<dyn PadSource> {
    Box::new(|f: &Frame<'_>| script_pad(f.frame))
}

const STAND_IN: Hooks = Hooks {
    make: scripted,
    view: fake_view,
};

/// The orders and replans the stand-in brain was given, newest last.
static ORDERS: Mutex<Vec<Option<Order>>> = Mutex::new(Vec::new());
static REPLANS: AtomicU32 = AtomicU32::new(0);

/// A stand-in brain that takes orders: it records them, and its pad is
/// [`script_pad`]'s.
struct Ordered;

impl PadSource for Ordered {
    fn pad(&mut self, f: &Frame<'_>) -> HostPadState {
        script_pad(f.frame)
    }
    fn order(&mut self, order: Option<Order>) -> bool {
        lock(&ORDERS).push(order);
        true
    }
    fn replan(&mut self) -> bool {
        REPLANS.fetch_add(1, Ordering::Relaxed);
        true
    }
}

fn ordered(_: Ask, _: &str) -> Box<dyn PadSource> {
    Box::new(Ordered)
}

const ORDERED: Hooks = Hooks {
    make: ordered,
    view: fake_view,
};

/// Guest memory that reads as zeros: the stand-in view never looks.
struct Zeros;

impl xapi::GuestMemory for Zeros {
    fn check(&self, _: u32, _: usize, _: bool) -> xapi::Result<()> {
        Ok(())
    }
    fn read(&self, _: u32, bytes: &mut [u8]) -> xapi::Result<()> {
        bytes.fill(0);
        Ok(())
    }
    fn write(&mut self, _: u32, _: &[u8]) -> xapi::Result<()> {
        Ok(())
    }
}

const HANDLE: u32 = 7;

fn tap() -> AssistTap {
    let mut t = AssistTap::new(None);
    t.opened(HANDLE, PORT);
    t
}

/// One read of the first controller through the tap, the player holding
/// `real`: the pad the guest gets.
fn read(t: &mut AssistTap, real: Gamepad) -> Gamepad {
    let mut packet = [0u8; PACKET];
    packet[4..].copy_from_slice(&real.to_bytes());
    let mut status = 0;
    t.read_with_memory(HANDLE, &mut status, &mut packet, Some(&Zeros));
    let raw: &[u8; Gamepad::SIZE] = (&packet[4..]).try_into().unwrap();
    Gamepad::from_bytes(raw)
}

fn game_pad(frame: u64) -> Gamepad {
    script_pad(frame).to_gamepad(&Default::default(), false)
}

fn fresh() -> MutexGuard<'static, ()> {
    let g = lock(&SERIAL);
    turn_off_all("test");
    MODE.store(0, Ordering::Relaxed);
    TICK.store(100, Ordering::Relaxed);
    X.store(0, Ordering::Relaxed);
    lock(&ORDERS).clear();
    REPLANS.store(0, Ordering::Relaxed);
    g
}

#[test]
fn params_turn_it_on_or_off_or_only_read() {
    let p = |v: Value| serde_json::from_value::<BotParams>(v).unwrap();
    assert_eq!(want(&p(serde_json::json!({}))), Ok(Want::Read));
    assert_eq!(
        want(&p(serde_json::json!({"on": true}))),
        Ok(Want::On(
            Ask {
                skill: Skill::Normal,
                style: Style::Normal,
                engage: true,
            },
            None
        ))
    );
    assert_eq!(
        want(&p(
            serde_json::json!({"on": true, "difficulty": "Legendary", "style": "wild"})
        )),
        Ok(Want::On(
            Ask {
                skill: Skill::Legendary,
                style: Style::Wild,
                engage: true,
            },
            None
        ))
    );
    assert_eq!(want(&p(serde_json::json!({"on": false}))), Ok(Want::Off));
    assert!(want(&p(serde_json::json!({"on": true, "difficulty": "mixed"}))).is_err());
    assert!(want(&p(serde_json::json!({"on": true, "style": "twitchy"}))).is_err());
    assert!(want(&p(serde_json::json!({"on": false, "style": "calm"}))).is_err());
    assert!(want(&p(serde_json::json!({"difficulty": "easy"}))).is_err());
}

#[test]
fn the_status_says_what_plays_and_why_it_stopped() {
    let _g = fresh();
    let s = status(0);
    assert!(!s.on && !s.driving);
    turn_on_with(
        0,
        Ask {
            skill: Skill::Heroic,
            style: Style::Calm,
            engage: true,
        },
        STAND_IN,
        None,
    );
    let s = status(0);
    assert!(s.on && !s.driving, "on, but no pad read yet");
    assert_eq!(
        (s.difficulty.as_str(), s.style.as_str()),
        ("heroic", "calm")
    );
    assert_eq!(s.off, None);
    turn_off(0, "agent");
    let s = status(0);
    assert!(!s.on);
    assert_eq!(s.off.as_deref(), Some("agent"));
    assert_eq!(s.difficulty, "heroic", "the last ask, once off");
    let v = serde_json::to_value(&s).unwrap();
    assert_eq!(v["off"], "agent");
}

#[test]
fn the_brains_pad_reaches_the_tap_once_a_tick() {
    let _g = fresh();
    let mut t = tap();
    // Off: the player's pad goes through.
    assert_eq!(read(&mut t, Gamepad::default()), Gamepad::default());
    turn_on_with(0, Ask::default(), STAND_IN, None);
    assert_eq!(read(&mut t, Gamepad::default()), game_pad(1));
    // Another read in the same tick: the same pad, no second sample.
    assert_eq!(read(&mut t, Gamepad::default()), game_pad(1));
    let s = status(0);
    assert!(s.on && s.driving);
    assert_eq!((s.ticks, s.name.as_deref()), (1, Some("Chief")));
    TICK.store(101, Ordering::Relaxed);
    let pad = read(&mut t, Gamepad::default());
    assert_eq!(pad, game_pad(2));
    assert_eq!(pad.analog(AnalogButton::RightTrigger), 255, "it fires");
    assert!(pad.thumb_ly > i16::MAX / 2, "and walks");
    assert_eq!(status(0).ticks, 2);
    turn_off(0, "test");
}

#[test]
fn a_real_press_hands_the_seat_back() {
    let _g = fresh();
    let mut t = tap();
    turn_on_with(0, Ask::default(), STAND_IN, None);
    // A stick resting a little off centre is not a press.
    let drift = Gamepad {
        thumb_lx: 3000,
        ..Gamepad::default()
    };
    assert_eq!(read(&mut t, drift), game_pad(1));
    let mut press = Gamepad::default();
    press.analog[AnalogButton::A.index()] = 255;
    TICK.store(101, Ordering::Relaxed);
    assert_eq!(
        read(&mut t, press),
        press,
        "the press itself goes to the game"
    );
    let s = status(0);
    assert!(!s.on && !active());
    assert_eq!(s.off.as_deref(), Some("pad"));
    // From then on the player's pad is the player's.
    TICK.store(102, Ordering::Relaxed);
    assert_eq!(read(&mut t, Gamepad::default()), Gamepad::default());
}

/// A read the agent's tap has seen: `held` is what the player holds, and
/// `merged` what the agent's steps made of it (the packet the assist gets).
fn read_through_agent(t: &mut AssistTap, held: Gamepad, merged: Gamepad) -> Gamepad {
    agent::note_live_pad(HANDLE, Some(held));
    let pad = read(t, merged);
    agent::note_live_pad(HANDLE, None);
    pad
}

#[test]
fn an_agent_press_does_not_hand_the_seat_back_but_a_physical_one_does() {
    let _g = fresh();
    let mut t = tap();
    turn_on_with(0, Ask::default(), STAND_IN, None);
    let mut press = Gamepad::default();
    press.analog[AnalogButton::A.index()] = 255;
    // The agent presses A over an idle pad: the merged packet has the press.
    let pad = read_through_agent(&mut t, Gamepad::default(), press);
    assert_eq!(pad, game_pad(1), "the brain still plays");
    assert!(active(), "an agent press is not the player's");
    TICK.store(101, Ordering::Relaxed);
    // The player's own pad press, with or without an agent step on it.
    let pad = read_through_agent(&mut t, press, press);
    assert_eq!(pad, press);
    assert!(!active());
    assert_eq!(status(0).off.as_deref(), Some("pad"));
}

#[test]
fn outside_a_game_the_real_pad_goes_through_and_the_brain_waits() {
    let _g = fresh();
    let mut t = tap();
    turn_on_with(0, Ask::default(), STAND_IN, None);
    MODE.store(1, Ordering::Relaxed);
    let mut press = Gamepad::default();
    press.buttons.0 = Buttons::START.0;
    assert_eq!(read(&mut t, press), press, "a menu press");
    assert!(active(), "a press in the menus does not hand the seat back");
    MODE.store(0, Ordering::Relaxed);
    assert_eq!(read(&mut t, Gamepad::default()), game_pad(1));
    // A seat that can't be played turns it off, saying why.
    MODE.store(2, Ordering::Relaxed);
    TICK.store(101, Ordering::Relaxed);
    assert_eq!(read(&mut t, Gamepad::default()), Gamepad::default());
    assert_eq!(status(0).off.as_deref(), Some("split screen"));
    assert!(!active());
}

#[test]
fn presses_are_buttons_triggers_and_sticks_well_off_centre() {
    assert!(!pressed(&Gamepad::default()));
    let mut g = Gamepad::default();
    g.analog[AnalogButton::LeftTrigger.index()] = BUTTON_PRESS - 1;
    assert!(!pressed(&g));
    g.analog[AnalogButton::LeftTrigger.index()] = BUTTON_PRESS;
    assert!(pressed(&g));
    let g = Gamepad {
        thumb_ry: -STICK_PRESS,
        ..Gamepad::default()
    };
    assert!(pressed(&g));
    let g = Gamepad {
        thumb_rx: STICK_PRESS - 1,
        ..Gamepad::default()
    };
    assert!(!pressed(&g));
    let mut g = Gamepad::default();
    g.buttons.0 = Buttons::DPAD_UP.0;
    assert!(pressed(&g));
}

#[test]
fn the_brain_is_a_phantoms_with_the_personality_of_the_seats_name() {
    let ask = Ask {
        skill: Skill::Heroic,
        style: Style::Wild,
        engage: true,
    };
    let b = brain(ask, "Chief");
    let v = b.brain_view().expect("a brain");
    assert_eq!(v.skill, Skill::Heroic);
    assert_eq!(
        v.profile,
        Some(bots::name_profile::NameProfile::for_name("Chief"))
    );
    // The same name plays the same way; another name does not.
    let again = brain(ask, "Chief").brain_view().unwrap();
    assert_eq!(again.personality, v.personality);
    assert_ne!(
        brain(ask, "Arbiter").brain_view().unwrap().profile,
        v.profile
    );
}

#[test]
fn the_setting_is_a_diagnostic_one_that_starts_off() {
    use crate::setting_defs::{ALL, PLAYER_BOT};
    assert!(ALL.iter().any(|d| d.key == PLAYER_BOT.key));
    assert_eq!(PLAYER_BOT.key, "player.bot");
    assert_eq!(PLAYER_BOT.default, settings::Value::Bool(false));
    assert_eq!(PLAYER_BOT.tier, settings::Tier::Diagnostic);
    assert!(PLAYER_BOT.menu.is_none());
}

#[test]
fn a_route_goes_with_on_and_has_sane_numbers() {
    let p = |v: Value| serde_json::from_value::<BotParams>(v).unwrap();
    let Ok(Want::On(_, Some(r))) = want(&p(serde_json::json!({
        "on": true,
        "route": [[1.0, 2.0, 3.0], {"trigger": "tv_a"}],
        "loop": true,
        "stuck_seconds": 5,
    }))) else {
        panic!("a route");
    };
    assert_eq!(r.ways.len(), 2);
    assert_eq!((r.looped, r.within, r.window), (true, wire::WITHIN, 150));
    for bad in [
        serde_json::json!({"route": [[0.0, 0.0, 0.0]]}),
        serde_json::json!({"on": false, "loop": true}),
        serde_json::json!({"on": true, "loop": true}),
        serde_json::json!({"on": true, "route": []}),
        serde_json::json!({"on": true, "route": [[0.0, 0.0, 0.0]], "within": 0.0}),
        serde_json::json!({"on": true, "route": [[0.0, 0.0, 0.0]], "stuck_seconds": 0}),
    ] {
        assert!(want(&p(bad.clone())).is_err(), "{bad}");
    }
}

fn three_points() -> route::Route {
    let leg = |x: f32| route::Leg {
        label: format!("point {x}"),
        goal: [x, 0.0, 0.0],
        volume: None,
    };
    route::Route::new(vec![leg(10.0), leg(20.0), leg(30.0)], false, 1.5, 2)
}

#[test]
fn in_a_campaign_the_brain_plays_and_walks_the_route() {
    let _g = fresh();
    let mut t = tap();
    MODE.store(3, Ordering::Relaxed);
    turn_on_with(0, Ask::default(), ORDERED, Some(three_points()));
    assert_eq!(
        read(&mut t, Gamepad::default()),
        game_pad(1),
        "the brain plays the campaign"
    );
    assert_eq!(
        bots::coop::solo(),
        vec![MACHINE],
        "alone: it fights the level's AI"
    );
    assert_eq!(*lock(&ORDERS), [Some(Order::Go([10.0, 0.0, 0.0]))]);
    let s = status(0);
    assert_eq!(s.game.as_deref(), Some("campaign"));
    let r = s.route.expect("a route");
    assert_eq!((r.index, r.reached, r.total), (0, 0, 3));
    // At the first waypoint: on to the second, ordered once.
    X.store(1_000, Ordering::Relaxed);
    TICK.store(101, Ordering::Relaxed);
    read(&mut t, Gamepad::default());
    read(&mut t, Gamepad::default());
    assert_eq!(
        lock(&ORDERS).last(),
        Some(&Some(Order::Go([20.0, 0.0, 0.0])))
    );
    assert_eq!(lock(&ORDERS).len(), 2);
    let r = status(0).route.unwrap();
    assert_eq!((r.index, r.reached, r.last_reached_tick), (1, 1, Some(101)));
    // Not getting nearer (it fires: script_pad holds the trigger, so
    // only the hard limit counts): skipped, no replan.
    for tick in 102..=(102 + route::HARD * 2) {
        TICK.store(tick, Ordering::Relaxed);
        read(&mut t, Gamepad::default());
    }
    let r = status(0).route.unwrap();
    assert_eq!((r.index, r.skipped), (2, 1));
    assert_eq!(REPLANS.load(Ordering::Relaxed), 0);
    assert_eq!(
        lock(&ORDERS).last(),
        Some(&Some(Order::Go([30.0, 0.0, 0.0])))
    );
    // The last waypoint: done, the order dropped, the brain plays free.
    X.store(3_000, Ordering::Relaxed);
    TICK.store(200, Ordering::Relaxed);
    read(&mut t, Gamepad::default());
    assert_eq!(lock(&ORDERS).last(), Some(&None));
    let r = status(0).route.unwrap();
    assert!(r.done);
    assert_eq!((r.reached, r.skipped, r.total), (2, 1, 3));
    // Handed back: the route as it stood stays in the status.
    turn_off(0, "agent");
    assert_eq!(bots::coop::solo(), Vec::<[u8; 6]>::new());
    let s = status(0);
    assert!(!s.on);
    assert!(s.route.is_some_and(|r| r.done && r.reached == 2));
}

#[test]
fn a_seat_without_a_unit_counts_a_death_and_multiplayer_is_not_alone() {
    let _g = fresh();
    let mut t = tap();
    turn_on_with(0, Ask::default(), ORDERED, Some(three_points()));
    read(&mut t, Gamepad::default());
    assert_eq!(bots::coop::solo(), Vec::<[u8; 6]>::new(), "multiplayer: no campaign seat");
    assert_eq!(status(0).game.as_deref(), Some("multiplayer"));
    X.store(-1, Ordering::Relaxed);
    TICK.store(101, Ordering::Relaxed);
    read(&mut t, Gamepad::default());
    assert_eq!(status(0).route.unwrap().deaths, 1);
    turn_off(0, "test");
}

#[test]
fn one_destination_resolves_like_a_route_and_can_disable_combat() {
    let params = |v: Value| serde_json::from_value::<BotParams>(v).unwrap();
    for to in [
        serde_json::json!([10, 0, 0]),
        serde_json::json!({"trigger": "pass_mouth"}),
        serde_json::json!({"flag": "bridge"}),
    ] {
        let p = params(serde_json::json!({"to":to, "engage":false, "wait_ticks":120}));
        let Want::On(ask, Some(route)) = want(&p).unwrap() else {
            panic!("destination")
        };
        assert!(!ask.engage);
        assert_eq!(route.ways, [p.to.unwrap()]);
        assert!(!route.looped);
        assert_eq!(route.within, 0.5);
    }
    for bad in [
        serde_json::json!({"to":[0,0,0], "route":[[1,0,0]]}),
        serde_json::json!({"to":[0,0,0], "loop":true}),
        serde_json::json!({"to":[0,0,0], "on":false}),
        serde_json::json!({"on":true, "engage":false}),
        serde_json::json!({"engage":true}),
    ] {
        assert!(want(&params(bad)).is_err());
    }
}

#[test]
fn destination_releases_the_pad_on_arrival_without_one_tick_of_free_play() {
    let _g = fresh();
    let mut t = tap();
    MODE.store(3, Ordering::Relaxed);
    let goal = route::Leg {
        label: "bridge".into(),
        goal: [10.0, 0.0, 0.0],
        volume: None,
    };
    let mut route = route::Route::new(vec![goal.clone()], false, 0.5, 10);
    route.direct = true;
    assert!(!route.reaches(&goal, route::Position::test_point([10.0, 0.0, 2.0])));
    turn_on_with(0, Ask::default(), ORDERED, Some(route));
    assert!(pending_route(0).is_some());
    assert_eq!(read(&mut t, Gamepad::default()), game_pad(1));
    X.store(1000, Ordering::Relaxed);
    TICK.store(101, Ordering::Relaxed);
    assert_eq!(read(&mut t, Gamepad::default()), Gamepad::default());
    let s = status(0);
    assert!(!s.on && !s.driving && pending_route(0).is_none());
    assert_eq!(s.off.as_deref(), Some("arrived"));
    assert_eq!(s.route.unwrap().reached, 1);
    assert_eq!(bots::coop::solo(), Vec::<[u8; 6]>::new());
}

#[test]
fn a_skipped_destination_reports_stuck_instead_of_arrival() {
    let mut route = route::Route::new(
        vec![route::Leg {
            label: "bridge".into(),
            goal: [10.0, 0.0, 0.0],
            volume: None,
        }],
        false,
        0.5,
        2,
    );
    route.direct = true;
    for tick in 1..=10 {
        route.step(
            tick,
            Some(route::Position::test_point([0.0; 3])),
            false,
            false,
        );
    }
    assert_eq!(route.handback(true), Some("stuck"));
    assert_eq!(route.status().reached, 0);
}

/// A stand-in brain with diagnostics to show: it holds home in a Firefight
/// match, standing, with nobody in sight.
struct Telling(bots::stats::CombatStats);

impl PadSource for Telling {
    fn pad(&mut self, f: &Frame<'_>) -> HostPadState {
        script_pad(f.frame)
    }
    fn combat_stats(&self) -> Option<&bots::stats::CombatStats> {
        Some(&self.0)
    }
    fn firefight_view(&self) -> Option<bots::firefight::PlanView> {
        Some(bots::firefight::PlanView {
            goal: "hold",
            at: Some([96.0, -159.5, 1.0]),
            radius: Some(8.0),
            actor: None,
            hunting_since: None,
            quiet_since: Some(40),
            returning: false,
        })
    }
}

fn telling(_: Ask, _: &str) -> Box<dyn PadSource> {
    Box::new(Telling(bots::stats::CombatStats {
        goal: Some("play"),
        sight: Some("alive"),
        ..Default::default()
    }))
}

#[test]
fn the_status_carries_the_brains_own_view_once_it_plays() {
    let _g = fresh();
    turn_on_with(
        0,
        Ask::default(),
        Hooks {
            make: telling,
            view: fake_view,
        },
        None,
    );
    // No brain yet: nothing to show.
    let s = status(0);
    assert_eq!((s.nav, s.brain, s.firefight), (None, None, None));
    let mut t = tap();
    read(&mut t, Gamepad::default());
    let s = status(0);
    let brain = s.brain.expect("the brain's diagnostics");
    assert_eq!(brain["goal"], "play");
    assert_eq!(brain["sight"], "alive");
    let ff = s.firefight.expect("the Firefight plan");
    assert_eq!(ff["goal"], "hold");
    assert_eq!(ff["radius"], 8.0);
    assert_eq!(ff["quiet_since"], 40);
    // The stand-in view names no map, so no mesh was asked for.
    assert_eq!(s.nav, None);
    turn_off(0, "test");
    let s = status(0);
    assert_eq!((s.nav, s.brain, s.firefight), (None, None, None));
}

#[test]
fn the_nav_status_says_ready_loading_or_why_it_failed() {
    use crate::player_goto::Nav;
    let s = nav_status("coagulation".into(), &Nav::Loading);
    assert_eq!((s.map.as_str(), s.state.as_str(), s.why), ("coagulation", "loading", None));
    let s = nav_status("coagulation".into(), &Nav::Failed("no file".into()));
    assert_eq!((s.state.as_str(), s.why.as_deref()), ("failed", Some("no file")));
    assert_ne!(s.state, NAV_READY);
    // A map that is no mounted Firefight kit keeps its own name.
    assert_eq!(crate::player_goto::nav_name("lockout"), "lockout");
}

/// One read of controller `handle` through the tap, the player holding
/// `real`: the pad the guest gets.
fn read_on(t: &mut AssistTap, handle: u32, real: Gamepad) -> Gamepad {
    let mut packet = [0u8; PACKET];
    packet[4..].copy_from_slice(&real.to_bytes());
    let mut status = 0;
    t.read_with_memory(handle, &mut status, &mut packet, Some(&Zeros));
    let raw: &[u8; Gamepad::SIZE] = (&packet[4..]).try_into().unwrap();
    Gamepad::from_bytes(raw)
}

/// Split screen: each local seat has its own brain, ticks and handback,
/// and a seat no brain has keeps its player's pad.
#[test]
fn every_split_screen_seat_plays_its_own_brain() {
    let _g = fresh();
    let mut t = tap();
    let (one, two) = (HANDLE + 1, HANDLE + 2);
    t.opened(one, 1);
    t.opened(two, 2);
    turn_on_with(0, Ask::default(), STAND_IN, None);
    turn_on_with(2, Ask::default(), STAND_IN, None);
    assert!(active_on(0) && !active_on(1) && active_on(2));
    assert_eq!(read(&mut t, Gamepad::default()), game_pad(1));
    assert_eq!(read_on(&mut t, one, Gamepad::default()), Gamepad::default(), "seat 1 is the player's");
    assert_eq!(read_on(&mut t, two, Gamepad::default()), game_pad(1), "seat 2's own first sample");
    TICK.store(101, Ordering::Relaxed);
    assert_eq!(read_on(&mut t, two, Gamepad::default()), game_pad(2));
    assert_eq!((status(0).ticks, status(2).ticks), (1, 2));
    assert_eq!(status(2).player, 2);
    // Campaign: both seats are played alone, each by its own key.
    MODE.store(3, Ordering::Relaxed);
    TICK.store(102, Ordering::Relaxed);
    read(&mut t, Gamepad::default());
    read_on(&mut t, two, Gamepad::default());
    assert_eq!(bots::coop::solo(), vec![seat_key(0), seat_key(2)]);
    // A press on seat 2's pad hands back seat 2 only.
    let press = Gamepad {
        thumb_lx: i16::MAX,
        ..Gamepad::default()
    };
    assert_eq!(read_on(&mut t, two, press), press);
    assert!(active_on(0) && !active_on(2));
    assert_eq!(status(2).off.as_deref(), Some("pad"));
    assert_eq!(status(2).press.as_deref(), Some("left_stick"), "what pressed");
    assert_eq!(bots::coop::solo(), vec![seat_key(0)]);
    turn_off_all("test");
    assert!(!active());
    assert_eq!(bots::coop::solo(), Vec::<[u8; 6]>::new());
}

#[test]
fn the_brains_on_each_seat_have_their_own_personality() {
    assert_eq!(personality("Chief", 0), "Chief");
    assert_eq!(personality("Chief", 1), "Chief (2)");
    assert_eq!(personality("Chief", 3), "Chief (4)");
}

#[test]
fn a_handback_says_which_press_made_it() {
    assert_eq!(press_of(&Gamepad::default()), None);
    let drift = Gamepad {
        thumb_rx: 3000,
        ..Gamepad::default()
    };
    assert_eq!(press_of(&drift), None, "a resting stick");
    let mut pad = Gamepad {
        thumb_ry: i16::MIN,
        ..Gamepad::default()
    };
    assert_eq!(press_of(&pad).as_deref(), Some("right_stick"));
    pad.analog[AnalogButton::RightTrigger as usize] = 255;
    assert_eq!(press_of(&pad).as_deref(), Some("right_trigger"), "a trigger before a stick");
    pad.buttons = Buttons::START;
    assert_eq!(press_of(&pad).as_deref(), Some("start"), "a button first");
}

#[test]
fn the_campaign_goal_is_one_instruction() {
    let ask = |v| want(&serde_json::from_value::<BotParams>(v).unwrap());
    let campaign = |hints| Ok(Want::Campaign(Ask::default(), hints));
    assert_eq!(ask(serde_json::json!({"goal": "campaign"})), campaign(true));
    assert_eq!(ask(serde_json::json!({"goal": "campaign", "hints": false})), campaign(false));
    for bad in [
        serde_json::json!({"goal": "flag"}),
        serde_json::json!({"hints": true}),
        serde_json::json!({"goal": "campaign", "on": false}),
        serde_json::json!({"goal": "campaign", "to": [1.0, 2.0, 3.0]}),
    ] {
        assert!(ask(bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn a_ramp_beside_a_moving_light_is_no_lift() {
    let rides = |heights: &[f32], along: f32| {
        let mut ride = journey::Ride::default();
        heights.iter().zip(1..).any(|(&z, i)| ride.step([along * i as f32, 0.0, z]))
    };
    assert!(rides(&[0.3, 0.6, 0.9], 0.0), "a lift");
    assert!(rides(&[-0.3, -0.6, -0.9], 0.05), "a lift going down");
    assert!(!rides(&[0.3, 0.6, 0.9], 0.7), "a ramp");
    assert!(!rides(&[0.02, 0.04, 0.06], 0.0), "standing");
    assert!(!rides(&[0.5, 0.6, 0.1, 0.0], 0.0), "a jump");
    assert!(!rides(&[0.4, 0.4, 0.0, 0.4, 0.0], 0.0), "up and down a step");
}
