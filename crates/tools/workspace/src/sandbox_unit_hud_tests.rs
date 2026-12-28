//! A mix's player unit draws the HUD of the `hud` sandbox's player unit
//! when its own sandbox carries no HUD for the `hud` sandbox's model
//! (`unit.hud` on the role ladder, `crate::facets`; the build's `bipd`
//! `unit +0x1a0`), on invented tags. No game data.

use std::collections::BTreeSet;

use map::FourCC;
use tags::defs::{Target, Val, decode, default_record, encode};
use tags::repo::{Body, LooseTag, RawRes, Region, TagKey, TagSource};
use vfs::level_map::Mix;

use crate::edit::def_of;
use crate::facets::Rung;
use crate::sandbox::{Sandbox, resolve};
use crate::sandbox_source::SandboxSource;

fn k(group: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(FourCC(*group), path)
}

#[derive(Default)]
struct Mem(Vec<LooseTag>);

impl TagSource for Mem {
    fn keys(&self) -> Vec<TagKey> {
        self.0.iter().map(|t| t.key.clone()).collect()
    }
    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        Ok(self.0.iter().find(|t| &t.key == key).cloned())
    }
    fn raw(&mut self, _: &RawRes) -> tags::repo::Result<Vec<u8>> {
        Err(tags::repo::Error::Invalid("no raw".into()))
    }
    fn groups(&self) -> Vec<map::TagGroup> {
        Vec::new()
    }
}

/// A player biped whose one HUD interface is `hud` and whose bounding
/// radius is `marker`, to see that nothing else of it changes.
fn biped(key: &TagKey, hud: &TagKey, marker: f32) -> LooseTag {
    biped_with_huds(key, &[hud], marker)
}

fn biped_with_huds(key: &TagKey, huds: &[&TagKey], marker: f32) -> LooseTag {
    let def = def_of(FourCC(*b"bipd")).unwrap();
    let mut rec = default_record(def);
    let interface = def.child("unit.hud_interfaces").unwrap();
    let rows = huds
        .iter()
        .map(|&hud| {
            let mut element = default_record(interface);
            element
                .set("hud_interface", Val::Ref { group: hud.group.as_u32(), target: Target::Key(hud.clone()) })
                .unwrap();
            element
        })
        .collect();
    rec.set("unit.hud_interfaces", Val::Block(rows)).unwrap();
    rec.set("unit.obje.bounding_radius", Val::Float(marker)).unwrap();
    encode(def, key.clone(), &rec, Region::Metadata).unwrap()
}

