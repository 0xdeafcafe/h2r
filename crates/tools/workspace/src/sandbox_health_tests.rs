//! Halo 1's health meter in the player units' HUD, added or removed by the
//! build for the sandbox's `health` (docs/games/h1-runtime/health.md,
//! "HUD"), on invented tags laid out as the two HUDs it is added to
//! (`sandbox_health_meter_tests`). No game data.

use std::collections::BTreeSet;

use h1_convert::health_hud::{INPUT_BODY, INPUT_SHIELD, METER_SUFFIX, SPECIAL_SHIELD_METER, STRIP_BITMAP};
use hud_kit_core::walk::{DEPLETION_FRAME, DEPLETION_METER, LAYERED_VITALITY_METER, VITALITY_METER};
use map::FourCC;
use tags::defs::{Record, Target, Val, decode, default_record, encode};
use tags::repo::{Body, LooseTag, RawRes, Region, TagKey, TagSource};

use crate::edit::def_of;
use crate::sandbox::{Sandbox, resolve};
use crate::sandbox_health::{add_health, plate_of, remove_health, shader};
use crate::sandbox_health_meter::{Meter, Side};
use crate::sandbox_health_meter_tests::{h2, h2_shield_key, h2_tracker_key, h3, h3_border_key, h3_ramp_key};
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

