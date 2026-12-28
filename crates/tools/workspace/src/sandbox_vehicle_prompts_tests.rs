//! A mix's vehicles draw their own entry and flip prompts: Halo 2's HUD
//! code looks a prompt up in the HUD globals' own `unic` by string id, so a
//! prompt another game names is carried into that list with its own text
//! from a stored string list (`sandbox_source::prompt_text`); one with no
//! stored text takes the prompt of a Halo 2 sandbox's vehicle of its role
//! (`vehicle.prompts` on the role ladder, `crate::facets`). On invented
//! tags; no game data.

use std::collections::BTreeSet;

use map::FourCC;
use tags::defs::{Str, Val, decode, default_record, encode};
use tags::repo::{Body, LooseTag, Node, RawRes, Region, TagKey, TagSource, Tree, Value};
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
        physics: hud.into(),
        campaign: hud.into(),
    }
}

fn filled<S: TagSource>(src: &SandboxSource<S>) -> usize {
    src.applied().fills.iter().filter(|f| f.facet == "vehicle.prompts").count()
}

/// A Halo 3 vehicle (its seats name Halo 3's strings) and a Halo 1 one
/// (none) under Halo 2's HUD draw the prompts of the HUD sandbox's vehicle
/// of their role, seat by seat of the same kind, which Halo 2's HUD globals
/// carry (under Halo 3's own HUD model too: the list is Halo 2's), and a vehicle the HUD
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

    // Under its own sandbox, whose HUD model is Halo 3's, the vehicle still
    // draws the prompts of the Halo 2 sandbox's vehicle of its role: the
    // shipped HUD globals' string list is Halo 2's whatever the HUD model
    // (`facets::facet_sandbox`).
    let r = resolve(set, &held).unwrap();
    let mut src = SandboxSource::new(Mem(tags), r, "h3", scnr, matg).unwrap();
    let own = prompts_of(&src.read(&h3).unwrap().unwrap());
    assert_eq!(
        own,
        (
            text("flip_warthog"),
            vec![text("enter_driver"), text("enter_gunner"), text("enter_passenger"), text("enter_gunner")]
        )
    );
    assert_eq!(filled(&src), 1);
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

// ---- a vehicle's own text in the HUD's string list ----

/// A store with raw resources, by hash.
#[derive(Default)]
struct Store {
    tags: Vec<LooseTag>,
    raws: std::collections::HashMap<[u8; 32], Vec<u8>>,
}

impl TagSource for Store {
    fn keys(&self) -> Vec<TagKey> {
        self.tags.iter().map(|t| t.key.clone()).collect()
    }
    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        Ok(self.tags.iter().find(|t| &t.key == key).cloned())
    }
    fn raw(&mut self, raw: &RawRes) -> tags::repo::Result<Vec<u8>> {
        self.raws.get(&raw.hash).cloned().ok_or_else(|| tags::repo::Error::Invalid("no raw".into()))
    }
    fn groups(&self) -> Vec<map::TagGroup> {
        Vec::new()
    }
}

fn node(size: usize, fields: Vec<(u32, Value)>) -> Node {
    Node { bytes: vec![0; size], count: 1, size: size as u32, align: 4, fields }
}

/// The rows as the Halo 3 import stores them (`h3_store_strings`): the
/// string id's name and its text, Halo 3's interaction code U+E445 as
/// Halo 2's action U+E448.
const MONGOOSE_DRIVER: &str = "Hold \u{e448} to drive Mongoose";
const MONGOOSE_FLIP: &str = "Hold \u{e448} to flip Mongoose";

/// The HUD's string list, Halo 2's: four rows from row 0 of the table.
fn hud_list() -> TagKey {
    k(b"unic", r"ui\hud\hud_messages")
}

