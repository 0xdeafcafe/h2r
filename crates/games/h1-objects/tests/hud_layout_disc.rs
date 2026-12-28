//! Where the converted Halo 1 HUD lands on screen, against where Halo 1
//! puts it, from the discs' own tags (docs/games/h1-runtime/hud.md, "Layout").
//!
//! Each element's rectangle is computed as Halo 2 places the widget the
//! converter writes (`h1hud::halo2_rect`, E `0x22aff1`) and as Halo 1
//! places the element (`h1hud::halo1_rect`, E Halo 1 `0x000e07a0`,
//! `0x000e0330`); the texels inside are the bitmaps', decoded. Prints names
//! and counts only.
//!
//! ```sh
//! H1_ISO=... H2_DISC=... cargo test -p h1_objects --test it hud_layout_disc:: -- --ignored --nocapture
//! ```

use std::fs::File;
use std::io::{BufReader, Cursor};

use h1_map::bitmap::Bitmap;
use h1_map::{Group, H1Map};
use h1_objects::h1hud::{self, Anchor, Element, Rect, Role};
use map::TagId;

fn iso() -> xiso::Xiso<BufReader<File>> {
    let path = std::env::var("H1_ISO").expect("set H1_ISO");
    xiso::Xiso::open(BufReader::new(File::open(path).unwrap())).unwrap()
}

fn h1(name: &str) -> H1Map {
    let mut iso = iso();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let e = disc.map(name).expect("map on the disc").clone();
    H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap().with_bump_palette(disc.bump_palette.clone().ok())
}

fn h2_file(suffix: &str) -> Vec<u8> {
    let path = std::env::var("H2_DISC").expect("set H2_DISC");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(path).unwrap())).unwrap();
    let e = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.path.replace('\\', "/").ends_with(suffix))
        .unwrap_or_else(|| panic!("{suffix} on the Halo 2 disc"));
    iso.read(&e).unwrap()
}

/// An element as drawn: its rectangle and its texels (RGBA, rows of the
/// rectangle's width).
struct Drawn {
    rect: Rect,
    rgba: Vec<[u8; 4]>,
}

impl Drawn {
    fn at(&self, x: i32, y: i32) -> Option<[u8; 4]> {
        let [x0, y0, x1, y1] = self.rect;
        if x < x0 || y < y0 || x >= x1 || y >= y1 {
            return None;
        }
        Some(self.rgba[((y - y0) * (x1 - x0) + (x - x0)) as usize])
    }

    /// The bounds of the texels with alpha.
    fn ink(&self) -> Rect {
        let [x0, y0, x1, y1] = self.rect;
        let mut r = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for y in y0..y1 {
            for x in x0..x1 {
                if self.at(x, y).unwrap()[3] > 0 {
                    r = [r[0].min(x), r[1].min(y), r[2].max(x + 1), r[3].max(y + 1)];
                }
            }
        }
        r
    }
}

/// The sprite of `bitmap`'s sequence `seq`, decoded, its texels inside the
/// sprite's bounds; with `meter`, after the converter's meter copy
/// (`h1hud::clear_meter_colour`).
fn texels(m: &H1Map, bitmap: h1_map::TagId, seq: i16, meter: bool) -> ((i32, i32), Vec<[u8; 4]>) {
    let bm = Bitmap::read(m, m.tag(bitmap).unwrap()).unwrap();
    let (b, _) = h1hud::sprite(&bm, seq).unwrap();
    let s = &bm.sequences[seq as usize];
    let i = s.sprites.first().map_or(s.first_image, |p| p.image) as usize;
    let mut img = bm.images[i].clone();
    let mut px = bm.pixels(m, i).unwrap().to_vec();
    if meter && h1hud::clear_meter_colour(img.format, &mut px).is_none() {
        // As the converter's copy: rewritten as linear A8R8G8B8 first.
        let (argb, mut out) = h1hud::alpha_scaled_argb(&img, &px, 0xff).unwrap();
        h1hud::clear_meter_colour(argb.format, &mut out).unwrap();
        (img, px) = (argb, out);
    }
    let top = h1_assets::bitmaps::decode_image(&img, &px)
        .unwrap()
        .into_iter()
        .find(|l| l.face == 0 && l.level == 0)
        .unwrap();
    let (w, h) = (top.width as usize, top.height as usize);
    let (x0, x1) = ((b[0] * w as f32).round() as usize, (b[1] * w as f32).round() as usize);
    let (y0, y1) = ((b[2] * h as f32).round() as usize, (b[3] * h as f32).round() as usize);
    let size = h1hud::sprite_size(&bm, seq).unwrap();
    assert_eq!(size, ((x1 - x0) as i32, (y1 - y0) as i32));
    let mut out = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            let t = &top.rgba[(y * w + x) * 4..][..4];
            out.push([t[0], t[1], t[2], t[3]]);
        }
    }
    (size, out)
}

/// Element `e` as Halo 2 draws the converter's widget, checked against
/// where Halo 1 draws it.
fn drawn(m: &H1Map, e: &Element, meter: bool) -> Drawn {
    let (size, rgba) = texels(m, e.bitmap, e.sequence, meter);
    let w = h1hud::widget_for(e, TagId(1), h1hud::registration(e.anchor), TagId(2), TagId(3));
    let rect = h1hud::halo2_rect(&w, size);
    // Elements hold Halo 2's offset; Halo 1's is the same flip back.
    let halo1 = h1hud::halo1_rect(e.anchor, h1hud::to_halo2_offset(e.anchor, e.offset), size);
    assert_eq!(rect, halo1, "{}: Halo 2's rectangle against Halo 1's", e.name);
    Drawn { rect, rgba }
}

