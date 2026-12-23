//! The cheats over a fake game: one local player on a biped (the same
//! shape as `skulls_custom`'s tests), game time, and the globals.

use guest_layout::datum::layout as dl;
use guest_layout::testing::FakeGuest;
use guest_layout::view::objects;

use super::*;
use crate::skulls_custom::{BODY_PARENT, UNIT_WEAPONS};

const PLAYERS_H: u32 = 0x0060_0000;
const OBJECTS_H: u32 = 0x0061_0000;
const PLAYER_DATA: u32 = 0x0062_0000;
const OBJECT_DATA: u32 = 0x0063_0000;
const BODY: u32 = 0x0064_0000;
const GLOBALS: u32 = 0x0065_0000;
const TIME: u32 = 0x0066_0000;
const SIM: u32 = 0x0067_0000;
const HUD: u32 = 0x0068_0000;
const UNIT: u32 = 0xe001_0000;

/// A campaign game at the options' 30 ticks a second.
fn game() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(0x004c_0000, 0x1_0000)
        .map(0x004e_0000, 0x1_0000)
        .map(0x0051_0000, 0x1_0000);
    for a in [
        PLAYERS_H,
        OBJECTS_H,
        PLAYER_DATA,
        OBJECT_DATA,
        BODY,
        GLOBALS,
        TIME,
        SIM,
        HUD,
    ] {
        g.map(a, 0x1000);
    }
    g.put_u32(guest_layout::points::PLAYERS.base, PLAYERS_H)
        .put_u32(guest_layout::points::OBJECTS.base, OBJECTS_H)
        .put_u32(GAME_GLOBALS, GLOBALS)
        .put_u32(GLOBALS + GLOBALS_MODE, 1)
        .put_u16(GLOBALS + GLOBALS_TICK_RATE, 30)
        .put_u32(guest_layout::points::GAME_TIME.base, TIME)
        .put_u16(TIME + TIME_RATE, 30)
        .put_f32(TIME + TIME_TICK_SECONDS, 1.0 / 30.0)
        .put_f32(TIME + TIME_SPEED, 1.0)
        .put_u32(guest_layout::points::SIM_GLOBALS.base, SIM)
        .put_u32(SIM + 8, 1)
        .put_u32(HUD_GLOBALS, HUD)
        .put_u8(HUD + HUD_SHOWN, 1);
    for (h, size, data) in [
        (PLAYERS_H, 0x21c, PLAYER_DATA),
        (OBJECTS_H, 0xc, OBJECT_DATA),
    ] {
        g.put_u32(h + dl::ELEMENT_SIZE, size)
            .put_u32(h + dl::HIGH_WATER, 1)
            .put_u32(h + dl::DATA, data);
    }
    g.put_u16(PLAYER_DATA, 0xe0ff)
        .put_u16(PLAYER_DATA + 0x28, 0)
        .put_u32(PLAYER_DATA + 0x2c, UNIT);
    g.put_u16(OBJECT_DATA, 0xe001)
        .put_u8(OBJECT_DATA + 3, objects::BIPED)
        .put_u32(OBJECT_DATA + 8, BODY);
    g.put_u32(BODY + BODY_PARENT, u32::MAX)
        .put_u8(BODY + UNIT_GRENADES, 1);
    for i in 0..4 {
        g.put_u32(BODY + UNIT_WEAPONS + 4 * i, u32::MAX);
    }
    g
}

fn flags(g: &FakeGuest) -> u16 {
    g.u16(BODY + BODY_DAMAGE_FLAGS).unwrap()
}

/// Nothing refused.
const OK: Refusals = Refusals {
    all: None,
    simulation: None,
    clock: None,
    command: None,
};

fn set(c: &mut Cheats, name: &str, v: Value) {
    c.set(&json!({"name": name, "value": v}), &OK, true).unwrap();
}

#[test]
fn god_mode_holds_and_undoes_only_what_it_set() {
    let mut g = game();
    let mut c = Cheats::default();
    set(&mut c, "god", json!(true));
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(flags(&g) & CANNOT_TAKE_DAMAGE, CANNOT_TAKE_DAMAGE);
    // The game clears it (a script): set again next tick.
    g.put_u16(BODY + BODY_DAMAGE_FLAGS, 0);
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(flags(&g) & CANNOT_TAKE_DAMAGE, CANNOT_TAKE_DAMAGE);
    set(&mut c, "god", json!(false));
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(flags(&g), 0);
    // A unit the game made invulnerable itself is left so.
    let mut g = game();
    g.put_u16(BODY + BODY_DAMAGE_FLAGS, CANNOT_TAKE_DAMAGE | 1);
    let mut c = Cheats::default();
    set(&mut c, "god", json!(true));
    c.tick(&mut g, &OK).unwrap();
    set(&mut c, "god", json!(false));
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(flags(&g), CANNOT_TAKE_DAMAGE | 1);
}

#[test]
fn infinite_ammo_tops_the_grenades_and_off_writes_nothing() {
    let mut g = game();
    let mut c = Cheats::default();
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(g.u8(BODY + UNIT_GRENADES).unwrap(), 1);
    set(&mut c, "infinite_ammo", json!(true));
    c.tick(&mut g, &OK).unwrap();
    let cap = crate::skulls_custom::GRENADE_CAP as u8;
    assert_eq!(g.u8(BODY + UNIT_GRENADES).unwrap(), cap);
    assert_eq!(g.u8(BODY + UNIT_GRENADES + 1).unwrap(), cap);
}

#[test]
fn bottomless_clip_fills_the_loaded_rounds() {
    let (w, def, block) = (0x10_0000, 0x20_0000, 0x30_0000);
    let mut g = FakeGuest::new();
    g.map(w, 0x1000).map(def, 0x1000).map(block, 0x1000);
    g.put_u32(def + WEAP_MAGAZINE_COUNT, 1)
        .put_u32(def + WEAP_MAGAZINE_BLOCK, block)
        .put_u16(block + WEAP_LOADED_MAX, 36)
        .put_u16(block + 0xc, 108);
    let mag = w + WEAPON_MAGAZINES;
    g.put_u16(mag + MAGAZINE_LOADED, 5).put_u16(mag + 2, 20);
    assert!(load(&mut g, w, def).unwrap());
    assert_eq!(g.u16(mag + MAGAZINE_LOADED).unwrap(), 36);
    assert_eq!(
        g.u16(mag + 2).unwrap(),
        20,
        "the reserve is infinite ammo's"
    );
    assert!(!load(&mut g, w, def).unwrap(), "full already");
    // An energy weapon: its charge.
    let used = w + crate::skulls_custom::WEAPON_CHARGE_USED;
    g.put_u32(def + WEAP_MAGAZINE_COUNT, 0).put_f32(used, 0.7);
    assert!(load(&mut g, w, def).unwrap());
    assert_eq!(g.f32(used).unwrap(), 0.0);
}

#[test]
fn speed_fields_follow_the_games_helper() {
    assert_eq!(speed_fields(30, 1.0), (30, 1.0 / 30.0, 1.0));
    // Half speed: twice the ticks, each half as long, at half speed.
    assert_eq!(speed_fields(30, 0.5), (60, 1.0 / 60.0, 0.5));
    assert_eq!(speed_fields(30, 2.0), (15, 1.0 / 15.0, 2.0));
    assert_eq!(speed_fields(30, 0.25), (120, 1.0 / 120.0, 0.25));
    assert_eq!(speed_fields(30, 1.5), (20, 1.0 / 20.0, 1.5));
    assert_eq!(speed_fields(30, 0.1), (300, 1.0 / 300.0, 0.1));
    // 30 / 4 is not whole: the nearest rate, and the speed asked for.
    assert_eq!(speed_fields(30, 4.0), (8, 1.0 / 8.0, 4.0));
    // The game time a real second runs: rate * speed * seconds per tick.
    for s in SPEEDS {
        let (r, secs, sp) = speed_fields(30, s);
        assert!((f32::from(r) * sp * secs - s).abs() < 1e-6, "{s}");
    }
}

