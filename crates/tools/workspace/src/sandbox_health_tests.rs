//! Halo 1's health meter in the player units' HUD, added or removed by the
//! build for the sandbox's `health` (docs/games/h1-runtime/health.md,
//! "HUD"), on invented tags. No game data.

use std::collections::BTreeSet;

use h1_convert::health_hud::{BACKING_SUFFIX, FILL_SUFFIX, INPUT_BODY, INPUT_SHIELD, SPECIAL_SHIELD_METER, STRIP_BITMAP};
use map::FourCC;
use tags::defs::{Record, Target, Val, decode, default_record, encode};
use tags::repo::{Body, LooseTag, RawRes, Region, TagKey, TagSource};

use crate::edit::def_of;
use crate::sandbox::{Sandbox, resolve};
use crate::sandbox_health::{add_health, remove_health, shaders, shield_of};
use crate::sandbox_health_strip::{Strips, make};
use crate::sandbox_health_strip_tests::invented_shield;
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
struct Mem(Vec<LooseTag>, Vec<(RawRes, Vec<u8>)>);

impl TagSource for Mem {
    fn keys(&self) -> Vec<TagKey> {
        self.0.iter().map(|t| t.key.clone()).collect()
    }
    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        Ok(self.0.iter().find(|t| &t.key == key).cloned())
    }
    fn raw(&mut self, raw: &RawRes) -> tags::repo::Result<Vec<u8>> {
        self.1
            .iter()
            .find(|(r, _)| r.hash == raw.hash)
            .map(|(_, b)| b.clone())
            .ok_or_else(|| tags::repo::Error::Invalid("no raw".into()))
    }
    fn groups(&self) -> Vec<map::TagGroup> {
        Vec::new()
    }
}

fn shield_key() -> TagKey {
    k(b"bitm", r"ui\hud\bitmaps\new_hud\meters\shield_meter")
}

/// An invented `nhdt`: a plain widget and a shield meter drawing sequence 0
/// of the invented shield bitmap (1 in split screen).
fn hud_record() -> Record {
    let def = def_of(FourCC(*b"nhdt")).unwrap();
    let el = def.child("bitmap_widgets").unwrap();
    let mut plain = default_record(el);
    plain.set("input_1", Val::Int(20)).unwrap();
    let mut shield = default_record(el);
    shield.set("special", Val::Int(SPECIAL_SHIELD_METER.into())).unwrap();
    shield.set("input_1", Val::Int(16)).unwrap();
    shield.set("bitmap", as_ref(&shield_key())).unwrap();
    shield.set("sequence_full", Val::Int(0)).unwrap();
    shield.set("sequence_half", Val::Int(1)).unwrap();
    shield.set("sequence_quarter", Val::Int(1)).unwrap();
    shield.set("offset_full", pair(-1, -98)).unwrap();
    shield.set("offset_half", pair(-1, -76)).unwrap();
    shield.set("offset_quarter", pair(-1, -76)).unwrap();
    let mut rec = default_record(def);
    rec.set("bitmap_widgets", Val::Block(vec![plain, shield])).unwrap();
    rec
}

/// The strips the build makes from the invented shield bitmap.
fn strips() -> Strips {
    let (tag, raws) = invented_shield(&shield_key());
    make(&shield_key(), &tag, [0, 1, 1], &mut |r| {
        raws.iter().find(|(x, _)| x.hash == r.hash).map(|(_, b)| b.clone()).ok_or_else(|| "no raw".to_owned())
    })
    .unwrap()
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
    let (ammo, backing) = shaders();
    let scnr = k(b"scnr", r"levels\test\test");
    let matg = k(b"matg", r"globals\globals");
    let bipd = k(b"bipd", unit_path);
    let (shield, raws) = invented_shield(&shield_key());
    let tags = vec![
        unit(&bipd, &hud.key),
        hud,
        shield,
        LooseTag { key: ammo, body: Body::Tree(Default::default()) },
        LooseTag { key: backing, body: Body::Tree(Default::default()) },
    ];
    let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let config = sandbox(health, hud_game, unit_path);
    let set = resolve(vec![Sandbox::parse("bb.sandbox.yaml", &config).unwrap()], &held).unwrap();
    SandboxSource::new(Mem(tags, raws), set, "bb", scnr, matg).unwrap()
}

