//! Weights written into invented model sections: a floor quad of four
//! vertices, its bones as each stream keeps them.
use super::*;
use crate::grow::tests::{b16, decode, descriptors, edited, part, res, section};
use crate::grow::{Grown, Options, grow};
use mesh_edit::{MeshOp, WeightsOn};
use tags::geometry::{Compression, GeometryBlockInfo, Section};
use tags::model::MODEL_SECTION;

const BOX: Compression = Compression { position: [-1.0, 1.0, -1.0, 1.0, 0.0, 2.0], texcoord: [0.0, 1.0, 0.0, 1.0] };

/// The quad with position rows of stream `code`: each corner's six bytes,
/// then `bones`. `map` is its node map, when it has one.
fn quad(code: u8, bones: &[u8], map: Option<&[u8]>, centroid: [u8; 4]) -> (Section, GeometryBlockInfo) {
    let mut rows = Vec::new();
    for (x, y) in [(-32767i16, -32767i16), (32767, -32767), (-32767, 32767), (32767, 32767)] {
        for c in [x, y, -32767] {
            rows.extend(c.to_le_bytes());
        }
        rows.extend(bones);
    }
    let mut p = part(6, 0xb, 0);
    p[CENTROID_NODES..CENTROID_WEIGHTS].copy_from_slice(&centroid);
    p[CENTROID_WEIGHTS..CENTROID_WEIGHTS + 4].copy_from_slice(&1.0f32.to_le_bytes());
    let mut resources = vec![
        res(ResourceKind::Block, 0, 0x48, p),
        res(ResourceKind::Block, 8, 8, b16(&[0, 6, 0xffff, 0])),
        res(ResourceKind::Block, 0x20, 2, b16(&[0, 1, 2, 1, 3, 2])),
        res(ResourceKind::Block, 0x38, 0x20, descriptors(&[(code, 6 + bones.len() as u8)])),
    ];
    resources.extend(map.map(|m| res(ResourceKind::Block, NODE_MAP, 1, m.to_vec())));
    resources.push(res(ResourceKind::VertexBuffer, 0x38, 0, rows));
    section(MODEL_SECTION, resources)
}

fn set(weights: &[(u8, f32)], verts: &[u32]) -> MeshOp {
    MeshOp::SetWeights { weights: weights.to_vec(), on: WeightsOn::Verts(verts.to_vec()) }
}

fn weigh(s: &(Section, GeometryBlockInfo), ops: &[MeshOp]) -> (SectionSource, Export) {
    edited(&s.0, &s.1, MODEL_SECTION, Some(&BOX), false, ops)
}

fn grown(src: &SectionSource, e: &Export, skin: &Reskin) -> Grown {
    let o = Options { compression: Some(&BOX), was: None, sky: false, visibility: false, skin: Some(skin), brought: &[] };
    grow(src, e, &o).unwrap()
}

/// Each vertex's bones by the model's numbers and their weights, as the
/// section decodes.
fn follows(s: &Section) -> Vec<Vec<(u8, u8)>> {
    let map = s.block().resource_by_key(ResourceKind::Block, NODE_MAP, 0).unwrap().to_vec();
    let v = s.vertices(Some(&BOX)).unwrap();
    v.node_indices
        .iter()
        .zip(&v.node_weights)
        .map(|(n, w)| {
            let shares = n.iter().zip(w).filter(|(_, w)| **w > 0.0);
            shares.map(|(n, w)| (map[*n as usize], (w * 255.0).round() as u8)).collect()
        })
        .collect()
}

