//! The sandbox table: parse, path rows, character rows, resolution and
//! the swap, on invented stores and on the two shipped files
//! (docs/games/h1/asset-store.md, slice 2).

use std::collections::BTreeSet;

use map::FourCC;
use tags::repo::TagKey;

use vfs::level_map::Mix;

use crate::sandbox::{CharSwap, Elite, Error, Game, GlobalSheets, Resolved, Sandbox, Swap, Vitality, resolve};

const H2: &str = include_str!("../../../../content/core/sandboxes/halo2.sandbox.yaml");
const H1: &str = include_str!("../../../../content/halo1/sandboxes/halo1.sandbox.yaml");
const H3: &str = include_str!("../../../../content/halo3/sandboxes/halo3.sandbox.yaml");
const EVOLVED: &str = include_str!("../../../../content/campaign-evolved/sandboxes/campaign-evolved.sandbox.yaml");

#[test]
fn campaign_evolved_visuals_use_source_hands_host_routes_and_refit_weapon_hud_zoom() {
    campaign_evolved_game::register();
    let sandboxes = || vec![
        Sandbox::parse("halo2.sandbox.yaml", H2).unwrap(),
        Sandbox::parse("campaign-evolved.sandbox.yaml", EVOLVED).unwrap(),
    ];
    let held: BTreeSet<_> = sandboxes().iter().flat_map(|s| s.named()).map(|(_, key)| key).collect();
    let mut resolved = resolve(sandboxes(), &held).unwrap();
    let selection = Mix { gameplay: "halo2".into(), physics: "halo2".into(), characters: "halo2".into(),
        ..mix("halo2", "campaign-evolved", "halo2", "campaign-evolved") };
    resolved.add_mix(&selection).unwrap();
    let target = resolved.get(&selection.id()).unwrap();
    assert_eq!(target.movement.word(), "halo2");
    assert_eq!(target.health.word(), "halo2");
    assert!(target.player_multiplayer.path.starts_with("campaign-evolved\\"));
    let source_hands = k("mode", r"campaign-evolved\objects\characters\spartans\fp\fp");
    assert_eq!(target.player_arms, Some(source_hands.clone()));
    assert_eq!(target.player_campaign_arms, Some(source_hands));
    assert_eq!(target.roles["vehicle.warthog"], resolved.get("halo2").unwrap().roles["vehicle.warthog"]);
    let steps = crate::facets::resolve(&resolved, target, true).unwrap();
    for role in ["weapon.rifle.automatic", "weapon.pistol", "weapon.shotgun", "weapon.sniper"] {
        let step = steps.iter().find(|step| step.role == role && step.facet == "weapon.hud").unwrap();
        assert!(step.rung.fills(), "{role} must normalize source zoom through the HUD ladder");
        assert_eq!(step.home, "halo2");
        assert!(step.donor.as_ref().unwrap().path.starts_with("objects\\"));
    }
    let no_players: BTreeSet<_> = held.into_iter().filter(|key| !key.path.starts_with(r"campaign-evolved\objects\characters\")).collect();
    let absent = resolve(sandboxes(), &no_players).unwrap();
    assert!(absent.get("campaign-evolved").is_none());
    assert!(absent.unoffered.iter().any(|id| id == "campaign-evolved"));
}

/// The registered game a sandbox word names (`crate::register_games`).
fn game(word: &str) -> Game {
    Game::named(word).unwrap()
}

fn k(group: &str, path: &str) -> TagKey {
    TagKey::new(group.parse::<FourCC>().unwrap(), path)
}

fn shipped() -> Vec<Sandbox> {
    vec![
        Sandbox::parse("halo2.sandbox.yaml", H2).unwrap(),
        Sandbox::parse("halo1.sandbox.yaml", H1).unwrap(),
    ]
}

/// A store holding every tag the shipped files name.
fn full_store() -> BTreeSet<TagKey> {
    shipped().iter().flat_map(|s| s.named()).map(|(_, k)| k).collect()
}

/// Two small invented sandboxes: one weapon role with a precision row,
/// one vehicle with an `also`, a dropped item, one cast, an alias.
fn small() -> Vec<Sandbox> {
    let a = r"
sandbox: aa
name: A
prefix: ''
health: halo2
hud: halo2
player:
  multiplayer: { group: bipd, path: 'a\mp' }
  campaign:    { group: bipd, path: 'a\camp' }
roles:
  rifle:  { group: weap, path: 'a\smg', precision: 'a\br' }
  gone:   none
  extra:  { group: weap, path: 'a\extra' }
  car:    { group: vehi, path: 'a\car' }
characters:
  elite:  { biped: 'a\elite', char: 'a\ai\elite' }
  brute:  { biped: 'a\brute', char: 'a\ai\brute' }
  fly:    { biped: 'a\fly' }
starting: [rifle]
keep: [scripted]
";
    let b = r"
sandbox: bb
name: B
prefix: 'b\'
health: halo1
hud: halo1
player:
  multiplayer: { group: bipd, path: 'b\mp' }
  campaign:    { group: bipd, path: 'b\camp' }
roles:
  rifle:  { group: weap, path: 'b\ar' }
  gone:   { group: eqip, path: 'b\pack' }
  car:    { group: vehi, path: 'b\car', also: ['b\car_mp'] }
characters:
  elite:  { biped: 'b\elite' }
  fly:    none
aliases:
  extra: rifle
  brute: elite
";
    vec![
        Sandbox::parse("a.sandbox.yaml", a).unwrap(),
        Sandbox::parse("b.sandbox.yaml", b).unwrap(),
    ]
}

fn small_store() -> BTreeSet<TagKey> {
    small().iter().flat_map(|s| s.named()).map(|(_, k)| k).collect()
}

fn small_resolved() -> Resolved {
    resolve(small(), &small_store()).unwrap()
}

#[test]
fn sandbox_shipped_files_parse() {
    let set = shipped();
    assert_eq!(set[0].id, "halo2");
    assert_eq!(set[1].id, "halo1");
    for s in &set {
        assert!(!s.roles.is_empty() && !s.characters.is_empty());
        for (row, key) in s.named() {
            assert!(key.path.starts_with(&s.prefix), "{row}: {key}");
            assert!(!key.path.contains('/') && !key.path.ends_with(&format!(".{}", key.group)), "{row}");
        }
    }
}

#[test]
fn campaign_seat_modes_follow_the_rider_even_under_other_gameplay() {
    let set = shipped3();
    let seats = |bipeds: &str, gameplay: &str| {
        set.compose(&Mix {
            gameplay: gameplay.into(),
            ..mix("halo1", "halo1", "halo1", bipeds)
        }).unwrap().campaign_seats
    };
    for rider in ["halo2", "halo3"] {
        let aliases = seats(rider, "halo1");
        assert_eq!(aliases["pelican_p_l01"], "pelican_p_l05");
        assert_eq!(aliases["pelican_p_r01"], "pelican_p_r05");
    }
    assert_eq!(seats("halo3", "halo1")["c_turret_ap_d"], "turret_g");
    assert!(!seats("halo2", "halo3").contains_key("c_turret_ap_d"));
    assert!(seats("halo1", "halo2").is_empty());
}

#[test]
fn sandbox_shipped_files_cover_each_others_roles() {
    let r = resolve(shipped(), &full_store()).unwrap();
    // Every role of each file has a row, an alias or `none` in the other.
    r.complete().unwrap();
}

#[test]
fn sandbox_a_role_missing_from_the_other_file_is_a_build_error() {
    let mut set = shipped();
    set[1].roles.shift_remove("weapon.energy.sword");
    let r = resolve(set, &full_store()).unwrap();
    let e = r.complete().unwrap_err();
    assert_eq!(
        e,
        Error::NoRow {
            role: "weapon.energy.sword".into(),
            file: "halo1.sandbox.yaml".into()
        }
    );
    let text = e.to_string();
    assert!(text.contains("weapon.energy.sword") && text.contains("halo1.sandbox.yaml"));
}

#[test]
fn sandbox_shipped_rows_swap_as_the_words_tables_did() {
    let r = resolve(shipped(), &full_store()).unwrap();
    let h1_ar = k("weap", r"halo1\weapons\assault rifle\assault rifle");
    assert_eq!(
        r.object("halo2", &h1_ar, false).unwrap(),
        Swap::Replace { key: k("weap", r"objects\weapons\rifle\smg\smg"), variant: None }
    );
    assert_eq!(
        r.object("halo2", &h1_ar, true).unwrap(),
        Swap::Replace {
            key: k("weap", r"objects\weapons\rifle\battle_rifle\battle_rifle"),
            variant: None
        }
    );
    let mp_hog = k("vehi", r"halo1\vehicles\rwarthog\rwarthog");
    assert_eq!(
        r.object("halo2", &mp_hog, false).unwrap(),
        Swap::Replace {
            key: k("vehi", r"objects\vehicles\warthog\warthog"),
            variant: Some("gauss".into())
        }
    );
    // A collection entry's variant picks the role among those naming one
    // tag: Halo 2's warthog is the plain warthog, with `gauss` the rocket one.
    let h2_hog = k("vehi", r"objects\vehicles\warthog\warthog");
    assert_eq!(
        r.object_variant("halo1", &h2_hog, false, None).unwrap(),
        Swap::Replace { key: k("vehi", r"halo1\vehicles\warthog\warthog"), variant: None }
    );
    assert_eq!(
        r.object_variant("halo1", &h2_hog, false, Some("gauss")).unwrap(),
        Swap::Replace { key: k("vehi", r"halo1\vehicles\rwarthog\rwarthog"), variant: None }
    );
    assert_eq!(
        r.object_variant("halo1", &h2_hog, false, Some("")).unwrap(),
        r.object_variant("halo1", &h2_hog, false, None).unwrap(),
        "an empty variant is none"
    );
    assert_eq!(
        r.object_variant("halo1", &h2_hog, false, Some("other")).unwrap(),
        r.object_variant("halo1", &h2_hog, false, None).unwrap(),
        "a variant no row carries falls to the first role"
    );
    // Halo 2's battle rifle in Halo 1 is the assault rifle (an alias).
    let br = k("weap", r"objects\weapons\rifle\battle_rifle\battle_rifle");
    assert_eq!(
        r.object("halo1", &br, false).unwrap(),
        Swap::Replace { key: k("weap", r"halo1\weapons\assault rifle\assault rifle"), variant: None }
    );
    // Health packs have no Halo 2 item.
    let pack = k("eqip", r"halo1\powerups\health pack");
    assert_eq!(r.object("halo2", &pack, false).unwrap(), Swap::Drop);
    // Scenery fills no role: itself.
    let rock = k("scen", r"halo1\scenery\rock");
    assert_eq!(r.object("halo2", &rock, false).unwrap(), Swap::Itself);
}

#[test]
fn sandbox_path_row_missing_from_store_is_dropped_and_named() {
    let mut store = small_store();
    store.remove(&k("weap", r"a\br"));
    let r = resolve(small(), &store).unwrap();
    assert_eq!(
        r.unavailable,
        vec![("a.sandbox.yaml".into(), "roles.rifle.precision".into(), k("weap", r"a\br"))]
    );
    let mut store = small_store();
    store.remove(&k("weap", r"b\ar"));
    let r = resolve(small(), &store).unwrap();
    assert!(r.unavailable.iter().any(|(_, row, _)| row == "roles.rifle"), "{:?}", r.unavailable);
}

#[test]
fn sandbox_a_shipped_path_absent_from_the_store_drops_its_row() {
    // A disc-only store has no Custom Edition rocket Warthog: the sandbox is
    // still offered, the row named, and a placed object of that role takes
    // the build error for a role with no row.
    let mut store = full_store();
    let gone = k("vehi", r"halo1\vehicles\rwarthog\rwarthog");
    assert!(store.remove(&gone));
    let r = resolve(shipped(), &store).unwrap();
    assert!(r.get("halo1").is_some());
    assert_eq!(
        r.unavailable,
        vec![("halo1.sandbox.yaml".into(), "roles.vehicle.warthog.rocket".into(), gone)]
    );
}

#[test]
fn sandbox_halo1_keeps_the_ai_sword_out_of_the_starting_weapon_list() {
    let h2_sword = k("weap", r"objects\weapons\melee\energy_blade\energy_blade");
    let h1_sword = k("weap", r"halo1\weapons\energy sword\energy sword");
    let rifle = k("weap", r"halo1\weapons\plasma rifle\plasma rifle");
    let player = Swap::Replace { key: rifle.clone(), variant: None };
    let mut r = resolve(shipped(), &full_store()).unwrap();
    // Blood Gulch takes the Halo 2 multiplayer globals. A list that
    // already refers to the converted item needs the same treatment.
    assert_eq!(r.list_entry("halo1", &h2_sword).unwrap(), player);
    assert_eq!(r.list_entry("halo1", &h1_sword).unwrap(), player);
    assert_eq!(r.object("halo1", &h1_sword, false).unwrap(), Swap::Itself);
    assert_eq!(r.object("halo1", &h2_sword, false).unwrap(), Swap::Replace { key: h1_sword.clone(), variant: None });
    assert_eq!(r.list_entry("halo2", &h2_sword).unwrap(), Swap::Itself);
    assert_eq!(r.list_entry("halo1", &k("weap", r"custom\alternate")).unwrap(), Swap::Itself);

    // In a mixed build only the weapons axis changes this list.
    let h1 = mix("halo2", "halo1", "halo2", "halo2");
    let h2 = mix("halo1", "halo2", "halo1", "halo1");
    r.add_mix(&h1).unwrap();
    r.add_mix(&h2).unwrap();
    assert_eq!(r.list_entry(&h1.id(), &h2_sword).unwrap(), player);
    assert_eq!(r.list_entry(&h2.id(), &h2_sword).unwrap(), Swap::Itself);

    // A multiplayer-only import may lack the campaign item. Conversely
    // the absence of the player item must never offer the AI one.
    let mut store = full_store();
    assert!(store.remove(&h1_sword));
    let r = resolve(shipped(), &store).unwrap();
    assert_eq!(r.list_entry("halo1", &h2_sword).unwrap(), player);
    let mut store = full_store();
    assert!(store.remove(&rifle));
    let r = resolve(shipped(), &store).unwrap();
    assert_eq!(r.list_entry("halo1", &h2_sword).unwrap(), Swap::Drop);
}

#[test]
fn sandbox_a_list_entry_of_a_dropped_row_leaves_the_list_and_a_placement_still_fails() {
    // Halo 2's multiplayer globals list the Wraith; a store whose Halo 1
    // Wraith did not convert drops halo1's row. The globals' list entry
    // leaves the list; a placed Wraith is still the build error.
    let mut store = full_store();
    let gone = k("vehi", r"halo1\vehicles\wraith\wraith");
    assert!(store.remove(&gone));
    let r = resolve(shipped(), &store).unwrap();
    let h2_wraith = k("vehi", r"objects\vehicles\wraith\wraith");
    assert_eq!(r.list_entry("halo1", &h2_wraith).unwrap(), Swap::Drop);
    assert!(matches!(r.object("halo1", &h2_wraith, false), Err(Error::NoRow { .. })));
    let h2_ghost = k("vehi", r"objects\vehicles\ghost\ghost");
    assert_eq!(r.list_entry("halo1", &h2_ghost).unwrap(), r.object("halo1", &h2_ghost, false).unwrap());
}

/// A sandbox whose player unit the store lacks is not offered, the row
/// named; the others still resolve (a Halo 3 store with items and no
/// biped yet).
#[test]
fn sandbox_a_missing_player_unit_unoffers_only_its_sandbox() {
    let mut store = full_store();
    let gone = k("bipd", r"halo1\characters\cyborg_mp\cyborg_mp");
    assert!(store.remove(&gone));
    let r = resolve(shipped(), &store).unwrap();
    assert_eq!(r.unoffered, vec!["halo1".to_string()]);
    assert!(r.get("halo1").is_none() && r.get("halo2").is_some());
    assert_eq!(r.unavailable, vec![("halo1.sandbox.yaml".into(), "player.multiplayer".into(), gone)]);
}

/// Halo 1's sandbox names Halo 1's first-person arms; Halo 2's names none
/// (its globals' own arms stay). Arms the store lacks unoffer the sandbox
/// as a player unit does, and arms that are not a `mode` are a row error.
#[test]
fn sandbox_player_arms_are_halo1s_and_checked() {
    let set = shipped();
    assert_eq!(set[1].player_arms, Some(k("mode", r"halo1\characters\cyborg\fp\fp")));
    assert_eq!(set[0].player_arms, None);
    let mut store = full_store();
    assert!(store.remove(&k("mode", r"halo1\characters\cyborg\fp\fp")));
    let r = resolve(shipped(), &store).unwrap();
    assert_eq!(r.unoffered, vec!["halo1".to_string()]);
    assert!(r.unavailable.iter().any(|(f, row, _)| f == "halo1.sandbox.yaml" && row == "player.arms"), "{:?}", r.unavailable);
    let text = "sandbox: x\nname: X\nprefix: ''\nhealth: halo2\nhud: halo2\nplayer:\n  \
                multiplayer: { group: bipd, path: 'a\\mp' }\n  campaign: { group: bipd, path: 'a\\camp' }\n  \
                arms: { group: bipd, path: 'a\\fp' }\n";
    let e = Sandbox::parse("x.sandbox.yaml", text).unwrap_err();
    assert!(matches!(&e, Error::Row { row, .. } if row == "player.arms"), "{e}");
}

/// Halo 1's sandbox names an Elite for a profile that picks it
/// (representation element 3): its campaign Elite biped, a body made for
/// AI whose HUD is the kind donor's, with Elite arms, both under `halo1\`. A store
/// without either half drops the Elite whole, each missing row named, and
/// the sandbox stays offered (element 3 then takes the cyborg). A unit that
/// is not a `bipd`, arms that are not a `mode` or lie outside the prefix,
/// and an Elite with one half are errors.
#[test]
fn sandbox_elite_is_halo1s_campaign_elite_with_halo1_arms_and_dropped_whole() {
    let set = shipped();
    let unit = k("bipd", r"halo1\characters\elite\elite");
    let arms = k("mode", r"halo1\characters\elite\fp\fp");
    let elite = set[1].player_elite.clone().unwrap();
    assert_eq!(elite.unit, unit);
    assert_eq!(elite.arms, arms);
    // Its HUD is the ladder's: Halo 1's kind donor, the multiplayer
    // cyborg (`sandbox_shipped_elites_draw_the_hud_axiss_player_hud`).
    assert_eq!(set[1].donors.get("unit").map(String::as_str), Some("player.multiplayer"));
    assert_eq!(elite.vitality, Some(Vitality { body: 90, shield: 60 }));
    assert!(elite.hud_donor);
    assert_eq!(elite.camera, None, "the biped's own eye heights");
    let halo3 = Sandbox::parse("halo3.sandbox.yaml", H3).unwrap();
    assert!(halo3.player_elite.and_then(|e| e.camera).is_none());
    let retail = set[0].player_elite.as_ref().unwrap();
    assert_eq!(retail.unit, k("bipd", r"objects\characters\elite\elite_mp"));
    assert_eq!(retail.arms, k("mode", r"objects\characters\elite\fp_arms\fp_arms"));
    let named = set[1].named();
    assert!(named.contains(&("player.elite.unit".to_owned(), unit.clone())), "{named:?}");
    assert!(named.contains(&("player.elite.arms".to_owned(), arms.clone())), "{named:?}");
    assert!(!named.iter().any(|(row, _)| row == "player.elite.hud"), "{named:?}");
    let r = resolve(shipped(), &full_store()).unwrap();
    assert_eq!(r.get("halo1").unwrap().player_elite, Some(elite.clone()));
    for (gone, row) in [(&arms, "player.elite.arms"), (&unit, "player.elite.unit")] {
        let mut store = full_store();
        assert!(store.remove(gone));
        let r = resolve(shipped(), &store).unwrap();
        assert!(r.unoffered.is_empty(), "{row}: {:?}", r.unoffered);
        assert_eq!(r.get("halo1").unwrap().player_elite, None, "{row}");
        assert!(r.unavailable.contains(&("halo1.sandbox.yaml".into(), row.into(), (*gone).clone())), "{row}: {:?}", r.unavailable);
    }
    let head = r"
sandbox: x
name: X
prefix: 'x\'
health: halo1
hud: halo1
player:
  multiplayer: { group: bipd, path: 'x\mp' }
  campaign:    { group: bipd, path: 'x\camp' }
  elite:
";
    let ok = Sandbox::parse(
        "x.sandbox.yaml",
        &format!("{head}    unit: {{ group: bipd, path: 'a\\elite' }}\n    arms: {{ group: mode, path: 'x\\efp' }}\n"),
    )
    .unwrap();
    assert_eq!(ok.player_elite, Some(Elite { camera: None, vitality: None, hud_donor: false, unit: k("bipd", r"a\elite"), arms: k("mode", r"x\efp") }));
    for (body, row) in [
        (r"    unit: { group: bipd, path: 'a\elite' }
    arms: { group: mode, path: 'x\efp' }
    vitality: { body: 0, shield: 60 }
", "player.elite.vitality"),
        (r"    unit: { group: vehi, path: 'a\elite' }
    arms: { group: mode, path: 'x\efp' }
", "player.elite.unit"),
        (r"    unit: { group: bipd, path: 'a\elite' }
    arms: { group: bipd, path: 'x\efp' }
", "player.elite.arms"),
        (r"    unit: { group: bipd, path: 'a\elite' }
    arms: { group: mode, path: 'a\efp' }
", "player.elite.arms"),
    ] {
        let e = Sandbox::parse("x.sandbox.yaml", &format!("{head}{body}")).unwrap_err();
        assert!(matches!(&e, Error::Row { row: r, .. } if r == row), "{row}: {e}");
    }
    // An Elite HUD row is no longer a row: the ladder gives the Elite its HUD.
    let hud = Sandbox::parse(
        "x.sandbox.yaml",
        &format!("{head}    unit: {{ group: bipd, path: 'a\\elite' }}\n    arms: {{ group: mode, path: 'x\\efp' }}\n    hud: {{ group: nhdt, path: 'x\\hud' }}\n"),
    );
    assert!(matches!(hud, Err(Error::Parse { .. })), "{hud:?}");
    let half = Sandbox::parse("x.sandbox.yaml", &format!("{head}    unit: {{ group: bipd, path: 'a\\elite' }}\n"));
    assert!(matches!(half, Err(Error::Parse { .. })), "an Elite with no arms: {half:?}");
}

/// Halo 1 has no player Elite: its sandbox's is the campaign Elite biped
/// (the one its `elite` character row names), a body made for AI whose HUD
/// is the kind donor's, with Halo 1's own camera heights and Elite arms. Out
/// of the store (a store with no campaign import) the Elite is dropped
/// whole, named, and element 3 is the cyborg.
#[test]
fn sandbox_halo1_elite_is_the_campaign_elite() {
    let h1 = Sandbox::parse("halo1.sandbox.yaml", H1).unwrap();
    let unit = k("bipd", r"halo1\characters\elite\elite");
    let elite = h1.player_elite.clone().unwrap();
    assert_eq!(elite.unit, unit);
    assert_eq!(elite.arms, k("mode", r"halo1\characters\elite\fp\fp"));
    assert!(elite.hud_donor, "the AI biped has no HUD of its own");
    assert_eq!(elite.camera, None, "the biped's own eye heights");
    assert!(elite.vitality.is_some());
    let mut store: BTreeSet<TagKey> = shipped().iter().flat_map(|s| s.named()).map(|(_, k)| k).collect();
    assert!(store.remove(&unit));
    let r = resolve(shipped(), &store).unwrap();
    assert_eq!(r.get("halo1").unwrap().player_elite, None);
    assert!(r.unavailable.iter().any(|(_, row, key)| row == "player.elite.unit" && *key == unit), "{:?}", r.unavailable);
}

/// Halo 3's sandbox names its multiplayer Elite, `mp_elite`, and the
/// Elite's hands, both under its prefix. An Elite the store lacks is
/// dropped by name, as Halo 1's is, and element 3 takes the Spartan.
#[test]
fn sandbox_player_elite_is_halo3s_mp_elite() {
    let h3 = Sandbox::parse("halo3.sandbox.yaml", H3).unwrap();
    let elite = Elite {
        camera: None,
        vitality: None,
        hud_donor: false,
        unit: k("bipd", r"halo3\objects\characters\elite\mp_elite\mp_elite"),
        arms: k("mode", r"halo3\objects\characters\elite\mp_elite\fp\fp"),
    };
    assert_eq!(h3.player_elite, Some(elite.clone()));
    let named = h3.named();
    assert!(named.contains(&("player.elite.unit".to_owned(), elite.unit.clone())), "{named:?}");
    assert!(named.contains(&("player.elite.arms".to_owned(), elite.arms.clone())), "{named:?}");
    let mut store: BTreeSet<TagKey> = shipped().into_iter().chain([h3.clone()]).flat_map(|s| s.named()).map(|(_, k)| k).collect();
    let all = vec![shipped().remove(0), h3.clone()];
    assert_eq!(resolve(all.clone(), &store).unwrap().get("halo3").unwrap().player_elite, Some(elite.clone()));
    assert!(store.remove(&elite.unit));
    let r = resolve(all, &store).unwrap();
    assert!(r.unoffered.is_empty(), "{:?}", r.unoffered);
    assert_eq!(r.get("halo3").unwrap().player_elite, None);
    assert!(r.unavailable.iter().any(|(f, row, _)| f == "halo3.sandbox.yaml" && row == "player.elite.unit"), "{:?}", r.unavailable);
}

/// Halo 1's sandbox names its globals sheet and both player units' alarm
/// sheets; Halo 2's names none. A sheet the store lacks is dropped and
/// named (the build keeps the level's own fields), and a sheet of the
/// wrong group is a row error.
#[test]
fn sandbox_globals_and_alarm_sheets_are_halo1s_and_dropped_when_missing() {
    let set = shipped();
    let globals = k("matg", r"halo1\globals\globals");
    let mp = k("hudg", r"halo1\ui\hud\cyborg_mp");
    let camp = k("hudg", r"halo1\ui\hud\cyborg");
    assert_eq!(set[1].globals, GlobalSheets::all(globals.clone()));
    assert_eq!(set[1].player_alarms, [Some(mp.clone()), Some(camp.clone())]);
    assert_eq!((set[0].globals.clone(), set[0].player_alarms.clone()), (GlobalSheets::default(), [None, None]));
    let named = set[1].named();
    for (row, key) in [("globals", &globals), ("player.alarms.multiplayer", &mp), ("player.alarms.campaign", &camp)] {
        assert!(named.iter().any(|(r, k)| r == row && k == key), "{row} not named");
    }
    let mut store = full_store();
    assert!(store.remove(&globals));
    assert!(store.remove(&camp));
    let r = resolve(shipped(), &store).unwrap();
    let h1 = r.get("halo1").unwrap();
    assert_eq!(h1.globals, GlobalSheets::default());
    assert_eq!(h1.player_alarms, [Some(mp), None]);
    for (row, key) in [("globals", &globals), ("player.alarms.campaign", &camp)] {
        assert!(
            r.unavailable.iter().any(|(f, rw, k)| f == "halo1.sandbox.yaml" && rw == row && k == key),
            "{row} not listed as unavailable"
        );
    }
    let text = "sandbox: x\nname: X\nprefix: ''\nhealth: halo2\nhud: halo2\nplayer:\n  \
                multiplayer: { group: bipd, path: 'a\\mp' }\n  campaign: { group: bipd, path: 'a\\camp' }\n\
                globals: { group: hudg, path: 'a\\globals' }\n";
    let e = Sandbox::parse("x.sandbox.yaml", text).unwrap_err();
    assert!(matches!(&e, Error::Row { row, .. } if row == "globals"), "{e}");
    let text = "sandbox: x\nname: X\nprefix: ''\nhealth: halo2\nhud: halo2\nplayer:\n  \
                multiplayer: { group: bipd, path: 'a\\mp' }\n  campaign: { group: bipd, path: 'a\\camp' }\n  \
                alarms:\n    multiplayer: { group: hudg, path: 'a\\hud' }\n    campaign: { group: matg, path: 'a\\hud' }\n";
    let e = Sandbox::parse("x.sandbox.yaml", text).unwrap_err();
    assert!(matches!(&e, Error::Row { row, .. } if row == "player.alarms.campaign"), "{e}");
}

#[test]
fn sandbox_a_sandbox_with_no_tags_in_the_store_is_not_offered() {
    let store: BTreeSet<TagKey> = small().iter().filter(|s| s.id == "aa").flat_map(|s| s.named()).map(|(_, k)| k).collect();
    let r = resolve(small(), &store).unwrap();
    assert_eq!(r.unoffered, vec!["bb".to_string()]);
    assert_eq!(r.sandboxes.len(), 1);
}

#[test]
fn sandbox_placed_object_rows() {
    let r = small_resolved();
    let b_ar = k("weap", r"b\ar");
    let a_smg = k("weap", r"a\smg");
    // has a role, target has a row
    assert_eq!(
        r.object("aa", &b_ar, false).unwrap(),
        Swap::Replace { key: a_smg.clone(), variant: None }
    );
    assert_eq!(
        r.object("aa", &b_ar, true).unwrap(),
        Swap::Replace { key: k("weap", r"a\br"), variant: None }
    );
    // an `also` tag is the role too
    assert_eq!(
        r.object("aa", &k("vehi", r"b\car_mp"), false).unwrap(),
        Swap::Replace { key: k("vehi", r"a\car"), variant: None }
    );
    // has a role, target says none
    assert_eq!(r.object("aa", &k("eqip", r"b\pack"), false).unwrap(), Swap::Drop);
    // an alias fills a role the target has no row for
    assert_eq!(
        r.object("bb", &k("weap", r"a\extra"), false).unwrap(),
        Swap::Replace { key: b_ar, variant: None }
    );
    // the sandbox is the object's own: itself
    assert_eq!(r.object("bb", &k("weap", r"b\ar"), false).unwrap(), Swap::Itself);
    // no role in any file: itself
    assert_eq!(r.object("aa", &k("scen", r"b\tree"), false).unwrap(), Swap::Itself);
    assert!(r.role_of(&k("weap", r"b\ar")).is_some_and(|x| x.sandbox == "bb" && x.role == "rifle"));
    assert!(r.role_of(&k("scen", r"b\tree")).is_none());
}

#[test]
fn sandbox_role_with_no_row_alias_or_none_names_role_and_file() {
    let mut set = small();
    set[1].aliases.clear();
    let r = resolve(set, &small_store()).unwrap();
    let e = r.object("bb", &k("weap", r"a\extra"), false).unwrap_err();
    assert_eq!(
        e,
        Error::NoRow { role: "extra".into(), file: "b.sandbox.yaml".into() }
    );
    assert_eq!(
        r.complete().unwrap_err(),
        Error::NoRow { role: "extra".into(), file: "b.sandbox.yaml".into() }
    );
    let e = r.character("bb", &k("bipd", r"a\brute")).unwrap_err();
    assert_eq!(e, Error::NoRow { role: "brute".into(), file: "b.sandbox.yaml".into() });
}

#[test]
fn sandbox_character_rows() {
    let r = small_resolved();
    // a Halo 2 elite's biped and char both give the pair: the biped swaps,
    // and the target has no char so the level keeps its own
    for key in [k("bipd", r"a\elite"), k("char", r"a\ai\elite")] {
        assert_eq!(
            r.character("bb", &key).unwrap(),
            CharSwap::Replace { biped: k("bipd", r"b\elite"), char: None },
            "{key}"
        );
    }
    // and back: the Halo 1 biped gives the Halo 2 biped with its char
    assert_eq!(
        r.character("aa", &k("bipd", r"b\elite")).unwrap(),
        CharSwap::Replace { biped: k("bipd", r"a\elite"), char: Some(k("char", r"a\ai\elite")) }
    );
    // an alias on a character role
    assert_eq!(
        r.character("bb", &k("bipd", r"a\brute")).unwrap(),
        CharSwap::Replace { biped: k("bipd", r"b\elite"), char: None }
    );
    // none drops the spawn
    assert_eq!(r.character("bb", &k("bipd", r"a\fly")).unwrap(), CharSwap::Drop);
    // the character's own sandbox, and a biped no role names
    assert_eq!(r.character("aa", &k("bipd", r"a\elite")).unwrap(), CharSwap::Itself);
    assert_eq!(r.character("aa", &k("bipd", r"a\player")).unwrap(), CharSwap::Itself);
    assert!(r.character_role_of(&k("char", r"a\ai\brute")).is_some_and(|x| x.role == "brute"));
}

#[test]
fn sandbox_shipped_character_rows_swap_the_campaign_casts() {
    let r = resolve(shipped(), &full_store()).unwrap();
    for (role, h2_biped, h2_char, h1_biped) in [
        ("elite", r"objects\characters\elite\elite", r"objects\characters\elite\ai\elite", r"halo1\characters\elite\elite"),
        ("grunt", r"objects\characters\grunt\grunt", r"objects\characters\grunt\ai\grunt", r"halo1\characters\grunt\grunt"),
        ("marine", r"objects\characters\marine\marine", r"objects\characters\marine\ai\marine", r"halo1\characters\marine\marine"),
    ] {
        let h2b = k("bipd", h2_biped);
        let h2c = k("char", h2_char);
        let h1b = k("bipd", h1_biped);
        assert_eq!(r.character_role_of(&h2c).unwrap().role, role);
        assert_eq!(
            r.character("halo1", &h2b).unwrap(),
            CharSwap::Replace { biped: h1b.clone(), char: None }
        );
        assert_eq!(
            r.character("halo2", &h1b).unwrap(),
            CharSwap::Replace { biped: h2b, char: Some(h2c) }
        );
    }
    let r = shipped3();
    for kind in ["brute", "bugger"] {
        let body = k("bipd", &format!(r"objects\characters\{kind}\{kind}"));
        let ai = k("char", &format!(r"objects\characters\{kind}\ai\{kind}"));
        let ce = k("bipd", &format!(r"halo1\characters\{kind}\{kind}"));
        let h3 = k("bipd", &format!(r"halo3\objects\characters\{kind}\{kind}"));
        for key in [&body, &ai, &h3] {
            assert_eq!(r.character_role_of(key).unwrap().role, kind);
            assert_eq!(
                r.character("halo1", key).unwrap(),
                CharSwap::Replace { biped: ce.clone(), char: None }
            );
        }
        assert_eq!(
            r.character("halo2", &ce).unwrap(),
            CharSwap::Replace { biped: body, char: Some(ai) }
        );
    }
}

#[test]
fn sandbox_shipped_character_rows_keep_only_missing_optional_bodies() {
    let mut store = full_store();
    let missing = k("bipd", r"halo1\characters\brute\brute");
    assert!(store.remove(&missing));
    assert!(store.remove(&k("bipd", r"halo1\characters\grunt\grunt")));
    let r = resolve(shipped(), &store).unwrap();
    assert!(r.unavailable.contains(&("halo1.sandbox.yaml".into(), "characters.brute.biped".into(), missing)));
    let ai = |kind| k("char", &format!(r"objects\characters\{kind}\ai\{kind}"));
    assert_eq!(r.character("halo1", &ai("brute")).unwrap(), CharSwap::Itself);
    assert!(matches!(r.character("halo1", &ai("grunt")), Err(Error::NoRow { .. })));
    assert!(matches!(r.character("halo1", &ai("bugger")), Ok(CharSwap::Replace { .. })));
}

#[test]
fn sandbox_parse_refuses_bad_files_by_row() {
    let ok = |extra: &str| {
        format!(
            "sandbox: x\nname: X\nprefix: 'x\\'\nhealth: halo1\nhud: halo1\nplayer:\n  multiplayer: {{ group: bipd, path: 'x\\a' }}\n  campaign: {{ group: bipd, path: 'x\\b' }}\n{extra}"
        )
    };
    assert!(Sandbox::parse("x.sandbox.yaml", &ok("")).is_ok());
    // a path outside the prefix
    let e = Sandbox::parse("x.sandbox.yaml", &ok("roles:\n  r: { group: weap, path: 'y\\w' }\n")).unwrap_err();
    assert!(e.to_string().contains("roles.r") && e.to_string().contains("prefix"), "{e}");
    // a word that is not `none`
    let e = Sandbox::parse("x.sandbox.yaml", &ok("roles:\n  r: words\n")).unwrap_err();
    assert!(e.to_string().contains("roles.r"), "{e}");
    // the old `words` rows
    assert!(Sandbox::parse("x.sandbox.yaml", &ok("roles:\n  r: { group: weap, words: [a] }\n")).is_err());
    // a character biped outside the prefix
    let e = Sandbox::parse("x.sandbox.yaml", &ok("characters:\n  c: { biped: 'y\\c' }\n")).unwrap_err();
    assert!(e.to_string().contains("characters.c.biped"), "{e}");
    // an alias to nothing, and an alias for a role that has a row
    let e = Sandbox::parse("x.sandbox.yaml", &ok("aliases:\n  a: nothing\n")).unwrap_err();
    assert!(e.to_string().contains("aliases.a"), "{e}");
    let e = Sandbox::parse(
        "x.sandbox.yaml",
        &ok("roles:\n  r: none\naliases:\n  r: r\n"),
    )
    .unwrap_err();
    assert!(e.to_string().contains("aliases.r"), "{e}");
    for to in ["missing", "car", "rifle"] {
        let rows = format!("roles:\n  rifle: {{ group: weap, path: 'x\\a' }}\n  car: {{ group: vehi, path: 'x\\b' }}\nweapon_list:\n  rifle: {to}\n");
        let e = Sandbox::parse("x.sandbox.yaml", &ok(&rows)).unwrap_err();
        assert!(e.to_string().contains("weapon_list.rifle"), "{e}");
    }
    // `placed-bipeds` is not a kept kind: casts swap through `characters`
    let e = Sandbox::parse("x.sandbox.yaml", &ok("keep: [placed-bipeds]\n")).unwrap_err();
    assert!(e.to_string().contains("placed-bipeds"), "{e}");
    // an unknown field, and a group that is not four characters
    assert!(Sandbox::parse("x.sandbox.yaml", &ok("halo1_hud: x\n")).is_err());
    assert!(Sandbox::parse("x.sandbox.yaml", &ok("roles:\n  r: { group: weapon, path: 'x\\w' }\n")).is_err());
}

#[test]
fn sandbox_duplicate_ids_are_refused() {
    let mut set = small();
    set[1].id = "aa".into();
    let e = resolve(set, &small_store()).unwrap_err();
    assert!(matches!(e, Error::Duplicate { .. }));
}

#[test]
fn sandbox_shipped_package_items_check() {
    use crate::builders::{Job, builder};
    use content::package::Kind;
    for (pkg, file, text) in [("core", "sandboxes/halo2.sandbox.yaml", H2), ("halo1", "sandboxes/halo1.sandbox.yaml", H1)] {
        let loaded = crate::Loaded::from_dir(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content").join(pkg),
        )
        .unwrap();
        let item = loaded
            .package
            .manifest
            .items
            .iter()
            .find(|i| i.kind == Kind::Sandbox && i.source.as_deref() == Some(file))
            .unwrap_or_else(|| panic!("{pkg} has a sandbox item for {file}"));
        let files = Default::default();
        let job = Job { item, source: text.as_bytes(), files: &files };
        (builder(Kind::Sandbox).unwrap().check)(&job).unwrap();
        // The file's name is the sandbox's id.
        let renamed = text.replace("sandbox: halo", "sandbox: other");
        let wrong = Job { item, source: renamed.as_bytes(), files: &files };
        assert!((builder(Kind::Sandbox).unwrap().check)(&wrong).is_err());
    }
}

#[test]
fn sandbox_the_boot_reads_the_sets_sandbox_items() {
    let content = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content");
    let loaded: Vec<crate::Loaded> = ["core", "halo1"]
        .iter()
        .map(|p| crate::Loaded::from_dir(&content.join(p)).unwrap())
        .collect();
    let (set, lines) = crate::sandbox::of_set(&loaded);
    assert!(lines.is_empty(), "{lines:?}");
    let ids: Vec<&str> = set.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["halo2", "halo1"]);
    assert!(crate::sandbox::of_set(&[]).0.is_empty());
}

/// Halo 3's file has a row, alias or `none` for every item role of Halo 2's
/// and Halo 1's, so a level of either game builds under `halo3` once its
/// rows' tags are in the store; its paths are under its prefix.
#[test]
fn sandbox_halo3_covers_the_other_games_item_roles() {
    let h3 = Sandbox::parse("halo3.sandbox.yaml", H3).unwrap();
    assert_eq!(h3.id, "halo3");
    for (row, key) in h3.named() {
        assert!(key.path.starts_with(&h3.prefix), "{row}: {key}");
    }
    for other in shipped() {
        for role in other.roles.keys() {
            assert!(h3.role_row(role).is_some(), "role {role} of {}: halo3.sandbox.yaml has no row, alias or none", other.file);
        }
    }
    // Halo 2's fuel rod is Halo 3's (`flak_cannon`), its beam rifle Halo
    // 3's; its warthog is Halo 3's, and Halo 3's Mongoose is the Ghost
    // under Halo 2 and Halo 1, its missile pod the rocket launcher, its
    // Chopper the Ghost, its Elephant dropped.
    let mut set = shipped();
    set.push(h3.clone());
    let store: BTreeSet<TagKey> = set.iter().flat_map(|s| s.named()).map(|(_, k)| k).collect();
    let r = resolve(set, &store).unwrap();
    r.complete().unwrap();
    let h3_flak = k("weap", r"halo3\objects\weapons\support_high\flak_cannon\flak_cannon");
    let flak = k("weap", r"objects\weapons\support_high\flak_cannon\flak_cannon");
    assert_eq!(r.object("halo3", &flak, false).unwrap(), Swap::Replace { key: h3_flak, variant: None });
    let beam = k("weap", r"objects\weapons\rifle\beam_rifle\beam_rifle");
    let h3_beam = k("weap", r"halo3\objects\weapons\rifle\beam_rifle\beam_rifle");
    assert_eq!(r.object("halo3", &beam, false).unwrap(), Swap::Replace { key: h3_beam, variant: None });
    let pod = k("weap", r"halo3\objects\weapons\turret\missile_pod\missile_pod");
    let h2_rocket = k("weap", r"objects\weapons\support_high\rocket_launcher\rocket_launcher");
    assert_eq!(r.object("halo2", &pod, false).unwrap(), Swap::Replace { key: h2_rocket, variant: None });
    let chopper = k("vehi", r"halo3\objects\vehicles\brute_chopper\brute_chopper");
    let h2_ghost = k("vehi", r"objects\vehicles\ghost\ghost");
    assert_eq!(r.object("halo2", &chopper, false).unwrap(), Swap::Replace { key: h2_ghost, variant: None });
    let elephant = k("vehi", r"halo3\objects\levels\multi\shrine\behemoth\behemoth");
    assert_eq!(r.object("halo2", &elephant, false).unwrap(), Swap::Drop);
    let hog = k("vehi", r"objects\vehicles\warthog\warthog");
    let h3_hog = k("vehi", r"halo3\objects\vehicles\warthog\warthog");
    assert_eq!(r.object("halo3", &hog, false).unwrap(), Swap::Replace { key: h3_hog, variant: None });
    let mongoose = k("vehi", r"halo3\objects\vehicles\mongoose\mongoose");
    let ghost = k("vehi", r"objects\vehicles\ghost\ghost");
    assert_eq!(r.object("halo2", &mongoose, false).unwrap(), Swap::Replace { key: ghost, variant: None });
    let h1_ghost = k("vehi", r"halo1\vehicles\ghost\ghost");
    assert_eq!(r.object("halo1", &mongoose, false).unwrap(), Swap::Replace { key: h1_ghost, variant: None });
    let ar = k("weap", r"halo3\objects\weapons\rifle\assault_rifle\assault_rifle");
    let smg = k("weap", r"objects\weapons\rifle\smg\smg");
    assert_eq!(r.object("halo3", &smg, false).unwrap(), Swap::Replace { key: ar, variant: None });
}

// ---- mixed sandboxes ----

/// A mix whose gameplay is the bipeds' and campaign the hud's.
fn mix(hud: &str, weapons: &str, vehicles: &str, bipeds: &str) -> Mix {
    Mix {
        campaign_overrides: Default::default(),
        multiplayer_characters: None,
        hud: hud.into(),
        weapons: weapons.into(),
        vehicles: vehicles.into(),
        bipeds: bipeds.into(),
        gameplay: bipeds.into(),
        physics: bipeds.into(),
        campaign: hud.into(),
        characters: bipeds.into(),
    }
}

#[test]
fn sandbox_mix_takes_each_axis_from_its_sandbox() {
    let r = resolve(shipped(), &full_store()).unwrap();
    let (h1, h2) = (r.get("halo1").unwrap(), r.get("halo2").unwrap());
    let m = r.compose(&mix("halo1", "halo2", "halo1", "halo2")).unwrap();
    assert_eq!(
        m.id,
        "mix:hud=halo1,weapons=halo2,vehicles=halo1,bipeds=halo2,gameplay=halo2,campaign=halo1,characters=halo2"
    );
    // weapons: roles, starting, arms and the grenade sheet
    assert_eq!(m.roles.get("weapon.rifle.automatic"), h2.roles.get("weapon.rifle.automatic"));
    assert_eq!(m.roles.get("equipment.health"), h2.roles.get("equipment.health"));
    assert_eq!(m.starting, h2.starting);
    assert_eq!(m.player_arms, h2.player_arms);
    assert_eq!(m.globals.grenades, h2.globals.grenades);
    // vehicles
    assert_eq!(m.roles.get("vehicle.ghost"), h1.roles.get("vehicle.ghost"));
    assert_eq!(m.aliases.get("vehicle.mongoose"), h1.aliases.get("vehicle.mongoose"));
    assert!(m.roles.keys().any(|n| n.starts_with("vehicle.")));
    // bipeds: units, characters, water and falling sheets
    assert_eq!(m.player_multiplayer, h2.player_multiplayer);
    assert_eq!(m.characters, h2.characters);
    assert_eq!((&m.globals.water, &m.globals.falling), (&h2.globals.water, &h2.globals.falling));
    // hud: the HUD style, the alarms, the announcer
    assert_eq!(m.hud, h1.hud);
    assert_eq!(m.player_alarms, h1.player_alarms);
    assert_eq!(m.globals.announcer, h1.globals.announcer);
    // weapons and vehicles rows are never mixed up
    assert!(m.roles.keys().all(|n| n.starts_with("weapon.") || n.starts_with("equipment.") || n.starts_with("vehicle.")));
}

#[test]
fn sandbox_mix_aliases_follow_their_role() {
    let r = resolve(shipped(), &full_store()).unwrap();
    let (h1, h2) = (r.get("halo1").unwrap(), r.get("halo2").unwrap());
    let m = r.compose(&mix("halo2", "halo1", "halo2", "halo1")).unwrap();
    assert_eq!(m.aliases.get("weapon.carbine"), h1.aliases.get("weapon.carbine"));
    assert_eq!(m.aliases.get("brute"), h1.aliases.get("brute"));
    assert_eq!(m.aliases.get("vehicle.mongoose"), h2.aliases.get("vehicle.mongoose"));
    assert!(matches!(m.role_row("weapon.carbine"), Some(crate::sandbox::Row::Tag(_))));
}

/// The shipped three sandboxes, resolved against a store holding every
/// tag they name.
fn shipped3() -> Resolved {
    let set: Vec<Sandbox> = shipped().into_iter().chain([Sandbox::parse("halo3.sandbox.yaml", H3).unwrap()]).collect();
    let store: BTreeSet<TagKey> = set.iter().flat_map(|s| s.named()).map(|(_, k)| k).collect();
    resolve(set, &store).unwrap()
}

#[test]
fn sandbox_weapon_ports_keep_source_identity_and_leave_other_aliases_alone() {
    use level_store::key::Game as G;
    let r = shipped3();
    let shot = k("weap", r"objects\weapons\support_low\brute_shot\brute_shot");
    let h3_shot = k("weap", r"halo3\objects\weapons\support_low\brute_shot\brute_shot");
    let hammer = k("weap", r"halo3\objects\weapons\melee\gravity_hammer\gravity_hammer");
    let spiker = k("weap", r"halo3\objects\weapons\rifle\spike_rifle\spike_rifle");
    let rifle = k("weap", r"objects\weapons\rifle\brute_plasma_rifle\brute_plasma_rifle");
    let pistol = k("weap", r"halo1\weapons\brute plasma pistol\brute plasma pistol");
    let mauler = k("weap", r"halo3\objects\weapons\pistol\excavator\excavator");
    let replace = |key| Swap::Replace { key, variant: None };
    let ce = |key: &TagKey| r.object("halo1", key, false).unwrap();
    assert_eq!(r.role_of(&shot).unwrap().sandbox, "halo2");
    assert_eq!(r.role_of(&spiker).unwrap().sandbox, "halo3");
    assert_eq!(ce(&shot), Swap::Itself);
    assert_eq!(ce(&h3_shot), replace(shot.clone()));
    assert_eq!(ce(&spiker), Swap::Itself);
    assert_eq!(ce(&hammer), Swap::Itself);
    assert_eq!(r.list_entry("halo1", &hammer).unwrap(), Swap::Itself);
    let blade = k("weap", r"objects\weapons\melee\energy_blade\energy_blade");
    assert_eq!(r.object("halo2", &hammer, false).unwrap(), replace(blade));
    assert_eq!(ce(&rifle), replace(pistol.clone()));
    assert!(matches!(r.get("halo1").unwrap().roles.get("weapon.brute.plasma"),
        Some(crate::sandbox::Row::Tag(p)) if p.hud_role.as_deref() == Some("weapon.plasma.pistol")));
    assert_eq!(r.object("halo2", &pistol, false).unwrap(), replace(rifle.clone()));
    assert_eq!(ce(&mauler), replace(k("weap", r"halo1\weapons\shotgun\shotgun")));
    assert_eq!(r.games_of(&Mix::uniform("halo1")), vec![G::Halo1, G::Halo3]);
    assert_eq!(r.games_of(&mix("halo1", "halo2", "halo2", "halo2")), vec![G::Halo1]);

    let mut store = full_store();
    assert!(store.remove(&pistol));
    let partial = resolve(shipped(), &store).unwrap();
    let h1 = partial.get("halo1").unwrap();
    assert_eq!(h1.role_row("weapon.spiker"), h1.role_row("weapon.needler"));
    assert_eq!(h1.role_row("weapon.brute.plasma"), h1.role_row("weapon.plasma.pistol"));
    assert_eq!(partial.games_of(&Mix::uniform("halo1")), vec![G::Halo1]);
}

#[test]
fn sandbox_weapon_ports_use_ce_fallbacks_even_when_the_other_sandbox_is_present() {
    let mut set = shipped();
    set.push(Sandbox::parse("halo3.sandbox.yaml", H3).unwrap());
    let mut store: BTreeSet<_> = set.iter().flat_map(|s| s.named()).map(|(_, k)| k).collect();
    let absent = [
        ("weapon.gravity.hammer", "weapon.energy.sword", k("weap", r"halo3\objects\weapons\melee\gravity_hammer\gravity_hammer")),
        ("weapon.spiker", "weapon.needler", k("weap", r"halo3\objects\weapons\rifle\spike_rifle\spike_rifle")),
        ("weapon.brute.shot", "weapon.rocket.launcher", k("weap", r"objects\weapons\support_low\brute_shot\brute_shot")),
        ("weapon.brute.plasma", "weapon.plasma.pistol", k("weap", r"halo1\weapons\brute plasma pistol\brute plasma pistol")),
    ];
    for (_, _, key) in &absent {
        assert!(store.remove(key));
    }
    let resolved = resolve(set, &store).unwrap();
    assert!(resolved.get("halo3").is_some());
    let ce = resolved.get("halo1").unwrap();
    for (role, local, _) in absent {
        assert!(!ce.roles.contains_key(role));
        assert_eq!(ce.role_row(role), Some(&ce.roles[local]));
    }
    assert_eq!(resolved.games_of(&Mix::uniform("halo1")), vec![level_store::key::Game::Halo1]);
    let shot = k("weap", r"halo3\objects\weapons\support_low\brute_shot\brute_shot");
    assert_eq!(resolved.object("halo1", &shot, false).unwrap(), Swap::Replace {
        key: k("weap", r"halo1\weapons\rocket launcher\rocket launcher"), variant: None,
    });
}

#[test]
fn sandbox_weapon_ports_require_a_local_alias_and_preserve_path_ownership() {
    for bad in [
        H1.replace("weapon.spiker:             weapon.needler", ""),
        H1.replace("from: halo3", "from: halo1"),
        H1.replace(r"halo1\weapons\brute plasma pistol", r"halo3\weapons\brute plasma pistol"),
        H1.replace("from: halo3", "from: halo3, path: wrong"),
    ] {
        assert_ne!(bad, H1);
        assert!(Sandbox::parse("bad.sandbox.yaml", &bad).is_err());
    }
}

/// The ladder's steps for `m` (multiplayer, so the Elite is a subject).
fn ladder_of(r: &mut Resolved, m: &Mix) -> Vec<crate::facets::Step> {
    r.add_mix(m).unwrap();
    let id = m.single().map(str::to_owned).unwrap_or_else(|| m.id());
    let t = r.get(&id).unwrap().clone();
    crate::facets::resolve(r, &t, true).unwrap_or_else(|g| panic!("{}: {g}", m.id()))
}

/// Each object's donor for one facet, where the ladder fills it.
fn fills_of(steps: &[crate::facets::Step], facet: &str) -> std::collections::BTreeMap<TagKey, TagKey> {
    steps
        .iter()
        .filter(|s| s.facet == facet && s.rung.fills())
        .map(|s| (s.object.clone(), s.donor.clone().unwrap()))
        .collect()
}

#[test]
fn sandbox_weapon_hud_role_must_alias_the_named_weapon() {
    let text = H2.replace("hud_role: weapon.smg", "hud_role: weapon.pistol");
    let err = Sandbox::parse("halo2.sandbox.yaml", &text).unwrap_err();
    assert!(err.to_string().contains("hud_role"), "{err}");
}

#[test]
fn sandbox_mix_weapons_take_the_hud_axis_weapons_hud() {
    use crate::facets::Rung;
    let mut r = shipped3();
    let ar = k("weap", r"halo1\weapons\assault rifle\assault rifle");
    let smg = k("weap", r"objects\weapons\rifle\smg\smg");
    // Halo 1's weapons under Halo 2's HUD: each draws its role's Halo 2
    // panel (the assault rifle the SMG's).
    let steps = ladder_of(&mut r, &mix("halo2", "halo1", "halo2", "halo2"));
    let m = fills_of(&steps, "weapon.hud");
    assert_eq!(m.get(&ar), Some(&smg));
    let hammer = k("weap", r"halo3\objects\weapons\melee\gravity_hammer\gravity_hammer");
    let spiker = k("weap", r"halo3\objects\weapons\rifle\spike_rifle\spike_rifle");
    assert_eq!(m.get(&spiker), Some(&k("weap", r"objects\weapons\rifle\plasma_rifle\plasma_rifle")));
    assert_eq!(m.get(&hammer), Some(&k("weap", r"objects\weapons\melee\energy_blade\energy_blade")));
    assert!(m.keys().all(|w| w.path.starts_with(r"halo1\") || *w == spiker || *w == hammer));
    assert!(m.values().all(|h| !h.path.starts_with(r"halo1\")));
    // And the other way: the battle rifle is the precision tag of Halo 2's
    // automatic rifle (rung 2), the carbine Halo 1's alias for its pistol
    // (rung 3).
    let steps = ladder_of(&mut r, &mix("halo1", "halo2", "halo2", "halo2"));
    let m = fills_of(&steps, "weapon.hud");
    assert_eq!(m.get(&smg), Some(&ar));
    let br = k("weap", r"objects\weapons\rifle\battle_rifle\battle_rifle");
    assert_eq!(m.get(&br), Some(&ar));
    let carbine = k("weap", r"objects\weapons\rifle\covenant_carbine\covenant_carbine");
    let c = steps.iter().find(|s| s.facet == "weapon.hud" && s.object == carbine).unwrap();
    assert_eq!((c.rung, c.donor.clone()), (Rung::Alias, Some(k("weap", r"halo1\weapons\pistol\pistol"))));
    assert_eq!(r.role_of(&smg).unwrap().role, "weapon.rifle.automatic");
    // Narrows mix. Both tags share the automatic starting role, but
    // the HUD provides a direct panel for each.
    let steps = ladder_of(&mut r, &mix("halo3", "halo2", "halo1", "halo1"));
    let m = fills_of(&steps, "weapon.hud");
    assert_eq!(m.get(&smg), Some(&k("weap", r"halo3\objects\weapons\rifle\smg\smg")));
    assert_eq!(m.get(&br), Some(&k("weap", r"halo3\objects\weapons\rifle\battle_rifle\battle_rifle")));
    let steps = ladder_of(&mut r, &mix("halo3", "halo1", "halo1", "halo1"));
    let m = fills_of(&steps, "weapon.hud");
    assert_eq!(m.get(&ar), Some(&k("weap", r"halo3\objects\weapons\rifle\assault_rifle\assault_rifle")));
    // Halo 3's turrets under Halo 2's HUD: Halo 2 says `none` for the role,
    // so they keep their own.
    let steps = ladder_of(&mut r, &mix("halo2", "halo3", "halo2", "halo2"));
    let turrets: Vec<_> = steps.iter().filter(|s| s.role.starts_with("weapon.turret.")).collect();
    assert!(!turrets.is_empty() && turrets.iter().all(|s| s.rung == Rung::Absent), "{turrets:?}");
    // The weapons' own HUD: the axes are one sandbox.
    let steps = ladder_of(&mut r, &mix("halo2", "halo2", "halo1", "halo1"));
    assert!(fills_of(&steps, "weapon.hud").is_empty());
    let steps = ladder_of(&mut r, &Mix::uniform("halo1"));
    let fills = fills_of(&steps, "weapon.hud");
    assert_eq!(fills.len(), 3);
    assert_eq!(fills.get(&hammer), Some(&k("weap", r"halo1\weapons\plasma rifle\plasma rifle")));
    assert_eq!(fills.get(&spiker), Some(&k("weap", r"halo1\weapons\needler\needler")));
    let shot = k("weap", r"objects\weapons\support_low\brute_shot\brute_shot");
    assert_eq!(fills.get(&shot), Some(&k("weap", r"halo1\weapons\rocket launcher\rocket launcher")));
}

/// The HUD axis supplies the equivalent player and weapon HUDs across
/// every shipped body, weapon and HUD combination.
#[test]
fn sandbox_the_ladder_fills_todays_mixes_as_the_patches_did() {
    let mut r = shipped3();
    let ids = ["halo1", "halo2", "halo3"];
    for hud in ids {
        for weapons in ids {
            for bipeds in ids {
                let m = mix(hud, weapons, bipeds, bipeds);
                let steps = ladder_of(&mut r, &m);
                let (h, w, b) = (r.get(hud).unwrap().clone(), r.get(weapons).unwrap().clone(), r.get(bipeds).unwrap().clone());
                // The unit patch.
                let mut units = std::collections::BTreeMap::new();
                if b.id != h.id {
                    for (own, from) in [(&b.player_multiplayer, &h.player_multiplayer), (&b.player_campaign, &h.player_campaign)] {
                        if own != from {
                            units.entry(own.clone()).or_insert_with(|| from.clone());
                        }
                    }
                }
                let ladder_units: std::collections::BTreeMap<TagKey, TagKey> = fills_of(&steps, "unit.hud")
                    .into_iter()
                    .filter(|(k, _)| *k == b.player_multiplayer || *k == b.player_campaign)
                    .collect();
                assert_eq!(ladder_units, units, "{}: unit.hud", m.id());
                // The weapon patch.
                let mut weapons_map = std::collections::BTreeMap::new();
                // A port uses a local HUD even if both axes name the importing sandbox.
                {
                    for (name, row) in &w.roles {
                        if !name.starts_with("weapon.") {
                            continue;
                        }
                        let panel = if h.weapon_sources.contains_key(name) {
                            let alias = &h.aliases[name];
                            h.weapon_list.get(alias).unwrap_or(alias)
                        } else {
                            name
                        };
                        let (crate::sandbox::Row::Tag(p), Some(crate::sandbox::Row::Tag(d))) = (row, h.role_row(panel)) else {
                            continue;
                        };
                        if p.key.group != FourCC(*b"weap") || d.key.group != FourCC(*b"weap") {
                            continue;
                        }
                        // A row naming its HUD panel (`hud_role`: a local port's alias, Halo 2's
                        // `weapon.smg`) takes that role's weapon where the HUD sandbox has one,
                        // for the row's own weapon (`facets::climb`); a precision variant takes the role's.
                        let exact = p
                            .hud_role
                            .as_deref()
                            .and_then(|a| match h.role_row(a) {
                                Some(crate::sandbox::Row::Tag(e)) if e.key.group == FourCC(*b"weap") => Some(e.key.clone()),
                                _ => None,
                            });
                        for x in std::iter::once(&p.key).chain(&p.precision) {
                            let donor = if *x == p.key { exact.as_ref().unwrap_or(&d.key) } else { &d.key };
                            if x != donor && crate::facets::owner(&r, x, &h).id != h.id {
                                weapons_map.entry(x.clone()).or_insert_with(|| donor.clone());
                            }
                        }
                    }
                }
                // This pair has dedicated panels in addition to the shared starting role.
                if w.id == "halo2" && h.id == "halo3" {
                    for item in ["smg", "battle_rifle"] {
                        let path = format!(r"objects\weapons\rifle\{item}\{item}");
                        weapons_map.insert(k("weap", &path), k("weap", &format!(r"halo3\{path}")));
                    }
                }
                assert_eq!(fills_of(&steps, "weapon.hud"), weapons_map, "{}: weapon.hud", m.id());
            }
        }
    }
}

#[test]
fn sandbox_elite_body_and_first_person_rig_are_independent() {
    let set = shipped3();
    for bipeds in ["halo1", "halo2", "halo3"] {
        for weapons in ["halo1", "halo2", "halo3"] {
            let mut expected = set.get(bipeds).unwrap().player_elite.clone().unwrap();
            expected.arms = set.get(weapons).unwrap().player_elite.as_ref().unwrap().arms.clone();
            let composed = set.compose(&mix("halo2", weapons, "halo2", bipeds)).unwrap();
            assert_eq!(composed.player_elite, Some(expected), "{bipeds} body with {weapons} hands");
        }
    }
}

#[test]
fn sandbox_shipped_elites_draw_the_hud_axiss_player_hud() {
    use crate::facets::Rung;
    let mut r = shipped3();
    let elite_mp = k("bipd", r"halo1\characters\elite\elite");
    let mp_elite = k("bipd", r"halo3\objects\characters\elite\mp_elite\mp_elite");
    let cyborg = k("bipd", r"halo1\characters\cyborg_mp\cyborg_mp");
    let retail = k("bipd", r"objects\characters\elite\elite_mp");
    for (hud, bipeds, elite, rung, donor) in [
        ("halo1", "halo1", &elite_mp, Rung::Donor, Some(&cyborg)),
        ("halo2", "halo1", &elite_mp, Rung::Role, Some(&retail)),
        ("halo1", "halo2", &retail, Rung::Donor, Some(&cyborg)),
        ("halo3", "halo1", &elite_mp, Rung::Role, Some(&mp_elite)),
        ("halo3", "halo3", &mp_elite, Rung::Own, None),
        ("halo2", "halo3", &mp_elite, Rung::Role, Some(&retail)),
        ("halo1", "halo3", &mp_elite, Rung::Donor, Some(&cyborg)),
    ] {
        let m = mix(hud, "halo2", hud, bipeds);
        let steps = ladder_of(&mut r, &m);
        let s = steps.iter().find(|s| s.facet == "unit.hud" && s.object == *elite).unwrap_or_else(|| panic!("{}: {steps:?}", m.id()));
        assert_eq!((s.rung, s.donor.as_ref()), (rung, donor), "{}", m.id());
    }
}

#[test]
fn sandbox_uniform_mix_is_its_sandbox() {
    let mut r = resolve(shipped(), &full_store()).unwrap();
    let m = r.compose(&Mix::uniform("halo1")).unwrap();
    assert_eq!(&m, r.get("halo1").unwrap());
    r.add_mix(&Mix::uniform("halo1")).unwrap();
    assert!(r.get("halo1").is_some());
}

#[test]
fn sandbox_mix_with_an_unoffered_part_names_the_axis() {
    let r = resolve(shipped(), &full_store()).unwrap();
    let e = r.compose(&mix("halo2", "halo2", "nope", "halo2")).unwrap_err();
    assert!(matches!(&e, Error::Axis { axis, id, .. } if *axis == "vehicles" && id == "nope"), "{e}");
    assert!(e.to_string().contains("vehicles"));
}

#[test]
fn sandbox_mix_is_found_once_added_and_swaps_by_axis() {
    let mut r = resolve(shipped(), &full_store()).unwrap();
    let m = mix("halo2", "halo2", "halo1", "halo2");
    r.add_mix(&m).unwrap();
    r.add_mix(&m).unwrap();
    let id = m.id();
    assert_eq!(r.get(&id).unwrap().id, id);
    assert_eq!(r.sandboxes.len(), 2, "a mix is not a set sandbox");
    let (h1, h2) = (r.get("halo1").unwrap().clone(), r.get("halo2").unwrap().clone());
    let key = |s: &Sandbox, role: &str| match s.roles.get(role) {
        Some(crate::sandbox::Row::Tag(p)) => p.key.clone(),
        _ => panic!("{role}"),
    };
    // Halo 2's own rifle stays; Halo 2's ghost becomes Halo 1's.
    assert_eq!(r.object(&id, &key(&h2, "weapon.rifle.automatic"), false).unwrap(), Swap::Itself);
    assert_eq!(
        r.object(&id, &key(&h2, "vehicle.ghost"), false).unwrap(),
        Swap::Replace { key: key(&h1, "vehicle.ghost"), variant: None }
    );
    // Halo 1's rifle becomes Halo 2's.
    assert!(matches!(r.object(&id, &key(&h1, "weapon.rifle.automatic"), false).unwrap(), Swap::Replace { .. }));
}

#[test]
fn sandbox_mix_globals_are_per_part() {
    let r = resolve(shipped(), &full_store()).unwrap();
    let sheet = r.get("halo1").unwrap().globals.water.clone().unwrap();
    // Halo 1 for the grenades only: the rest stay the level's own.
    let m = r.compose(&mix("halo2", "halo1", "halo2", "halo2")).unwrap();
    assert_eq!(m.globals, GlobalSheets { grenades: Some(sheet.clone()), ..GlobalSheets::default() });
    let m = r.compose(&mix("halo1", "halo2", "halo1", "halo2")).unwrap();
    assert_eq!(m.globals, GlobalSheets { announcer: Some(sheet), ..GlobalSheets::default() });
    assert_eq!(GlobalSheets::all(k("matg", "x")).distinct().len(), 1);
}

#[test]
fn sandbox_mix_games_cover_every_prefixed_part() {
    use level_store::key::Game as G;
    let r = resolve(shipped(), &full_store()).unwrap();
    assert_eq!(r.games_of(&Mix::uniform("halo2")), Vec::<G>::new());
    assert_eq!(r.games_of(&mix("halo2", "halo1", "halo2", "halo2")), vec![G::Halo1]);
}

/// Halo 3's sandbox names its scoreboard; Halo 2's and Halo 1's name none
/// (the level's own stays). A scoreboard the store lacks is dropped and
/// named, and one of another group is a row error.
#[test]
fn sandbox_the_scoreboard_is_halo3s_and_dropped_when_missing() {
    let h3 = Sandbox::parse("halo3.sandbox.yaml", H3).unwrap();
    let board = k("nhdt", r"halo3\ui\chud\scoreboard_h3_hud");
    assert_eq!(h3.scoreboard, Some(board.clone()));
    assert!(h3.named().iter().any(|(r, k)| r == "scoreboard" && k == &board));
    assert!(shipped().iter().all(|s| s.scoreboard.is_none()));
    let mut set = shipped();
    set.push(h3);
    let store: BTreeSet<TagKey> = set.iter().flat_map(|s| s.named()).map(|(_, k)| k).filter(|k| k != &board).collect();
    let r = resolve(set, &store).unwrap();
    assert_eq!(r.get("halo3").unwrap().scoreboard, None);
    assert!(
        r.unavailable.iter().any(|(f, row, k)| f == "halo3.sandbox.yaml" && row == "scoreboard" && k == &board),
        "{:?}",
        r.unavailable
    );
    let text = "sandbox: x\nname: X\nprefix: ''\nhealth: halo2\nhud: halo2\nplayer:\n  \
                multiplayer: { group: bipd, path: 'a\\mp' }\n  campaign: { group: bipd, path: 'a\\camp' }\n\
                scoreboard: { group: hudg, path: 'a\\scoreboard' }\n";
    let e = Sandbox::parse("x.sandbox.yaml", text).unwrap_err();
    assert!(matches!(&e, Error::Row { row, .. } if row == "scoreboard"), "{e}");
}

/// Halo 3's sandbox names its global materials sheet (the import's
/// `halo3\globals\materials`, `h1_convert::materials::sheet::PATH`); Halo 2's
/// and Halo 1's name none. A sheet the store lacks is dropped and named
/// (the sandbox stays offered), and one of another group is a row error.
#[test]
fn sandbox_the_materials_sheet_is_halo3s_and_dropped_when_missing() {
    let h3 = Sandbox::parse("halo3.sandbox.yaml", H3).unwrap();
    let sheet = k("matg", h1_convert::materials::sheet::PATH);
    assert_eq!(h3.materials, Some(sheet.clone()));
    assert!(h3.named().iter().any(|(r, k)| r == "materials" && k == &sheet));
    assert!(shipped().iter().all(|s| s.materials.is_none()));
    let mut set = shipped();
    set.push(h3);
    let store: BTreeSet<TagKey> = set.iter().flat_map(|s| s.named()).map(|(_, k)| k).filter(|k| k != &sheet).collect();
    let r = resolve(set, &store).unwrap();
    assert_eq!(r.get("halo3").unwrap().materials, None);
    assert!(r.unoffered.is_empty(), "{:?}", r.unoffered);
    assert!(
        r.unavailable.iter().any(|(f, row, k)| f == "halo3.sandbox.yaml" && row == "materials" && k == &sheet),
        "{:?}",
        r.unavailable
    );
    let text = "sandbox: x\nname: X\nprefix: ''\nhealth: halo2\nhud: halo2\nplayer:\n  \
                multiplayer: { group: bipd, path: 'a\\mp' }\n  campaign: { group: bipd, path: 'a\\camp' }\n\
                materials: { group: hudg, path: 'a\\materials' }\n";
    let e = Sandbox::parse("x.sandbox.yaml", text).unwrap_err();
    assert!(matches!(&e, Error::Row { row, .. } if row == "materials"), "{e}");
}

#[test]
fn sandbox_mix_health_is_the_gameplay_axis() {
    let r = resolve(shipped(), &full_store()).unwrap();
    let m = Mix {
        gameplay: "halo1".into(),
        ..mix("halo2", "halo2", "halo2", "halo2")
    };
    let m = r.compose(&m).unwrap();
    assert_eq!(m.health, r.get("halo1").unwrap().health);
    assert_eq!(m.player_multiplayer, r.get("halo2").unwrap().player_multiplayer, "bipeds stay halo2's");
    assert_eq!(m.hud, r.get("halo2").unwrap().hud);
}

/// A mix with Halo 3 weapons on Halo 2's gameplay takes no materials sheet
/// (the `materials` row follows the gameplay axis), yet reads Halo 3 tags
/// whose projectile responses and material effects index past Halo 2's
/// materials: the build must append the aliases
/// (`SandboxSource::halo3_materials`).
#[test]
fn sandbox_mix_of_halo3_weapons_on_halo2_gameplay_reads_halo3_tags() {
    let mut set = shipped();
    set.push(Sandbox::parse("halo3.sandbox.yaml", H3).unwrap());
    let store: BTreeSet<TagKey> = set.iter().flat_map(|s| s.named()).map(|(_, k)| k).collect();
    let r = resolve(set, &store).unwrap();
    let weapons = r.compose(&mix("halo2", "halo3", "halo2", "halo2")).unwrap();
    assert_eq!(weapons.materials, None, "the materials row follows the gameplay axis");
    assert!(r.takes_halo3_tags(&weapons));
    // Halo 1's weapons port Halo 3's spiker and gravity hammer (`weapon_ports`), so they read Halo 3 tags too.
    assert!(r.takes_halo3_tags(&r.compose(&mix("halo2", "halo1", "halo2", "halo2")).unwrap()));
    assert!(!r.takes_halo3_tags(&r.compose(&mix("halo2", "halo2", "halo1", "halo1")).unwrap()));
    assert!(!r.takes_halo3_tags(r.get("halo1").unwrap()));
    assert!(r.takes_halo3_tags(r.get("halo3").unwrap()));
    assert!(!r.takes_halo3_tags(r.get("halo2").unwrap()));
}

#[test]
fn sandbox_mix_scoreboard_follows_the_hud_axis() {
    let mut set = shipped();
    set.push(Sandbox::parse("halo3.sandbox.yaml", H3).unwrap());
    let store: BTreeSet<TagKey> = set.iter().flat_map(|s| s.named()).map(|(_, k)| k).collect();
    let r = resolve(set, &store).unwrap();
    let board = r.get("halo3").unwrap().scoreboard.clone();
    assert!(board.is_some());
    assert_eq!(r.compose(&mix("halo3", "halo2", "halo2", "halo2")).unwrap().scoreboard, board);
    assert_eq!(r.compose(&mix("halo2", "halo3", "halo3", "halo3")).unwrap().scoreboard, None);
}

/// The `movement` field: Halo 2's when absent, a game's word when named,
/// an error for another word (docs/games/h1/physics.md, "Which objects").
#[test]
fn sandbox_movement_field_parses_and_defaults_to_halo_2() {
    let file = |extra: &str| {
        format!(
            "sandbox: x\nname: X\nprefix: ''\nhealth: halo2\nhud: halo2\n{extra}player:\n  \
             multiplayer: {{ group: bipd, path: 'a\\mp' }}\n  campaign: {{ group: bipd, path: 'a\\camp' }}\n"
        )
    };
    let movement = |extra: &str| Sandbox::parse("x.sandbox.yaml", &file(extra)).map(|s| s.movement);
    assert_eq!(movement("").unwrap(), game("halo2"));
    assert_eq!(movement("movement: halo1\n").unwrap(), game("halo1"));
    assert_eq!(movement("movement: halo2\n").unwrap(), game("halo2"));
    assert_eq!(movement("movement: halo3\n").unwrap(), game("halo3"));
    assert!(movement("movement: halo4\n").is_err());
}

/// The shipped sandboxes name their own game's movement.
#[test]
fn shipped_sandboxes_carry_their_movement() {
    for s in shipped() {
        let want = match s.id.as_str() {
            "halo1" => game("halo1"),
            "halo3" => game("halo3"),
            _ => game("halo2"),
        };
        assert_eq!(s.movement, want, "{}", s.id);
    }
    // A mix takes the physics axis's, and with it the falling damage;
    // its rules are the gameplay axis's.
    let r = resolve(shipped(), &full_store()).unwrap();
    for (physics, rules) in [("halo1", "halo2"), ("halo2", "halo1"), ("halo1", "halo1")] {
        let other = if physics == "halo1" { "halo2" } else { "halo1" };
        let m = Mix { gameplay: rules.into(), physics: physics.into(), ..mix(other, other, other, other) };
        let made = r.compose(&m).unwrap();
        assert_eq!((made.movement, made.rules), (game(physics), game(rules)));
        assert_eq!(made.globals.falling, r.get(physics).unwrap().globals.falling);
        assert_eq!(made.globals.water, r.get(other).unwrap().globals.water);
    }
}

/// Halo 3's physics brings the numbers its step moves another game's
/// player by, whatever the gameplay is.
#[test]
fn halo_3s_physics_brings_its_player_numbers_under_any_gameplay() {
    let mut all = shipped();
    all.push(Sandbox::parse("halo3.sandbox.yaml", H3).unwrap());
    let held: BTreeSet<_> = all.iter().flat_map(|s| s.named()).map(|(_, key)| key).collect();
    let r = resolve(all, &held).unwrap();
    let sheet = r.get("halo3").unwrap().player_globals.clone();
    assert!(sheet.is_some());
    for (gameplay, physics, want) in [("halo2", "halo3", &sheet), ("halo1", "halo3", &sheet), ("halo3", "halo2", &sheet), ("halo2", "halo1", &None)] {
        let m = Mix { gameplay: gameplay.into(), physics: physics.into(), ..mix("halo2", "halo2", "halo2", "halo2") };
        assert_eq!(&r.compose(&m).unwrap().player_globals, want, "gameplay {gameplay}, physics {physics}");
    }
}

#[test]
fn campaign_and_multiplayer_resolve_independent_player_models() {
    let h3 = Sandbox::parse("halo3.sandbox.yaml", H3).unwrap();
    let chief = k("bipd", r"halo3\objects\characters\masterchief\masterchief");
    let arms = k("mode", r"halo3\objects\characters\masterchief\fp\fp");
    assert_eq!(h3.player_campaign, chief);
    assert_eq!(h3.player_campaign_arms.as_ref(), Some(&arms));
    let mp = h3.player_multiplayer.clone();
    let mp_arms = h3.player_arms.clone().unwrap();
    let globals = h3.player_globals.clone().unwrap();
    for (body, hands, campaign) in [(chief, arms, true), (mp, mp_arms, false)] {
        let mut keys = BTreeSet::from([body, hands.clone(), globals.clone()]);
        let r = resolve(vec![h3.clone()], &keys).unwrap();
        assert_eq!(r.get("halo3").is_some(), !campaign);
        let solo = r.for_cache(map::CacheType::Campaign);
        assert_eq!(solo.get("halo3").is_some(), campaign);
        let selected = if campaign { solo } else { &r };
        for (name, key) in selected.get("halo3").unwrap().named() {
            if selected.uses_row(&h3, &name) {
                assert!(keys.contains(&key), "missing {name}: {key}");
            }
        }
        keys.remove(&hands);
        let r = resolve(vec![h3.clone()], &keys).unwrap();
        assert!(r.get("halo3").is_none());
        assert!(r.for_cache(map::CacheType::Campaign).get("halo3").is_none());
    }
}

#[test]
fn other_mode_can_supply_the_hud_and_other_axes_but_not_the_player() {
    use crate::level_sandbox::{level_of_stem, target_of};
    use map::CacheType::{Campaign, Multiplayer};

    let mut all = shipped();
    let h3 = Sandbox::parse("halo3.sandbox.yaml", H3).unwrap();
    all.push(h3.clone());
    let h2 = &all[0];
    for mode in [Campaign, Multiplayer] {
        let mut keys: BTreeSet<_> = all.iter().flat_map(Sandbox::named).map(|(_, k)| k).collect();
        let mut selection = Mix::uniform("halo2");
        let (stem, player, donor, hands) = if mode == Campaign {
            keys.remove(&h3.player_campaign);
            keys.remove(h3.player_campaign_arms.as_ref().unwrap());
            selection.campaign_overrides.hud = Some("halo3".into());
            ("a10", &h2.player_campaign, &h3.player_multiplayer, &h3.player_arms)
        } else {
            keys.remove(&h3.player_multiplayer);
            keys.remove(h3.player_arms.as_ref().unwrap());
            selection.hud = "halo3".into();
            ("bloodgulch", &h2.player_multiplayer, &h3.player_campaign, &h3.player_campaign_arms)
        };
        let mut level = level_of_stem(stem, mode);
        level.halo1 = Some("halo1".into());
        let set = resolve(all.clone(), &keys).unwrap();
        let id = target_of(&selection.id(), &level, &set).unwrap();
        let mix = Mix::parse(&id).unwrap();
        let mut view = set.for_cache(mode).clone();
        assert!(view.games_of(&mix).contains(&level_store::key::Game::Halo3));
        view.add_mix(&mix).unwrap();
        let target = view.get(&id).unwrap();
        assert_eq!(target.player_campaign, h2.player_campaign);
        assert_eq!(target.player_multiplayer, h2.player_multiplayer);
        assert_eq!(target.hud, game("halo3"));
        let report = crate::facets::explain(&view, &id, mode == Multiplayer).unwrap();
        let hud = report.steps.iter().find(|s| s.facet == "unit.hud" && s.object == *player).unwrap();
        assert_eq!(hud.donor.as_ref(), Some(donor));

        // Hash only the installed representation, including its hands.
        let source = view.provider("halo3").unwrap();
        for (row, key) in source.named() {
            if view.uses_row(source, &row) {
                assert!(keys.contains(&key), "missing {row}: {key}");
            }
        }
        let mut axes = Mix::uniform("halo3");
        axes.bipeds = "halo2".into();
        let parts = view.compose(&axes).unwrap();
        assert_eq!(&parts.player_arms, hands);
        assert_eq!(parts.movement, game("halo3"));
        assert_eq!(parts.characters, h3.characters);
        assert_eq!(parts.starting, h3.starting);

        assert!(target_of("halo3", &level, &set).is_err());
        let mut bad = mix.clone();
        bad.bipeds = "halo3".into();
        assert!(matches!(view.compose(&bad), Err(Error::Axis { axis: "bipeds", .. })));
        keys.remove(hands.as_ref().unwrap());
        let neither = resolve(all.clone(), &keys).unwrap();
        assert!(matches!(neither.for_cache(mode).compose(&mix), Err(Error::Axis { axis: "hud", .. })));
    }
}

/// Halo 3's sandbox names its player globals sheet as its damage table
/// (`h3_convert::player_globals`, `halo3\globals\globals`); Halo 2's and
/// Halo 1's name none.
#[test]
fn sandbox_the_damage_table_is_halo3s() {
    let h3 = Sandbox::parse("halo3.sandbox.yaml", H3).unwrap();
    let sheet = k("matg", "halo3\\globals\\globals");
    assert_eq!(h3.damage, Some(sheet.clone()));
    assert!(h3.named().iter().any(|(r, k)| r == "damage" && k == &sheet));
    assert!(shipped().iter().all(|s| s.damage.is_none()));
}

/// Halo 3's sandbox names its player globals sheet (the numbers the Halo 3
/// movement step reads from the match's globals) and the weapons a player
/// spawns holding, so a map with no starting profile of its own (Halo 1's)
/// does not spawn the player unarmed; Halo 2's and Halo 1's name no sheet.
#[test]
fn sandbox_halo3_names_the_player_globals_and_the_starting_weapons() {
    let h3 = Sandbox::parse("halo3.sandbox.yaml", H3).unwrap();
    let sheet = k("matg", "halo3\\globals\\globals");
    assert_eq!(h3.player_globals, Some(sheet.clone()));
    assert!(h3.named().iter().any(|(r, k)| r == "player_globals" && k == &sheet));
    assert_eq!(h3.starting, ["weapon.rifle.automatic", "weapon.pistol"]);
    assert!(shipped().iter().all(|s| s.player_globals.is_none()));
    // A store with the sandbox's tags but no sheet does not offer it, and
    // the sheet is named.
    let mut have: BTreeSet<TagKey> = h3.named().into_iter().map(|(_, k)| k).collect();
    have.remove(&sheet);
    let r = resolve(vec![Sandbox::parse("halo3.sandbox.yaml", H3).unwrap()], &have).unwrap();
    assert!(r.unavailable.iter().any(|(_, row, key)| row == "player_globals" && key == &sheet), "{:?}", r.unavailable);
    assert_eq!(r.unoffered, ["halo3"], "the sandbox is not offered");
}