#[test]
fn the_health_widgets_sit_above_the_shield_meter_with_the_fill_on_the_body_input() {
    let (ammo, backing) = shaders();
    let strips = strips();
    let mut rec = hud_record();
    assert_eq!(add_health(&mut rec, &strips, &ammo, &backing), Ok(true));
    let Some(Val::Block(w)) = rec.get("bitmap_widgets") else { panic!("widgets") };
    // The backing, then the fill over it.
    assert_eq!(w.len(), 4);
    let (back, fill) = (&w[2], &w[3]);
    assert_eq!(input(fill), i64::from(INPUT_BODY));
    assert_ne!(input(back), i64::from(INPUT_BODY));
    for h in [back, fill] {
        assert_eq!(h.get("special"), Some(&Val::Int(0)));
        // Sequence 0 is the fullscreen image, 1 the split one.
        assert_eq!(h.get("sequence_full"), Some(&Val::Int(0)));
        assert_eq!(h.get("sequence_half"), Some(&Val::Int(1)));
        assert_eq!(h.get("sequence_quarter"), Some(&Val::Int(1)));
        // The band starts 2 texels in and 2 down, the strip is 6 high and
        // 2 above the band's top: the shield's (-1, -98) becomes (1, -104),
        // and the split screen's (-1, -76) with its own band (1, 2) (0, -82).
        assert_eq!(h.get("offset_full"), Some(&pair(1, -104)));
        assert_eq!(h.get("offset_half"), Some(&pair(0, -82)));
        assert_eq!(h.get("offset_quarter"), Some(&pair(0, -82)));
    }
    assert_eq!(fill.get("bitmap"), Some(&as_ref(&strips.fill.key)));
    assert_eq!(fill.get("shader"), Some(&as_ref(&ammo)));
    assert_eq!(back.get("bitmap"), Some(&as_ref(&strips.backing.key)));
    assert_eq!(back.get("shader"), Some(&as_ref(&backing)));
    assert!(strips.fill.key.path.ends_with(FILL_SUFFIX));
    assert!(strips.backing.key.path.ends_with(BACKING_SUFFIX));
    // A second add changes nothing; a remove undoes the first.
    assert_eq!(add_health(&mut rec, &strips, &ammo, &backing), Ok(false));
    assert_eq!(shield_of(&rec, &ammo).map(|s| s.is_none()), Ok(true));
    assert!(remove_health(&mut rec));
    assert!(!remove_health(&mut rec));
    let Some(Val::Block(w)) = rec.get("bitmap_widgets") else { panic!("widgets") };
    assert_eq!(w.len(), 2);
    // A HUD with no shield meter has no place to take the widgets from.
    let mut bare = hud_record();
    bare.set("bitmap_widgets", Val::Block(Vec::new())).unwrap();
    assert!(add_health(&mut bare, &strips, &ammo, &backing).is_err());
}

/// A Halo 2 biped (the sandbox's own unit) under Halo 1 health draws the
/// meter.
#[test]
fn a_halo2_biped_under_halo1_health_gets_the_meter() {
    let hud = k(b"nhdt", r"ui\hud\masterchief");
    let mut src = source("halo1", "halo2", r"objects\characters\masterchief\masterchief", tag_of(&hud, &hud_record()));
    let out = src.read(&hud).unwrap().unwrap();
    let w = widgets(&out);
    assert_eq!(w.len(), 4);
    assert_eq!(input(&w[3]), i64::from(INPUT_BODY));
    let fill = k(b"bitm", &format!("{}{FILL_SUFFIX}", shield_key().path));
    let backing = k(b"bitm", &format!("{}{BACKING_SUFFIX}", shield_key().path));
    assert_eq!(w[3].get("bitmap"), Some(&as_ref(&fill)));
    assert_eq!(w[2].get("bitmap"), Some(&as_ref(&backing)));
    assert_eq!(w[3].get("shader"), Some(&as_ref(&shaders().0)));
    assert_eq!(w[2].get("shader"), Some(&as_ref(&shaders().1)));
    assert_eq!(src.applied().health_huds, 1);
    // The build serves the two bitmaps it wrote, with their pixels.
    assert!(src.keys().contains(&fill) && src.keys().contains(&backing));
    for key in [&fill, &backing] {
        let tag = src.read(key).unwrap().expect("a written bitmap");
        let rec = decode(def_of(key.group).unwrap(), &tag).unwrap();
        let Some(Val::Block(images)) = rec.get("images") else { panic!("images") };
        assert_eq!(images.len(), 2);
        for image in images {
            let Some(Val::Raw(tags::defs::RawVal::Res(res))) = image.get("lod_0") else { panic!("pixels") };
            assert_eq!(src.raw(res).unwrap().len(), res.len as usize);
        }
    }
}

