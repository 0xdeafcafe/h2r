use super::*;
use crate::{manifest::Layer};
use content_hash::Sha256;

fn derived(name: &str, map: &str) -> Manifest {
    let mut m = Manifest::retail(map, Sha256([1; 32]));
    m.package.name = name.into();
    m.base.sha256 = None;
    m.base.derived = true;
    m.patches = vec![Layer {
        file: format!("{map}.map"),
        sha256: Sha256([2; 32]),
    }];
    m
}

fn base_entry() -> BaseEntry {
    BaseEntry {
        map_id: 7,
        map: "alpha".into(),
        name: "Alpha".into(),
        sort: 30,
        flags: 0x5,
        teams: [3; 16],
    }
}

pub(crate) fn png_bytes(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    let mut wr = e.write_header().unwrap();
    let px: Vec<u8> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .flat_map(|(x, y)| f(x, y))
        .collect();
    wr.write_image_data(&px).unwrap();
    drop(wr);
    out
}

#[test]
fn a_record_from_a_manifest_passes_1_0s_check() {
    let mut m = derived("Coldsnap", "coldsnap");
    m.package.description = Some("Ice everywhere".into());
    let e = Entry::for_manifest(&m, 0x1234_5678, None, generated_card(&m.map_id()));
    let r = e.to_v2().unwrap();
    assert_eq!(r.len(), V2_LEN);
    patch_lvl::validate_v2(&r).unwrap();
    assert_eq!(u32_at(&r, VERSION), 2);
    assert_eq!(u32_at(&r, KIND), 1);
    let mut zeroed = r.clone();
    zeroed[CRC..CRC + 4].fill(0);
    assert_eq!(u32_at(&r, CRC), patch_lvl::crc32(&zeroed));
    assert_eq!(patch_lvl::map_name(&r).unwrap(), "coldsnap");
    assert_eq!(patch_lvl::v2_map_id(&r), 0x1234_5678);
    assert_eq!(u32_at(&r, UNUSED), u32::MAX);
    assert_eq!(Entry::from_v2(&r).unwrap(), e, "round trip");
}

#[test]
fn fields_come_from_the_manifest_and_the_base() {
    let mut m = derived("Coldsnap", "coldsnap");
    let e = Entry::for_manifest(&m, LIST_ID_FIRST, None, vec![0; PREVIEW_LEN]);
    assert_eq!(e.scenario, "scenarios\\multi\\coldsnap\\coldsnap");
    assert!(e.names.iter().all(|n| n == "Coldsnap"), "every language");
    assert!(e.descriptions.iter().all(String::is_empty));
    assert_eq!(
        (e.sort, e.flags, e.teams),
        (DEFAULT_SORT, DEFAULT_FLAGS, DEFAULT_TEAMS)
    );

    m.package.description = Some("Cold".into());
    m.list = Some(ListInfo {
        base: Some("alpha".into()),
        sort: Some(-5),
        name: [("ja".to_string(), "コールド".to_string())].into(),
        description: [("pt".to_string(), "Frio".to_string())].into(),
    });
    m.validate().unwrap();
    let id = m.map_id();
    m.list = None;
    assert_eq!(m.map_id(), id, "[list] is not part of the MapId");
    m.list = Some(ListInfo {
        base: Some("alpha".into()),
        sort: Some(-5),
        name: [("ja".to_string(), "コールド".to_string())].into(),
        description: [("pt".to_string(), "Frio".to_string())].into(),
    });
    let b = base_entry();
    let e = Entry::for_manifest(&m, LIST_ID_FIRST, Some(&b), vec![0; PREVIEW_LEN]);
    assert_eq!(e.names[0], "Coldsnap");
    assert_eq!(e.names[1], "コールド");
    assert_eq!(e.descriptions[8], "Frio");
    assert_eq!(e.descriptions[2], "Cold");
    assert_eq!((e.sort, e.flags, e.teams), (-5, 0x5, [3; 16]));
    let back = Entry::from_v2(&e.to_v2().unwrap()).unwrap();
    assert_eq!(back, e);
}

