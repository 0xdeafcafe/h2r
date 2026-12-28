//! The panel picture of a foreign weapon, on invented images
//! (`crate::sandbox_weapon_icon`). No game data.

use crate::sandbox_weapon_icon::{CUT_DEPTH, Found, Rect, find, panel, panel_linked, repaint, rgba_lod, weapon_of};
use tags::model_loose::{LooseModel, LooseTri};
use weapon_glyph::draw::{Icon, Tri, Weapon};

const W: usize = 40;
const H: usize = 16;
const FRAME: u8 = 189;
const PANEL_A: u8 = 191;

/// A panel like retail's: gradient in green, the frame in blue on the top
/// row, the bottom row and the left column (with a corner cut that
/// reaches the border), alpha 191 inside; and a picture of blue levels
/// 0, 16, 31, 251 in the box x 12..28, y 5..11.
fn baked_panel() -> Vec<u8> {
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
    let f = found(&baked_panel());
    assert_eq!(f.rect, Rect { x0: 12, y0: 5, x1: 28, y1: 11 });
    assert_eq!(f.frame, FRAME);
    assert_eq!(f.pixels.len(), 16 * 6);
}

#[test]
fn the_frame_and_its_anti_aliased_corner_are_not_the_picture() {
    let mut px = baked_panel();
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
    let mut px = baked_panel();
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
    let mut px = baked_panel();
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
    let mut px = baked_panel();
    let f = found(&px);
    repaint(&mut px, W, &f, &solid(16, 6, 1.0)).unwrap();
    // 251 * (1 - CUT_DEPTH) = 125.5: the donor has 0, 16, 31 and 251, so the
    // nearest is 31.
    assert_eq!(px[(7 * W + 20) * 4 + 2], 31);
    assert!((CUT_DEPTH - 0.5).abs() < f32::EPSILON);
}

#[test]
fn a_picture_that_does_not_fit_its_box_is_an_error() {
    let mut px = baked_panel();
    let f = found(&px);
    let err = repaint(&mut px, W, &f, &solid(17, 6, 0.0)).unwrap_err();
    assert!(err.contains("17x6") && err.contains("16x6"), "{err}");
}