fn huds_of(tag: &LooseTag) -> Vec<TagKey> {
    let rec = decode(def_of(tag.key.group).unwrap(), tag).unwrap();
    match rec.at("unit.hud_interfaces") {
        Some(Val::Block(b)) => b
            .iter()
            .filter_map(|e| match e.get("hud_interface") {
                Some(Val::Ref { target: Target::Key(k), .. }) => Some(k.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn marker_of(tag: &LooseTag) -> Option<Val> {
    decode(def_of(tag.key.group).unwrap(), tag).unwrap().at("unit.obje.bounding_radius").cloned()
}

fn sandbox(id: &str, prefix: &str, hud: &str) -> Sandbox {
    sandbox_with(id, prefix, hud, "")
}

/// As [`sandbox`], with more rows after `player`'s units (an Elite, then
/// top-level rows such as `homes` and `donors`).
fn sandbox_with(id: &str, prefix: &str, hud: &str, more: &str) -> Sandbox {
    let text = format!(
        "sandbox: {id}\nname: {id}\nprefix: '{prefix}'\nhealth: halo2\nhud: {hud}\nplayer:\n  \
         multiplayer: {{ group: bipd, path: '{prefix}unit' }}\n  campaign: {{ group: bipd, path: '{prefix}unit' }}\n{more}"
    );
    Sandbox::parse(&format!("{id}.sandbox.yaml"), &text).unwrap()
}

fn mix(hud: &str, bipeds: &str) -> Mix {
    Mix {
        campaign_overrides: Default::default(),
        multiplayer_characters: None,
        hud: hud.into(),
        weapons: bipeds.into(),
        vehicles: bipeds.into(),
        bipeds: bipeds.into(),
        characters: bipeds.into(),
        gameplay: bipeds.into(),
        physics: bipeds.into(),
        campaign: bipeds.into(),
    }
}

/// The `unit.hud` fills the build wrote.
fn filled(src: &SandboxSource<Mem>) -> usize {
    src.applied().fills.iter().filter(|f| f.facet == "unit.hud").count()
}

/// Halo 3's Spartan under Halo 2's HUD draws Halo 2's player HUD, with
/// the shield meter Halo 2's HUD code draws itself; Halo 2's Spartan under
/// Halo 3's HUD draws Halo 3's (rung 2: the `hud` sandbox's unit of the
/// same role); one sandbox leaves the unit as stored (rung 1).
#[test]
fn a_mixed_player_unit_draws_the_hud_sandboxs_player_hud_when_one_is_halo_3() {
    let (h2_unit, h2_hud) = (k(b"bipd", "unit"), k(b"nhdt", r"ui\hud\masterchief"));
    let (h3_unit, h3_hud) = (k(b"bipd", r"h3\unit"), k(b"nhdt", r"h3\ui\chud\spartan_h3_hud"));
    let tags = vec![biped(&h2_unit, &h2_hud, 1.0), biped(&h3_unit, &h3_hud, 2.0)];
    let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let scnr = k(b"scnr", r"levels\test\test");
    let matg = k(b"matg", r"globals\globals");
    let set = vec![sandbox("aa", "", "halo2"), sandbox("hh", r"h3\", "halo3")];

    let build = |m: &Mix| {
        let mut r = resolve(set.clone(), &held).unwrap();
        r.add_mix(m).unwrap();
        SandboxSource::new(Mem(tags.clone()), r, &m.id(), scnr.clone(), matg.clone()).unwrap()
    };

    // Halo 3's biped under Halo 2's HUD: Halo 2's player HUD, nothing else changed.
    let mut src = build(&mix("aa", "hh"));
    let spartan = src.read(&h3_unit).unwrap().unwrap();
    assert_eq!(huds_of(&spartan), vec![h2_hud.clone()]);
    assert_eq!(marker_of(&spartan), Some(Val::Float(2.0)));
    assert_eq!(filled(&src), 1);
    let fill = &src.applied().fills[0];
    assert_eq!((fill.object.clone(), fill.rung, fill.donor.clone()), (h3_unit.clone(), Rung::Role, Some(h2_unit.clone())));
    // The HUD sandbox's own unit is as stored.
    assert_eq!(huds_of(&src.read(&h2_unit).unwrap().unwrap()), vec![h2_hud]);
    assert_eq!(filled(&src), 1);

    // Halo 2's biped under Halo 3's HUD: Halo 3's.
    let mut src = build(&mix("hh", "aa"));
    assert_eq!(huds_of(&src.read(&h2_unit).unwrap().unwrap()), vec![h3_hud.clone()]);
    assert_eq!(filled(&src), 1);

    // One sandbox: every unit keeps its own HUD.
    let r = resolve(set.clone(), &held).unwrap();
    let mut src = SandboxSource::new(Mem(tags.clone()), r, "hh", scnr, matg).unwrap();
    assert_eq!(huds_of(&src.read(&h3_unit).unwrap().unwrap()), vec![h3_hud]);
    assert_eq!(filled(&src), 0);
    assert!(src.steps().iter().all(|s| s.rung == Rung::Own), "{:?}", src.steps());
}

/// A declared home for both HUD models lets a unit keep its own
/// interfaces. A unit with only one home needs the other model's donor.
#[test]
fn a_unit_that_carries_the_hud_models_hud_keeps_its_own() {
    let (a_unit, a_hud) = (k(b"bipd", "unit"), k(b"nhdt", r"ui\hud\masterchief"));
    let (b_unit, b_hud) = (k(b"bipd", r"b\unit"), k(b"nhdt", r"b\hud"));
    let tags = vec![biped(&a_unit, &a_hud, 1.0), biped(&b_unit, &b_hud, 2.0)];
    let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let set = vec![
        sandbox("aa", "", "halo2"),
        sandbox_with("bb", r"b\", "halo1", "homes:\n  unit.hud: [halo1, halo2]\n"),
    ];
    let scnr = k(b"scnr", r"levels\test\test");
    let matg = k(b"matg", r"globals\globals");
    let build = |m: &Mix| {
        let mut r = resolve(set.clone(), &held).unwrap();
        r.add_mix(m).unwrap();
        SandboxSource::new(Mem(tags.clone()), r, &m.id(), scnr.clone(), matg.clone()).unwrap()
    };
    let mut src = build(&mix("aa", "bb"));
    assert_eq!(huds_of(&src.read(&b_unit).unwrap().unwrap()), vec![b_hud.clone()]);
    assert_eq!(filled(&src), 0);
    let step = src.steps().iter().find(|s| s.object == b_unit).unwrap();
    assert_eq!((step.rung, step.home.as_str()), (Rung::Own, "halo2"));
    // The other way: Halo 2's unit under Halo 1's HUD.
    let mut src = build(&mix("bb", "aa"));
    assert_eq!(huds_of(&src.read(&a_unit).unwrap().unwrap()), vec![b_hud]);
    assert_eq!(filled(&src), 1);
}

#[test]
fn multiplayer_species_draw_their_hud_axis_interfaces() {
    let spartan = k(b"bipd", "unit");
    let elite = k(b"bipd", "elite");
    let cyborg = k(b"bipd", r"h1\unit");
    let ai_elite = k(b"bipd", r"h1\elite");
    let spartan_hud = [k(b"nhdt", "spartan_campaign"), k(b"nhdt", "spartan_multiplayer")];
    let elite_hud = [k(b"nhdt", "elite_campaign"), k(b"nhdt", "elite_multiplayer")];
    let cyborg_hud = k(b"nhdt", r"h1\cyborg_hud");
    let scnr = k(b"scnr", r"levels\test\test");
    let matg = k(b"matg", r"globals\globals");
    let def = def_of(scnr.group).unwrap();
    let mut rec = default_record(def);
    rec.set("scenario_type", Val::Int(1)).unwrap();
    let mut tags = vec![
        biped_with_huds(&spartan, &[&spartan_hud[0], &spartan_hud[1]], 1.0),
        biped_with_huds(&elite, &[&elite_hud[0], &elite_hud[1]], 2.0),
        biped(&cyborg, &cyborg_hud, 3.0),
        biped_with_huds(&ai_elite, &[], 4.0),
        encode(def, scnr.clone(), &rec, Region::Metadata).unwrap(),
    ];
    for arms in ["elite_arms", r"h1\elite_arms"] {
        tags.push(LooseTag { key: k(b"mode", arms), body: Body::Tree(Default::default()) });
    }
    let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let h2 = sandbox_with(
        "aa",
        "",
        "halo2",
        "  elite:\n    unit: { group: bipd, path: elite }\n    arms: { group: mode, path: elite_arms }\n",
    );
    let h1 = sandbox_with(
        "bb",
        r"h1\",
        "halo1",
        "  elite:\n    hud: donor\n    unit: { group: bipd, path: 'h1\\elite' }\n    arms: { group: mode, path: 'h1\\elite_arms' }\ndonors:\n  unit: player.multiplayer\n",
    );
    let build = |m: &Mix| {
        let mut set = resolve(vec![h2.clone(), h1.clone()], &held).unwrap();
        set.add_mix(m).unwrap();
        SandboxSource::new(Mem(tags.clone()), set, &m.id(), scnr.clone(), matg.clone()).unwrap()
    };

    let mut h2_controls_hud = build(&mix("aa", "bb"));
    for (unit, huds, marker) in [(&cyborg, &spartan_hud, 3.0), (&ai_elite, &elite_hud, 4.0)] {
        let result = h2_controls_hud.read(unit).unwrap().unwrap();
        assert_eq!(huds_of(&result).as_slice(), huds.as_slice());
        assert_eq!(marker_of(&result), Some(Val::Float(marker)));
    }
    assert_eq!(filled(&h2_controls_hud), 2);

    for (bipeds, units) in [("aa", [&spartan, &elite]), ("bb", [&cyborg, &ai_elite])] {
        let mut h1_controls_hud = build(&mix("bb", bipeds));
        for unit in units {
            assert_eq!(
                huds_of(&h1_controls_hud.read(unit).unwrap().unwrap()),
                vec![cyborg_hud.clone()],
                "{unit}",
            );
        }
    }
}

/// The Elite is a subject of a multiplayer build only. A borrowed Elite
/// (outside its sandbox's prefix) takes the kind donor's HUD there; with no
/// kind donor it is a gap, and the build refuses it by object, facet and
/// axis. A campaign build leaves the Elite as stored.
#[test]
fn a_borrowed_elite_takes_the_kind_donors_hud_in_multiplayer() {
    let (a_unit, a_hud) = (k(b"bipd", "unit"), k(b"nhdt", r"ui\hud\masterchief"));
    let (b_unit, b_hud) = (k(b"bipd", r"b\unit"), k(b"nhdt", r"b\hud"));
    let elite = k(b"bipd", r"objects\elite_mp");
    let scnr = k(b"scnr", r"levels\test\test");
    let matg = k(b"matg", r"globals\globals");
    let elite_row = "  elite:\n    unit: { group: bipd, path: 'objects\\elite_mp' }\n    arms: { group: mode, path: 'b\\efp' }\n";
    for (mode, donors, ok) in [
        (1, "donors:\n  unit: player.multiplayer\n", true),
        (0, "", true),
        (1, "", false),
    ] {
        let def = def_of(scnr.group).unwrap();
        let mut rec = default_record(def);
        rec.set("scenario_type", Val::Int(mode)).unwrap();
        let tags = vec![
            biped(&a_unit, &a_hud, 1.0),
            biped(&b_unit, &b_hud, 2.0),
            biped(&elite, &a_hud, 3.0),
            encode(def, scnr.clone(), &rec, Region::Metadata).unwrap(),
            LooseTag { key: k(b"mode", r"b\efp"), body: Body::Tree(Default::default()) },
        ];
        let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
        let bb = sandbox_with("bb", r"b\", "halo1", &format!("{elite_row}{donors}"));
        let r = resolve(vec![sandbox("aa", "", "halo2"), bb], &held).unwrap();
        assert!(r.get("bb").unwrap().player_elite.is_some(), "the Elite is offered");
        match SandboxSource::new(Mem(tags), r, "bb", scnr.clone(), matg.clone()) {
            Ok(mut src) => {
                assert!(ok, "mode {mode}, {donors:?}: the build should fail");
                let want = if mode == 1 { b_hud.clone() } else { a_hud.clone() };
                let read = src.read(&elite).unwrap().unwrap();
                assert_eq!(huds_of(&read), vec![want], "mode {mode}");
                assert_eq!(marker_of(&read), Some(Val::Float(3.0)));
                assert_eq!(filled(&src), usize::from(mode == 1));
            }
            Err(e) => {
                assert!(!ok, "mode {mode}, {donors:?}: {e}");
                let e = e.to_string();
                for want in [r"objects\elite_mp", "player.elite", "unit.hud", "axis hud", "donors.unit"] {
                    assert!(e.contains(want), "{want}: {e}");
                }
            }
        }
    }
}
