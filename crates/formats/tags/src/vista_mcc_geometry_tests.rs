//! The Vista conversion on invented sections of each owner's layout, and
//! one ignored check on the owner's Vista maps. Every byte here is made up.
use super::*;
use crate::bytes::u16_at;
use crate::geometry::{BlockResource, ResourceKind};
use crate::geometry_write::{ResourceData, SectionData, encode_section, pack_normpacked3};
use crate::model::MODEL_SECTION;
use crate::structure::{BUCKET_SECTION, STRUCTURE_SECTION};

/// (type, stride, bytes); `(0, 0, [])` is a zeroed slot with no data.
type Raw = (u8, u8, Vec<u8>);

fn res(kind: ResourceKind, field: u16, secondary: u16, bytes: Vec<u8>) -> ResourceData {
    ResourceData {
        kind,
        unknown_1: 2,
        field,
        secondary,
        declared_size: bytes.len() as u32,
        bytes: Some(bytes),
    }
}

fn s16s(v: &[i16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}
fn f32s(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}
fn u32s(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}
fn floats_of(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32_at(c, 0)).collect()
}

/// The resources a model section carries besides its vertex streams: parts,
/// indices, a node map, a data reference and a skipped entry.
fn model_extras() -> Vec<ResourceData> {
    let mut part = vec![0u8; 0x48];
    part[0] = 2;
    part[8] = 3;
    vec![
        res(ResourceKind::Block, 0, 0x48, part),
        res(ResourceKind::Block, 0x20, 2, s16s(&[0, 1, 2])),
        res(ResourceKind::Data, 0x44, 0xffff, vec![0xa5; 0x13]),
        ResourceData {
            kind: ResourceKind::Block,
            unknown_1: 2,
            field: 0x10,
            secondary: 0x14,
            bytes: None,
            declared_size: 0x28,
        },
        res(ResourceKind::Block, 0x64, 1, vec![3, 1, 4, 1]),
    ]
}

/// A section of `layout` with `extras` and the given vertex streams.
fn section(layout: &SectionLayout, extras: Vec<ResourceData>, streams: &[Raw]) -> EncodedSection {
    let field = layout.vertex_buffers;
    let mut resources = extras;
    let descriptors = streams
        .iter()
        .flat_map(|(t, s, _)| {
            let mut d = [0u8; 0x20];
            d[0] = *t;
            d[1] = *s;
            d
        })
        .collect();
    resources.push(res(ResourceKind::Block, field, 0x20, descriptors));
    for (i, (_, _, bytes)) in streams.iter().enumerate() {
        if !bytes.is_empty() {
            resources.push(res(
                ResourceKind::VertexBuffer,
                field,
                i as u16,
                bytes.clone(),
            ));
        }
    }
    let data = SectionData::new(vec![0; layout.section_size as usize], resources);
    encode_section(layout, &data).expect("invented section encodes")
}

/// Every descriptor's (type, stride) and its vertex bytes (empty for a
/// zeroed slot), checking each length is whole vertices of one count.
fn streams(e: &EncodedSection) -> Vec<Raw> {
    let data = open(e).expect("converted section parses");
    let Some((field, descriptors)) = descriptors(&data).unwrap() else {
        return Vec::new();
    };
    let mut count = None;
    descriptors
        .chunks_exact(0x20)
        .enumerate()
        .map(|(i, d)| {
            assert!(d[2..].iter().all(|&b| b == 0), "descriptor tail kept zero");
            let bytes = data
                .resource(ResourceKind::VertexBuffer, field, i as u16)
                .map(<[u8]>::to_vec)
                .unwrap_or_default();
            if !bytes.is_empty() {
                assert_eq!(
                    bytes.len() % usize::from(d[1]),
                    0,
                    "slot {i}: whole vertices"
                );
                let n = bytes.len() / usize::from(d[1]);
                assert_eq!(*count.get_or_insert(n), n, "slot {i}: one vertex count");
            }
            (d[0], d[1], bytes)
        })
        .collect()
}

/// Every resource but the vertex streams and their descriptors.
fn others(e: &EncodedSection, field: u16) -> Vec<(ResourceKind, u16, u16, Option<Vec<u8>>)> {
    open(e)
        .unwrap()
        .resources
        .into_iter()
        .filter(|r| {
            r.kind != ResourceKind::VertexBuffer
                && !(r.kind == ResourceKind::Block && r.field == field)
        })
        .map(|r| (r.kind, r.field, r.secondary, r.bytes))
        .collect()
}

