//! Raw resources between the Xbox and Vista forms on invented pictures and
//! sections. Every byte here is made up.
use crate::raws::*;
use map::{FourCC, ResourceFile};
use vista_mcc_map::VistaMccKind;
use std::collections::HashMap;
use tags::geometry::{BlockResource, ResourceKind, SectionLayout};
use tags::geometry_write::{EncodedSection, ResourceData, SectionData, encode_section, pack_normpacked3};
use tags::vista_mcc_bitmap::{self, FLAG_VISTA_MCC, FLAG_SWIZZLED, Image};
use tags::vista_mcc_geometry::{self, VistaMccVertexKind};
use tags::repo::{Body, Error, LooseTag, Node, Origin, RawRes, Result, TagKey, Tree, Value, sha256};
use tags::structure::{BUCKET_SECTION, STRUCTURE_SECTION};
use tags::{PixelFormat, TextureKind};

const KEY: &str = "test\\resources";

fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn half(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
}

fn node(size: u32, count: u32, fields: Vec<(u32, Value)>) -> Node {
    Node {
        bytes: vec![0; (size * count) as usize],
        count,
        size,
        align: 4,
        fields,
    }
}

fn local(bytes: &[u8]) -> RawRes {
    RawRes {
        origin: Origin::Local,
        len: bytes.len() as u32,
        hash: sha256(bytes),
    }
}

fn tag(group: &[u8; 4], nodes: Vec<Node>, raws: Vec<RawRes>) -> LooseTag {
    LooseTag {
        key: TagKey::new(FourCC(*group), KEY),
        body: Body::Tree(Tree {
            nodes,
            raws,
            ..Tree::default()
        }),
    }
}

fn tree(t: &LooseTag) -> &Tree {
    t.tree().expect("a tree")
}

/// Reads resources from `store` by hash.
fn reader(store: &HashMap<[u8; 32], Vec<u8>>) -> impl FnMut(&RawRes) -> Result<Vec<u8>> + '_ {
    |r| {
        store
            .get(&r.hash)
            .cloned()
            .ok_or_else(|| Error::Invalid("not in the store".into()))
    }
}

fn store_of<'a>(parts: impl IntoIterator<Item = &'a Vec<u8>>) -> HashMap<[u8; 32], Vec<u8>> {
    parts.into_iter().map(|b| (sha256(b), b.clone())).collect()
}

fn kind_id(kind: TextureKind) -> u16 {
    match kind {
        TextureKind::D2 => 0,
        TextureKind::D3 => 1,
        TextureKind::Cube => 2,
        TextureKind::Unknown(n) => n,
    }
}

/// A `bitm` of `images`, each with its LOD 0 resource `pixels` (as stored).
fn bitmap(images: &[(Image, Vec<u8>)]) -> LooseTag {
    let n = images.len() as u32;
    let mut root = node(0x4c, 1, vec![(0x44, Value::Block(1))]);
    put32(&mut root.bytes, 0x44, n);
    let fields = (0..n).map(|i| (i * 0x74 + 0x1c, Value::Raw(i))).collect();
    let mut elements = node(0x74, n, fields);
    for (i, (image, pixels)) in images.iter().enumerate() {
        let e = &mut elements.bytes[i * 0x74..][..0x74];
        put32(e, 0, FourCC(*b"bitm").as_u32());
        put16(e, 4, image.width);
        put16(e, 6, image.height);
        e[8] = image.depth;
        put16(e, 0xa, kind_id(image.kind));
        put16(e, 0xc, vista_mcc_bitmap::format_id(image.format));
        put16(e, 0xe, image.flags);
        put16(e, 0x14, image.mip_count);
        put32(e, 0x34, pixels.len() as u32);
    }
    let raws = images.iter().map(|(_, p)| local(p)).collect();
    tag(b"bitm", vec![root, elements], raws)
}

fn picture(width: u16, height: u16, format: PixelFormat, mip_count: u16, len: usize) -> Image {
    Image {
        width,
        height,
        depth: 1,
        kind: TextureKind::D2,
        format,
        mip_count,
        flags: 0,
        pixels: (0..len).map(|i| (i * 7 + 3) as u8).collect(),
    }
}

/// Two Xbox images made from invented Vista/MCC pictures: a swizzled A8 chain
/// and a DXT1 chain.
fn xbox_images() -> Vec<(Image, Vec<u8>)> {
    [
        picture(8, 8, PixelFormat::A8, 3, 64 + 16 + 4 + 1),
        picture(8, 8, PixelFormat::Dxt1, 3, 32 + 8 + 8 + 8),
    ]
    .iter()
    .map(|pc| {
        let x = vista_mcc_bitmap::from_vista_mcc(pc).unwrap();
        let pixels = x.pixels.clone();
        (x, pixels)
    })
    .collect()
}

#[test]
fn bitmaps_go_to_vista_and_back() {
    let images = xbox_images();
    let xbox = bitmap(&images);
    let store = store_of(images.iter().map(|(_, p)| p));
    let pc = to_vista_mcc(&xbox, VistaMccKind::Vista, &mut reader(&store)).unwrap();
    assert_eq!(pc.made.len(), 2);
    let t = tree(&pc.tag);
    for (i, (x, _)) in images.iter().enumerate() {
        let (res, packed) = &pc.made[i];
        assert_eq!(t.raws[i], *res, "image {i}: the tree names the new resource");
        assert_eq!((res.origin, res.len, res.hash), (Origin::Local, packed.len() as u32, sha256(packed)));
        let want = vista_mcc_bitmap::to_vista_mcc(x).unwrap();
        assert_eq!(vista_mcc_bitmap::unpack_vista(packed).unwrap(), want.pixels, "image {i}: the Vista pixels");
        let e = &t.nodes[1].bytes[i * 0x74..][..0x74];
        assert_eq!(word(e, 0x34), res.len, "image {i}: LOD 0 size follows the bytes");
        assert_eq!(half(e, 0xc), vista_mcc_bitmap::format_id(want.format));
        assert_eq!(half(e, 0xe), want.flags);
        assert_eq!(half(e, 0x14), want.mip_count);
        assert_eq!(half(e, 0xe) & (FLAG_VISTA_MCC | FLAG_SWIZZLED), FLAG_VISTA_MCC, "image {i}: Vista/MCC flags");
    }
    let made = store_of(pc.made.iter().map(|(_, b)| b));
    let back = to_xbox(&pc.tag, VistaMccKind::Vista, &mut reader(&made)).unwrap();
    assert_eq!(back.tag, xbox, "the tree comes back");
    for (i, (_, pixels)) in images.iter().enumerate() {
        assert_eq!(back.made[i].1, *pixels, "image {i}: the Xbox bytes come back");
    }
}

