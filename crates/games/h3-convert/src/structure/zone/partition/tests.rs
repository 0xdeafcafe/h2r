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
    relink_spills(&mut c, bounds).unwrap();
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
                relink_spills(c, bounds).unwrap();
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
