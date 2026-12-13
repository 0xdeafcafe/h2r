use super::*;
use crate::tests::{above_origin, halo2_globals, invented, iso_path};
use h1_convert::clusters::Portal;
use h1_convert::{collision::locate, query::first_hit};
use h3_map::{TagId, campaign};
use tags::collision::Child;

fn member(index: usize) -> ZoneMember {
    ZoneMember {
        bsp_index: index,
        bsp: TagId(10 + index as u32),
        lighting: TagId(20),
        lightmap_row: 1 - index,
    }
}

fn floor() -> Converted {
    let mut c = invented(above_origin());
    c.visibility.clusters.push(Vec::new());
    c.acoustics.clusters.push([-1; 2]);
    c
}

#[test]
fn two_open_cells_join_across_their_shared_face() {
    let mut a = floor();
    let mut b = floor();
    b.collision.nodes[0].back = Child::Leaf(0);
    b.collision.nodes[0].front = Child::None;
    b.collision.surfaces[0].plane |= 0x8000;
    // The first BSP has a spill cluster. The second source cluster
    // precedes it, so appending the second set of sections would be wrong.
    a.spill_parents.push(0);
    a.sections.push(Default::default());
    a.visibility = crate::visibility::build(vec![], vec![vec![]], &[0], &mut a.collision, a.bounds)
        .unwrap()
        .visibility;
    b.bounds[1] = 5.0;
    a.acoustics.clusters.push([-1; 2]);
    a.cluster_placements.push(Vec::new());
    let portal = Portal {
        clusters: [1, 0],
        plane: 0,
        centroid: [0.5, 0.5, 0.0],
        radius: 1.0,
        flags: 0,
        vertices: a.collision.vertices.iter().map(|v| v.point).collect(),
    };
    let seam = seam::Seam {
        removed: vec![vec![true], vec![true]],
        portals: vec![portal],
    };
    let zone = combine(vec![a, b], vec![member(0), member(1)], seam).unwrap();
    let mut c = zone.structure;
    assert_eq!(c.source_clusters, 2);
    assert_eq!(c.spill_parents, [0]);
    assert_eq!(
        c.visibility.clusters,
        [vec![0, 1, 2, 3, 4, 5, 6], vec![6], vec![]]
    );
    for p in &c.visibility.portals[..6] {
        assert_eq!(p.clusters, [0, 2]);
    }
    assert_eq!(
        c.visibility.portals[1].centroid[0],
        5.0 + crate::visibility::LINK_MARGIN
    );
    assert_eq!(c.sections[1].parts[0].material, 1);
    assert_eq!(c.placements[1].definition, 1);
    assert_eq!(c.cluster_placements[1], [1]);
    cross_instances(&mut c, 1, [[4., 5.]; 3], zone.members[0].placements.clone());
    assert_eq!(c.cluster_placements[1], [1]);
    cross_instances(&mut c, 1, [[0., 1.]; 3], zone.members[0].placements.clone());
    assert_eq!(c.cluster_placements[1], [1, 0]);
    assert_eq!(c.definitions[1].collision.surfaces[0].material, 1);
    assert_ne!(c.checksum, zone.members[0].checksum);
    assert!(c.collision.surfaces.is_empty());
    assert!(c.collision.refs.is_empty());
    let (above, below) = ([0.5, 0.5, 0.5], [0.5, 0.5, -0.5]);
    assert_eq!(locate(&c.collision, above), Some(0));
    assert_eq!(locate(&c.collision, below), Some(1));
    assert_eq!(first_hit(&c.collision, above, below), None);
    assert_eq!(first_hit(&c.collision, below, above), None);
    c.to_store(&halo2_globals()).unwrap();
}

#[test]
fn a_rebased_face_preserves_its_plane_sign_ring_and_leaf_reference() {
    let mut a = floor().collision;
    let mut b = a.clone();
    b.surfaces[0].plane |= 0x8000;
    b.refs[0].plane |= 0x8000;
    let map = collision::append(&mut a, b, &[false], 1).unwrap();
    assert_eq!(map, [Some(1)]);
    assert_eq!(a.leaves[1].first_ref, 1);
    assert_eq!(a.refs[1].node, 0x8001);
    assert_eq!(a.refs[1].plane, 0x8001);
    assert_eq!(a.surfaces[1].plane, 0x8001);
    assert_eq!(a.surface_ring(1), [4, 5, 6, 7]);
    assert_eq!(a.vertices[7].edge, 7);
    assert_eq!(a.edges[7].right_surface, u16::MAX);
    assert!(a.validate(2).is_empty());
}