#[test]
fn game_speed_holds_and_is_put_back_once() {
    let mut g = game();
    let mut c = Cheats::default();
    set(&mut c, "game_speed", json!(0.5));
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(g.u16(TIME + TIME_RATE).unwrap(), 60);
    assert_eq!(g.f32(TIME + TIME_SPEED).unwrap(), 0.5);
    // A script's ramp writes the speed: held.
    g.put_f32(TIME + TIME_SPEED, 0.9);
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(g.f32(TIME + TIME_SPEED).unwrap(), 0.5);
    set(&mut c, "game_speed", json!(1.0));
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(g.u16(TIME + TIME_RATE).unwrap(), 30);
    assert_eq!(g.f32(TIME + TIME_TICK_SECONDS).unwrap(), 1.0 / 30.0);
    assert_eq!(g.f32(TIME + TIME_SPEED).unwrap(), 1.0);
    // Then left alone.
    g.put_f32(TIME + TIME_SPEED, 0.9);
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(g.f32(TIME + TIME_SPEED).unwrap(), 0.9);
    // Only the offered speeds.
    assert!(
        c.set(&json!({"name": "game_speed", "value": 0.0}), &OK, true)
            .is_err()
    );
}

#[test]
fn nothing_happens_in_the_menus() {
    let mut g = game();
    g.put_u32(GLOBALS + GLOBALS_MODE, 3);
    let mut c = Cheats::default();
    set(&mut c, "god", json!(true));
    set(&mut c, "game_speed", json!(2.0));
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(flags(&g), 0);
    assert_eq!(g.f32(TIME + TIME_SPEED).unwrap(), 1.0);
    // Multiplayer (split screen) is playing.
    g.put_u32(GLOBALS + GLOBALS_MODE, 2);
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(flags(&g), CANNOT_TAKE_DAMAGE);
}

#[test]
fn co_op_and_lockstep_refuse_and_switch_them_off() {
    assert_eq!(refusal(Some(0), false), None);
    assert_eq!(refusal(Some(1), false), None);
    assert_eq!(refusal(None, false), None);
    for m in [2, 3] {
        assert!(
            refusal(Some(m), false)
                .unwrap()
                .starts_with("a co-op session")
        );
    }
    assert!(refusal(Some(5), false).unwrap().starts_with("a guest"));
    assert_eq!(refusal(Some(4), false), None, "a networked game's host");
    assert!(
        refusal(Some(1), true)
            .unwrap()
            .starts_with("a lockstep run")
    );
    let mut g = game();
    assert_eq!(sim_mode(&g), Some(1));
    g.put_u32(SIM + 8, 3);
    assert_eq!(sim_mode(&g), Some(3));
    g.put_u32(guest_layout::points::SIM_GLOBALS.base, 0);
    assert_eq!(sim_mode(&g), None);
    // cheat.set refuses; cheat.list says why.
    let mut c = Cheats::default();
    let why = co_op();
    let e = c
        .set(&json!({"name": "god", "value": true}), &why, true)
        .unwrap_err();
    assert_eq!(e.code, code::UNAVAILABLE);
    assert!(!c.god);
    let l = c.list(&why, true);
    assert_eq!(l["refused"], Value::Null, "not every cheat is refused");
    assert_eq!(l["cheats"][0]["refused"], json!(policy::CO_OP));
    // On when the session turns co-op: off, the flag and speed undone.
    let mut g = game();
    set(&mut c, "god", json!(true));
    set(&mut c, "game_speed", json!(0.5));
    c.tick(&mut g, &OK).unwrap();
    let said = c.tick(&mut g, &why).unwrap();
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(!c.any());
    assert_eq!(flags(&g), 0);
    assert_eq!(g.f32(TIME + TIME_SPEED).unwrap(), 1.0);
    assert_eq!(g.u16(TIME + TIME_RATE).unwrap(), 30);
}

/// A co-op session's refusals.
fn co_op() -> Refusals {
    policy::refusals(&policy::Session {
        sim_mode: Some(3),
        ..policy::Session::default()
    })
}

#[test]
fn the_list_is_what_the_menu_reads() {
    let mut c = Cheats::default();
    let l = c.list(&OK, true);
    let names: Vec<&str> = l["cheats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "god",
            "infinite_ammo",
            "bottomless_clip",
            "game_speed",
            "fly",
            "noclip",
            "hide_hud",
            "ai_off",
            "hidden",
            "bump_possession",
            "jetpack",
            "medusa",
            "reflexive_damage_effects",
            "teleport_to_camera",
            "active_camouflage",
            "all_weapons",
            "all_vehicles",
            "all_powerups",
            "super_jump",
            "valhalla",
            "chevy",
            "omnipotent"
        ]
    );
    assert_eq!(l["refused"], Value::Null);
    assert_eq!(l["pending"], Value::Null);
    assert!(
        l["cheats"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["refused"].is_null() && c["pending"].is_null())
    );
    let labels: Vec<&str> = l["cheats"][3]["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["0.1x", "0.25x", "0.5x", "1x", "1.5x", "2x", "4x"]);
    assert_eq!(
        l["cheats"][3]["choices"][3],
        json!({"value": 1.0, "label": "1x"})
    );
    assert_eq!(l["cheats"][3]["choices"][0]["value"], json!(0.1));
    // A set answers with the new list; the choice's value is its own, and
    // a client may send it back as it came.
    let r = c
        .set(&json!({"name": "game_speed", "value": 0.25}), &OK, true)
        .unwrap();
    assert_eq!(
        r["cheats"][3]["value"],
        r["cheats"][3]["choices"][1]["value"]
    );
    let tenth = r["cheats"][3]["choices"][0]["value"].clone();
    let r = c
        .set(&json!({"name": "game_speed", "value": tenth}), &OK, true)
        .unwrap();
    assert_eq!(r["cheats"][3]["value"], json!(0.1));
    let r = c
        .set(&json!({"name": "noclip", "value": true}), &OK, true)
        .unwrap();
    assert_eq!(r["cheats"][5]["value"], json!(true));
    assert!(c.set(&json!({"name": "warp", "value": true}), &OK, true).is_err());
    assert!(c.set(&json!({"name": "god", "value": 1}), &OK, true).is_err());
}

fn on_live(tags: &[&str]) -> Refusals {
    policy::refusals(&policy::Session {
        sim_mode: Some(1),
        lockstep: false,
        live: policy::Live::SignedIn(tags.iter().map(|t| t.to_string()).collect()),
    })
}

#[test]
fn on_live_only_the_allowed_gamertag_cheats() {
    let mut c = Cheats::default();
    // afr on Live: everything.
    for name in ["god", "noclip", "hide_hud"] {
        c.set(&json!({"name": name, "value": true}), &on_live(&["AFR"]), true)
            .unwrap();
    }
    let mut g = game();
    c.tick(&mut g, &on_live(&["afr"])).unwrap();
    assert_eq!(flags(&g) & CANNOT_TAKE_DAMAGE, CANNOT_TAKE_DAMAGE);
    assert_eq!(g.u8(HUD + HUD_SHOWN).unwrap(), 0);
    // Someone else signs in mid-session: every cheat off, and undone.
    let other = on_live(&["Chief"]);
    let said = c.tick(&mut g, &other).unwrap();
    let off: Vec<&String> = said.iter().filter(|l| l.contains("switched off")).collect();
    assert_eq!(off.len(), 3, "{said:?}");
    assert!(
        off.iter()
            .all(|l| l.contains("cheats are off on Xbox Live")),
        "{said:?}"
    );
    // Noclip's own line: handed back to the physics.
    assert!(
        said.iter()
            .any(|l| l.starts_with("cheats: noclip off for player 0"))
    );
    assert!(!c.any());
    assert_eq!(g.u8(HUD + HUD_SHOWN).unwrap(), 1);
    let e = c
        .set(&json!({"name": "hide_hud", "value": true}), &other, true)
        .unwrap_err();
    assert_eq!(e.code, code::UNAVAILABLE);
    assert_eq!(c.list(&other, true)["refused"], json!(other.all.clone().unwrap()));
    // Off Live: anyone.
    c.set(&json!({"name": "god", "value": true}), &OK, true).unwrap();
}

#[test]
fn a_co_op_session_keeps_the_hud_cheat_and_drops_the_rest() {
    let mut g = game();
    let mut c = Cheats::default();
    set(&mut c, "noclip", json!(true));
    set(&mut c, "hide_hud", json!(true));
    c.tick(&mut g, &OK).unwrap();
    let said = c.tick(&mut g, &co_op()).unwrap();
    assert_eq!(said.len(), 2, "switched off, then handed back: {said:?}");
    assert!(said[0].starts_with("cheats: noclip switched off: a co-op session"));
    assert!(said[1].starts_with("cheats: noclip off for player 0"));
    assert!(c.hide_hud && !c.noclip);
    assert_eq!(g.u8(HUD + HUD_SHOWN).unwrap(), 0);
}

