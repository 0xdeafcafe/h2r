use std::io::Cursor;

use map::CacheType;
use map::build::{Block, RawRef, TagPayload, TagSet};

use super::*;

#[test]
fn classification_respects_usage_and_cache_before_names() {
    use PixelFormat as F;
    for (name, usage, cache, format, want) in [
        ("tree", 4, 1, F::Dxt1, Kind::Skip),
        ("panel", 1, 3, F::Argb8888, Kind::Skip),
        ("shadow\\leaf", 0, 0, F::Dxt1, Kind::Skip),
        ("colour_lut", 1, 1, F::Argb8888, Kind::Skip),
        ("metal", 1, 1, F::P8Bump, Kind::Normal),
        ("metal", 1, 5, F::Dxt5, Kind::Normal),
        ("metal", 9, 0, F::Dxt5, Kind::Normal),
        ("metal_multi", 1, 1, F::Dxt1, Kind::Mask),
        ("levels\\multi\\vault\\stone", 1, 1, F::Dxt5, Kind::Colour),
        ("leaf", 1, 1, F::Dxt1, Kind::Cutout),
        ("leaf", 0, 1, F::Dxt5, Kind::Cutout),
        ("counter", 0, 15, F::A8, Kind::Hud),
        ("ui\\font\\numbers", 0, 16, F::A8, Kind::Font),
        ("backdrop", 0, 16, F::Dxt5, Kind::Menu),
    ] {
        assert_eq!(classify(name, 0, usage, cache, format), want, "{name}");
    }
}

#[test]
fn diffuse_sample_refuses_defaults_additive_maps_cubes_and_bumps() {
    let bitmap = |bump| {
        let mut map = Map::from_reader(Cursor::new(invented(bump))).unwrap();
        let id = map.tags().iter().find(|t| t.group == FourCC(*b"bitm")).unwrap().id;
        let TagData::Bitmap(bitmap) = DecodedTag::read(&mut map, id).unwrap().data else {
            panic!("missing synthetic bitmap");
        };
        bitmap
    };
    let mut diffuse = bitmap(false);
    assert!(diffuse_sample("objects\\launcher_metal", &diffuse));
    for path in ["DEFAULT_MATERIAL", "default_additive_cube_map", "lamp_additive", "metal_bump"] {
        assert!(!diffuse_sample(path, &diffuse), "{path}");
    }
    assert!(!diffuse_sample("plain", &bitmap(true)));
    diffuse.header.usage.0 = 2;
    assert!(!diffuse_sample("plain", &diffuse));
    diffuse.header.usage.0 = 1;
    diffuse.images[0].kind = TextureKind::Cube;
    assert!(!diffuse_sample("plain", &diffuse));
}

#[test]
fn sprites_share_an_edge_without_a_pixel_in_common() {
    assert_eq!(rect([0.0, 0.33333, 0.0, 1.0], 24, 4), Some([0, 0, 8, 4]));
    assert_eq!(rect([0.33333, 1.0, 0.0, 1.0], 24, 4), Some([8, 0, 16, 4]));
    assert!(rect([0.5, 0.5, 0.0, 1.0], 24, 4).is_none());
    assert!(rect([0.5, 1.0, -0.5, 1.0], 24, 4).is_none());
    assert!(rect([0.0, f32::NAN, 0.0, 1.0], 24, 4).is_none());
}

#[test]
fn direction_lanes_and_coverage_round_trip() {
    use Normal::*;
    for (format, original) in [
        (Rgb, [128, 128, 255, 0]),
        (Rg, [128, 128, 255, 17]),
        (Gb, [255, 128, 128, 42]),
        (Blue255, [128, 128, 255, 42]),
        (A8L8, [128, 128, 128, 128]),
        (V8U8, [0, 0, 0, 0]),
        (G8B8, [0, 0, 0, 0]),
    ] {
        let mut p = original;
        format.unpack(&mut p);
        assert_eq!(p[..3], [128, 128, 255]);
        format.pack(&mut p);
        assert_eq!(p, original);
    }
    let mut px = [20, 240, 240, 20];
    G8B8.unpack(&mut px);
    assert_eq!([px[0], px[1], px[3]], [112, 148, 255]);
    G8B8.pack(&mut px);
    assert_eq!(px, [20, 240, 240, 20]);
}

// Two images. One uses its own raw region, the other points into a sibling.
// Both are 4x4 swizzled. A constant fill avoids repeating the swizzle codec.
fn invented(bump: bool) -> Vec<u8> {
    let mut set = TagSet::new(CacheType::Multiplayer, "test", "invented\\test");
    for group in [b"matg", b"scnr", b"bitm"] {
        set.add_group(FourCC(*group), None, None);
    }
    set.globals = set
        .add_tag(
            FourCC(*b"matg"),
            "globals",
            TagPayload::Built(Block::zeroed(0x284)),
        )
        .unwrap();
    set.scenario = set
        .add_tag(
            FourCC(*b"scnr"),
            "scenario",
            TagPayload::Built(Block::zeroed(0x3e0)),
        )
        .unwrap();
    let local = set.add_raw(vec![7; 128], 0x200);
    let mut images = Block::zeroed(0x74 * 2);
    for offset in [0, 0x74] {
        let raw = if offset == 0 {
            RawRef::Local(local)
        } else {
            RawRef::External {
                file: ResourceFile::Shared,
                offset: 0x200,
            }
        };
        images
            .put_u32(offset, FourCC(*b"bitm").as_u32())
            .put_u16(offset + 4, 4)
            .put_u16(offset + 6, 4)
            .put_u16(offset + 8, 1)
            .put_u16(offset + 12, if bump { 17 } else { 11 })
            .put_u16(offset + 14, if bump { 13 } else { 9 })
            .put_u32(offset + 0x34, 128)
            .raw((offset + 0x1c) as u32, raw);
    }
    let mut header = Block::zeroed(0x4c);
    header
        .put_u16(4, 1)
        .block(0x3c, 0, Block::zeroed(0))
        .block(0x44, 2, images);
    set.add_tag(
        FourCC(*b"bitm"),
        "invented\\marker",
        TagPayload::Built(header),
    )
    .unwrap();
    set.build().unwrap().0
}