#[test]
fn a_widened_format_is_written_with_its_bytes() {
    // A single A4R4G4B4 level: swizzled on the Xbox, A8R8G8B8 on Vista.
    let x = vista_mcc_bitmap::from_vista_mcc(&picture(4, 4, PixelFormat::Argb4444, 0, 32)).unwrap();
    let pixels = x.pixels.clone();
    let xbox = bitmap(&[(x, pixels.clone())]);
    let pc = to_vista_mcc(&xbox, VistaMccKind::Vista, &mut reader(&store_of([&pixels]))).unwrap();
    let e = &tree(&pc.tag).nodes[1].bytes[..0x74];
    assert_eq!(half(e, 0xc), vista_mcc_bitmap::format_id(PixelFormat::Argb8888));
    assert_eq!(word(e, 0x34), pc.made[0].1.len() as u32);
    assert_eq!(vista_mcc_bitmap::unpack_vista(&pc.made[0].1).unwrap().len(), 4 * 4 * 4);
    // Back, the format stays wide: the Xbox reads A8R8G8B8 too.
    let made = store_of(pc.made.iter().map(|(_, b)| b));
    let back = to_xbox(&pc.tag, VistaMccKind::Vista, &mut reader(&made)).unwrap();
    let e = &tree(&back.tag).nodes[1].bytes[..0x74];
    assert_eq!(half(e, 0xc), vista_mcc_bitmap::format_id(PixelFormat::Argb8888));
    assert_eq!(word(e, 0x34), back.made[0].1.len() as u32);
}

#[test]
fn p8_bump_to_vista_is_refused_naming_the_tag() {
    let mut bump = picture(4, 4, PixelFormat::P8Bump, 0, 128);
    bump.flags = FLAG_SWIZZLED;
    let pixels = bump.pixels.clone();
    let xbox = bitmap(&[(bump, pixels.clone())]);
    let e = to_vista_mcc(&xbox, VistaMccKind::Vista, &mut reader(&store_of([&pixels]))).unwrap_err().to_string();
    assert!(e.contains(KEY) && e.contains("P8 bump") && e.contains("--disc"), "{e}");
    let e = to_vista_mcc_with_bump_palette(&xbox, VistaMccKind::Vista, None, &mut reader(&store_of([&pixels]))).unwrap_err();
    assert!(e.to_string().contains("P8 bump"), "{e}");
}

#[test]
fn p8_bump_to_vista_widens_through_the_given_palette() {
    let mut bump = picture(4, 4, PixelFormat::P8Bump, 0, 128);
    bump.flags = FLAG_SWIZZLED;
    let pixels = bump.pixels.clone();
    let xbox = bitmap(&[(bump.clone(), pixels.clone())]);
    // An invented table, every entry opaque.
    let palette: [u32; 256] = std::array::from_fn(|i| 0xff00_0000 | ((i as u32) * 0x0001_0101));
    let pc = to_vista_mcc_with_bump_palette(&xbox, VistaMccKind::Vista, Some(&palette), &mut reader(&store_of([&pixels]))).unwrap();
    let want = vista_mcc_bitmap::to_vista_mcc_with_bump_palette(&bump, &palette).unwrap();
    assert_eq!(want.format, PixelFormat::Xrgb8888);
    assert_eq!(vista_mcc_bitmap::unpack_vista(&pc.made[0].1).unwrap(), want.pixels);
    let e = &tree(&pc.tag).nodes[1].bytes[..0x74];
    assert_eq!(half(e, 0xc), vista_mcc_bitmap::format_id(PixelFormat::Xrgb8888));
    assert_eq!(half(e, 0xe) & (FLAG_VISTA_MCC | FLAG_SWIZZLED), FLAG_VISTA_MCC);
    assert_eq!(word(e, 0x34), pc.made[0].1.len() as u32);
    assert!(pc.approximated.is_empty(), "P8 bump is exact: {:?}", pc.approximated);
}

#[test]
fn plain_p8_widens_through_the_palette_as_an_approximation() {
    let mut p8 = picture(4, 4, PixelFormat::P8, 0, 16);
    p8.flags = FLAG_SWIZZLED;
    let a8 = xbox_images().remove(0);
    let pixels = p8.pixels.clone();
    let xbox = bitmap(&[a8.clone(), (p8.clone(), pixels.clone())]);
    let store = store_of([&a8.1, &pixels]);
    let e = to_vista_mcc(&xbox, VistaMccKind::Vista, &mut reader(&store)).unwrap_err().to_string();
    assert!(e.contains(KEY) && e.contains("image 1 is P8,") && e.contains("--disc"), "{e}");
    // An invented table, every entry opaque.
    let palette: [u32; 256] = std::array::from_fn(|i| 0xff00_0000 | ((i as u32) * 0x0001_0101));
    let pc = to_vista_mcc_with_bump_palette(&xbox, VistaMccKind::Vista, Some(&palette), &mut reader(&store)).unwrap();
    assert_eq!(pc.approximated.len(), 1, "{:?}", pc.approximated);
    assert!(pc.approximated[0].starts_with("image 1 is P8 (not bump)"), "{:?}", pc.approximated);
    let want = vista_mcc_bitmap::to_vista_mcc_with_bump_palette(&p8, &palette).unwrap();
    let e = &tree(&pc.tag).nodes[1].bytes[0x74..0x74 * 2];
    assert_eq!(half(e, 0xc), vista_mcc_bitmap::format_id(want.format));
    assert!(pc.made.iter().any(|(_, b)| vista_mcc_bitmap::unpack_vista(b).is_ok_and(|p| p == want.pixels)));
}

