use super::*;

fn sample() -> Pack {
    Pack {
        structure_checksum: 0x120c_1512,
        textures: vec![
            Texture {
                key: 0xaf63_dc4c_8601_ec8c,
                width: 8,
                height: 4,
                format: Format::Bc1,
                curve: Curve::Gamma2,
                // Level 0: two blocks; level 1 (4x2): one; level 2 (2x1): one.
                levels: vec![vec![0x11; 16], vec![0x22; 8], vec![0x33; 8]],
            },
            Texture { key: 7, width: 2, height: 1, format: Format::Rgba8, curve: Curve::Linear, levels: vec![vec![1, 2, 3, 4, 5, 6, 7, 8]] },
        ],
    }
}

#[test]
fn a_pack_writes_and_reads_back() {
    let p = sample();
    let b = p.to_bytes().unwrap();
    assert_eq!(&b[..4], b"H2TP");
    assert_eq!(Pack::parse(&b).unwrap(), p);
    assert_eq!(p.get(7).unwrap().width, 2);
    assert!(p.get(8).is_none());
    assert_eq!(p.bytes(), 16 + 8 + 8 + 8);

    let dir = std::env::temp_dir().join(format!("h2tp-test-{}", std::process::id()));
    let path = path_for(&dir, "guard ian", 0);
    assert!(path.ends_with("materials/guard_ian-bsp0/textures.h2tp"));
    p.write(&path).unwrap();
    assert_eq!(Pack::read(&path).unwrap(), p);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_index_reads_individual_textures_and_checks_their_mip_sizes() {
    let pack = sample();
    let mut bytes = pack.to_bytes().unwrap();
    let mut index = Index::new(io::Cursor::new(&bytes)).unwrap();
    for key in [7, 8, pack.textures[0].key, 7] {
        assert_eq!(index.read(key).unwrap().as_ref(), pack.get(key));
    }
    assert!(Index::new(io::Cursor::new(&bytes[..bytes.len() - 1])).is_err());
    // Indexing skips the mip data. Damage to a mip length is local to
    // that image and cannot redirect reads into another texture.
    bytes[16 + 20] ^= 1;
    let mut index = Index::new(io::Cursor::new(&bytes)).unwrap();
    assert!(index.read(pack.textures[0].key).is_err());
    assert_eq!(index.read(7).unwrap().as_ref(), pack.get(7));
}

#[test]
fn a_bad_pack_is_refused_by_name() {
    let b = sample().to_bytes().unwrap();
    assert!(matches!(Pack::parse(b"H2LM\x01\0\0\0"), Err(PackError::BadMagic)));
    let mut v = b.clone();
    v[4] = 9;
    assert!(matches!(Pack::parse(&v), Err(PackError::Version(9))));
    assert!(matches!(Pack::parse(&b[..b.len() - 1]), Err(PackError::Invalid(_))));
    let mut extra = b.clone();
    extra.push(0);
    assert!(matches!(Pack::parse(&extra), Err(PackError::Invalid(_))));
    // A level of the wrong length is refused on write and on read.
    let mut p = sample();
    p.textures[0].levels[1].pop();
    assert!(p.to_bytes().is_err());
}

#[test]
fn blocks_decode_as_bc_defines_them() {
    // BC1: c0 white, c1 black, four-colour mode; texel k picks index k % 4.
    let mut b1 = vec![0xff, 0xff, 0x00, 0x00];
    b1.extend_from_slice(&0xe4e4_e4e4u32.to_le_bytes());
    let px = decode(Format::Bc1, 4, 4, &b1);
    assert_eq!(&px[..16], &[255, 255, 255, 255, 0, 0, 0, 255, 170, 170, 170, 255, 85, 85, 85, 255]);
    // BC1 three-colour mode: index 3 is transparent black.
    let mut punch = vec![0x00, 0x00, 0xff, 0xff];
    punch.extend_from_slice(&0xffff_ffffu32.to_le_bytes());
    assert_eq!(&decode(Format::Bc1, 4, 4, &punch)[..4], &[0, 0, 0, 0]);
    // BC5: x from the first BC4 block, y from the second; z left 0.
    let mut b5 = vec![200, 100, 0, 0, 0, 0, 0, 0];
    b5.extend_from_slice(&[40, 20, 0x49, 0x92, 0x24, 0x49, 0x92, 0x24]);
    let px = decode(Format::Bc5, 4, 4, &b5);
    assert_eq!(&px[..4], &[200, 20, 0, 255], "index 0 of x, index 1 of y");
    // BC3: alpha from its BC4 half, colour four-colour always.
    let mut b3 = vec![255, 0, 0, 0, 0, 0, 0, 0];
    b3.extend_from_slice(&b1);
    assert_eq!(&decode(Format::Bc3, 4, 4, &b3)[..4], &[255, 255, 255, 255]);
    // A level smaller than its block keeps only its texels.
    assert_eq!(decode(Format::Bc1, 2, 1, &b1).len(), 8);
}
