//! Converted reticles marked to turn red on an aim target
//! ([`crate::sandbox_reticle`]), on invented HUDs. No game data.

use hud_kit_core::walk::{FOLLOW_RETICLE, REST_RETICLE, SCOPE_BORDER, TARGET_INPUT, TARGET_RETICLE};
use map::FourCC;
use tags::defs::{Record, Target, Val, default_record};
use tags::repo::TagKey;

use crate::edit::def_of;
use crate::sandbox_reticle::{CENTRE, Marked, PLAIN_SHADER, TINTED_SHADER, mark};

fn shad(path: &str) -> Val {
    let k = TagKey::new(FourCC(*b"shad"), path);
    Val::Ref { group: k.group.as_u32(), target: Target::Key(k) }
}

fn widget(name: &str, anchor: u32, shader: &str, special: i64) -> Record {
    let def = def_of(FourCC(*b"nhdt")).unwrap();
    let mut w = default_record(def.child("bitmap_widgets").unwrap());
    w.set("name", Val::text(name)).unwrap();
    w.set("anchor", Val::Enum(anchor)).unwrap();
    w.set("shader", shad(shader)).unwrap();
    w.set("special", Val::Int(special)).unwrap();
    w
}

fn hud(widgets: Vec<Record>) -> Record {
    let mut rec = default_record(def_of(FourCC(*b"nhdt")).unwrap());
    rec.set("bitmap_widgets", Val::Block(widgets)).unwrap();
    rec
}

fn widgets(rec: &Record) -> &[Record] {
    match rec.get("bitmap_widgets") {
        Some(Val::Block(w)) => w,
        other => panic!("{other:?}"),
    }
}

fn int(w: &Record, f: &str) -> i64 {
    match w.get(f) {
        Some(Val::Int(n)) => *n,
        other => panic!("{f}: {other:?}"),
    }
}

#[test]
fn halo_1_reticles_follow_the_target_and_their_halves_keep_their_crop() {
    let mut rec = hud(vec![
        widget("h1_crosshair", CENTRE, PLAIN_SHADER, 0),
        widget("h1_crosshair", CENTRE, PLAIN_SHADER, 0x0400),
        widget("h1_crosshair", CENTRE, PLAIN_SHADER, 0x0401),
        widget("h1_scope", CENTRE, PLAIN_SHADER, 0),
    ]);
    assert_eq!(mark(&mut rec, r"ui\hud\h1\assault_rifle").unwrap(), Marked { reticles: 4, copies: 0, borders: 0 });
    let w = widgets(&rec);
    assert!(w.iter().all(|w| int(w, "input_4") == i64::from(TARGET_INPUT)));
    let specials: Vec<i64> = w.iter().map(|w| int(w, "special")).collect();
    assert_eq!(specials, [FOLLOW_RETICLE.into(), 0x0400, 0x0401, FOLLOW_RETICLE.into()]);
}

#[test]
fn a_baked_halo_3_reticle_rests_and_gets_a_red_copy_on_the_plain_shader() {
    let mut rec = hud(vec![widget("ar_crosshair", CENTRE, TINTED_SHADER, 0)]);
    let path = r"halo3\ui\chud\assault_rifle_h3_hud";
    assert_eq!(mark(&mut rec, path).unwrap(), Marked { reticles: 1, copies: 1, borders: 0 });
    let w = widgets(&rec);
    assert_eq!(w.len(), 2);
    assert_eq!(int(&w[0], "special"), i64::from(REST_RETICLE));
    assert_eq!(w[0].get("shader"), Some(&shad(TINTED_SHADER)));
    assert_eq!(int(&w[1], "special"), i64::from(TARGET_RETICLE));
    assert_eq!(w[1].get("shader"), Some(&shad(PLAIN_SHADER)));
    for x in w {
        assert_eq!(int(x, "input_4"), i64::from(TARGET_INPUT));
        assert_eq!(x.get("bitmap"), w[0].get("bitmap"));
    }
    // A second pass changes nothing.
    let once = rec.clone();
    assert_eq!(mark(&mut rec, path).unwrap(), Marked::default());
    assert_eq!(rec, once);
}

#[test]
fn only_the_aim_art_in_a_scope_follows_the_target() {
    let mut rec = hud(vec![
        widget("scope", CENTRE, TINTED_SHADER, 0),
        widget("scope_distance_meter", CENTRE, TINTED_SHADER, 0),
        widget("scope_crosshair1", CENTRE, TINTED_SHADER, 0),
    ]);
    let path = r"halo3\ui\chud\battle_rifle_h3_hud";
    assert_eq!(mark(&mut rec, path).unwrap(), Marked { reticles: 1, copies: 1, borders: 1 });
    let w = widgets(&rec);
    assert_eq!(int(&w[0], "special"), i64::from(SCOPE_BORDER));
    assert_eq!(int(&w[1], "special"), 0);
    assert_eq!(int(&w[2], "special"), i64::from(REST_RETICLE));
    assert_eq!(mark(&mut rec, path).unwrap(), Marked::default());
}

#[test]
fn an_unbaked_halo_3_reticle_follows_only_in_a_halo_3_hud() {
    let mut h3 = hud(vec![widget("ar_crosshair", CENTRE, PLAIN_SHADER, 0)]);
    assert_eq!(mark(&mut h3, r"halo3\ui\chud\ar_h3_hud").unwrap().reticles, 1);
    assert_eq!(int(&widgets(&h3)[0], "special"), i64::from(FOLLOW_RETICLE));
    let mut stock = hud(vec![widget("ar_crosshair", CENTRE, PLAIN_SHADER, 0)]);
    assert_eq!(mark(&mut stock, r"ui\hud\battle_rifle").unwrap(), Marked::default());
}

#[test]
fn stock_and_off_centre_widgets_are_left_alone() {
    let mut with_input = widget("crosshair", CENTRE, r"ui\hud\shaders\crosshair", 0);
    with_input.set("input_1", Val::Int(i64::from(TARGET_INPUT))).unwrap();
    let mut h1_with_input = widget("h1_crosshair", CENTRE, PLAIN_SHADER, 0);
    h1_with_input.set("input_1", Val::Int(0x30)).unwrap();
    let rec = hud(vec![
        with_input,
        h1_with_input,
        widget("panel", 1, TINTED_SHADER, 0),
        widget("centre_art", CENTRE, TINTED_SHADER, 0),
        widget("h1_crosshair", 1, PLAIN_SHADER, 0),
        widget("digit", CENTRE, TINTED_SHADER, 0x0100),
        widget("h1_crosshair", CENTRE, TINTED_SHADER, 0x0400),
        widget("centre_art", CENTRE, r"ui\hud\shaders\other", 0),
    ]);
    let mut marked = rec.clone();
    assert_eq!(mark(&mut marked, r"ui\hud\masterchief").unwrap(), Marked::default());
    assert_eq!(marked, rec);
}