#[test]
fn estimates_are_lazy_and_frames_follow_their_own_resource_selector() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Test.map");
    std::fs::write(&path, invented(false)).unwrap();
    let mut count = 0;
    scan(&path, |_, _| {
        count += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(count, 2);
    // The second image can only decode once the sibling appears.
    std::fs::write(dir.path().join("shared.map"), vec![9; 0x280]).unwrap();
    let mut frames = Vec::new();
    scan(&path, |s, read| {
        assert_eq!(s.map, "test");
        assert_eq!(s.tag, "invented\\marker");
        assert!(s.wrap);
        frames.push((s.image, read()?));
        Ok(())
    })
    .unwrap();
    assert_eq!(frames, [(0, vec![vec![7; 64]]), (1, vec![vec![9; 64]])]);
}

#[test]
fn bump_indices_expand_through_the_local_palette_including_alpha() {
    let bytes = invented(true);
    let mut map = Map::from_reader(Cursor::new(&bytes)).unwrap();
    let mut raw = ResourceFiles::new();
    raw.set_bytes(ResourceFile::Local, bytes.clone().into());
    let mut seen = 0;
    walk(
        &mut map,
        "test",
        &mut raw,
        &mut || {
            let mut palette = [0; 256];
            palette[7] = 0x1280_7fff;
            Ok(palette)
        },
        &mut |s, read| {
            if s.image == 0 {
                assert_eq!(s.kind, Kind::Normal);
                assert_eq!(read()?[0], [128, 127, 255, 18].repeat(16));
                seen += 1;
            }
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(seen, 1);
}

#[test]
fn atlas_frames_stay_with_their_image_and_repeated_frames_share_one_rect() {
    use tags::records::{BitmapSequence, BitmapSprite};
    use tags::wire::BinaryRecord;
    let mut map = Map::from_reader(Cursor::new(invented(false))).unwrap();
    let id = map
        .tags()
        .iter()
        .find(|t| t.group == FourCC(*b"bitm"))
        .unwrap()
        .id;
    let TagData::Bitmap(mut bitmap) = DecodedTag::read(&mut map, id).unwrap().data else {
        panic!("missing synthetic bitmap");
    };
    let sprite = |image_index, bounds| {
        let mut sprite = BitmapSprite::decode(&[0; 0x20]).unwrap();
        sprite.image_index = image_index;
        sprite.bounds = bounds;
        sprite
    };
    bitmap.header.kind.0 = 3;
    let first = sprite(0, [0.0, 0.5, 0.0, 1.0]);
    bitmap.sequences.push(tags::Sequence {
        wire: BitmapSequence::decode(&[0; 0x3c]).unwrap(),
        sprites: vec![first.clone(), first, sprite(1, [0.5, 1.0, 0.0, 1.0])],
    });
    let image = |index, light| {
        describe(
            "test",
            "sheet",
            &bitmap,
            index,
            &bitmap.images[index],
            light,
        )
    };
    assert_eq!(image(0, false).sprites, [[0, 0, 2, 4]]);
    assert_eq!(image(1, false).sprites, [[2, 0, 2, 4]]);
    assert_eq!(image(0, false).kind, Kind::Cutout);
    assert!(!image(0, false).wrap);
    assert_eq!(image(0, true).kind, Kind::Skip);
}

#[test]
fn an_interrupted_build_reuses_completed_frames_and_never_switches_a_partial_index() -> Result<()> {
    use crate::{Inference, ModelControl, Pack, Settings, run};
    use std::cell::Cell;
    let dir = tempfile::tempdir()?;
    let disc = dir.path().join("test.map");
    let data = dir.path().join("data");
    let sibling = dir.path().join("shared.map");
    std::fs::write(&disc, invented(false))?;
    std::fs::write(&sibling, vec![9; 0x280])?;
    let settings = Settings::default();
    // The default filters run here, so a job that starts the model is a fault.
    let program = || -> Result<std::path::PathBuf> { anyhow::bail!("The model was started") };
    let control = ModelControl::default();
    let inference = Inference { program: &program, control: &control };
    let estimate = run(&disc, &data, &settings, false, &inference, || false, |_| {})?;
    assert_eq!(estimate.all.images, 2);
    assert!(!data.exists());
    let stop = Cell::new(false);
    assert!(
        run(
            &disc,
            &data,
            &settings,
            true,
            &inference,
            || stop.get(),
            |p| stop.set(p.visited == 2)
        )
        .is_err()
    );
    assert!(Pack::preview(&data)?.is_none());
    let done = run(&disc, &data, &settings, true, &inference, || false, |_| {})?;
    assert_eq!((done.written, done.reused), (1, 1));
    let pack = Pack::preview(&data)?.unwrap();
    let old = pack.lookup("test", "invented/marker", 1)?.unwrap();
    assert_eq!(old.width, 8);
    std::fs::write(sibling, vec![160; 0x280])?;
    let changed = run(&disc, &data, &settings, true, &inference, || false, |_| {})?;
    assert_eq!((changed.written, changed.reused), (1, 1));
    let new = Pack::preview(&data)?
        .unwrap()
        .lookup("test", "invented/marker", 1)?
        .unwrap();
    assert_ne!(old.rgba(0, 0)?, new.rgba(0, 0)?);
    Ok(())
}
