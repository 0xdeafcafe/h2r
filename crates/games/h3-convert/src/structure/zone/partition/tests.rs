use super::super::{collision, relink_spills, seam};
use super::*;
use crate::tests::{above_origin, invented, iso_path};
use h1_convert::collision::locate;
use tags::collision::{Child, Child2d, Node2d, Node3d, Plane};

// Two copies of a floor, one to either side of x=1. Both the left and
// right subtree need their own horizontal plane and complete 2D tree.
fn floors() -> Converted {
    let mut c = invented(above_origin());
    let mut base = std::mem::take(&mut c.collision);
    base.nodes_2d.push(Node2d {
        plane: [1., 0., 0.5],
        back: Child2d::Surface(0),
        front: Child2d::Surface(0),
    });
    base.refs[0].node = 0;
    let mut other = base.clone();
    for v in &mut other.vertices {
        v.point[0] += 1.;
    }
    other.nodes_2d[0].plane[2] += 1.;
    other.surfaces[0].plane |= 0x8000;
    other.refs[0].plane |= 0x8000;
    collision::append(&mut c.collision, base, &[false], 0).unwrap();
    collision::append(&mut c.collision, other, &[false], 0).unwrap();
    c.collision.planes.push(Plane([1., 0., 0., 1.]));
    c.collision.nodes = vec![
        Node3d {
            plane: 2,
            back: Child::Node(1),
            front: Child::Node(2),
        },
        Node3d {
            plane: 0,
            back: Child::None,
            front: Child::Leaf(0),
        },
        Node3d {
            plane: 1,
            back: Child::None,
            front: Child::Leaf(1),
        },
    ];
    c.source_clusters = 2;
    c.leaf_clusters.push(1);
    c.sections.push(Default::default());
    c.cluster_placements.push(vec![]);
    c.acoustics.clusters = vec![[-1; 2]; 2];
    c.visibility.clusters = vec![vec![]; 2];
    check(&c).unwrap();
    c
}

#[test]
fn whole_slot_is_identity_and_an_uncovered_seam_is_rejected() {
    let c = floors();
    let mut seam = Seam {
        removed: vec![vec![false, true]],
        portals: vec![],
    };
    let mut members = [c];
    let slots = plan(&members, &seam).unwrap();
    assert_eq!(slots.len(), 1);
    assert_eq!(slots[0].full, [true]);
    let before = members[0].collision.clone();
    let maps = apply(&slots[0], &mut members, &mut seam).unwrap();
    assert_eq!(maps[0], [Some(0), Some(1)]);
    assert_eq!(members[0].collision, before);
    let bad = Slot {
        full: vec![false],
        clusters: vec![vec![true, false]],
        corridor: None,
    };
    assert!(apply(&bad, &mut members, &mut seam).is_err());
}

#[test]
fn staging_keeps_split_plane_signed_surface_full_ring_and_spills() {
    let mut c = floors();
    c.spill_parents.push(1);
    c.sections.push(Default::default());
    c.cluster_placements.push(vec![]);
    c.acoustics.clusters.push([-1; 2]);
    c.visibility =
        crate::visibility::build(vec![], vec![vec![]; 2], &[1], &mut c.collision, c.bounds)
            .unwrap()
            .visibility;
    let slot = Slot {
        full: vec![false],
        clusters: vec![vec![false, true]],
        corridor: None,
    };
    let mut seam = Seam {
        removed: vec![vec![false, true]],
        portals: vec![],
    };
    let maps = apply(&slot, std::slice::from_mut(&mut c), &mut seam).unwrap();
    assert_eq!(maps[0], [None, Some(0)]);
    assert_eq!(seam.removed[0], [true]);
    assert_eq!(c.leaf_clusters, [1]);
    let b = &c.collision;
    assert_eq!(locate(b, [0.5, 0.5, 0.1]), None);
    assert_eq!(locate(b, [1.5, 0.5, 0.1]), Some(0));
    assert_eq!(locate(b, [1.5, 0.5, -0.1]), None);
    assert_eq!(b.nodes.len(), 2);
    assert_eq!(b.nodes[0].plane, 1);
    assert_eq!(b.leaves[0].first_ref, 0);
    assert_eq!(b.refs[0].node, 0);
    assert_eq!(b.refs[0].plane, 0x8000);
    assert_eq!(b.nodes_2d[0].front, Child2d::Surface(0));
    assert_eq!(b.surfaces[0].plane, 0x8000);
    assert_eq!(b.surface_ring(0), [0, 1, 2, 3]);
    assert_eq!(b.vertices[0].point, [1., 0., 0.]);
    let bounds = c.bounds;
    relink_spills(&mut c, &crate::visibility::link_faces(bounds)).unwrap();
    check(&c).unwrap();
}