/// Texels where `a` and `b` both show.
fn overlap(a: &Drawn, b: &Drawn, show: impl Fn([u8; 4]) -> bool) -> usize {
    let [x0, y0, x1, y1] = a.rect;
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            if let (Some(ta), Some(tb)) = (a.at(x, y), b.at(x, y)) {
                n += usize::from(show(ta) && show(tb));
            }
        }
    }
    n
}

/// What shows of a Halo 1 element: its alpha (Halo 1's meter and element
/// draws, E `0x000e20a0`, `0x000e1830`).
fn halo1_shows(t: [u8; 4]) -> bool {
    t[3] > 0
}

/// What shows of a converted meter, full (the shader's filled side,
/// `h1hud::legacy_meter_alpha`).
fn halo2_meter_shows(t: [u8; 4]) -> bool {
    h1hud::legacy_meter_alpha(t, true) > 0
}

/// Every unit HUD on the disc: each element where Halo 1 puts it, and the
/// shield meter and the health meter showing no texel in common, full, as
/// Halo 1 lays them out. Without the meter copy the shield meter's clear
/// texels that carry a luminance show over the health meter.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn shield_and_health_meters_do_not_overlap() {
    let mut iso = iso();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let entries = h1_map::disc::maps(&iso.entries().unwrap());
    let mut checked = 0;
    for e in entries {
        let name = h1_map::disc::map_stem(&e).to_owned();
        let Ok(m) = H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())) else {
            continue;
        };
        let m = m.with_bump_palette(disc.bump_palette.clone().ok());
        for t in m.tags().iter().filter(|t| t.group == Group::new(b"unhi")) {
            let els = h1hud::unit_elements(&m, m.tag_data(t).unwrap()).unwrap();
            for el in &els {
                drawn(&m, el, matches!(el.role, Role::Meter(_)));
            }
            let find = |n: &str| els.iter().find(|e| e.name == n);
            let (Some(shield), Some(health)) = (find("h1_shield_meter"), find("h1_health_meter"))
            else {
                continue;
            };
            let (s1, h1m) = (drawn(&m, shield, false), drawn(&m, health, false));
            assert_eq!(overlap(&s1, &h1m, halo1_shows), 0, "{name} {}: Halo 1's own", t.name);
            let before = overlap(&s1, &h1m, halo2_meter_shows);
            let (s2, h2m) = (drawn(&m, shield, true), drawn(&m, health, true));
            let after = overlap(&s2, &h2m, halo2_meter_shows);
            if name == "bloodgulch" {
                eprintln!(
                    "{name} {}: shield {:?} ink {:?}, health {:?} ink {:?}; both full, shown in common: {before} from Halo 1's bitmaps, {after} from the meter copies",
                    t.name,
                    s2.rect,
                    s2.ink(),
                    h2m.rect,
                    h2m.ink()
                );
                if t.name == "ui\\hud\\cyborg" {
                    assert!(before > 0, "the bug: Halo 1's clear texels shown");
                }
            }
            assert_eq!(after, 0, "{name} {}: shield over health", t.name);
            // The copies show exactly Halo 1's texels.
            for (d1, d2) in [(&s1, &s2), (&h1m, &h2m)] {
                for (a, b) in d1.rgba.iter().zip(&d2.rgba) {
                    assert_eq!(halo2_meter_shows(*b), halo1_shows(*a), "{name} {}", t.name);
                }
            }
            checked += 1;
        }
    }
    eprintln!("{checked} unit HUDs with both meters");
    assert!(checked > 0);
}

/// The size of each digit's sprite, 0 to 9, in Halo 1's digits bitmap
/// (`h1hud::digits_bitmap`, sequence `h1hud::DIGIT_SEQUENCE`).
fn digit_sizes(m: &H1Map) -> Vec<(i32, i32)> {
    let bm = Bitmap::read(m, m.tag(h1hud::digits_bitmap(m).unwrap()).unwrap()).unwrap();
    let s = &bm.sequences[h1hud::DIGIT_SEQUENCE as usize];
    assert!(s.sprites.len() >= 10, "a sprite per digit");
    s.sprites[..10]
        .iter()
        .map(|p| {
            let img = &bm.images[p.image as usize];
            (
                ((p.bounds[1] - p.bounds[0]) * f32::from(img.width)).round() as i32,
                ((p.bounds[3] - p.bounds[2]) * f32::from(img.height)).round() as i32,
            )
        })
        .collect()
}

/// Halo 1's point for digit `place` of a top-left number (E the number
/// draw `0x000e1a60`): the ones at `offset + (cells - 2) * w`, each next
/// place `w` further left.
fn halo1_digit_point(n: &h1hud::Number, w: i16, place: usize) -> (i16, i16) {
    assert_eq!(n.anchor, Anchor::TopLeft, "the disc's numbers");
    let cells = i16::from(n.digits) + i16::from(n.flags & 0x04 != 0);
    (n.offset.0 + (cells - 2) * w - place as i16 * w, n.offset.1)
}

/// The converted grenade count draws Halo 1's own digit sprites where
/// Halo 1's number draw puts each digit, for every digit's sprite.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn grenade_count_digits_stand_where_halo1_draws_them() {
    let m = h1("bloodgulch");
    let w = h1hud::digit_width(&m).unwrap();
    let sizes = digit_sizes(&m);
    let mut checked = 0;
    for (k, g) in h1hud::grenade_huds(&m).unwrap().iter().enumerate() {
        let Some(g) = g else { continue };
        let gt = m.tag(*g).unwrap();
        let gb = m.tag_data(gt).unwrap();
        let n = h1hud::grenade_number(gb).unwrap().expect("a count");
        let els = h1hud::grenade_elements(&m, gb).unwrap();
        let bkd = els.iter().find(|e| e.name == "h1_grenade_background").unwrap();
        let indicator = drawn(&m, bkd, false).ink();
        let cells = h1hud::grenade_digits(&n, k, w, TagId(1), TagId(2)).unwrap();
        assert_eq!(cells.len(), usize::from(n.digits), "{}", gt.name);
        for (place, cell) in cells.iter().enumerate() {
            let point = halo1_digit_point(&n, w, place);
            for &size in &sizes {
                let rect = h1hud::halo2_rect(cell, size);
                assert_eq!(rect, h1hud::halo1_rect(n.anchor, point, size), "{} place {place}", gt.name);
            }
        }
        eprintln!("{}: indicator ink {indicator:?}, ones digit at {:?}", gt.name, halo1_digit_point(&n, w, 0));
        checked += 1;
    }
    assert_eq!(checked, 2, "frag and plasma");
}

