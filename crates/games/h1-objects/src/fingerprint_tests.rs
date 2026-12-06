//! Source fingerprints over invented maps: what moves one and what does not.

use h1_map::testing::{Opts, Spec, build_with_extra_tags, put};

use super::*;

const GUN: &str = "weapons\\gun\\gun";
const SHADER: &str = "weapons\\gun\\shaders\\gun";
const PICTURE: &str = "weapons\\gun\\bitmaps\\gun";
const CONVERTERS: &str = "1.1.1";

/// What an invented map holds beside the fixture's tags.
#[derive(Clone)]
struct Make {
    /// An unrelated tag first, so every later tag sits elsewhere.
    pad: bool,
    /// The shader's fill byte.
    shader: u8,
    /// The globals' fill byte; `None` for no globals.
    globals: Option<u8>,
    /// A model at the gun's own path, which the gun does not reference.
    same_path_model: bool,
    /// The shader references a bitmap whose one image's pixels are this
    /// byte; `None` for no bitmap.
    pixels: Option<u8>,
    /// The shader references the fixture's bitmap, which has no data here.
    external_bitmap: bool,
    /// The gun holds the shader's tag ID in a word outside any reference.
    id_word: bool,
    /// A Custom Edition map whose same-path model has one part, its
    /// strip and vertices at this offset in the map's model data.
    region: Option<u32>,
    /// The gun holds this word, a pointer into the next map's range and
    /// raw data in this one.
    raw_word: u32,
}

impl Default for Make {
    fn default() -> Self {
        Self {
            pad: false,
            shader: 7,
            globals: Some(3),
            same_path_model: false,
            pixels: None,
            external_bitmap: false,
            id_word: false,
            region: None,
            raw_word: 0,
        }
    }
}

const BITM_LEN: usize = h1_map::bitmap::HEADER_LEN + h1_map::bitmap::IMAGE_LEN;

fn spec(group: &'static [u8; 4], name: &'static str, data: Vec<u8>) -> Spec {
    Spec {
        group,
        parent: None,
        name,
        data: Some(data),
    }
}

/// Writes a reference to `target` at file offset `at`.
fn reference(file: &mut [u8], at: usize, target: &Tag) {
    put(file, at, target.group.0);
    put(file, at + 4, target.name_address);
    put(file, at + 8, target.name.len() as u32);
    put(file, at + 12, target.id.0);
}

fn make(m: &Make) -> H1Map {
    let mut extra = Vec::new();
    if m.pad {
        extra.push(spec(b"scen", "scenery\\pad\\pad", vec![9; 0x30]));
    }
    if let Some(g) = m.globals {
        extra.push(spec(b"matg", "globals\\globals", vec![g; 0x20]));
    }
    extra.push(spec(b"weap", GUN, vec![0; 0x40]));
    extra.push(spec(b"senv", SHADER, vec![m.shader; 0x40]));
    if m.same_path_model {
        extra.push(spec(b"mod2", GUN, vec![5; if m.region.is_some() { 0x200 } else { 0x20 }]));
    }
    if m.pixels.is_some() {
        extra.push(spec(b"bitm", PICTURE, vec![0; BITM_LEN]));
    }
    // A last tag runs to the end of the tag data; one after the fixture's
    // keeps the shader's bytes its own.
    extra.push(spec(b"scen", "scenery\\tail\\tail", vec![9; 0x30]));
    let opts = Opts {
        ce: m.region.is_some(),
        ..Opts::default()
    };
    let built = build_with_extra_tags(&opts, extra);
    let mut file = built.file.clone();
    let first = H1Map::from_decompressed(file.clone()).unwrap();
    let at = |group: &[u8; 4], name: &str| {
        let t = first.find(Group::new(group), name).unwrap();
        (t.clone(), t.data.clone().unwrap().start)
    };
    let (shader, shader_at) = at(b"senv", SHADER);
    let (_, gun_at) = at(b"weap", GUN);
    reference(&mut file, gun_at + 0x10, &shader);
    if m.id_word {
        put(&mut file, gun_at + 0x30, shader.id.0);
    }
    put(&mut file, gun_at + 0x34, m.raw_word);
    if let Some(region) = m.region {
        let (model, model_at) = at(b"mod2", GUN);
        let base = model.data_address;
        put(&mut file, model_at + 0xd0, 1);
        put(&mut file, model_at + 0xd4, base + 0x100);
        put(&mut file, model_at + 0x100 + 0x24, 1);
        put(&mut file, model_at + 0x100 + 0x28, base + 0x140);
        for f in [0x4c, 0x50, 0x60, 0x64] {
            put(&mut file, model_at + 0x140 + f, region);
        }
    }
    if let Some(px) = m.pixels {
        let (bitmap, bitmap_at) = at(b"bitm", PICTURE);
        reference(&mut file, shader_at + 0x10, &bitmap);
        // One image, its pixels in the first BSP region's bytes.
        let (pixels_at, _) = built.bsps[0];
        file[pixels_at..pixels_at + 0x10].fill(px);
        put(&mut file, bitmap_at + h1_map::bitmap::IMAGES, 1);
        put(
            &mut file,
            bitmap_at + h1_map::bitmap::IMAGES + 4,
            bitmap.data_address + h1_map::bitmap::HEADER_LEN as u32,
        );
        let image = bitmap_at + h1_map::bitmap::HEADER_LEN;
        put(&mut file, image, h1_map::bitmap::BITM.0);
        put(&mut file, image + 4, 0x0004_0004);
        put(&mut file, image + 0x18, pixels_at as u32);
        put(&mut file, image + 0x1c, 0x10);
    }
    if m.external_bitmap {
        let ext = first
            .find(Group::new(b"bitm"), "levels\\test\\tiny\\bitmaps\\floor")
            .unwrap()
            .clone();
        reference(&mut file, shader_at + 0x20, &ext);
    }
    H1Map::from_decompressed(file).unwrap()
}

