//! The panel picture of a foreign weapon, on invented images
//! (`crate::sandbox_weapon_icon`). No game data.

use crate::sandbox_weapon_icon::{CUT_DEPTH, Found, Rect, find, repaint, weapon_of};
use tags::model_loose::{LooseModel, LooseTri};
use weapon_glyph::draw::Icon;

const W: usize = 40;
const H: usize = 16;
const FRAME: u8 = 189;
const PANEL_A: u8 = 191;

/// A panel like retail's: gradient in green, the frame in blue on the top
/// row, the bottom row and the left column (with a corner cut that
/// reaches the border), alpha 191 inside; and a picture of blue levels
/// 0, 16, 31, 251 in the box x 12..28, y 5..11.
fn panel() -> Vec<u8> {
    let mut px = vec![0u8; W * H * 4];
    for y in 0..H {
        for x in 0..W {
            let i = (y * W + x) * 4;
            px[i + 1] = (255 - y * 16) as u8;
            px[i + 3] = PANEL_A;
            if y == 0 || y == H - 1 || x == 0 {
                px[i + 2] = FRAME;
                px[i + 3] = 254;
            }
        }
    }
    for y in 5..11 {
        for x in 12..28 {
            let i = (y * W + x) * 4;
            let level = match (x + y) % 4 {
                0 => 16,
                1 => 31,
                _ => 251,
            };
            px[i + 2] = level;
            px[i + 3] = PANEL_A + level / 4;
        }
    }
    px
}

fn found(px: &[u8]) -> Found {
    find(px, W, H).expect("the picture is found")
}

#[test]
fn the_picture_is_the_lit_part_inside_the_frame() {
    let f = found(&panel());
    assert_eq!(f.rect, Rect { x0: 12, y0: 5, x1: 28, y1: 11 });
    assert_eq!(f.frame, FRAME);
    assert_eq!(f.pixels.len(), 16 * 6);
}

#[test]
fn the_frame_and_its_anti_aliased_corner_are_not_the_picture() {
    let mut px = panel();
    // A diagonal of half-lit pixels from the left edge, as a corner cut has.
    for k in 0..5 {
        let i = ((10 + k) * W + k) * 4;
        px[i + 2] = 90;
    }
    assert_eq!(found(&px).rect, Rect { x0: 12, y0: 5, x1: 28, y1: 11 });
}

#[test]
fn a_picture_only_image_has_no_frame_colour() {
    let mut px = vec![0u8; W * H * 4];
    for y in 4..9 {
        for x in 10..30 {
            px[(y * W + x) * 4 + 2] = 125;
            px[(y * W + x) * 4 + 3] = 177;
        }
    }
    let f = find(&px, W, H).unwrap();
    assert_eq!((f.frame, f.rect), (0, Rect { x0: 10, y0: 4, x1: 30, y1: 9 }));
}

#[test]
fn an_image_with_no_picture_finds_none() {
    let mut px = panel();
    for y in 5..11 {
        for x in 12..28 {
            px[(y * W + x) * 4 + 2] = 0;
        }
    }
    assert_eq!(find(&px, W, H), None);
    assert_eq!(find(&px[..10], W, H), None);
}

fn solid(w: usize, h: usize, cut: f32) -> Icon {
    Icon { width: w, height: h, cover: vec![1.0; w * h], cut: vec![cut; w * h] }
}

#[test]
fn repaint_erases_the_old_picture_and_paints_the_new_in_the_donors_levels() {
    let mut px = panel();
    let f = found(&px);
    let before = px.clone();
    repaint(&mut px, W, &f, &solid(10, 4, 0.0)).unwrap();
    // Centred: x 15..25, y 6..10. Solid is the donor's top level.
    for y in 5..11 {
        for x in 12..28 {
            let i = (y * W + x) * 4;
            let inside = (15..25).contains(&x) && (6..10).contains(&y);
            if inside {
                assert_eq!(px[i + 2], 251, "({x},{y})");
                // The donor's line through (16, 195), (31, 198) and (251, 253).
                assert!(px[i + 3].abs_diff(253) <= 1, "({x},{y}) alpha {}", px[i + 3]);
            } else {
                assert_eq!((px[i + 2], px[i + 3]), (0, PANEL_A), "({x},{y}) erased to the panel");
            }
        }
    }
    // Nothing outside the box moved, and green is untouched everywhere.
    for i in 0..W * H {
        let (x, y) = (i % W, i / W);
        if !(12..28).contains(&x) || !(5..11).contains(&y) {
            assert_eq!(px[i * 4..i * 4 + 4], before[i * 4..i * 4 + 4]);
        }
        assert_eq!(px[i * 4 + 1], before[i * 4 + 1]);
    }
}