#[test]
fn breakable_panes_are_local_to_their_source_set_and_member() {
    let decode = |pairs: &[(i16, i16)]| {
        let mut raw: [Vec<u8>; 8] = Default::default();
        for &(set, bit) in pairs {
            let mut row = [0u8; 12];
            row[6..8].copy_from_slice(&set.to_be_bytes());
            row[8..10].copy_from_slice(&bit.to_be_bytes());
            row[10] = 9;
            raw[5].extend(row);
        }
        crate::collision::decode_structure(&raw, |_| Ok(0), &mut Default::default())
    };
    let panes = decode(&[(0, 2), (1, 2), (0, 2), (1, 2)]).unwrap();
    let ids = |b: &tags::collision::Bsp| {
        b.surfaces.iter().map(|s| s.breakable_surface).collect::<Vec<_>>()
    };
    assert_eq!(ids(&panes), [0, 1, 0, 1]);
    let mut out = floor().collision;
    out.surfaces[0].flags |= 8;
    out.surfaces[0].breakable_surface = 0;
    let mut member = out.clone();
    member.surfaces = panes.surfaces;
    collision::append(&mut out, member, &[false; 4], 0).unwrap();
    assert_eq!(ids(&out), [0, 1, 2, 1, 2]);
    assert!(decode(&[(0, -1)]).is_err());
    assert!(decode(&[(-1, 2)]).is_err());
    assert!(decode(&(0..256).map(|set| (set, 1)).collect::<Vec<_>>()).is_err());
    let mut full = floor().collision;
    full.surfaces[0].flags |= 8;
    full.surfaces[0].breakable_surface = 254;
    assert!(collision::append(&mut full, out, &[false; 5], 0).is_err());
}

#[test]
fn discard_only_unused_definitions_and_keep_placement_indices() {
    let mut c = floor();
    let mut scaled = c.definitions[0].scaled(2.0);
    scaled.checksum = 27;
    c.definitions.push(scaled.clone());
    c.scaled_definitions = 1;
    c.placements[0].definition = 1;
    c.placements.push(c.placements[0]);
    let lists = c.cluster_placements.clone();
    compact_definitions(&mut c).unwrap();
    assert_eq!(c.definitions, [scaled]);
    assert_eq!(c.scaled_definitions, 1);
    assert_eq!(c.placements.len(), 2);
    assert!(c.placements.iter().all(|p| p.definition == 0));
    assert_eq!(c.cluster_placements, lists);
    c.placements[0].definition = -1;
    assert!(compact_definitions(&mut c).is_err());
}

#[test]
fn bad_indices_and_oversize_pairs_are_refused() {
    let mut a = floor();
    let mut b = floor();
    a.collision.planes.resize(0x8000, a.collision.planes[0]);
    assert!(collision::append(&mut a.collision, b.collision.clone(), &[false], 0).is_err());
    b.cluster_placements[0][0] = 1;
    let seam = seam::Seam {
        removed: vec![vec![false], vec![false]],
        portals: vec![],
    };
    let e = combine(vec![floor(), b], vec![member(0), member(1)], seam).unwrap_err();
    assert!(e.to_string().contains("cluster placement"), "{e}");
}

#[test]
#[ignore = "reads the upper tower zone from the Halo 3 disc ($H3_ISO)"]
fn disc_citadel_upper_tower_geometry() {
    let Some(path) = iso_path() else {
        return;
    };
    let stem = "100_citadel";
    let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let inventory = campaign::inventory(open().unwrap()).unwrap();
    let entry = inventory.iter().find(|m| m.info.scenario == stem).unwrap();
    let mut set = h3_map::disc::open_set(open, stem).unwrap();
    let mission = campaign::read_mission(&mut set.main, entry).unwrap();
    let zone = 4;
    assert_eq!(mission.zones[zone].name, "set_cell_a_int02");
    let members = mission.zone_members(zone).unwrap();
    let indices: Vec<_> = members.iter().map(|m| m.bsp_index).collect();
    assert_eq!(indices, [3, 4, 8, 9]);
    let prefix = "halo3\\";
    let mut structures = Vec::new();
    for member in members {
        let mut c = crate::structure::convert(&mut set, member.bsp_index, prefix).unwrap();
        c.fogged = false;
        structures.push(c);
    }
    let mut slots = compose_slots(&mut set.main, &mission, zone, prefix, structures).unwrap();
    assert!((0..4).all(|i| slots.iter().any(|s| s.full[i])));
    let globals = crate::materials::globals(
        &halo2_globals(),
        &crate::materials::read_globals(&mut set.main).unwrap(),
    );
    for slot in &mut slots {
        let zone = &mut slot.geometry;
        crate::lighting::zone::convert_for_start(&mut set, zone, stem, prefix, 3).unwrap();
        let c = &zone.structure;
        let pf = c.pathfinding.as_ref().unwrap();
        assert!(pf.validate(Some(c.collision.surfaces.len())).is_empty());
        assert_eq!(pf.sectors.len(), 6235);
        c.to_store(&globals).unwrap();
    }
}

