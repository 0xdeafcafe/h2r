use super::*;
use crate::wire::BinaryRecord;

fn image(w: u16, h: u16, depth: u8, kind: TextureKind, format: PixelFormat, mips: u16, flags: u16, pixels: Vec<u8>) -> Image {
    Image { width: w, height: h, depth, kind, format, mip_count: mips, flags, pixels }
}

/// A one-texel swizzled Xbox 2D image (one texel reads the same in any order).
fn texel_image(format: PixelFormat, pixels: Vec<u8>) -> Image {
    image(1, 1, 1, TextureKind::D2, format, 0, FLAG_SWIZZLED | 1, pixels)
}

#[test]
fn a4r4g4b4_widens_by_repeating_nibbles() {
    let pc = to_pc(&texel_image(PixelFormat::Argb4444, 0xf8c1u16.to_le_bytes().to_vec())).unwrap();
    assert_eq!(pc.format, PixelFormat::Argb8888);
    // B, G, R, A.
    assert_eq!(pc.pixels, [0x11, 0xcc, 0x88, 0xff]);
    assert_eq!(pc.flags, 1 | FLAG_PC);
}

#[test]
fn a1r5g5b5_widens_with_alpha_all_or_nothing() {
    let px = [0xfe01u16, 0x0000].iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut x = texel_image(PixelFormat::Argb1555, px);
    x.width = 2;
    let pc = to_pc(&x).unwrap();
    // r 31 -> ff, g 16 -> 84, b 1 -> 08.
    assert_eq!(pc.pixels, [0x08, 0x84, 0xff, 0xff, 0, 0, 0, 0]);
}

#[test]
fn r5g6b5_widens_opaque() {
    let pc = to_pc(&texel_image(PixelFormat::Rgb565, 0xfc02u16.to_le_bytes().to_vec())).unwrap();
    // r 31 -> ff, g 32 -> 82, b 2 -> 10.
    assert_eq!(pc.pixels, [0x10, 0x82, 0xff, 0xff]);
}

#[test]
fn ay8_becomes_a8y8_with_both_bytes() {
    let pc = to_pc(&texel_image(PixelFormat::Ay8, vec![0x7f])).unwrap();
    assert_eq!(pc.format, PixelFormat::A8Y8);
    assert_eq!(pc.pixels, [0x7f, 0x7f]);
}

#[test]
fn p8_bump_widens_through_the_given_table_only() {
    let mut x = texel_image(PixelFormat::P8Bump, vec![3]);
    x.flags |= FLAG_PALETTIZED;
    assert!(to_pc(&x).is_err());
    let mut table = [0u32; 256];
    table[3] = 0x8040_2010;
    let pc = to_pc_with_bump_palette(&x, &table).unwrap();
    assert_eq!(pc.format, PixelFormat::Argb8888);
    assert_eq!(pc.pixels, [0x10, 0x20, 0x40, 0x80]);
    assert_eq!(pc.flags, 1 | FLAG_PC);
}

#[test]
fn p8_widens_through_the_given_table_only() {
    let mut x = texel_image(PixelFormat::P8, vec![5]);
    x.flags |= FLAG_PALETTIZED;
    let e = to_pc(&x).unwrap_err().to_string();
    assert!(e.contains("P8 has no palette"), "{e}");
    // An invented table: entry 5 half clear, entry 6 opaque.
    let mut table = [0u32; 256];
    table[5] = 0x7f30_2010;
    table[6] = 0xff01_0203;
    let pc = to_pc_with_bump_palette(&x, &table).unwrap();
    assert_eq!(pc.format, PixelFormat::Argb8888);
    assert_eq!(pc.pixels, [0x10, 0x20, 0x30, 0x7f]);
    assert_eq!(pc.flags & (FLAG_PALETTIZED | FLAG_SWIZZLED | FLAG_PC), FLAG_PC);
    x.pixels = vec![6];
    assert_eq!(to_pc_with_bump_palette(&x, &table).unwrap().format, PixelFormat::Xrgb8888);
}

#[test]
fn p8_bump_is_x8r8g8b8_when_every_texel_is_opaque() {
    // An invented table: entry 1 opaque, entry 2 clear.
    let mut table = [0u32; 256];
    table[1] = 0xff80_80ff;
    table[2] = 0x0080_80ff;
    // 2x2 swizzled: any order reads the same when every index is one value.
    let bump = |index: u8| image(2, 2, 1, TextureKind::D2, PixelFormat::P8Bump, 0, FLAG_SWIZZLED | FLAG_PALETTIZED, vec![index; 4]);
    let pc = to_pc_with_bump_palette(&bump(1), &table).unwrap();
    assert_eq!(pc.format, PixelFormat::Xrgb8888);
    assert_eq!(pc.pixels, [0xffu8, 0x80, 0x80, 0xff].repeat(4));
    assert_eq!(pc.flags & (FLAG_PALETTIZED | FLAG_SWIZZLED | FLAG_PC), FLAG_PC);
    // One clear texel keeps the alpha.
    let mut mixed = bump(1);
    mixed.pixels[3] = 2;
    let pc = to_pc_with_bump_palette(&mixed, &table).unwrap();
    assert_eq!(pc.format, PixelFormat::Argb8888);
    assert_eq!(pc.pixels.iter().skip(3).step_by(4).filter(|&&a| a == 0).count(), 1);
}

