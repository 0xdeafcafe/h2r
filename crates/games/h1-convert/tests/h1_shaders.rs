//! Halo 1's shader tags into the store as they are
//! (docs/engine/native-render/h1-shaders.md, "Halo 1 shader tags in the
//! store"), over invented maps: the two named changes and nothing else, the
//! closure reaching each bitmap, a refused tag as a named error, and the
//! switch that moves a group onto the as-is key.

use h1_assets::store::{Ctx, shader_key};
use h1_contract::shaders::{self as shaders, Group, chicago, environment, generic, model};
use h1_convert::h1_shaders::{self, NATIVE_GROUPS};
use h1_convert::shad::StoreTemplates;
use h1_convert::store::{Env, h2_group, h2_group_in, to_store};
use h1_map::testing::{BASE, Opts, SCNR_ID, Spec, build_with_extra_tags, put};
use h1_map::{Group as H1Group, H1Map};
use h1_store::{LevelKind, Source, SourceKind, Store};
use tags::repo::{Body, LooseTag, TagKey, TagSource, Value, closure};

/// The fixture's bitmap: tag 4, `levels\test\tiny\bitmaps\floor`.
const BITMAP: u32 = SCNR_ID + 4;
const BITMAP_KEY: &str = "halo1\\levels\\test\\tiny\\bitmaps\\floor";

fn source() -> Source {
    Source {
        kind: SourceKind::Disc,
        stem: "tiny".into(),
        level: LevelKind::Multiplayer,
        file: None,
    }
}

fn spec(group: &'static [u8; 4], name: &'static str, len: usize) -> Spec {
    Spec {
        group,
        parent: Some(b"shdr"),
        name,
        data: Some(vec![0; len]),
    }
}

fn group_word(code: &[u8; 4]) -> u32 {
    H1Group::new(code).0
}

/// Writes a reference at `at` of `f`: the group, a name address and length
/// the store must drop, and the id.
fn put_ref(f: &mut [u8], at: usize, code: &[u8; 4], id: u32) {
    put(f, at, group_word(code));
    put(f, at + 4, 0x1234);
    put(f, at + 8, 7);
    put(f, at + 12, id);
}

/// Every reference slot of `group` null.
fn null_refs(f: &mut [u8], group: Group, at: usize) {
    for s in group.shape().refs {
        put_ref(f, at + s.at, s.target, u32::MAX);
    }
}

fn address(file_offset: usize) -> u32 {
    BASE + (file_offset - h1_map::HEADER_LEN) as u32
}

struct Fixture {
    map: H1Map,
}

fn fixture(opts: &Opts, specs: Vec<Spec>, fill: impl FnOnce(&mut [u8], &[usize])) -> Fixture {
    let first = h1_map::testing::specs().len();
    let mut built = build_with_extra_tags(opts, specs);
    let at: Vec<usize> = built.data_at[first..].iter().map(|o| o.unwrap()).collect();
    fill(&mut built.file, &at);
    Fixture {
        map: H1Map::from_decompressed(built.file).unwrap(),
    }
}

fn by_name<'m>(map: &'m H1Map, name: &str) -> &'m h1_map::Tag {
    map.tags().iter().find(|t| t.name == name).expect(name)
}

fn read(store: &mut Store, key: &TagKey) -> LooseTag {
    TagSource::read(store.repo(), key).unwrap().unwrap()
}

fn root_bytes(tag: &LooseTag) -> &[u8] {
    let Body::Tree(t) = &tag.body else { panic!("a tree") };
    &t.nodes[0].bytes
}

fn key(group: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(map::FourCC(*group), path)
}

/// The source's root with the two changes and the name words applied: what
/// the stored tag's bytes must be.
fn expected(src: &[u8], group: Group, xbox_soso: bool) -> Vec<u8> {
    let mut e = src[..group.root_len()].to_vec();
    e[shaders::TYPE_WORD..shaders::TYPE_WORD + 2].fill(0);
    if xbox_soso {
        e[model::FLAGS] |= 1 << 6;
    }
    for s in group.shape().refs {
        e[s.at + 4..s.at + 12].fill(0);
        let id = u32::from_le_bytes(src[s.at + 12..s.at + 16].try_into().unwrap());
        e[s.at + 12..s.at + 16].fill(if id == u32::MAX { 0xff } else { 0 });
    }
    e
}

fn native(groups: &[Group]) -> Env {
    // An environment with only the sky-free parts the dispatcher reads.
    let map = H1Map::from_decompressed(build_with_extra_tags(&Opts::default(), Vec::new()).file).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let src = source();
    let ctx = Ctx {
        store: &mut store,
        source: &src,
        map: &map,
    };
    let mut env = Env::new(&ctx, StoreTemplates::default()).unwrap();
    env.native = groups.to_vec();
    env
}

