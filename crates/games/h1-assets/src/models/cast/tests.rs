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
