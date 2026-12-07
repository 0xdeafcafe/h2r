//! Bitmaps into the tag store (docs/games/h1/asset-store.md, "Assets into
//! the store").

use h1_map::Tag;
use h1_store::Refs;

use crate::bitmaps::convert::convert_bitmap;
use crate::store::{Ctx, Result, Stored};

/// Converts the `bitm` `tag` and puts it as `halo1\<path>.bitm`. Pixels
/// come through the map's resource reads, so a Custom Edition bitmap's are
/// read from `bitmaps.map`.
pub fn to_store(ctx: &mut Ctx<'_>, tag: &Tag) -> Result<Stored> {
    let key = ctx.key(tag, b"bitm")?;
    let (_, converted, _) = convert_bitmap(ctx.map, tag).map_err(|e| ctx.fail(tag, e))?;
    ctx.put_converted(tag, key, &converted, &Refs::new(), None)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use h1_map::bitmap::{Bitmap, Sequence};
    use h1_store::{Built, LevelKind, Outcome, Source, SourceKind, Store, key};
    use map::{FourCC, Map};
    use tags::repo::TagSource;
    use tag_repo_build::{BuildOptions, to_tag_set};

    use crate::bitmaps::convert::convert_with;
    use crate::bitmaps::tests::{DXT, SWZ, image};
    use crate::models::SELF_ID;
    use crate::store::CONVERTER;

    /// A converted bitmap put in the store, taken back out and built into
    /// a map, is the bitmap the converter made: the pixels as they were
    /// and the runtime ID the tag's own datum.
    #[test]
    fn a_stored_bitmap_builds_into_the_bitmap_it_was_converted_to() {
        let cube = image(14, 2, [8, 8, 1], 1, DXT);
        let flat = image(11, 0, [4, 2, 1], 2, SWZ);
        let bm = Bitmap {
            kind: 3,
            encoding: 2,
            usage: 1,
            flags: 4,
            detail_fade: 0.25,
            sharpen: 0.5,
            bump_height: 2.0,
            sprite_budget: [1, 4],
            color_plate: [64, 32],
            blur: 1.5,
            alpha_bias: -0.5,
            mipmap_count: 3,
            sprite_usage: 1,
            sprite_spacing: 2,
            sequences: vec![Sequence {
                name: "smoke".into(),
                first_image: 0,
                image_count: 2,
                sprites: Vec::new(),
            }],
            images: vec![cube, flat],
        };
        let data: Vec<Vec<u8>> = bm
            .images
            .iter()
            .enumerate()
            .map(|(i, img)| {
                (0..img.pixel_size)
                    .map(|b| (b as u8).wrapping_mul(31).wrapping_add(i as u8))
                    .collect()
            })
            .collect();
        let (c, _) = convert_with(&bm, |i| Ok(data[i].clone())).unwrap();
        let k = key::key(FourCC(*b"bitm"), "invented\\smoke").unwrap();
        let built = Built::new(
            k.clone(),
            &c.root,
            &c.raw,
            Some(SELF_ID),
            &h1_store::Refs::new(),
            None,
        )
        .unwrap();
        // Its own datum is itself; nothing else is named.
        assert_eq!(built.tag.references(), std::slice::from_ref(&k));
        assert!(built.templates.is_empty());

        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let src = Source {
            kind: SourceKind::Disc,
            stem: "invented".into(),
            level: LevelKind::Multiplayer,
            file: None,
        };
        assert_eq!(store.put_built(&src, CONVERTER, &built).unwrap(), Outcome::New);
        let tag = TagSource::read(store.repo(), &k).unwrap().unwrap();
        let opts = BuildOptions {
            cache_type: map::CacheType::Multiplayer,
            name: "invented".into(),
            scenario: k.clone(),
            globals: k.clone(),
            strings: Vec::new(),
            header_template: None,
            low_detail: None,
            index_word_14: 0,
        };
        let (mut set, report) = to_tag_set(store.repo(), &[tag], &opts).unwrap();
        // The set has no scenario or globals of its own.
        set.scenario = map::TagId::NULL;
        set.globals = map::TagId::NULL;
        assert!(report.dangling.is_empty(), "{:?}", report.dangling);
        let (bytes, _) = set.build().unwrap();
        let mut m = Map::from_reader(Cursor::new(bytes.clone())).unwrap();
        let id = m
            .tags()
            .iter()
            .find(|t| t.group == FourCC(*b"bitm"))
            .unwrap()
            .id;
        let d = tags::DecodedTag::read(&mut m, id).unwrap();
        let tags::TagData::Bitmap(b) = d.data else {
            panic!("not a bitmap")
        };
        for (i, img) in b.images.iter().enumerate() {
            assert_eq!(img.wire.runtime_id, id.0);
            let lod = img.lods[0].unwrap();
            let at = lod.pointer.offset as usize;
            assert_eq!(&bytes[at..at + lod.size as usize], &data[i][..], "image {i}");
        }
    }

    /// Two converted bitmaps with equal sequence and sprite blocks (as
    /// every single-image Halo 1 bitmap has), stored and built into one
    /// map, each decode through `tags::DecodedTag`: as in a retail map,
    /// every block of a bitmap lies inside its own tag, so equal blocks are
    /// not shared between the two (`tag_repo_build::build::OWN_BLOCKS`).
    #[test]
    fn bitmaps_with_equal_sequences_each_decode_from_the_built_map() {
        use h1_map::bitmap::Sprite;

        let bitmap = || Bitmap {
            kind: 0,
            encoding: 0,
            usage: 0,
            flags: 0,
            detail_fade: 0.0,
            sharpen: 0.0,
            bump_height: 0.0,
            sprite_budget: [0, 0],
            color_plate: [8, 8],
            blur: 0.0,
            alpha_bias: 0.0,
            mipmap_count: 0,
            sprite_usage: 0,
            sprite_spacing: 0,
            sequences: vec![Sequence {
                name: String::new(),
                first_image: 0,
                image_count: 1,
                sprites: vec![Sprite {
                    image: 0,
                    bounds: [0.0, 1.0, 0.0, 1.0],
                    registration: [0.5, 0.5],
                }],
            }],
            images: vec![image(14, 0, [8, 8, 1], 1, DXT)],
        };
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let src = Source {
            kind: SourceKind::Disc,
            stem: "invented".into(),
            level: LevelKind::Multiplayer,
            file: None,
        };
        let mut keys = Vec::new();
        let mut loose = Vec::new();
        for (n, name) in ["invented\\rock", "invented\\cliff"].into_iter().enumerate() {
            let bm = bitmap();
            let px: Vec<u8> = (0..bm.images[0].pixel_size)
                .map(|b| (b as u8).wrapping_mul(7).wrapping_add(n as u8))
                .collect();
            let (c, _) = convert_with(&bm, |_| Ok(px.clone())).unwrap();
            let k = key::key(FourCC(*b"bitm"), name).unwrap();
            let built =
                Built::new(k.clone(), &c.root, &c.raw, Some(SELF_ID), &h1_store::Refs::new(), None)
                    .unwrap();
            assert_eq!(store.put_built(&src, CONVERTER, &built).unwrap(), Outcome::New);
            loose.push(TagSource::read(store.repo(), &k).unwrap().unwrap());
            keys.push(k);
        }
        let opts = BuildOptions {
            cache_type: map::CacheType::Multiplayer,
            name: "invented".into(),
            scenario: keys[0].clone(),
            globals: keys[0].clone(),
            strings: Vec::new(),
            header_template: None,
            low_detail: None,
            index_word_14: 0,
        };
        let (mut set, _) = to_tag_set(store.repo(), &loose, &opts).unwrap();
        set.scenario = map::TagId::NULL;
        set.globals = map::TagId::NULL;
        let (bytes, _) = set.build().unwrap();
        let mut m = Map::from_reader(Cursor::new(bytes)).unwrap();
        let ids: Vec<_> = m
            .tags()
            .iter()
            .filter(|t| t.group == FourCC(*b"bitm"))
            .map(|t| t.id)
            .collect();
        assert_eq!(ids.len(), 2);
        let mut sequences = Vec::new();
        for id in ids {
            let d = tags::DecodedTag::read(&mut m, id)
                .unwrap_or_else(|e| panic!("bitmap {id:?} does not decode: {e}"));
            let tags::TagData::Bitmap(b) = d.data else {
                panic!("not a bitmap")
            };
            assert_eq!(b.images.len(), 1);
            assert_eq!(b.sequences.len(), 1);
            assert_eq!(b.sequences[0].sprites.len(), 1);
            sequences.push(b.header.sequences.address);
        }
        // Equal blocks, two places.
        assert_ne!(sequences[0], sequences[1]);
    }
}
