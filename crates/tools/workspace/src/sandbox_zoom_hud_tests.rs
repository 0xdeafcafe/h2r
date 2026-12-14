//! A zooming weapon that draws another game's weapon HUD gets a copy of it
//! with zoom pieces (`crate::sandbox_zoom_hud`), on invented tags. No game
//! data.

use std::collections::BTreeSet;

use map::FourCC;
use tags::defs::{Record, Target, Val, decode, default_record, encode};
use tags::repo::{Body, LooseTag, RawRes, Region, TagKey, TagSource};
use vfs::level_map::Mix;

use crate::edit::def_of;
use crate::sandbox::{Sandbox, resolve};
use crate::sandbox_source::SandboxSource;

fn k(group: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(FourCC(*group), path)
}

fn as_ref(key: &TagKey) -> Val {
    Val::Ref { group: key.group.as_u32(), target: Target::Key(key.clone()) }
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

/// A weapon with a HUD and a zoom (`levels` 0: none).
fn weapon(key: &TagKey, hud: &TagKey, levels: i64, range: f32) -> LooseTag {
    let def = def_of(FourCC(*b"weap")).unwrap();
    let mut rec = default_record(def);
    rec.set("hud", as_ref(hud)).unwrap();
    rec.set("magnification_levels", Val::Int(levels)).unwrap();
    rec.set("magnification_range", Val::List(vec![Val::Float(range), Val::Float(range)])).unwrap();
    encode(def, key.clone(), &rec, Region::Metadata).unwrap()
}

fn gate(rec: &mut Record, field: &str, n: i64) {
    let v = match rec.get(field) {
        Some(Val::Int(_)) => Val::Int(n),
        _ => Val::Flags(n as u32),
    };
    rec.set(field, v).unwrap();
}

/// A HUD with a panel widget, shown on `0x50` and hidden zoomed, and, with
/// `scope`, a zoom label widget and a scope screen effect.
fn hud(key: &TagKey, scope: bool) -> LooseTag {
    let def = def_of(FourCC(*b"nhdt")).unwrap();
    let mut root = default_record(def);
    let mut panel = default_record(def.child("bitmap_widgets").unwrap());
    gate(&mut panel, "show_when_a", 0x50);
    gate(&mut panel, "hide_when_a", 0x180);
    let mut widgets = vec![panel];
    let mut effects = Vec::new();
    if scope {
        let mut label = default_record(def.child("bitmap_widgets").unwrap());
        gate(&mut label, "show_when_a", 0x90);
        gate(&mut label, "hide_when_a", 0x140);
        widgets.push(label);
        let mut mask = default_record(def.child("screen_effects").unwrap());
        let words = |a: i64| Val::List([a, 0, 1, 0].into_iter().map(Val::Int).collect());
        mask.set("show_when", words(0x190)).unwrap();
        mask.set("hide_when", words(0x40)).unwrap();
        effects.push(mask);
    }
    root.set("bitmap_widgets", Val::Block(widgets)).unwrap();
    root.set("screen_effects", Val::Block(effects)).unwrap();
    encode(def, key.clone(), &root, Region::Metadata).unwrap()
}

fn sandbox(id: &str, prefix: &str, hud: &str, roles: &str) -> Sandbox {
    let zoom = if roles.contains("weapon.rifle.battle") { "zoom_donors: [weapon.rifle.battle]\n" } else { "" };
    sandbox_with(id, prefix, hud, roles, zoom)
}

/// A sandbox file with `zoom` (top-level rows) before its roles.
fn sandbox_with(id: &str, prefix: &str, hud: &str, roles: &str, zoom: &str) -> Sandbox {
    let text = format!(
        "sandbox: {id}\nname: {id}\nprefix: '{prefix}'\nhealth: halo2\nhud: {hud}\nplayer:\n  \
         multiplayer: {{ group: bipd, path: '{prefix}unit' }}\n  campaign: {{ group: bipd, path: '{prefix}unit' }}\n\
         {zoom}roles:\n{roles}"
    );
    Sandbox::parse(&format!("{id}.sandbox.yaml"), &text).unwrap()
}

fn mix(hud: &str, weapons: &str) -> Mix {
    Mix {
        campaign_overrides: Default::default(),
        multiplayer_characters: None,
        hud: hud.into(),
        weapons: weapons.into(),
        vehicles: hud.into(),
        bipeds: hud.into(),
        characters: hud.into(),
        gameplay: hud.into(),
        campaign: hud.into(),
    }
}

struct Fx {
    tags: Vec<LooseTag>,
    held: BTreeSet<TagKey>,
    br: TagKey,
    pistol: TagKey,
}

/// Halo 2's magnum (no zoom pieces), battle rifle and carbine (zoom pieces)
/// and a plain SMG; Halo 1's pistol, which zooms one level at 2x, and a
/// rifle that does not.
fn fixture(h1_levels: i64, h1_range: f32) -> Fx {
    let magnum = (k(b"weap", "magnum"), k(b"nhdt", r"ui\hud\magnum"));
    let br = (k(b"weap", "br"), k(b"nhdt", r"ui\hud\br"));
    let carbine = (k(b"weap", "carbine"), k(b"nhdt", r"ui\hud\carbine"));
    let h1 = (k(b"weap", r"h1\pistol"), k(b"nhdt", r"h1\pistol_hud"));
    let tags = vec![
        weapon(&magnum.0, &magnum.1, 0, 0.0),
        weapon(&br.0, &br.1, 1, 2.0),
        weapon(&carbine.0, &carbine.1, 1, 2.0),
        weapon(&h1.0, &h1.1, h1_levels, h1_range),
        hud(&magnum.1, false),
        hud(&br.1, true),
        hud(&carbine.1, true),
        hud(&h1.1, false),
        LooseTag { key: k(b"bipd", "unit"), body: Body::Tree(Default::default()) },
        LooseTag { key: k(b"bipd", r"h1\unit"), body: Body::Tree(Default::default()) },
    ];
    let held = tags.iter().map(|t| t.key.clone()).collect();
    Fx { tags, held, br: br.0, pistol: h1.0 }
}

fn build(fx: &Fx, h1_row: &str) -> tags::repo::Result<SandboxSource<Mem>> {
    let aa = sandbox(
        "aa",
        "",
        "halo2",
        "  weapon.pistol: { group: weap, path: magnum }\n  weapon.carbine: { group: weap, path: carbine }\n  \
         weapon.rifle.battle: { group: weap, path: br }\n",
    );
    let bb = sandbox("bb", r"h1\", "halo1", &format!("  weapon.pistol: {{ group: weap, path: 'h1\\pistol'{h1_row} }}\n"));
    let mut r = resolve(vec![aa, bb], &fx.held).unwrap();
    let m = mix("aa", "bb");
    r.add_mix(&m).unwrap();
    SandboxSource::new(
        Mem(fx.tags.clone()),
        r,
        &m.id(),
        k(b"scnr", r"levels\test\test"),
        k(b"matg", r"globals\globals"),
    )
}

fn rec(tag: &LooseTag) -> Record {
    decode(def_of(tag.key.group).unwrap(), tag).unwrap()
}

fn count(r: &Record, block: &str) -> usize {
    match r.get(block) {
        Some(Val::Block(b)) => b.len(),
        _ => 0,
    }
}

/// The Halo 1 pistol zooms and the magnum's panel has no zoom piece: it
/// draws its own copy, the panel plus the battle rifle's label and scope
/// effect; the magnum's own HUD tag is not touched.
#[test]
fn a_zooming_weapon_under_a_hud_with_no_zoom_gets_a_copy_with_zoom_pieces() {
    let fx = fixture(1, 2.0);
    let mut src = build(&fx, "").unwrap();
    let pistol = src.read(&fx.pistol).unwrap().unwrap();
    let derived = k(b"nhdt", r"h1\pistol_zoom_hud");
    assert_eq!(rec(&pistol).get("hud"), Some(&as_ref(&derived)));
    assert!(src.keys().contains(&derived));
    let hud = rec(&src.read(&derived).unwrap().unwrap());
    // The magnum's panel, then the label; the mask.
    assert_eq!(count(&hud, "bitmap_widgets"), 2);
    assert_eq!(count(&hud, "screen_effects"), 1);
    assert!(crate::sandbox_zoom_hud::has_zoom(&hud));
    let z = &src.applied().zoom_huds;
    assert_eq!(z.len(), 1);
    assert_eq!((&z[0].weapon, &z[0].hud, &z[0].zoom_from, z[0].pieces), (&fx.pistol, &derived, &Some(fx.br.clone()), 2));
    assert_eq!(z[0].labels, 0, "the fixture's label is unnamed art");
    // The donor's HUD is as stored.
    let magnum = rec(&src.read(&k(b"nhdt", r"ui\hud\magnum")).unwrap().unwrap());
    assert_eq!(count(&magnum, "bitmap_widgets"), 1);
}

/// A weapon that does not zoom keeps the donor's HUD itself.
#[test]
fn a_weapon_that_does_not_zoom_draws_the_donors_hud() {
    let fx = fixture(0, 0.0);
    let mut src = build(&fx, "").unwrap();
    let pistol = src.read(&fx.pistol).unwrap().unwrap();
    assert_eq!(rec(&pistol).get("hud"), Some(&as_ref(&k(b"nhdt", r"ui\hud\magnum"))));
    assert!(src.applied().zoom_huds.is_empty());
}

/// A zoom piece's donor is the HUD sandbox's weapon of the nearest zoom,
/// then its `zoom_donors` order: a weapon at 4x does not take the 2x ones
/// when a nearer one exists, and ties go to the battle rifle, not the
/// carbine that sorts first.
#[test]
fn the_zoom_donor_is_the_nearest_zoom_then_the_listed_order() {
    let mut fx = fixture(1, 2.0);
    let mut src = build(&fx, "").unwrap();
    src.read(&fx.pistol).unwrap();
    assert_eq!(src.applied().zoom_huds[0].zoom_from, Some(fx.br.clone()));
    // Make the carbine the nearer zoom: it is the donor.
    let carbine = k(b"weap", "carbine");
    let hud = k(b"nhdt", r"ui\hud\carbine");
    fx.tags.retain(|t| t.key != carbine);
    fx.tags.push(weapon(&carbine, &hud, 1, 4.0));
    let i = fx.tags.iter().position(|t| t.key == fx.pistol).unwrap();
    fx.tags[i] = weapon(&fx.pistol, &k(b"nhdt", r"h1\pistol_hud"), 1, 4.0);
    let mut src = build(&fx, "").unwrap();
    src.read(&fx.pistol).unwrap();
    assert_eq!(src.applied().zoom_huds[0].zoom_from, Some(carbine));
}

/// With no weapon of the HUD sandbox to take zoom from, the build fails
/// naming the weapon, unless the row opts out.
#[test]
fn a_zooming_weapon_with_no_zoom_hud_is_an_error_unless_its_row_opts_out() {
    let mut fx = fixture(1, 2.0);
    fx.tags.retain(|t| t.key.path != "br" && t.key.path != "carbine" && t.key.path != r"ui\hud\br" && t.key.path != r"ui\hud\carbine");
    fx.held = fx.tags.iter().map(|t| t.key.clone()).collect();
    // The sandbox rows name tags the store must hold: use a smaller set.
    let aa = sandbox("aa", "", "halo2", "  weapon.pistol: { group: weap, path: magnum }\n");
    let bb = sandbox("bb", r"h1\", "halo1", "  weapon.pistol: { group: weap, path: 'h1\\pistol' }\n");
    let bb_out = sandbox("bb", r"h1\", "halo1", "  weapon.pistol: { group: weap, path: 'h1\\pistol', no_zoom_hud: true }\n");
    for (bb, fails) in [(bb, true), (bb_out, false)] {
        let mut r = resolve(vec![aa.clone(), bb], &fx.held).unwrap();
        let m = mix("aa", "bb");
        r.add_mix(&m).unwrap();
        let mut src = SandboxSource::new(
            Mem(fx.tags.clone()),
            r,
            &m.id(),
            k(b"scnr", r"levels\test\test"),
            k(b"matg", r"globals\globals"),
        )
        .unwrap();
        let got = src.read(&fx.pistol);
        if fails {
            let why = got.unwrap_err().to_string();
            assert!(why.contains(r"h1\pistol") && why.contains("zoom"), "{why}");
        } else {
            let pistol = got.unwrap().unwrap();
            assert_eq!(rec(&pistol).get("hud"), Some(&as_ref(&k(b"nhdt", r"ui\hud\magnum"))));
        }
    }
}

// ---- baked zoom labels ----

/// A weapon with a HUD, `levels` zoom levels and the range `range`.
fn zooming(key: &TagKey, hud: &TagKey, levels: i64, range: [f32; 2]) -> LooseTag {
    let def = def_of(FourCC(*b"weap")).unwrap();
    let mut rec = default_record(def);
    rec.set("hud", as_ref(hud)).unwrap();
    rec.set("magnification_levels", Val::Int(levels)).unwrap();
    rec.set("magnification_range", Val::List(range.map(Val::Float).to_vec())).unwrap();
    encode(def, key.clone(), &rec, Region::Metadata).unwrap()
}

/// The sniper's HUD: a panel, the labels "5x" (level 0) and "10x" (level
/// 1) as named bitmap widgets, a scope mask and an ammunition number text.
fn sniper_hud(key: &TagKey) -> LooseTag {
    let def = def_of(FourCC(*b"nhdt")).unwrap();
    let mut root = default_record(def);
    let bitmap = def.child("bitmap_widgets").unwrap();
    let mut panel = default_record(bitmap);
    gate(&mut panel, "show_when_a", 0x50);
    gate(&mut panel, "hide_when_a", 0x180);
    let mut widgets = vec![panel];
    for (name, show, hide) in [("5x", 0x90, 0x140), ("10x", 0x110, 0xc0)] {
        let mut label = default_record(bitmap);
        label.set("name", Val::String(tags::defs::Str::Text(name.into()))).unwrap();
        gate(&mut label, "show_when_a", show);
        gate(&mut label, "hide_when_a", hide);
        widgets.push(label);
    }
    let mut mask = default_record(def.child("screen_effects").unwrap());
    let words = |a: i64| Val::List([a, 0, 1, 0].into_iter().map(Val::Int).collect());
    mask.set("show_when", words(0x190)).unwrap();
    mask.set("hide_when", words(0x40)).unwrap();
    let mut count = default_record(def.child("text_widgets").unwrap());
    count.set("flags", Val::Flags(1)).unwrap();
    root.set("bitmap_widgets", Val::Block(widgets)).unwrap();
    root.set("text_widgets", Val::Block(vec![count])).unwrap();
    root.set("screen_effects", Val::Block(vec![mask])).unwrap();
    encode(def, key.clone(), &root, Region::Metadata).unwrap()
}

const SNIPER_HUD: &str = r"ui\hud\sniper_rifle";

/// Halo 2's sniper rifle (5x then 10x) under its HUD, and a Halo 1 sniper
/// with `levels` levels over `range`.
fn sniper_fixture(levels: i64, range: [f32; 2]) -> Fx {
    let sniper = (k(b"weap", "sniper"), k(b"nhdt", SNIPER_HUD));
    let h1 = (k(b"weap", r"h1\sniper"), k(b"nhdt", r"h1\sniper_hud"));
    let tags = vec![
        zooming(&sniper.0, &sniper.1, 2, [5.0, 10.0]),
        zooming(&h1.0, &h1.1, levels, range),
        sniper_hud(&sniper.1),
        hud(&h1.1, false),
        LooseTag { key: k(b"bipd", "unit"), body: Body::Tree(Default::default()) },
        LooseTag { key: k(b"bipd", r"h1\unit"), body: Body::Tree(Default::default()) },
    ];
    let held = tags.iter().map(|t| t.key.clone()).collect();
    Fx { tags, held, br: sniper.0, pistol: h1.0 }
}

/// The two sandboxes with Halo 2's `zoom_labels` row `table`.
fn build_sniper(fx: &Fx, table: &str) -> tags::repo::Result<SandboxSource<Mem>> {
    let aa = sandbox_with("aa", "", "halo2", "  weapon.sniper: { group: weap, path: sniper }\n", table);
    let bb = sandbox("bb", r"h1\", "halo1", "  weapon.sniper: { group: weap, path: 'h1\\sniper' }\n");
    let mut r = resolve(vec![aa, bb], &fx.held).unwrap();
    let m = mix("aa", "bb");
    r.add_mix(&m).unwrap();
    SandboxSource::new(Mem(fx.tags.clone()), r, &m.id(), k(b"scnr", r"levels\test\test"), k(b"matg", r"globals\globals"))
}

const LABELS: &str = "zoom_labels:\n  'ui\\hud\\sniper_rifle': [5, 10]\n";

/// Halo 1's sniper zooms 2x then 8x under the sniper's HUD, which labels 5x
/// and 10x: it draws a copy whose two labels are texts of the held
/// weapon's magnification, with the panel, the mask and the count as the
/// donor has them. The donor's HUD tag is not touched.
#[test]
fn a_weapon_whose_zoom_is_not_the_labels_draws_a_copy_with_magnification_text() {
    let fx = sniper_fixture(2, [2.0, 8.0]);
    let mut src = build_sniper(&fx, LABELS).unwrap();
    let h1 = src.read(&fx.pistol).unwrap().unwrap();
    let derived = k(b"nhdt", r"h1\sniper_zoom_hud");
    assert_eq!(rec(&h1).get("hud"), Some(&as_ref(&derived)));
    let hud = rec(&src.read(&derived).unwrap().unwrap());
    // The panel stays; both labels are gone; the count and two texts.
    assert_eq!(count(&hud, "bitmap_widgets"), 1);
    assert_eq!(count(&hud, "text_widgets"), 3);
    assert_eq!(count(&hud, "screen_effects"), 1);
    assert!(crate::sandbox_zoom_hud::labels(&hud).is_empty());
    assert!(crate::sandbox_zoom_hud::has_zoom(&hud));
    let Some(Val::Block(texts)) = hud.get("text_widgets") else { panic!("texts") };
    for text in &texts[1..] {
        assert_eq!(text.get("input_1"), Some(&Val::Int(i64::from(hud_kit_core::walk::ZOOM_INPUT))));
    }
    let z = &src.applied().zoom_huds;
    assert_eq!(z.len(), 1);
    assert_eq!((&z[0].zoom_from, z[0].pieces, z[0].labels), (&None, 0, 2));
    // The donor's own HUD is as stored.
    let sniper = rec(&src.read(&k(b"nhdt", SNIPER_HUD)).unwrap().unwrap());
    assert_eq!(count(&sniper, "bitmap_widgets"), 3);
    assert_eq!(count(&sniper, "text_widgets"), 1);
}

/// A weapon whose magnifications are the labels' (a Halo 3 sniper at 5x and
/// 10x) keeps the donor's HUD untouched, as Halo 2's own weapons do.
#[test]
fn a_weapon_whose_zoom_is_the_labels_keeps_the_donors_hud() {
    let fx = sniper_fixture(2, [5.0, 10.0]);
    let mut src = build_sniper(&fx, LABELS).unwrap();
    let h1 = src.read(&fx.pistol).unwrap().unwrap();
    assert_eq!(rec(&h1).get("hud"), Some(&as_ref(&k(b"nhdt", SNIPER_HUD))));
    assert!(src.applied().zoom_huds.is_empty());
}

/// A donor HUD with a zoom label the sandbox does not list fails the build
/// naming the weapon and the HUD; so does a row that lists other numbers.
#[test]
fn a_hud_with_unlisted_labels_fails_the_build_by_name() {
    let fx = sniper_fixture(2, [2.0, 8.0]);
    for (table, says) in [
        ("", "does not list"),
        ("zoom_labels:\n  'ui\\hud\\other': [5, 10]\n", "does not list"),
        ("zoom_labels:\n  'ui\\hud\\sniper_rifle': [5]\n", "lists [5]"),
    ] {
        let mut src = build_sniper(&fx, table).unwrap();
        let why = src.read(&fx.pistol).unwrap_err().to_string();
        assert!(why.contains(r"h1\sniper") && why.contains(SNIPER_HUD) && why.contains("zoom_labels") && why.contains(says), "{why}");
    }
}

/// A `zoom_labels` row names positive numbers that rise with the level.
#[test]
fn a_zoom_labels_row_must_be_positive_and_rising() {
    for bad in ["[]", "[10, 5]", "[0, 2]", "[5, 5]"] {
        let text = format!(
            "sandbox: aa\nname: aa\nprefix: ''\nhealth: halo2\nhud: halo2\nplayer:\n  \
             multiplayer: {{ group: bipd, path: unit }}\n  campaign: {{ group: bipd, path: unit }}\n\
             zoom_labels:\n  'ui\\hud\\x': {bad}\nroles:\n  weapon.pistol: {{ group: weap, path: magnum }}\n"
        );
        let err = Sandbox::parse("aa.sandbox.yaml", &text).unwrap_err().to_string();
        assert!(err.contains("zoom_labels"), "{bad}: {err}");
    }
}