// ---- AI off ----

const AI: u32 = 0x0069_0000;

/// [`game`] with the AI globals, AI on.
fn with_ai() -> FakeGuest {
    let mut g = game();
    g.map(0x004f_0000, 0x1_0000).map(AI, 0x1000);
    g.put_u32(guest_layout::points::AI_GLOBALS.base, AI)
        .put_u8(AI + AI_ON, 1)
        .put_u8(AI + 1, 1);
    g
}

#[test]
fn ai_off_holds_the_on_byte_and_gives_back_the_games_value() {
    let mut g = with_ai();
    let mut c = Cheats::default();
    set(&mut c, "ai_off", json!(true));
    assert!(c.any());
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(g.u8(AI + AI_ON).unwrap(), 0);
    assert_eq!(g.u8(AI + 1).unwrap(), 1, "initialised is the game's");
    // A script switches AI on (or Firefight does): off again.
    g.put_u8(AI + AI_ON, 1);
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(g.u8(AI + AI_ON).unwrap(), 0);
    assert!(snapshot_live(&Mutex::new(std::mem::take(&mut c))).is_some());
    let mut c = Cheats::default();
    set(&mut c, "ai_off", json!(true));
    c.tick(&mut g, &OK).unwrap();
    set(&mut c, "ai_off", json!(false));
    c.tick(&mut g, &OK).unwrap();
    // AI was already off (our hold) when this one began: stays off.
    assert_eq!(g.u8(AI + AI_ON).unwrap(), 0);
    // From a fresh game with AI on: back on after, then left alone.
    let mut g = with_ai();
    let mut c = Cheats::default();
    set(&mut c, "ai_off", json!(true));
    c.tick(&mut g, &OK).unwrap();
    set(&mut c, "ai_off", json!(false));
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(g.u8(AI + AI_ON).unwrap(), 1);
    assert!(!c.busy());
    g.put_u8(AI + AI_ON, 0);
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(g.u8(AI + AI_ON).unwrap(), 0);
}

#[test]
fn ai_off_waits_for_the_globals_and_a_co_op_session_refuses_it() {
    // No AI globals yet (a map loading): nothing written, nothing held.
    let mut g = with_ai();
    g.put_u32(guest_layout::points::AI_GLOBALS.base, 0);
    let mut c = Cheats::default();
    set(&mut c, "ai_off", json!(true));
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(g.u8(AI + AI_ON).unwrap(), 1);
    g.put_u32(guest_layout::points::AI_GLOBALS.base, AI);
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(g.u8(AI + AI_ON).unwrap(), 0);
    // It changes the simulation: a co-op session switches it off, undone.
    let said = c.tick(&mut g, &co_op()).unwrap();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(!c.ai_off);
    assert_eq!(g.u8(AI + AI_ON).unwrap(), 1);
    assert_eq!(
        c.set(&json!({"name": "ai_off", "value": true}), &co_op(), true)
            .unwrap_err()
            .code,
        code::UNAVAILABLE
    );
}

// ---- at the main menu ----

#[test]
fn cheats_set_at_the_menu_say_they_wait_then_take_hold_in_a_game() {
    let mut g = with_ai();
    g.put_u32(GLOBALS + GLOBALS_MODE, 3);
    assert!(!playing(&g));
    let mut c = Cheats::default();
    let l = c.list(&OK, playing(&g));
    assert_eq!(l["pending"], json!(PENDING), "said before anything is on");
    assert!(l["cheats"][0]["pending"].is_null(), "god is off");
    let r = c
        .set(&json!({"name": "god", "value": true}), &OK, playing(&g))
        .unwrap();
    assert_eq!(r["cheats"][0]["value"], json!(true));
    assert_eq!(r["cheats"][0]["pending"], json!(PENDING));
    assert!(r["cheats"][1]["pending"].is_null(), "ammo is off");
    set(&mut c, "ai_off", json!(true));
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(flags(&g), 0);
    assert_eq!(g.u8(AI + AI_ON).unwrap(), 1, "the menu's AI is left alone");
    // A game starts: the cheats hold, and nothing is pending.
    g.put_u32(GLOBALS + GLOBALS_MODE, 1);
    assert!(playing(&g));
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(flags(&g), CANNOT_TAKE_DAMAGE);
    assert_eq!(g.u8(AI + AI_ON).unwrap(), 0);
    let l = c.list(&OK, playing(&g));
    assert!(l["pending"].is_null() && l["cheats"][0]["pending"].is_null());
    // A refused cheat is refused, not pending.
    let l = c.list(&co_op(), false);
    assert_eq!(l["cheats"][0]["refused"], json!(policy::CO_OP));
    assert!(l["cheats"][0]["pending"].is_null());
    assert_eq!(l["cheats"][6]["pending"], Value::Null, "hide_hud is off");
}

// ---- hide HUD ----

#[test]
fn hide_hud_holds_the_flag_and_gives_back_the_games_value() {
    let mut g = game();
    let mut c = Cheats::default();
    set(&mut c, "hide_hud", json!(true));
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(g.u8(HUD + HUD_SHOWN).unwrap(), 0);
    // A script shows it: hidden again.
    g.put_u8(HUD + HUD_SHOWN, 1);
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(g.u8(HUD + HUD_SHOWN).unwrap(), 0);
    set(&mut c, "hide_hud", json!(false));
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(g.u8(HUD + HUD_SHOWN).unwrap(), 1);
    // Then left alone.
    g.put_u8(HUD + HUD_SHOWN, 0);
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(g.u8(HUD + HUD_SHOWN).unwrap(), 0);
    // Hidden by the game already (a cutscene): stays hidden after.
    let mut c = Cheats::default();
    set(&mut c, "hide_hud", json!(true));
    c.tick(&mut g, &OK).unwrap();
    set(&mut c, "hide_hud", json!(false));
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(g.u8(HUD + HUD_SHOWN).unwrap(), 0);
    assert!(!c.busy());
}

// ---- fly and noclip ----

use crate::skulls_custom::{BIPED_MODE, BODY_VELOCITY, MODE_AIRBORNE, MODE_GROUND};
use flight::{
    BODY_POSITION, CONTROL_CROUCH, CONTROL_JUMP, CRUISE, Controls, TAKEOFF_LIFT, UNIT_AIMING,
    UNIT_CONTROL_FLAGS, UNIT_THROTTLE, VERTICAL,
};

const DT: f32 = 1.0 / 30.0;

fn put3(g: &mut FakeGuest, at: u32, v: [f32; 3]) {
    for (i, c) in v.iter().enumerate() {
        g.put_f32(at + 4 * i as u32, *c);
    }
}

fn pos(g: &FakeGuest) -> [f32; 3] {
    g.vec3(BODY + BODY_POSITION).unwrap()
}

fn vel(g: &FakeGuest) -> [f32; 3] {
    g.vec3(BODY + BODY_VELOCITY).unwrap()
}

/// The player's hands: the stick, the view, and crouch and jump.
fn hands(g: &mut FakeGuest, stick: [f32; 2], aim: [f32; 3], crouch: bool, jump: bool) {
    let flags = (if crouch { CONTROL_CROUCH } else { 0 }) | (if jump { CONTROL_JUMP } else { 0 });
    g.put_u32(BODY + UNIT_CONTROL_FLAGS, flags);
    put3(g, BODY + UNIT_THROTTLE, [stick[0], stick[1], 0.0]);
    put3(g, BODY + UNIT_AIMING, aim);
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 1e-4)
}

/// Before a tick: the noclip row's moves, made as the game's move makes
/// them (the body's position; its physics and pose follow in the game).
fn moved(c: &mut Cheats, g: &mut FakeGuest) -> Vec<Hold> {
    let holds = c.holds(&*g).unwrap();
    for h in &holds {
        assert_eq!(h.unit, UNIT);
        put3(g, BODY + BODY_POSITION, h.at);
    }
    holds
}

/// One tick of a game with the cheats: the noclip row's moves, the tick
/// (whose physics the test plays itself), then the cheats after it.
fn tick(c: &mut Cheats, g: &mut FakeGuest) -> Vec<String> {
    moved(c, g);
    c.tick(g, &OK).unwrap()
}

/// A biped standing at (10, 20, 5), looking along +x.
fn standing() -> FakeGuest {
    let mut g = game();
    put3(&mut g, BODY + BODY_POSITION, [10.0, 20.0, 5.0]);
    g.put_u8(BODY + BIPED_MODE, MODE_GROUND);
    hands(&mut g, [0.0, 0.0], [1.0, 0.0, 0.0], false, false);
    g
}