#[test]
fn a_cut_line_is_the_nearest_level_to_half_the_solid() {
    let mut px = panel();
    let f = found(&px);
    repaint(&mut px, W, &f, &solid(16, 6, 1.0)).unwrap();
    // 251 * (1 - CUT_DEPTH) = 125.5: the donor has 0, 16, 31 and 251, so the
    // nearest is 31.
    assert_eq!(px[(7 * W + 20) * 4 + 2], 31);
    assert!((CUT_DEPTH - 0.5).abs() < f32::EPSILON);
}

#[test]
fn a_picture_that_does_not_fit_its_box_is_an_error() {
    let mut px = panel();
    let f = found(&px);
    let err = repaint(&mut px, W, &f, &solid(17, 6, 0.0)).unwrap_err();
    assert!(err.contains("17x6") && err.contains("16x6"), "{err}");
}

#[test]
fn partial_cover_picks_a_lower_level() {
    let mut px = panel();
    let f = found(&px);
    let mut icon = solid(16, 6, 0.0);
    icon.cover[0] = 0.0;
    icon.cover[1] = 0.05;
    repaint(&mut px, W, &f, &icon).unwrap();
    assert_eq!(px[(5 * W + 12) * 4 + 2], 0);
    assert_eq!(px[(5 * W + 13) * 4 + 2], 16);
}

#[test]
fn a_loose_model_is_the_drawers_weapon() {
    let tri = LooseTri { p: [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], n: [[0.0, 0.0, 1.0]; 3], part: 7 };
    let m = LooseModel { tris: vec![tri], markers: vec![("fire".into(), [1.0, 0.0, 0.0])] };
    let w = weapon_of("gun", &m);
    assert_eq!((w.label.as_str(), w.tris.len(), w.tris[0].id), ("gun", 1, 7));
    assert_eq!(w.markers, m.markers);
}

// ---- through the sandbox source, on invented tags ----

mod source {
    use std::collections::BTreeSet;

    use map::FourCC;
    use tags::defs::{Record, Str, Target, Val, decode, default_record, encode};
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

    fn weapon(key: &TagKey, hud: &TagKey) -> LooseTag {
        let def = def_of(FourCC(*b"weap")).unwrap();
        let mut rec = default_record(def);
        rec.set("hud", as_ref(hud)).unwrap();
        encode(def, key.clone(), &rec, Region::Metadata).unwrap()
    }

    /// A panel with one bitmap widget named `name`.
    fn hud(key: &TagKey, name: &str) -> LooseTag {
        let def = def_of(FourCC(*b"nhdt")).unwrap();
        let mut root = default_record(def);
        let mut w: Record = default_record(def.child("bitmap_widgets").unwrap());
        w.set("name", Val::String(Str::Text(name.into()))).unwrap();
        w.set("bitmap", as_ref(&k(b"bitm", r"ui\hud\bkd"))).unwrap();
        root.set("bitmap_widgets", Val::Block(vec![w])).unwrap();
        encode(def, key.clone(), &root, Region::Metadata).unwrap()
    }

    fn sandbox(id: &str, prefix: &str, hud: &str, extra: &str, roles: &str) -> Sandbox {
        let text = format!(
            "sandbox: {id}\nname: {id}\nprefix: '{prefix}'\nhealth: halo2\nhud: {hud}\nplayer:\n  \
             multiplayer: {{ group: bipd, path: '{prefix}unit' }}\n  campaign: {{ group: bipd, path: '{prefix}unit' }}\n\
             {extra}roles:\n{roles}"
        )
        .replace("\\n", "\n");
        Sandbox::parse(&format!("{id}.sandbox.yaml"), &text).unwrap()
    }