fn point(x: f32, y: f32) -> Val {
    Val::List(vec![Val::Float(x), Val::Float(y)])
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

fn h2_hud() -> TagKey {
    k(b"nhdt", r"ui\hud\masterchief")
}

fn h3_hud() -> TagKey {
    k(b"nhdt", r"halo3\ui\chud\spartan_h3_hud")
}

const MODES: [(&str, &str, &str); 3] = [
    ("sequence_full", "offset_full", "registration_full"),
    ("sequence_half", "offset_half", "registration_half"),
    ("sequence_quarter", "offset_quarter", "registration_quarter"),
];

/// A bitmap widget on `anchor` drawing `bitmap`: its sequence and offset
/// in each screen mode.
fn widget(anchor: u32, bitmap: &TagKey, sequences: [i64; 3], offsets: [(i64, i64); 3]) -> Record {
    let def = def_of(FourCC(*b"nhdt")).unwrap();
    let mut w = default_record(def.child("bitmap_widgets").unwrap());
    w.set("anchor", Val::Enum(anchor)).unwrap();
    w.set("bitmap", as_ref(bitmap)).unwrap();
    for (mode, (sequence, offset, _)) in MODES.into_iter().enumerate() {
        w.set(sequence, Val::Int(sequences[mode])).unwrap();
        w.set(offset, pair(offsets[mode].0, offsets[mode].1)).unwrap();
    }
    w
}

fn hud_of(widgets: Vec<Record>) -> Record {
    let mut rec = default_record(def_of(FourCC(*b"nhdt")).unwrap());
    rec.set("bitmap_widgets", Val::Block(widgets)).unwrap();
    rec
}

/// An invented `nhdt` laid out as Halo 2's `ui\hud\masterchief`: a plain
/// widget at the centre of the screen, then at the bottom left the shield
/// meter, its frame and the motion tracker's background
/// (`sandbox_health_meter_tests::h2`).
fn hud_record() -> Record {
    let mut plain = widget(4, &k(b"bitm", "plain"), [0; 3], [(0, 0); 3]);
    plain.set("input_1", Val::Int(20)).unwrap();
    let mut shield = widget(2, &h2_shield_key(), [0, 2, 2], [(-1, -98), (-1, -76), (-1, -76)]);
    shield.set("special", Val::Int(SPECIAL_SHIELD_METER.into())).unwrap();
    shield.set("input_1", Val::Int(INPUT_SHIELD.into())).unwrap();
    let mut frame = widget(2, &h2_shield_key(), [1, 3, 3], [(-1, -99), (-1, -76), (-1, -76)]);
    frame.set("input_1", Val::Int(22)).unwrap();
    let tracker = widget(2, &h2_tracker_key(), [0, 1, 1], [(-1, -84), (-1, -63), (-1, -63)]);
    hud_of(vec![plain, shield, frame, tracker])
}

/// An invented `nhdt` laid out as the converted Halo 3 HUD: the shield's
/// border, then its meter on the shield input through `ammo_meter`, both
/// at the top centre under one scale effect
/// (`sandbox_health_meter_tests::h3`).
fn h3_record() -> Record {
    let def = def_of(FourCC(*b"nhdt")).unwrap();
    let mut effect = default_record(def.child("bitmap_widgets.effects").unwrap());
    effect.set("scale_flags", Val::Flags(1)).unwrap();
    let on_plate = |bitmap: &TagKey| {
        let mut w = widget(1, bitmap, [0; 3], [(272, -2); 3]);
        w.set("flags", Val::Flags(0xa100)).unwrap();
        w.set("effects", Val::Block(vec![effect.clone()])).unwrap();
        for (_, _, registration) in MODES {
            w.set(registration, point(0.5, 0.0)).unwrap();
        }
        w
    };
    let border = on_plate(&h3_border_key());
    let mut meter = on_plate(&h3_ramp_key());
    meter.set("input_1", Val::Int(INPUT_SHIELD.into())).unwrap();
    meter.set("shader", as_ref(&shader())).unwrap();
    hud_of(vec![border, meter])
}

fn meter_of(hud: &TagKey) -> Meter {
    if hud == &h3_hud() { h3().meter(hud) } else { h2().meter(hud) }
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

fn widgets_of(rec: &Record) -> &[Record] {
    match rec.get("bitmap_widgets") {
        Some(Val::Block(w)) => w,
        _ => panic!("no widgets"),
    }
}

fn widgets_mut(rec: &mut Record) -> &mut Vec<Record> {
    match rec.get_mut("bitmap_widgets") {
        Some(Val::Block(w)) => w,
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

/// A build of sandbox `health` whose player unit `unit` names the HUD
/// `hud`, over a store that holds both plates' bitmaps and the meter's
/// shader.
fn source(health: &str, hud_game: &str, unit_path: &str, hud: LooseTag) -> SandboxSource<Mem> {
    let scnr = k(b"scnr", r"levels\test\test");
    let matg = k(b"matg", r"globals\globals");
    let bipd = k(b"bipd", unit_path);
    let mut tags = vec![unit(&bipd, &hud.key), hud, LooseTag { key: shader(), body: Body::Tree(Default::default()) }];
    let mut raws = Vec::new();
    for fixture in [h2(), h3()] {
        tags.extend(fixture.art.into_values());
        raws.extend(fixture.raws);
    }
    let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let config = sandbox(health, hud_game, unit_path);
    let set = resolve(vec![Sandbox::parse("bb.sandbox.yaml", &config).unwrap()], &held).unwrap();
    SandboxSource::new(Mem(tags, raws), set, "bb", scnr, matg).unwrap()
}

#[test]
fn the_health_widget_is_the_shield_meters_with_the_body_and_the_clock_as_its_inputs() {
    let ammo = shader();
    let meter = meter_of(&h2_hud());
    let mut rec = hud_record();
    // The plate is the shield meter, its frame and the tracker; the plain
    // widget at another corner is no part of it.
    assert_eq!(plate_of(&rec, &ammo), Ok(Some(h2().plate)));
    assert_eq!(add_health(&mut rec, &meter, &ammo), Ok(true));
    let w = widgets_of(&rec);
    assert_eq!(w.len(), 5);
    let (shield, health) = (&w[1], &w[4]);
    assert_eq!(input(health), i64::from(INPUT_BODY));
    assert_eq!(health.get("input_2"), Some(&Val::Int(2)));
    assert_eq!(health.get("input_3"), Some(&Val::Int(0)));
    assert_eq!(health.get("input_4"), Some(&Val::Int(0)));
    // Beside the layered shield meter it takes that meter's colours.
    assert_eq!(health.get("special"), Some(&Val::Int(LAYERED_VITALITY_METER.into())));
    assert_eq!(health.get("bitmap"), Some(&as_ref(&meter.bitmap.key)));
    assert_eq!(health.get("shader"), Some(&as_ref(&ammo)));
    assert!(meter.bitmap.key.path.ends_with(METER_SUFFIX));
    // It is drawn from the shield meter's point, when the shield meter is.
    for field in ["anchor", "flags", "effects", "show_when_a", "show_when_c", "hide_when_a"] {
        assert_eq!(health.get(field), shield.get(field), "{field}");
    }
    assert_eq!(health.get("anchor"), Some(&Val::Enum(2)));
    for (mode, (sequence, offset, registration)) in MODES.into_iter().enumerate() {
        assert_eq!(health.get(offset), shield.get(offset));
        // Sequence 0 is the fullscreen image, 1 the split one.
        assert_eq!(health.get(sequence), Some(&Val::Int([0, 1, 1][mode])));
        let at = meter.modes[mode].registration;
        assert_eq!(health.get(registration), Some(&point(at.0, at.1)));
    }
    // Fullscreen: the band starts 4 texels left of the fill's top left and
    // 9 above it.
    assert_eq!(health.get("registration_full"), Some(&point(4.5 / 91.0, 9.5 / 32.0)));
    // A second add changes nothing; a remove undoes the first.
    assert_eq!(add_health(&mut rec, &meter, &ammo), Ok(false));
    assert_eq!(plate_of(&rec, &ammo), Ok(None));
    assert!(remove_health(&mut rec));
    assert!(!remove_health(&mut rec));
    assert_eq!(rec, hud_record());
    // A HUD with no shield meter has no place to take the widget from.
    let mut bare = hud_of(Vec::new());
    assert_eq!(add_health(&mut bare, &meter, &ammo), Err("the HUD has no shield meter".into()));
}

/// A Halo 2 biped (the sandbox's own unit) under Halo 1 health draws the
/// meter.
#[test]
fn a_halo2_biped_under_halo1_health_gets_the_meter() {
    let hud = h2_hud();
    let mut src = source("halo1", "halo2", r"objects\characters\masterchief\masterchief", tag_of(&hud, &hud_record()));
    let out = src.read(&hud).unwrap().unwrap();
    let w = widgets(&out);
    assert_eq!(w.len(), 5);
    assert_eq!(input(&w[4]), i64::from(INPUT_BODY));
    let meter = k(b"bitm", &format!("{}{METER_SUFFIX}", hud.path));
    assert_eq!(w[4].get("bitmap"), Some(&as_ref(&meter)));
    assert_eq!(w[4].get("shader"), Some(&as_ref(&shader())));
    assert_eq!(w[4].get("registration_full"), Some(&point(4.5 / 91.0, 9.5 / 32.0)));
    assert_eq!(w[4].get("registration_half"), Some(&point(4.5 / 72.0, 8.5 / 30.0)));
    assert_eq!(src.applied().health_huds, 1);
    // The build serves the bitmap it wrote, with its pixels: the
    // fullscreen band (91 x 32) and the split-screen one (72 x 30).
    assert!(src.keys().contains(&meter));
    let tag = src.read(&meter).unwrap().expect("the written bitmap");
    let rec = decode(def_of(meter.group).unwrap(), &tag).unwrap();
    let Some(Val::Block(images)) = rec.get("images") else { panic!("images") };
    let sizes: Vec<_> = images.iter().map(|i| (i.get("width").cloned(), i.get("height").cloned())).collect();
    assert_eq!(sizes, [(Some(Val::Int(91)), Some(Val::Int(32))), (Some(Val::Int(72)), Some(Val::Int(30)))]);
    for image in images {
        let Some(Val::Raw(tags::defs::RawVal::Res(res))) = image.get("lod_0") else { panic!("pixels") };
        assert_eq!(src.raw(res).unwrap().len(), res.len as usize);
    }
}

#[test]
fn a_plain_shield_with_regenerating_health_gets_a_warning_without_a_body_meter() {
    let hud = h3_hud();
    let mut src = source("halo2", "halo3", r"halo3\objects\characters\masterchief", tag_of(&hud, &h3_record()));
    let w = widgets(&src.read(&hud).unwrap().unwrap());
    assert_eq!(w.len(), 2);
    // The border laid on the meter turns red with it: the meter's inputs.
    assert_eq!(w[0].get("special"), Some(&Val::Int(DEPLETION_FRAME.into())));
    assert_eq!(input(&w[0]), i64::from(INPUT_SHIELD));
    assert_eq!(w[0].get("input_2"), Some(&Val::Int(2)));
    assert_eq!(w[0].get("bitmap"), Some(&as_ref(&h3_border_key())));
    assert_eq!(input(&w[1]), i64::from(INPUT_SHIELD));
    assert_eq!(w[1].get("input_2"), Some(&Val::Int(2)));
    assert_eq!(w[1].get("special"), Some(&Val::Int(DEPLETION_METER.into())));
    assert_eq!(w[1].get("bitmap"), Some(&as_ref(&h3_ramp_key())));
}

#[test]
fn halo1_health_with_the_halo3_hud_wraps_the_band_under_the_shield_border_at_the_shields_scale() {
    let hud = h3_hud();
    let ammo = shader();
    // The plate is the ramp, through the legacy shader, and its border.
    assert_eq!(plate_of(&h3_record(), &ammo), Ok(Some(h3().plate)));
    let mut src = source("halo1", "halo3", r"halo1\characters\cyborg\cyborg", tag_of(&hud, &h3_record()));
    let out = src.read(&hud).unwrap().unwrap();
    let w = widgets(&out);
    assert_eq!(src.applied().health_huds, 1);
    assert_eq!(w.len(), 3);
    let (shield, health) = (&w[1], &w[2]);
    // The shield meter keeps its input and gets its own warning; the
    // health meter is not taken for a shield meter.
    assert_eq!(input(shield), i64::from(INPUT_SHIELD));
    assert_eq!(shield.get("special"), Some(&Val::Int(DEPLETION_METER.into())));
    assert_eq!(input(health), i64::from(INPUT_BODY));
    assert_eq!(health.get("special"), Some(&Val::Int(VITALITY_METER.into())));
    assert_eq!(w[0].get("special"), Some(&Val::Int(DEPLETION_FRAME.into())));
    // The shield's scale effect, fit flags and point: the band is scaled
    // about the same point as the plate it wraps.
    let Some(Val::Block(effects)) = health.get("effects") else { panic!("effects") };
    assert_eq!(effects.len(), 1);
    assert_eq!(health.get("effects"), shield.get("effects"));
    assert_eq!(health.get("flags"), Some(&Val::Flags(0xa100)));
    assert_eq!(health.get("anchor"), Some(&Val::Enum(1)));
    for (sequence, offset, registration) in MODES {
        assert_eq!(health.get(sequence), Some(&Val::Int(0)));
        assert_eq!(health.get(offset), Some(&pair(272, -2)));
        // The band starts 5 texels left of the ramp's image, on its top row.
        assert_eq!(health.get(registration), Some(&point(160.5 / 321.0, 0.5 / 39.0)));
    }
    let meter = k(b"bitm", &format!("{}{METER_SUFFIX}", hud.path));
    assert_eq!(health.get("bitmap"), Some(&as_ref(&meter)));
    let rec = decode(def_of(meter.group).unwrap(), &src.read(&meter).unwrap().expect("the written bitmap")).unwrap();
    let Some(Val::Block(images)) = rec.get("images") else { panic!("images") };
    assert_eq!(images.len(), 1);
    assert_eq!((images[0].get("width"), images[0].get("height")), (Some(&Val::Int(321)), Some(&Val::Int(39))));
}

#[test]
fn a_special_shield_takes_priority_and_a_shield_mask_alone_is_insufficient() {
    let ammo = shader();
    let meter = meter_of(&h2_hud());
    let mut rec = hud_record();
    // A legacy meter on the shield input before the special shield meter.
    let w = widgets_mut(&mut rec);
    w[0].set("input_1", Val::Int(INPUT_SHIELD.into())).unwrap();
    w[0].set("shader", as_ref(&ammo)).unwrap();
    assert_eq!(add_health(&mut rec, &meter, &ammo), Ok(true));
    let w = widgets_mut(&mut rec);
    assert_eq!(w[4].get("offset_full"), Some(&pair(-1, -98)));
    assert_eq!(w[4].get("anchor"), Some(&Val::Enum(2)));
    w.truncate(1);
    w[0].set("shader", as_ref(&k(b"shad", r"ui\hud\mask"))).unwrap();
    assert_eq!(add_health(&mut rec, &meter, &ammo), Err("the HUD has no shield meter".into()));
}

#[test]
fn the_band_wraps_the_side_of_the_plate_that_faces_the_middle_of_the_screen() {
    let ammo = shader();
    for (anchor, side) in [(0, Side::Below), (1, Side::Below), (2, Side::Above), (3, Side::Above)] {
        let mut rec = hud_record();
        for w in widgets_mut(&mut rec).iter_mut().skip(1) {
            w.set("anchor", Val::Enum(anchor)).unwrap();
        }
        let plate = plate_of(&rec, &ammo).unwrap().expect("a plate");
        assert_eq!(plate.side, side, "anchor {anchor}");
        assert_eq!(plate.others.len(), 2);
    }
    // A shield meter at the centre of the screen has no such side.
    let mut rec = hud_record();
    widgets_mut(&mut rec)[1].set("anchor", Val::Enum(4)).unwrap();
    let err = plate_of(&rec, &ammo).unwrap_err();
    assert!(err.contains("not a corner of the screen"), "{err}");
    // Nor is the meter fitted to a plate the draw mirrors.
    let mut rec = hud_record();
    widgets_mut(&mut rec)[1].set("flags", Val::Flags(1)).unwrap();
    let err = plate_of(&rec, &ammo).unwrap_err();
    assert!(err.contains("mirrored"), "{err}");
}

#[test]
fn a_widget_drawn_from_another_basis_is_no_part_of_the_plate() {
    let ammo = shader();
    // Another registration: the tracker is not a whole number of the
    // shield image's texels away.
    let mut rec = hud_record();
    widgets_mut(&mut rec)[3].set("registration_half", point(0.5, 0.5)).unwrap();
    let plate = plate_of(&rec, &ammo).unwrap().expect("a plate");
    assert_eq!(plate.others.iter().map(|l| &l.bitmap).collect::<Vec<_>>(), [&h2_shield_key()]);
    // Under a scale effect, another point: the border scales about its own.
    let mut rec = h3_record();
    widgets_mut(&mut rec)[0].set("offset_full", pair(272, -4)).unwrap();
    let plate = plate_of(&rec, &ammo).unwrap().expect("a plate");
    assert!(plate.others.is_empty());
    // With no effect an offset only moves the image, and it stays.
    let mut rec = hud_record();
    widgets_mut(&mut rec)[2].set("offset_full", pair(-1, -120)).unwrap();
    let plate = plate_of(&rec, &ammo).unwrap().expect("a plate");
    assert_eq!(plate.others.len(), 2);
    assert_eq!(plate.others[0].offsets[0], (-1, -120));
}

/// The converter's copy of a HUD (`<name>_h1_health`) carries the energy
/// sword's strip on input 17: the build's meter takes its place.
#[test]
fn the_converters_strip_is_replaced_by_the_meter() {
    let ammo = shader();
    let meter = meter_of(&h2_hud());
    let mut rec = hud_record();
    let mut strip = widgets_of(&rec)[1].clone();
    strip.set("special", Val::Int(0)).unwrap();
    strip.set("input_1", Val::Int(INPUT_BODY.into())).unwrap();
    strip.set("bitmap", as_ref(&k(b"bitm", STRIP_BITMAP))).unwrap();
    strip.set("offset_full", pair(-1, -108)).unwrap();
    widgets_mut(&mut rec).push(strip);
    // The strip is neither a body meter of the HUD's own nor part of the plate.
    assert_eq!(plate_of(&rec, &ammo), Ok(Some(h2().plate)));
    assert_eq!(add_health(&mut rec, &meter, &ammo), Ok(true));
    let w = widgets_of(&rec);
    assert_eq!(w.len(), 5);
    assert_eq!(w.iter().filter(|w| input(w) == i64::from(INPUT_BODY)).count(), 1);
    assert_eq!(w[4].get("bitmap"), Some(&as_ref(&meter.bitmap.key)));
    assert!(remove_health(&mut rec));
    assert_eq!(rec, hud_record());
}

/// A Halo 1 biped (its HUD copy carries the widget) under Halo 2 health
/// does not.
#[test]
fn a_halo1_biped_under_halo2_health_does_not() {
    let hud = k(b"nhdt", r"halo1\ui\hud\masterchief_h1_health");
    let ammo = shader();
    let mut rec = hud_record();
    assert_eq!(add_health(&mut rec, &meter_of(&hud), &ammo), Ok(true));
    let mut src = source("halo2", "halo2", r"halo1\characters\cyborg\cyborg", tag_of(&hud, &rec));
    let out = src.read(&hud).unwrap().unwrap();
    let w = widgets(&out);
    assert_eq!(w.len(), 4);
    assert!(w.iter().all(|w| input(w) != i64::from(INPUT_BODY)));
    assert_eq!(src.applied().health_huds, 1);
}

/// A HUD no player unit names is the level's own, under either health.
#[test]
fn a_hud_no_player_unit_names_is_left_alone() {
    let hud = h2_hud();
    let other = k(b"nhdt", r"ui\hud\scoreboard");
    let mut src = source("halo1", "halo2", r"objects\characters\masterchief\masterchief", tag_of(&hud, &hud_record()));
    src.inner_mut().0.push(tag_of(&other, &hud_record()));
    let out = src.read(&other).unwrap().unwrap();
    assert_eq!(widgets(&out).len(), 4);
    assert_eq!(src.applied().health_huds, 0);
}

/// A store that lacks a bitmap of the shield plate or the shader the meter
/// draws through is that HUD's named gap: the HUD is served as the store
/// has it, and the level builds.
#[test]
fn a_store_lacking_a_tag_the_meter_needs_is_that_huds_named_gap() {
    let hud = h2_hud();
    for (lacking, named) in
        [(h2_shield_key(), "shield_meter"), (h2_tracker_key(), "motion_sensor"), (shader(), "ammo_meter")]
    {
        let unit = r"objects\characters\masterchief\masterchief";
        let stored = tag_of(&hud, &hud_record());
        let mut src = source("halo1", "halo2", unit, stored.clone());
        src.inner_mut().0.retain(|t| t.key != lacking);
        let out = src.read(&hud).unwrap().expect("the HUD");
        assert_eq!(out, stored, "{named}");
        // Read again: the gap is listed once.
        src.read(&hud).unwrap();
        let applied = src.applied();
        assert_eq!(applied.health_huds, 0);
        assert_eq!(applied.health_gaps.len(), 1, "{:?}", applied.health_gaps);
        let gap = &applied.health_gaps[0];
        assert_eq!(gap.hud, hud);
        assert!(gap.why.contains(named) && gap.why.contains("which the store lacks"), "{}", gap.why);
        assert!(gap.why.ends_with("it draws no health meter"), "{}", gap.why);
    }
}

/// A HUD the meter cannot be fitted to is that HUD's named gap, never the
/// level's failure: an empty HUD (a level with no HUD keeps an `nhdt` of
/// no widgets under the player's HUD's name) and a shield meter with no
/// side to wrap.
#[test]
fn a_hud_the_meter_is_refused_for_is_served_without_it_and_named() {
    let hud = h2_hud();
    let unit = r"objects\characters\masterchief\masterchief";
    let mut centred = hud_record();
    widgets_mut(&mut centred)[1].set("anchor", Val::Enum(4)).unwrap();
    for (rec, why) in [(hud_of(Vec::new()), "the HUD has no shield meter"), (centred, "not a corner of the screen")] {
        let stored = tag_of(&hud, &rec);
        let mut src = source("halo1", "halo2", unit, stored.clone());
        let out = src.read(&hud).unwrap().expect("the HUD");
        assert_eq!(out, stored, "{why}");
        let applied = src.applied();
        assert_eq!(applied.health_huds, 0);
        assert_eq!(applied.health_gaps.len(), 1, "{:?}", applied.health_gaps);
        assert_eq!(applied.health_gaps[0].hud, hud);
        assert!(applied.health_gaps[0].why.contains(why), "{}", applied.health_gaps[0].why);
        // No meter bitmap is served for it.
        let meter = k(b"bitm", &format!("{}{METER_SUFFIX}", hud.path));
        assert!(!src.keys().contains(&meter));
    }
    // A HUD that has health already, or the other health, has no gap.
    let mut src = source("halo2", "halo2", unit, tag_of(&hud, &hud_of(Vec::new())));
    src.read(&hud).unwrap();
    assert!(src.applied().health_gaps.is_empty());
}

/// Halo 1's own HUD (converted from its `unhi`) draws its health meter on
/// input 17 with Halo 1's meter bitmap and has no Halo 2 shield meter: it
/// already has health, so nothing is added and nothing is refused.
#[test]
fn a_hud_with_its_own_body_meter_already_has_health() {
    let ammo = shader();
    let meter = meter_of(&h2_hud());
    let h1_meter = k(b"bitm", "halo1\\ui\\hud\\bitmaps\\combined\\hud_unit_meters_meter");
    let mut w = widget(2, &h1_meter, [0; 3], [(0, 0); 3]);
    w.set("input_1", Val::Int(INPUT_BODY.into())).unwrap();
    let mut rec = hud_of(vec![w.clone()]);
    assert_eq!(plate_of(&rec, &ammo), Ok(None));
    assert_eq!(add_health(&mut rec, &meter, &ammo), Ok(false));
    assert!(!remove_health(&mut rec), "Halo 1's own meter is not the added one");
    // The converter's copy draws the energy sword's strip: that one goes.
    w.set("bitmap", as_ref(&k(b"bitm", STRIP_BITMAP))).unwrap();
    let mut rec = hud_of(vec![w]);
    assert!(remove_health(&mut rec));
    assert!(widgets_of(&rec).is_empty());
}
