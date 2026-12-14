//! A mix's vehicles draw the entry and flip prompts of the `hud`
//! sandbox's vehicle of their role (`vehicle.prompts` on the role ladder,
//! `crate::facets`): Halo 2's HUD code looks a prompt up in the HUD
//! globals' own `unic` by string id, which another game's names miss. On
//! invented tags; no game data.

use std::collections::BTreeSet;

use map::FourCC;
use tags::defs::{Str, Val, decode, default_record, encode};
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

const DRIVER: u32 = 1 << 2;
const GUNNER: u32 = 1 << 3;

fn string(text: &str) -> Val {
    Val::String(if text.is_empty() { Str::Null } else { Str::Text(text.into()) })
}

/// A vehicle with one seat per `(flags, prompt)` and the flip prompt `flip`.
fn vehicle(key: &TagKey, flip: &str, seats: &[(u32, &str)]) -> LooseTag {
    let def = def_of(FourCC(*b"vehi")).unwrap();
    let seat_def = def.child("seats").unwrap();
    let mut rec = default_record(def);
    rec.set("flip_message", string(flip)).unwrap();
    let block = seats
        .iter()
        .map(|(flags, prompt)| {
            let mut e = default_record(seat_def);
            e.set("flags", Val::Bytes(flags.to_le_bytes().to_vec())).unwrap();
            e.set("enter_seat_string", string(prompt)).unwrap();
            e
        })
        .collect();
    rec.set("seats", Val::Block(block)).unwrap();
    encode(def, key.clone(), &rec, Region::Metadata).unwrap()
}

/// The flip prompt and each seat's entry prompt.
fn prompts_of(tag: &LooseTag) -> (Option<Val>, Vec<Option<Val>>) {
    let rec = decode(def_of(tag.key.group).unwrap(), tag).unwrap();
    let seats = match rec.at("seats") {
        Some(Val::Block(b)) => b.iter().map(|s| s.at("enter_seat_string").cloned()).collect(),
        _ => Vec::new(),
    };
    (rec.at("flip_message").cloned(), seats)
}

fn text(s: &str) -> Option<Val> {
    Some(string(s))
}

/// A sandbox of `hud` model, one vehicle role `vehicle.warthog`, and the
/// roles `extra` ("name: path" rows).
fn sandbox(id: &str, prefix: &str, hud: &str, warthog: &str, extra: &str) -> Sandbox {
    let text = format!(
        "sandbox: {id}\nname: {id}\nprefix: '{prefix}'\nhealth: halo2\nhud: {hud}\nplayer:\n  \
         multiplayer: {{ group: bipd, path: '{prefix}unit' }}\n  campaign: {{ group: bipd, path: '{prefix}unit' }}\n\
         roles:\n  vehicle.warthog: {{ group: vehi, path: '{warthog}' }}\n{extra}"
    );
    Sandbox::parse(&format!("{id}.sandbox.yaml"), &text).unwrap()
}

/// `hud`'s HUD with `other`'s vehicles.
fn mix(hud: &str, other: &str) -> Mix {
    Mix {
        campaign_overrides: Default::default(),
        multiplayer_characters: None,
        hud: hud.into(),
        weapons: hud.into(),
        vehicles: other.into(),
        bipeds: hud.into(),
        characters: hud.into(),
        gameplay: hud.into(),
        campaign: hud.into(),
    }
}

fn filled(src: &SandboxSource<Mem>) -> usize {
    src.applied().fills.iter().filter(|f| f.facet == "vehicle.prompts").count()
}