#[test]
fn a_plain_shield_with_regenerating_health_gets_a_warning_without_a_body_meter() {
    let hud = k(b"nhdt", r"halo3\ui\chud\spartan_h3_hud");
    let mut rec = hud_record();
    let Some(Val::Block(w)) = rec.get_mut("bitmap_widgets") else { panic!("widgets") };
    w[0].set("input_1", Val::Int(INPUT_SHIELD.into())).unwrap();
    w[1].set("special", Val::Int(0)).unwrap();
    w[1].set("shader", as_ref(&shaders().0)).unwrap();
    let mut src = source("halo2", "halo3", r"halo3\objects\characters\masterchief", tag_of(&hud, &rec));
    let w = widgets(&src.read(&hud).unwrap().unwrap());
    assert_eq!(w.len(), 2);
    assert_eq!(w[0].get("special"), Some(&Val::Int(0)));
    assert_eq!(input(&w[1]), i64::from(INPUT_SHIELD));
    assert_eq!(w[1].get("input_2"), Some(&Val::Int(2)));
    assert_eq!(w[1].get("special"), Some(&Val::Int(hud_kit_core::walk::DEPLETION_METER.into())));
    assert_eq!(w[1].get("bitmap"), Some(&as_ref(&shield_key())));
}

#[test]
fn halo1_health_with_the_halo3_hud_centres_the_strip_on_the_ordinary_shield_meter() {
    let hud = k(b"nhdt", r"halo3\ui\chud\spartan_h3_hud");
    let ammo_shader = shaders().0;
    let mut rec = hud_record();
    let Some(Val::Block(w)) = rec.get_mut("bitmap_widgets") else { panic!("widgets") };
    // A shield-driven overlay before the meter must not set its position.
    w[0].set("input_1", Val::Int(INPUT_SHIELD.into())).unwrap();
    w[1].set("special", Val::Int(0)).unwrap();
    w[1].set("shader", as_ref(&ammo_shader)).unwrap();
    let centre = Val::List(vec![Val::Float(0.5), Val::Float(0.0)]);
    // The strip's own width differs from the shield bitmap's, so its
    // offset moves by half the difference to stay centred on the band:
    // full 12 of 16 (band at 2), split 6 of 8 (band at 1).
    let modes = [
        ("offset_full", "registration_full", 272, 272),
        ("offset_half", "registration_half", 136, 136),
        ("offset_quarter", "registration_quarter", 68, 68),
    ];
    for (offset, registration, x, _) in modes {
        w[1].set(offset, pair(x, 14)).unwrap();
        w[1].set(registration, centre.clone()).unwrap();
    }
    let mut src = source("halo1", "halo3", r"halo1\characters\cyborg\cyborg", tag_of(&hud, &rec));
    let out = src.read(&hud).unwrap().unwrap();
    let w = widgets(&out);
    assert_eq!(src.applied().health_huds, 1);
    assert_eq!(w.len(), 4);
    assert_eq!(input(&w[1]), i64::from(INPUT_SHIELD));
    assert_eq!(input(&w[3]), i64::from(INPUT_BODY));
    for h in [&w[2], &w[3]] {
        for (offset, registration, _, x) in modes {
            // Top centre: 6 high, 2 above the band's top row (2).
            assert_eq!(h.get(offset), Some(&pair(x, 14 + 2 - 2 - 6)));
            assert_eq!(h.get(registration), Some(&centre));
        }
    }
}