#[test]
fn flight_flies_where_you_look() {
    let c = |stick: [f32; 2], aim: [f32; 3], crouch: bool, jump: bool| Controls {
        crouch,
        jump,
        throttle: [stick[0], stick[1], 0.0],
        aim,
    };
    // Forward along the view, level.
    let v = flight::velocity(&c([1.0, 0.0], [1.0, 0.0, 0.0], false, false), 1.0);
    assert!(close(v, [CRUISE, 0.0, 0.0]), "{v:?}");
    // Looking up and pushing forward climbs along the view.
    let h = 0.5f32.sqrt();
    let v = flight::velocity(&c([1.0, 0.0], [h, 0.0, h], false, false), 1.0);
    assert!(close(v, [CRUISE * h, 0.0, CRUISE * h]), "{v:?}");
    // Strafing is level and to the left of the heading (+y for +x).
    let v = flight::velocity(&c([0.0, 1.0], [h, 0.0, h], false, false), 1.0);
    assert!(close(v, [0.0, CRUISE, 0.0]), "{v:?}");
    // Jump climbs, crouch sinks, both cancel.
    let up = flight::velocity(&c([0.0, 0.0], [1.0, 0.0, 0.0], false, true), 1.0);
    assert!(close(up, [0.0, 0.0, VERTICAL]));
    let down = flight::velocity(&c([0.0, 0.0], [1.0, 0.0, 0.0], true, false), 1.0);
    assert!(close(down, [0.0, 0.0, -VERTICAL]));
    let none = flight::velocity(&c([0.0, 0.0], [1.0, 0.0, 0.0], true, true), 1.0);
    assert!(close(none, [0.0; 3]));
    // Garbage in: a sane answer (no view: along +x; the stick clamped).
    let v = flight::velocity(&c([f32::NAN, 9.0], [0.0, 0.0, 0.0], false, false), 1.0);
    assert!(close(v, [0.0, CRUISE, 0.0]), "{v:?}");
    // The boost: nothing for half a second, then up to four times.
    assert_eq!(flight::boost(0.0), 1.0);
    assert_eq!(flight::boost(0.5), 1.0);
    assert_eq!(flight::boost(1.0), 2.5);
    assert_eq!(flight::boost(1.5), flight::BOOST);
    assert_eq!(flight::boost(10.0), flight::BOOST);
}

#[test]
fn noclip_moves_the_unit_with_the_games_own_move() {
    let mut g = standing();
    let mut c = Cheats::default();
    set(&mut c, "noclip", json!(true));
    // Nothing to move before the first tick it is on.
    assert!(c.holds(&g).unwrap().is_empty());
    // On: hovers where it was, the velocity gone, shielded.
    put3(&mut g, BODY + BODY_VELOCITY, [0.0, 0.0, -1.0]);
    c.tick(&mut g, &OK).unwrap();
    assert!(close(vel(&g), [0.0; 3]));
    assert_eq!(flags(&g) & CANNOT_TAKE_DAMAGE, CANNOT_TAKE_DAMAGE);
    // The next tick's move holds it there.
    let h = moved(&mut c, &mut g);
    assert_eq!(h, [Hold { unit: UNIT, at: [10.0, 20.0, 5.0] }]);
    // Forward: the cheats never write the position after a tick (that
    // moved only the view); the move before the next one goes along it.
    hands(&mut g, [1.0, 0.0], [1.0, 0.0, 0.0], false, false);
    c.tick(&mut g, &OK).unwrap();
    assert!(close(pos(&g), [10.0, 20.0, 5.0]), "{:?}", pos(&g));
    moved(&mut c, &mut g);
    assert!(close(pos(&g), [10.0 + CRUISE * DT, 20.0, 5.0]), "{:?}", pos(&g));
    // A wall: the physics push the body back in the tick. The next move
    // puts it on along the view: walls never stop it.
    put3(&mut g, BODY + BODY_POSITION, [10.0, 20.0, 5.0]);
    put3(&mut g, BODY + BODY_VELOCITY, [-3.0, 0.0, 0.0]);
    c.tick(&mut g, &OK).unwrap();
    assert!(close(vel(&g), [0.0; 3]));
    moved(&mut c, &mut g);
    assert!(close(pos(&g), [10.0 + 2.0 * CRUISE * DT, 20.0, 5.0]));
    // Jump climbs, crouch sinks, without taking off first.
    hands(&mut g, [0.0, 0.0], [1.0, 0.0, 0.0], false, true);
    tick(&mut c, &mut g);
    moved(&mut c, &mut g);
    assert!((pos(&g)[2] - (5.0 + VERTICAL * DT)).abs() < 1e-4);
    hands(&mut g, [0.0, 0.0], [1.0, 0.0, 0.0], true, false);
    tick(&mut c, &mut g);
    tick(&mut c, &mut g);
    moved(&mut c, &mut g);
    assert!((pos(&g)[2] - (5.0 - VERTICAL * DT)).abs() < 1e-4);
}

#[test]
fn noclip_holds_a_teleported_body_where_it_lands() {
    let mut g = standing();
    let mut c = Cheats::default();
    set(&mut c, "noclip", json!(true));
    tick(&mut c, &mut g);
    tick(&mut c, &mut g);
    // Between ticks something else moves the body (sim.state.set's
    // teleport, made by the agent's calls before this row): no move back.
    put3(&mut g, BODY + BODY_POSITION, [100.0, -50.0, 80.0]);
    assert!(moved(&mut c, &mut g).is_empty());
    assert!(close(pos(&g), [100.0, -50.0, 80.0]));
    // Held there from now on, gravity and all.
    put3(&mut g, BODY + BODY_POSITION, [100.0, -50.0, 79.9]);
    c.tick(&mut g, &OK).unwrap();
    moved(&mut c, &mut g);
    assert!(close(pos(&g), [100.0, -50.0, 80.0]), "{:?}", pos(&g));
    // Off: nothing more to move.
    set(&mut c, "noclip", json!(false));
    c.tick(&mut g, &OK).unwrap();
    assert!(c.holds(&g).unwrap().is_empty());
}

#[test]
fn noclip_off_drops_you_here_and_rescues_a_stuck_body() {
    let mut g = standing();
    let mut c = Cheats::default();
    set(&mut c, "noclip", json!(true));
    c.tick(&mut g, &OK).unwrap();
    // Fly up into a wall.
    g.put_u8(BODY + BIPED_MODE, MODE_AIRBORNE);
    hands(&mut g, [0.0, 0.0], [1.0, 0.0, 0.0], false, true);
    for _ in 0..30 {
        tick(&mut c, &mut g);
    }
    moved(&mut c, &mut g);
    let inside = pos(&g);
    assert!((inside[2] - (5.0 + VERTICAL)).abs() < 1e-3, "{inside:?}");
    hands(&mut g, [0.0, 0.0], [1.0, 0.0, 0.0], false, false);
    set(&mut c, "noclip", json!(false));
    // Off: the body is left where it is, still shielded.
    let said = c.tick(&mut g, &OK).unwrap();
    assert!(
        said[0].starts_with("cheats: noclip off for player 0"),
        "{said:?}"
    );
    assert!(close(pos(&g), inside));
    assert_eq!(flags(&g) & CANNOT_TAKE_DAMAGE, CANNOT_TAKE_DAMAGE);
    // The physics can't move it (inside the wall): put back on the floor
    // it took off from after half a second, with the game's move.
    let mut rescued = None;
    for i in 0..30 {
        let said = tick(&mut c, &mut g);
        if !said.is_empty() {
            rescued = Some((i, said));
            break;
        }
    }
    let (i, said) = rescued.expect("rescued");
    assert!((13..=16).contains(&i), "after about 0.5 s, not tick {i}");
    assert!(
        said[0].contains("put back at (10.00, 20.00, 5.00)"),
        "{said:?}"
    );
    assert!(close(pos(&g), inside), "moved before the next tick, not after");
    assert_eq!(moved(&mut c, &mut g).len(), 1);
    assert!(close(pos(&g), [10.0, 20.0, 5.0]));
    assert!(close(vel(&g), [0.0; 3]));
    // Once only, and the shield goes when the watch ends.
    g.put_u8(BODY + BIPED_MODE, MODE_GROUND);
    for _ in 0..100 {
        assert!(tick(&mut c, &mut g).is_empty());
    }
    assert!(c.holds(&g).unwrap().is_empty());
    assert_eq!(flags(&g) & CANNOT_TAKE_DAMAGE, 0);
    assert!(!c.busy());
}