#[test]
fn dxt_stays_and_keeps_the_stored_levels() {
    // 16x16 DXT1 declaring 5 levels: the Xbox stores 16, 8 and 4.
    let blocks: Vec<u8> = (0..(16 + 4 + 1) * 8).map(|i| i as u8).collect();
    let x = image(16, 16, 1, TextureKind::D2, PixelFormat::Dxt1, 4, 2, blocks.clone());
    let pc = to_pc(&x).unwrap();
    assert_eq!(pc.format, PixelFormat::Dxt1);
    assert_eq!(pc.mip_count, 2);
    assert_eq!(pc.pixels, blocks);
    assert_eq!(pc.flags, 2 | FLAG_PC);
}

#[test]
fn xbox_linear_rows_lose_their_pitch() {
    // 3x2 A4R4G4B4: rows of 6 bytes padded to 64.
    let mut px = vec![0u8; 128];
    for (row, v) in [(0, 0xf000u16), (64, 0x0f00)] {
        for t in 0..3 {
            px[row + t * 2..row + t * 2 + 2].copy_from_slice(&v.to_le_bytes());
        }
    }
    let x = image(3, 2, 1, TextureKind::D2, PixelFormat::Argb4444, 0, FLAG_LINEAR, px);
    let pc = to_pc(&x).unwrap();
    let mut want = Vec::new();
    for _ in 0..3 {
        want.extend([0, 0, 0, 0xff]);
    }
    for _ in 0..3 {
        want.extend([0, 0, 0xff, 0]);
    }
    assert_eq!(pc.pixels, want);
    assert_eq!(pc.flags, FLAG_LINEAR | FLAG_PC);
}

#[test]
fn swizzle_places_texels_in_morton_order() {
    // 4x4 A8 with a level below: swizzled. Texel value = row-major index.
    let pc = image(4, 4, 1, TextureKind::D2, PixelFormat::A8, 1, FLAG_PC, (0..20).collect());
    let x = from_pc(&pc).unwrap();
    assert_eq!(x.flags, FLAG_SWIZZLED);
    // Swizzled index -> row-major index: x0 y0 x1 y1.
    assert_eq!(&x.pixels[..16], [0, 1, 4, 5, 2, 3, 6, 7, 8, 9, 12, 13, 10, 11, 14, 15]);
    assert_eq!(&x.pixels[16..20], [16, 17, 18, 19]);
    assert_eq!(x.pixels.len(), 128);

    // 4x2: x0 y0 x1.
    let pc = image(4, 2, 1, TextureKind::D2, PixelFormat::A8, 1, 0, (0..10).collect());
    let x = from_pc(&pc).unwrap();
    assert_eq!(&x.pixels[..8], [0, 1, 4, 5, 2, 3, 6, 7]);
}

fn round_trip(pc: Image) {
    let x = from_pc(&pc).unwrap();
    assert_eq!(x.flags & FLAG_PC, 0);
    let back = to_pc(&x).unwrap();
    assert_eq!(back.pixels, pc.pixels, "{}x{}x{} {:?}", pc.width, pc.height, pc.depth, pc.kind);
    assert_eq!(back.mip_count, pc.mip_count);
    assert_eq!(back.format, pc.format);
}

fn counting(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 + i / 251) as u8).collect()
}

#[test]
fn swizzle_round_trips_square_and_non_square() {
    for (w, h, mips) in [(8, 8, 3), (16, 4, 4), (4, 16, 4), (32, 2, 5), (1, 8, 3)] {
        let mut pc = image(w, h, 1, TextureKind::D2, PixelFormat::Argb8888, mips, FLAG_PC, Vec::new());
        pc.pixels = counting(pc_lod_len(&pc, 0).unwrap());
        round_trip(pc);
    }
    let mut vol = image(4, 4, 2, TextureKind::D3, PixelFormat::A8Y8, 2, FLAG_PC, Vec::new());
    vol.pixels = counting(pc_lod_len(&vol, 0).unwrap());
    round_trip(vol);
}