fn snorm_f(v: i16) -> f32 {
    (f32::from(v) / 32767.0).max(-1.0)
}

static POSITIONS: [i16; 9] = [0, 0, 0, 32767, -32767, 100, -12000, 5000, 32767];

fn frame_words() -> Vec<u32> {
    let v = [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    (0..3)
        .flat_map(|i| (0..3).map(move |k| pack_normpacked3(v[(i + k) % 3])))
        .collect()
}

#[test]
fn a_rigid_model_section_goes_to_floats_and_back() {
    let xbox = section(
        &MODEL_SECTION,
        model_extras(),
        &[
            (0x02, 6, s16s(&POSITIONS)),
            (0x19, 4, s16s(&[0, 0, 32767, -32767, 1234, -4321])),
            (0x1b, 12, u32s(&frame_words())),
        ],
    );
    let pc = to_vista_mcc(&xbox).unwrap();
    let got = streams(&pc);
    assert_eq!(
        got.iter().map(|s| (s.0, s.1)).collect::<Vec<_>>(),
        [(0x01, 12), (0x17, 8), (0x19, 36)]
    );
    let want: Vec<f32> = POSITIONS.iter().map(|&v| snorm_f(v)).collect();
    assert_eq!(floats_of(&got[0].2), want);
    assert_eq!(floats_of(&got[1].2)[2..4], [1.0, -1.0]);
    let frame: Vec<f32> = frame_words()
        .into_iter()
        .flat_map(unpack_normpacked3)
        .collect();
    assert_eq!(floats_of(&got[2].2), frame);
    assert_eq!(others(&pc, 0x38), others(&xbox, 0x38));
    let kinds: Vec<_> = vista_mcc_streams(&pc)
        .unwrap()
        .iter()
        .map(|s| (s.kind, s.count))
        .collect();
    assert_eq!(
        kinds,
        [
            (VistaMccVertexKind::Position, 3),
            (VistaMccVertexKind::Texcoord, 3),
            (VistaMccVertexKind::TangentFrame, 3)
        ]
    );
    // s16 -> s16 / 32767 -> s16 and 11:11:10 -> float -> 11:11:10 are exact.
    assert_eq!(from_vista_mcc(&pc, Packing::from_flags(3)).unwrap(), xbox);
}

#[test]
fn skinned_model_sections_keep_their_nodes_and_weights() {
    let p = |i: usize| &POSITIONS[3 * i..3 * i + 3];
    let one: Vec<u8> = (0..3)
        .flat_map(|i| [s16s(p(i)), vec![7 + i as u8, 0]].concat())
        .collect();
    let two: Vec<u8> = (0..3)
        .flat_map(|i| [s16s(p(i)), vec![0, 0, 2, 5, 200, 55]].concat())
        .collect();
    let three: Vec<u8> = (0..3)
        .flat_map(|i| [s16s(p(i)), vec![1, 2, 3, 100, 100, 55]].concat())
        .collect();
    for (t, s, bytes, vista_mcc_t, vista_mcc_s, tail) in [
        (0x04, 8, one, 0x02, 16, None),
        (0x06, 12, two, 0x04, 20, Some([2, 5, 0, 0, 200, 55, 0, 0])),
        (
            0x08,
            12,
            three,
            0x06,
            20,
            Some([1, 2, 3, 0, 100, 100, 55, 0]),
        ),
    ] {
        let frame = u32s(&frame_words());
        let xbox = section(
            &MODEL_SECTION,
            model_extras(),
            &[(t, s, bytes), (0x19, 4, s16s(&[0; 6])), (0x1b, 12, frame)],
        );
        let pc = to_vista_mcc(&xbox).unwrap();
        let got = streams(&pc);
        assert_eq!((got[0].0, got[0].1), (vista_mcc_t, vista_mcc_s));
        for (i, row) in got[0].2.chunks_exact(usize::from(vista_mcc_s)).enumerate() {
            let want: Vec<f32> = p(i).iter().map(|&v| snorm_f(v)).collect();
            assert_eq!(floats_of(&row[..12]), want);
            match tail {
                None => assert_eq!(row[12..], [7 + i as u8, 0, 0, 0]),
                Some(tail) => assert_eq!(row[12..], tail),
            }
        }
        assert_eq!(others(&pc, 0x38), others(&xbox, 0x38));
        assert_eq!(
            from_vista_mcc(&pc, Packing::from_flags(3)).unwrap(),
            xbox,
            "type {t:#x}"
        );
    }
}

#[test]
fn a_structure_section_converts_its_lightmap_streams() {
    let positions = f32s(&[0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 2.0, 0.0]);
    let uvs = f32s(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
    let lightmap = s16s(&[0, 0, 16384, 32767, 32767, 8]);
    let vectors = u32s(&[
        pack_normpacked3([0.5, 0.0, 0.0]),
        pack_normpacked3([0.0, -0.25, 0.5]),
        0,
    ]);
    let mut part = vec![0u8; 0x48];
    part[2] = 8;
    part[8] = 3;
    let extras = vec![
        res(ResourceKind::Block, 0, 0x48, part),
        res(ResourceKind::Block, 8, 8, s16s(&[0, 3, -1, 0])),
        res(ResourceKind::Block, 0x20, 2, s16s(&[0, 1, 2])),
    ];
    let xbox = section(
        &STRUCTURE_SECTION,
        extras,
        &[
            (0x01, 12, positions.clone()),
            (0x18, 8, uvs.clone()),
            (0x1b, 12, u32s(&frame_words())),
            (0x1f, 4, lightmap),
            (0x30, 4, vectors.clone()),
        ],
    );
    let pc = to_vista_mcc(&xbox).unwrap();
    let got = streams(&pc);
    assert_eq!(
        got.iter().map(|s| (s.0, s.1)).collect::<Vec<_>>(),
        [(0x01, 12), (0x17, 8), (0x19, 36), (0x1d, 8), (0x2f, 12)]
    );
    assert_eq!(got[0].2, positions);
    assert_eq!(got[1].2, uvs);
    assert_eq!(floats_of(&got[3].2)[2..4], [snorm_f(16384), 1.0]);
    let v: Vec<f32> = [
        vectors[0..4].to_vec(),
        vectors[4..8].to_vec(),
        vectors[8..].to_vec(),
    ]
    .iter()
    .flat_map(|w| unpack_normpacked3(u32_at(w, 0)))
    .collect();
    assert_eq!(floats_of(&got[4].2), v);
    assert_eq!(others(&pc, 0x38), others(&xbox, 0x38));
    assert_eq!(from_vista_mcc(&pc, Packing::NONE).unwrap(), xbox);
}

#[test]
fn a_lightmap_bucket_keeps_its_empty_slot() {
    let vectors = u32s(&[pack_normpacked3([0.0, 0.0, 0.75]); 4]);
    let xbox = section(
        &BUCKET_SECTION,
        Vec::new(),
        &[(0x30, 4, vectors), (0, 0, Vec::new())],
    );
    let pc = to_vista_mcc(&xbox).unwrap();
    let got = streams(&pc);
    assert_eq!((got[0].0, got[0].1, got[0].2.len()), (0x2f, 12, 48));
    assert_eq!(got[1], (0, 0, Vec::new()));
    assert_eq!(from_vista_mcc(&pc, Packing::NONE).unwrap(), xbox);
}

#[test]
fn a_lightmap_bucket_colour_gains_a_zero_byte() {
    let vectors = u32s(&[pack_normpacked3([0.0, 0.5, 0.5]); 3]);
    let colours = vec![10, 20, 30, 255, 0, 128, 7, 7, 7];
    let xbox = section(
        &BUCKET_SECTION,
        Vec::new(),
        &[(0x30, 4, vectors), (0x2f, 3, colours)],
    );
    let pc = to_vista_mcc(&xbox).unwrap();
    let got = streams(&pc);
    assert_eq!((got[1].0, got[1].1), (0x2e, 4));
    assert_eq!(got[1].2, [10, 20, 30, 0, 255, 0, 128, 0, 7, 7, 7, 0]);
    assert_eq!(from_vista_mcc(&pc, Packing::NONE).unwrap(), xbox);

    // A fourth byte the Xbox's three cannot carry.
    let mut lit = got[1].2.clone();
    lit[3] = 1;
    let pc = section(
        &BUCKET_SECTION,
        Vec::new(),
        &[(0x2f, 12, got[0].2.clone()), (0x2e, 4, lit)],
    );
    assert!(from_vista_mcc(&pc, Packing::NONE).is_err());
}

/// A decorator cache block's section struct (`0x88` bytes).
const DECORATOR: u32 = 0x88;
/// Its decal and sprite vertex fields, each its own descriptor.
const DECALS: u16 = 0x18;
const SPRITES: u16 = 0x58;

/// A section of `size` bytes with `extras` and streams whose descriptor is
/// the field they patch: `(field, type, stride, bytes)`.
fn inline_section(size: u32, extras: Vec<ResourceData>, streams: &[(u16, u8, u8, Vec<u8>)]) -> EncodedSection {
    let mut section = vec![0; size as usize];
    let mut resources = extras;
    for (field, t, s, bytes) in streams {
        section[usize::from(*field)] = *t;
        section[usize::from(*field) + 1] = *s;
        resources.push(res(ResourceKind::VertexBuffer, *field, INLINE_DESCRIPTOR, bytes.clone()));
    }
    let layout = SectionLayout {
        section_size: size,
        parts: None,
        part_stride: 0,
        subparts: None,
        subpart_stride: 0,
        subparts_tile_indices: false,
        indices: None,
        vertex_buffers: 0,
        descriptor_stride: DESCRIPTOR_STRIDE,
    };
    encode_section(&layout, &SectionData::new(section, resources)).expect("invented section encodes")
}

/// The (type, stride, bytes) of the inline stream at each field.
fn inline_streams(e: &EncodedSection, fields: &[u16]) -> Vec<Raw> {
    let data = open(e).expect("converted section parses");
    fields
        .iter()
        .map(|&f| {
            let at = usize::from(f);
            assert!(data.section[at + 2..at + 0x20].iter().all(|&b| b == 0), "descriptor tail kept zero");
            let bytes = data
                .resource(ResourceKind::VertexBuffer, f, INLINE_DESCRIPTOR)
                .expect("inline stream data")
                .to_vec();
            (data.section[at], data.section[at + 1], bytes)
        })
        .collect()
}

/// The blocks a decorator cache block carries beside its vertex buffers:
/// placements, the decal and sprite vertices in the tag's own form, and
/// their indices.
fn decorator_extras() -> Vec<ResourceData> {
    vec![
        res(ResourceKind::Block, 0, 0x18, vec![0x5a; 0x30]),
        res(ResourceKind::Block, 0x8, 0x20, vec![0x11; 0x40]),
        res(ResourceKind::Block, 0x10, 2, s16s(&[0, 1, 1])),
        res(ResourceKind::Block, 0x48, 0x30, vec![0x22; 0x30]),
        res(ResourceKind::Block, 0x50, 2, s16s(&[0, 0, 0])),
    ]
}

#[test]
fn decorator_decals_and_sprites_convert_through_their_inline_descriptors() {
    let colour = [0x4c, 0x46, 0x42, 0];
    let decal = |p: [f32; 3], uv: [i16; 2]| [f32s(&p), s16s(&uv), colour.to_vec()].concat();
    let decals = [decal([1.0, -2.0, 3.5], [0, 32767]), decal([-7.25, 0.5, 0.0], [16384, 100])].concat();
    let sprite = |p: [f32; 3], a: [f32; 3], b: [f32; 3], uv: [i16; 2]| {
        [f32s(&p), u32s(&[pack_normpacked3(a), pack_normpacked3(b)]), s16s(&uv), colour.to_vec()].concat()
    };
    let sprites = sprite([9.0, 8.0, 7.0], [0.0, -0.25, 0.0], [0.0, 0.0, 1.0], [8000, 32000]);
    let xbox = inline_section(
        DECORATOR,
        decorator_extras(),
        &[(DECALS, 0x35, 20, decals.clone()), (SPRITES, 0x37, 28, sprites.clone())],
    );
    let pc = to_vista_mcc(&xbox).unwrap();
    let got = inline_streams(&pc, &[DECALS, SPRITES]);
    assert_eq!((got[0].0, got[0].1, got[0].2.len()), (0x33, 32, 64));
    assert_eq!((got[1].0, got[1].1, got[1].2.len()), (0x35, 48, 48));
    // Decal: position and colour copied, the coordinate twice.
    let row = &got[0].2[..32];
    assert_eq!(row[..12], decals[..12]);
    assert_eq!(floats_of(&row[12..28]), [0.0, 1.0, 0.0, 1.0]);
    assert_eq!(row[28..], colour);
    // Sprite: the two vectors and the coordinate as floats.
    let row = &got[1].2;
    assert_eq!(row[..12], sprites[..12]);
    let a = unpack_normpacked3(pack_normpacked3([0.0, -0.25, 0.0]));
    assert_eq!(floats_of(&row[12..24]), a);
    assert_eq!(floats_of(&row[24..36]), [0.0, 0.0, 1.0]);
    assert_eq!(floats_of(&row[36..44]), [snorm_f(8000), snorm_f(32000)]);
    assert_eq!(row[44..], colour);
    // Every other resource kept; the counts differ per stream.
    let kept = |e: &EncodedSection| {
        open(e)
            .unwrap()
            .resources
            .into_iter()
            .filter(|r| r.kind != ResourceKind::VertexBuffer)
            .collect::<Vec<_>>()
    };
    assert_eq!(kept(&pc), kept(&xbox));
    let kinds: Vec<_> = vista_mcc_streams(&pc)
        .unwrap()
        .iter()
        .map(|s| (s.field, s.slot, s.kind, s.count))
        .collect();
    assert_eq!(
        kinds,
        [(DECALS, None, VistaMccVertexKind::DecalVertex, 2), (SPRITES, None, VistaMccVertexKind::SpriteVertex, 1)]
    );
    assert_eq!(from_vista_mcc(&pc, Packing::NONE).unwrap(), xbox);
}

#[test]
fn a_decal_whose_second_coordinate_differs_is_refused() {
    let row = [f32s(&[0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 0.25]), vec![1, 2, 3, 0]].concat();
    let pc = inline_section(DECORATOR, decorator_extras(), &[(DECALS, 0x33, 32, row)]);
    assert!(from_vista_mcc(&pc, Packing::NONE).is_err());
    let far = [f32s(&[0.0; 3]), f32s(&[1.5, 0.0, 0.0]), f32s(&[0.0; 3]), f32s(&[0.0; 2]), vec![0; 4]].concat();
    let pc = inline_section(DECORATOR, decorator_extras(), &[(SPRITES, 0x35, 48, far)]);
    assert!(from_vista_mcc(&pc, Packing::NONE).is_err());
}

#[test]
fn a_particle_model_converts_its_inline_stream() {
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let words = u32s(&[
        pack_normpacked3([0.0, 0.0, 1.0]),
        pack_normpacked3([s, s, 0.0]),
        pack_normpacked3([-s, s, 0.0]),
    ]);
    let row = [f32s(&[0.5, -0.25, 2.0]), words, f32s(&[0.75, 1.5])].concat();
    let xbox = inline_section(0x20, Vec::new(), &[(0, 0x3d, 32, [row.clone(), row.clone()].concat())]);
    let pc = to_vista_mcc(&xbox).unwrap();
    let got = inline_streams(&pc, &[0]);
    assert_eq!((got[0].0, got[0].1, got[0].2.len()), (0x3b, 56, 112));
    let v = &got[0].2[..56];
    assert_eq!(v[..12], row[..12]);
    let want: Vec<f32> = (0..3).flat_map(|k| unpack_normpacked3(u32_at(&row, 12 + 4 * k))).collect();
    assert_eq!(floats_of(&v[12..48]), want);
    assert_eq!(v[48..], row[24..]);
    assert_eq!(from_vista_mcc(&pc, Packing::NONE).unwrap(), xbox);
}

#[test]
fn a_decorator_set_converts_its_inline_stream() {
    // Invented rows: position, normal, tangent, bitangent, coordinate.
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let row = |p: [f32; 3], uv: [f32; 2]| {
        let words = u32s(&[
            pack_normpacked3([0.0, s, s]),
            pack_normpacked3([1.0, 0.0, 0.0]),
            pack_normpacked3([0.0, -s, s]),
        ]);
        [f32s(&p), words, f32s(&uv)].concat()
    };
    let rows = [row([1.5, -3.0, 0.25], [0.0, 1.0]), row([-2.0, 4.0, 8.0], [0.375, 2.5])].concat();
    let xbox = inline_section(0x20, Vec::new(), &[(0, 0x33, 32, rows.clone())]);
    let pc = to_vista_mcc(&xbox).unwrap();
    let got = inline_streams(&pc, &[0]);
    assert_eq!((got[0].0, got[0].1, got[0].2.len()), (0x31, 56, 112));
    for (v, x) in got[0].2.chunks_exact(56).zip(rows.chunks_exact(32)) {
        assert_eq!(v[..12], x[..12], "position copied");
        let want: Vec<f32> = (0..3).flat_map(|k| unpack_normpacked3(u32_at(x, 12 + 4 * k))).collect();
        assert_eq!(floats_of(&v[12..48]), want, "vectors unpacked in order");
        assert_eq!(v[48..], x[24..], "coordinate copied");
    }
    let kinds: Vec<_> = vista_mcc_streams(&pc).unwrap().iter().map(|s| (s.field, s.slot, s.kind, s.count)).collect();
    assert_eq!(kinds, [(0, None, VistaMccVertexKind::DecoratorVertex, 2)]);
    assert_eq!(from_vista_mcc(&pc, Packing::NONE).unwrap(), xbox);
    // A vector the Xbox word cannot hold.
    let far = [f32s(&[0.0; 3]), f32s(&[0.0, 1.5, 0.0]), f32s(&[0.0; 6]), f32s(&[0.0; 2])].concat();
    let pc = inline_section(0x20, Vec::new(), &[(0, 0x31, 56, far)]);
    assert!(from_vista_mcc(&pc, Packing::NONE).is_err());
}

#[test]
fn an_inline_descriptor_past_the_section_is_refused() {
    let data = SectionData::new(
        vec![0; 0x20],
        vec![res(ResourceKind::VertexBuffer, 0x10, INLINE_DESCRIPTOR, vec![0; 32])],
    );
    let layout = SectionLayout {
        section_size: 0x20,
        parts: None,
        part_stride: 0,
        subparts: None,
        subpart_stride: 0,
        subparts_tile_indices: false,
        indices: None,
        vertex_buffers: 0,
        descriptor_stride: DESCRIPTOR_STRIDE,
    };
    let block = encode_section(&layout, &data).unwrap();
    assert!(to_vista_mcc(&block).is_err());
    assert!(vista_mcc_streams(&block).is_err());
}

#[test]
fn vista_floats_survive_the_xbox_form_within_a_step() {
    let positions = [0.1234f32, -0.98765, 0.5, 1.0, -1.0, 0.000_01];
    let uvs = [0.25f32, -0.333, 0.9, 0.0001];
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let frame = [
        [0.0f32, 0.0, 1.0, s, s, 0.0, -s, s, 0.0],
        [0.6, 0.0, 0.8, 0.0, 1.0, 0.0, 0.8, 0.0, -0.6],
    ]
    .concat();
    let pc = section(
        &MODEL_SECTION,
        model_extras(),
        &[
            (0x01, 12, f32s(&positions)),
            (0x17, 8, f32s(&uvs)),
            (0x19, 36, f32s(&frame)),
        ],
    );
    let xbox = from_vista_mcc(&pc, Packing::from_flags(3)).unwrap();
    let got = streams(&xbox);
    assert_eq!(
        got.iter().map(|s| (s.0, s.1)).collect::<Vec<_>>(),
        [(0x02, 6), (0x19, 4), (0x1b, 12)]
    );
    assert_eq!(others(&xbox, 0x38), others(&pc, 0x38));
    let back = streams(&to_vista_mcc(&xbox).unwrap());
    let close = |a: &[u8], b: &[f32], step: f32| {
        for (x, y) in floats_of(a).iter().zip(b) {
            assert!((x - y).abs() <= step, "{x} vs {y}");
        }
    };
    close(&back[0].2, &positions, 1.0 / 32767.0);
    close(&back[1].2, &uvs, 1.0 / 32767.0);
    // The 10-bit z field is the coarsest: one step is 1/511.
    close(&back[2].2, &frame, 1.0 / 511.0);

    // Without the compression flags the floats stay floats.
    let plain = from_vista_mcc(&pc, Packing::NONE).unwrap();
    let got = streams(&plain);
    assert_eq!(
        (got[0].0, got[0].1, &got[0].2),
        (0x01, 12, &f32s(&positions))
    );
    assert_eq!((got[1].0, got[1].1, &got[1].2), (0x18, 8, &f32s(&uvs)));
}

#[test]
fn types_without_a_settled_counterpart_are_refused() {
    let model = |t: u8, s: u8, n: usize| {
        section(
            &MODEL_SECTION,
            model_extras(),
            &[(t, s, vec![0; n * usize::from(s)])],
        )
    };
    // Xbox four-node positions, the Halo 3 colour and the decorator set's
    // float vertices (no map here holds them).
    for (t, s) in [(0x0a, 16), (0x2e, 4), (0x32, 56), (0x1b, 8), (0x07, 12)] {
        let err = to_vista_mcc(&model(t, s, 2)).unwrap_err();
        assert!(
            matches!(err, Error::VertexType { platform: "Xbox", type_id, stride } if type_id == t && stride == s),
            "{err}"
        );
    }
    for (t, s) in [(0x2e, 3), (0x08, 20), (0x19, 12), (0x03, 16), (0x31, 32)] {
        let block = model(t, s, 2);
        let err = from_vista_mcc(&block, Packing::from_flags(3)).unwrap_err();
        assert!(
            matches!(err, Error::VertexType { platform: "Vista", type_id, stride } if type_id == t && stride == s),
            "{err}"
        );
        assert!(matches!(vista_mcc_streams(&block), Err(Error::VertexType { .. })));
    }
}

#[test]
fn what_the_xbox_form_cannot_hold_is_refused() {
    let model = |stream: Raw| section(&MODEL_SECTION, model_extras(), &[stream]);
    let one = [f32s(&[0.0, 0.0, 0.0]), vec![3, 0, 0, 0]].concat();
    // Skinned floats outside a compression box.
    assert!(from_vista_mcc(&model((0x02, 16, one)), Packing::NONE).is_err());
    // A third node in a two-node vertex.
    let two = [f32s(&[0.0, 0.0, 0.0]), vec![1, 2, 3, 0, 100, 100, 55, 0]].concat();
    assert!(from_vista_mcc(&model((0x04, 20, two)), Packing::from_flags(3)).is_err());
    // A position outside the box.
    let far = f32s(&[1.5, 0.0, 0.0]);
    assert!(from_vista_mcc(&model((0x01, 12, far)), Packing::from_flags(1)).is_err());
    // A length that is not whole vertices.
    assert!(to_vista_mcc(&model((0x02, 6, vec![0; 8]))).is_err());
}

#[test]
fn a_section_without_vertex_streams_is_unchanged() {
    let data = SectionData::new(
        vec![0; 0x70],
        vec![res(ResourceKind::Block, 0x20, 2, s16s(&[0, 1, 2]))],
    );
    let block = encode_section(&MODEL_SECTION, &data).unwrap();
    assert_eq!(to_vista_mcc(&block).unwrap(), block);
    assert_eq!(from_vista_mcc(&block, Packing::NONE).unwrap(), block);
    assert!(vista_mcc_streams(&block).unwrap().is_empty());
}

/// A 16-byte resource entry read as the decoder reads it.
fn resource(b: &[u8]) -> BlockResource {
    let offset = u32_at(b, 0xc);
    BlockResource {
        kind: match b[0] {
            0 => ResourceKind::Block,
            1 => ResourceKind::Data,
            2 => ResourceKind::VertexBuffer,
            k => panic!("resource kind {k}"),
        },
        unknown_1: b[1],
        unknown_2: u16_at(b, 2),
        field_offset: u16_at(b, 4),
        secondary: u16_at(b, 6),
        size: u32_at(b, 8),
        offset: (offset != u32::MAX).then_some(offset),
    }
}

/// Every render model section with a raw block in each Vista map of the
/// folder `H2_VISTA_MAPS` reads with the Vista kinds, and each stream holds the
/// section's vertex count (`ModeSection +4`) times its stride.
#[test]
#[ignore = "needs the owner's Vista maps"]
fn vista_render_model_sections_read_with_the_vista_mcc_kinds() {
    let dir = std::env::var("H2_VISTA_MAPS").expect("H2_VISTA_MAPS names a folder of Vista maps");
    let mut checked = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "map") {
            continue;
        }
        let map = vista_mcc_map::VistaMccMap::open(&path).unwrap();
        for tag in map.tags() {
            if tag.group != vista_mcc_map::FourCC(*b"mode") || tag.external() {
                continue;
            }
            let root = map.tag_bytes(tag).unwrap().expect("a local tag");
            let (count, address) = (u32_at(root, 0x24), u32_at(root, 0x28));
            for i in 0..count {
                let record = map.memory(address + i * 0x5c, 0x5c).unwrap();
                let info = &record[0x38..0x5c];
                let (raw, size) = (u32_at(info, 0), u32_at(info, 4));
                if raw == u32::MAX || size == 0 {
                    continue;
                }
                let n = u32_at(info, 0x10);
                let table = if n == 0 {
                    &[][..]
                } else {
                    map.memory(u32_at(info, 0x14), n * 16).unwrap()
                };
                let block = EncodedSection {
                    block: map.file_range(raw, size).unwrap().to_vec(),
                    resources: table.chunks_exact(16).map(resource).collect(),
                    section_size: u32_at(info, 8),
                    resource_size: u32_at(info, 0xc),
                };
                let at = format!("{} tag {:?} section {i}", path.display(), tag.id);
                let streams = vista_mcc_streams(&block).unwrap_or_else(|e| panic!("{at}: {e}"));
                assert!(!streams.is_empty(), "{at}: no streams");
                let vertices = usize::from(u16_at(record, 4));
                let data = open(&block).unwrap();
                for s in &streams {
                    let slot = s.slot.unwrap_or_else(|| panic!("{at}: an inline descriptor"));
                    assert_eq!(s.field, 0x38, "{at}: slot {slot}");
                    let bytes = data
                        .resource(ResourceKind::VertexBuffer, 0x38, slot as u16)
                        .unwrap_or_else(|| panic!("{at}: slot {slot} has no data"));
                    assert_eq!(s.count, vertices, "{at}: slot {slot}");
                    assert_eq!(
                        bytes.len(),
                        vertices * usize::from(s.stride),
                        "{at}: slot {slot}"
                    );
                }
                checked += 1;
            }
        }
    }
    assert!(
        checked > 0,
        "no render model section with a raw block in {dir}"
    );
}