#[test]
#[ignore = "reads both oversized openings from the Halo 3 disc ($H3_ISO)"]
fn disc_partition_preserves_whole_members_and_both_seam_sides() {
    use h3_map::{campaign, disc};
    let Some(path) = iso_path() else { return };
    let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let inventory = campaign::inventory(open().unwrap()).unwrap();
    for (stem, name, n) in [
        ("100_citadel", "set_beach_cin", 2),
        ("120_halo", "120_00_01_02", 3),
    ] {
        let entry = inventory.iter().find(|m| m.info.scenario == stem).unwrap();
        let mut set = disc::open_set(open, stem).unwrap();
        let mission = campaign::read_mission(&mut set.main, entry).unwrap();
        let zone = mission.zones.iter().position(|z| z.name == name).unwrap();
        let members = mission.zone_members(zone).unwrap();
        let mut source = Vec::new();
        let mut roots = Vec::new();
        for member in members {
            roots.push(set.main.read_typed(member.bsp).unwrap().root);
            source.push(crate::structure::convert(&mut set, member.bsp_index, "halo3\\").unwrap());
        }
        let roots: Vec<_> = roots.iter().collect();
        let paired = seam::read_all(&roots, &source).unwrap();
        let slots = plan(&source, &paired).unwrap();
        assert_eq!(slots.len(), n);
        for i in 0..source.len() {
            assert!(slots.iter().any(|slot| slot.full[i]));
        }
        let expected: Vec<Vec<usize>> = if n == 2 {
            vec![vec![0, 4, 5], vec![4], vec![2, 4]]
        } else {
            vec![vec![5], vec![3, 6, 8], vec![8, 10, 14]]
        };
        for slot in slots {
            let mut selected = source.clone();
            let mut seam = seam::read_all(&roots, &source).unwrap();
            let maps = apply(&slot, &mut selected, &mut seam).unwrap();
            for (i, c) in selected.iter_mut().enumerate() {
                let original = &source[i];
                let keep = &slot.clusters[i];
                assert!(expected[i].iter().all(|&k| keep[k]));
                if slot.full[i] {
                    assert_eq!(c.collision, original.collision);
                }
                for (old, &new) in maps[i].iter().enumerate() {
                    if paired.removed[i][old] {
                        assert!(seam.removed[i][new.unwrap()]);
                    }
                    if let Some(new) = new {
                        let ring = |b: &Bsp, s| {
                            b.surface_ring(s)
                                .into_iter()
                                .map(|v| b.vertices[v].point)
                                .collect::<Vec<_>>()
                        };
                        assert_eq!(ring(&original.collision, old), ring(&c.collision, new));
                    }
                }
                let mut seed = 123456789u64;
                for _ in 0..5000 {
                    let p = std::array::from_fn(|k| {
                        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                        let low = c.bounds[k * 2];
                        low + (c.bounds[k * 2 + 1] - low) * ((seed >> 40) as f32 / 16777216.)
                    });
                    let before = locate(&original.collision, p).map(|l| original.leaf_clusters[l]);
                    let after = locate(&c.collision, p).map(|l| c.leaf_clusters[l]);
                    assert_eq!(after, before.filter(|&cluster| keep[cluster as usize]));
                }
                let bounds = c.bounds;
                relink_spills(c, &crate::visibility::link_faces(bounds)).unwrap();
            }
            assert!(fits(selected.iter().zip(&seam.removed).map(|(c, mask)| {
                cost(&c.collision, mask.iter().filter(|&&v| v).count())
            })));
            let mut bsp = Bsp::default();
            for (c, mask) in selected.into_iter().zip(seam.removed) {
                collision::append(&mut bsp, c.collision, &mask, 0).unwrap();
            }
            eprintln!(
                "{stem} home {:?}: {} planes, {} surfaces, {} edges",
                slot.full,
                bsp.planes.len(),
                bsp.surfaces.len(),
                bsp.edges.len()
            );
        }
    }
}