#[test]
fn list_section_is_checked() {
    let mut m = derived("X", "x");
    m.list = Some(ListInfo {
        base: Some("../a".into()),
        ..Default::default()
    });
    assert!(m.validate().unwrap_err().to_string().contains("base"));
    m.list = Some(ListInfo {
        name: [("xx".to_string(), "a".to_string())].into(),
        ..Default::default()
    });
    assert!(m.validate().unwrap_err().to_string().contains("language"));
    let toml = "[package]\nformat = 1\nname = \"X\"\n[base]\nmap = \"x\"\nderived = true\n[[patch]]\nfile = \"x.map\"\nsha256 = \"0202020202020202020202020202020202020202020202020202020202020202\"\n[list]\nbase = \"lockout\"\nsort = 9\nname.ja = \"y\"\n";
    let parsed = Manifest::from_toml(toml).unwrap();
    assert_eq!(parsed.list.as_ref().unwrap().name["ja"], "y");
    assert_eq!(Manifest::from_toml(&parsed.to_toml()).unwrap(), parsed);
}

#[test]
fn long_text_is_cut_with_room_for_the_terminator() {
    let mut m = derived(&"N".repeat(40), "x");
    m.package.description = Some("é".repeat(200));
    let mut e = Entry::for_manifest(&m, LIST_ID_FIRST, None, vec![0; PREVIEW_LEN]);
    e.names[3] = "😀".repeat(20); // surrogate pairs are never split
    let back = Entry::from_v2(&e.to_v2().unwrap()).unwrap();
    assert_eq!(back.names[0], "N".repeat(31));
    assert_eq!(back.descriptions[0], "é".repeat(127));
    assert_eq!(back.names[3].encode_utf16().count(), 30);
    assert!(back.names[3].ends_with('😀'));
    let mut bad = e.clone();
    bad.preview.pop();
    assert!(bad.to_v2().is_err());
    bad = e.clone();
    bad.scenario = "x".repeat(256);
    assert!(bad.to_v2().is_err());
}

#[test]
fn the_large_preview_lines_up_with_the_preview_at_every_fourth_pixel() {
    let png = png_bytes(300, 100, |x, y| [(x % 251) as u8, y as u8, 7]);
    let (w, h, rgba) = decode_image(&png).unwrap();
    let retail: Vec<u8> = (0..PREVIEW_LEN).map(|i| (i % 253) as u8).collect();
    let mut small = preview_from_rgba(w, h, &rgba);
    with_frame(&mut small, &retail);
    let big = preview_large_from_rgba(w, h, &rgba, Some(&retail));
    assert_eq!(big.len(), LARGE_W * LARGE_H * 4);
    for y in 0..PREVIEW_H {
        for x in 0..PREVIEW_W {
            let s = &small[(y * PREVIEW_W + x) * 4..][..4];
            for (dy, dx) in [(0, 0), (LARGE - 1, LARGE - 1)] {
                let b = &big[((y * LARGE + dy) * LARGE_W + x * LARGE + dx) * 4..][..4];
                assert_eq!(b[3], s[3], "{x},{y}: alpha");
                if s[3] == 0xff {
                    // The frame: BGRA in the record, RGBA in the substitute.
                    assert_eq!([b[2], b[1], b[0]], s[..3], "{x},{y}: frame colour");
                }
            }
        }
    }
}

#[test]
fn the_large_preview_made_from_the_image_bytes_is_the_one_made_from_its_pixels() {
    let png = png_bytes(300, 100, |x, y| [(x % 251) as u8, y as u8, 7]);
    let (w, h, rgba) = decode_image(&png).unwrap();
    let retail: Vec<u8> = (0..PREVIEW_LEN).map(|i| (i % 253) as u8).collect();
    for retail in [None, Some(&retail[..])] {
        let old = preview_large_from_rgba(w, h, &rgba, retail);
        assert_eq!(preview_large_from_image(&png, retail), Some(old));
    }
    assert_eq!(preview_large_from_image(b"not an image", None), None);
}