    fn build(widget: &str, extra: &str, row: &str) -> (SandboxSource<Mem>, TagKey) {
        let tags = vec![
            weapon(&k(b"weap", "magnum"), &k(b"nhdt", r"ui\hud\magnum")),
            hud(&k(b"nhdt", r"ui\hud\magnum"), widget),
            weapon(&k(b"weap", r"h1\gun"), &k(b"nhdt", r"h1\gun_hud")),
            hud(&k(b"nhdt", r"h1\gun_hud"), "x"),
            LooseTag { key: k(b"bipd", "unit"), body: Body::Tree(Default::default()) },
            LooseTag { key: k(b"bipd", r"h1\unit"), body: Body::Tree(Default::default()) },
        ];
        let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
        let aa = sandbox("aa", "", "halo2", extra, "  weapon.pistol: { group: weap, path: magnum }\n");
        let bb = sandbox("bb", r"h1\", "halo1", "", &format!("  weapon.pistol: {{ group: weap, path: 'h1\\gun'{row} }}\n"));
        let mut r = resolve(vec![aa, bb], &held).unwrap();
        let m = Mix {
            campaign_overrides: Default::default(),
            multiplayer_characters: None,
            hud: "aa".into(),
            weapons: "bb".into(),
            vehicles: "aa".into(),
            bipeds: "aa".into(),
            characters: "aa".into(),
            gameplay: "aa".into(),
            campaign: "aa".into(),
        };
        r.add_mix(&m).unwrap();
        let src = SandboxSource::new(Mem(tags), r, &m.id(), k(b"scnr", r"levels\test\test"), k(b"matg", r"globals\globals"))
            .unwrap();
        (src, k(b"weap", r"h1\gun"))
    }

    const ICON: &str = "weapon_icon: { widgets: background }\n";

    /// A HUD with no `weapon_icon` leaves the donor's panel as it is.
    #[test]
    fn a_hud_with_no_weapon_icon_keeps_the_donors_panel() {
        let (mut src, gun) = build("weapon_background_right", "", "");
        let tag = src.read(&gun).unwrap().unwrap();
        let def = def_of(FourCC(*b"weap")).unwrap();
        let rec = decode(def, &tag).unwrap();
        assert_eq!(rec.get("hud"), Some(&as_ref(&k(b"nhdt", r"ui\hud\magnum"))));
        assert!(src.applied().weapon_icons.is_empty());
    }

    /// A weapon with no model cannot be drawn: the build names it, and does
    /// not fall back to the donor's picture.
    #[test]
    fn a_weapon_that_cannot_be_drawn_is_a_named_error() {
        let (mut src, gun) = build("weapon_background_right", ICON, "");
        let err = src.read(&gun).unwrap_err().to_string();
        assert!(err.contains(r"h1\gun") && err.contains("no picture can be drawn"), "{err}");
    }

    /// A HUD whose panel has no widget the sandbox names has nothing to
    /// replace: an error naming the text.
    #[test]
    fn a_panel_with_no_named_widget_is_a_named_error() {
        let (mut src, gun) = build("crosshair", ICON, "");
        let err = src.read(&gun).unwrap_err().to_string();
        assert!(err.contains("\"background\""), "{err}");
    }

    /// `hud_icon: donor` keeps the donor's picture, drawn or not.
    #[test]
    fn a_row_can_keep_the_donors_picture() {
        let (mut src, gun) = build("weapon_background_right", ICON, ", hud_icon: donor");
        let tag = src.read(&gun).unwrap().unwrap();
        let rec = decode(def_of(FourCC(*b"weap")).unwrap(), &tag).unwrap();
        assert_eq!(rec.get("hud"), Some(&as_ref(&k(b"nhdt", r"ui\hud\magnum"))));
        assert!(src.applied().weapon_icons.is_empty());
    }

    #[test]
    fn a_hud_icon_other_than_donor_is_refused() {
        let text = "sandbox: z\nname: z\nprefix: ''\nhealth: halo2\nhud: halo2\nplayer:\n  multiplayer: { group: bipd, path: u }\n  campaign: { group: bipd, path: u }\nroles:\n  weapon.pistol: { group: weap, path: g, hud_icon: silhouette }\n";
        let err = Sandbox::parse("z.sandbox.yaml", &text.replace("\\n", "\n")).unwrap_err().to_string();
        assert!(err.contains("hud_icon"), "{err}");
    }

    #[test]
    fn an_empty_widget_text_is_refused() {
        let text = "sandbox: z\nname: z\nprefix: ''\nhealth: halo2\nhud: halo2\nweapon_icon: { widgets: ' ' }\nplayer:\n  multiplayer: { group: bipd, path: u }\n  campaign: { group: bipd, path: u }\nroles: {}\n";
        let err = Sandbox::parse("z.sandbox.yaml", &text.replace("\\n", "\n")).unwrap_err().to_string();
        assert!(err.contains("weapon_icon"), "{err}");
    }
}
