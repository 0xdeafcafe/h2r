//! A project for the original Xbox, on an invented map.
use content::package::Kind;
use map::build::{Block, RawRef, TagPayload};
use map::target::retail_groups;
use map::{CacheType, TagId};

use super::*;
use crate::tests::{cc, pkg};

const DOME: &str = "invented\\sky\\stage";

/// How many placements of crates the scenario starts with.
const CRATES: u32 = 12;

struct With {
    crates: u32,
    script: bool,
}

/// `(sun_set 90.0 30.0)` as the whole of the script `sun`.
fn script(root: &mut Block) {
    let names = b"\0sun_set\0\0\0\0";
    let mut nodes = Block::zeroed(4 * hs::Node::SIZE);
    // Salt, index, type, flags; the next; the name; what it holds.
    let real = |v: f32| v.to_bits();
    let sun_set = hs::RETAIL_BUILTINS as u16;
    let rows: [([u16; 4], u32, u32, u32); 4] = [
        ([0xe001, sun_set, 4, 8], u32::MAX, u32::MAX, 0xe002_0001),
        ([0xe002, sun_set, 2, 9], 0xe003_0002, 1, 0),
        ([0xe003, 6, 6, 9], 0xe004_0003, u32::MAX, real(90.0)),
        ([0xe004, 6, 6, 9], u32::MAX, u32::MAX, real(30.0)),
    ];
    for (i, (head, next, name, data)) in rows.into_iter().enumerate() {
        let at = i * hs::Node::SIZE;
        for (k, v) in head.into_iter().enumerate() {
            nodes.put_u16(at + 2 * k, v);
        }
        nodes.put_u32(at + 8, next).put_u32(at + 12, name).put_u32(at + 16, data);
    }
    let mut one = Block::zeroed(hs::Script::SIZE);
    one.bytes[..3].copy_from_slice(b"sun");
    one.put_u16(0x20, 0).put_u16(0x22, 4).put_u32(0x24, 0xe001_0000);
    root.block(NODES as u32, 4, nodes)
        .block(0x1b0, names.len() as u32, Block::new(names.to_vec()))
        .block(0x1b8, 1, one);
}

/// A picture as New map stores its dome: DXT5 with nothing see-through, 2048
/// by 1024, its copies after it.
fn picture(colour: u8) -> Vec<u8> {
    let sides = std::iter::successors(Some([2048usize, 1024]), |s| Some(s.map(|v| (v / 2).max(1))));
    let blocks: usize = sides.take(12).map(|[w, h]| w.div_ceil(4) * h.div_ceil(4)).sum();
    let block = [255, 255, 0, 0, 0, 0, 0, 0, colour, 0x80, colour, 0x40, 0, 0, 0, 0];
    let mut out = block.repeat(blocks);
    out.resize(out.len().next_multiple_of(128), 0);
    out
}

fn bitmap(set: &mut TagSet, name: &str, bytes: Vec<u8>) -> TagId {
    let mut image = Block::zeroed(0x74);
    let size = bytes.len() as u32;
    let raw = set.add_raw(bytes, 0x200);
    image.bytes[..4].copy_from_slice(b"mtib");
    image.put_u16(4, 2048).put_u16(6, 1024).put_u16(8, 1).put_u16(0xc, 16).put_u16(0x10, 1024).put_u16(0x12, 512);
    image.put_u16(0x14, 11).raw(0x1c, RawRef::Local(raw)).raw(0x20, RawRef::Null).raw(0x24, RawRef::Null);
    image.put_u32(0x34, size);
    let mut root = Block::zeroed(0x4c);
    root.block(0x44, 1, image);
    set.add_tag(cc(b"bitm"), name, TagPayload::Built(root)).unwrap()
}

fn level(with: &With) -> TagSet {
    let mut set = TagSet::new(CacheType::Multiplayer, "tiny", "invented\\scenarios\\tiny");
    set.groups = retail_groups();
    set.strings = vec![Some(String::new())];
    set.globals = set.add_tag(cc(b"matg"), "globals\\globals", TagPayload::Built(Block::zeroed(0x40))).unwrap();
    let mut root = Block::zeroed(0x3e0);
    let crates = map::limits::PLACEMENT_BLOCKS[11].unwrap();
    root.block(crates, with.crates, Block::zeroed(with.crates as usize * 0x4c));
    if with.script {
        script(&mut root);
    }
    set.scenario = set.add_tag(cc(b"scnr"), "invented\\scenarios\\tiny", TagPayload::Built(root)).unwrap();
    let stem = set.add_tag(cc(b"stem"), "shaders\\invented", TagPayload::Built(Block::zeroed(0x60))).unwrap();
    let mut shader = Block::zeroed(0x54);
    shader.tag_ref(0, stem);
    set.add_tag(cc(b"shad"), "invented\\wall", TagPayload::Built(shader)).unwrap();
    set
}

