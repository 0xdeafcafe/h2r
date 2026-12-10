use std::collections::BTreeSet;
use std::sync::Arc;

use guest_layout::datum::layout;
use guest_layout::testing::FakeGuest;
use serde_json::{Value, json};
use settings::{Def, Store, Value as SettingValue};

use super::method::{answer, parse, set};
use super::*;

fn store() -> Arc<Store> {
    let defs: Vec<&'static Def> = DEFS.iter().collect();
    Arc::new(Store::defaults(&defs))
}

fn int(store: &Store, f: Field) -> i64 {
    store.get(f.def().key).and_then(|v| v.as_int()).unwrap()
}

/// Guest memory with the four slots mapped, none of them in use.
fn slots() -> FakeGuest {
    let mut m = FakeGuest::new();
    m.map(SLOTS & !0xfff, 0x4000);
    for port in 0..PORTS {
        m.put_u32(slot(port) + SLOT_LOCAL_USER, u32::MAX);
    }
    m
}

/// Puts local user 0 on `port`, signed in as `name` (or no profile), with
/// `look` as its profile's appearance.
fn sign_in(m: &mut FakeGuest, port: u32, name: Option<&str>, look: Look) {
    let at = slot(port);
    m.put_u32(at + SLOT_LOCAL_USER, 0);
    m.put_u32(at + SLOT_FLAGS, if name.is_some() { SLOT_SIGNED_IN } else { 0 });
    let mut units = [0u8; NAME_UNITS * 2];
    for (dst, u) in units.chunks_exact_mut(2).zip(name.unwrap_or("").encode_utf16()) {
        dst.copy_from_slice(&u.to_le_bytes());
    }
    m.put(at + SLOT_NAME, &units);
    m.put(at + SLOT_LOOK, &look);
}

fn look_at(m: &FakeGuest, port: u32) -> Look {
    let mut l = [0; 8];
    m.read(slot(port) + SLOT_LOOK, &mut l).unwrap();
    l
}

