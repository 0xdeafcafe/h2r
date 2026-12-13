use super::*;

fn put(b: &mut [u8], at: usize, x: u32) {
    b[at..at + 4].copy_from_slice(&x.to_le_bytes());
}

fn half(b: &mut [u8], at: usize, x: u16) {
    b[at..at + 2].copy_from_slice(&x.to_le_bytes());
}

// Two faces share one page. Both have a zero, but with different ink.
// Slots 6 and 8 alias face 1 while slot 0 selects face 0.
fn sample() -> Vec<u8> {
    let mut b = vec![0; 2 * PAGE];
    let table = HEADER + 2 * FACE + 2;
    put(&mut b, 0, 0xc000_0003);
    put(&mut b, 4, 2);
    put(&mut b, 0x108, HEADER as u32);
    put(&mut b, 0x10c, (table - HEADER) as u32);
    put(&mut b, 0x110, table as u32);
    put(&mut b, 0x114, 1);
    for slot in [6, 8] {
        put(&mut b, 0xc8 + slot * 4, 1);
    }
    for i in 0..2 {
        let face = HEADER + FACE * i;
        let size = (FACE + 2 * i) as u32;
        put(&mut b, 8 + 12 * i, face as u32);
        put(&mut b, 12 + 12 * i, size);
        half(&mut b, 18 + 12 * i, 1);
        put(&mut b, face, 0xf000_0005);
        b[face + 4] = b'A' + i as u8;
        half(&mut b, face + 0x24, 3);
        half(&mut b, face + 0x26, 1);
        put(&mut b, face + 0x2c, FACE as u32);
        put(&mut b, face + 0x30, i as u32);
        put(&mut b, face + 0x134, size);
        put(&mut b, face + 0x13c, 1);
        let key = ((i as u32) << 16) | u32::from(b'0');
        put(&mut b, table + 4 * i, key);
        put(&mut b, PAGE + 8 + 8 * i, key);
        let pos = 24 + 16 * i;
        put(&mut b, PAGE + 12 + 8 * i, pos as u32);
        let p = PAGE + pos;
        half(&mut b, p, 2 + i as u16);
        half(&mut b, p + 2, 1 + i as u16);
        half(&mut b, p + 4, 2);
        half(&mut b, p + 6, 1 + i as u16);
        half(&mut b, p + 8, (-1i16) as u16);
        half(&mut b, p + 10, 3);
    }
    let second = HEADER + FACE;
    b[second + 0x34 + usize::from(b'B')..second + 0x134].fill(1);
    b[second + FACE..second + FACE + 2].copy_from_slice(&[b'V', 255]);
    half(&mut b, PAGE, 8);
    half(&mut b, PAGE + 2, 2);
    half(&mut b, PAGE + 4, 24);
    half(&mut b, PAGE + 6, 32);
    b[PAGE + 36] = 0x42;
    b[PAGE + 52..PAGE + 54].copy_from_slice(&[0xe3, 2]);
    b
}

#[test]
fn resolves_hud_slots_and_face_local_glyphs_on_a_shared_page() {
    let p = Package::parse(sample()).unwrap();
    let face = p.face(0).unwrap();
    assert_eq!(
        (face.name, face.ascent, face.descent, face.leading),
        ("B", 3, 1, 0)
    );
    assert_eq!(face.kerning(65, 86), -1);
    assert_eq!(face.kerning(65, 87), 0);
    let g = face.glyph(48).unwrap();
    assert_eq!(g, p.face(8).unwrap().glyph(48).unwrap());
    assert_eq!(
        g.record,
        GlyphRecord {
            advance: 3,
            data_len: 2,
            width: 2,
            height: 2,
            x_offset: -1,
            y_offset: 3,
            data_offset: PAGE as u32 + 52,
        }
    );
    assert_eq!(g.pixels, [0x8fff, 0x7fff, 0x0fff, 0x0fff]);
    assert_eq!(p.face(2).unwrap().glyph(48).unwrap().pixels, [0xffff; 2]);
    assert!(face.glyph(49).is_err());
    assert!(p.face(11).is_err());
}

#[test]
fn rejects_cross_page_offsets_duplicate_keys_and_bad_streams() {
    let table = HEADER + 2 * FACE + 2;
    for (at, value) in [
        (0, 0),
        (4, 17),
        (8, u32::MAX),
        (0x110, 0),
        (0x114, u32::MAX),
        (HEADER + 0x30, 255),
        (table, 47),
        (PAGE + 12, 8),
        (PAGE + 20, u32::MAX),
    ] {
        let mut b = sample();
        put(&mut b, at, value);
        assert!(Package::parse(b).is_err(), "accepted field at {at:#x}");
    }
    let mut b = sample();
    put(&mut b, PAGE + 16, 48);
    put(&mut b, table + 4, 48);
    assert!(Package::parse(b).is_err());
    let mut b = sample();
    half(&mut b, PAGE + 42, 0xffff);
    assert!(Package::parse(b).is_err());
    let mut b = sample();
    b[PAGE + 52] = 0;
    let p = Package::parse(b).unwrap();
    assert!(p.face(8).unwrap().glyph(48).is_err());
    assert!(Package::parse(sample()[..PAGE + 53].to_vec()).is_err());
}

#[test]
#[ignore = "reads maps/fonts/font_package.bin from H3_ISO"]
fn disc_conduit_18_hud_digits_and_colon() {
    let package = Package::read(crate::tests::image().expect("set H3_ISO")).unwrap();
    let face = package.face(8).unwrap();
    assert_eq!(
        (face.name, face.ascent, face.descent, face.leading),
        ("conduit-18", 19, 6, 0)
    );
    let sums = [
        135473u32, 84947, 103939, 104680, 143041, 102000, 132974, 66825, 143026, 133361, 7742,
    ];
    for (i, unit) in "0123456789:".encode_utf16().enumerate() {
        let g = face.glyph(unit).unwrap();
        assert_eq!(g, package.face(0).unwrap().glyph(unit).unwrap());
        let r = g.record;
        assert_eq!(r.x_offset + r.advance, if i == 10 { 5 } else { 12 });
        assert_eq!((r.height, r.y_offset), (26, 19));
        let coverage: u32 = g
            .pixels
            .iter()
            .enumerate()
            .map(|(at, p)| (at as u32 + 1) * u32::from(p >> 12))
            .sum();
        assert_eq!(coverage, sums[i], "U+{unit:04X}");
    }
}