// Two open cells in one crossing cluster. The first face is the seam.
// The other lies beyond the shared margin and still exists in its home.
fn long_crossing() -> Converted {
    let mut c = floors();
    c.leaf_clusters[1] = 0;
    c.collision.planes[2].0[3] = 8.;
    for v in &mut c.collision.vertices[4..] {
        v.point[0] += 7.;
    }
    c.collision.nodes_2d[1].plane[2] += 7.;
    c.bounds[1] = 9.;
    c
}

#[test]
fn corridor_keeps_tangencies_and_rejects_a_gap_or_missing_seam() {
    let mut c = long_crossing();
    let mask = [true, false];
    let tight = cut::select(&c, &mask, &mask, Some(5)).unwrap();
    assert_eq!(tight.clusters, [0]);
    assert_eq!(tight.surfaces, [Some(0), None]);
    assert_eq!(locate(&tight.bsp, [6., 0.5, 0.5]), Some(0));
    // The selected cell extends past the margin, with its original split.
    assert_eq!(locate(&tight.bsp, [7.9, 0.5, 0.5]), Some(0));
    assert_eq!(locate(&tight.bsp, [8., 0.5, 0.5]), None);
    assert!(cut::select(&c, &mask, &[false, false], Some(5)).is_err());
    // At x=1+5 the front child touches the margin and must also survive.
    c.collision.planes[2].0[3] = 6.;
    let both = cut::select(&c, &mask, &mask, Some(5)).unwrap();
    assert_eq!(both.clusters, [0, 0]);
    assert_eq!(locate(&both.bsp, [6., 0.5, 0.5]), Some(1));
    c.leaf_clusters[1] = 1;
    let both = cut::select(&c, &mask, &mask, Some(5)).unwrap();
    assert_eq!(both.clusters, [0, 1]);
    let stale = Slot {
        full: vec![false],
        clusters: vec![mask.to_vec()],
        corridor: Some(5),
    };
    let mut seam = Seam {
        removed: vec![mask.to_vec()],
        portals: vec![],
    };
    assert!(apply(&stale, &mut [c], &mut seam).is_err());
}

#[test]
fn separate_faces_keep_both_crossings_without_the_cells_between_them() {
    let mut c = long_crossing();
    // The two portals are at x=0..1 and x=20..21. Their enclosing box
    // also reaches an unrelated open cell between x=8 and x=14.
    let b = &mut c.collision;
    for vertex in &mut b.vertices[4..] {
        vertex.point[0] += 12.;
    }
    b.nodes_2d[1].plane[2] += 12.;
    b.planes.push(Plane([1., 0., 0., 14.]));
    b.nodes[0].front = Child::Node(3);
    b.nodes.push(Node3d {
        plane: 3,
        back: Child::Leaf(2),
        front: Child::Node(2),
    });
    b.leaves.push(tags::collision::Leaf {
        flags: 0,
        ref_count: 0,
        first_ref: 0xffff,
    });
    c.leaf_clusters.push(0);
    c.bounds[1] = 21.;
    check(&c).unwrap();
    let cut = cut::select(&c, &[true, false], &[true, true], Some(5)).unwrap();
    assert_eq!(cut.surfaces, [Some(0), Some(1)]);
    assert_eq!(locate(&c.collision, [10., 0.5, 0.5]), Some(2));
    assert_eq!(locate(&cut.bsp, [10., 0.5, 0.5]), None);
    for x in [0., 6., 15., 20.] {
        let p = [x, 0.5, 0.5];
        assert_eq!(locate(&cut.bsp, p), locate(&c.collision, p));
    }
}

#[test]
fn only_the_overflowing_home_uses_the_corridor_and_the_limit_is_hard() {
    let mut source = [long_crossing(), floors()];
    let mut seam = Seam {
        removed: vec![vec![true, false]; 2],
        portals: vec![],
    };
    source[1]
        .collision
        .planes
        .resize(0x8000 - 2, Plane([0., 0., 1., 0.]));
    let slots = plan(&source, &seam).unwrap();
    assert_eq!(slots.len(), 2);
    assert_eq!(slots[0].corridor, None);
    assert_eq!(slots[1].corridor, Some(5));
    assert_eq!(slots[1].full, [false, true]);
    let mut selected = source.clone();
    let maps = apply(&slots[1], &mut selected, &mut seam).unwrap();
    assert_eq!(maps[0], [Some(0), None]);
    assert_eq!(selected[1].collision, source[1].collision);
    assert_eq!(
        selected[0].collision.planes.len() + selected[1].collision.planes.len(),
        0x8000
    );
    source[1].collision.planes.push(Plane([0., 0., 1., 0.]));
    let original = Seam {
        removed: vec![vec![true, false]; 2],
        portals: vec![],
    };
    assert!(plan(&source, &original).is_err());
}