/// The grenade icon (`grhi +0x14c`, the overlay part): one element per
/// type, where Halo 1 draws it (`drawn` checks the rectangles), its sprite
/// one of `hud_ammo_type_icons`.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn grenade_icons_stand_where_halo1_draws_them() {
    let m = h1("bloodgulch");
    let mut sequences = Vec::new();
    for g in h1hud::grenade_huds(&m).unwrap().iter().flatten() {
        let gt = m.tag(*g).unwrap();
        let icons = h1hud::grenade_overlays(&m, m.tag_data(gt).unwrap()).unwrap();
        assert_eq!(icons.len(), 1, "{}: one look of two overlays", gt.name);
        let icon = &icons[0];
        assert_eq!(m.tag(icon.bitmap).unwrap().name, "ui\\hud\\bitmaps\\combined\\hud_ammo_type_icons");
        let d = drawn(&m, icon, false);
        eprintln!("{}: icon sequence {} at {:?}, ink {:?}", gt.name, icon.sequence, d.rect, d.ink());
        sequences.push(icon.sequence);
    }
    assert_eq!(sequences, [2, 3], "frag, plasma");
}

/// The weapon HUDs of Blood Gulch: every converted static and meter where
/// Halo 1 puts it, and each meter copy showing exactly Halo 1's texels.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn weapon_hud_widgets_stand_where_halo1_puts_them() {
    let m = h1("bloodgulch");
    let mut checked = 0;
    for wt in m.tags().iter().filter(|t| t.group == Group::new(b"weap")) {
        let Some(hud) = h1_objects::h1::reference(&m, m.tag_data(wt).unwrap(), 0x480) else {
            continue;
        };
        let entries = h1hud::weapon_entries(&m, hud).unwrap();
        for e in &entries {
            let Ok(w) = h1hud::weapon_widget(e, Some(TagId(1)), TagId(2), TagId(3)) else {
                continue;
            };
            let Some(b) = e.bitmap else { continue };
            let bm = Bitmap::read(&m, m.tag(b).unwrap()).unwrap();
            let size = h1hud::sprite_size(&bm, e.sequence).unwrap();
            assert_eq!(
                h1hud::halo2_rect(&w, size),
                h1hud::halo1_rect(e.anchor, e.offset, size),
                "{} {:?}",
                wt.name,
                e.kind
            );
            if matches!(e.kind, h1hud::WeaponEntryKind::Meter(..)) {
                let (_, raw) = texels(&m, b, e.sequence, false);
                let (_, copy) = texels(&m, b, e.sequence, true);
                for (a, c) in raw.iter().zip(&copy) {
                    assert_eq!(halo2_meter_shows(*c), halo1_shows(*a), "{}", wt.name);
                }
            }
            checked += 1;
        }
    }
    eprintln!("{checked} weapon widgets placed as Halo 1's");
    assert!(checked > 10);
}


/// The weapon HUDs' ammo counts: every whole full-screen number is drawn
/// as Halo 1's own digit sprites (`h1hud::digit_widgets`), each place where
/// Halo 1's number draw puts it, for every digit's sprite.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn weapon_ammo_digits_stand_where_halo1_draws_them() {
    let m = h1("bloodgulch");
    let w = h1hud::digit_width(&m).unwrap();
    let sizes = digit_sizes(&m);
    let mut checked = Vec::new();
    for wt in m.tags().iter().filter(|t| t.group == Group::new(b"weap")) {
        let Some(hud) = h1_objects::h1::reference(&m, m.tag_data(wt).unwrap(), 0x480) else {
            continue;
        };
        for e in &h1hud::weapon_entries(&m, hud).unwrap() {
            let h1hud::WeaponEntryKind::Number(state, n, _) = &e.kind else { continue };
            if e.screen == h1hud::SPLIT_SCREEN_ONLY || e.hidden || !h1hud::digits_drawable(n) {
                continue;
            }
            let cells = h1hud::digit_widgets(n, w, "n", [0; 4], h1hud::STATE, TagId(1), TagId(2)).unwrap();
            assert_eq!(cells.len(), usize::from(n.digits), "{} {state:?}", wt.name);
            for (place, cell) in cells.iter().enumerate() {
                let point = halo1_digit_point(n, w, place);
                for &size in &sizes {
                    let rect = h1hud::halo2_rect(cell, size);
                    assert_eq!(rect, h1hud::halo1_rect(n.anchor, point, size), "{} {state:?} place {place}", wt.name);
                }
            }
            eprintln!("{} {state:?}: {} digits, ones at {:?}", wt.name, n.digits, halo1_digit_point(n, w, 0));
            checked.push(wt.name.clone());
        }
    }
    // One full-screen count per ballistic weapon and the plasma weapons'
    // battery: the assault rifle, pistol, shotgun, rocket launcher, sniper
    // rifle and needler; the plasma rifle and plasma pistol.
    assert_eq!(checked.len(), 8, "{checked:?}");
}