#[test]
fn h1_shaders_only_built_families_are_native_and_each_names_its_own_key_once_it_is() {
    // Slice 7: plasma is the one family built.
    assert_eq!(NATIVE_GROUPS, &[Group::Plasma]);
    for g in Group::ALL {
        let code = g.code();
        assert_eq!(h1_shaders::is_native(&code), g == Group::Plasma, "{g}");
        assert_eq!(
            h2_group(H1Group::new(&code)),
            Some(if g == Group::Plasma { code } else { *b"shad" }),
            "{g} converts to a shad until its family lands"
        );
        assert_eq!(h2_group_in(H1Group::new(&code), &[g]), Some(code), "{g}");
        // One group does not move another.
        let other = Group::ALL.into_iter().find(|o| *o != g).unwrap();
        assert_eq!(h2_group_in(H1Group::new(&code), &[other]), Some(*b"shad"));
    }
    assert_eq!(h2_group_in(H1Group::new(b"bitm"), &Group::ALL), Some(*b"bitm"));
}

#[test]
fn h1_shaders_a_model_material_names_the_as_is_key_for_a_native_group() {
    let f = fixture(&Opts::default(), vec![spec(b"senv", "shaders\\wall", 0x344)], |_, _| {});
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let src = source();
    let ctx = Ctx {
        store: &mut store,
        source: &src,
        map: &f.map,
    };
    let wall = by_name(&f.map, "shaders\\wall");
    let name = "halo1\\shaders\\wall";
    let none: [[u8; 4]; 0] = [];
    let k = shader_key(&ctx, wall, wall.id, &none).unwrap().unwrap();
    assert_eq!(k, key(b"shad", name));
    let k = shader_key(&ctx, wall, wall.id, &[*b"senv"]).unwrap().unwrap();
    assert_eq!(k, key(b"senv", name));
    let k = shader_key(&ctx, wall, wall.id, &[*b"soso"]).unwrap().unwrap();
    assert_eq!(k, key(b"shad", name), "another native group does not move it");
    assert_eq!(shader_key(&ctx, wall, h1_map::TagId(u32::MAX), &[]).unwrap(), None);
}

#[test]
fn h1_shaders_a_round_trip_keeps_every_byte_but_the_two_named_changes() {
    for (group, code) in [
        (Group::Environment, b"senv"),
        (Group::Model, b"soso"),
        (Group::Water, b"swat"),
        (Group::Glass, b"sgla"),
        (Group::Meter, b"smet"),
        (Group::Plasma, b"spla"),
    ] {
        let mut sources = Vec::new();
        for ce in [false, true] {
            let f = fixture(
                &Opts { ce, ..Opts::default() },
                vec![spec(code, "shaders\\thing", group.root_len())],
                |f, at| {
                    let d = at[0];
                    // A pattern in every byte, so a dropped or moved byte shows.
                    for (i, b) in f[d..d + group.root_len()].iter_mut().enumerate() {
                        *b = (i * 7 + 3) as u8;
                    }
                    null_refs(f, group, d);
                    for b in group.shape().blocks {
                        f[d + b.at..d + b.at + shaders::BLOCK_LEN].fill(0);
                    }
                    // The first slot names the fixture's bitmap.
                    let s = *group.shape().refs.iter().find(|s| s.target == b"bitm").unwrap();
                    put_ref(f, d + s.at, s.target, BITMAP);
                    let word = group.type_word(if ce { shaders::Origin::Ce } else { shaders::Origin::Xbox });
                    f[d + shaders::TYPE_WORD..d + shaders::TYPE_WORD + 2]
                        .copy_from_slice(&word.unwrap().to_le_bytes());
                },
            );
            sources.push((ce, f));
        }
        for (ce, f) in &sources {
            let dir = tempfile::tempdir().unwrap();
            let mut store = Store::open(dir.path()).unwrap();
            let src = source();
            let mut ctx = Ctx {
                store: &mut store,
                source: &src,
                map: &f.map,
            };
            let tag = by_name(&f.map, "shaders\\thing");
            let stored = h1_shaders::to_store(&mut ctx, tag).unwrap();
            assert_eq!(stored.len(), 1);
            assert_eq!(stored[0].key, key(code, "halo1\\shaders\\thing"), "{group}");
            let loose = read(&mut store, &stored[0].key);
            let d = f.map.tag_data(tag).unwrap();
            let want = expected(d, group, group == Group::Model && !ce);
            assert_eq!(root_bytes(&loose), &want[..], "{group} ce={ce}");
            assert_eq!(loose.references(), vec![key(b"bitm", BITMAP_KEY)], "{group}");
            // The two changes, named.
            let got = root_bytes(&loose);
            assert_eq!(&got[shaders::TYPE_WORD..shaders::TYPE_WORD + 2], [0, 0]);
        }
    }
}