/// A Halo 3 vehicle (its seats name Halo 3's strings) and a Halo 1 one
/// (none) under Halo 2's HUD draw the prompts of the HUD sandbox's vehicle
/// of their role, seat by seat of the same kind, which Halo 2's HUD globals
/// carry; under their own HUD model they keep theirs, and a vehicle the HUD
/// sandbox has no role for keeps its own and the build still makes.
#[test]
fn a_mixed_vehicles_prompts_are_the_hud_sandboxs_vehicles() {
    let h2 = k(b"vehi", r"v\warthog");
    let h3 = k(b"vehi", r"h3\v\warthog");
    let h3_only = k(b"vehi", r"h3\v\mauler");
    let tags = vec![
        vehicle(&h2, "flip_warthog", &[(DRIVER, "enter_driver"), (0, "enter_passenger"), (GUNNER, "enter_gunner")]),
        // Halo 3 lists the gunner before the passenger, and a second gunner.
        vehicle(
            &h3,
            "h3_flip",
            &[(DRIVER, "h3_driver"), (GUNNER, "h3_gunner"), (0, "h3_passenger"), (GUNNER, "")],
        ),
        vehicle(&h3_only, "h3_mauler_flip", &[(DRIVER, "h3_mauler")]),
        LooseTag { key: k(b"bipd", "unit"), body: Body::Tree(Default::default()) },
        LooseTag { key: k(b"bipd", r"h3\unit"), body: Body::Tree(Default::default()) },
    ];
    let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let scnr = k(b"scnr", r"levels\test\test");
    let matg = k(b"matg", r"globals\globals");
    let extra = format!("  vehicle.prowler: {{ group: vehi, path: '{}' }}\n", h3_only.path);
    let set = vec![
        sandbox("aa", "", "halo2", &h2.path, ""),
        sandbox("h3", r"h3\", "halo3", &h3.path, &extra),
    ];

    // Halo 3's vehicles under Halo 2's HUD.
    let mut r = resolve(set.clone(), &held).unwrap();
    let m = mix("aa", "h3");
    r.add_mix(&m).unwrap();
    let mut src = SandboxSource::new(Mem(tags.clone()), r, &m.id(), scnr.clone(), matg.clone()).unwrap();
    let got = prompts_of(&src.read(&h3).unwrap().unwrap());
    assert_eq!(
        got,
        (
            text("flip_warthog"),
            vec![text("enter_driver"), text("enter_gunner"), text("enter_passenger"), text("enter_gunner")]
        )
    );
    assert_eq!(filled(&src), 1);
    let fill = &src.applied().fills[0];
    assert_eq!((fill.object.clone(), fill.rung, fill.donor.clone()), (h3.clone(), Rung::Role, Some(h2.clone())));
    // A vehicle Halo 2 has no role for keeps its own prompts, and Halo 2's
    // own is as stored.
    assert_eq!(prompts_of(&src.read(&h3_only).unwrap().unwrap()), (text("h3_mauler_flip"), vec![text("h3_mauler")]));
    assert_eq!(prompts_of(&src.read(&h2).unwrap().unwrap()).0, text("flip_warthog"));
    assert_eq!(filled(&src), 1);

    // Under its own sandbox the vehicle keeps its prompts.
    let r = resolve(set, &held).unwrap();
    let mut src = SandboxSource::new(Mem(tags), r, "h3", scnr, matg).unwrap();
    let own = prompts_of(&src.read(&h3).unwrap().unwrap());
    assert_eq!(own.0, text("h3_flip"));
    assert_eq!(own.1[0], text("h3_driver"));
    assert_eq!(filled(&src), 0);
}

/// Under Halo 3's HUD the HUD globals' `unic` is still Halo 2's, so every
/// vehicle's prompt ids must be ones Halo 2's vehicles name: Halo 2's
/// Warthog keeps its own, Halo 3's takes its Halo 2 role's, and a Halo 3
/// vehicle with no Halo 2 role keeps its own and is a named step of the
/// report (rung `none`), not a silent miss.
#[test]
fn under_halo3s_hud_every_prompt_id_is_one_the_string_list_holds() {
    let h2 = k(b"vehi", r"v\warthog");
    let h3 = k(b"vehi", r"h3\v\mongoose");
    let h3_only = k(b"vehi", r"h3\v\mauler");
    let tags = vec![
        vehicle(&h2, "flip_warthog", &[(DRIVER, "enter_driver"), (0, "enter_passenger"), (GUNNER, "enter_gunner")]),
        vehicle(&h3, "h3_flip", &[(DRIVER, "h3_driver"), (0, "h3_passenger")]),
        vehicle(&h3_only, "h3_mauler_flip", &[(DRIVER, "h3_mauler")]),
        LooseTag { key: k(b"bipd", "unit"), body: Body::Tree(Default::default()) },
        LooseTag { key: k(b"bipd", r"h3\unit"), body: Body::Tree(Default::default()) },
    ];
    let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let scnr = k(b"scnr", r"levels\test\test");
    let matg = k(b"matg", r"globals\globals");
    let extra = format!("  vehicle.prowler: {{ group: vehi, path: '{}' }}\n", h3_only.path);
    let set = vec![
        sandbox("aa", "", "halo2", &h2.path, ""),
        sandbox("h3", r"h3\", "halo3", &h3.path, &extra),
    ];
    let mut r = resolve(set, &held).unwrap();
    // Halo 3's HUD with Halo 3's vehicles; Halo 2's string list.
    let m = mix("h3", "h3");
    r.add_mix(&m).unwrap();
    let report = crate::facets::explain(&r, &m.id(), false).unwrap();
    let kept: Vec<_> = report
        .steps
        .iter()
        .filter(|s| s.facet == "vehicle.prompts" && s.rung == Rung::Absent)
        .map(|s| s.object.clone())
        .collect();
    assert_eq!(kept, vec![h3_only.clone()]);

    let mut src = SandboxSource::new(Mem(tags.clone()), r, &m.id(), scnr, matg).unwrap();
    // The string list: every id Halo 2's vehicles name.
    let list: Vec<Val> = [&h2].iter().flat_map(|k| {
        let (flip, seats) = prompts_of(&Mem(tags.clone()).read(k).unwrap().unwrap());
        flip.into_iter().chain(seats.into_iter().flatten()).collect::<Vec<_>>()
    }).collect();
    let in_list = |v: &Option<Val>| v.as_ref().is_some_and(|v| list.contains(v));
    for key in [&h2, &h3] {
        let (flip, seats) = prompts_of(&src.read(key).unwrap().unwrap());
        assert!(in_list(&flip), "{key}: flip prompt");
        assert!(seats.iter().all(in_list), "{key}: seat prompts {seats:?}");
    }
    assert_eq!(
        prompts_of(&src.read(&h3).unwrap().unwrap()),
        (text("flip_warthog"), vec![text("enter_driver"), text("enter_passenger")])
    );
    assert_eq!(prompts_of(&src.read(&h3_only).unwrap().unwrap()).0, text("h3_mauler_flip"));
}