/// Halo 1's statics of colour 0 draw nothing (`h1hud::static_alpha`): its
/// HUD element blend, mode 7 of the tables `0x0007f4e0` indexes, read from
/// the disc's XBE, is ONE, ONE_MINUS_SRC_ALPHA, ADD; and each such weapon
/// static on Blood Gulch, the ballistic weapons' `hud_ammo_alphas`, has no
/// visible widget.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn halo1_statics_of_colour_zero_have_no_show_bits() {
    let mut iso = iso();
    let e = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.path.trim_start_matches(['\\', '/']).eq_ignore_ascii_case("default.xbe"))
        .expect("default.xbe");
    let xbe = iso.read(&e).unwrap();
    let u32_at = |at: usize| u32::from_le_bytes(xbe[at..at + 4].try_into().unwrap());
    let base = u32_at(0x104);
    let (count, headers) = (u32_at(0x11c) as usize, (u32_at(0x120) - base) as usize);
    let read = |va: u32| {
        (0..count)
            .map(|i| headers + i * 0x38)
            .find_map(|h| {
                let (sva, raw, size) = (u32_at(h + 4), u32_at(h + 0xc), u32_at(h + 0x10));
                (sva..sva + size).contains(&va).then(|| u32_at((raw + va - sva) as usize))
            })
            .unwrap()
    };
    // D3DBLEND_ONE 1, D3DBLEND_INVSRCALPHA 0x303, D3DBLENDOP_ADD 0x8006.
    let mode = 7;
    assert_eq!(read(0x001e9c0c + mode * 4), 1, "source: ONE");
    assert_eq!(read(0x001e9c30 + mode * 4), 0x303, "destination: ONE_MINUS_SRC_ALPHA");
    assert_eq!(read(0x001e9c54 + mode * 4), 0x8006, "operation: ADD");

    let m = h1("bloodgulch");
    let mut zero = Vec::new();
    for wt in m.tags().iter().filter(|t| t.group == Group::new(b"weap")) {
        let Some(hud) = h1_objects::h1::reference(&m, m.tag_data(wt).unwrap(), 0x480) else {
            continue;
        };
        let entries = h1hud::weapon_entries(&m, hud).unwrap();
        for e in entries.iter().filter(|e| matches!(e.kind, h1hud::WeaponEntryKind::Static(_))) {
            let w = h1hud::weapon_widget(e, Some(TagId(1)), TagId(2), TagId(3)).unwrap();
            if e.colour == 0 {
                assert_eq!(&w.state[..8], &[0; 8], "{}", wt.name);
                let b = m.tag(e.bitmap.unwrap()).unwrap();
                assert!(b.name.ends_with("hud_ammo_alphas"), "{}: {}", wt.name, b.name);
                if e.screen != h1hud::SPLIT_SCREEN_ONLY {
                    zero.push(wt.name.clone());
                }
            } else if !e.hidden {
                assert_ne!(&w.state[..8], &[0; 8], "{}", wt.name);
            }
        }
    }
    eprintln!("statics of colour 0: {zero:?}");
    assert_eq!(zero.len(), 6, "{zero:?}");
}

/// Blood Gulch's ammunition type icons: Halo 1's overlay elements
/// (`wphi +0x90`) of the shared `ui\hud\master rounds` and `master plasma`
/// are overlays shown always (mask 0x10), so each weapon that inherits one
/// gets one icon in either view. The plasma icon is shared between views.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn ammo_type_icons_are_drawn_always() {
    let m = h1("bloodgulch");
    let mut icons = Vec::new();
    for wt in m.tags().iter().filter(|t| t.group == Group::new(b"weap")) {
        let Some(hud) = h1_objects::h1::reference(&m, m.tag_data(wt).unwrap(), 0x480) else {
            continue;
        };
        let entries = h1hud::weapon_entries(&m, hud).unwrap();
        let drawn: Vec<_> = entries
            .iter()
            .filter(|e| matches!(e.kind, h1hud::WeaponEntryKind::Overlay(..)))
            .collect();
        let inherits = |n: &str| {
            entries.iter().any(|e| m.tag(e.wphi).unwrap().name.eq_ignore_ascii_case(n))
        };
        let expected =
            usize::from(inherits("ui\\hud\\master rounds") || inherits("ui\\hud\\master plasma"));
        for split in [false, true] {
            let views = drawn.iter().filter(|e| e.screen == 0 || (e.screen == h1hud::SPLIT_SCREEN_ONLY) == split);
            assert_eq!(views.count(), expected, "{} split={split}", wt.name);
        }
        for e in drawn {
            h1hud::weapon_widget(e, Some(TagId(1)), TagId(2), TagId(3)).unwrap();
            let b = m.tag(e.bitmap.unwrap()).unwrap();
            assert!(b.name.ends_with("hud_ammo_type_icons"), "{}: {}", wt.name, b.name);
            let bm = Bitmap::read(&m, b).unwrap();
            assert!(h1hud::sprite(&bm, e.sequence).is_some(), "{}", wt.name);
            icons.push((wt.name.clone(), e.offset, e.sequence));
        }
    }
    eprintln!("ammo type icons: {icons:?}");
    assert!(icons.len() >= 6, "{icons:?}");
}