#[test]
fn noclip_off_in_the_open_falls_and_a_long_fall_is_caught() {
    let mut g = standing();
    let mut c = Cheats::default();
    set(&mut c, "noclip", json!(true));
    c.tick(&mut g, &OK).unwrap();
    g.put_u8(BODY + BIPED_MODE, MODE_AIRBORNE);
    set(&mut c, "noclip", json!(false));
    c.tick(&mut g, &OK).unwrap();
    // Falling: moving, so not stuck; nothing done for a short drop.
    let mut z = 5.0;
    for _ in 0..10 {
        z -= 0.5;
        put3(&mut g, BODY + BODY_POSITION, [10.0, 20.0, z]);
        assert!(c.tick(&mut g, &OK).unwrap().is_empty());
    }
    // Out of the world: caught 20 units down.
    let mut caught = false;
    for _ in 0..40 {
        z -= 1.0;
        put3(&mut g, BODY + BODY_POSITION, [10.0, 20.0, z]);
        if !c.tick(&mut g, &OK).unwrap().is_empty() {
            caught = true;
            break;
        }
    }
    assert!(caught);
    assert!(z < 5.0 - flight::FALL_RESCUE && z > 5.0 - flight::FALL_RESCUE - 1.5);
    moved(&mut c, &mut g);
    assert!(close(pos(&g), [10.0, 20.0, 5.0]));
}

#[test]
fn fly_takes_off_on_crouch_flies_and_lands_with_crouch() {
    let mut g = standing();
    let mut c = Cheats::default();
    set(&mut c, "fly", json!(true));
    // Standing with nothing pressed: nothing happens.
    c.tick(&mut g, &OK).unwrap();
    assert!(close(pos(&g), [10.0, 20.0, 5.0]));
    assert!(close(vel(&g), [0.0; 3]));
    // A crouch press takes off: a lift off the floor and a climb.
    hands(&mut g, [0.0, 0.0], [1.0, 0.0, 0.0], true, false);
    c.tick(&mut g, &OK).unwrap();
    assert!(close(pos(&g), [10.0, 20.0, 5.0 + TAKEOFF_LIFT]));
    assert!(close(vel(&g), [0.0, 0.0, VERTICAL]));
    // In the air: the velocity is the controls'. The physics moves the
    // body (collision is the game's); fly never writes the position.
    g.put_u8(BODY + BIPED_MODE, MODE_AIRBORNE);
    hands(&mut g, [1.0, 0.0], [1.0, 0.0, 0.0], false, false);
    put3(&mut g, BODY + BODY_POSITION, [11.0, 20.0, 7.0]);
    c.tick(&mut g, &OK).unwrap();
    assert!(close(vel(&g), [CRUISE, 0.0, 0.0]));
    assert!(close(pos(&g), [11.0, 20.0, 7.0]));
    // Nothing pressed: a hover (gravity's pull cancelled each tick).
    hands(&mut g, [0.0, 0.0], [1.0, 0.0, 0.0], false, false);
    put3(&mut g, BODY + BODY_VELOCITY, [0.0, 0.0, -0.5]);
    c.tick(&mut g, &OK).unwrap();
    assert!(close(vel(&g), [0.0; 3]));
    // Not shielded by flying itself.
    assert_eq!(flags(&g) & CANNOT_TAKE_DAMAGE, 0);
    // Crouch sinks to the floor; touching it with crouch held lands.
    hands(&mut g, [0.0, 0.0], [1.0, 0.0, 0.0], true, false);
    c.tick(&mut g, &OK).unwrap();
    assert!(close(vel(&g), [0.0, 0.0, -VERTICAL]));
    g.put_u8(BODY + BIPED_MODE, MODE_GROUND);
    put3(&mut g, BODY + BODY_VELOCITY, [0.0; 3]);
    c.tick(&mut g, &OK).unwrap();
    // Landed: walking is the game's again, and crouch still held does not
    // take off.
    hands(&mut g, [1.0, 0.0], [1.0, 0.0, 0.0], true, false);
    put3(&mut g, BODY + BODY_VELOCITY, [1.0, 0.0, 0.0]);
    for _ in 0..3 {
        c.tick(&mut g, &OK).unwrap();
    }
    assert!(close(vel(&g), [1.0, 0.0, 0.0]));
    // A fresh press does.
    hands(&mut g, [0.0, 0.0], [1.0, 0.0, 0.0], false, false);
    c.tick(&mut g, &OK).unwrap();
    hands(&mut g, [0.0, 0.0], [1.0, 0.0, 0.0], true, false);
    c.tick(&mut g, &OK).unwrap();
    assert!(close(vel(&g), [0.0, 0.0, VERTICAL]));
}

#[test]
fn fly_off_in_the_air_drops_you_shielded_for_the_fall() {
    let mut g = standing();
    let mut c = Cheats::default();
    set(&mut c, "fly", json!(true));
    hands(&mut g, [0.0, 0.0], [1.0, 0.0, 0.0], true, false);
    c.tick(&mut g, &OK).unwrap();
    g.put_u8(BODY + BIPED_MODE, MODE_AIRBORNE);
    hands(&mut g, [0.0, 0.0], [1.0, 0.0, 0.0], false, false);
    c.tick(&mut g, &OK).unwrap();
    set(&mut c, "fly", json!(false));
    put3(&mut g, BODY + BODY_VELOCITY, [0.0, 0.0, -2.0]);
    c.tick(&mut g, &OK).unwrap();
    // The game's fall, untouched, shielded.
    assert!(close(vel(&g), [0.0, 0.0, -2.0]));
    assert_eq!(flags(&g) & CANNOT_TAKE_DAMAGE, CANNOT_TAKE_DAMAGE);
    // Hanging still in the air is not "stuck" for fly: no rescue.
    for _ in 0..100 {
        assert!(c.tick(&mut g, &OK).unwrap().is_empty());
    }
    assert!(close(pos(&g), [10.0, 20.0, 5.0 + TAKEOFF_LIFT]));
    assert_eq!(flags(&g) & CANNOT_TAKE_DAMAGE, 0);
    assert!(!c.busy());
}

#[test]
fn noclip_off_with_fly_on_keeps_you_flying() {
    let mut g = standing();
    let mut c = Cheats::default();
    set(&mut c, "fly", json!(true));
    set(&mut c, "noclip", json!(true));
    c.tick(&mut g, &OK).unwrap();
    g.put_u8(BODY + BIPED_MODE, MODE_AIRBORNE);
    set(&mut c, "noclip", json!(false));
    hands(&mut g, [1.0, 0.0], [1.0, 0.0, 0.0], false, false);
    c.tick(&mut g, &OK).unwrap();
    assert!(close(vel(&g), [CRUISE, 0.0, 0.0]));
}

#[test]
fn flight_leaves_a_unit_in_a_vehicle_alone() {
    let mut g = standing();
    g.put_u32(BODY + BODY_PARENT, 0xe002_0000);
    let mut c = Cheats::default();
    set(&mut c, "noclip", json!(true));
    hands(&mut g, [1.0, 0.0], [1.0, 0.0, 0.0], false, true);
    put3(&mut g, BODY + BODY_VELOCITY, [3.0, 0.0, 0.0]);
    c.tick(&mut g, &OK).unwrap();
    assert!(close(pos(&g), [10.0, 20.0, 5.0]));
    assert!(close(vel(&g), [3.0, 0.0, 0.0]));
    assert_eq!(flags(&g) & CANNOT_TAKE_DAMAGE, 0);
}

#[test]
fn the_noclip_shield_and_god_share_the_flag() {
    // God off while noclip is on: the flag stays until both are done.
    let mut g = standing();
    let mut c = Cheats::default();
    set(&mut c, "god", json!(true));
    set(&mut c, "noclip", json!(true));
    c.tick(&mut g, &OK).unwrap();
    set(&mut c, "god", json!(false));
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(flags(&g) & CANNOT_TAKE_DAMAGE, CANNOT_TAKE_DAMAGE);
    set(&mut c, "noclip", json!(false));
    g.put_u8(BODY + BIPED_MODE, MODE_GROUND);
    for _ in 0..120 {
        c.tick(&mut g, &OK).unwrap();
    }
    assert_eq!(flags(&g) & CANNOT_TAKE_DAMAGE, 0);
}

// ---- hidden from the AI ----