#[test]
fn h1_shaders_an_xbox_soso_gets_the_channel_order_flag_and_a_ce_soso_keeps_its_own() {
    for (ce, flag_in, flag_out) in [(false, false, true), (false, true, true), (true, false, false), (true, true, true)] {
        let f = fixture(
            &Opts { ce, ..Opts::default() },
            vec![spec(b"soso", "shaders\\skin", model::ROOT_LEN)],
            |f, at| {
                null_refs(f, Group::Model, at[0]);
                if flag_in {
                    f[at[0] + model::FLAGS] = 1 << 6;
                }
            },
        );
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let src = source();
        let mut ctx = Ctx {
            store: &mut store,
            source: &src,
            map: &f.map,
        };
        let stored = h1_shaders::to_store(&mut ctx, by_name(&f.map, "shaders\\skin")).unwrap();
        let loose = read(&mut store, &stored[0].key);
        let m = model::Model::read(root_bytes(&loose)).unwrap();
        assert_eq!(m.xbox_channel_order(), flag_out, "ce={ce} in={flag_in}");
    }
}

/// A `sotr` with an extra layer (another `sotr`), two maps (one naming the
/// bitmap) and one stage.
fn generic_fixture(second_map_bitmap: bool) -> Fixture {
    fixture(
        &Opts::default(),
        vec![
            spec(b"sotr", "shaders\\beam", 0x6c + 16 + 2 * 0x64 + 0x70),
            spec(b"sotr", "shaders\\glow", generic::ROOT_LEN),
        ],
        |f, at| {
            let (d, layer) = (at[0], at[1]);
            null_refs(f, Group::Generic, d);
            null_refs(f, Group::Generic, layer);
            let (layers, maps, stages) = (d + 0x6c, d + 0x6c + 16, d + 0x6c + 16 + 2 * 0x64);
            for (field, n, off) in [(generic::LAYERS, 1, layers), (generic::MAPS, 2, maps), (generic::STAGES, 1, stages)] {
                put(f, d + field, n);
                put(f, d + field + 4, address(off));
                put(f, d + field + 8, 0xabcd);
            }
            put_ref(f, layers, b"sotr", SCNR_ID + 7);
            for i in 0..2 {
                let e = maps + i * 0x64;
                put_ref(f, e + generic::MAP_BITMAP, b"bitm", if i == 0 || !second_map_bitmap { u32::MAX } else { BITMAP });
                put(f, e + generic::MAP_SCALE, (2.0f32 + i as f32).to_bits());
            }
            put(f, stages + generic::STAGE_SUM_OUT, 1);
        },
    )
}

#[test]
fn h1_shaders_blocks_are_laid_out_and_the_closure_reaches_each_bitmap_and_layer() {
    let f = generic_fixture(true);
    // The layer is the tag after the beam; find its id by name.
    let glow = by_name(&f.map, "shaders\\glow").id.0;
    assert_eq!(glow, SCNR_ID + 7, "the fixture's second extra shader");
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let src = source();
    let mut ctx = Ctx {
        store: &mut store,
        source: &src,
        map: &f.map,
    };
    let beam = by_name(&f.map, "shaders\\beam");
    let stored = h1_shaders::to_store(&mut ctx, beam).unwrap();
    let keys: Vec<_> = stored.iter().map(|s| s.key.clone()).collect();
    assert_eq!(
        keys,
        vec![key(b"sotr", "halo1\\shaders\\beam"), key(b"sotr", "halo1\\shaders\\glow")],
        "the shader and then the one its extra layer names"
    );
    let loose = read(&mut store, &keys[0]);
    let Body::Tree(t) = &loose.body else { panic!() };
    // The root, then the layers, maps and stages blocks.
    assert_eq!(t.nodes.len(), 4);
    let blocks: Vec<(u32, u32)> = t.nodes[0]
        .fields
        .iter()
        .filter_map(|(o, v)| match v {
            Value::Block(c) => Some((*o, t.nodes[*c as usize].count)),
            _ => None,
        })
        .collect();
    assert_eq!(
        blocks,
        vec![(generic::LAYERS as u32, 1), (generic::MAPS as u32, 2), (generic::STAGES as u32, 1)]
    );
    // A block field is its count and nothing else of the map's.
    let root = root_bytes(&loose);
    assert_eq!(root[generic::MAPS + 4..generic::MAPS + 12], [0; 8]);
    // The closure: the layer is in the store, the bitmap is the one key
    // the store does not hold here.
    let c = closure(store.repo(), &[keys[0].clone()]).unwrap();
    assert_eq!(c.tags.len(), 2);
    assert_eq!(c.missing.keys().cloned().collect::<Vec<_>>(), vec![key(b"bitm", BITMAP_KEY)]);
    // A round trip of the maps: the second map's scale and the null first.
    let maps = &t.nodes[t.nodes[0]
        .fields
        .iter()
        .find_map(|(o, v)| match v {
            Value::Block(c) if *o == generic::MAPS as u32 => Some(*c),
            _ => None,
        })
        .unwrap() as usize];
    assert_eq!(maps.bytes.len(), 2 * generic::MAP_STRIDE);
    assert_eq!(maps.fields.len(), 1, "one named bitmap");
}