#[test]
fn an_unreadable_shared_resource_is_refused_naming_the_tag() {
    let images = xbox_images();
    let mut xbox = bitmap(&images[..1]);
    if let Body::Tree(t) = &mut xbox.body {
        t.raws[0].origin = Origin::External {
            file: ResourceFile::Shared,
            offset: 0x1000,
        };
    }
    let mut none = |_: &RawRes| -> Result<Vec<u8>> { Err(Error::Invalid("no shared cache".into())) };
    let e = to_vista_mcc(&xbox, VistaMccKind::Vista, &mut none).unwrap_err().to_string();
    assert!(e.contains(KEY) && e.contains("Shared"), "{e}");
}

#[test]
fn mcc_is_refused_naming_mcc() {
    let images = xbox_images();
    let xbox = bitmap(&images);
    let store = store_of(images.iter().map(|(_, p)| p));
    let e = to_vista_mcc(&xbox, VistaMccKind::Mcc, &mut reader(&store)).unwrap_err().to_string();
    assert!(e.contains(KEY) && e.contains("MCC"), "{e}");
}

#[test]
fn other_groups_and_tags_without_resources_are_left_as_they_are() {
    let scnr = tag(b"scnr", vec![node(4, 1, vec![(0, Value::Raw(0))])], vec![local(&[1, 2, 3])]);
    let mut never = |_: &RawRes| -> Result<Vec<u8>> { panic!("nothing to read") };
    let out = to_vista_mcc(&scnr, VistaMccKind::Vista, &mut never).unwrap();
    assert_eq!((out.tag, out.made.len()), (scnr, 0));
    let empty = bitmap(&[]);
    let out = to_xbox(&empty, VistaMccKind::Mcc, &mut never).unwrap();
    assert_eq!(out.tag, empty);
}

/// A section with only vertex streams: `(type, stride, bytes)` each.
fn section(streams: &[(u8, u8, Vec<u8>)]) -> EncodedSection {
    let res = |kind, secondary, bytes: Vec<u8>| ResourceData {
        kind,
        unknown_1: 2,
        field: 0,
        secondary,
        declared_size: bytes.len() as u32,
        bytes: Some(bytes),
    };
    let descriptors = streams
        .iter()
        .flat_map(|(t, s, _)| {
            let mut d = [0u8; 0x20];
            d[0] = *t;
            d[1] = *s;
            d
        })
        .collect();
    let mut resources = vec![res(ResourceKind::Block, 0x20, descriptors)];
    for (i, (_, _, bytes)) in streams.iter().enumerate() {
        resources.push(res(ResourceKind::VertexBuffer, i as u16, bytes.clone()));
    }
    encode_section(&BUCKET_SECTION, &SectionData::new(vec![0; 8], resources)).unwrap()
}

fn bytes_of<T: Copy, const N: usize>(v: &[T], f: impl Fn(T) -> [u8; N]) -> Vec<u8> {
    v.iter().flat_map(|x| f(*x)).collect()
}