/// Inherited warnings keep the weapon's own thresholds, and each warning
/// sprite selects its source predicate at draw time.
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn weapon_warnings_keep_their_predicate_and_thresholds() {
    use h1hud::{WeaponEntryKind, crosshair_type as ct};
    let m = h1("bloodgulch");
    let mut reload = std::collections::BTreeMap::new();
    let mut kinds = std::collections::BTreeSet::new();
    for wt in m.tags().iter().filter(|t| t.group == Group::new(b"weap")) {
        let Some(hud) = h1_objects::h1::reference(&m, m.tag_data(wt).unwrap(), 0x480) else {
            continue;
        };
        let thresholds = h1hud::wphi::low(m.tag_data(m.tag(hud).unwrap()).unwrap());
        for e in h1hud::weapon_entries(&m, hud).unwrap() {
            let WeaponEntryKind::Warning(t, flags, _) = e.kind else {
                continue;
            };
            let w = h1hud::weapon_widget(&e, Some(TagId(1)), TagId(2), TagId(3)).unwrap();
            let bitmap = Bitmap::read(&m, m.tag(e.bitmap.unwrap()).unwrap()).unwrap();
            let size = h1hud::sprite_size(&bitmap, e.sequence).unwrap();
            assert_eq!(
                h1hud::halo2_rect(&w, size),
                h1hud::halo1_rect(e.anchor, e.offset, size)
            );
            assert_eq!(
                w.inputs,
                [tags::weapon_hud::WARNING, t as u8, flags as u8, 0]
            );
            assert_eq!(e.thresholds, thresholds, "{}", wt.name);
            kinds.insert(t);
            if t == ct::RELOAD {
                assert_eq!(e.sequence, 1, "{}", wt.name);
                reload.insert(
                    wt.name.rsplit('\\').next().unwrap().to_owned(),
                    thresholds[1],
                );
            }
        }
    }
    let expected: std::collections::BTreeMap<_, _> = [
        ("assault rifle", 10),
        ("pistol", 4),
        ("shotgun", 2),
        ("rocket launcher", 1),
        ("sniper rifle", 1),
        ("needler", 8),
    ]
    .map(|(name, n)| (name.to_owned(), n))
    .into_iter()
    .collect();
    assert_eq!(reload, expected);
    for t in [
        ct::LOW_BATTERY,
        ct::RELOADING,
        ct::NO_GRENADES,
        ct::LOW_AMMO,
        ct::NO_AMMO,
        ct::BATTERY_DEPLETED,
    ] {
        assert!(kinds.contains(&t), "missing warning type {t}");
    }
}

/// The zoom-level readout (crosshair type 1, zoomed only): a widget per
/// sprite of its sequence up to Halo 2's two zoom levels, each placed as
/// Halo 1 places that sprite. The sniper rifle's is `hud_reticles_scope`
/// sequence 1, "2x" then "10x" (docs/games/h1-runtime/hud.md, "Zoom level").
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn the_zoom_level_readout_is_a_widget_per_level() {
    use h1hud::{Skip, WeaponEntryKind, crosshair_type as ct};
    let m = h1("bloodgulch");
    let mut levels = std::collections::BTreeMap::new();
    let mut split = 0;
    for wt in m.tags().iter().filter(|t| t.group == Group::new(b"weap")) {
        let Some(hud) = h1_objects::h1::reference(&m, m.tag_data(wt).unwrap(), 0x480) else {
            continue;
        };
        for e in h1hud::weapon_entries(&m, hud).unwrap() {
            let WeaponEntryKind::Crosshair(ct::ZOOM_LEVEL, _) = e.kind else { continue };
            if e.screen == h1hud::SPLIT_SCREEN_ONLY {
                split += 1;
            }
            assert_eq!(
                h1hud::weapon_widget(&e, Some(TagId(1)), TagId(2), TagId(3)),
                Err(Skip::ZoomLevels)
            );
            let b = m.tag(e.bitmap.unwrap()).unwrap();
            let bm = Bitmap::read(&m, b).unwrap();
            let sprites = bm.sequences[e.sequence as usize].sprites.len();
            let mut n = 0;
            for level in 0..sprites.min(h1hud::ZOOM_LEVELS) {
                let w = h1hud::zoom_widget(&e, level, Some(TagId(1)), TagId(3)).unwrap();
                assert_eq!(w.state, h1hud::ZOOM_LEVEL_STATES[level]);
                let mut shifted = bm.clone();
                shifted.sequences[e.sequence as usize].sprites.drain(..level);
                let size = h1hud::sprite_size(&shifted, e.sequence).unwrap();
                assert_eq!(h1hud::halo2_rect(&w, size), h1hud::halo1_rect(e.anchor, e.offset, size));
                n += 1;
            }
            let short = wt.name.rsplit('\\').next().unwrap().to_owned();
            if e.screen != h1hud::SPLIT_SCREEN_ONLY {
                levels.insert(short, (b.name.clone(), e.sequence, n));
            }
        }
    }
    eprintln!("zoom readouts {levels:?}; split-screen only {split}");
    assert!(split > 0, "the sniper's split-screen readout is on the disc");
    let sniper = &levels["sniper rifle"];
    assert!(sniper.0.ends_with("hud_reticles_scope"), "{sniper:?}");
    assert_eq!((sniper.1, sniper.2), (1, 2));
}