#[test]
fn the_alpha_mask_has_the_shipped_shape() {
    let count = |a: u8| {
        (0..PREVIEW_H)
            .flat_map(|y| (0..PREVIEW_W).map(move |x| (x, y)))
            .filter(|&(x, y)| preview_alpha(x, y) == a)
            .count()
    };
    assert_eq!(count(0), 136, "a 16-pixel triangle");
    assert_eq!(count(0xff), 834, "the frame and the cut's edge");
    assert_eq!(count(0xbf), PREVIEW_W * PREVIEW_H - 136 - 834);
    assert_eq!(preview_alpha(PREVIEW_W - 1, PREVIEW_H - 1), 0);
    assert_eq!(preview_alpha(204, 206), 0);
    assert_eq!(preview_alpha(203, 206), 0xff);
    assert_eq!(preview_alpha(1, 1), 0xbf);
}

#[test]
fn a_png_is_scaled_cropped_and_stored_bgra() {
    // A 440x207 image, left half red, right half blue: covering keeps the
    // scale at 1 and crops the middle 220 columns, half red, half blue.
    let png = png_bytes(
        440,
        207,
        |x, _| if x < 220 { [255, 0, 0] } else { [0, 0, 255] },
    );
    let (w, h, rgba) = decode_image(&png).unwrap();
    assert_eq!((w, h), (440, 207));
    let p = preview_from_rgba(w, h, &rgba);
    assert_eq!(p.len(), PREVIEW_LEN);
    let px = |x: usize, y: usize| &p[(y * PREVIEW_W + x) * 4..][..4];
    assert_eq!(px(10, 100), [0, 0, 255, 0xbf], "red is B=0, G=0, R=255");
    assert_eq!(px(200, 100), [255, 0, 0, 0xbf], "blue");
    assert_eq!(px(0, 0)[3], 0xff);
    // A small square image is scaled up to cover, keeping its colour.
    let png = png_bytes(4, 4, |_, _| [10, 20, 30]);
    let (w, h, rgba) = decode_image(&png).unwrap();
    let p = preview_from_rgba(w, h, &rgba);
    assert_eq!(&p[(50 * PREVIEW_W + 50) * 4..][..3], [30, 20, 10]);
    // Top row first: a vertical gradient keeps its direction.
    let png = png_bytes(220, 207, |_, y| [y as u8, 0, 0]);
    let (w, h, rgba) = decode_image(&png).unwrap();
    let p = preview_from_rgba(w, h, &rgba);
    assert_eq!(p[(5 * PREVIEW_W + 5) * 4 + 2], 5);
    assert_eq!(p[(200 * PREVIEW_W + 5) * 4 + 2], 200);
    assert!(decode_image(b"GIF89a").is_err());
    assert!(
        decode_image(&[0xff, 0xd8, 0xff, 0xe0, 0, 0]).is_err(),
        "a broken JPEG is refused"
    );
}