#[test]
#[ignore = "reads Tsavo Highway's de crossing from the Halo 3 disc ($H3_ISO)"]
fn disc_tsavo_de_preserves_every_crossing_and_both_complete_homes() {
    tsavo_crossing("de", 23, [None, Some((962, &[7, 9]))]);
}

#[test]
#[ignore = "reads Tsavo Highway's cd crossing from the Halo 3 disc ($H3_ISO)"]
fn disc_tsavo_cd_preserves_every_crossing_and_both_complete_homes() {
    tsavo_crossing(
        "cd",
        68,
        [Some((1199, &[6, 10, 11, 14])), Some((1942, &[0, 2, 4, 6]))],
    );
}

fn tsavo_crossing(name: &str, faces: usize, corridors: [Option<(usize, &[usize])>; 2]) {
    use h3_map::{campaign, disc};
    let Some(path) = iso_path() else { return };
    let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let inventory = campaign::inventory(open().unwrap()).unwrap();
    let entry = inventory
        .iter()
        .find(|m| m.info.scenario == "030_outskirts")
        .unwrap();
    let mut set = disc::open_set(open, "030_outskirts").unwrap();
    let mission = campaign::read_mission(&mut set.main, entry).unwrap();
    let zone = mission.zones.iter().position(|z| z.name == name).unwrap();
    let members = mission.zone_members(zone).unwrap();
    let mut source = Vec::new();
    let mut roots = Vec::new();
    for member in members {
        roots.push(set.main.read_typed(member.bsp).unwrap().root);
        source.push(crate::structure::convert(&mut set, member.bsp_index, "halo3\\").unwrap());
    }
    let paired = seam::read_all(&roots.iter().collect::<Vec<_>>(), &source).unwrap();
    assert_eq!(paired.portals.len(), faces);
    let slots = plan(&source, &paired).unwrap();
    assert_eq!(slots.len(), 2);
    for (home, slot) in slots.iter().enumerate() {
        assert_eq!(slot.corridor, corridors[home].map(|_| 5));
        assert!(slot.full[home]);
        let mut selected = source.clone();
        let mut seam = paired.clone();
        let maps = apply(slot, &mut selected, &mut seam).unwrap();
        assert_eq!(selected[home].collision, source[home].collision);
        for (i, c) in selected.iter().enumerate() {
            let original = &source[i];
            for (face, &paired) in paired.removed[i].iter().enumerate() {
                if !paired {
                    continue;
                }
                let retained = maps[i][face].unwrap();
                assert!(seam.removed[i][retained]);
                let ring = |b: &Bsp, s| {
                    b.surface_ring(s)
                        .into_iter()
                        .map(|v| b.vertices[v].point)
                        .collect::<Vec<_>>()
                };
                assert_eq!(
                    ring(&original.collision, face),
                    ring(&c.collision, retained)
                );
            }
            if slot.corridor.is_some() && i != home {
                let (leaves, clusters) = corridors[home].unwrap();
                assert_eq!(c.leaf_clusters.len(), leaves);
                for (k, &resident) in slot.clusters[i].iter().enumerate() {
                    assert_eq!(resident, clusters.contains(&k));
                    assert_eq!(resident, c.leaf_clusters.contains(&(k as u16)));
                }
                for portal in &paired.portals {
                    for axis in 0..3 {
                        for delta in [-5., -1., -0.001, 0., 0.001, 1., 5.] {
                            let mut point = portal.centroid;
                            point[axis] += delta;
                            let at = |s: &Converted| {
                                locate(&s.collision, point).map(|l| s.leaf_clusters[l])
                            };
                            assert_eq!(at(original), at(c));
                        }
                    }
                }
            }
        }
        let joined =
            super::super::combine(selected, mission.zone_members(zone).unwrap(), seam).unwrap();
        let c = &joined.structure;
        assert_eq!(joined.seam_faces, faces);
        if name == "de" {
            assert_eq!(c.spill_parents.len(), 69);
            assert_eq!(c.visibility.portals.len(), 127 + faces + 4 * 69);
        }
        assert!(c.collision.planes.len() <= 0x8000);
        for portal in &paired.portals {
            let plane = source[0].collision.planes[portal.plane as usize].0;
            for offset in [-0.001, 0.001] {
                let p = std::array::from_fn(|k| portal.centroid[k] + offset * plane[k]);
                let expected = source.iter().enumerate().find_map(|(i, original)| {
                    locate(&original.collision, p).map(|leaf| {
                        joined.members[i].clusters.start + original.leaf_clusters[leaf] as usize
                    })
                });
                assert_eq!(
                    locate(&c.collision, p).map(|l| c.leaf_clusters[l] as usize),
                    expected
                );
            }
        }
    }
}