fn unit_flags(g: &FakeGuest) -> u32 {
    g.u32(BODY + UNIT_FLAGS).unwrap()
}

#[test]
fn hidden_sets_the_ai_disregard_flag_and_undoes_only_what_it_set() {
    let mut g = standing();
    g.put_u32(BODY + UNIT_FLAGS, 0x41);
    let mut c = Cheats::default();
    set(&mut c, "hidden", json!(true));
    c.tick(&mut g, &OK).unwrap();
    // The bit ai_disregard sets (0x275160), beside the unit's own flags.
    assert_eq!(unit_flags(&g), 0x41 | AI_DISREGARD);
    // A script clears it (ai_disregard false): set again next tick.
    g.put_u32(BODY + UNIT_FLAGS, 0x41);
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(unit_flags(&g), 0xc1);
    assert!(snapshot_live(&Mutex::new(std::mem::take(&mut c))).is_some());
    let mut c = Cheats::default();
    set(&mut c, "hidden", json!(true));
    g.put_u32(BODY + UNIT_FLAGS, 0x41);
    c.tick(&mut g, &OK).unwrap();
    set(&mut c, "hidden", json!(false));
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(unit_flags(&g), 0x41);
    assert!(!c.busy());
    // A unit a script disregarded already is left disregarded.
    g.put_u32(BODY + UNIT_FLAGS, AI_DISREGARD);
    let mut c = Cheats::default();
    set(&mut c, "hidden", json!(true));
    c.tick(&mut g, &OK).unwrap();
    set(&mut c, "hidden", json!(false));
    c.tick(&mut g, &OK).unwrap();
    assert_eq!(unit_flags(&g), AI_DISREGARD);
    // It changes the simulation: a co-op session refuses it.
    assert_eq!(
        c.set(&json!({"name": "hidden", "value": true}), &co_op(), true)
            .unwrap_err()
            .code,
        code::UNAVAILABLE
    );
}

#[test]
fn snapshots_wait_while_a_cheat_is_on_or_left_to_undo() {
    let c = Mutex::new(Cheats::default());
    assert_eq!(snapshot_live(&c), None);
    lock(&c).god = true;
    assert_eq!(
        snapshot_live(&c).as_deref(),
        Some("a cheat is on or has something to undo")
    );
    // Off, but the unit we flagged is still ours to clear.
    let mut g = standing();
    set(&mut lock(&c), "god", json!(true));
    lock(&c).tick(&mut g, &OK).unwrap();
    set(&mut lock(&c), "god", json!(false));
    assert!(snapshot_live(&c).is_some());
    lock(&c).tick(&mut g, &OK).unwrap();
    assert_eq!(snapshot_live(&c), None);
}

const CLASSIC_SWITCHES: [&str; 8] = [
    "bump_possession",
    "jetpack",
    "medusa",
    "reflexive_damage_effects",
    "super_jump",
    "valhalla",
    "chevy",
    "omnipotent",
];
const ACTIONS: [(&str, Action); 5] = [
    ("teleport_to_camera", Action::TeleportToCamera),
    ("active_camouflage", Action::ActiveCamouflage),
    ("all_weapons", Action::AllWeapons),
    ("all_vehicles", Action::AllVehicles),
    ("all_powerups", Action::AllPowerups),
];

fn entry<'a>(l: &'a Value, name: &str) -> &'a Value {
    l["cheats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap()
}

#[test]
fn the_classic_switches_are_toggles_and_the_commands_are_actions() {
    let mut c = Cheats::default();
    let l = c.list(&OK, true);
    for n in CLASSIC_SWITCHES {
        let e = entry(&l, n);
        assert_eq!(e["kind"], "bool", "{n}");
        assert_eq!(e["value"], json!(false), "{n}");
        assert!(e["label"].as_str().unwrap().len() > 3);
        assert!(!e["about"].as_str().unwrap().is_empty());
    }
    for (n, _) in ACTIONS {
        let e = entry(&l, n);
        assert_eq!(e["kind"], "action", "{n}");
        assert_eq!(e["value"], json!(false), "{n}");
    }
    for n in CLASSIC_SWITCHES {
        let r = c.set(&json!({"name": n, "value": true}), &OK, true).unwrap();
        assert_eq!(entry(&r, n)["value"], json!(true), "{n}");
        assert!(c.any());
        assert!(c.busy());
    }
    assert_eq!(
        c.classic,
        Classic {
            bump_possession: true,
            jetpack: true,
            medusa: true,
            reflexive_damage_effects: true,
            super_jump: true,
            valhalla: true,
            chevy: true,
            omnipotent: true,
        }
    );
    for n in CLASSIC_SWITCHES {
        set(&mut c, n, json!(false));
    }
    assert!(!c.any());
    assert!(!c.classic.any());
    // A switch takes a boolean only.
    assert!(c.set(&json!({"name": "jetpack", "value": 1}), &OK, true).is_err());
}

#[test]
fn an_action_is_queued_once_and_only_in_a_game() {
    let mut c = Cheats::default();
    for (n, a) in ACTIONS {
        // The main menu: refused, not kept.
        let e = c.set(&json!({"name": n, "value": true}), &OK, false).unwrap_err();
        assert_eq!(e.code, code::UNAVAILABLE, "{n}");
        assert!(c.actions.is_empty());
        // A game: queued once, however often it is asked.
        let r = c.set(&json!({"name": n, "value": true}), &OK, true).unwrap();
        assert_eq!(entry(&r, n)["value"], json!(true), "queued: {n}");
        set(&mut c, n, json!(true));
        assert_eq!(c.actions, [a]);
        c.actions.clear();
    }
    // Only `true` runs one; an action is never "on".
    for bad in [json!(false), json!(1), json!("true"), Value::Null] {
        let e = c
            .set(&json!({"name": "all_weapons", "value": bad}), &OK, true)
            .unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS);
    }
    assert!(c.actions.is_empty());
    assert!(!c.any());
    // The order asked is the order run.
    set(&mut c, "all_vehicles", json!(true));
    set(&mut c, "teleport_to_camera", json!(true));
    set(&mut c, "all_vehicles", json!(true));
    assert_eq!(c.actions, [Action::AllVehicles, Action::TeleportToCamera]);
    assert!(c.busy());
}

#[test]
fn the_menu_list_says_why_an_action_cannot_run() {
    let c = Cheats::default();
    let l = c.list(&OK, false);
    for (n, _) in ACTIONS {
        assert_eq!(entry(&l, n)["pending"], json!(PENDING), "{n}");
    }
    // A switch off waits for nothing.
    assert_eq!(entry(&l, "jetpack")["pending"], Value::Null);
    // A refused cheat says that, not that it waits.
    let l = c.list(&co_op(), false);
    for (n, _) in ACTIONS {
        assert_eq!(entry(&l, n)["pending"], Value::Null, "{n}");
        assert_eq!(entry(&l, n)["refused"], json!(policy::CO_OP), "{n}");
    }
}

#[test]
fn a_refused_session_refuses_the_new_cheats_too() {
    let mut c = Cheats::default();
    for n in CLASSIC_SWITCHES.into_iter().chain(ACTIONS.map(|(n, _)| n)) {
        let e = c
            .set(&json!({"name": n, "value": true}), &co_op(), true)
            .unwrap_err();
        assert_eq!(e.code, code::UNAVAILABLE, "{n}");
    }
    assert!(!c.busy());
    // On when the session turns co-op: off, the queue dropped, said.
    set(&mut c, "medusa", json!(true));
    set(&mut c, "all_powerups", json!(true));
    let mut g = game();
    let said = c.tick(&mut g, &co_op()).unwrap();
    assert!(!c.classic.medusa);
    assert!(c.actions.is_empty());
    assert_eq!(said.len(), 2, "{said:?}");
}

#[test]
fn before_the_tick_the_actions_run_once_and_the_switches_are_handed_to_the_scope() {
    let g = game();
    let mut c = Cheats::default();
    let w = c.before_tick(&g, || panic!("nothing asks for the policy")).unwrap();
    assert!(w.is_empty());
    set(&mut c, "jetpack", json!(true));
    set(&mut c, "all_weapons", json!(true));
    set(&mut c, "active_camouflage", json!(true));
    let w = c.before_tick(&g, || OK).unwrap();
    assert_eq!(w.actions, [Action::AllWeapons, Action::ActiveCamouflage]);
    assert_eq!(w.classic, Classic { jetpack: true, ..Classic::default() });
    // One-shots are not replayed; the switch is, every tick.
    let w = c.before_tick(&g, || OK).unwrap();
    assert!(w.actions.is_empty());
    assert!(w.classic.jetpack);
    // Off: nothing is handed over and nothing is left to undo.
    set(&mut c, "jetpack", json!(false));
    let w = c.before_tick(&g, || panic!("nothing asks for the policy")).unwrap();
    assert!(w.is_empty());
    assert!(!c.busy());
}

