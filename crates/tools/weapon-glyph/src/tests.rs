use super::*;

/// Two invented games' layouts, as two real games' sit: apart.
struct A;
struct B;

impl Layout for A {
    const MAGIC: [u8; 4] = *b"TAWG";
    const VERSION: u8 = 1;
    const FIRST: u16 = 0xe700;
    const SLOTS: usize = 14;
}

impl Layout for B {
    const MAGIC: [u8; 4] = *b"TBWG";
    const VERSION: u8 = 3;
    const FIRST: u16 = 0xe780;
    const SLOTS: usize = 40;
}

/// A font of one blank record every unit maps to, ascent 18.
fn blank_font() -> Vec<u8> {
    let mut data = vec![0; font::RECORDS_OFFSET + font::RECORD_LEN];
    let put = |data: &mut Vec<u8>, at: usize, n: u32| data[at..at + 4].copy_from_slice(&n.to_le_bytes());
    put(&mut data, font::HEADER_OFFSET, font::MAGIC);
    put(&mut data, font::HEADER_OFFSET + 4, 18);
    put(&mut data, font::HEADER_OFFSET + 0xc, 1);
    data
}

fn ramp(width: usize, height: usize) -> Glyph {
    Glyph::new(width, height, (0..width * height).map(|i| LEVELS[i % LEVELS.len()]).collect())
}

#[test]
fn the_grenades_are_drawn_in_retail_metrics_each_its_own() {
    for kind in Grenade::ALL {
        let g = kind.glyph();
        assert!(g.is_retail_shaped(), "{kind:?}: {}x{}", g.width, g.height);
        let levels: std::collections::BTreeSet<_> = g.alpha.iter().copied().collect();
        for want in [FILL, LINE, BRIGHT] {
            assert!(levels.contains(&want), "{kind:?}: no level {want}");
        }
    }
    for (i, a) in Grenade::ALL.iter().enumerate() {
        for b in &Grenade::ALL[i + 1..] {
            assert_ne!(a.glyph(), b.glyph(), "{a:?} and {b:?} draw alike");
        }
    }
    assert_eq!(grenade(true), Grenade::Plasma.glyph());
    assert_eq!(grenade(false), Grenade::Frag.glyph());
}

#[test]
fn a_set_survives_its_file_and_is_only_its_games() {
    let mut a = Set::<A>::new();
    a.put(0, ramp(57, 22));
    a.put(11, grenade(false));
    let back = Set::<A>::from_bytes(&a.to_bytes()).unwrap();
    assert_eq!(back, a);
    assert_eq!(back.len(), 2);
    assert!(back.get(1).is_none());
    // Another game's file, short, trailing bytes, alpha past 15: no set.
    let mut b = Set::<B>::new();
    b.put(39, ramp(30, 20));
    assert_eq!(Set::<B>::from_bytes(&b.to_bytes()).unwrap(), b);
    assert!(Set::<A>::from_bytes(&b.to_bytes()).is_none());
    assert!(Set::<B>::from_bytes(&a.to_bytes()).is_none());
    let bytes = a.to_bytes();
    assert!(Set::<A>::from_bytes(&bytes[1..]).is_none());
    assert!(Set::<A>::from_bytes(&bytes[..bytes.len() - 1]).is_none());
    assert!(Set::<A>::from_bytes(&[bytes.clone(), vec![0]].concat()).is_none());
    let mut bad = a.clone();
    bad.put(2, Glyph { width: 1, height: 1, alpha: vec![16] });
    assert!(Set::<A>::from_bytes(&bad.to_bytes()).is_none());
    // A version that is not the layout's.
    let mut old = bytes;
    old[4] = 0;
    assert!(Set::<A>::from_bytes(&old).is_none());
}

#[test]
fn two_games_glyphs_go_into_one_font_each_at_its_own_units() {
    let (mut a, mut b) = (Set::<A>::new(), Set::<B>::new());
    let (ga, gb) = (ramp(57, 22), Grenade::Spike.glyph());
    a.put(0, ga.clone());
    b.put(0, gb.clone());
    b.put(39, ga.clone());
    let original = blank_font();
    let once = a.patch(&original).unwrap();
    let both = b.patch(&once).unwrap();
    let f = Font::parse(&both).unwrap();
    f.validate().unwrap();
    for (unit, want) in [(A::unit(0), &ga), (B::unit(0), &gb), (B::unit(39), &ga)] {
        let g = f.glyph(unit).unwrap();
        let r = g.record;
        assert_eq!((r.width, r.height, r.advance, r.x_offset), (want.width, want.height, want.width as i16, 0));
        assert_eq!(r.y_offset, 18);
        let back: Vec<u8> = g.pixels.iter().map(|p| (p >> 12) as u8).collect();
        assert_eq!(back, want.alpha, "unit {unit:#x}");
    }
    assert!(!has_glyph(&f, A::unit(1)));
    // A font that has them is left alone, and a non-font is none.
    assert_eq!(a.patch(&both), None);
    assert_eq!(b.patch(&both), None);
    assert_eq!(a.patch(b"not a font"), None);
    assert_eq!(Set::<A>::new().patch(&original), None);
}

#[test]
fn units_and_slots_map_both_ways_and_ranges_can_be_checked_apart() {
    assert_eq!(A::slot_of_unit(A::unit(13)), Some(13));
    assert_eq!(A::slot_of_unit(A::unit(14)), None);
    assert_eq!(A::slot_of_unit(A::FIRST - 1), None);
    assert!(ranges_are_disjoint((A::FIRST, A::SLOTS), (B::FIRST, B::SLOTS)));
    assert!(!ranges_are_disjoint((0xe700, 0x81), (B::FIRST, B::SLOTS)));
    assert!(!ranges_are_disjoint((B::FIRST, B::SLOTS), (B::FIRST + 39, 2)));
}
