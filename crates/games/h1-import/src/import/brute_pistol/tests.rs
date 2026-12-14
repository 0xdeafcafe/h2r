use super::*;
use std::path::PathBuf;
use tags::repo::TagFormat;

#[test]
fn private_finish_includes_the_card_but_not_the_gauge_or_rig() {
    let src = original(WEAP, "plasma pistol");
    assert_eq!(
        destination(&src).unwrap().path,
        r"halo1\weapons\brute plasma pistol\brute plasma pistol"
    );
    for leaf in [
        r"bitmaps\plasma pistol",
        r"bitmaps\plasma pistol_card",
        r"bitmaps\plasma pistol_card\reflection_plasma pistol_card multipurpose",
        r"bitmaps\plasma pistol_reflection_plasma pistol multipurpose",
    ] {
        assert_eq!(
            destination(&original(BITM, leaf)).unwrap().path,
            format!("{BRUTE}{leaf}")
        );
    }
    for shared in [
        original(FourCC(*b"coll"), "plasma pistol"),
        original(FourCC(*b"jmad"), r"fp\fp"),
        original(FourCC(*b"shad"), r"shaders\pp gauge"),
        original(BITM, r"bitmaps\pp display"),
        original(BITM, r"bitmaps\plasma pistol multipurpose"),
        original(FourCC(*b"proj"), "bolt"),
        TagKey::new(BITM, r"halo1\weapons\plasma rifle\bitmaps\plasma pistol"),
    ] {
        assert_eq!(destination(&shared), None);
    }
}

const BLUE: u16 = (3 << 11) | (8 << 5) | 10;
const GREY: u16 = (6 << 11) | (12 << 5) | 6;

fn block(a: u16, b: u16) -> [u8; 8] {
    let mut bytes = [0b11_10_01_00; 8];
    bytes[..2].copy_from_slice(&a.to_le_bytes());
    bytes[2..4].copy_from_slice(&b.to_le_bytes());
    bytes
}

#[test]
fn dxt1_preserves_opaque_and_cutout_coverage_when_endpoint_order_changes() {
    let red = crimson(BLUE);
    assert!(red > GREY && GREY > BLUE);
    assert!(red >> 11 > (red & 31) * 2);
    assert_eq!(crimson(GREY), GREY);
    let mut cutout = block(BLUE, GREY);
    let mut opaque = block(GREY, BLUE);
    finish(PixelFormat::Dxt1, &mut cutout).unwrap();
    finish(PixelFormat::Dxt1, &mut opaque).unwrap();
    assert_eq!(&cutout[..4], &block(GREY, red)[..4]);
    assert_eq!(&cutout[4..], &[0b11_10_00_01; 4]);
    assert_eq!(&opaque[..4], &block(red, GREY)[..4]);
    assert_eq!(&opaque[4..], &[0b10_11_00_01; 4]);
    let mut flat = block(red, BLUE);
    finish(PixelFormat::Dxt1, &mut flat).unwrap();
    assert_eq!(flat[4..], [0; 4], "equal endpoints must not reveal a hole");
}

#[test]
fn reflection_alpha_and_mip_selectors_survive_the_finish() {
    for format in [PixelFormat::Dxt3, PixelFormat::Dxt5] {
        let mut bytes = [0x6a; 32];
        for mip in bytes.chunks_exact_mut(16) {
            mip[8..].copy_from_slice(&block(BLUE, GREY));
        }
        finish(format, &mut bytes).unwrap();
        for mip in bytes.chunks_exact(16) {
            assert_eq!(mip[..8], [0x6a; 8]);
            assert_eq!(mip[8..], block(crimson(BLUE), GREY));
        }
        assert!(finish(format, &mut bytes[..31]).is_err());
    }
}

#[test]
#[ignore = "reads a CE import from H2_DATA, optionally installs in a clone at H1_CAST_OUTPUT"]
fn disc_brute_finish_keeps_the_ce_pistol() -> Result<()> {
    let output = std::env::var_os("H1_CAST_OUTPUT")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let data = output
        .clone()
        .or_else(|| std::env::var_os("H2_DATA").map(PathBuf::from))
        .context("set H2_DATA to a CE import")?;
    let mut store = Store::open(content::store::tags_root(&data))?;
    let copies = pistol_copies(&store);
    let mut repo = View::new(store.repo(), &copies);
    let built = build(&mut repo)?;
    let mut models = BTreeSet::new();
    let mut shell = false;
    let mut card = false;
    for b in &built {
        let k = &b.tag.key;
        let leaf = k.path.strip_prefix(BRUTE).unwrap();
        let old = original(
            k.group,
            if leaf == "brute plasma pistol" {
                "plasma pistol"
            } else {
                leaf
            },
        );
        let base = repo.read(&old)?.unwrap();
        let mut expected = base.tree().unwrap().clone();
        for (_, v) in expected.nodes.iter_mut().flat_map(|n| &mut n.fields) {
            if let Value::Ref(link) = v
                && let Some(new) = destination(link)
            {
                assert!(
                    built.iter().any(|item| item.tag.key == new),
                    "missing {new}"
                );
                *link = new;
            }
        }
        if k.group == BITM {
            shell |= leaf == r"bitmaps\plasma pistol";
            card |= leaf.starts_with(r"bitmaps\plasma pistol_card");
            let old_pixels = repo.raw(&expected.raws[0])?;
            assert_ne!(old_pixels, b.raws[0]);
            assert_eq!(old_pixels.len(), b.raws[0].len());
            expected.raws[0].hash = sha256(&b.raws[0]);
        } else if k.group == MODE {
            models.insert(old.path);
            assert!(
                b.tag
                    .references()
                    .iter()
                    .any(|s| s.group == FourCC(*b"shad") && s.path.starts_with(BRUTE))
            );
        }
        assert_eq!(
            &expected,
            b.tag.tree().unwrap(),
            "{k} changed beyond visual references"
        );
    }
    assert!(shell && card);
    assert_eq!(models.len(), 2);
    let weapon = &built.last().unwrap().tag;
    assert_eq!(weapon.key.group, WEAP);
    assert_eq!(weapon.format(), TagFormat::Halo1);
    if output.is_some() {
        let source = Source {
            kind: SourceKind::Disc,
            stem: "a10".into(),
            level: LevelKind::Campaign,
            file: None,
        };
        let first = install(&mut store, &source)?;
        assert_eq!(first.new + first.reused, built.len());
        store.commit()?;
        assert_eq!(install(&mut store, &source)?.reused, built.len());
        for b in &built {
            assert_eq!(store.repo().read(&b.tag.key)?.as_ref(), Some(&b.tag));
        }
    }
    Ok(())
}