#[test]
fn before_the_tick_nothing_runs_at_the_menu_or_when_refused() {
    let mut g = game();
    let mut c = Cheats::default();
    set(&mut c, "medusa", json!(true));
    set(&mut c, "all_vehicles", json!(true));
    // A refusal: the queue is dropped and the tick gets no switch.
    let w = c.before_tick(&g, co_op).unwrap();
    assert!(w.is_empty());
    assert!(c.actions.is_empty());
    // The switch stays set (the after-tick hook switches it off), and
    // runs once the refusal is gone.
    assert!(c.classic.medusa);
    let w = c.before_tick(&g, || OK).unwrap();
    assert!(w.classic.medusa);
    // The menus: an action does not outlive its map.
    set(&mut c, "all_weapons", json!(true));
    g.put_u32(GLOBALS + GLOBALS_MODE, 3);
    let w = c.before_tick(&g, || panic!("no game, no policy")).unwrap();
    assert!(w.is_empty());
    assert!(c.actions.is_empty());
    g.put_u32(GLOBALS + GLOBALS_MODE, 1);
    let w = c.before_tick(&g, || OK).unwrap();
    assert!(w.actions.is_empty(), "the action did not survive the menu");
    assert!(w.classic.medusa, "the switch waited");
}

#[test]
fn a_refusal_hands_the_tick_no_switch() {
    let g = game();
    let mut c = Cheats::default();
    set(&mut c, "valhalla", json!(true));
    let w = c.before_tick(&g, || OK).unwrap();
    assert!(w.classic.valhalla);
    // The session starts refusing: no switch, and the queued action is
    // dropped; the scope is ephemeral, so there is nothing to undo.
    set(&mut c, "all_weapons", json!(true));
    let w = c.before_tick(&g, co_op).unwrap();
    assert!(w.actions.is_empty());
    assert!(!w.classic.any());
    assert!(w.is_empty());
}

#[test]
fn the_after_hook_clears_an_action_at_the_menus() {
    let mut g = game();
    let mut c = Cheats::default();
    set(&mut c, "all_powerups", json!(true));
    g.put_u32(GLOBALS + GLOBALS_MODE, 3);
    c.tick(&mut g, &OK).unwrap();
    assert!(c.actions.is_empty());
    assert!(!c.busy());
}

#[test]
fn a_fault_in_an_action_is_logged_as_nothing_done_and_other_errors_go_up() {
    let fault = MemFault { addr: 0x10, len: 4, write: false };
    assert!(matches!(settle(Action::AllWeapons, Ok(Outcome::Done)), Ok(Outcome::Done)));
    assert!(matches!(
        settle(Action::AllWeapons, Err(EntryError::Fault(fault))),
        Ok(Outcome::Nothing(_))
    ));
    assert!(settle(Action::AllWeapons, Err(EntryError::Stalled)).is_err());
}

#[test]
fn what_an_action_did_is_listed_until_it_is_asked_again_or_the_map_changes() {
    let mut c = Cheats::default();
    set(&mut c, "all_powerups", json!(true));
    assert_eq!(entry(&c.list(&OK, true), "all_powerups")["last"], Value::Null);
    // Taken by the tick, run, and said to have done nothing, for a reason.
    let w = c.before_tick(&game(), || OK).unwrap();
    assert_eq!(w.actions, [Action::AllPowerups]);
    c.note(Action::AllPowerups, Outcome::nothing("this map has no powerups"));
    let l = c.list(&OK, true);
    assert_eq!(
        entry(&l, "all_powerups")["last"],
        json!({"done": false, "why": "this map has no powerups"})
    );
    assert_eq!(entry(&l, "all_powerups")["value"], json!(false), "nothing waits");
    // Others are not touched.
    assert_eq!(entry(&l, "all_weapons")["last"], Value::Null);
    // Asked again: the old answer goes until the new one comes.
    set(&mut c, "all_powerups", json!(true));
    assert_eq!(entry(&c.list(&OK, true), "all_powerups")["last"], Value::Null);
    c.note(Action::AllPowerups, Outcome::Done);
    assert_eq!(entry(&c.list(&OK, true), "all_powerups")["last"], json!({"done": true}));
    // Camouflage's two actions share one row: the later of them shows.
    c.note(Action::ActiveCamouflage, Outcome::Done);
    c.note(Action::DisableCamouflage, Outcome::nothing("no player to change"));
    assert_eq!(
        entry(&c.list(&OK, true), "active_camouflage")["last"]["why"],
        json!("no player to change")
    );
    // The map goes: so does what was done on it.
    let mut g = game();
    g.put_u32(GLOBALS + GLOBALS_MODE, 3);
    c.tick(&mut g, &OK).unwrap();
    assert!(c.last.is_empty());
}

#[test]
fn a_networked_host_keeps_the_switches_and_loses_the_commands() {
    let host = || policy::refusals(&policy::Session { sim_mode: Some(4), ..policy::Session::default() });
    let g = game();
    let mut c = Cheats::default();
    set(&mut c, "jetpack", json!(true));
    set(&mut c, "all_vehicles", json!(true));
    let w = c.before_tick(&g, host).unwrap();
    assert!(w.actions.is_empty(), "nothing replicates a command to the guests");
    assert!(c.actions.is_empty());
    assert!(w.classic.jetpack, "the host's simulation is the game");
    // The list says why, for each command and for no switch.
    let l = c.list(&host(), true);
    for (n, _) in ACTIONS {
        assert_eq!(entry(&l, n)["refused"], json!(policy::HOST_COMMAND), "{n}");
    }
    assert_eq!(entry(&l, "jetpack")["refused"], Value::Null);
    let e = c
        .set(&json!({"name": "all_weapons", "value": true}), &host(), true)
        .unwrap_err();
    assert_eq!(e.code, code::UNAVAILABLE);
    assert!(c.set(&json!({"name": "medusa", "value": true}), &host(), true).is_ok());
}

#[test]
fn every_module_list_is_in_the_registered_guest_calls() {
    for list in [powers::GUEST_CALLS, drops::GUEST_CALLS] {
        for a in list {
            assert!(GUEST_CALLS.contains(a), "{a:#x}");
        }
    }
    assert!(GUEST_CALLS.contains(&OBJECT_SET_POSITION));
    assert!(GUEST_CALLS.contains(&guest_layout::points::GAME_TICK.base));
}

#[test]
fn camouflage_takes_true_and_false_and_the_latest_runs() {
    let mut c = Cheats::default();
    // At the main menu neither is kept.
    for v in [true, false] {
        let e = c
            .set(&json!({"name": "active_camouflage", "value": v}), &OK, false)
            .unwrap_err();
        assert_eq!(e.code, code::UNAVAILABLE);
    }
    assert!(c.actions.is_empty());
    // On, then off: only the off runs; then on again: only the on.
    set(&mut c, "active_camouflage", json!(true));
    assert_eq!(c.actions, [Action::ActiveCamouflage]);
    set(&mut c, "active_camouflage", json!(false));
    assert_eq!(c.actions, [Action::DisableCamouflage]);
    set(&mut c, "active_camouflage", json!(false));
    assert_eq!(c.actions, [Action::DisableCamouflage], "asked twice, queued once");
    set(&mut c, "all_weapons", json!(true));
    set(&mut c, "active_camouflage", json!(true));
    assert_eq!(c.actions, [Action::AllWeapons, Action::ActiveCamouflage]);
    // Only a boolean is taken.
    for bad in [json!(1), json!("false"), Value::Null] {
        let e = c
            .set(&json!({"name": "active_camouflage", "value": bad}), &OK, true)
            .unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS);
    }
}

