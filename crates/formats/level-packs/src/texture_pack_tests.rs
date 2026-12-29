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

/// A temporary data root, removed on drop.
struct Data(std::path::PathBuf);

impl Data {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("h2tp-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        Self(p)
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The raw files under `data`'s store.
fn raws(data: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for d in std::fs::read_dir(raw_dir(data)).into_iter().flatten().flatten() {
        out.extend(std::fs::read_dir(d.path()).into_iter().flatten().flatten().map(|f| f.path()));
    }
    out.sort();
    out
}

#[test]
fn a_pack_writes_and_reads_back() {
    let p = sample();
    let (b, hashes) = p.index_bytes().unwrap();
    assert_eq!(&b[..4], b"H2TP");
    assert_eq!(b.len(), HEADER_LEN + 2 * ENTRY_LEN);
    let (checksum, entries) = parse_index(&b).unwrap();
    assert_eq!(checksum, p.structure_checksum);
    assert_eq!(entries.iter().map(|e| e.hash).collect::<Vec<_>>(), hashes);
    assert_eq!(p.get(7).unwrap().width, 2);
    assert!(p.get(8).is_none());
    assert_eq!(p.bytes(), 16 + 8 + 8 + 8);

    let data = Data::new("round");
    let path = path_for(&data.0, "guard ian", 0);
    assert!(path.ends_with("materials/guard_ian-bsp0/textures.h2tp"));
    assert_eq!(p.write(&path).unwrap(), Wrote { bytes: 40, new: 40 });
    assert_eq!(fs::read(&path).unwrap(), b, "the pack file is the index alone");
    assert_eq!(Pack::read(&path).unwrap(), p);
    // Each texture's pixels are one raw file named by their hash.
    let first = raw_path(&raw_dir(&data.0), &hashes[0]);
    assert!(first.starts_with(data.0.join("tags/raw")));
    assert_eq!(fs::read(&first).unwrap(), [vec![0x11; 16], vec![0x22; 8], vec![0x33; 8]].concat());
}

#[test]
fn two_packs_sharing_a_texture_store_its_pixels_once() {
    let data = Data::new("shared");
    let a = sample();
    let mut b = sample();
    b.structure_checksum = 0x0bad_cafe;
    b.textures.truncate(1);
    b.textures.push(Texture { key: 9, width: 1, height: 1, format: Format::Rgba8, curve: Curve::Srgb, levels: vec![vec![9; 4]] });
    let (pa, pb) = (path_for(&data.0, "m", 0), path_for(&data.0, "m-source", 3));
    assert_eq!(a.write(&pa).unwrap(), Wrote { bytes: 40, new: 40 });
    // Only the texture the first pack lacks is new.
    assert_eq!(b.write(&pb).unwrap(), Wrote { bytes: 36, new: 4 });
    assert_eq!(raws(&data.0).len(), 3);
    assert_eq!(Pack::read(&pa).unwrap(), a);
    assert_eq!(Pack::read(&pb).unwrap(), b);
    // Writing a pack again stores nothing new, and leaves no temporary.
    assert_eq!(a.write(&pa).unwrap().new, 0);
    assert!(raws(&data.0).iter().all(|p| !p.to_string_lossy().contains(".tmp")));
}

#[test]
fn the_packs_of_a_level_join_with_each_texture_once() {
    let data = Data::new("joined");
    let a = sample();
    let mut b = sample();
    b.structure_checksum = 0x0bad_cafe;
    b.textures.push(Texture { key: 9, width: 1, height: 1, format: Format::Rgba8, curve: Curve::Srgb, levels: vec![vec![9; 4]] });
    a.write(&path_for(&data.0, "m", 0)).unwrap();
    b.write(&path_for(&data.0, "m", 1)).unwrap();
    let all = |structures: &[(u16, u32)]| crate::imported_structure::textures_of_all(&data.0, structures, |path, why| panic!("{}: {why}", path.display()));
    let both = all(&[(0, a.structure_checksum), (1, b.structure_checksum)]).unwrap();
    assert_eq!(both.textures, b.textures);
    // One with no pack of its own leaves what the others have.
    assert_eq!(all(&[(0, a.structure_checksum), (1, 1), (2, 2)]).unwrap(), a);
    assert!(all(&[(0, 1)]).is_none() && all(&[]).is_none());
}

#[test]
fn an_index_reads_individual_textures_through_their_hashes() {
    let data = Data::new("index");
    let pack = sample();
    let path = path_for(&data.0, "m", 1);
    pack.write(&path).unwrap();
    let mut index = Index::open(&path).unwrap();
    assert_eq!(index.structure_checksum(), pack.structure_checksum);
    for key in [7, 8, pack.textures[0].key, 7] {
        assert_eq!(index.read(key).unwrap().as_ref(), pack.get(key));
    }
    // Pixels that are gone, or of the wrong length, fail that texture
    // alone.
    let (_, hashes) = pack.index_bytes().unwrap();
    let raws = raw_dir(&data.0);
    fs::write(raw_path(&raws, &hashes[0]), [0x11; 15]).unwrap();
    assert!(index.read(pack.textures[0].key).is_err());
    assert_eq!(index.read(7).unwrap().as_ref(), pack.get(7));
    fs::remove_file(raw_path(&raws, &hashes[1])).unwrap();
    assert!(index.read(7).is_err());
    assert!(Pack::read(&path).is_err());
}

#[test]
fn a_bad_pack_is_refused_by_name() {
    let (b, _) = sample().index_bytes().unwrap();
    assert!(matches!(parse_index(b"H2LM\x01\0\0\0"), Err(PackError::BadMagic)));
    let mut v = b.clone();
    v[4] = 9;
    assert!(matches!(parse_index(&v), Err(PackError::Version(9))));
    assert!(matches!(parse_index(&b[..b.len() - 1]), Err(PackError::Invalid(_))));
    let mut extra = b.clone();
    extra.push(0);
    assert!(matches!(parse_index(&extra), Err(PackError::Invalid(_))));
    let mut format = b.clone();
    format[HEADER_LEN + 16] = 99;
    assert!(matches!(parse_index(&format), Err(PackError::Invalid(_))));
    // A level of the wrong length is refused on write.
    let mut p = sample();
    p.textures[0].levels[1].pop();
    assert!(p.index_bytes().is_err());
    assert!(p.check().is_err());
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

/// `p` in the layout of version 1: the pixels in the file.
fn inline(p: &Pack) -> Vec<u8> {
    let mut b = MAGIC.to_vec();
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&p.structure_checksum.to_le_bytes());
    b.extend_from_slice(&(p.textures.len() as u32).to_le_bytes());
    for t in &p.textures {
        b.extend_from_slice(&t.key.to_le_bytes());
        b.extend_from_slice(&t.width.to_le_bytes());
        b.extend_from_slice(&t.height.to_le_bytes());
        b.extend_from_slice(&[t.format as u8, t.curve as u8, t.levels.len() as u8, 0]);
        for l in &t.levels {
            b.extend_from_slice(&(l.len() as u32).to_le_bytes());
            b.extend_from_slice(l);
        }
    }
    b
}

#[test]
fn a_version_1_pack_upgrades_in_place_to_an_index() {
    let data = Data::new("upgrade");
    let p = sample();
    let path = path_for(&data.0, "m", 0);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, inline(&p)).unwrap();
    assert_eq!(upgrade(&path).unwrap(), Some(Wrote { bytes: 40, new: 40 }));
    assert_eq!(Pack::read(&path).unwrap(), p);
    assert_eq!(fs::read(&path).unwrap().len(), HEADER_LEN + 2 * ENTRY_LEN);
    assert_eq!(upgrade(&path).unwrap(), None, "a current pack stays as it is");
    // A damaged one is refused and left alone.
    let bad = path_for(&data.0, "m", 1);
    fs::create_dir_all(bad.parent().unwrap()).unwrap();
    let mut short = inline(&p);
    short.pop();
    fs::write(&bad, &short).unwrap();
    assert!(upgrade(&bad).is_err());
    assert!(Index::open(&bad).is_err());
    assert_eq!(fs::read(&bad).unwrap(), short);
}

/// A reader opening a version 1 pack upgrades it first: a store whose maps
/// the start skips (stamped current) still reads its old packs.
#[test]
fn a_reader_upgrades_a_version_1_pack_on_open() {
    let data = Data::new("reader-upgrade");
    let p = sample();
    let (a, b) = (path_for(&data.0, "m", 0), path_for(&data.0, "m", 1));
    for path in [&a, &b] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, inline(&p)).unwrap();
    }
    let mut index = Index::open(&a).unwrap();
    assert_eq!(index.structure_checksum(), p.structure_checksum);
    assert_eq!(index.read(7).unwrap().as_ref(), p.get(7));
    assert_eq!(fs::read(&a).unwrap().len(), HEADER_LEN + 2 * ENTRY_LEN, "rewritten as an index");
    assert_eq!(Pack::read(&b).unwrap(), p);
    assert_eq!(upgrade(&b).unwrap(), None);
    // No temporary is left beside either.
    let dir = fs::read_dir(a.parent().unwrap()).unwrap().flatten().map(|e| e.file_name()).collect::<Vec<_>>();
    assert_eq!(dir, [std::ffi::OsString::from(FILE)]);
}