#[test]
fn partial_cover_picks_a_lower_level() {
    let mut px = baked_panel();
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
    use tags::repo::{LooseTag, RawRes, Region, TagKey, TagSource};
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

    fn unit(path: &str) -> LooseTag {
        let def = def_of(FourCC(*b"bipd")).unwrap();
        encode(def, k(b"bipd", path), &default_record(def), Region::Metadata).unwrap()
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
            unit("unit"),
            unit(r"h1\unit"),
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
            physics: "aa".into(),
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

    #[test]
    fn a_weapon_without_a_model_keeps_its_own_panel_with_a_warning() {
        let (mut src, gun) = build("weapon_background_right", ICON, "");
        let tag = src.read(&gun).unwrap().unwrap();
        let rec = decode(def_of(gun.group).unwrap(), &tag).unwrap();
        let own = k(b"nhdt", r"h1\gun_hud");
        assert_eq!(rec.get("hud"), Some(&as_ref(&own)));
        let [gap] = src.applied().weapon_picture_gaps.as_slice() else { panic!("expected one weapon picture gap") };
        assert_eq!(gap.weapon, gun);
        assert_eq!(gap.panel.as_ref(), Some(&own));
        assert!(gap.why.contains("names no model"), "{}", gap.why);
    }

    #[test]
    fn a_panel_without_a_picture_slot_leaves_the_weapon_and_hud_readable() {
        let (mut src, gun) = build("crosshair", ICON, "");
        let own = k(b"nhdt", r"h1\gun_hud");
        let original = src.inner_mut().read(&own).unwrap().unwrap();
        for _ in 0..2 {
            let tag = src.read(&gun).unwrap().unwrap();
            let rec = decode(def_of(gun.group).unwrap(), &tag).unwrap();
            assert_eq!(rec.get("hud"), Some(&as_ref(&own)));
        }
        let served = src.read(&own).unwrap().unwrap();
        let def = def_of(own.group).unwrap();
        assert_eq!(decode(def, &served).unwrap(), decode(def, &original).unwrap());
        let [gap] = src.applied().weapon_picture_gaps.as_slice() else { panic!("expected one weapon picture gap") };
        assert_eq!(gap.weapon, gun);
        assert_eq!(gap.panel.as_ref(), Some(&own));
        assert!(gap.why.contains("\"background\""), "{}", gap.why);
        assert!(src.applied().weapon_icons.is_empty());
        assert!(!src.keys().iter().any(|key| key.path.contains("_icon_")));
    }

    #[test]
    fn an_imported_halo_hud_missing_its_picture_still_reads() {
        let (mut src, gun) = build("crosshair", "weapon_icon: { widgets: h1_weapon_picture }\n", "");
        let tag = src.read(&gun).unwrap().unwrap();
        let own = k(b"nhdt", r"h1\gun_hud");
        let rec = decode(def_of(gun.group).unwrap(), &tag).unwrap();
        assert_eq!(rec.get("hud"), Some(&as_ref(&own)));
        let [gap] = src.applied().weapon_picture_gaps.as_slice() else {
            panic!("expected a warning about the missing Halo picture slot");
        };
        assert!(gap.why.contains("h1_weapon_picture"));
        assert!(gap.why.contains("Reimport Halo"));
    }

    /// `hud_icon: donor` keeps the donor's picture, drawn or not.
    #[test]
    fn a_row_can_keep_the_donors_picture() {
        let (mut src, gun) = build("weapon_background_right", ICON, ", hud_icon: donor");
        let tag = src.read(&gun).unwrap().unwrap();
        let rec = decode(def_of(FourCC(*b"weap")).unwrap(), &tag).unwrap();
        assert_eq!(rec.get("hud"), Some(&as_ref(&k(b"nhdt", r"ui\hud\magnum"))));
        assert!(src.applied().weapon_icons.is_empty());
        assert!(src.applied().weapon_picture_gaps.is_empty());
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

fn model() -> Weapon {
    let a = [0.0, 0.0, 0.0];
    let b = [2.0, 0.0, 0.0];
    let c = [2.0, 0.0, 1.0];
    let d = [0.0, 0.0, 1.0];
    Weapon {
        label: "test model".into(),
        tris: [[a, b, c], [a, c, d]]
            .into_iter()
            .map(|p| Tri { p, n: [[0.0, -1.0, 0.0]; 3], id: 1 })
            .collect(),
        markers: vec![("fire".into(), c), ("right hand".into(), a)],
    }
}

fn blank_frame(divider: usize) -> Vec<u8> {
    let mut px = vec![0; W * H * 4];
    for y in 0..H {
        for x in 0..W {
            let frame = x == 0 || x == divider || x == W - 1 || y == 0 || y == H - 1;
            let p = if frame { [0, 0, FRAME, 254] } else { [0, (200 - 8 * y) as u8, 0, (170 + y) as u8] };
            px[(y * W + x) * 4..][..4].copy_from_slice(&p);
        }
    }
    px
}

#[test]
fn a_blank_framed_panel_fits_a_model_beside_its_own_divider() {
    for divider in [9, 21] {
        let before = blank_frame(divider);
        let mut px = before.clone();
        let size = panel(&mut px, W, H, &model()).unwrap();
        let icon = found(&px);
        assert!(icon.rect.x0 > divider && icon.rect.x1 < W - 1);
        assert_eq!((icon.rect.width(), icon.rect.height()), size);
        assert_eq!(size.0, size.1 * 2);
        for (i, (old, new)) in before.chunks_exact(4).zip(px.chunks_exact(4)).enumerate() {
            assert_eq!(old[..2], new[..2]);
            if old != new {
                assert!(i % W > divider);
                assert_eq!(old[2], 0);
                assert_eq!(new[3], old[3].saturating_add((f32::from(new[2]) / 4.0).round() as u8));
            }
        }
        assert!(icon.pixels.iter().any(|&i| px[i * 4 + 2] == 251));
    }
}

#[test]
fn equal_blue_on_the_frame_and_picture_stays_in_its_own_component() {
    let mut px = baked_panel();
    px[(5 * W + 12) * 4 + 2] = FRAME;
    let f = found(&px);
    assert_eq!(f.pixels.len(), 16 * 6);
    assert!(f.pixels.contains(&(5 * W + 12)));
}

#[test]
fn each_baked_image_is_drawn_to_its_own_box() {
    let mut first = baked_panel();
    assert_eq!(panel(&mut first, W, H, &model()).unwrap(), (12, 6));
    let mut second = vec![0; W * H * 4];
    for y in 4..8 {
        for x in 10..27 {
            second[(y * W + x) * 4..][..4].copy_from_slice(&[0, 0, 125, 177]);
        }
    }
    assert_eq!(panel(&mut second, W, H, &model()).unwrap(), (8, 4));
    let icon = found(&second);
    assert_eq!(icon.rect, Rect { x0: 14, y0: 4, x1: 22, y1: 8 });
    assert!(icon.pixels.iter().all(|&i| second[i * 4 + 3] <= 177));
}

#[test]
fn a_blank_linked_layer_uses_the_same_placement_and_its_own_ramp() {
    let mut images = [(W, H, vec![0; W * H * 4]), (W, H, blank_frame(19))];
    let size = panel_linked(&mut images, &model()).unwrap();
    let (overlay, frame) = (&images[0].2, &images[1].2);
    let dark = found(overlay);
    let bright = found(frame);
    assert_eq!(dark.pixels, bright.pixels);
    assert_eq!((dark.rect.width(), dark.rect.height()), size);
    assert!(dark.pixels.iter().any(|&i| overlay[i * 4 + 2..][..2] == [125, 177]));
    assert!(bright.pixels.iter().any(|&i| frame[i * 4 + 2] == 251));
}

#[test]
fn a_near_edge_picture_is_replaced_in_both_bright_and_fade_layers() {
    let mut bright = blank_frame(6);
    let mut fade = vec![0; W * H * 4];
    for y in 2..10 {
        for x in 14..28 {
            let i = (y * W + x) * 4;
            bright[i + 2] = 251;
            bright[i + 3] = 254;
            fade[i..i + 4].copy_from_slice(&[0, 0, 125, 177]);
        }
    }
    // A small fleck in the fade's margin is separate from the icon.
    let fleck = (W + W - 2) * 4;
    fade[fleck..fleck + 4].copy_from_slice(&[0, 0, 7, 85]);
    let before = bright.clone();
    let mut images = [(W, H, bright), (W, H, fade)];
    let size = panel_linked(&mut images, &model()).unwrap();
    assert_eq!(found(&images[0].2).pixels, found(&images[1].2).pixels);
    assert_eq!(size, (14, 7));
    assert_eq!(&images[0].2[..W * 4], &before[..W * 4]);
    assert_eq!(&images[1].2[fleck..fleck + 4], &[0, 0, 7, 85]);
}

#[test]
fn a_fade_mask_separates_a_picture_that_touches_the_bright_frame() {
    let mut bright = blank_frame(6);
    let mut fade = vec![0; W * H * 4];
    for y in 1..11 {
        for x in 12..30 {
            let i = (y * W + x) * 4;
            bright[i + 2] = 251;
            bright[i + 3] = 254;
            fade[i..i + 4].copy_from_slice(&[0, 0, 125, 177]);
        }
    }
    assert!(find(&bright, W, H).is_none());
    let frame = bright[..W * 4].to_vec();
    let mut images = [(W, H, bright), (W, H, fade)];
    let size = panel_linked(&mut images, &model()).unwrap();
    assert_eq!(size, (18, 9));
    assert_eq!(&images[0].2[..W * 4], frame.as_slice());
    let blank = (10 * W + 12) * 4;
    assert_eq!(images[0].2[blank + 2], 0);
    assert_eq!(images[1].2[blank + 2], 0);
    let centre = (5 * W + 20) * 4;
    assert!(images[0].2[centre + 2] > 0);
    assert!(images[1].2[centre + 2] > 0);
}

#[test]
fn panel_sequences_include_flash_frames_and_exclude_the_scope_images() {
    use std::collections::BTreeSet;

    use map::FourCC;
    use tags::defs::{Val, default_record};

    use crate::edit::def_of;
    use crate::sandbox_weapon_icon::panel_images;

    let def = def_of(FourCC(*b"bitm")).unwrap();
    let mut bitmap = default_record(def);
    let sequence = |first| {
        let mut sequence = default_record(def.child("sequences").unwrap());
        sequence.set("first_image", Val::Int(first)).unwrap();
        sequence.set("image_count", Val::Int(2)).unwrap();
        sequence
    };
    bitmap.set("sequences", Val::Block([0, 2, 4, 6].map(sequence).into())).unwrap();
    assert_eq!(
        panel_images(&bitmap, &BTreeSet::from([0, 3]), 8).unwrap(),
        BTreeSet::from([0, 1, 6, 7]),
    );
}

#[test]
fn a_bad_linked_image_leaves_the_group_intact() {
    let mut images = [(W, H, blank_frame(19)), (W - 1, H, vec![0; (W - 1) * H * 4])];
    let original = images.clone();
    assert!(panel_linked(&mut images, &model()).unwrap_err().contains("image 1"));
    assert_eq!(images, original);
}

#[test]
fn unrecognised_or_malformed_images_are_left_intact() {
    let mut px = vec![255; W * H * 4];
    let before = px.clone();
    assert!(panel(&mut px, W, H, &model()).unwrap_err().contains("no clear icon area"));
    assert!(panel(&mut px, usize::MAX, H, &model()).unwrap_err().contains("dimensions"));
    assert_eq!(px, before);
    let mut invisible = vec![255, 0, 200, 0].repeat(W * H);
    assert!(panel(&mut invisible, W, H, &model()).unwrap_err().contains("linked panel"));
    assert_eq!(find(&invisible, W, H), None);
}

#[test]
fn written_lod_roundtrips_with_colour_and_alpha_after_a_format_change() {
    use map::FourCC;
    use tags::defs::{RawVal, Target, Val, default_record};
    use tags::repo::TagKey;

    use crate::edit::def_of;
    use crate::sandbox_health_meter::{image_rgba, int, put};

    let key = TagKey::new(FourCC(*b"bitm"), "panel");
    let def = def_of(key.group).unwrap();
    let mut bitmap = default_record(def);
    let mut image = default_record(def.child("images").unwrap());
    let mut sequence = default_record(def.child("sequences").unwrap());
    for (name, value) in [("width", W as i64), ("height", H as i64), ("format", 9), ("flags", 0x288),
        ("mip_count", 2), ("lod_1_size", 128), ("lod_2_size", 256), ("reduced_image_size", 20)]
    {
        put(&mut image, name, value).unwrap();
    }
    put(&mut sequence, "first_image", 0).unwrap();
    put(&mut sequence, "image_count", 1).unwrap();
    let registration = Val::List(vec![Val::Int(17), Val::Int(-2)]);
    image.set("registration_pixel", registration.clone()).unwrap();

    let mut rgba = blank_frame(20);
    panel(&mut rgba, W, H, &model()).unwrap();
    let (res, pixels) = rgba_lod(&mut image, &key, &rgba).unwrap();
    assert_eq!(image.get("registration_pixel"), Some(&registration));
    assert_eq!(image.get("own_tag"), Some(&Val::Datum(Target::Key(key))));
    assert_eq!(int(&image, "format"), Some(11));
    assert_eq!(int(&image, "flags"), Some(0x290));
    assert_eq!(int(&image, "mip_count"), Some(0));
    assert_eq!(int(&image, "lod_1_size"), Some(0));
    assert_eq!(int(&image, "lod_2_size"), Some(0));
    assert_eq!(int(&image, "reduced_image_size"), Some(0));
    assert_eq!(image.get("lod_1"), Some(&Val::Raw(RawVal::Word(u32::MAX))));
    bitmap.set("images", Val::Block(vec![image])).unwrap();
    bitmap.set("sequences", Val::Block(vec![sequence])).unwrap();
    assert_eq!(
        image_rgba(&bitmap, 0, &mut |raw| {
            assert_eq!(raw, &res);
            Ok(pixels.clone())
        }).unwrap(),
        (W, H, rgba),
    );
}
