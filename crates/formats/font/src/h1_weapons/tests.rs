use super::*;

/// A font of one blank record every unit maps to, ascent 18.
fn blank_font() -> Vec<u8> {
    let mut data = vec![0; crate::RECORDS_OFFSET + crate::RECORD_LEN];
    let put = |data: &mut Vec<u8>, at: usize, n: u32| data[at..at + 4].copy_from_slice(&n.to_le_bytes());
    put(&mut data, crate::HEADER_OFFSET, crate::MAGIC);
    put(&mut data, crate::HEADER_OFFSET + 4, 18);
    put(&mut data, crate::HEADER_OFFSET + 0xc, 1);
    data
}

fn ramp(width: usize, height: usize) -> Glyph {
    let alpha = (0..width * height).map(|i| LEVELS[i % LEVELS.len()]).collect();
    Glyph::new(width, height, alpha)
}

#[test]
fn slots_have_units_of_their_own() {
    for (i, s) in SLOTS.iter().enumerate() {
        assert_eq!(slot_of_unit(unit(i)), Some(i), "{}", s.label);
        assert_eq!(slot_of_tag(&s.group, &s.tag.to_uppercase()), Some(i));
        // Private use, past the retail icons and the other kits' pictures.
        assert!((0xe700..0xe800).contains(&unit(i)));
    }
    assert_eq!(slot_of_unit(FIRST - 1), None);
    assert_eq!(slot_of_unit(unit(SLOTS.len())), None);
    assert_eq!(slot_of_tag(b"weap", "weapons\\no such\\gun"), None);
    // The same tag name in another group is not the weapon.
    assert_eq!(slot_of_tag(b"eqip", SLOTS[0].tag), None);
}

#[test]
fn the_grenades_are_drawn_in_retail_metrics() {
    for plasma in [false, true] {
        let g = grenade(plasma);
        assert!(g.is_retail_shaped(), "plasma {plasma}: {}x{}", g.width, g.height);
        let levels: std::collections::BTreeSet<_> = g.alpha.iter().copied().collect();
        // A fill, an outline and some bright line work.
        for want in [FILL, LINE, BRIGHT] {
            assert!(levels.contains(&want), "plasma {plasma}: no level {want}");
        }
    }
    assert_ne!(grenade(false), grenade(true));
}

#[test]
fn a_set_survives_its_file() {
    let mut set = Set::new();
    set.put(0, ramp(57, 22));
    set.put(11, grenade(false));
    let back = Set::from_bytes(&set.to_bytes()).unwrap();
    assert_eq!(back, set);
    assert_eq!(back.len(), 2);
    assert!(back.get(1).is_none());
    // Not a set: wrong magic, short, trailing bytes, alpha past 15.
    let bytes = set.to_bytes();
    assert!(Set::from_bytes(&bytes[1..]).is_none());
    assert!(Set::from_bytes(&bytes[..bytes.len() - 1]).is_none());
    assert!(Set::from_bytes(&[bytes.clone(), vec![0]].concat()).is_none());
    let mut bad = set.clone();
    bad.put(2, Glyph { width: 1, height: 1, alpha: vec![16] });
    assert!(Set::from_bytes(&bad.to_bytes()).is_none());
}

#[test]
fn the_glyphs_go_into_a_font_and_come_back_out() {
    let mut set = Set::new();
    let (a, b) = (ramp(57, 22), grenade(true));
    set.put(0, a.clone());
    set.put(12, b.clone());
    let original = blank_font();
    let out = set.patch(&original).unwrap();
    let f = Font::parse(&out).unwrap();
    f.validate().unwrap();
    for (slot, want) in [(0, &a), (12, &b)] {
        let g = f.glyph(unit(slot)).unwrap();
        let r = g.record;
        // As retail's: the width the advance, flush, top on the ascent.
        assert_eq!((r.width, r.height, r.advance, r.x_offset), (want.width, want.height, want.width as i16, 0));
        assert_eq!(r.y_offset, 18);
        let back: Vec<u8> = g.pixels.iter().map(|p| (p >> 12) as u8).collect();
        assert_eq!(back, want.alpha, "slot {slot}");
        assert!(g.pixels.iter().all(|p| p & 0x0fff == 0x0fff));
    }
    // A slot with no glyph is left as the font had it.
    assert!(!has_glyph(&f, unit(1)));
    // Other glyphs are as they were.
    assert_eq!(f.glyph(u16::from(b'A')).unwrap().record, Font::parse(&original).unwrap().glyph(u16::from(b'A')).unwrap().record);
    // A font that has them is left alone.
    assert_eq!(set.patch(&out), None);
    assert_eq!(set.patch(b"not a font"), None);
    assert_eq!(Set::new().patch(&original), None);
}