#[test]
fn a_section_on_one_bone_gets_a_stream_and_a_map() {
    let q = quad(0x02, &[], None, [0; 4]);
    let all = MeshOp::SetWeights { weights: vec![(0, 1.0)], on: WeightsOn::All };
    // The section follows bone 6 whole; two corners then follow bone 9.
    let (src, e) = weigh(&q, &[all.clone(), set(&[(1, 1.0)], &[1, 3])]);
    let skin = plan(&src, &[], &[6, 9], &e).unwrap().expect("bones it has no room for");
    assert_eq!((skin.kind, skin.map.as_slice()), (VertexKind::OneNode, &[6, 9][..]));
    let g = grown(&src, &e, &skin);
    let entries = &g.encoded.resources;
    assert_eq!(entries.len(), src.data.resources.len() + 1, "the map is a new resource");
    let back = decode(MODEL_SECTION, &g.encoded);
    assert_eq!(follows(&back), [[(6, 255)], [(9, 255)], [(6, 255)], [(9, 255)]]);
    assert_eq!(back.vertices(Some(&BOX)).unwrap().positions, e.positions);
    let mut record = vec![0; 0x5c];
    record[0] = 1;
    record[0x16] = 2;
    record[0x18] = 1;
    record[0x2c] = 6;
    skin.record(&mut record);
    assert_eq!((record[0], record[0x18], record[0x16]), (2, 2, 0));
    assert_eq!((record[0x14], record[0x15], record[0x24], record[0x25]), (1, 1, 2, 2));
    assert_eq!(record[0x2c..0x2e], [0xff, 0xff]);

    // All on the one bone it already follows is no change.
    let (src, e) = weigh(&q, &[all]);
    assert_eq!(plan(&src, &[], &[6], &e).unwrap(), None);
}

#[test]
fn weights_that_fit_are_written_over_the_old_ones() {
    // Two bones a vertex, all of it on the first.
    let q = quad(0x06, &[0, 0, 0, 0, 255, 0], Some(&[4, 8]), [0; 4]);
    let (src, e) = weigh(&q, &[set(&[(0, 0.5), (1, 0.5)], &[2])]);
    assert_eq!(plan(&src, &[4, 8], &[4, 8], &e).unwrap(), None);
    let mut data = src.data.clone();
    rewrite(&src, &mut data, &e).unwrap();
    assert!(data.keeps_sizes());
    let encoded = tags::geometry_write::encode_section(&MODEL_SECTION, &data).unwrap();
    assert_eq!(encoded.block.len(), src.bytes.len());
    let follows = follows(&decode(MODEL_SECTION, &encoded));
    for v in [0, 1, 3] {
        assert_eq!(follows[v], [(4, 255)]);
    }
    let [(4, a), (8, b)] = follows[2][..] else { panic!("{follows:?}") };
    assert_eq!(u32::from(a) + u32::from(b), 255);
    // The corner's place is not among the bytes that changed.
    assert!(encoded.block.iter().zip(&src.bytes).filter(|(a, b)| a != b).count() <= 4);
}

#[test]
fn more_bones_a_vertex_takes_a_wider_stream_and_the_centroid_follows() {
    let q = quad(0x04, &[1, 0], Some(&[4, 8]), [1, 0, 0, 0]);
    let (src, e) = weigh(&q, &[set(&[(1, 0.4), (2, 0.3), (3, 0.3)], &[0])]);
    let skin = plan(&src, &[4, 8], &[4, 8, 20, 21], &e).unwrap().unwrap();
    // Bone 4 is named by nothing and goes; the others move down.
    assert_eq!((skin.kind, skin.map.as_slice()), (VertexKind::ThreeNodes, &[8, 20, 21][..]));
    let g = grown(&src, &e, &skin);
    assert_eq!(g.encoded.resources.len(), src.data.resources.len());
    let back = decode(MODEL_SECTION, &g.encoded);
    let follows = follows(&back);
    assert_eq!(follows[0].iter().map(|x| x.0).collect::<Vec<_>>(), [8, 20, 21]);
    assert_eq!(follows[1], [(8, 255)]);
    let p = &back.parts[0].raw;
    assert_eq!((p[PART_BONES], p[CENTROID_NODES]), (3, 0));
}

#[test]
fn a_section_past_forty_bones_or_a_map_too_short_is_refused() {
    let q = quad(0x0a, &[0, 0, 0, 1, 2, 3, 100, 100, 50, 5], Some(&[0, 1, 2, 3]), [0; 4]);
    let (src, mut e) = weigh(&q, &[set(&[(4, 1.0)], &[0])]);
    assert!(plan(&src, &[0, 1, 2, 3], &[0, 1, 2, 3], &e).unwrap_err().contains("bone 4"));
    // More vertices than the quad's, each on its own bone.
    let map: Vec<u8> = (0..=MAX_BONES as u8).collect();
    e.positions.resize(map.len(), [0.0; 3]);
    e.skins = map.iter().map(|&n| Some(Skin::rigid(n))).collect();
    assert!(plan(&src, &[0, 1, 2, 3], &map, &e).unwrap_err().contains("41 bones"));
}