/// Every overlay element on the disc is shown always (mask `0x10`): Halo 1
/// has none shown only empty, reloading or below a threshold, so there is
/// nothing of that kind to convert (docs/games/h1-runtime/hud.md).
#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn no_overlay_on_the_disc_is_shown_on_a_condition() {
    use h1hud::{WeaponEntryKind, overlay_shown};
    let path = std::env::var("H1_ISO").expect("set H1_ISO");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(path).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let maps: Vec<_> = h1_map::disc::maps(&iso.entries().unwrap());
    let mut overlays = 0;
    for e in &maps {
        let m = H1Map::from_reader(Cursor::new(iso.read(e).unwrap())).unwrap().with_bump_palette(disc.bump_palette.clone().ok());
        for t in m.tags().iter().filter(|t| t.group == Group::new(b"wphi")) {
            for x in h1hud::weapon_entries(&m, t.id).unwrap() {
                if let WeaponEntryKind::Overlay(_, shown, _, _) = x.kind {
                    assert_eq!(shown, overlay_shown::ALWAYS, "{}", t.name);
                    overlays += 1;
                }
            }
        }
    }
    eprintln!("{overlays} overlays on {} maps, all shown always", maps.len());
    assert!(overlays >= 3 && maps.len() >= 10);
}

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO) and the Halo 2 disc ($H2_DISC)"]
fn scope_masks_use_the_hud_screen_effect_in_each_view() {
    use h1_objects::base::Base;
    use h1_objects::convert::{Converter, local_index};
    use h1_objects::h1hud::scope::ScopeMask;
    use map::{FourCC, Map};
    use tags::defs::{Defs, Target, Val};
    use tags_material::{EngineInputs, TextureSource};
    use tags::scope_zoom::{Blur, WORDS};

    let h1 = h1("bloodgulch");
    let mut retail = Map::from_reader(Cursor::new(h2_file("/coagulation.map"))).unwrap();
    let base = Base::read(&mut retail).unwrap();
    let mut conv = Converter::new(&h1, &base);
    let mut scopes = Vec::new();
    for (weapon, max_radius) in [
        ("pistol", 15.0),
        ("sniper rifle", 11.0),
        ("rocket launcher", 11.0),
    ] {
        let wphi = h1
            .tags()
            .iter()
            .find(|t| {
                t.group == Group::new(b"wphi")
                    && t.name.starts_with(&format!("weapons\\{weapon}\\"))
            })
            .unwrap();
        let mask = ScopeMask::read(&h1, wphi.id).unwrap().unwrap();
        assert!(mask.filters.blur.zoom_only);
        assert_eq!(mask.filters.blur.fov, [1.1234161, 0.114633225]);
        assert_eq!(mask.filters.blur.radius, [0.0, max_radius]);
        let colours = weapon == "sniper rifle";
        assert_eq!(mask.filters.desaturation.enabled(), colours);
        assert_eq!(mask.filters.tint.enabled(), colours);
        if colours {
            assert_eq!(mask.filters.desaturation.flags, 3);
            assert_eq!(mask.filters.desaturation.channel, 1);
            assert_eq!(mask.filters.tint.flags, 15);
            assert_eq!(mask.filters.tint.channel, 1);
            assert_eq!(mask.filters.tint_rgb, [0.0, 1.0, 0.0]);
        }
        let images = [mask.full, mask.split].map(|id| {
            let source = Bitmap::read(&h1, h1.tag(id.unwrap()).unwrap()).unwrap();
            let image = &source.images[0];
            [image.width, image.height, image.depth]
        });
        let hud = conv.weapon_hud(wphi.id, false).unwrap();
        scopes.push((local_index(hud).unwrap(), images, mask.filters));
    }
    assert_eq!(
        conv.tree
            .tags
            .iter()
            .filter(|(_, t)| t.group == FourCC(*b"egor"))
            .count(),
        6
    );

    let mut set = map::build::TagSet::from_map(&mut retail).unwrap();
    let ids = conv.tree.install_tags(&mut set).unwrap();
    let (bytes, _) = set.build().unwrap();
    let mut built = Map::from_reader(Cursor::new(bytes)).unwrap();
    let converted = Base::read(&mut built).unwrap();
    let defs = Defs::builtin();
    let nhdt = defs.group(FourCC(*b"nhdt")).unwrap();
    let egor = defs.group(FourCC(*b"egor")).unwrap();
    let mut lib = tags_material::ShaderLibrary::read(&mut built).unwrap();
    for (hud, images, source_profile) in scopes {
        let record = converted.record(nhdt, ids[hud]).unwrap();
        let id = |p: &str| match record.at(p) {
            Some(Val::Ref {
                target: Target::Id(id),
                ..
            }) => *id,
            other => panic!("{p}: {other:?}"),
        };
        let full = id("screen_effects[0].effect_full");
        let split = id("screen_effects[0].effect_half");
        assert_ne!(full, split);
        assert_eq!(id("screen_effects[0].effect_quarter"), split);
        for (datum, single_view) in [(full, true), (split, false)] {
            let mut profile = source_profile;
            if !single_view {
                profile.blur = Blur::default();
            }
            let effect = converted.record(egor, datum).unwrap();
            let Some(Val::Ref {
                target: Target::Id(shader),
                ..
            }) = effect.at("shader")
            else {
                panic!("scope effect is missing its shader")
            };
            let words = if profile.enabled() {
                profile.words()
            } else {
                [0; WORDS]
            };
            assert_eq!(
                effect.at("h1_zoom_profile"),
                Some(&Val::List(
                    words.into_iter().map(|n| Val::Int(n.into())).collect()
                )),
            );
            assert_eq!(
                effect.at("passes[0].render_target"),
                Some(&Val::Int(profile.enabled() as i64)),
            );
            assert_eq!(
                effect.at("passes[0].filters[0].resolution_scale"),
                single_view.then_some(&Val::Float(0.5)),
            );

            let mut inputs = EngineInputs::default();
            inputs.scalars[41] = 0.25;
            inputs.scalars[42] = 0.5;
            let mat = lib.material(*shader, Some(inputs)).unwrap();
            assert_eq!(mat.layers.len(), 1);
            assert_eq!(mat.layers[0].layer, 15);
            let passes = &mat.layers[0].passes;
            let sources = |i: usize| {
                passes[i].implementations[0]
                    .textures
                    .iter()
                    .flatten()
                    .map(|stage| stage.source)
                    .collect::<Vec<_>>()
            };
            assert_eq!(passes.len(), if profile.enabled() { 3 } else { 1 });
            assert_eq!(sources(passes.len() - 1), vec![TextureSource::Engine(16)]);
            if profile.enabled() {
                assert_eq!(sources(0), vec![TextureSource::Engine(5)]);
                let mut expected = vec![TextureSource::Engine(3)];
                if single_view {
                    expected.push(TextureSource::Engine(24));
                }
                expected.push(TextureSource::Engine(16));
                assert_eq!(sources(1), expected);
                let implementation = &passes[1].implementations[0];
                if profile.tint.enabled() {
                    assert_eq!(implementation.input_reads.scalars, (1 << 41) | (1 << 42));
                    let pixel = &implementation.pixel_shader;
                    assert_eq!(pixel[0x2f], 64); // stage 1 c0.a, scalar 41
                    assert_eq!(pixel[0x37], 128); // stage 3 c0.a, scalar 42
                }
            }
        }

        let bitmap = id("screen_effects[0].bitmap");
        let tags::TagData::Bitmap(art) = tags::DecodedTag::read(&mut built, bitmap).unwrap().data
        else {
            panic!("scope effect is missing its mask bitmap")
        };
        assert_eq!(
            art.images
                .iter()
                .map(|im| im.dimensions)
                .collect::<Vec<_>>(),
            images
        );
        assert_eq!(
            record.at("screen_effects[0].sequences"),
            Some(&Val::List(vec![Val::Int(0), Val::Int(1), Val::Int(1)]))
        );
        // Hidden unzoomed, and in the off-hand and backpack passes (word C
        // `0x06`, the primary panel's mask).
        assert_eq!(
            record.at("screen_effects[0].hide_when"),
            Some(&Val::List(vec![
                Val::Int(0x40),
                Val::Int(0),
                Val::Int(6),
                Val::Int(0)
            ]))
        );
    }
}

