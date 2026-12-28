//! The facet catalogue and the role ladder on invented sandboxes: each
//! rung, a gap as a named error, and the explain report
//! (docs/dev/cross-game-data.md). No game data, no tags read.

use std::collections::BTreeSet;

use map::FourCC;
use tags::repo::TagKey;
use vfs::level_map::Mix;

use super::*;
use crate::sandbox::{Error, Sandbox, resolve as resolve_set};

fn k(group: &str, path: &str) -> TagKey {
    TagKey::new(group.parse::<FourCC>().unwrap(), path)
}

/// `aa`: Halo 2's shape (no prefix, `hud: halo2`). `bb`: a prefixed
/// sandbox whose Elite is `aa`'s (`a\elite`), with a kind donor and units
/// that carry `aa`'s HUD model too. `cc`: a third model, with an alias, a
/// `none` row and an Elite of its own.
const AA: &str = r"
sandbox: aa
name: A
prefix: ''
health: halo2
hud: halo2
player:
  multiplayer: { group: bipd, path: 'a\mp' }
  campaign:    { group: bipd, path: 'a\camp' }
donors:
  unit: player.multiplayer
roles:
  weapon.rifle:  { group: weap, path: 'a\rifle', precision: 'a\br' }
  weapon.pistol: { group: weap, path: 'a\pistol' }
  weapon.turret: none
";

const BB: &str = r"
sandbox: bb
name: B
prefix: 'b\'
health: halo1
hud: halo1
player:
  multiplayer: { group: bipd, path: 'b\mp' }
  campaign:    { group: bipd, path: 'b\camp' }
  elite:
    unit: { group: bipd, path: 'a\elite' }
    arms: { group: mode, path: 'b\efp' }
homes:
  unit.hud: [halo1, halo2]
donors:
  unit: player.multiplayer
roles:
  weapon.rifle:  { group: weap, path: 'b\rifle' }
  weapon.turret: none
aliases:
  weapon.pistol: weapon.rifle
";

const CC: &str = r"
sandbox: cc
name: C
prefix: 'c\'
health: halo2
hud: halo3
player:
  multiplayer: { group: bipd, path: 'c\mp' }
  campaign:    { group: bipd, path: 'c\mp' }
  elite:
    unit: { group: bipd, path: 'c\elite' }
    arms: { group: mode, path: 'c\efp' }
roles:
  weapon.rifle:  { group: weap, path: 'c\rifle' }
  weapon.pistol: { group: weap, path: 'c\pistol' }
  weapon.turret: { group: weap, path: 'c\turret' }
";

fn set_of(texts: &[(&str, &str)]) -> Resolved {
    let set: Vec<Sandbox> = texts.iter().map(|(f, t)| Sandbox::parse(f, t).unwrap()).collect();
    let store: BTreeSet<TagKey> = set.iter().flat_map(|s| s.named()).map(|(_, k)| k).collect();
    resolve_set(set, &store).unwrap()
}

fn set() -> Resolved {
    set_of(&[("aa.sandbox.yaml", AA), ("bb.sandbox.yaml", BB), ("cc.sandbox.yaml", CC)])
}

fn mix(hud: &str, weapons: &str, bipeds: &str) -> Mix {
    Mix {
        campaign_overrides: Default::default(),
        multiplayer_characters: None,
        hud: hud.into(),
        weapons: weapons.into(),
        vehicles: bipeds.into(),
        bipeds: bipeds.into(),
        characters: bipeds.into(),
        gameplay: bipeds.into(),
        physics: bipeds.into(),
        campaign: hud.into(),
    }
}

/// The steps of a target (a sandbox id or a mix), multiplayer.
fn steps(r: &mut Resolved, m: Option<Mix>, id: &str) -> Vec<Step> {
    let id = match m {
        Some(m) => {
            r.add_mix(&m).unwrap();
            m.id()
        }
        None => id.to_owned(),
    };
    let t = r.get(&id).unwrap().clone();
    resolve(r, &t, true).unwrap()
}

fn step<'a>(steps: &'a [Step], facet: &str, object: &TagKey) -> &'a Step {
    steps
        .iter()
        .find(|s| s.facet == facet && s.object == *object)
        .unwrap_or_else(|| panic!("no {facet} step for {object}: {steps:#?}"))
}