#[test]
fn a_special_shield_takes_priority_and_a_shield_mask_alone_is_insufficient() {
    let (ammo, backing) = shaders();
    let strips = strips();
    let mut rec = hud_record();
    let Some(Val::Block(w)) = rec.get_mut("bitmap_widgets") else { panic!("widgets") };
    w[0].set("input_1", Val::Int(INPUT_SHIELD.into())).unwrap();
    w[0].set("shader", as_ref(&ammo)).unwrap();
    assert_eq!(add_health(&mut rec, &strips, &ammo, &backing), Ok(true));
    let Some(Val::Block(w)) = rec.get_mut("bitmap_widgets") else { panic!("widgets") };
    assert_eq!(w[3].get("offset_full"), Some(&pair(1, -104)));
    w.truncate(1);
    w[0].set("shader", as_ref(&k(b"shad", r"ui\hud\mask"))).unwrap();
    assert_eq!(add_health(&mut rec, &strips, &ammo, &backing), Err("the HUD has no shield meter".into()));
}

/// A Halo 1 biped (its HUD copy carries the widget) under Halo 2 health
/// does not.
#[test]
fn a_halo1_biped_under_halo2_health_does_not() {
    let hud = k(b"nhdt", r"halo1\ui\hud\masterchief_h1_health");
    let (ammo, backing) = shaders();
    let mut rec = hud_record();
    add_health(&mut rec, &strips(), &ammo, &backing).unwrap();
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

/// A store that lacks the shield meter's bitmap or a shader the meter
/// draws through is a named build error, not a meter without it.
#[test]
fn a_store_lacking_a_tag_the_meter_needs_fails_naming_it() {
    let hud = k(b"nhdt", r"ui\hud\masterchief");
    let mut src = source("halo1", "halo2", r"objects\characters\masterchief\masterchief", tag_of(&hud, &hud_record()));
    src.inner_mut().0.retain(|t| t.key != shield_key());
    let err = src.read(&hud).unwrap_err().to_string();
    assert!(err.contains("shield_meter"), "{err}");
    let mut src = source("halo1", "halo2", r"objects\characters\masterchief\masterchief", tag_of(&hud, &hud_record()));
    let backing = shaders().1;
    src.inner_mut().0.retain(|t| t.key != backing);
    let err = src.read(&hud).unwrap_err().to_string();
    assert!(err.contains("widget_gradient_flash"), "{err}");
}

/// Halo 1's own HUD (converted from its `unhi`) draws its health meter on
/// input 17 with Halo 1's meter bitmap and has no Halo 2 shield meter: it
/// already has health, so nothing is added and nothing is refused.
#[test]
fn a_hud_with_its_own_body_meter_already_has_health() {
    let (ammo, backing) = shaders();
    let strips = strips();
    let h1_meter = k(b"bitm", "halo1\\ui\\hud\\bitmaps\\combined\\hud_unit_meters_meter");
    let def = def_of(FourCC(*b"nhdt")).unwrap();
    let mut rec = default_record(def);
    let mut w = default_record(def.child("bitmap_widgets").unwrap());
    w.set("input_1", Val::Int(INPUT_BODY.into())).unwrap();
    w.set("bitmap", as_ref(&h1_meter)).unwrap();
    rec.set("bitmap_widgets", Val::Block(vec![w.clone()])).unwrap();
    assert_eq!(add_health(&mut rec, &strips, &ammo, &backing), Ok(false));
    assert!(!remove_health(&mut rec), "Halo 1's own meter is not the added strip");
    // The converter's copy draws the energy sword's strip: that one goes.
    w.set("bitmap", as_ref(&k(b"bitm", STRIP_BITMAP))).unwrap();
    rec.set("bitmap_widgets", Val::Block(vec![w])).unwrap();
    assert!(remove_health(&mut rec));
}