#[test]
fn water_quads_and_vista_triangles_are_each_others_inverse() {
    // Two quads of an invented 3 by 2 grid, corners around each quad.
    let quads = [0u16, 3, 4, 1, 1, 4, 5, 2];
    let triangles = quads_to_triangles(&quads).unwrap();
    assert_eq!(triangles, [0, 3, 1, 1, 3, 4, 1, 4, 2, 2, 4, 5]);
    assert_eq!(triangles_to_quads(&triangles).unwrap(), quads);
    assert!(quads_to_triangles(&quads[..6]).is_err(), "not whole quads");
    assert!(triangles_to_quads(&triangles[..9]).is_err(), "not whole pairs");
    // A pair that does not share the diagonal b-d is not a quad.
    let mut apart = triangles.clone();
    apart[4] = 2;
    assert!(triangles_to_quads(&apart).is_err());
}

/// A water section: u16 `indices` at `+0x20` and one float position
/// stream of `n` vertices.
fn water(indices: &[u16], n: usize) -> EncodedSection {
    let positions: Vec<f32> = (0..n).flat_map(|i| [i as f32, 1.0, -0.5 * i as f32]).collect();
    let indices = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
    section(
        &STRUCTURE_SECTION,
        vec![res(ResourceKind::Block, 0x20, 2, indices)],
        &[(0x01, 12, f32s(&positions))],
    )
}