#[test]
fn preview_falls_back_to_the_base_then_a_card() {
    let dir = std::env::temp_dir().join(format!("h2-content-preview-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut m = derived("X", "x");
    let base = vec![9u8; PREVIEW_LEN];
    assert_eq!(preview_for(&m, &dir, Some(base.clone())).unwrap(), base);
    let card = preview_for(&m, &dir, None).unwrap();
    assert_eq!(card, generated_card(&m.map_id()));
    assert_eq!(card.len(), PREVIEW_LEN);
    assert_eq!(card[3], 0xff);
    assert_eq!(
        preview_for(&m, &dir, Some(vec![1, 2])).unwrap(),
        card,
        "a wrong-sized base is ignored"
    );
    std::fs::write(dir.join("p.png"), png_bytes(8, 8, |_, _| [1, 2, 3])).unwrap();
    m.package.image = Some("p.png".into());
    let img = preview_for(&m, &dir, Some(base)).unwrap();
    assert_eq!(
        &img[(9 * PREVIEW_W + 9) * 4..][..4],
        [3, 2, 1, 0xbf],
        "the image wins"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn ids_are_in_range_stable_and_never_collide() {
    let ids: Vec<MapId> = (0..50u8).map(|i| MapId([i; 32])).collect();
    let got = list_ids(&ids, &[]);
    assert!(
        got.iter()
            .all(|i| (LIST_ID_FIRST..=LIST_ID_LAST).contains(i))
    );
    let mut rev = ids.clone();
    rev.reverse();
    let mut back = list_ids(&rev, &[]);
    back.reverse();
    assert_eq!(got, back, "independent of order");
    assert_eq!(got[3], preferred_id(&ids[3]));
    // Two MapIds preferring the same id, and a retail id in the way.
    let a = MapId([0; 32]);
    let mut b = MapId([0; 32]);
    b.0[31] = 1;
    assert_eq!(preferred_id(&a), preferred_id(&b));
    let p = preferred_id(&a);
    let got = list_ids(&[b, a], &[p]);
    assert_eq!(got, [p + 2, p + 1]);
    // Wrapping at the top of the range.
    let mut top = MapId([0; 32]);
    top.0[..4].copy_from_slice(&(LIST_ID_LAST - LIST_ID_FIRST).to_le_bytes());
    assert_eq!(preferred_id(&top), LIST_ID_LAST);
    assert_eq!(list_ids(&[top], &[LIST_ID_LAST]), [LIST_ID_FIRST]);
}

#[test]
fn offers_are_apart_from_the_map_packs() {
    assert_eq!(offer_content(LIST_ID_FIRST), 0x8001_0000);
    assert!(is_new_map_offer(offer_content(LIST_ID_LAST)));
    for low in [0x0101, 0x03ff, 1, 3, 0x8000_0000, 0xffff_ffff] {
        assert!(!is_new_map_offer(low), "{low:#x}");
    }
}

#[test]
fn base_entries_read_from_a_slot() {
    let mut slot = vec![0u8; SLOT_LEN];
    slot[..4].copy_from_slice(&0x55u32.to_le_bytes());
    slot[SLOT_PATH..SLOT_PATH + 13].copy_from_slice(b"a\\multi\\bravo");
    slot[SLOT_SORT..SLOT_SORT + 4].copy_from_slice(&40u32.to_le_bytes());
    slot[SLOT_FLAGS] = 2;
    slot[SLOT_TEAMS..SLOT_TEAMS + 16].copy_from_slice(&[4; 16]);
    let b = BaseEntry::from_slot(&slot).unwrap();
    assert_eq!(
        b,
        BaseEntry {
            map_id: 0x55,
            map: "bravo".into(),
            name: String::new(),
            sort: 40,
            flags: 2,
            teams: [4; 16]
        }
    );
    slot[..4].fill(0xff);
    assert_eq!(BaseEntry::from_slot(&slot), None, "an empty slot");
    assert_eq!(BaseEntry::from_slot(&slot[..10]), None);
}

/// A preview made from an image has the frame's alpha but the image's
/// colours on it, so the Select Map dialog showed it with no border.
/// [`with_frame`] gives the frame retail's colours and leaves the rest.
#[test]
fn a_preview_takes_retail_s_frame_colours_and_keeps_its_picture() {
    let img = preview_from_rgba(2, 2, &[200, 100, 50, 255].repeat(4));
    // A retail preview: a frame colour of its own, a picture inside.
    let retail: Vec<u8> = (0..PREVIEW_LEN / 4)
        .flat_map(|i| {
            let (x, y) = (i % PREVIEW_W, i / PREVIEW_W);
            match preview_alpha(x, y) {
                0xff => [0xf0, 0xd0, 0xa0, 0xff],
                a => [1, 2, 3, a],
            }
        })
        .collect();
    let mut framed = img.clone();
    with_frame(&mut framed, &retail);
    let mut border = 0;
    for (i, (f, o)) in framed
        .as_chunks::<4>()
        .0
        .iter()
        .zip(img.as_chunks::<4>().0)
        .enumerate()
    {
        let (x, y) = (i % PREVIEW_W, i / PREVIEW_W);
        if preview_alpha(x, y) == 0xff {
            assert_eq!(*f, [0xf0, 0xd0, 0xa0, 0xff], "{x},{y}");
            border += 1;
        } else {
            assert_eq!(f, o, "{x},{y}: the picture and the cut corner stay");
        }
    }
    assert!(
        border > 2 * (PREVIEW_W + PREVIEW_H) - 40,
        "{border} border pixels"
    );
    // Before, the border was the image's own colour.
    assert_eq!(&img[..4], [50, 100, 200, 0xff]);
    // A wrong length leaves it.
    let mut short = vec![9u8; 16];
    with_frame(&mut short, &retail);
    assert_eq!(short, [9u8; 16]);
}

/// A map variant of a mode is named mode then map, from the base map's own
/// list name, in every language, with no suffix on the map.
#[test]
fn a_mode_variant_is_named_mode_then_its_base_maps_name() {
    let mut m = Manifest::retail("alpha", Sha256([1; 32]));
    m.package.name = "alpha".into();
    m.package.mode = Some("firefight".into());
    m.validate().unwrap();
    let b = base_entry();
    let e = Entry::for_manifest(&m, LIST_ID_FIRST, Some(&b), vec![0; PREVIEW_LEN]);
    assert!(e.names.iter().all(|n| n == "Firefight \u{b7} Alpha"), "{:?}", e.names);
    // A base entry of another map (the list's first slot, used for flags)
    // does not name the variant.
    let other = BaseEntry { map: "bravo".into(), name: "Bravo".into(), ..base_entry() };
    let e = Entry::for_manifest(&m, LIST_ID_FIRST, Some(&other), vec![0; PREVIEW_LEN]);
    assert_eq!(e.names[0], "Firefight \u{b7} alpha");
    let e = Entry::for_manifest(&m, LIST_ID_FIRST, None, vec![0; PREVIEW_LEN]);
    assert_eq!(e.names[0], "Firefight \u{b7} alpha");
    // A plain map keeps its package name.
    let plain = derived("Coldsnap", "coldsnap");
    let e = Entry::for_manifest(&plain, LIST_ID_FIRST, None, vec![0; PREVIEW_LEN]);
    assert_eq!(e.names[0], "Coldsnap");
}

/// The list names a variant never says "firefight" after the map.
#[test]
fn a_variants_name_has_the_mode_once_and_first() {
    use crate::manifest::{split_variant_name, variant_name};
    assert_eq!(variant_name("firefight", "Lockout"), "Firefight \u{b7} Lockout");
    assert_eq!(variant_name("firefight-probe", "Lockout"), "Firefight Probe \u{b7} Lockout");
    assert_eq!(split_variant_name("Firefight \u{b7} Lockout"), Some(("Firefight", "Lockout")));
    assert_eq!(split_variant_name("Lockout"), None);
    assert_eq!(split_variant_name("Firefight \u{b7} "), None);
}

#[test]
fn the_list_grows_by_offers_in_steps_up_to_the_ceiling() {
    assert_eq!(grown_len(RETAIL_SLOTS, 0), 50, "no offers, retail's list");
    assert_eq!(grown_len(RETAIL_SLOTS, 1), 64);
    assert_eq!(grown_len(RETAIL_SLOTS, 14), 64);
    assert_eq!(grown_len(RETAIL_SLOTS, 15), 96, "50 and 15 is 65");
    assert_eq!(grown_len(RETAIL_SLOTS, 1_000_000), MAX_SLOTS);
    assert_eq!(MAX_SLOTS % SLOT_STEP, 0);
    assert_eq!(grown_len(6, 40), 6, "only retail's list grows");
}

#[test]
fn padding_copies_the_first_free_slot_and_keeps_the_rest() {
    let mut used = vec![7u8; SLOT_LEN];
    used[..4].copy_from_slice(&3u32.to_le_bytes());
    let mut free = vec![9u8; SLOT_LEN];
    free[..4].fill(0xff);
    let mut slots = vec![used.clone(), free.clone()];
    pad_free(&mut slots, 5);
    assert_eq!(slots.len(), 5);
    assert_eq!(slots[0], used);
    assert!(slots[1..].iter().all(|s| *s == free));
    pad_free(&mut slots, 2);
    assert_eq!(slots.len(), 5, "never shortens");
    let mut none = vec![used];
    pad_free(&mut none, 2);
    assert_eq!(none[1][..4], [0xff; 4]);
    assert_eq!(none[1].len(), SLOT_LEN);
}