#[test]
fn one_level_images_go_linear_with_a_padded_pitch() {
    let pc = image(6, 3, 1, TextureKind::D2, PixelFormat::Argb8888, 0, FLAG_PC, counting(6 * 3 * 4));
    let x = from_pc(&pc).unwrap();
    assert_eq!(x.flags, FLAG_LINEAR);
    assert_eq!(x.pixels.len(), 256);
    assert_eq!(&x.pixels[64..88], &pc.pixels[24..48]);
    assert!(x.pixels[88..128].iter().all(|&b| b == 0));
    round_trip(pc);
}

#[test]
fn not_power_of_two_with_levels_is_refused() {
    let mut pc = image(6, 4, 1, TextureKind::D2, PixelFormat::Argb8888, 1, 0, Vec::new());
    pc.pixels = vec![0; pc_lod_len(&pc, 0).unwrap()];
    assert!(from_pc(&pc).is_err());
}

#[test]
fn cube_faces_and_mips_keep_their_order() {
    // 8x8 A8R8G8B8 cube, 2 levels; texel = [face, level, index, 0].
    let mut px = Vec::new();
    for face in 0..6u8 {
        for (level, n) in [(0u8, 64u8), (1, 16)] {
            for i in 0..n {
                px.extend([face, level, i, 0]);
            }
        }
    }
    let pc = image(8, 8, 1, TextureKind::Cube, PixelFormat::Argb8888, 1, FLAG_PC, px);
    assert_eq!(pc_lod_len(&pc, 0).unwrap(), pc.pixels.len());
    let x = from_pc(&pc).unwrap();
    // Face: 256 + 64 bytes, padded to 384; the last face is not padded,
    // the chain is padded to 128.
    assert_eq!(x.pixels.len(), (384 * 5 + 320usize).next_multiple_of(128));
    for face in 0..6 {
        assert_eq!(x.pixels[384 * face..384 * face + 4], [face as u8, 0, 0, 0]);
        assert_eq!(x.pixels[384 * face + 256..384 * face + 260], [face as u8, 1, 0, 0]);
    }
    round_trip(pc);
}

#[test]
fn dxt_cube_faces_keep_their_order() {
    // 16x16 DXT5 cube, levels 16, 8, 4: 256 + 64 + 16 = 336 bytes a face.
    let face_len = 336;
    let px: Vec<u8> = (0..6 * face_len).map(|i| (i / face_len) as u8).collect();
    let pc = image(16, 16, 1, TextureKind::Cube, PixelFormat::Dxt5, 2, 2 | FLAG_PC, px);
    let x = from_pc(&pc).unwrap();
    assert_eq!(x.pixels.len(), 384 * 5 + 384);
    for face in 0..6 {
        assert!(x.pixels[384 * face..384 * face + face_len].iter().all(|&b| b == face as u8));
    }
    round_trip(pc);
}

#[test]
fn pc_lod_len_counts_from_its_first_level() {
    let pc = image(8, 8, 1, TextureKind::D2, PixelFormat::Argb8888, 3, 0, Vec::new());
    assert_eq!(pc_lod_len(&pc, 0).unwrap(), (64 + 16 + 4 + 1) * 4);
    assert_eq!(pc_lod_len(&pc, 1).unwrap(), (16 + 4 + 1) * 4);
    assert!(pc_lod_len(&pc, 4).is_err());
}

#[test]
fn vista_pack_round_trips() {
    let lod = counting(5000);
    let packed = pack_vista(&lod);
    assert_eq!(packed[..2], [0x78, 0xda]);
    assert_eq!(unpack_vista(&packed).unwrap(), lod);
    assert!(unpack_vista(&[1, 2, 3, 4]).is_err());
}

/// Bytes zlib cannot shrink.
fn noise(n: usize) -> Vec<u8> {
    let mut s = 0x1234_5678u32;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as u8
        })
        .collect()
}

#[test]
fn mcc_pack_round_trips_with_a_raw_chunk() {
    let mut lod = vec![0u8; MCC_CHUNK];
    lod.extend(noise(1000));
    let blob = pack_mcc(&lod);
    assert_eq!(u32::from_le_bytes(blob[..4].try_into().unwrap()), 2);
    let first = i32::from_le_bytes(blob[4..8].try_into().unwrap());
    let second = i32::from_le_bytes(blob[8..12].try_into().unwrap());
    assert!(first > 0);
    assert_eq!(second, -1000);
    assert_eq!(blob.len(), 12 + first as usize + 1000);
    assert_eq!(unpack_mcc(&blob).unwrap(), lod);
}