#[test]
#[ignore = "reads disc/halo3.iso (H3_ISO)"]
fn disc_sierra_chief_crater_joins_both_sides() {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let entry = campaign::inventory(open().unwrap())
        .unwrap()
        .into_iter()
        .find(|m| m.info.map_id == 3010)
        .unwrap();
    let mut set = h3_map::disc::open_set(open, &entry.info.scenario).unwrap();
    let mission = campaign::read_mission(&mut set.main, &entry).unwrap();
    let opening = campaign::sierra_117_opening(&set.main, &mission).unwrap();
    let prefix = "halo3\\";
    let source = std::array::from_fn(|i| {
        super::super::convert(&mut set, opening.members[i].bsp_index, prefix).unwrap()
    });
    let [a, b] = &source;
    let before = [a.collision.clone(), b.collision.clone()];
    let expected = a.triangles() + b.triangles();
    let placed: Vec<_> = source
        .iter()
        .flat_map(|c| {
            c.placements.iter().map(|p| {
                let d = &c.definitions[p.definition as usize];
                (d.checksum, d.centre, d.radius, d.collision.vertices.clone())
            })
        })
        .collect();
    let joined = compose(&mut set.main, &mission, opening.zone_index, prefix, source).unwrap();
    assert_eq!(joined.seam_faces, 28);
    assert_eq!(joined.members[0].clusters, 0..11);
    assert_eq!(joined.members[1].clusters, 11..28);
    assert_eq!(joined.members[1].placements, 829..1631);
    let c = &joined.structure;
    assert_eq!(c.definitions.len(), 431);
    assert_eq!(c.placements.len(), placed.len());
    for (p, expected) in c.placements.iter().zip(&placed) {
        let d = &c.definitions[p.definition as usize];
        assert_eq!(
            (d.checksum, d.centre, d.radius, &d.collision.vertices),
            (expected.0, expected.1, expected.2, &expected.3)
        );
    }
    let pf = c.pathfinding.as_ref().unwrap();
    assert_eq!(pf.checksum, c.checksum);
    assert_eq!(pf.sectors.len(), 6749);
    assert_eq!(pf.links.len(), 23208);
    assert_eq!(pf.hints.len(), 851);
    assert_eq!(pf.bsp2d_nodes.len(), 23124);
    assert_eq!(pf.instance_refs.len(), c.placements.len());
    assert!(pf.validate(Some(c.collision.surfaces.len())).is_empty());
    let crossings = pf
        .links
        .iter()
        .filter(|l| l.left_sector < 1906 && l.right_sector >= 1906 && l.right_sector != u16::MAX)
        .count();
    assert_eq!(crossings, 8);
    assert_eq!(c.left_out["navigation object projections"], 26);
    assert_eq!(c.left_out["navigation seam ends left closed"], 11);
    assert_eq!(c.triangles(), expected);
    assert_eq!(c.collision.surfaces.len(), 15452);
    assert_eq!(c.leaf_clusters.len(), 26878);
    for m in &joined.members {
        assert_eq!(m.surfaces.iter().filter(|s| s.is_none()).count(), 28);
        assert!(
            m.clusters
                .clone()
                .any(|i| !c.sections[i].indices.is_empty())
        );
    }
    let p = opening.starts[0].position;
    assert_eq!(c.leaf_clusters[locate(&c.collision, p).unwrap()], 10);
    assert!(
        first_hit(&c.collision, p, [p[0], p[1], p[2] - 1.0]).is_some_and(|d| d > 0.0 && d < 0.1)
    );
    let expected_leaf = |pos| {
        locate(&before[0], pos)
            .or_else(|| locate(&before[1], pos).map(|i| i + before[0].leaves.len()))
    };
    // Exercise both trees away from the seam, including solid cells.
    let mut seed = 987654321_u64;
    for _ in 0..50000 {
        let point = std::array::from_fn(|i| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let t = (seed >> 40) as f32 / 16777216.0;
            let low = c.bounds[i * 2];
            low + t * (c.bounds[i * 2 + 1] - low)
        });
        assert_eq!(
            locate(&c.collision, point),
            expected_leaf(point),
            "{point:?}"
        );
    }
    let mut crossings = 0;
    for portal in c.visibility.portals.iter().rev().take(joined.seam_faces) {
        let plane = c.collision.planes[portal.plane as usize].0;
        let point = |d: f32| std::array::from_fn(|k| portal.centroid[k] + d * plane[k]);
        let [back, front] = [point(-0.001), point(0.001)];
        let mut open = true;
        for pos in [back, front] {
            let expect = expected_leaf(pos);
            assert_eq!(locate(&c.collision, pos), expect);
            open &= expect.is_some();
        }
        if open {
            assert!(first_hit(&c.collision, back, front).is_none());
            assert!(first_hit(&c.collision, front, back).is_none());
            crossings += 1;
        }
    }
    // One triangle's opposite centroid is solid in the source BSP.
    assert_eq!(crossings, 27);
    assert!(c.level_mopp().is_ok());
}