/// Count authored draw entries directly from the source reflexives. A child
/// interface contributes its entries each time it is inherited.
fn source_weapon_entries(map: &H1Map, mut id: h1_map::TagId) -> usize {
    use h1hud::wphi;
    use h1_objects::h1::{elements, reference};
    let mut seen = std::collections::HashSet::new();
    let mut total = 0;
    loop {
        assert!(seen.insert(id), "cyclic HUD inheritance at {id:?}");
        let data = map.tag_data(map.tag(id).unwrap()).unwrap();
        for (at, stride) in [
            (wphi::STATICS, wphi::STATIC_SIZE),
            (wphi::METERS, wphi::METER_SIZE),
            (wphi::NUMBERS, wphi::NUMBER_SIZE),
        ] {
            total += elements(map, data, at, stride).unwrap().len();
        }
        for (at, stride, nested, size) in [
            (
                wphi::CROSSHAIRS,
                wphi::CROSSHAIR_SIZE,
                wphi::crosshair::OVERLAYS,
                wphi::crosshair::OVERLAY_SIZE,
            ),
            (
                wphi::OVERLAYS,
                wphi::OVERLAY_SIZE,
                wphi::entry::ELEMENT + wphi::overlay_element::OVERLAYS,
                wphi::overlay_element::OVERLAY_SIZE,
            ),
        ] {
            for parent in elements(map, data, at, stride).unwrap() {
                total += elements(map, parent, nested, size).unwrap().len();
            }
        }
        let Some(child) = reference(map, data, wphi::CHILD) else {
            return total;
        };
        id = child;
    }
}

