//! Raw files are kept while a tag, a manifest or an extent table names them.
use super::*;
use crate::repo::format::encode;
use crate::repo::skeleton::Extent;
use crate::repo::store::Manifest;
use crate::repo::{Body, LooseTag, Node, Origin, RawRes, Region, TagKey, Tree, hex};
use map::FourCC;

/// A temporary folder, removed on drop.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "h2-tags-prune-{name}-{}-{}",
            std::process::id(),
            hostfs::tmp_id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn raw(root: &Path, byte: u8) -> String {
    let h = hex(&[byte; 32]);
    let dir = root.join("raw").join(&h[..2]);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(&h), [byte; 3]).unwrap();
    h
}

fn extents(hash: &str) -> String {
    Extents {
        file: hex(&[0; 32]),
        len: 3,
        extents: vec![Extent { offset: 0, len: 3, hash: hash.to_owned() }],
    }
    .to_text()
}

fn tag_naming(byte: u8) -> Vec<u8> {
    encode(&LooseTag {
        key: TagKey::new(FourCC(*b"bitm"), "halo1\\a\\named"),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![Node { bytes: vec![0; 4], count: 1, size: 4, align: 4, fields: Vec::new() }],
            raws: vec![RawRes { origin: Origin::Local, len: 3, hash: [byte; 32] }],
            losses: Vec::new(),
        }),
    })
}

#[test]
fn keeps_what_tags_manifests_and_extent_tables_name() {
    let t = Temp::new("named");
    let root = t.0.join("tags");
    let images = t.0.join("store/images");
    let by_tag = raw(&root, 1);
    let by_manifest = raw(&root, 2);
    let by_map_extents = raw(&root, 3);
    let by_image = raw(&root, 4);
    let by_stash = raw(&root, 5);
    let orphan = raw(&root, 6);
    std::fs::create_dir_all(root.join("tags/halo1/a")).unwrap();
    std::fs::write(root.join("tags/halo1/a/named.bitm"), tag_naming(1)).unwrap();
    // A half-written temporary beside it is not read.
    std::fs::write(root.join("tags/halo1/a/named.tmp99"), b"partial").unwrap();
    std::fs::create_dir_all(root.join("maps")).unwrap();
    let m = Manifest { map: "m".into(), low_detail: Some(by_manifest.clone()), ..Default::default() };
    std::fs::write(root.join("maps/m.txt"), m.to_text()).unwrap();
    std::fs::write(root.join("maps/m.extents"), extents(&by_map_extents)).unwrap();
    std::fs::create_dir_all(root.join("reextract")).unwrap();
    std::fs::write(root.join("reextract/m.extents"), extents(&by_stash)).unwrap();
    std::fs::create_dir_all(&images).unwrap();
    std::fs::write(images.join("abc.extents"), extents(&by_image)).unwrap();

    let named = named_raws(&root, std::slice::from_ref(&images)).unwrap();
    for h in [&by_tag, &by_manifest, &by_map_extents, &by_image, &by_stash] {
        assert!(named.contains(h), "{h} is named");
    }
    assert!(!named.contains(&orphan));

    // A dry run removes nothing.
    let dry = prune_raws(&root, std::slice::from_ref(&images), Duration::ZERO, true).unwrap();
    assert_eq!(dry.removed, vec![orphan.clone()]);
    assert_eq!(dry.bytes, 3);
    assert!(root.join("raw").join(&orphan[..2]).join(&orphan).exists());

    let done = prune_raws(&root, std::slice::from_ref(&images), Duration::ZERO, false).unwrap();
    assert_eq!(done, dry);
    assert!(!root.join("raw").join(&orphan[..2]).join(&orphan).exists());
    assert!(root.join("raw").join(&by_image[..2]).join(&by_image).exists());

    // Without the images folder, the image's raw file looks orphaned.
    let without = named_raws(&root, &[]).unwrap();
    assert!(!without.contains(&by_image));
}