#[test]
fn mcc_unpack_reads_a_hand_made_blob() {
    let z = pack_vista(&[9; 10]);
    let mut blob = 2u32.to_le_bytes().to_vec();
    blob.extend((-(MCC_CHUNK as i32)).to_le_bytes());
    blob.extend((z.len() as i32).to_le_bytes());
    blob.extend(vec![5u8; MCC_CHUNK]);
    blob.extend(&z);
    let out = unpack_mcc(&blob).unwrap();
    assert_eq!(out.len(), MCC_CHUNK + 10);
    assert!(out[..MCC_CHUNK].iter().all(|&b| b == 5));
    assert!(out[MCC_CHUNK..].iter().all(|&b| b == 9));

    let raw = [1u32.to_le_bytes(), (-3i32).to_le_bytes()].concat();
    assert_eq!(unpack_mcc(&[raw.clone(), vec![1, 2, 3]].concat()).unwrap(), [1, 2, 3]);
    // A trailing byte, a short chunk, a short table.
    assert!(unpack_mcc(&[raw.clone(), vec![1, 2, 3, 4]].concat()).is_err());
    assert!(unpack_mcc(&[raw, vec![1, 2]].concat()).is_err());
    assert!(unpack_mcc(&[2, 0, 0, 0, 1, 0, 0, 0]).is_err());
    // A first chunk short of 0x40000.
    let two = [2u32.to_le_bytes(), (-1i32).to_le_bytes(), (-1i32).to_le_bytes()].concat();
    assert!(unpack_mcc(&[two, vec![1, 2]].concat()).is_err());
    assert_eq!(pack_mcc(&[]), 0u32.to_le_bytes());
    assert_eq!(unpack_mcc(&pack_mcc(&[])).unwrap(), Vec::<u8>::new());
}

/// Every bitmap element of each Vista map's own tags (`H2_PC_MAPS` = a
/// folder of `.map` files): each LOD unpacks to the length its format,
/// size and level count give. LODs kept in a map not in the folder are
/// counted and skipped.
#[test]
#[ignore = "needs the owner's Vista maps"]
fn vista_lods_unpack_to_their_layout_length() {
    let dir = std::path::PathBuf::from(std::env::var_os("H2_PC_MAPS").expect("H2_PC_MAPS names a folder of Vista maps"));
    let mut maps: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "map"))
        .collect();
    maps.sort();
    // Raw-pointer selectors 1..3: the maps a LOD may live in instead.
    let stores: Vec<Option<Vec<u8>>> = ["mainmenu.map", "shared.map", "single_player_shared.map"]
        .iter()
        .map(|name| std::fs::read(dir.join(name)).ok())
        .collect();
    let (mut checked, mut skipped) = (0usize, 0usize);
    for path in &maps {
        let pc = map_pc::PcMap::open(path).unwrap();
        if pc.kind() != map_pc::PcKind::Vista {
            continue;
        }
        for tag in pc.tags() {
            if tag.group != map::FourCC(*b"bitm") {
                continue;
            }
            let Some(root) = pc.tag_bytes(tag).unwrap() else { continue };
            let word = |at: usize| u32::from_le_bytes(root[at..at + 4].try_into().unwrap());
            let (count, address) = (word(0x44), word(0x48));
            if count == 0 {
                continue;
            }
            let elements = pc.memory(address, count * BitmapImage::SIZE as u32).unwrap();
            for (index, e) in elements.as_chunks::<{ BitmapImage::SIZE }>().0.iter().enumerate() {
                let wire = BitmapImage::decode(e).unwrap();
                for lod in 0..3 {
                    let size = wire.lod_sizes[lod] as usize;
                    if size == 0 {
                        continue;
                    }
                    let pointer = wire.lod_pointers[lod];
                    let offset = (pointer & 0x3fff_ffff) as usize;
                    let file = match pointer >> 30 {
                        0 => pc.bytes(),
                        n => match &stores[n as usize - 1] {
                            Some(bytes) => bytes.as_slice(),
                            None => {
                                skipped += 1;
                                continue;
                            }
                        },
                    };
                    let at = format!("{} slot {} image {index} LOD {lod}", path.display(), tag.id.index());
                    let packed = file.get(offset..offset + size).unwrap_or_else(|| panic!("{at}: outside its map"));
                    let pixels = unpack_vista(packed).unwrap_or_else(|e| panic!("{at}: {e}"));
                    let image = Image::from_wire(&wire, pixels);
                    let want = pc_lod_len(&image, lod as u32).unwrap_or_else(|e| panic!("{at}: {e}"));
                    assert_eq!(image.pixels.len(), want, "{at}: {:?} {}x{}", image.format, image.width, image.height);
                    checked += 1;
                }
            }
        }
    }
    eprintln!("{checked} LODs checked, {skipped} in maps not in the folder");
    assert!(checked > 0, "no Vista bitmap LODs found");
}