#[test]
fn the_catalogue_parses_and_names_each_facet_by_its_kind() {
    let c = catalogue();
    assert!(c.facets.len() >= 20, "{}", c.facets.len());
    let ladder: Vec<&str> = c.facets.iter().filter(|f| f.ladder).map(|f| f.name.as_str()).collect();
    assert_eq!(ladder, ["unit.hud", "weapon.hud", "vehicle.drive", "vehicle.prompts"]);
    let hud = facet("unit.hud").unwrap();
    assert_eq!((hud.kind.as_str(), hud.axis.as_str(), hud.fit), ("unit", "hud", Fit::Portable));
    let drive = facet("vehicle.drive").unwrap();
    assert_eq!((drive.axis.as_str(), drive.fit, drive.refit), ("physics", Fit::Bound, true));
    for (bad, why) in [
        ("kinds: [unit]\naxes: [hud]\nfacets:\n  - { name: unit.hud, kind: weapon, axis: hud, fit: portable, holds: x }\n", "kind"),
        ("kinds: [unit]\naxes: [hud]\nfacets:\n  - { name: unit.hud, kind: unit, axis: bipeds, fit: portable, holds: x }\n", "axis"),
        ("kinds: [unit]\naxes: [hud]\nfacets:\n  - { name: hud, kind: unit, axis: hud, fit: portable, holds: x }\n", "starts with"),
        (
            "kinds: [unit]\naxes: [hud]\nfacets:\n  - { name: unit.hud, kind: unit, axis: hud, fit: portable, holds: x }\n  - { name: unit.hud, kind: unit, axis: hud, fit: bound, holds: y }\n",
            "twice",
        ),
    ] {
        let e = parse(bad).unwrap_err();
        assert!(e.contains(why), "{why}: {e}");
    }
}

/// A sandbox's `homes` names facets of the catalogue and `donors` a kind
/// and a role of the file with a tag; an Elite HUD row is gone (the ladder
/// gives the Elite its HUD).
#[test]
fn homes_and_donors_are_checked_when_a_sandbox_is_read() {
    let ok = Sandbox::parse("bb.sandbox.yaml", BB).unwrap();
    assert_eq!(ok.homes.get("unit.hud"), Some(&vec![crate::sandbox::Game::named("halo1").unwrap(), crate::sandbox::Game::named("halo2").unwrap()]));
    assert_eq!(ok.donors.get("unit").map(String::as_str), Some("player.multiplayer"));
    for (from, to, row) in [
        ("  unit.hud: [halo1, halo2]", "  unit.jetpack: [halo1]", "homes.unit.jetpack"),
        ("  unit: player.multiplayer", "  scenery: player.multiplayer", "donors.scenery"),
        ("  unit: player.multiplayer", "  unit: weapon.turret", "donors.unit"),
        ("  unit: player.multiplayer", "  unit: weapon.sniper", "donors.unit"),
    ] {
        let text = BB.replace(from, to);
        let e = Sandbox::parse("bb.sandbox.yaml", &text).unwrap_err();
        assert!(matches!(&e, Error::Row { row: r, .. } if r == row), "{row}: {e}");
    }
    let hud = BB.replace("    arms: { group: mode, path: 'b\\efp' }\n", "    arms: { group: mode, path: 'b\\efp' }\n    hud: { group: nhdt, path: 'b\\hud' }\n");
    assert!(hud.contains("b\\hud"));
    assert!(matches!(Sandbox::parse("bb.sandbox.yaml", &hud), Err(Error::Parse { .. })), "player.elite.hud is not a row");
}

/// Rung 1: one sandbox's objects are its own; a mix's object is its own
/// when its sandbox is the axis's, or carries the axis's model (`homes`).
#[test]
fn rung_1_keeps_an_object_at_home() {
    let mut r = set();
    for s in steps(&mut r, None, "aa").iter().chain(&steps(&mut r, None, "cc")) {
        assert_eq!(s.rung, Rung::Own, "{s:?}");
    }
    // bb's units carry halo2's HUD model: under aa's HUD they keep theirs.
    let st = steps(&mut r, Some(mix("aa", "aa", "bb")), "");
    let s = step(&st, "unit.hud", &k("bipd", r"b\mp"));
    assert_eq!((s.rung, s.donor.as_ref(), s.home.as_str()), (Rung::Own, None, "halo2"));
    // The weapons axis is the hud axis: the weapons are its own.
    assert_eq!(step(&st, "weapon.hud", &k("weap", r"a\rifle")).rung, Rung::Own);
}