#[test]
fn campaign_writer_attaches_the_checked_graph_to_the_h2_structure() {
    use map::build::FixupKind;
    use tags::pathfinding::{PathfindingData, Ref, SBSP_PATHFINDING_FIELD};
    let mut c = floor();
    c.pathfinding = Some(PathfindingData {
        sectors: vec![],
        links: vec![],
        refs: vec![Ref::NONE],
        bsp2d_nodes: vec![],
        vertices: vec![],
        object_refs: vec![],
        hints: vec![],
        instance_refs: vec![0xffff],
        checksum: c.checksum,
        user_hints: vec![vec![0; PathfindingData::USER_HINTS_SIZE]],
    });
    let written = c.written(&halo2_globals()).unwrap();
    let graph = written
        .root
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { count: 1, child } if f.offset as usize == SBSP_PATHFINDING_FIELD => {
                Some(child)
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(graph.bytes.len(), PathfindingData::SIZE);
    assert_eq!(graph.bytes[0x48..0x4c], c.checksum.to_le_bytes());
    c.to_store(&halo2_globals()).unwrap();
    c.checksum ^= 1;
    assert!(c.written(&halo2_globals()).is_err());
}

#[test]
fn compact_spill_links_cover_the_zone_and_keep_later_seam_planes() {
    let mut a = floor();
    let mut b = floor();
    b.collision.nodes[0].back = Child::Leaf(0);
    b.collision.nodes[0].front = Child::None;
    b.collision.surfaces[0].plane |= 0x8000;
    b.bounds = [-100., 318., -27., 80., -7., 151.];
    // 86 spills and one seam would need 517 portals with six per spill.
    for c in [&mut a, &mut b] {
        for _ in 0..43 {
            c.spill_parents.push(0);
            c.sections.push(Default::default());
            c.acoustics.clusters.push([-1; 2]);
            c.cluster_placements.push(Vec::new());
        }
        c.visibility = crate::visibility::build(
            vec![],
            vec![vec![]],
            &c.spill_parents,
            &mut c.collision,
            c.bounds,
        )
        .unwrap()
        .visibility;
    }
    let second = a.collision.planes.len();
    let plane = b.collision.planes[0];
    let portal = Portal {
        clusters: [1, 0],
        plane: second as u32,
        centroid: [0.5, 0.5, 0.0],
        radius: 1.0,
        flags: 0,
        vertices: b.collision.vertices.iter().map(|v| v.point).collect(),
    };
    let seam = seam::Seam {
        removed: vec![vec![true], vec![true]],
        portals: vec![portal],
    };
    let zone = combine(vec![a, b], vec![member(0), member(1)], seam).unwrap();
    let c = zone.structure;
    assert_eq!(c.collision.planes[second], plane);
    assert_eq!(c.visibility.portals.len(), 4 * 86 + 1);
    assert_eq!(c.visibility.portals.last().unwrap().plane, second as u32);
    for (i, faces) in c.visibility.portals.chunks_exact(4).enumerate() {
        let parent = (i / 43) as u16;
        let mut edges = std::collections::BTreeSet::new();
        for (j, face) in faces.iter().enumerate() {
            assert_eq!(face.clusters, [parent, 2 + i as u16]);
            assert!(c.visibility.clusters[parent as usize].contains(&((4 * i + j) as u16)));
            assert!(c.visibility.clusters[2 + i].is_empty());
            let [x, y, z, d] = c.collision.planes[face.plane as usize].0;
            assert_eq!(face.vertices.len(), 3);
            for k in 0..3 {
                let p = face.vertices[k].map(f32::to_bits);
                let q = face.vertices[(k + 1) % 3].map(f32::to_bits);
                assert!(edges.insert((p, q)));
            }
            for corner in 0usize..8 {
                let [a, b, h] = std::array::from_fn(|k| c.bounds[2 * k + ((corner >> k) & 1)]);
                assert!(x * a + y * b + z * h < d - 1.);
            }
        }
        assert_eq!(edges.len(), 12);
        assert!(edges.iter().all(|&(p, q)| edges.contains(&(q, p))));
    }
}