fn tag<'a>(h1: &'a H1Map, group: &[u8; 4], name: &str) -> &'a Tag {
    h1.find(Group::new(group), name).unwrap()
}

fn object_fp(m: &Make) -> Fingerprint {
    let h1 = make(m);
    let mut index = SourceIndex::new(&h1);
    index
        .object(tag(&h1, b"weap", GUN), &[1; 32], CONVERTERS)
        .unwrap()
}

fn shader_fp(m: &Make) -> std::result::Result<Fingerprint, String> {
    let h1 = make(m);
    let mut index = SourceIndex::new(&h1);
    index.asset(tag(&h1, b"senv", SHADER), &[0, 0], CONVERTERS)
}

#[test]
fn the_same_tags_elsewhere_in_another_map_give_the_same_fingerprint() {
    let here = Make::default();
    let there = Make {
        pad: true,
        ..Make::default()
    };
    let (a, b) = (make(&here), make(&there));
    assert_ne!(
        tag(&a, b"weap", GUN).data_address,
        tag(&b, b"weap", GUN).data_address,
        "the tags sit elsewhere"
    );
    assert_eq!(object_fp(&here), object_fp(&there));
    assert_eq!(shader_fp(&here).unwrap(), shader_fp(&there).unwrap());
}

#[test]
fn a_referenced_tags_bytes_move_its_referrers_fingerprint() {
    let other = Make {
        shader: 8,
        ..Make::default()
    };
    assert_ne!(object_fp(&Make::default()), object_fp(&other));
    assert_ne!(
        shader_fp(&Make::default()).unwrap(),
        shader_fp(&other).unwrap()
    );
}

#[test]
fn the_route_the_converters_and_the_base_are_in_the_fingerprint() {
    let h1 = make(&Make::default());
    let mut index = SourceIndex::new(&h1);
    let shader = tag(&h1, b"senv", SHADER);
    let gun = tag(&h1, b"weap", GUN);
    let plain = index.asset(shader, &[0, 0], CONVERTERS).unwrap();
    assert_ne!(
        plain,
        index.asset(shader, &[0, 1], CONVERTERS).unwrap(),
        "a sky's shader"
    );
    assert_ne!(
        plain,
        index.asset(shader, &[0, 0], "1.1.2").unwrap(),
        "other converters"
    );
    let on = index.object(gun, &[1; 32], CONVERTERS).unwrap();
    assert_ne!(
        on,
        index.object(gun, &[2; 32], CONVERTERS).unwrap(),
        "another base"
    );
}