#[test]
fn the_choices_are_retails_counts_and_indices_with_unique_names() {
    for (table, n) in [(&MODELS[..], 2), (&COLOURS[..], 18), (&FOREGROUNDS[..], 64), (&BACKGROUNDS[..], 32)] {
        assert_eq!(table.len(), n);
        for (i, c) in table.iter().enumerate() {
            assert_eq!(c.value, i as i64, "{}", c.name);
            assert!(!c.label.is_empty());
            assert!(c.name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'), "{}", c.name);
        }
        let names: BTreeSet<_> = table.iter().map(|c| c.name).collect();
        assert_eq!(names.len(), n, "names are unique");
    }
    // The bounds are the game's check's (0x153750): one past each table
    // is refused, the last of each passes.
    assert!(valid([17, 17, 17, 17, 1, 63, 31, 0]));
    assert!(!valid([18, 0, 0, 0, 0, 0, 0, 0]));
    assert!(!valid([0, 0, 0, 0, 4, 0, 0, 0]));
    assert!(!valid([0, 0, 0, 0, 0, 64, 0, 0]));
    assert!(!valid([0, 0, 0, 0, 0, 0, 32, 0]));
    assert!(!valid([0, 0, 0, 0, 0, 0, 0, 16]));
    assert_eq!(COLOURS[10].label, "Cobalt");
    assert_eq!(FOREGROUNDS[63].label, "Number 9");
    assert_eq!(BACKGROUNDS[31].label, "Left and Right");
}

#[test]
fn every_field_has_a_setting_a_byte_and_a_name() {
    let bytes: BTreeSet<usize> = FIELDS.iter().map(|f| f.byte()).collect();
    assert_eq!(bytes, (0..7).collect(), "the flags byte (7) is never a field");
    for f in FIELDS {
        assert_eq!(f.def().key, format!("appearance.{}", f.name()));
        assert_eq!(Field::by_name(f.name()), Some(f));
        assert_eq!(f.def().default, SettingValue::Int(0), "retail's fallback is a zeroed block");
    }
    assert_eq!(Field::Model.applies(), Applies::NextSpawn);
    assert!(FIELDS[1..].iter().all(|f| f.applies() == Applies::Now));
    assert_eq!(
        DEFS.iter().map(|d| d.label).collect::<Vec<_>>(),
        [
            "Player Model",
            "Primary Player Color",
            "Secondary Player Color",
            "Primary Emblem Color",
            "Secondary Emblem Color",
            "Emblem Foreground",
            "Emblem Background",
        ]
    );
    assert!(crate::setting_defs::ALL.iter().any(|d| d.key == "appearance.emblem_background"));
}

#[test]
fn a_look_reads_as_names() {
    assert_eq!(
        look_json([2, 1, 10, 0, 1, 12, 14, 3]),
        json!({
            "model": "elite", "primary": "red", "secondary": "steel",
            "emblem_primary": "cobalt", "emblem_secondary": "white",
            "emblem_foreground": "jolly_roger", "emblem_background": "circle",
        })
    );
    // 0xff ("none") passes the game's check but is no choice: its number.
    assert_eq!(look_json([0xff, 0, 0, 0, 0, 0, 0, 0])["primary"], json!(255));
}

#[test]
fn the_local_slot_is_local_user_zeros() {
    let mut m = slots();
    assert_eq!(local_slot(&m).unwrap(), None);
    sign_in(&mut m, 1, Some("afr"), [2, 1, 3, 4, 1, 5, 6, 0]);
    assert_eq!(
        local_slot(&m).unwrap(),
        Some(Slot {
            port: 1,
            profile: Some("afr".into()),
            look: [2, 1, 3, 4, 1, 5, 6, 0]
        })
    );
    sign_in(&mut m, 1, None, [0; 8]);
    assert_eq!(local_slot(&m).unwrap().unwrap().profile, None);
}

fn unset() -> [Wanted; 7] {
    [Wanted { value: 0, set: false }; 7]
}

#[test]
fn a_new_slot_gives_unset_fields_and_takes_set_ones() {
    let mut t = Tracker::default();
    let s = Slot {
        port: 0,
        profile: Some("afr".into()),
        look: [2, 1, 3, 4, 1, 5, 6, 9],
    };
    let mut w = unset();
    w[Field::Secondary as usize] = Wanted { value: 11, set: true };
    let st = step(&mut t, Some(&s), &w);
    // Never set: the profile's values come into the settings.
    assert_eq!(
        st.adopt,
        [
            (Field::Model, 1),
            (Field::Primary, 2),
            (Field::EmblemPrimary, 3),
            (Field::EmblemSecondary, 4),
            (Field::EmblemForeground, 5),
            (Field::EmblemBackground, 6),
        ]
    );
    // Set: written over the profile's, the flags byte kept.
    assert_eq!(st.write, Some([2, 11, 3, 4, 1, 5, 6, 9]));
}

#[test]
fn the_games_own_change_is_taken_and_a_setting_change_is_written() {
    let mut t = Tracker::default();
    let mut s = Slot {
        port: 0,
        profile: Some("afr".into()),
        look: [0; 8],
    };
    assert_eq!(step(&mut t, Some(&s), &unset()), Step::default());
    // Retail's Appearance screen sets the primary to red: taken, nothing
    // written back.
    s.look[0] = 2;
    let st = step(&mut t, Some(&s), &unset());
    assert_eq!(st, Step { adopt: vec![(Field::Primary, 2)], write: None });
    // The settings now hold it: the next tick does nothing.
    let mut w = unset();
    w[Field::Primary as usize].value = 2;
    assert_eq!(step(&mut t, Some(&s), &w), Step::default());
    // A row sets the emblem background: written at the next tick.
    w[Field::EmblemBackground as usize] = Wanted { value: 14, set: true };
    let st = step(&mut t, Some(&s), &w);
    assert_eq!(st.write, Some([2, 0, 0, 0, 0, 0, 14, 0]));
    assert!(st.adopt.is_empty());
    // Once the slot holds it, nothing more.
    s.look = st.write.unwrap();
    assert_eq!(step(&mut t, Some(&s), &w), Step::default());
}

#[test]
fn a_sign_in_puts_the_set_fields_over_the_loaded_profile() {
    let mut t = Tracker::default();
    let mut w = unset();
    w[Field::Model as usize] = Wanted { value: 1, set: true };
    let none = Slot { port: 0, profile: None, look: [0; 8] };
    assert_eq!(step(&mut t, Some(&none), &w).write, Some([0, 0, 0, 0, 1, 0, 0, 0]));
    // The profile's load writes its own block: another profile, so the
    // set model wins again rather than being taken as a change.
    let chief = Slot {
        port: 0,
        profile: Some("Chief".into()),
        look: [5, 5, 5, 5, 0, 0, 0, 0],
    };
    let st = step(&mut t, Some(&chief), &w);
    assert_eq!(st.write, Some([5, 5, 5, 5, 1, 0, 0, 0]));
    // Losing the slot forgets it.
    assert_eq!(step(&mut t, None, &w), Step::default());
    assert_eq!(t, Tracker::default());
}

#[test]
fn a_look_the_game_would_refuse_is_never_written() {
    let mut t = Tracker::default();
    let s = Slot { port: 0, profile: None, look: [0, 0, 0, 0, 0, 0, 0, 0x20] };
    let mut w = unset();
    w[Field::Primary as usize] = Wanted { value: 2, set: true };
    assert_eq!(step(&mut t, Some(&s), &w).write, None);
    // A value that is none of retail's choices is not taken either.
    let s = Slot { port: 0, profile: Some("x".into()), look: [0xff, 0, 0, 0, 0, 0, 0, 0] };
    assert!(step(&mut Tracker::default(), Some(&s), &unset()).adopt.is_empty());
}

#[test]
fn the_feature_keeps_the_store_and_the_slot_together() {
    let st = store();
    let shared = Shared::new(Arc::clone(&st));
    let mut m = slots();
    sign_in(&mut m, 2, Some("afr"), [2, 1, 3, 4, 1, 5, 6, 0]);
    // First look: the profile's values are taken, and that is not a
    // player's choice.
    assert_eq!(shared.tick(&m), None);
    assert_eq!(int(&st, Field::Primary), 2);
    assert_eq!(int(&st, Field::Model), 1);
    assert!(shared.wanted().iter().all(|w| !w.set));
    // A player's change (a menu row's settings.set): written and published
    // on port 2.
    st.set(Field::Primary.def().key, SettingValue::Int(11)).unwrap();
    assert!(shared.wanted()[Field::Primary as usize].set);
    let (target, look) = shared.tick(&m).expect("a write");
    let Target::Slot(port) = target else { panic!("{target:?}") };
    assert_eq!((port, look), (2, [11, 1, 3, 4, 1, 5, 6, 0]));
    m.put(slot(port) + SLOT_LOOK, &look[..7]);
    assert_eq!(shared.tick(&m), None);
    assert_eq!(look_at(&m, 2), [11, 1, 3, 4, 1, 5, 6, 0]);
    // Another profile signs in: the chosen primary stays, the rest are its.
    sign_in(&mut m, 2, Some("Chief"), [0; 8]);
    assert_eq!(shared.tick(&m), Some((Target::Slot(2), [11, 0, 0, 0, 0, 0, 0, 0])));
    assert_eq!(int(&st, Field::Model), 0);
}

#[test]
fn a_set_names_fields_by_name_and_values_by_name_or_number() {
    assert!(parse(&Value::Null).unwrap().is_empty());
    assert_eq!(
        parse(&json!({"primary": "red", "model": 1, "emblem_foreground": "number_9"})).unwrap(),
        [(Field::Model, 1), (Field::Primary, 2), (Field::EmblemForeground, 63)]
    );
    let e = parse(&json!({"hat": 1})).unwrap_err();
    assert!(e.message.contains("not a field") && e.message.contains("emblem_background"), "{}", e.message);
    let e = parse(&json!({"primary": "mauve"})).unwrap_err();
    assert!(e.message.contains("primary"), "{}", e.message);
    assert!(parse(&json!({"emblem_background": 32})).is_err());
    assert!(parse(&json!({"model": 2})).is_err(), "the screen offers two models");
    assert!(parse(&json!([1])).is_err());

    let st = store();
    assert_eq!(set(&st, &[(Field::Primary, 2), (Field::Model, 0)]).unwrap(), ["primary"]);
    assert_eq!(int(&st, Field::Primary), 2);
}

/// Guest memory with a slot, a player of local user 0, and globals whose
/// colour block holds made-up colours.
fn game() -> FakeGuest {
    let mut m = slots();
    sign_in(&mut m, 0, Some("afr"), [2, 1, 10, 0, 1, 12, 14, 0]);
    // The players array: element 0 a remote player, element 1 ours.
    const HEADER: u32 = 0x1000_0000;
    const DATA: u32 = 0x1000_1000;
    let players = guest_layout::global::PLAYERS.base;
    m.map(players & !0xfff, 0x1000).put_u32(players, HEADER);
    m.map(HEADER, 0x2000)
        .put_u32(HEADER + layout::ELEMENT_SIZE, 0x21c)
        .put_u32(HEADER + layout::HIGH_WATER, 2)
        .put_u32(HEADER + layout::DATA, DATA)
        .put_u16(DATA, 0xe001)
        .put_u16(DATA + 0x28, 0xffff)
        .put_u16(DATA + 0x21c, 0xe002)
        .put_u16(DATA + 0x21c + 0x28, 0)
        .put(DATA + 0x21c + PLAYER_LOOK, &[3, 1, 10, 0, 0, 12, 14, 0]);
    // The globals: two made-up colours.
    const GLOBALS: u32 = 0x2000_0000;
    let tag = crate::campaigns::GLOBALS_TAG;
    m.map(tag & !0xfff, 0x1000).put_u32(tag, GLOBALS);
    m.map(GLOBALS, 0x2000)
        .put_u32(GLOBALS + GLOBALS_COLOURS, 2)
        .put_u32(GLOBALS + GLOBALS_COLOURS + 4, GLOBALS + 0x1000)
        .put_f32(GLOBALS + 0x1000, 1.0)
        .put_f32(GLOBALS + 0x1004, 0.5)
        .put_f32(GLOBALS + 0x1008, 0.0)
        .put_f32(GLOBALS + 0x100c, 0.0)
        .put_f32(GLOBALS + 0x1010, 0.0)
        .put_f32(GLOBALS + 0x1014, 1.0);
    m
}

#[test]
fn the_answer_holds_the_settings_the_profile_and_the_living_player() {
    let st = store();
    let shared = Shared::new(Arc::clone(&st));
    let m = game();
    st.set(Field::Primary.def().key, SettingValue::Int(2)).unwrap();
    let a = answer(&shared, &m, true);
    let primary = &a["fields"][1];
    assert_eq!(primary["field"], "primary");
    assert_eq!(primary["key"], "appearance.primary");
    assert_eq!(primary["label"], "Primary Player Color");
    assert_eq!((primary["value"].clone(), primary["name"].clone(), primary["text"].clone()), (json!(2), json!("red"), json!("Red")));
    assert_eq!(primary["set"], true);
    assert_eq!(primary["applies"], "now");
    assert_eq!(a["fields"][0]["applies"], "next_spawn");
    assert_eq!(a["fields"][0]["set"], false);
    assert_eq!(a["profile"]["port"], 0);
    assert_eq!(a["profile"]["name"], "afr");
    assert_eq!(a["profile"]["look"]["emblem_background"], "circle");
    // The slot holds more than the settings' defaults: pending.
    assert_eq!(a["pending"], true);
    assert_eq!(a["live"]["player"], "player.1");
    assert_eq!(a["live"]["look"]["primary"], "orange");
    assert_eq!(a["live"]["look"]["model"], "spartan");
    assert_eq!(a["colours"].as_array().unwrap().len(), 18);
    assert_eq!(a["colours"][0]["rgb"], json!([255, 128, 0]));
    assert_eq!(a["colours"][1]["rgb"], json!([0, 0, 255]));
    assert_eq!(a["colours"][2]["rgb"], Value::Null, "only the map's colours have RGB");
    assert_eq!(a["colours"][17]["label"], "Tan");
    assert_eq!(a["feature"], true);
    assert!(a.get("note").is_none());
    // With nothing in memory: no slot, no player, no RGB.
    let off = answer(&shared, &FakeGuest::new(), false);
    assert_eq!((off["profile"].clone(), off["live"].clone(), off["pending"].clone()), (Value::Null, Value::Null, json!(false)));
    assert!(off["note"].as_str().unwrap().contains("off"));
}

/// A level boot: the player of local user 0 is alive, and no slot is in
/// use (nobody is signed in on any port).
fn level_boot() -> FakeGuest {
    let mut m = game();
    m.put_u32(slot(0) + SLOT_LOCAL_USER, u32::MAX);
    m.put_u32(slot(0) + SLOT_FLAGS, 0);
    m
}

#[test]
fn with_no_slot_the_settings_go_to_the_living_player_through_the_apply() {
    let st = store();
    let shared = Shared::new(Arc::clone(&st));
    let mut m = level_boot();
    assert_eq!(local_slot(&m).unwrap(), None);
    let (index, addr, live) = live_player(&m).unwrap().expect("our player");
    assert_eq!((index, live), (1, [3, 1, 10, 0, 0, 12, 14, 0]));
    // Nothing chosen: the player's look is taken, and nothing is written.
    assert_eq!(shared.tick(&m), None);
    assert_eq!(int(&st, Field::Primary), 3);
    assert!(shared.wanted().iter().all(|w| !w.set));
    // The model and a colour are chosen: written to the player, the rest
    // kept as it is.
    st.set(Field::Model.def().key, SettingValue::Int(1)).unwrap();
    st.set(Field::Primary.def().key, SettingValue::Int(11)).unwrap();
    let want = [11, 1, 10, 0, 1, 12, 14, 0];
    assert_eq!(shared.tick(&m), Some((Target::Player { index, addr }, want)));
    assert!(valid(want), "only a look the game's check passes is written");
    // The apply (`0x14be90`) makes the player's active look the settings';
    // the next tick has nothing to do and the answer follows.
    m.put(addr + PLAYER_LOOK, &want[..7]);
    assert_eq!(shared.tick(&m), None);
    let a = answer(&shared, &m, true);
    assert_eq!(a["profile"], Value::Null);
    assert_eq!(a["live"]["look"]["model"], "elite");
    assert_eq!(a["live"]["look"]["primary"], "blue");
    assert_eq!(a["pending"], false);
}

#[test]
fn with_no_slot_a_look_the_session_puts_back_is_written_again_not_taken() {
    let st = store();
    let shared = Shared::new(Arc::clone(&st));
    let mut m = level_boot();
    let (index, addr, _) = live_player(&m).unwrap().unwrap();
    st.set(Field::Model.def().key, SettingValue::Int(1)).unwrap();
    let first = shared.tick(&m).expect("a write");
    assert_eq!(first.0, Target::Player { index, addr });
    // The player takes the look, then the session puts the old one back:
    // the setting is the player's choice, so it is written again and stays.
    m.put(addr + PLAYER_LOOK, &[3, 1, 10, 0, 1, 12, 14, 0]);
    assert_eq!(shared.tick(&m), None);
    m.put(addr + PLAYER_LOOK, &[3, 1, 10, 0, 0, 12, 14, 0]);
    assert_eq!(shared.tick(&m), Some(first));
    assert_eq!(int(&st, Field::Model), 1);
}

#[test]
fn with_no_slot_a_look_the_check_refuses_is_never_written() {
    let st = store();
    let shared = Shared::new(Arc::clone(&st));
    let mut m = level_boot();
    let (_, addr, _) = live_player(&m).unwrap().unwrap();
    // The flags byte is out of range: the whole look would fail `0x153750`.
    m.put(addr + PLAYER_LOOK, &[0, 0, 0, 0, 0, 0, 0, 0x20]);
    st.set(Field::Primary.def().key, SettingValue::Int(2)).unwrap();
    assert_eq!(shared.tick(&m), None);
}

#[test]
fn with_no_slot_and_no_player_there_is_nothing_to_do() {
    let st = store();
    let shared = Shared::new(Arc::clone(&st));
    st.set(Field::Primary.def().key, SettingValue::Int(2)).unwrap();
    assert_eq!(shared.tick(&slots()), None);
    assert_eq!(shared.tick(&FakeGuest::new()), None);
}

#[test]
fn a_slot_wins_over_the_player_when_there_is_one() {
    let st = store();
    let shared = Shared::new(Arc::clone(&st));
    let m = game();
    st.set(Field::Primary.def().key, SettingValue::Int(11)).unwrap();
    let (target, _) = shared.tick(&m).expect("a write");
    assert_eq!(target, Target::Slot(0));
}