#[test]
fn the_camouflage_row_reports_a_waiting_action_and_no_state_of_its_own() {
    let mut c = Cheats::default();
    let l = c.list(&OK, true);
    assert_eq!(entry(&l, "active_camouflage")["kind"], "action");
    assert_eq!(entry(&l, "active_camouflage")["value"], json!(false));
    for v in [true, false] {
        set(&mut c, "active_camouflage", json!(v));
        assert_eq!(entry(&c.list(&OK, true), "active_camouflage")["value"], json!(true));
        // Taken by the next tick (an action runs once): nothing is left to
        // say, though the camouflage itself may be on.
        let w = c.before_tick(&game(), || OK).unwrap();
        assert_eq!(w.actions, [if v { Action::ActiveCamouflage } else { Action::DisableCamouflage }]);
        assert_eq!(entry(&c.list(&OK, true), "active_camouflage")["value"], json!(false));
    }
    // An action with no off takes true only.
    let e = c
        .set(&json!({"name": "teleport_to_camera", "value": false}), &OK, true)
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

#[test]
fn every_cheat_says_its_reach() {
    let l = Cheats::default().list(&OK, true);
    for (n, r) in [
        ("god", "simulation"),
        ("game_speed", "clock"),
        ("hide_hud", "local"),
        ("jetpack", "simulation"),
        ("all_weapons", "command"),
        ("teleport_to_camera", "command"),
    ] {
        assert_eq!(entry(&l, n)["reach"], r, "{n}");
    }
}

#[test]
fn each_classic_switch_says_what_it_really_does() {
    let l = Cheats::default().list(&OK, true);
    let about = |n: &str| entry(&l, n)["about"].as_str().unwrap().to_owned();
    for (n, words) in [
        ("bump_possession", &["bumps", "no player holds", "takes it over"][..]),
        ("jetpack", &["on foot", "LT + RT", "Boxer B + RT", "steer", "crouch to slow", "H2 movement only", "no dual wielding"]),
        ("medusa", &["actor", "enemy player", "dies"]),
        ("reflexive_damage_effects", &["no local user holds", "first local user"]),
        ("super_jump", &["jump", "four times"]),
        ("valhalla", &["full vitality", "bipeds and vehicles", "0x800"]),
        ("chevy", &["vehicle damage", "zero", "own scaling"]),
        ("omnipotent", &["player deals", "kills", "cannot die"]),
    ] {
        let a = about(n);
        for w in words {
            assert!(a.contains(w), "{n}: {a:?} lacks {w:?}");
        }
    }
    // None is left saying only that it belongs to the classic menu, and no
    // two say the same.
    let all: Vec<String> = CLASSIC_SWITCHES.iter().map(|n| about(n)).collect();
    assert!(all.iter().all(|a| !a.starts_with("classic debug menu switch")));
    let mut sorted = all.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), all.len());
}

#[test]
fn any_agrees_with_every_cheat_that_is_on() {
    let c = Cheats::default();
    assert!(!c.any() && !c.busy() && !c.wants_before());
    // Each switch, the speed and each classic switch alone makes it true,
    // and agrees with the per-name view the list uses.
    for i in ALL {
        let mut c = Cheats::default();
        match i.kind {
            Kind::Action(..) => continue,
            Kind::Speed => c.set(&json!({"name": i.name, "value": 2.0}), &OK, true).unwrap(),
            Kind::Switch => c.set(&json!({"name": i.name, "value": true}), &OK, true).unwrap(),
        };
        assert!(c.any(), "{}", i.name);
        assert!(c.on(i.name), "{}", i.name);
        assert!(ALL.iter().filter(|o| c.on(o.name)).count() == 1, "{}", i.name);
        c.off(i.name);
        assert!(!c.any(), "{}", i.name);
    }
}

#[test]
fn an_unknown_cheat_never_succeeds_and_game_speed_takes_only_its_speeds() {
    let mut c = Cheats::default();
    for name in ["warp", "controller", "", "god ", "Game_Speed"] {
        let e = c.set(&json!({"name": name, "value": true}), &OK, true).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{name:?}");
        let e = c.set(&json!({"name": name, "value": 2.0}), &OK, true).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{name:?}");
    }
    assert!(!c.any() && c.speed == 1.0);
    // A speed is no switch, and a switch no speed.
    assert!(c.set(&json!({"name": "game_speed", "value": true}), &OK, true).is_err());
    assert!(c.set(&json!({"name": "god", "value": 2.0}), &OK, true).is_err());
    assert!(c.set(&json!({"name": "game_speed", "value": 3.0}), &OK, true).is_err());
    assert!(!c.any());
    assert!(classic_flag(&mut Classic::default(), "game_speed").is_none());
}

#[test]
fn the_before_hook_has_something_to_look_at_only_when_something_is_on_or_to_clear() {
    let mut c = Cheats::default();
    assert!(!c.wants_before());
    set(&mut c, "god", json!(true));
    assert!(!c.wants_before(), "god acts after the tick");
    set(&mut c, "jetpack", json!(true));
    assert!(c.wants_before());
    set(&mut c, "jetpack", json!(false));
    assert!(!c.wants_before());
    set(&mut c, "all_weapons", json!(true));
    assert!(c.wants_before());
    // The outcome of an action waits to be cleared with its map.
    let _ = c.before_tick(&game(), || OK).unwrap();
    c.note(Action::AllWeapons, Outcome::Done);
    assert!(c.wants_before());
    let mut g = game();
    g.put_u32(GLOBALS + GLOBALS_MODE, 3);
    let _ = c.before_tick(&g, || panic!("no game, no policy")).unwrap();
    assert!(!c.wants_before());
}

/// A `hold_and_tick` for one classic switch on, up to its first guest call
/// (the game tick, as nothing is held and no action is queued).
fn tick_waiting(reentry: &Arc<AtomicBool>) -> (EntryFuture, Cx) {
    use guest_layout::entry::Regs;
    let cx = Cx::new(Mutex::new(FakeGuest::new()), Regs::default());
    let work = Work {
        classic: Classic { jetpack: true, ..Classic::default() },
        ..Work::default()
    };
    let fut: EntryFuture = Box::pin(hold_and_tick(
        cx.clone(),
        work,
        0,
        Arc::clone(reentry),
        Arc::new(Mutex::new(Cheats::default())),
    ));
    (fut, cx)
}

#[test]
fn a_tick_dropped_while_it_waits_gives_the_row_and_the_scope_back() {
    use guest_layout::entry::{Step, poll};
    let reentry = Arc::new(AtomicBool::new(false));
    let (mut fut, cx) = tick_waiting(&reentry);
    match poll(&mut fut, &cx) {
        Step::Call(c) => assert_eq!(c.target, guest_layout::points::GAME_TICK.base),
        other => panic!("the tick's call was expected, got {other:?}"),
    }
    // The game tick is running: the row stands aside and the ports see the switch.
    assert!(reentry.load(Ordering::SeqCst));
    assert!(sim_game::cheats::active().jetpack);
    drop(fut);
    assert!(!reentry.load(Ordering::SeqCst), "a dropped tick must not silence every later one");
    assert_eq!(sim_game::cheats::active(), sim_game::cheats::Cheats::OFF);
}

#[test]
fn a_tick_that_finishes_or_fails_gives_the_row_and_the_scope_back() {
    use guest_layout::entry::{Regs, Step, poll, resume};
    let reentry = Arc::new(AtomicBool::new(false));
    let (mut fut, cx) = tick_waiting(&reentry);
    assert!(matches!(poll(&mut fut, &cx), Step::Call(_)));
    resume(&cx, Regs::default());
    assert!(matches!(poll(&mut fut, &cx), Step::Done(Ok(_))));
    assert!(!reentry.load(Ordering::SeqCst));
    assert_eq!(sim_game::cheats::active(), sim_game::cheats::Cheats::OFF);
    // A panic unwinding through the standing-aside guard also lets go.
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _aside = Standing::aside(&reentry);
        assert!(reentry.load(Ordering::SeqCst));
        panic!("the tick failed");
    }));
    assert!(r.is_err());
    assert!(!reentry.load(Ordering::SeqCst));
}

#[test]
fn every_about_fits_the_classic_help_without_clipping() {
    // The classic page gives the help 40 columns and three lines; an action's
    // row also adds what it did last time, so its own text stays on two.
    let l = Cheats::default().list(&OK, true);
    for i in ALL {
        let a = entry(&l, i.name)["about"].as_str().unwrap().to_owned();
        let lines = debug_menu::layout::wrap_phrases(&a, debug_menu::layout::CLASSIC_COLS);
        let most = if matches!(i.kind, Kind::Action(..)) { 2 } else { 3 };
        assert!(lines.len() <= most, "{}: {a:?} wraps to {} lines: {lines:?}", i.name, lines.len());
        assert!(!a.contains(';'), "{}: {a:?}", i.name);
    }
}