#[test]
fn a_fresh_raw_file_waits_out_the_grace() {
    let t = Temp::new("grace");
    let root = t.0.join("tags");
    let orphan = raw(&root, 9);
    let kept = prune_raws(&root, &[], Duration::from_secs(3600), false).unwrap();
    assert!(kept.removed.is_empty());
    assert!(root.join("raw").join(&orphan[..2]).join(&orphan).exists());
}

#[test]
fn an_unreadable_namer_stops_the_prune() {
    let t = Temp::new("unreadable");
    let root = t.0.join("tags");
    let orphan = raw(&root, 8);
    std::fs::create_dir_all(root.join("tags")).unwrap();
    std::fs::write(root.join("tags/broken.bitm"), b"not a tag").unwrap();
    assert!(prune_raws(&root, &[], Duration::ZERO, false).is_err());
    std::fs::remove_file(root.join("tags/broken.bitm")).unwrap();
    let images = t.0.join("images");
    std::fs::create_dir_all(&images).unwrap();
    std::fs::write(images.join("x.extents"), b"not a table").unwrap();
    assert!(prune_raws(&root, std::slice::from_ref(&images), Duration::ZERO, false).is_err());
    assert!(root.join("raw").join(&orphan[..2]).join(&orphan).exists());
}

/// A texture pack index (`level_packs::texture_pack`'s layout) naming
/// `hashes`.
fn pack(hashes: &[&str]) -> Vec<u8> {
    let mut b = b"H2TP".to_vec();
    b.extend_from_slice(&PACK_VERSION.to_le_bytes());
    b.extend_from_slice(&0x1234u32.to_le_bytes());
    b.extend_from_slice(&(hashes.len() as u32).to_le_bytes());
    for (i, h) in hashes.iter().enumerate() {
        let mut e = vec![0u8; PACK_HASH_AT];
        e[..8].copy_from_slice(&(i as u64).to_le_bytes());
        e.extend((0..32).map(|k| u8::from_str_radix(&h[2 * k..2 * k + 2], 16).unwrap()));
        b.extend_from_slice(&e);
    }
    b
}

#[test]
fn texture_packs_name_their_pixels_and_the_rest_goes() {
    let t = Temp::new("packs");
    let root = t.0.join("tags");
    let shared = raw(&root, 0x21);
    let own = raw(&root, 0x22);
    let unnamed = raw(&root, 0x23);
    let materials = t.0.join(TEXTURE_PACKS_DIR);
    for (dir, hashes) in [("m-bsp0", vec![shared.as_str(), own.as_str()]), ("m-source-bsp0", vec![shared.as_str()])] {
        std::fs::create_dir_all(materials.join(dir)).unwrap();
        std::fs::write(materials.join(dir).join(PACK_FILE), pack(&hashes)).unwrap();
    }
    // A half-written pack beside them is not read.
    std::fs::write(materials.join("m-bsp0/textures.h2tp.tmp"), b"partial").unwrap();
    let named = named_raws(&root, &[]).unwrap();
    assert!(named.contains(&shared) && named.contains(&own));
    let done = prune_raws(&root, &[], Duration::ZERO, false).unwrap();
    assert_eq!(done.removed, vec![unnamed.clone()]);
    assert!(done.line().starts_with("removed 1 raw file(s) nothing names"));
    for h in [&shared, &own] {
        assert!(root.join("raw").join(&h[..2]).join(h).exists(), "{h} stays");
    }
    // An index that does not read stops the prune.
    let orphan = raw(&root, 0x24);
    std::fs::write(materials.join("m-bsp0").join(PACK_FILE), &pack(&[shared.as_str()])[..20]).unwrap();
    assert!(prune_raws(&root, &[], Duration::ZERO, false).is_err());
    assert!(root.join("raw").join(&orphan[..2]).join(&orphan).exists());
}