#[test]
fn a_tag_at_an_objects_path_moves_its_fingerprint_and_not_a_shaders() {
    let other = Make {
        same_path_model: true,
        ..Make::default()
    };
    assert_ne!(
        object_fp(&Make::default()),
        object_fp(&other),
        "the inputs hash of a key the gun puts reads every tag of its path"
    );
    assert_eq!(
        shader_fp(&Make::default()).unwrap(),
        shader_fp(&other).unwrap()
    );
}

#[test]
fn the_globals_are_in_every_fingerprint() {
    let other = Make {
        globals: Some(4),
        ..Make::default()
    };
    assert_ne!(object_fp(&Make::default()), object_fp(&other));
    assert_ne!(
        shader_fp(&Make::default()).unwrap(),
        shader_fp(&other).unwrap()
    );
}

#[test]
fn a_bitmaps_pixels_are_in_the_fingerprint_beside_its_bytes() {
    let one = Make {
        pixels: Some(0x11),
        ..Make::default()
    };
    let two = Make {
        pixels: Some(0x22),
        ..Make::default()
    };
    let (a, b) = (make(&one), make(&two));
    let bytes = |h1: &H1Map| h1.tag_data(tag(h1, b"bitm", PICTURE)).unwrap().to_vec();
    assert_eq!(bytes(&a), bytes(&b), "the tag's own bytes are the same");
    assert_ne!(shader_fp(&one).unwrap(), shader_fp(&two).unwrap());
    assert_eq!(shader_fp(&one).unwrap(), shader_fp(&one).unwrap());
}

#[test]
fn a_reached_tag_that_does_not_read_leaves_no_fingerprint() {
    let m = Make {
        external_bitmap: true,
        ..Make::default()
    };
    let e = shader_fp(&m).unwrap_err();
    assert!(e.contains("levels\\test\\tiny\\bitmaps\\floor"), "{e}");
    let h1 = make(&m);
    let mut index = SourceIndex::new(&h1);
    assert!(
        index
            .object(tag(&h1, b"weap", GUN), &[1; 32], CONVERTERS)
            .is_err()
    );
}

#[test]
fn the_closure_is_each_reached_tag_with_its_address_free_hash() {
    let h1 = make(&Make::default());
    let mut index = SourceIndex::new(&h1);
    let gun = tag(&h1, b"weap", GUN);
    let all = index.closure(&[gun]).unwrap();
    let names: Vec<&str> = all.keys().map(|(_, n)| n.as_str()).collect();
    assert_eq!(names, [SHADER, GUN]);
    let shader = tag(&h1, b"senv", SHADER);
    assert_eq!(
        all[&("senv".to_string(), SHADER.to_string())],
        index.address_free(shader).unwrap()
    );
}


#[test]
fn a_tag_id_outside_a_reference_field_is_hashed_by_the_tags_path() {
    // Another map numbers its tags differently, so the same word is
    // another ID there.
    let here = Make {
        id_word: true,
        ..Make::default()
    };
    let there = Make {
        pad: true,
        ..here.clone()
    };
    assert_eq!(object_fp(&here), object_fp(&there));
    assert_ne!(object_fp(&here), object_fp(&Make::default()), "the word is read");
}

#[test]
fn a_custom_edition_models_offsets_into_the_map_are_not_hashed() {
    let here = Make {
        same_path_model: true,
        region: Some(0x1000),
        ..Make::default()
    };
    let there = Make {
        pad: true,
        region: Some(0x2468),
        ..here.clone()
    };
    assert_eq!(object_fp(&here), object_fp(&there));
}

#[test]
fn a_raw_word_that_falls_in_one_maps_tag_range_only_is_left_as_it_is_there() {
    // Misaligned in the tag's range: raw data, in a map where the range
    // holds it and in one where it does not.
    let probe = make(&Make {
        pad: true,
        ..Make::default()
    });
    let word = tag(&probe, b"weap", GUN).data_address + 0x21;
    let here = Make {
        raw_word: word,
        ..Make::default()
    };
    let there = Make {
        pad: true,
        raw_word: word,
        ..Make::default()
    };
    let (a, b) = (make(&here), make(&there));
    let (ga, gb) = (tag(&a, b"weap", GUN), tag(&b, b"weap", GUN));
    assert!(word >= gb.data_address && word < gb.data_address + 0x40);
    assert!(word < ga.data_address || word >= ga.data_address + 0x40);
    assert_eq!(object_fp(&here), object_fp(&there));
}