fn plain() -> TagSet {
    level(&With { crates: CRATES, script: false })
}

fn built(set: &TagSet) -> Vec<u8> {
    set.build().unwrap().0
}

fn made(set: &TagSet) -> Made {
    make(&built(set), &Project { map: "tiny", ..Project::default() }).unwrap()
}

/// `source` as the export of a map alone writes it.
fn exported(source: &[u8]) -> Vec<u8> {
    cache_export::export_map(source, CacheTarget::Xbox).unwrap().bytes
}

fn told(check: &Check, fate: Fate) -> Vec<&str> {
    check.of(fate).map(|r| r.what.as_str()).collect()
}

#[test]
fn a_map_with_nothing_of_ours_is_written_as_it_is() {
    let source = built(&plain());
    let made = make(&source, &Project { map: "tiny", ..Project::default() }).unwrap();
    assert!(made.check.rows.is_empty(), "{:?}", made.check.rows);
    assert_eq!(made.bytes.unwrap(), exported(&source));
    let gauge = |what: &str| made.check.gauges.iter().find(|g| g.what == what).unwrap();
    assert_eq!(gauge("Crates placed").told(), "12 of 1024");
    assert_eq!(gauge("Tag memory").most, 0x6f_d000);
    assert!(gauge("File").used > 0 && !gauge("File").over());
}

#[test]
fn a_page_hears_each_step_and_has_the_check_as_text() {
    let source = built(&plain());
    let project = Project { map: "tiny", ..Project::default() };
    let mut heard = Vec::new();
    let made = make_step(&source, &project, &mut |step| heard.push(STEPS[step])).unwrap();
    assert_eq!(heard, STEPS);
    let text = serde_json::to_string(&made.check).unwrap();
    assert_eq!(serde_json::from_str::<Check>(&text).unwrap(), made.check);
    assert_eq!(memory(250 << 20) >> 20, 1064);
}

#[test]
fn what_is_ours_is_told_and_taken_out() {
    let mut set = plain();
    set.add_group(cc(b"clds"), None, None);
    set.add_group(cc(b"wrld"), None, None);
    set.add_tag(cc(b"clds"), "sky\\clouds", TagPayload::Built(Block::zeroed(0x124))).unwrap();
    set.add_tag(cc(b"wrld"), "sky\\day", TagPayload::Built(Block::zeroed(0x20))).unwrap();
    let made = made(&set);
    assert_eq!(told(&made.check, Fate::LeftOut), ["clouds (clds)", "day (wrld)"]);
    assert_eq!(made.check.rows[1].place, Place::Tag("wrld:sky\\day".into()));
    let bytes = made.bytes.unwrap();
    let map = Map::from_reader(Cursor::new(&bytes[..])).unwrap();
    assert!(map.tags().iter().all(|t| is_retail_group(t.group)));
}

#[test]
fn a_level_past_the_original_s_format_stops() {
    let mut set = plain();
    set.add_group(cc(b"wgeo"), None, None);
    set.add_tag(cc(b"wgeo"), "levels\\wide", TagPayload::Built(Block::zeroed(0x5c))).unwrap();
    let made = made(&set);
    assert_eq!(made.bytes, None);
    assert_eq!(told(&made.check, Fate::Stops), ["wide (wgeo)"]);
    assert!(!made.check.fits());
}

#[test]
fn too_many_crates_say_how_many_and_what_to_do() {
    let made = made(&level(&With { crates: 1025, script: false }));
    assert_eq!(made.bytes, None);
    let [row] = &made.check.rows[..] else { panic!("{:?}", made.check.rows) };
    assert_eq!((row.fate, row.what.as_str()), (Fate::Stops, "Crates placed: 1025 of 1024"));
    assert_eq!(row.place, Place::Placements(Some(11)));
    assert!(row.line().starts_with("Has to change: Crates placed: 1025 of 1024. Take some of them out"));
}

#[test]
fn a_script_does_not_call_what_the_original_has_not() {
    let made = made(&level(&With { crates: CRATES, script: true }));
    assert_eq!(told(&made.check, Fate::LeftOut), ["sun_set in sun"]);
    assert_eq!(made.check.rows[0].place, Place::Script("sun".into()));
    let bytes = made.bytes.unwrap();
    let scripts = hs::Scenario::read(&mut Map::from_reader(Cursor::new(&bytes[..])).unwrap()).unwrap();
    assert_eq!(scripts.scripts().len(), 1);
    assert!(scripts.nodes().iter().all(|n| !n.live() || n.atom()), "the call is a value");
}

