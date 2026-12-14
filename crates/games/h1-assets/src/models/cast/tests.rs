use super::*;

fn region(name: &str, lods: [i16; 5]) -> h1::Region {
    h1::Region {
        name: name.into(),
        permutations: vec![h1::Permutation {
            name: "default".into(),
            flags: 0,
            lods,
        }],
    }
}

fn model() -> h1::Model {
    h1::Model {
        flags: 0,
        node_list_checksum: 0,
        lod_cutoffs: [0.; 5],
        base_map_scale: [1.; 2],
        markers: vec![],
        nodes: vec![],
        shaders: vec![],
        regions: vec![
            region("body", [0, 0, 3, 2, 1]),
            region("hair", [-1, -1, 5, 5, 4]),
            region("head", [6, 6, 6, 6, 7]),
            region("hg_arm", [-1; 5]),
            region("flag", [-1, -1, -1, -1, 8]),
        ],
        geometries: (0..9)
            .map(|flags| h1::Geometry {
                flags,
                parts: vec![],
            })
            .collect(),
    }
}

#[test]
fn authored_distance_sections_keep_the_face_and_drop_unused_geometry() {
    let mut m = model();
    adapt("brute", &mut m).unwrap();
    assert_eq!(
        m.geometries.iter().map(|g| g.flags).collect::<Vec<_>>(),
        [0, 3, 2, 5, 6, 7, 8]
    );
    let ids = |n: usize| m.regions[n].permutations[0].lods;
    assert_eq!(ids(0), [0, 0, 1, 2, 2]);
    assert_eq!(ids(1), [-1, -1, 3, 3, 3]);
    assert_eq!(ids(2), [4, 4, 4, 4, 5]);
    assert_eq!(ids(3), [-1; 5]);
    assert_eq!(ids(4), [-1, -1, -1, -1, 6]);
}

#[test]
fn drone_keeps_one_close_section_and_rejects_malformed_links() {
    let mut m = model();
    m.regions.truncate(1);
    adapt("bugger", &mut m).unwrap();
    assert_eq!(m.geometries.len(), 3);
    assert_eq!(m.regions[0].permutations[0].lods, [0, 0, 1, 2, 2]);
    m.regions[0].permutations[0].lods[2] = 99;
    assert!(adapt("bugger", &mut m).is_err());
    m.regions[0].permutations[0].lods = [-1; 5];
    assert!(adapt("bugger", &mut m).is_err());
    assert!(adapt("unsupported", &mut m).is_err());
}

#[test]
fn brute_prefers_broad_plates_and_fewer_hair_cards_but_keeps_face_and_hands() {
    let mut m = model();
    m.regions = ["body", "hair", "helmet", "sensors", "sh_armor", "head"]
        .map(|name| region(name, [0, 1, 2, 3, 4]))
        .to_vec();
    adapt("brute", &mut m).unwrap();
    let picks = m
        .regions
        .iter()
        .map(|r| r.permutations[0].lods[4])
        .collect::<Vec<_>>();
    assert_eq!(picks, [3, 2, 4, 3, 3, 4]);
}

#[test]
fn compact_guard_keeps_rank_slots_and_captain_has_one_two_sided_flag() {
    let mut m = model();
    let mut helmet = region("helmet", [3; 5]);
    for (name, id) in [("honor_on", 4), ("tartarus", 7)] {
        helmet.permutations.push(h1::Permutation {
            name: name.into(),
            flags: 0,
            lods: [id; 5],
        });
    }
    m.regions.push(helmet);
    let flag = &mut m.regions[4].permutations[0];
    flag.name = "captain".into();
    flag.lods = [8; 5];
    let tip = h1::Vertex {
        position: [0., 0., 1.],
        normal: [1., 0., 0.],
        tangent: [0., 1., 0.],
        binormal: [0., 0., 1.],
        texcoord: [0.; 2],
        nodes: [7, -1],
        weights: [1., 0.],
    };
    m.geometries[8].parts.push(h1::Part {
        flags: 0,
        shader: 0,
        centroid_nodes: tip.nodes,
        centroid_weights: tip.weights,
        centroid: tip.position,
        vertices: vec![tip],
        strip: vec![],
    });
    adapt("brute", &mut m).unwrap();
    let picks = &m.regions[5].permutations;
    assert_eq!(picks[0].lods, picks[1].lods);
    assert_ne!(picks[1].lods, picks[2].lods);
    let parts = &m.geometries[m.regions[4].permutations[0].lods[4] as usize].parts;
    assert_eq!(parts.len(), 2);
    let cloth = &parts[1];
    assert!(
        cloth
            .vertices
            .iter()
            .all(|v| v.nodes == [7, -1] && v.weights == [1., 0.])
    );
    for panel in cloth.vertices.chunks_exact(8) {
        for i in 0..4 {
            assert_eq!(panel[i].position, panel[i + 4].position);
            assert_eq!(panel[i].normal, panel[i + 4].normal.map(|x| -x));
        }
    }
}