/// Rung 2: the axis's sandbox's object of the same role (a precision tag
/// is its role's); rung 3: of the role's alias; `none` in the axis's
/// sandbox leaves the object its own.
#[test]
fn rungs_2_and_3_fill_from_the_axis_sandboxs_role_or_alias() {
    let mut r = set();
    // aa's units and weapons under bb's HUD.
    let st = steps(&mut r, Some(mix("bb", "aa", "aa")), "");
    let s = step(&st, "unit.hud", &k("bipd", r"a\mp"));
    assert_eq!((s.rung, s.donor.clone(), s.axis.as_str(), s.sandbox.as_str(), s.home.as_str()), (Rung::Role, Some(k("bipd", r"b\mp")), "hud", "bb", "halo1"));
    assert_eq!(step(&st, "unit.hud", &k("bipd", r"a\camp")).donor, Some(k("bipd", r"b\camp")));
    let rifle = step(&st, "weapon.hud", &k("weap", r"a\rifle"));
    assert_eq!((rifle.rung, rifle.donor.clone()), (Rung::Role, Some(k("weap", r"b\rifle"))));
    let br = step(&st, "weapon.hud", &k("weap", r"a\br"));
    assert_eq!((br.rung, br.role.as_str(), br.donor.clone()), (Rung::Role, "weapon.rifle", Some(k("weap", r"b\rifle"))));
    let pistol = step(&st, "weapon.hud", &k("weap", r"a\pistol"));
    assert_eq!((pistol.rung, pistol.donor.clone()), (Rung::Alias, Some(k("weap", r"b\rifle"))));
    // cc's turret under aa's HUD: aa has `none` for the role.
    let st = steps(&mut r, Some(mix("aa", "cc", "aa")), "");
    let t = step(&st, "weapon.hud", &k("weap", r"c\turret"));
    assert_eq!((t.rung, t.donor.as_ref(), t.home.as_str()), (Rung::Absent, None, "halo3"));
    assert!(!Rung::Absent.fills() && Rung::Alias.fills());
}

/// Rung 4: an object the axis's sandbox borrows (bb's Elite is aa's
/// `a\elite`) is not its role's donor: the kind donor gives its facet, in
/// one sandbox and under a mix's HUD; an axis with an Elite of its own
/// gives that one at rung 2.
#[test]
fn rung_4_fills_a_borrowed_elite_from_the_kind_donor() {
    let mut r = set();
    let elite = k("bipd", r"a\elite");
    let st = steps(&mut r, None, "bb");
    let s = step(&st, "unit.hud", &elite);
    assert_eq!((s.rung, s.role.as_str(), s.donor.clone()), (Rung::Donor, "player.elite", Some(k("bipd", r"b\mp"))));
    // bb's Elite under aa's HUD is at home: it is aa's own.
    let st = steps(&mut r, Some(mix("aa", "bb", "bb")), "");
    assert_eq!(step(&st, "unit.hud", &elite).rung, Rung::Own);
    // Under cc's HUD: cc's own Elite.
    let st = steps(&mut r, Some(mix("cc", "bb", "bb")), "");
    let s = step(&st, "unit.hud", &elite);
    assert_eq!((s.rung, s.donor.clone()), (Rung::Role, Some(k("bipd", r"c\elite"))));
    // cc's Elite under bb's HUD: bb's Elite row is borrowed, so the kind donor.
    let st = steps(&mut r, Some(mix("bb", "cc", "cc")), "");
    let s = step(&st, "unit.hud", &k("bipd", r"c\elite"));
    assert_eq!((s.rung, s.donor.clone()), (Rung::Donor, Some(k("bipd", r"b\mp"))));
    // Out of multiplayer the Elite is no subject.
    let t = r.get("bb").unwrap().clone();
    assert!(resolve(&r, &t, false).unwrap().iter().all(|s| s.object != elite));
}

/// `dd`: an Elite of its own, a body made for AI that carries no HUD
/// (`hud: donor`), in a sandbox at home on the HUD axis.
const DD: &str = r"
sandbox: dd
name: D
prefix: 'd\'
health: halo1
hud: halo1
player:
  multiplayer: { group: bipd, path: 'd\mp' }
  campaign:    { group: bipd, path: 'd\camp' }
  elite:
    hud: donor
    unit: { group: bipd, path: 'd\elite' }
    arms: { group: mode, path: 'd\efp' }
donors:
  unit: player.multiplayer
";

/// An Elite of the axis's own sandbox that says its HUD is the donor's
/// takes the kind donor's, not its own; the same row without the word is
/// its own.
#[test]
fn an_elite_with_a_donor_hud_takes_the_kind_donors() {
    let mut r = set_of(&[("dd.sandbox.yaml", DD)]);
    let elite = k("bipd", r"d\elite");
    let st = steps(&mut r, None, "dd");
    let s = step(&st, "unit.hud", &elite);
    assert_eq!((s.rung, s.role.as_str(), s.donor.clone()), (Rung::Donor, "player.elite", Some(k("bipd", r"d\mp"))));
    // The player units are their own.
    assert_eq!(step(&st, "unit.hud", &k("bipd", r"d\mp")).rung, Rung::Own);
    // Without the word the Elite is its own, as before.
    let plain = DD.replace("    hud: donor\n", "");
    let mut r = set_of(&[("dd.sandbox.yaml", &plain)]);
    let st = steps(&mut r, None, "dd");
    assert_eq!(step(&st, "unit.hud", &elite).rung, Rung::Own);
    // Out of multiplayer the Elite is no subject.
    let t = r.get("dd").unwrap().clone();
    assert!(resolve(&r, &t, false).unwrap().iter().all(|s| s.object != elite));
}