fn frames() -> Vec<u8> {
    let axes: [[f32; 3]; 3] = [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let words: Vec<u32> = (0..2).flat_map(|_| axes.map(pack_normpacked3)).collect();
    bytes_of(&words, u32::to_le_bytes)
}

/// Structure streams in world units: float positions and texture
/// coordinates, a tangent frame.
fn structure_section() -> EncodedSection {
    section(&[
        (0x01, 12, bytes_of(&[1.5f32, -2.0, 3.25, 0.0, 8.0, -0.5], f32::to_le_bytes)),
        (0x18, 8, bytes_of(&[0.25f32, 0.5, 0.75, 1.0], f32::to_le_bytes)),
        (0x1b, 12, frames()),
    ])
}

/// Model streams in the compression box: s16 positions and texture
/// coordinates, a tangent frame.
fn model_section() -> EncodedSection {
    section(&[
        (0x02, 6, bytes_of(&[0i16, 32767, -32767, 100, -12000, 5000], i16::to_le_bytes)),
        (0x19, 4, bytes_of(&[16000i16, -3, 32767, 0], i16::to_le_bytes)),
        (0x1b, 12, frames()),
    ])
}

/// Where a test tree's geometry block info sits: the group, the root's
/// size and block field, the element's size and its raw pointer.
struct Place {
    group: &'static [u8; 4],
    root: u32,
    block: u32,
    element: u32,
    raw: u32,
}

const SBSP_INSTANCE: Place = Place {
    group: b"sbsp",
    root: 0x23c,
    block: 0x138,
    element: 0xc8,
    raw: 0x28,
};
/// A water definition's geometry info (`sbsp +0x214`, the info at `+0x10`).
const SBSP_WATER: Place = Place {
    group: b"sbsp",
    root: 0x23c,
    block: 0x214,
    element: 0xac,
    raw: 0x10,
};
const MODE_SECTION: Place = Place {
    group: b"mode",
    root: 0x84,
    block: 0x24,
    element: 0x5c,
    raw: 0x38,
};

/// A tag holding `s` at `p`; a `mode` section gets compression `flags`.
fn geometry_tag(p: &Place, s: &EncodedSection, flags: u16) -> LooseTag {
    let mut root = node(p.root, 1, vec![(p.block, Value::Block(1))]);
    put32(&mut root.bytes, p.block as usize, 1);
    let mut info = node(p.element, 1, vec![(p.raw, Value::Raw(0)), (p.raw + 0x10, Value::Block(2))]);
    let r = p.raw as usize;
    put32(&mut info.bytes, r + 4, s.block.len() as u32);
    put32(&mut info.bytes, r + 8, s.section_size);
    put32(&mut info.bytes, r + 0xc, s.resource_size);
    put32(&mut info.bytes, r + 0x10, s.resources.len() as u32);
    if p.group == b"mode" {
        put16(&mut info.bytes, 0x1a, flags);
    }
    let mut table = node(0x10, s.resources.len() as u32, Vec::new());
    table.bytes = s.resources.iter().flat_map(BlockResource::encode).collect();
    tag(p.group, vec![root, info, table], vec![local(&s.block)])
}

/// The section and resource area sizes a tree's block info at `p` holds,
/// checking its block size and table count against `bytes` and the table.
fn sizes_of(t: &LooseTag, p: &Place, bytes: &[u8]) -> (u32, u32) {
    let t = tree(t);
    let info = &t.nodes[1].bytes;
    let r = p.raw as usize;
    assert_eq!(word(info, r + 4) as usize, bytes.len(), "the block size follows the bytes");
    assert_eq!(word(info, r + 0x10), t.nodes[2].count, "the table count follows the table");
    (word(info, r + 8), word(info, r + 0xc))
}

fn geometry_round_trip(p: &Place, xbox_section: EncodedSection, flags: u16) {
    let xbox = geometry_tag(p, &xbox_section, flags);
    let store = store_of([&xbox_section.block]);
    let pc = to_vista_mcc(&xbox, VistaMccKind::Vista, &mut reader(&store)).unwrap();
    let want = vista_mcc_geometry::to_vista_mcc(&xbox_section).unwrap();
    assert_eq!(pc.made.len(), 1);
    assert_eq!(pc.made[0].1, want.block, "the Vista block");
    assert_eq!(tree(&pc.tag).raws[0], pc.made[0].0, "the tree names the new resource");
    let sizes = sizes_of(&pc.tag, p, &pc.made[0].1);
    assert_eq!(sizes, (want.section_size, want.resource_size), "the sizes follow the bytes");
    let table: Vec<u8> = want.resources.iter().flat_map(BlockResource::encode).collect();
    assert_eq!(tree(&pc.tag).nodes[2].bytes, table, "the resource table follows the bytes");
    let kinds: Vec<VistaMccVertexKind> = vista_mcc_geometry::vista_mcc_streams(&want).unwrap().iter().map(|s| s.kind).collect();
    assert_eq!(kinds, [VistaMccVertexKind::Position, VistaMccVertexKind::Texcoord, VistaMccVertexKind::TangentFrame]);
    let made = store_of(pc.made.iter().map(|(_, b)| b));
    let back = to_xbox(&pc.tag, VistaMccKind::Vista, &mut reader(&made)).unwrap();
    assert_eq!(back.tag, xbox, "the tree comes back");
    assert_eq!(back.made[0].1, xbox_section.block, "the Xbox block comes back");
}

#[test]
fn structure_geometry_goes_to_vista_and_back() {
    geometry_round_trip(&SBSP_INSTANCE, structure_section(), 0);
}

#[test]
fn model_geometry_in_the_box_goes_to_vista_and_back() {
    geometry_round_trip(&MODE_SECTION, model_section(), 3);
}

#[test]
fn a_vertex_kind_without_a_conversion_is_refused_naming_the_tag_and_kind() {
    let four_nodes = section(&[(0x0a, 16, vec![0; 32])]);
    let xbox = geometry_tag(&SBSP_INSTANCE, &four_nodes, 0);
    let e = to_vista_mcc(&xbox, VistaMccKind::Vista, &mut reader(&store_of([&four_nodes.block])))
        .unwrap_err()
        .to_string();
    assert!(e.contains(KEY) && e.contains("0x0a"), "{e}");
}

#[test]
fn a_resource_that_is_not_a_section_block_is_left_as_it_is() {
    let s = structure_section();
    let mut xbox = geometry_tag(&SBSP_INSTANCE, &s, 0);
    let other = vec![0x5a; s.block.len()];
    if let Body::Tree(t) = &mut xbox.body {
        t.raws[0] = local(&other);
    }
    let out = to_vista_mcc(&xbox, VistaMccKind::Vista, &mut reader(&store_of([&other]))).unwrap();
    assert_eq!((out.tag, out.made.len()), (xbox, 0));
}

/// A decorator cache block's geometry info: the element is the block info
/// (raw pointer at `+0`, resource table at `+0x10`).
const SBSP_DECORATORS: Place = Place {
    group: b"sbsp",
    root: 0x23c,
    block: 0x234,
    element: 0x2c,
    raw: 0,
};

/// A decorator cache block section (`0x88` bytes) with its decal vertices
/// in a stream whose descriptor is the field `+0x18` itself.
fn decorator_section() -> EncodedSection {
    let mut section = vec![0u8; 0x88];
    section[0x18] = 0x35;
    section[0x19] = 20;
    let row = |x: f32, u: i16| {
        [
            bytes_of(&[x, -x, 0.5], f32::to_le_bytes),
            bytes_of(&[u, 32767], i16::to_le_bytes),
            vec![9, 8, 7, 0],
        ]
        .concat()
    };
    let resources = vec![
        ResourceData {
            kind: ResourceKind::Block,
            unknown_1: 2,
            field: 0x10,
            secondary: 2,
            declared_size: 6,
            bytes: Some(bytes_of(&[0u16, 1, 0], u16::to_le_bytes)),
        },
        ResourceData {
            kind: ResourceKind::VertexBuffer,
            unknown_1: 2,
            field: 0x18,
            secondary: vista_mcc_geometry::INLINE_DESCRIPTOR,
            declared_size: 40,
            bytes: Some([row(1.0, 0), row(-3.0, 16384)].concat()),
        },
    ];
    let layout = SectionLayout {
        section_size: 0x88,
        parts: None,
        part_stride: 0,
        subparts: None,
        subpart_stride: 0,
        subparts_tile_indices: false,
        indices: None,
        vertex_buffers: 0,
        descriptor_stride: 0x20,
    };
    encode_section(&layout, &SectionData::new(section, resources)).unwrap()
}

#[test]
fn decorator_geometry_with_an_inline_descriptor_goes_to_vista_and_back() {
    let s = decorator_section();
    let xbox = geometry_tag(&SBSP_DECORATORS, &s, 0);
    let pc = to_vista_mcc(&xbox, VistaMccKind::Vista, &mut reader(&store_of([&s.block]))).unwrap();
    let want = vista_mcc_geometry::to_vista_mcc(&s).unwrap();
    assert_eq!(pc.made.len(), 1);
    assert_eq!(pc.made[0].1, want.block, "the Vista block");
    let kinds: Vec<VistaMccVertexKind> = vista_mcc_geometry::vista_mcc_streams(&want).unwrap().iter().map(|s| s.kind).collect();
    assert_eq!(kinds, [VistaMccVertexKind::DecalVertex]);
    let made = store_of(pc.made.iter().map(|(_, b)| b));
    let back = to_xbox(&pc.tag, VistaMccKind::Vista, &mut reader(&made)).unwrap();
    assert_eq!(back.tag, xbox, "the tree comes back");
    assert_eq!(back.made[0].1, s.block, "the Xbox block comes back");
}

/// A water section (`0x44` bytes) of `n` vertices: u16 `indices` at `+0x20`
/// and float positions in the stream at `+0x38`.
fn water_section(indices: &[u16], n: usize) -> EncodedSection {
    let res = |kind, field, secondary, bytes: Vec<u8>| ResourceData {
        kind,
        unknown_1: 2,
        field,
        secondary,
        declared_size: bytes.len() as u32,
        bytes: Some(bytes),
    };
    let mut descriptor = vec![0u8; 0x20];
    descriptor[0] = 0x01;
    descriptor[1] = 12;
    let positions: Vec<f32> = (0..n).flat_map(|i| [i as f32, 0.5 * i as f32, 0.0]).collect();
    let resources = vec![
        res(ResourceKind::Block, 0x20, 2, bytes_of(indices, u16::to_le_bytes)),
        res(ResourceKind::Block, 0x38, 0x20, descriptor),
        res(ResourceKind::VertexBuffer, 0x38, 0, bytes_of(&positions, f32::to_le_bytes)),
    ];
    encode_section(&STRUCTURE_SECTION, &SectionData::new(vec![0; 0x44], resources)).unwrap()
}

/// The u16 indices of a section's block at `+0x20` and the count its
/// struct holds there.
fn water_indices(s: &EncodedSection) -> (Vec<u16>, u32) {
    let r = s.resources.iter().find(|r| r.kind == ResourceKind::Block && r.field_offset == 0x20).unwrap();
    let at = 8 + s.section_size as usize + r.offset.unwrap() as usize;
    let ix = s.block[at..at + r.size as usize].chunks_exact(2).map(|c| half(c, 0)).collect();
    (ix, word(&s.block, 8 + 0x20))
}

#[test]
fn water_quads_become_vista_triangles_and_come_back() {
    // Two quads of an invented 3 by 2 grid.
    let quads = [0u16, 3, 4, 1, 1, 4, 5, 2];
    let s = water_section(&quads, 6);
    let xbox = geometry_tag(&SBSP_WATER, &s, 0);
    let pc = to_vista_mcc(&xbox, VistaMccKind::Vista, &mut reader(&store_of([&s.block]))).unwrap();
    let want = vista_mcc_geometry::water_to_vista_mcc(&s).unwrap();
    assert_eq!(pc.made.len(), 1);
    assert_eq!(pc.made[0].1, want.block, "the Vista block");
    assert_eq!(water_indices(&want), (vec![0, 3, 1, 1, 3, 4, 1, 4, 2, 2, 4, 5], 12));
    let made = store_of(pc.made.iter().map(|(_, b)| b));
    let back = to_xbox(&pc.tag, VistaMccKind::Vista, &mut reader(&made)).unwrap();
    assert_eq!(back.tag, xbox, "the tree comes back");
    assert_eq!(back.made[0].1, s.block, "the Xbox block comes back");
    assert_eq!(water_indices(&s), (quads.to_vec(), 8));
}

#[test]
fn indices_outside_a_water_definition_are_left_as_they_are() {
    let quads = [0u16, 3, 4, 1, 1, 4, 5, 2];
    let s = water_section(&quads, 6);
    let xbox = geometry_tag(&SBSP_INSTANCE, &s, 0);
    // Float positions are the same bytes on both sides, so nothing changes.
    let pc = to_vista_mcc(&xbox, VistaMccKind::Vista, &mut reader(&store_of([&s.block]))).unwrap();
    assert_eq!((pc.tag, pc.made.len()), (xbox, 0));
    assert_eq!(water_indices(&vista_mcc_geometry::to_vista_mcc(&s).unwrap()), (quads.to_vec(), 8));
}

/// An invented palette: entry `i` is `0xff000000 | i * step`.
fn ramp(step: u32) -> [u32; 256] {
    std::array::from_fn(|i| 0xff00_0000 | ((i as u32) * step))
}

/// An `ltmp` of one group naming the test bitmap, with `palettes` and the
/// cluster and instance render infos `(page, palette)`.
fn lightmap_tag(palettes: &[[u32; 256]], clusters: &[(i16, i8)], instances: &[(i16, i8)]) -> LooseTag {
    let mut root = node(0x104, 1, vec![(0x80, Value::Block(1))]);
    put32(&mut root.bytes, 0x80, 1);
    let bitmap = TagKey::new(FourCC(*b"bitm"), KEY);
    let mut group = node(
        0x68,
        1,
        vec![
            (0x8, Value::Block(2)),
            (0x1c, Value::Ref(bitmap)),
            (0x28, Value::Block(3)),
            (0x48, Value::Block(4)),
        ],
    );
    put32(&mut group.bytes, 0x8, palettes.len() as u32);
    put32(&mut group.bytes, 0x28, clusters.len() as u32);
    put32(&mut group.bytes, 0x48, instances.len() as u32);
    let mut table = node(0x400, palettes.len() as u32, Vec::new());
    table.bytes = palettes.iter().flatten().flat_map(|w| w.to_le_bytes()).collect();
    let infos = |list: &[(i16, i8)]| {
        let mut n = node(4, list.len() as u32, Vec::new());
        n.bytes = list.iter().flat_map(|&(page, palette)| {
            let p = page.to_le_bytes();
            [p[0], p[1], palette as u8, 0]
        }).collect();
        n
    };
    tag(b"ltmp", vec![root, group, table, infos(clusters), infos(instances)], Vec::new())
}

/// A Vista lightmap bitmap of 2x2 `A8R8G8B8` pages, each LOD 0 packed.
fn vista_lightmap(pages: &[[u32; 4]]) -> (LooseTag, HashMap<[u8; 32], Vec<u8>>) {
    let images: Vec<(Image, Vec<u8>)> = pages
        .iter()
        .map(|texels| {
            let pixels: Vec<u8> = texels.iter().flat_map(|t| t.to_le_bytes()).collect();
            let image = Image {
                width: 2,
                height: 2,
                depth: 1,
                kind: TextureKind::D2,
                format: PixelFormat::Argb8888,
                mip_count: 0,
                flags: 0x201,
                pixels: Vec::new(),
            };
            (image, vista_mcc_bitmap::pack_vista(&pixels))
        })
        .collect();
    let store = store_of(images.iter().map(|(_, p)| p));
    (bitmap(&images), store)
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes.as_chunks::<4>().0.iter().map(|t| u32::from_le_bytes(*t)).collect()
}

#[test]
fn lightmap_pages_pair_each_page_with_its_palettes() {
    let (grey, red) = (ramp(0x0001_0101), ramp(0x0001_0000));
    // Page 0: palette 1 twice; page 1: palette -1; page 2: palettes 0
    // then 1; an unlit info (page -1).
    let ltmp = lightmap_tag(&[grey, red], &[(0, 1), (1, -1), (2, 0)], &[(0, 1), (-1, -1), (2, 1)]);
    let found = lightmap_pages(&ltmp).unwrap();
    assert_eq!(found.len(), 1);
    let (bitmap, pages) = &found[0];
    assert_eq!(*bitmap, TagKey::new(FourCC(*b"bitm"), KEY));
    let named = |page: u16| pages.palettes.get(&page).map(|v| v.iter().map(|p| (p.group, p.index)).collect::<Vec<_>>());
    assert_eq!(named(0), Some(vec![(0, 1)]), "a palette named twice is listed once");
    assert_eq!(named(1), None);
    assert_eq!(named(2), Some(vec![(0, 0), (0, 1)]), "first named first");
    assert_eq!(*pages.palettes[&0][0].colours, red);
    assert_eq!(pages.colour.iter().copied().collect::<Vec<_>>(), [1]);
}

#[test]
fn a_render_info_past_the_palettes_is_refused() {
    let e = lightmap_pages(&lightmap_tag(&[ramp(1)], &[(0, 3)], &[])).unwrap_err().to_string();
    assert!(e.contains(KEY) && e.contains("palette 3 of 1"), "{e}");
}

#[test]
fn vista_lightmap_pages_become_p8_through_their_palettes() {
    let (grey, red) = (ramp(0x0001_0101), ramp(0x0001_0000));
    let ltmp = lightmap_tag(&[grey, red], &[(0, 1), (1, -1), (2, 0)], &[(2, 1)]);
    let pages = lightmap_pages(&ltmp).unwrap().remove(0).1;
    let (vista, store) = vista_lightmap(&[
        [red[10], red[20], red[30], red[40]],
        [0xff12_3456; 4],
        [grey[1], grey[2], grey[3], 0x0080_8040],
        [grey[9]; 4],
    ]);
    let x = to_xbox_with_lightmap(&vista, VistaMccKind::Vista, Some(&pages), &mut reader(&store)).unwrap();
    let t = tree(&x.tag);
    let element = |i: usize| &t.nodes[1].bytes[i * 0x74..][..0x74];
    // Page 0: P8, Xbox flags, the indices of its entries.
    assert_eq!(half(element(0), 0xc), vista_mcc_bitmap::format_id(PixelFormat::P8));
    assert_eq!(half(element(0), 0xe), 0x1209);
    let page0 = x.made.iter().find(|(r, _)| *r == t.raws[0]).unwrap();
    assert_eq!(&page0.1[..4], [10, 20, 30, 40], "2x2 swizzled reads row-major");
    assert_eq!(word(element(0), 0x34), page0.1.len() as u32);
    // Page 1 (palette -1) and page 3 (named by nothing) stay 32-bit.
    assert_eq!(half(element(1), 0xc), vista_mcc_bitmap::format_id(PixelFormat::Argb8888));
    assert_eq!(half(element(3), 0xc), vista_mcc_bitmap::format_id(PixelFormat::Argb8888));
    assert_eq!(half(element(2), 0xc), vista_mcc_bitmap::format_id(PixelFormat::P8));
    let how: Vec<(u32, bool)> = x.pages.iter().map(|p| (p.image, p.approximated())).collect();
    assert_eq!(how, [(0, false), (1, false), (2, true), (3, true)]);
    assert!(matches!(x.pages[1].how, PageHow::Colour));
    assert!(matches!(x.pages[3].how, PageHow::Unnamed));
    let PageHow::Palette { group: 0, index: 0, fit, others: 1 } = x.pages[2].how else {
        panic!("page 2: {:?}", x.pages[2].how)
    };
    assert_eq!((fit.texels, fit.exact, fit.translucent), (4, 3, 1));
}

#[test]
fn p8_lightmap_pages_go_back_to_vista_through_the_same_palette() {
    let (grey, red) = (ramp(0x0001_0101), ramp(0x0001_0000));
    let ltmp = lightmap_tag(&[grey, red], &[(0, 1), (1, -1)], &[]);
    let pages = lightmap_pages(&ltmp).unwrap().remove(0).1;
    let texels = [red[10], red[20], red[30], red[40]];
    let (vista, store) = vista_lightmap(&[texels]);
    let x = to_xbox_with_lightmap(&vista, VistaMccKind::Vista, Some(&pages), &mut reader(&store)).unwrap();
    let made = store_of(x.made.iter().map(|(_, b)| b));
    let pc = to_vista_mcc_with_palettes(&x.tag, VistaMccKind::Vista, None, Some(&pages), &mut reader(&made)).unwrap();
    let e = &tree(&pc.tag).nodes[1].bytes[..0x74];
    assert_eq!(half(e, 0xc), vista_mcc_bitmap::format_id(PixelFormat::Argb8888));
    assert_eq!(half(e, 0xe), 0x201, "Vista's lightmap flags");
    assert_eq!(words(&vista_mcc_bitmap::unpack_vista(&pc.made[0].1).unwrap()), texels);
    assert_eq!(word(e, 0x34), pc.made[0].1.len() as u32);
    // Without the palettes the P8 page is refused, as any P8 image is.
    assert!(to_vista_mcc(&x.tag, VistaMccKind::Vista, &mut reader(&made)).is_err());
    assert!(pc.approximated.is_empty(), "{:?}", pc.approximated);
    // With the scene palette given too, the page still takes its own
    // palette and is not the plain-P8 approximation.
    let scene = ramp(0x0000_0101);
    let both = to_vista_mcc_with_palettes(&x.tag, VistaMccKind::Vista, Some(&scene), Some(&pages), &mut reader(&made)).unwrap();
    assert_eq!(words(&vista_mcc_bitmap::unpack_vista(&both.made[0].1).unwrap()), texels);
    assert!(both.approximated.is_empty(), "{:?}", both.approximated);
}

#[test]
fn a_p8_page_named_with_no_palette_or_two_is_refused_to_vista() {
    let (grey, red) = (ramp(0x0001_0101), ramp(0x0001_0000));
    let (vista, store) = vista_lightmap(&[[grey[1]; 4]]);
    let both = lightmap_pages(&lightmap_tag(&[grey, red], &[(0, 0)], &[])).unwrap().remove(0).1;
    let x = to_xbox_with_lightmap(&vista, VistaMccKind::Vista, Some(&both), &mut reader(&store)).unwrap();
    let made = store_of(x.made.iter().map(|(_, b)| b));
    let two = lightmap_pages(&lightmap_tag(&[grey, red], &[(0, 0), (0, 1)], &[])).unwrap().remove(0).1;
    let e = to_vista_mcc_with_palettes(&x.tag, VistaMccKind::Vista, None, Some(&two), &mut reader(&made)).unwrap_err().to_string();
    assert!(e.contains("2 palettes"), "{e}");
    let none = lightmap_pages(&lightmap_tag(&[grey], &[(5, 0)], &[])).unwrap().remove(0).1;
    let e = to_vista_mcc_with_palettes(&x.tag, VistaMccKind::Vista, None, Some(&none), &mut reader(&made)).unwrap_err().to_string();
    assert!(e.contains("no render info"), "{e}");
}

/// Two section infos (elements 0 and 1 of the instance block) naming one
/// resource table node, as a tree read from a cache file names one node
/// for tables of the same bytes; raws 0 and 1.
fn shared_table_tag(a: &EncodedSection, b: &EncodedSection) -> LooseTag {
    assert_eq!(a.resources, b.resources, "the test's tables are the same bytes");
    let p = &SBSP_INSTANCE;
    let mut root = node(p.root, 1, vec![(p.block, Value::Block(1))]);
    put32(&mut root.bytes, p.block as usize, 2);
    let (r0, r1) = (p.raw, p.element + p.raw);
    let mut info = node(
        p.element,
        2,
        vec![(r0, Value::Raw(0)), (r0 + 0x10, Value::Block(2)), (r1, Value::Raw(1)), (r1 + 0x10, Value::Block(2))],
    );
    for (r, s) in [(r0 as usize, a), (r1 as usize, b)] {
        put32(&mut info.bytes, r + 4, s.block.len() as u32);
        put32(&mut info.bytes, r + 8, s.section_size);
        put32(&mut info.bytes, r + 0xc, s.resource_size);
        put32(&mut info.bytes, r + 0x10, s.resources.len() as u32);
    }
    let mut table = node(0x10, a.resources.len() as u32, Vec::new());
    table.bytes = a.resources.iter().flat_map(BlockResource::encode).collect();
    tag(p.group, vec![root, info, table], vec![local(&a.block), local(&b.block)])
}

/// Element `i`'s section as the tree names it: its block (from `store`)
/// and its own table node, sizes and resources.
fn element_section(t: &LooseTag, i: u32, store: &HashMap<[u8; 32], Vec<u8>>) -> EncodedSection {
    let t = tree(t);
    let at = SBSP_INSTANCE.element * i + SBSP_INSTANCE.raw;
    let info = &t.nodes[1];
    let field = |o: u32| info.fields.iter().find(|(f, _)| *f == o).map(|(_, v)| v.clone());
    let (Some(Value::Raw(r)), Some(Value::Block(n))) = (field(at), field(at + 0x10)) else {
        panic!("element {i} names a raw and a table");
    };
    let table = &t.nodes[n as usize];
    assert_eq!(word(&info.bytes, at as usize + 0x10), table.count, "the table count");
    let resources = table
        .bytes
        .chunks_exact(BlockResource::SIZE)
        .map(|e| {
            let offset = word(e, 0xc);
            BlockResource {
                kind: match e[0] {
                    0 => ResourceKind::Block,
                    1 => ResourceKind::Data,
                    _ => ResourceKind::VertexBuffer,
                },
                unknown_1: e[1],
                unknown_2: half(e, 2),
                field_offset: half(e, 4),
                secondary: half(e, 6),
                size: word(e, 8),
                offset: (offset != u32::MAX).then_some(offset),
            }
        })
        .collect();
    let block = store[&t.raws[r as usize].hash].clone();
    assert_eq!(word(&info.bytes, at as usize + 4) as usize, block.len(), "the block size");
    EncodedSection {
        block,
        resources,
        section_size: word(&info.bytes, at as usize + 8),
        resource_size: word(&info.bytes, at as usize + 0xc),
    }
}

#[test]
fn infos_sharing_a_table_node_each_convert_against_the_table_as_read() {
    // Same stream types and sizes, other vertices: one table, two blocks
    // whose Vista tables are again the same bytes.
    let a = structure_section();
    let b = section(&[
        (0x01, 12, bytes_of(&[7.0f32, 6.0, 5.0, 4.0, 3.0, 2.0], f32::to_le_bytes)),
        (0x18, 8, bytes_of(&[0.5f32, 0.5, 0.0, 1.0], f32::to_le_bytes)),
        (0x1b, 12, frames()),
    ]);
    let xbox = shared_table_tag(&a, &b);
    let pc = to_vista_mcc(&xbox, VistaMccKind::Vista, &mut reader(&store_of([&a.block, &b.block]))).unwrap();
    let made = store_of(pc.made.iter().map(|(_, b)| b));
    for (i, s) in [(0, &a), (1, &b)] {
        let got = element_section(&pc.tag, i, &made);
        assert_eq!(got, vista_mcc_geometry::to_vista_mcc(s).unwrap(), "element {i} reads back as its Vista section");
    }
    assert_eq!(tree(&pc.tag).nodes.len(), 3, "the Vista tables are the same bytes: still one node");
    let back = to_xbox(&pc.tag, VistaMccKind::Vista, &mut reader(&made)).unwrap();
    assert_eq!(back.tag, xbox, "the tree comes back");
}

#[test]
fn infos_sharing_a_table_node_whose_new_tables_differ_get_a_node_each() {
    // One table (one 12-byte stream of two vertices each), but a float
    // position stays 12 bytes a vertex on Vista and a tangent frame
    // becomes 36: the Vista tables differ.
    let a = section(&[(0x01, 12, bytes_of(&[1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0], f32::to_le_bytes))]);
    let b = section(&[(0x1b, 12, frames())]);
    let xbox = shared_table_tag(&a, &b);
    let mut store = store_of([&a.block, &b.block]);
    let pc = to_vista_mcc(&xbox, VistaMccKind::Vista, &mut reader(&store)).unwrap();
    store.extend(store_of(pc.made.iter().map(|(_, b)| b)));
    assert_eq!(tree(&pc.tag).nodes.len(), 4, "element 1 gets a table node of its own");
    for (i, s) in [(0, &a), (1, &b)] {
        let got = element_section(&pc.tag, i, &store);
        assert_eq!(got, vista_mcc_geometry::to_vista_mcc(s).unwrap(), "element {i} reads back as its Vista section");
    }
    let back = to_xbox(&pc.tag, VistaMccKind::Vista, &mut reader(&store)).unwrap();
    store.extend(store_of(back.made.iter().map(|(_, b)| b)));
    for (i, s) in [(0, &a), (1, &b)] {
        assert_eq!(element_section(&back.tag, i, &store), *s, "element {i} comes back to the Xbox");
    }
}

#[test]
fn infos_sharing_a_raw_and_a_table_share_the_new_ones() {
    // Two blocks of the same bytes are one raw in a tree read from a
    // cache file, and their tables one node.
    let a = structure_section();
    let xbox = shared_table_tag(&a, &a);
    let one_raw = {
        let mut t = xbox.clone();
        if let Body::Tree(tree) = &mut t.body {
            tree.raws.truncate(1);
            let at = SBSP_INSTANCE.element + SBSP_INSTANCE.raw;
            for (o, v) in &mut tree.nodes[1].fields {
                if *o == at {
                    *v = Value::Raw(0);
                }
            }
        }
        t
    };
    let mut store = store_of([&a.block]);
    let pc = to_vista_mcc(&one_raw, VistaMccKind::Vista, &mut reader(&store)).unwrap();
    store.extend(store_of(pc.made.iter().map(|(_, b)| b)));
    assert_eq!(tree(&pc.tag).raws.len(), 1, "the same new block: still one raw");
    for i in 0..2 {
        assert_eq!(element_section(&pc.tag, i, &store), vista_mcc_geometry::to_vista_mcc(&a).unwrap());
    }
}