fn index_block(e: &EncodedSection) -> (Vec<u16>, u32) {
    let data = open(e).unwrap();
    let ix = data
        .resource(ResourceKind::Block, WATER_INDICES, 0)
        .unwrap()
        .chunks_exact(2)
        .map(|c| u16_at(c, 0))
        .collect();
    (ix, u32_at(&data.section, usize::from(WATER_INDICES)))
}

#[test]
fn a_water_section_changes_its_indices_and_keeps_its_stream() {
    let quads = [0u16, 3, 4, 1, 1, 4, 5, 2];
    let xbox = water(&quads, 6);
    let pc = water_to_vista_mcc(&xbox).unwrap();
    assert_eq!(
        index_block(&pc),
        (vec![0, 3, 1, 1, 3, 4, 1, 4, 2, 2, 4, 5], 12),
        "six indices a quad, and the struct's count follows"
    );
    assert_eq!(streams(&pc), streams(&xbox), "float positions are copied");
    assert_eq!(water_from_vista_mcc(&pc).unwrap(), xbox);
    // The ordinary conversion leaves indices alone.
    assert_eq!(index_block(&to_vista_mcc(&xbox).unwrap()), (quads.to_vec(), 8));
}

#[test]
fn vista_water_triangles_that_are_not_quads_are_refused() {
    let pc = water(&[0, 3, 1, 1, 4, 3], 6);
    assert!(water_from_vista_mcc(&pc).is_err());
    let odd = water(&[0, 3, 1], 6);
    assert!(water_from_vista_mcc(&odd).is_err());
}
