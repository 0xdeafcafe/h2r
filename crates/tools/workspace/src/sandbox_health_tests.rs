//! Halo 1's health meter in the player units' HUD, added or removed by the
//! build for the sandbox's `health` (docs/games/h1-runtime/health.md,
//! "HUD"), on invented tags. No game data.

use std::collections::BTreeSet;

use h1_convert::health_hud::{INPUT_BODY, INPUT_SHIELD, SPECIAL_SHIELD_METER, STRIP_BITMAP, STRIP_SHADER};
use map::FourCC;
use tags::defs::{Record, Target, Val, decode, default_record, encode};
use tags::repo::{Body, LooseTag, RawRes, Region, TagKey, TagSource};

use crate::edit::def_of;
use crate::sandbox::{Sandbox, resolve};
use crate::sandbox_health::{add_health, remove_health, strip};
use crate::sandbox_source::SandboxSource;

fn k(group: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(FourCC(*group), path)
}

fn as_ref(key: &TagKey) -> Val {
    Val::Ref { group: key.group.as_u32(), target: Target::Key(key.clone()) }
}

fn pair(x: i64, y: i64) -> Val {
    Val::List(vec![Val::Int(x), Val::Int(y)])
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

/// An invented `nhdt`: a plain widget and a shield meter.
fn hud_record() -> Record {
    let def = def_of(FourCC(*b"nhdt")).unwrap();
    let el = def.child("bitmap_widgets").unwrap();
    let mut plain = default_record(el);
    plain.set("input_1", Val::Int(20)).unwrap();
    let mut shield = default_record(el);
    shield.set("special", Val::Int(SPECIAL_SHIELD_METER.into())).unwrap();
    shield.set("input_1", Val::Int(16)).unwrap();
    shield.set("sequence_full", Val::Int(2)).unwrap();
    shield.set("offset_full", pair(-1, -98)).unwrap();
    shield.set("offset_half", pair(-1, -76)).unwrap();
    shield.set("offset_quarter", pair(-1, -76)).unwrap();
    let mut rec = default_record(def);
    rec.set("bitmap_widgets", Val::Block(vec![plain, shield])).unwrap();
    rec
}

fn tag_of(key: &TagKey, rec: &Record) -> LooseTag {
    encode(def_of(key.group).unwrap(), key.clone(), rec, Region::Metadata).unwrap()
}

/// A unit (`bipd`) whose HUD interface is `hud`.
fn unit(key: &TagKey, hud: &TagKey) -> LooseTag {
    let def = def_of(FourCC(*b"bipd")).unwrap();
    let mut el = default_record(def.child("unit.hud_interfaces").unwrap());
    el.set("hud_interface", as_ref(hud)).unwrap();
    let mut rec = default_record(def);
    rec.set("unit.hud_interfaces", Val::Block(vec![el])).unwrap();
    tag_of(key, &rec)
}

fn widgets(tag: &LooseTag) -> Vec<Record> {
    let rec = decode(def_of(tag.key.group).unwrap(), tag).unwrap();
    match rec.get("bitmap_widgets") {
        Some(Val::Block(w)) => w.clone(),
        _ => panic!("no widgets"),
    }
}

fn input(w: &Record) -> i64 {
    match w.get("input_1") {
        Some(Val::Int(n)) => *n,
        _ => panic!("no input"),
    }
}

fn sandbox(health: &str, hud: &str, unit: &str) -> String {
    format!(
        "sandbox: bb\nname: B\nprefix: ''\nhealth: {health}\nhud: {hud}\nplayer:\n  \
         multiplayer: {{ group: bipd, path: '{unit}' }}\n  campaign: {{ group: bipd, path: '{unit}' }}\n"
    )
}

/// A build of sandbox `health` whose player unit `unit` names the HUD `hud`.
fn source(health: &str, hud_game: &str, unit_path: &str, hud: LooseTag) -> SandboxSource<Mem> {
    let (bitmap, shader) = strip();
    let scnr = k(b"scnr", r"levels\test\test");
    let matg = k(b"matg", r"globals\globals");
    let bipd = k(b"bipd", unit_path);
    let tags = vec![
        unit(&bipd, &hud.key),
        hud,
        LooseTag { key: bitmap, body: Body::Tree(Default::default()) },
        LooseTag { key: shader, body: Body::Tree(Default::default()) },
    ];
    let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let config = sandbox(health, hud_game, unit_path);
    let set = resolve(vec![Sandbox::parse("bb.sandbox.yaml", &config).unwrap()], &held).unwrap();
    SandboxSource::new(Mem(tags), set, "bb", scnr, matg).unwrap()
}

#[test]
fn the_health_widget_sits_above_the_shield_meter_on_the_body_input() {
    let (bitmap, shader) = strip();
    let mut rec = hud_record();
    assert_eq!(add_health(&mut rec, &bitmap, &shader), Ok(true));
    let Some(Val::Block(w)) = rec.get("bitmap_widgets") else { panic!("widgets") };
    assert_eq!(w.len(), 3);
    let h = &w[2];
    assert_eq!(input(h), i64::from(INPUT_BODY));
    assert_eq!(h.get("special"), Some(&Val::Int(0)));
    assert_eq!(h.get("sequence_full"), Some(&Val::Int(0)));
    // The strip is 8 high, 2 above the shield meter's top.
    assert_eq!(h.get("offset_full"), Some(&pair(-1, -108)));
    assert_eq!(h.get("bitmap"), Some(&as_ref(&bitmap)));
    assert_eq!(h.get("shader"), Some(&as_ref(&shader)));
    // A second add changes nothing; a remove undoes the first.
    assert_eq!(add_health(&mut rec, &bitmap, &shader), Ok(false));
    assert!(remove_health(&mut rec));
    assert!(!remove_health(&mut rec));
    let Some(Val::Block(w)) = rec.get("bitmap_widgets") else { panic!("widgets") };
    assert_eq!(w.len(), 2);
    // A HUD with no shield meter has no place to take the widget from.
    let mut bare = hud_record();
    bare.set("bitmap_widgets", Val::Block(Vec::new())).unwrap();
    assert!(add_health(&mut bare, &bitmap, &shader).is_err());
}

/// A Halo 2 biped (the sandbox's own unit) under Halo 1 health draws the
/// meter.
#[test]
fn a_halo2_biped_under_halo1_health_gets_the_meter() {
    let hud = k(b"nhdt", r"ui\hud\masterchief");
    let mut src = source("halo1", "halo2", r"objects\characters\masterchief\masterchief", tag_of(&hud, &hud_record()));
    let out = src.read(&hud).unwrap().unwrap();
    let w = widgets(&out);
    assert_eq!(w.len(), 3);
    assert_eq!(input(&w[2]), i64::from(INPUT_BODY));
    let (bitmap, _) = strip();
    assert_eq!(bitmap.path, STRIP_BITMAP);
    assert_eq!(w[2].get("bitmap"), Some(&as_ref(&bitmap)));
    assert_eq!(strip().1.path, STRIP_SHADER);
    assert_eq!(src.applied().health_huds, 1);
}

#[test]
fn halo1_health_with_the_halo3_hud_centres_the_strip_on_the_ordinary_shield_meter() {
    let hud = k(b"nhdt", r"halo3\ui\chud\spartan_h3_hud");
    let (bitmap, shader) = strip();
    let mut rec = hud_record();
    let Some(Val::Block(w)) = rec.get_mut("bitmap_widgets") else { panic!("widgets") };
    // A shield-driven overlay before the meter must not set its position.
    w[0].set("input_1", Val::Int(INPUT_SHIELD.into())).unwrap();
    w[1].set("special", Val::Int(0)).unwrap();
    w[1].set("shader", as_ref(&shader)).unwrap();
    let centre = Val::List(vec![Val::Float(0.5), Val::Float(0.0)]);
    let modes = [
        ("offset_full", "registration_full", 272),
        ("offset_half", "registration_half", 136),
        ("offset_quarter", "registration_quarter", 68),
    ];
    for (offset, registration, x) in modes {
        w[1].set(offset, pair(x, 14)).unwrap();
        w[1].set(registration, centre.clone()).unwrap();
    }
    let mut src = source("halo1", "halo3", r"halo1\characters\cyborg\cyborg", tag_of(&hud, &rec));
    let out = src.read(&hud).unwrap().unwrap();
    let w = widgets(&out);
    assert_eq!(src.applied().health_huds, 1);
    assert_eq!(w.len(), 3);
    assert_eq!(input(&w[1]), i64::from(INPUT_SHIELD));
    assert_eq!(input(&w[2]), i64::from(INPUT_BODY));
    assert_eq!(w[2].get("bitmap"), Some(&as_ref(&bitmap)));
    for (offset, registration, x) in modes {
        assert_eq!(w[2].get(offset), Some(&pair(x, 4)));
        assert_eq!(w[2].get(registration), Some(&centre));
    }
}

#[test]
fn a_special_shield_takes_priority_and_a_shield_mask_alone_is_insufficient() {
    let (bitmap, shader) = strip();
    let mut rec = hud_record();
    let Some(Val::Block(w)) = rec.get_mut("bitmap_widgets") else { panic!("widgets") };
    w[0].set("input_1", Val::Int(INPUT_SHIELD.into())).unwrap();
    w[0].set("shader", as_ref(&shader)).unwrap();
    assert_eq!(add_health(&mut rec, &bitmap, &shader), Ok(true));
    let Some(Val::Block(w)) = rec.get_mut("bitmap_widgets") else { panic!("widgets") };
    assert_eq!(w[2].get("offset_full"), Some(&pair(-1, -108)));
    w.truncate(1);
    w[0].set("shader", as_ref(&k(b"shad", r"ui\hud\mask"))).unwrap();
    assert_eq!(add_health(&mut rec, &bitmap, &shader), Err("the HUD has no shield meter".into()));
}

/// A Halo 1 biped (its HUD copy carries the widget) under Halo 2 health
/// does not.
#[test]
fn a_halo1_biped_under_halo2_health_does_not() {
    let hud = k(b"nhdt", r"halo1\ui\hud\masterchief_h1_health");
    let (bitmap, shader) = strip();
    let mut rec = hud_record();
    add_health(&mut rec, &bitmap, &shader).unwrap();
    let mut src = source("halo2", "halo2", r"halo1\characters\cyborg\cyborg", tag_of(&hud, &rec));
    let out = src.read(&hud).unwrap().unwrap();
    let w = widgets(&out);
    assert_eq!(w.len(), 2);
    assert!(w.iter().all(|w| input(w) != i64::from(INPUT_BODY)));
    assert_eq!(src.applied().health_huds, 1);
}

/// A HUD no player unit names is the level's own, under either health.
#[test]
fn a_hud_no_player_unit_names_is_left_alone() {
    let hud = k(b"nhdt", r"ui\hud\masterchief");
    let other = k(b"nhdt", r"ui\hud\scoreboard");
    let mut src = source("halo1", "halo2", r"objects\characters\masterchief\masterchief", tag_of(&hud, &hud_record()));
    src.inner_mut().0.push(tag_of(&other, &hud_record()));
    let out = src.read(&other).unwrap().unwrap();
    assert_eq!(widgets(&out).len(), 2);
    assert_eq!(src.applied().health_huds, 0);
}


/// Halo 1's own HUD (converted from its `unhi`) draws its health meter on
/// input 17 with Halo 1's meter bitmap and has no Halo 2 shield meter: it
/// already has health, so nothing is added and nothing is refused.
#[test]
fn a_hud_with_its_own_body_meter_already_has_health() {
    let (bitmap, shader) = strip();
    let h1_meter = k(b"bitm", "halo1\\ui\\hud\\bitmaps\\combined\\hud_unit_meters_meter");
    let def = def_of(FourCC(*b"nhdt")).unwrap();
    let mut rec = default_record(def);
    let mut w = default_record(def.child("bitmap_widgets").unwrap());
    w.set("input_1", Val::Int(INPUT_BODY.into())).unwrap();
    w.set("bitmap", as_ref(&h1_meter)).unwrap();
    rec.set("bitmap_widgets", Val::Block(vec![w])).unwrap();
    assert_eq!(add_health(&mut rec, &bitmap, &shader), Ok(false));
    assert!(!remove_health(&mut rec), "Halo 1's own meter is not the added strip");
}