/// Rung 5: a bound facet is never copied.
#[test]
fn rung_5_keeps_a_bound_facet() {
    let r = set();
    let aa = r.get("aa").unwrap();
    let bb = r.get("bb").unwrap();
    let bound = Facet {
        name: "unit.body".into(),
        kind: "unit".into(),
        axis: "hud".into(),
        fit: Fit::Bound,
        ladder: true,
        refit: false,
        holds: String::new(),
    };
    let subject = Subject {
        object: aa.player_multiplayer.clone(),
        role: "player.multiplayer".into(),
        kind: "unit",
    };
    let s = climb(&r, bb, &subject, &bound).unwrap();
    assert_eq!((s.rung, s.donor, s.home.as_str()), (Rung::Bound, None, "halo2"));
}

/// A portable facet with no row, alias or kind donor is a gap: an error
/// naming the object, the facet, the axis and its sandbox. The build
/// refuses it (`SandboxSource::new`); explain lists every gap.
#[test]
fn a_gap_is_a_named_error() {
    let no_donor = BB.replace("donors:\n  unit: player.multiplayer\n", "");
    let r = set_of(&[("aa.sandbox.yaml", AA), ("bb.sandbox.yaml", &no_donor)]);
    let t = r.get("bb").unwrap().clone();
    let g = resolve(&r, &t, true).unwrap_err();
    assert_eq!(
        g,
        Gap {
            object: k("bipd", r"a\elite"),
            role: "player.elite".into(),
            facet: "unit.hud".into(),
            axis: "hud".into(),
            sandbox: "bb".into(),
            kind: "unit".into(),
        }
    );
    let text = g.to_string();
    for want in [r"a\elite", "unit.hud", "axis hud", "sandbox bb", "donors.unit"] {
        assert!(text.contains(want), "{want}: {text}");
    }
    // A weapon role the HUD's sandbox has no row or alias for, and no
    // weapon donor: aa's sniper under bb's HUD.
    let aa = AA.replace("  weapon.turret: none\n", "  weapon.turret: none\n  weapon.sniper: { group: weap, path: 'a\\sniper' }\n");
    let mut r2 = set_of(&[("aa.sandbox.yaml", &aa), ("bb.sandbox.yaml", BB)]);
    let m = mix("bb", "aa", "aa");
    r2.add_mix(&m).unwrap();
    let t = r2.get(&m.id()).unwrap().clone();
    let g = resolve(&r2, &t, false).unwrap_err();
    assert_eq!((g.object.clone(), g.facet.as_str(), g.kind.as_str()), (k("weap", r"a\sniper"), "weapon.hud", "weapon"));
    // Explain lists the gap and every other step.
    let rep = explain(&r2, &m.id(), false).unwrap();
    assert_eq!(rep.gaps, vec![g]);
    assert!(rep.steps.iter().any(|s| s.object == k("weap", r"a\rifle") && s.rung == Rung::Role));
}

/// The report: the target, its axes, each ladder facet's steps with rung,
/// role, object and donor, the gaps, and the facets still given by the
/// axis's sandbox's own tables.
#[test]
fn explain_reports_each_step_and_the_tables() {
    let mut r = set();
    let m = mix("bb", "aa", "aa");
    r.add_mix(&m).unwrap();
    let rep = explain(&r, &m.id(), true).unwrap();
    assert_eq!(rep.target, m.id());
    assert!(rep.axes.contains(&("hud".into(), "bb".into())) && rep.axes.contains(&("weapons".into(), "aa".into())), "{:?}", rep.axes);
    assert!(rep.gaps.is_empty(), "{:?}", rep.gaps);
    assert!(rep.tables.contains(&("unit.movement".into(), "physics".into(), "aa".into())), "{:?}", rep.tables);
    assert!(!rep.tables.iter().any(|(f, _, _)| f == "unit.hud" || f == "weapon.hud"));
    let text = rep.to_string();
    for want in [
        m.id().as_str(),
        "axes: hud=bb weapons=aa",
        "unit.hud",
        "weapon.hud",
        r"2 role    player.multiplayer           a\mp.bipd <- b\mp.bipd  [hud: bb, home halo1]",
        r"3 alias   weapon.pistol                a\pistol.weap <- b\rifle.weap",
        "not on the ladder yet",
        "unit.movement      physics   aa",
    ] {
        assert!(text.contains(want), "{want:?} in\n{text}");
    }
    assert!(!text.contains("gaps"), "{text}");
    assert!(explain(&r, "zz", true).is_err());
}