/// Halo 2, Halo 3 and Halo 1 sandboxes, each with a Warthog; Halo 3's also
/// has a Mongoose (no Halo 2 role). The store has the level's globals, its
/// HUD globals and their string list, and one Halo 3 string list that holds
/// the Mongoose's driver and flip text but not its passenger's, nor any of
/// the Halo 3 Warthog's.
fn mixed_store() -> (Store, Vec<Sandbox>) {
    let h2 = k(b"vehi", r"v\warthog");
    let h3 = k(b"vehi", r"halo3\v\warthog");
    let mongoose = k(b"vehi", r"halo3\v\mongoose");
    let h1 = k(b"vehi", r"halo1\v\warthog");
    let hudg = k(b"hudg", r"ui\hud\default");
    let mut list = node(0x34, Vec::new());
    list.bytes[0x12..0x14].copy_from_slice(&4i16.to_le_bytes());
    let rows = tags_rows(&[("mongoose_enter_driver", MONGOOSE_DRIVER), ("mongoose_flip", MONGOOSE_FLIP)]);
    let res = RawRes { origin: tags::repo::Origin::Local, len: rows.len() as u32, hash: tags::repo::sha256(&rows) };
    let mut store = Store::default();
    store.raws.insert(res.hash, rows);
    let tree = |nodes: Vec<Node>, raws: Vec<RawRes>| Body::Tree(Tree { nodes, raws, ..Tree::default() });
    store.tags = vec![
        vehicle(&h2, "flip_warthog", &[(DRIVER, "enter_driver"), (0, "enter_passenger"), (GUNNER, "enter_gunner")]),
        vehicle(&h3, "warthog_flip", &[(DRIVER, "warthog_driver"), (0, "warthog_passenger")]),
        vehicle(&mongoose, "mongoose_flip", &[(DRIVER, "mongoose_enter_driver"), (0, "mongoose_enter_passenger")]),
        // Halo 1's vehicles name Halo 2's prompts (h1-objects `rebuild`).
        vehicle(&h1, "flip_warthog", &[(DRIVER, "enter_driver"), (0, "enter_passenger")]),
        LooseTag {
            key: k(b"matg", r"globals\globals"),
            body: tree(
                vec![node(0x120, vec![(0x110, Value::Block(1))]), node(0x98, vec![(0x34, Value::Ref(hudg.clone()))])],
                Vec::new(),
            ),
        },
        LooseTag { key: hudg, body: tree(vec![node(0x488, vec![(0x3fc, Value::Ref(hud_list()))])], Vec::new()) },
        LooseTag { key: hud_list(), body: tree(vec![list], Vec::new()) },
        LooseTag { key: k(b"unic", r"halo3\ui\hud\hud_messages"), body: tree(vec![node(0x34, Vec::new())], vec![res]) },
        LooseTag { key: k(b"bipd", "unit"), body: Body::Tree(Default::default()) },
        LooseTag { key: k(b"bipd", r"halo3\unit"), body: Body::Tree(Default::default()) },
        LooseTag { key: k(b"bipd", r"halo1\unit"), body: Body::Tree(Default::default()) },
    ];
    let extra = format!("  vehicle.mongoose: {{ group: vehi, path: '{}' }}\n", mongoose.path);
    let set = vec![
        sandbox("aa", "", "halo2", &h2.path, ""),
        sandbox("h3", r"halo3\", "halo3", &h3.path, &extra),
        sandbox("h1", r"halo1\", "halo1", &h1.path, ""),
    ];
    (store, set)
}

fn tags_rows(rows: &[(&str, &str)]) -> Vec<u8> {
    let rows: Vec<(String, String)> = rows.iter().map(|(n, t)| ((*n).to_owned(), (*t).to_owned())).collect();
    tag_writers::locales::rows_payload(&rows)
}

/// The rows the served HUD list gains; none when it is served as stored.
fn gained(src: &mut SandboxSource<Store>) -> Vec<(String, String)> {
    let list = src.read(&hud_list()).unwrap().unwrap();
    let Some(res) = level_store::payload_of(&list).cloned() else { return Vec::new() };
    tag_writers::locales::appended_rows_of(&src.raw(&res).unwrap()).unwrap()
}

fn name(v: &Option<Val>) -> String {
    match v {
        Some(Val::String(Str::Text(n))) => n.clone(),
        other => panic!("not a string id: {other:?}"),
    }
}

/// Under each HUD (Halo 2's, Halo 3's, Halo 1's) a Halo 3 Mongoose's
/// driver and flip prompts name rows the HUD's string list gains, with the
/// Mongoose's own text; Halo 2's list rows stay as they are.
#[test]
fn a_halo3_mongooses_prompts_are_its_own_text_under_every_hud() {
    let mongoose = k(b"vehi", r"halo3\v\mongoose");
    for hud in ["aa", "h3", "h1"] {
        let (store, set) = mixed_store();
        let held: BTreeSet<TagKey> = store.tags.iter().map(|t| t.key.clone()).collect();
        let mut r = resolve(set, &held).unwrap();
        let m = mix(hud, "h3");
        r.add_mix(&m).unwrap();
        let mut src = SandboxSource::new(store, r, &m.id(), k(b"scnr", r"levels\test\test"), k(b"matg", r"globals\globals"))
            .unwrap();
        let (flip, seats) = prompts_of(&src.read(&mongoose).unwrap().unwrap());
        let rows = gained(&mut src);
        let text_of = |id: &str| rows.iter().find(|(n, _)| n == id).map(|(_, t)| t.as_str());
        assert_eq!(text_of(&name(&seats[0])), Some(MONGOOSE_DRIVER), "{hud}: driver {seats:?}");
        assert_eq!(text_of(&name(&flip)), Some(MONGOOSE_FLIP), "{hud}: flip {flip:?}");
        // The carried names are the Mongoose's own under its prefix.
        assert_eq!(name(&seats[0]), r"halo3\mongoose_enter_driver", "{hud}");
        assert!(rows.iter().all(|(n, _)| n.starts_with(r"halo3\")), "{hud}: {rows:?}");
        assert_eq!(src.applied().carried_prompts, 2, "{hud}");
        // Its prompts are its own: not a fill.
        assert_eq!(filled(&src), 0, "{hud}");
    }
}

/// Halo 2's Warthog, and Halo 1's (which names Halo 2's prompts), keep
/// their rows under every HUD, and the HUD's list is served as stored when
/// no vehicle carries a prompt.
#[test]
fn halo2_prompts_keep_their_rows() {
    let h2 = k(b"vehi", r"v\warthog");
    let h1 = k(b"vehi", r"halo1\v\warthog");
    for (hud, vehicles) in [("h3", "aa"), ("aa", "h1"), ("h1", "h1")] {
        let (store, set) = mixed_store();
        let held: BTreeSet<TagKey> = store.tags.iter().map(|t| t.key.clone()).collect();
        let mut r = resolve(set, &held).unwrap();
        let m = mix(hud, vehicles);
        r.add_mix(&m).unwrap();
        let mut src = SandboxSource::new(store, r, &m.id(), k(b"scnr", r"levels\test\test"), k(b"matg", r"globals\globals"))
            .unwrap();
        let key = if vehicles == "aa" { &h2 } else { &h1 };
        let (flip, seats) = prompts_of(&src.read(key).unwrap().unwrap());
        assert_eq!(flip, text("flip_warthog"), "{hud}/{vehicles}");
        assert_eq!(seats[..2], [text("enter_driver"), text("enter_passenger")], "{hud}/{vehicles}");
        assert_eq!(gained(&mut src), Vec::new(), "{hud}/{vehicles}");
        assert!(src.applied().prompt_gaps.is_empty(), "{hud}/{vehicles}: {:?}", src.applied().prompt_gaps);
    }
}

/// A prompt whose text no stored list holds is a named gap: with a Halo 2
/// role it takes the donor's prompt (the Halo 3 Warthog's driver seat gets
/// Halo 2's), without one it keeps its own (the Mongoose's passenger seat).
#[test]
fn a_prompt_with_no_text_is_a_named_gap() {
    let h3 = k(b"vehi", r"halo3\v\warthog");
    let mongoose = k(b"vehi", r"halo3\v\mongoose");
    let (store, set) = mixed_store();
    let held: BTreeSet<TagKey> = store.tags.iter().map(|t| t.key.clone()).collect();
    let mut r = resolve(set, &held).unwrap();
    let m = mix("h3", "h3");
    r.add_mix(&m).unwrap();
    let mut src =
        SandboxSource::new(store, r, &m.id(), k(b"scnr", r"levels\test\test"), k(b"matg", r"globals\globals")).unwrap();
    let warthog = prompts_of(&src.read(&h3).unwrap().unwrap());
    assert_eq!(warthog, (text("flip_warthog"), vec![text("enter_driver"), text("enter_passenger")]));
    let (_, seats) = prompts_of(&src.read(&mongoose).unwrap().unwrap());
    assert_eq!(seats[1], text("mongoose_enter_passenger"));
    let mut gaps: Vec<(TagKey, String)> =
        src.applied().prompt_gaps.iter().map(|g| (g.vehicle.clone(), g.name.clone())).collect();
    gaps.sort();
    assert_eq!(
        gaps,
        vec![
            (mongoose.clone(), "mongoose_enter_passenger".to_owned()),
            (h3.clone(), "warthog_driver".to_owned()),
            (h3.clone(), "warthog_flip".to_owned()),
            (h3.clone(), "warthog_passenger".to_owned()),
        ]
    );
    let line = src.applied().prompt_gaps[0].to_string();
    assert!(line.contains("vehicle.prompts") && line.contains("no stored string list"), "{line}");
}