#[test]
fn clouds_with_depth_are_painted_and_the_sky_keeps_its_size() {
    let mut set = plain();
    set.add_group(cc(b"clds"), None, None);
    set.add_tag(cc(b"clds"), "sky\\clouds", TagPayload::Built(Block::zeroed(0x124))).unwrap();
    bitmap(&mut set, DOME, picture(1));
    let source = built(&set);
    let swaps = [Swap { was: picture(1), now: picture(2) }];
    let made = make(&source, &Project { map: "tiny", skies: &swaps, ..Project::default() }).unwrap();
    assert_eq!(told(&made.check, Fate::LeftOut), [""; 0], "the clouds are told once");
    assert_eq!(told(&made.check, Fate::Turned), ["stage (2048 by 1024)", "The clouds with depth"]);

    let bytes = made.bytes.unwrap();
    let mut map = Map::from_reader(Cursor::new(&bytes[..])).unwrap();
    let id = map.tags().iter().find(|t| t.name.as_deref() == Some(DOME)).unwrap().id;
    let image = tags::Image::read(&mut map, id, 0).unwrap();
    assert_eq!((image.dimensions, image.mip_count), ([2048, 1024, 1], 11));
    assert_eq!(image.format, tags::PixelFormat::Dxt1);
    let lod = image.lods[0].unwrap();
    assert_eq!(lod.size, LARGEST_PICTURE);
    let texels = map.read_file_range(lod.pointer.offset.into(), 4).unwrap();
    assert_eq!(texels, [2, 0x80, 2, 0x40], "the painted one, the higher colour first");
    // A sky that is not the one the map has is not put in it.
    let other = [Swap { was: picture(3), now: picture(4) }];
    let made = make(&source, &Project { map: "tiny", skies: &other, ..Project::default() }).unwrap();
    assert_eq!(told(&made.check, Fate::LeftOut), ["The clouds with depth"]);
    assert!(made.check.rows[0].why.contains("build the level again"), "{:?}", made.check.rows);
}

#[test]
fn what_no_copy_of_the_level_has_is_told_too() {
    let source = built(&plain());
    let lacks = ["the level's fog is not in it".to_owned()];
    let made = make(&source, &Project { map: "tiny", flag_areas: true, lacks: &lacks, ..Project::default() }).unwrap();
    assert_eq!(told(&made.check, Fate::LeftOut), ["Part of the level", "The areas drawn for the game types' flags"]);
    assert_eq!(made.bytes.unwrap(), exported(&source));
}

#[test]
fn a_shader_with_no_template_stops() {
    let mut set = plain();
    let mut bare = Block::zeroed(0x54);
    bare.tag_ref(0, TagId::NULL);
    set.add_tag(cc(b"shad"), "invented\\bare", TagPayload::Built(bare)).unwrap();
    assert_eq!(told(&made(&set).check, Fate::Stops), ["bare"]);
}

#[test]
fn what_a_package_has_beside_the_map_is_told_where_it_is() {
    let p = pkg(
        "mine",
        &[],
        &[
            ("rules", "rules/king.rules", None, "all"),
            ("water", "water/lake.water.yaml", None, "[\"tiny\"]"),
            ("water", "water/sea.water.yaml", None, "[\"other\"]"),
            ("fog", "levels/tiny.fog.toml", None, "[\"tiny\"]"),
        ],
        &[
            ("rules/king.rules", b""),
            ("water/lake.water.yaml", b""),
            ("water/sea.water.yaml", b""),
            ("levels/tiny.fog.toml", b""),
        ],
    );
    let items: Vec<_> = p.package.manifest.items.iter().enumerate().map(|(n, i)| ("mine", n, i)).collect();
    let source = built(&plain());
    let made = make(&source, &Project { items: &items, map: "tiny", ..Project::default() }).unwrap();
    assert_eq!(told(&made.check, Fate::LeftOut), ["king (rules)", "lake (water)"]);
    assert_eq!(made.check.rows[1].place, Place::Item { package: "mine".into(), index: 1 });
    assert_eq!(made.bytes.unwrap(), exported(&source), "none of it is in the map");
}

#[test]
fn every_kind_and_group_has_plain_words() {
    let kinds = [Kind::SkyLight, Kind::Rules, Kind::Material, Kind::Sandbox, Kind::MapVariant, Kind::VrGrip];
    let groups = [b"clds", b"wrld", b"wgeo", b"rmsh", b"h1mv"].map(|g| of_group(cc(g)).1);
    for why in kinds.map(|k| of_kind(k).unwrap().1).into_iter().chain(groups) {
        assert!(!why.ends_with('.') && why.is_ascii(), "{why}");
        assert!(sentence(why).starts_with(|c: char| c.is_uppercase()), "{why}");
    }
    assert_eq!(megabytes(0x500_0001), "80.1");
    assert_eq!(megabytes(0x500_0000), "80.0");
}