#[test]
#[ignore = "reads all 23 gameplay maps ($H1_ISO) and their Halo 2 bases ($H2_DISC)"]
fn every_retail_weapon_hud_element_is_placed() {
    use h1hud::{WeaponEntryKind as Kind, crosshair_type};
    use h1_objects::base::Base;
    use h1_objects::convert::{Converter, local_index};
    use tags::defs::{self, Defs, Record, Target, Val};
    use tags::weapon_hud as input;

    fn block<'a>(r: &'a Record, field: &str) -> &'a [Record] {
        let Some(Val::Block(rows)) = r.get(field) else {
            panic!("missing {field}")
        };
        rows
    }

    let mut disc = iso();
    let mut bases = std::collections::BTreeMap::<_, Vec<_>>::new();
    let h1disc = h1_map::disc::Disc::open(&mut disc).unwrap();
    for file in h1disc.maps.clone() {
        let name = h1_map::disc::map_stem(&file);
        if name == "ui" {
            continue;
        }
        let base = if h1_map::disc::CAMPAIGN_LEVELS.contains(&name) {
            "05a_deltaapproach"
        } else {
            h1_convert::convert::known(name)
                .unwrap_or_else(|| panic!("unknown map {name}"))
                .1
        };
        bases.entry(base).or_default().push(file);
    }
    let nhdt = Defs::builtin().group(map::FourCC(*b"nhdt")).unwrap();
    let (mut campaign, mut multiplayer, mut interfaces, mut authored) = (0, 0, 0, 0);
    for (base, files) in bases {
        let mut h2 = map::Map::from_reader(Cursor::new(h2_file(&format!("/{base}.map")))).unwrap();
        let templates = Base::read(&mut h2).unwrap();
        for file in files {
            let m = H1Map::from_reader(Cursor::new(disc.read(&file).unwrap())).unwrap().with_bump_palette(h1disc.bump_palette.clone().ok());
            match m.header().cache_type {
                h1_map::CacheType::Campaign => campaign += 1,
                h1_map::CacheType::Multiplayer => multiplayer += 1,
                other => panic!("{} has cache type {other}", file.path),
            }
            let mut converter = Converter::new(&m, &templates);
            for tag in m.tags().iter().filter(|t| t.group == Group::new(b"wphi")) {
                let path = format!("{} {}", file.path, tag.name);
                let id = converter
                    .weapon_hud(tag.id, false)
                    .unwrap_or_else(|e| panic!("{path}: {e}"));
                let converted = &converter.tree.tags[local_index(id).unwrap()].1;
                assert_eq!(converted.group, map::FourCC(*b"nhdt"), "{path}");
                let r = defs::from_built(nhdt, &converted.root).unwrap();
                let mut bitmaps = block(&r, "bitmap_widgets").iter();
                let mut texts = block(&r, "text_widgets").iter();
                let entries = h1hud::weapon_entries(&m, tag.id).unwrap();
                assert_eq!(entries.len(), source_weapon_entries(&m, tag.id), "{path}");
                authored += entries.iter().filter(|e| e.wphi == tag.id).count();
                for (i, e) in entries.iter().enumerate() {
                    let desc = format!("{path} entry {i} {:?}", e.kind);
                    let mut copies = 1;
                    if let Kind::Crosshair(crosshair_type::ZOOM_LEVEL, flags) = e.kind {
                        let bm = Bitmap::read(&m, m.tag(e.bitmap.unwrap()).unwrap()).unwrap();
                        let sprites = bm.sequences[e.sequence as usize].sprites.len();
                        let levels = if flags & (h1hud::OVERLAY_WHEN_UNZOOMED | 0x20) != 0 {
                            1
                        } else {
                            h1hud::ZOOM_LEVELS
                                + usize::from(flags & h1hud::OVERLAY_WHEN_ZOOMED == 0)
                        };
                        copies = sprites.min(levels);
                        assert_ne!(copies, 0, "{desc}");
                    }
                    // A whole number is one digit widget per digit; the
                    // rest stay a Halo 2 text.
                    let digits = matches!(&e.kind, Kind::Number(_, n, _) if h1hud::digits_drawable(n));
                    if let Kind::Number(_, n, _) = &e.kind {
                        if digits {
                            copies = usize::from(n.digits);
                        }
                    }
                    // Check every emitted layout against this same source
                    // entry, including both cropped halves of an aim sprite.
                    let layouts = match e.kind {
                        _ if e.hidden => 1,
                        Kind::Crosshair(crosshair_type::AIM, flags)
                            if flags & h1hud::OVERLAY_WHEN_ZOOMED == 0 =>
                        {
                            3
                        }
                        Kind::Crosshair(..) | Kind::Warning(crosshair_type::NO_GRENADES, ..) => 1,
                        Kind::Number(h1hud::WeaponState::Other(6 | 7), _, false) => 1,
                        Kind::Number(..) | Kind::Static(..) | Kind::Overlay(..)
                            if e.colour == 0 =>
                        {
                            1
                        }
                        _ => 2,
                    };
                    for _ in 0..copies * layouts {
                        let text = matches!(e.kind, Kind::Number(..)) && !digits;
                        let row = if text { texts.next() } else { bitmaps.next() }
                            .unwrap_or_else(|| panic!("unplaced {desc}"));
                        assert_eq!(
                            row.get("h1_screen"),
                            Some(&Val::Int((input::SCREEN + e.screen).into())),
                            "{desc}"
                        );
                        for field in if text {
                            &["shader"][..]
                        } else {
                            &["bitmap", "shader"][..]
                        } {
                            assert!(
                                matches!(
                                    row.get(field),
                                    Some(Val::Ref {
                                        target: Target::Id(_),
                                        ..
                                    })
                                ),
                                "{desc} missing {field}"
                            );
                        }
                        if !text {
                            let reticle = matches!(e.kind, Kind::Crosshair(..) | Kind::Warning(..));
                            let half_size = reticle && e.split_flags & 2 == 0;
                            assert_eq!(
                                row.get("h1_half_size"),
                                Some(&Val::Int(i64::from(half_size))),
                                "{desc}"
                            );
                            assert_eq!(
                                row.get("h1_frame_period"),
                                Some(&Val::Int(e.frame_period.into())),
                                "{desc}"
                            );
                            for mode in ["full", "half", "quarter"] {
                                assert_eq!(
                                    row.get(&format!("sequence_{mode}")),
                                    Some(&Val::Int(e.sequence.into())),
                                    "{desc}"
                                );
                            }
                        }
                        let inputs = match e.kind {
                            Kind::Meter(state, [min, mul, add]) => {
                                [h1hud::weapon_meter_input(state).unwrap(), min, mul, add]
                            }
                            Kind::Number(state, number, magazines) => {
                                let value = h1hud::weapon_number_input(state).unwrap();
                                if magazines {
                                    [input::MAGAZINES, value, number.digits, number.flags]
                                } else if matches!(value, input::RANGE | input::ELEVATION) {
                                    [value, number.fraction_digits, number.digits, number.flags]
                                } else {
                                    [value, 0, 0, 0]
                                }
                            }
                            Kind::Warning(kind, flags, _) => {
                                [input::WARNING, kind as u8, flags as u8, 0]
                            }
                            _ => [0; 4],
                        };
                        for (slot, value) in inputs.into_iter().enumerate() {
                            assert_eq!(
                                row.get(&format!("input_{}", slot + 1)),
                                Some(&Val::Int(value.into())),
                                "{desc}"
                            );
                        }
                        if let Kind::Crosshair(kind, flags) = e.kind {
                            let mut expected = vec![kind as u8, flags as u8];
                            expected.extend(e.flash);
                            assert_eq!(
                                row.at("effects[0].horizontal_offset_function"),
                                Some(&Val::Data(expected)),
                                "{desc} lost its aim or zoom sprite profile"
                            );
                        }
                        if matches!(e.kind, Kind::Warning(..)) {
                            let Some(Val::Data(profile)) = row.at("effects[0].rotation_function") else {
                                panic!("{desc} has no warning profile");
                            };
                            let mut source =
                                Vec::from_iter(e.thresholds.into_iter().flat_map(i16::to_le_bytes));
                            source.extend(e.flash);
                            assert_eq!(profile, &source, "{desc}");
                        }
                    }
                }
                let pictures: Vec<_> = bitmaps.collect();
                assert_eq!((pictures.len(), texts.len()), (2, 0), "{path}");
                for picture in &pictures {
                    assert_eq!(picture.get("name"), Some(&Val::text(h1hud::WEAPON_PICTURE_WIDGET)), "{path}");
                    assert_eq!(picture.get("sequence_full"), Some(&Val::Int(0)), "{path}");
                }
                assert_eq!(pictures[0].get("bitmap"), pictures[1].get("bitmap"), "{path}");
                interfaces += 1;
            }
        }
    }
    assert_eq!(
        (campaign, multiplayer, interfaces, authored),
        (10, 13, 360, 1497)
    );
}