#[test]
fn h1_shaders_a_shader_that_cannot_be_read_is_a_named_error_for_its_key() {
    let f = fixture(
        &Opts::default(),
        vec![spec(b"sotr", "shaders\\short", 0x20), spec(b"senv", "shaders\\bad", environment::ROOT_LEN)],
        |f, at| {
            null_refs(f, Group::Environment, at[1]);
            // The base map slot names a sound.
            put_ref(f, at[1] + environment::BASE, b"snd!", BITMAP);
        },
    );
    let env = native(&[Group::Environment, Group::Generic]);
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let src = source();
    let mut ctx = Ctx {
        store: &mut store,
        source: &src,
        map: &f.map,
    };
    for (name, group, why) in [
        ("shaders\\bad", b"senv", "names a `snd!`, not a `bitm`"),
        ("shaders\\short", b"sotr", "needs 0x6c"),
    ] {
        let err = to_store(&mut ctx, by_name(&f.map, name), &env).unwrap_err().to_string();
        assert!(err.contains(why) && err.contains(name), "{err}");
        let k = key(group, &format!("halo1\\{name}"));
        assert!(ctx.store.is_errored(&k), "{k} is recorded");
    }
}

#[test]
fn h1_shaders_the_store_dispatch_follows_the_native_list() {
    let f = fixture(
        &Opts::default(),
        vec![spec(b"schi", "shaders\\flash", chicago::ROOT_LEN)],
        |f, at| null_refs(f, Group::Chicago, at[0]),
    );
    let tag = by_name(&f.map, "shaders\\flash");
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let src = source();
    let mut ctx = Ctx {
        store: &mut store,
        source: &src,
        map: &f.map,
    };
    let env = native(&[Group::Chicago]);
    let stored = to_store(&mut ctx, tag, &env).unwrap();
    assert_eq!(stored[0].key, key(b"schi", "halo1\\shaders\\flash"));
}

#[test]
fn h1_shaders_a_structure_plans_a_native_shader_and_its_layers_before_it() {
    use h1_convert::textures::{NativeRef, Retexture, plan_native};
    use map::build::{FixupKind, TagPayload, TagSet};
    // No map names a bitmap: the fixture's external one does not convert.
    let f = generic_fixture(false);
    let beam = by_name(&f.map, "shaders\\beam");
    let mut out = Retexture::default();
    let n = plan_native(&f.map, beam, &mut out, &mut Default::default(), &mut Vec::new()).unwrap();
    assert_eq!(n, 1);
    let names: Vec<_> = out.natives.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["shaders\\glow", "shaders\\beam"], "the layer first");
    assert_eq!(
        out.natives[1].refs.iter().map(|r| r.1).collect::<Vec<_>>(),
        [NativeRef::Shader(0)]
    );
    assert_eq!(
        plan_native(&f.map, beam, &mut out, &mut Default::default(), &mut Vec::new()).unwrap(),
        1,
        "planned once"
    );
    // Installed, each is a tag of its own group named for the Halo 1 shader,
    // and the structure's material head and part kind name the beam.
    out.native_materials.push((0, "shaders\\beam".into(), 1));
    let mut set = TagSet::new(map::CacheType::Multiplayer, "tiny", "scenario");
    let materials = vec![(0usize, "shaders\\beam".to_owned())];
    let (templates, used) = out.install(&mut set, &Default::default(), &materials).unwrap();
    assert_eq!(used, vec![0]);
    let group = map::FourCC(*b"sotr");
    let glow = set.converted(group, "shaders\\glow").unwrap();
    let beam_id = set.converted(group, "shaders\\beam").unwrap();
    assert_eq!(templates.part_kinds, vec![h1_convert::structure::PART_KIND_TRANSPARENT]);
    assert_eq!(templates.shader(0), beam_id);
    let TagPayload::Built(block) = &set.tag(beam_id).unwrap().payload else {
        panic!("built")
    };
    let names_glow = |b: &map::build::Block| {
        b.fixups.iter().any(|f| match &f.kind {
            FixupKind::TagId(id) => *id == glow,
            FixupKind::Block { child, .. } => child
                .fixups
                .iter()
                .any(|c| c.kind == FixupKind::TagId(glow)),
            _ => false,
        })
    };
    assert!(names_glow(block), "the layer's datum is the set's");
}