#[test]
fn corridor_uses_the_widest_fitting_margin_and_keeps_a_two_unit_floor() {
    let mut source = [long_crossing(), floors()];
    let seam = Seam {
        removed: vec![vec![true, false]; 2],
        portals: vec![],
    };
    source[1]
        .collision
        .planes
        .resize(0x8000 - 2, Plane([0., 0., 1., 0.]));
    // The seam ends at x=1. Keeping the second leaf needs an extra plane.
    for (split, margin) in [(5.5, 4), (4.5, 3), (3.5, 2)] {
        source[0].collision.planes[2].0[3] = split;
        let slots = plan(&source, &seam).unwrap();
        assert_eq!(slots[1].corridor, Some(margin));
        let mut selected = source.clone();
        let maps = apply(&slots[1], &mut selected, &mut seam.clone()).unwrap();
        assert_eq!(maps[0], [Some(0), None]);
        assert_eq!(selected[1].collision, source[1].collision);
        assert_eq!(
            locate(&selected[0].collision, [1. + f32::from(margin), 0.5, 0.5]),
            Some(0)
        );
    }
    source[0].collision.planes[2].0[3] = 3.;
    assert!(plan(&source, &seam).is_err());
}

#[test]
#[ignore = "reads Cortana's Prisoner and Reactor crossings from the Halo 3 disc ($H3_ISO)"]
fn disc_cortana_dense_crossings_keep_the_full_home_and_paired_leaves() {
    use h3_map::{campaign, disc};
    let Some(path) = iso_path() else { return };
    let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let inventory = campaign::inventory(open().unwrap()).unwrap();
    let entry = inventory
        .iter()
        .find(|e| e.info.scenario == "110_hc")
        .unwrap();
    let mut set = disc::open_set(open, "110_hc").unwrap();
    let mission = campaign::read_mission(&mut set.main, entry).unwrap();
    for (name, home, other, leaves, surfaces) in [
        ("set_prisoner", 1, 0, 610, 32640),
        ("set_reactor", 0, 1, 629, 32733),
    ] {
        let zone = mission.zones.iter().position(|z| z.name == name).unwrap();
        let members = mission.zone_members(zone).unwrap();
        let mut source = Vec::new();
        let mut roots = Vec::new();
        for member in &members {
            roots.push(set.main.read_typed(member.bsp).unwrap().root);
            source.push(crate::structure::convert(&mut set, member.bsp_index, r"halo3\").unwrap());
        }
        let paired = seam::read_all(&roots.iter().collect::<Vec<_>>(), &source).unwrap();
        let slots = plan(&source, &paired).unwrap();
        assert_eq!(slots.len(), 2);
        let slot = &slots[home];
        assert!(slot.full[home] && slot.full[2]);
        assert_eq!(slot.corridor, Some(2));
        let mut selected = source.clone();
        let mut local = paired.clone();
        let maps = apply(slot, &mut selected, &mut local).unwrap();
        assert_eq!(selected[home].collision, source[home].collision);
        assert_eq!(selected[other].collision.leaves.len(), leaves);
        for (i, mask) in paired.removed.iter().enumerate() {
            for (face, &paired) in mask.iter().enumerate() {
                if paired {
                    assert!(local.removed[i][maps[i][face].unwrap()]);
                }
            }
        }
        for portal in &paired.portals {
            for axis in 0..3 {
                for delta in [-2., -1., -0.001, 0., 0.001, 1., 2.] {
                    let mut p = portal.centroid;
                    p[axis] += delta;
                    let at =
                        |c: &Converted| locate(&c.collision, p).map(|leaf| c.leaf_clusters[leaf]);
                    assert_eq!(at(&source[other]), at(&selected[other]));
                }
            }
        }
        let joined = super::super::combine(selected, members, local).unwrap();
        assert_eq!(joined.structure.collision.surfaces.len(), surfaces);
        assert!(joined.structure.collision.planes.len() <= 0x8000);
    }
}
