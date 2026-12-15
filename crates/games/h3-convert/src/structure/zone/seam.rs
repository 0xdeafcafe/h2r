//! Match authored seam identifiers and opposing surface rings. On Sierra
//! the same seam passes through two clusters on either side, and their
//! cluster mappings are in opposite orders.

use super::super::{Converted, block, floats, int};
use crate::{Result, invalid};
use h1_convert::clusters::Portal;
use h3_map::tag::Struct;

#[derive(Clone)]
pub(super) struct Seam {
    pub removed: Vec<Vec<bool>>,
    pub portals: Vec<Portal>,
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

fn ring(c: &Converted, i: usize) -> Result<Vec<[f32; 3]>> {
    let indices = c.collision.surface_ring(i);
    if indices.len() < 3 {
        return Err(invalid("seam has a degenerate ring"));
    }
    indices
        .into_iter()
        .map(|j| {
            c.collision
                .vertices
                .get(j)
                .map(|v| v.point)
                .ok_or_else(|| invalid("seam vertex missing"))
        })
        .collect()
}

fn reversed(a: &[[f32; 3]], b: &[[f32; 3]]) -> bool {
    // The two sides can round shared vertices independently. Keep the
    // tolerance below the cluster probe offset. The seam ID, unique
    // reversed winding and exact opposing plane are still mandatory.
    const VERTEX_TOLERANCE: f32 = 0.0001;
    a.len() == b.len()
        && (0..b.len()).any(|i| {
            a.iter()
                .enumerate()
                .all(|(j, v)| distance(*v, b[(i + b.len() - j) % b.len()]) <= VERTEX_TOLERANCE)
        })
}

fn faces(root: &Struct, c: &Converted, seam: usize) -> Result<Vec<usize>> {
    let mut faces = Vec::new();
    let materials = block(root, "collision_materials")?;
    for (i, s) in c.collision.surfaces.iter().enumerate() {
        if let Some(mat) = materials.get(s.material as usize)
            && int(mat, "seam_mapping_index")? == seam as i64
        {
            faces.push(i);
        }
    }
    Ok(faces)
}

// A mapping centre can describe an entire cluster, including geometry
// beyond this portal. A narrow face can also have solid space just past
// its centroid. Prefer the unique centre match, then require the opposing
// open cell to identify exactly one authored row when no centre matches.
fn adjoining_cluster(
    si: usize,
    ca: u16,
    centre: [f32; 3],
    rows: &[(i64, [f32; 3])],
    probe: impl FnOnce() -> Option<u16>,
) -> Result<i64> {
    if !centre.into_iter().all(f32::is_finite)
        || rows.iter().any(|(_, p)| !p.iter().all(|v| v.is_finite()))
    {
        return Err(invalid(format!("seam {si}: non-finite cluster centre")));
    }
    let mut exact = rows.iter().filter(|(_, p)| distance(centre, *p) <= 0.001);
    if let Some(&(id, _)) = exact.next() {
        if exact.next().is_some() {
            return Err(invalid(format!(
                "seam {si} cluster {ca}: ambiguous adjoining cluster"
            )));
        }
        return Ok(id);
    }
    let cb = probe().map(i64::from).ok_or_else(|| {
        invalid(format!(
            "seam {si} cluster {ca}: no matching centre or adjoining open cell"
        ))
    })?;
    if rows.iter().filter(|(id, _)| *id == cb).count() != 1 {
        return Err(invalid(format!(
            "seam {si} cluster {ca}: expected one mapping for adjoining cluster {cb}"
        )));
    }
    Ok(cb)
}

pub(super) fn read(roots: [&Struct; 2], [a, b]: [&Converted; 2]) -> Result<Seam> {
    let mut seam = Seam {
        removed: vec![
            vec![false; a.collision.surfaces.len()],
            vec![false; b.collision.surfaces.len()],
        ],
        portals: Vec::new(),
    };
    let rhs = block(roots[1], "seam_identifiers")?;
    for (si, left) in block(roots[0], "seam_identifiers")?.iter().enumerate() {
        let la = block(left, "cluster_mapping")?;
        if la.is_empty() {
            continue;
        }
        let id = left
            .bytes("id")
            .ok_or_else(|| invalid("missing seam identifier"))?;
        let Some(right) = rhs.get(si).filter(|r| r.bytes("id") == Some(id)) else {
            continue;
        };
        let lb = block(right, "cluster_mapping")?;
        if lb.is_empty() {
            continue;
        }
        let rows = lb
            .iter()
            .map(|c| Ok((int(c, "cluster_index")?, floats::<3>(c, "cluster_center")?)))
            .collect::<Result<Vec<_>>>()?;
        let mut other = faces(roots[1], b, si)?;
        let source = faces(roots[0], a, si)?;
        if source.is_empty() || source.len() != other.len() {
            return Err(invalid(format!(
                "seam {si}: {} and {} sides",
                source.len(),
                other.len()
            )));
        }
        for i in source {
            let vertices = ring(a, i)?;
            let mut matches = Vec::new();
            for (k, &j) in other.iter().enumerate() {
                if reversed(&vertices, &ring(b, j)?) {
                    matches.push(k);
                }
            }
            let [k] = matches.as_slice() else {
                return Err(invalid(format!(
                    "seam {si} surface {i}: no unique opposite ring"
                )));
            };
            let j = other.swap_remove(*k);
            let pa = a.collision.surfaces[i].plane;
            let pb = b.collision.surfaces[j].plane;
            let plane = a
                .collision
                .planes
                .get((pa & 0x7fff) as usize)
                .ok_or_else(|| invalid("missing seam plane"))?;
            if pa & 0x8000 == pb & 0x8000
                || Some(plane) != b.collision.planes.get((pb & 0x7fff) as usize)
            {
                return Err(invalid(format!(
                    "seam {si} surface {i}: expected opposite planes"
                )));
            }
            let centroid = std::array::from_fn(|axis| {
                vertices.iter().map(|v| v[axis] as f64).sum::<f64>() as f32 / vertices.len() as f32
            });
            let radius = vertices
                .iter()
                .map(|&v| distance(v, centroid))
                .fold(0.0, f32::max);
            // The exact face centre can round to the solid side.
            let sign = if pa & 0x8000 == 0 { 1.0 } else { -1.0 };
            let inside = |owner: &Converted, side: f32| {
                let point = std::array::from_fn(|k| centroid[k] + side * 0.001 * plane.0[k]);
                h1_convert::collision::locate(&owner.collision, point)
                    .and_then(|l| owner.leaf_clusters.get(l).copied())
            };
            let ca = inside(a, sign)
                .ok_or_else(|| invalid(format!("seam {si} surface {i}: no open cluster")))?;
            let from = la
                .iter()
                .find(|c| c.int("cluster_index") == Some(i64::from(ca)))
                .ok_or_else(|| invalid(format!("seam {si}: missing cluster {ca}")))?;
            let centre = floats::<3>(from, "cluster_center")?;
            let target = adjoining_cluster(si, ca, centre, &rows, || inside(b, -sign))?;
            let cb = usize::try_from(target)
                .ok()
                .filter(|&c| c < b.source_clusters)
                .ok_or_else(|| invalid("invalid opposite seam cluster"))?;
            let cb = (a.source_clusters + cb) as u16;
            let clusters = if sign > 0.0 { [cb, ca] } else { [ca, cb] };
            seam.portals.push(Portal {
                clusters,
                plane: (pa & 0x7fff) as u32,
                centroid,
                radius,
                flags: 0,
                vertices,
            });
            seam.removed[0][i] = true;
            seam.removed[1][j] = true;
        }
    }
    Ok(seam)
}

// A zone can have several neighbours per BSP, or an isolated cinematic
// structure. Pairwise matches name local cluster and plane numbers.
pub(super) fn read_all(roots: &[&Struct], structures: &[Converted]) -> Result<Seam> {
    let mut out = Seam {
        removed: structures
            .iter()
            .map(|s| vec![false; s.collision.surfaces.len()])
            .collect(),
        portals: Vec::new(),
    };
    let mut cluster_base = 0;
    let mut plane_base = 0;
    for (i, a) in structures.iter().enumerate() {
        let mut next_cluster = cluster_base + a.source_clusters;
        for (j, b) in structures.iter().enumerate().skip(i + 1) {
            let pair = read([roots[i], roots[j]], [a, b])?;
            for (member, mask) in [i, j].into_iter().zip(pair.removed) {
                for (used, remove) in out.removed[member].iter_mut().zip(mask) {
                    if *used && remove {
                        return Err(invalid("zone face shares more than one seam"));
                    }
                    *used |= remove;
                }
            }
            for mut portal in pair.portals {
                for id in &mut portal.clusters {
                    let index = usize::from(*id);
                    let base = if index < a.source_clusters {
                        cluster_base
                    } else {
                        next_cluster - a.source_clusters
                    };
                    *id = u16::try_from(base + index)
                        .map_err(|_| invalid("zone seam cluster overflow"))?;
                }
                portal.plane += plane_base as u32;
                out.portals.push(portal);
            }
            next_cluster += b.source_clusters;
        }
        cluster_base += a.source_clusters;
        plane_base += a.collision.planes.len();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::reversed;

    #[test]
    #[allow(clippy::excessive_precision)] // seam coordinates as printed from the source map, kept verbatim
    fn seam_rounding_preserves_winding_and_rejects_a_real_gap() {
        let a = [
            [-71.5036, 92.240936, 4.562813],
            [-71.50115, 92.37802, 4.848945],
            [-71.46684, 92.65595, 4.415326],
        ];
        let mut b = [a[2], a[1], [-71.5036, 92.2409, 4.56281]];
        assert!(reversed(&a, &b));
        assert!(!reversed(&a, &a));
        assert!(!reversed(&a, &b[..2]));
        b[2][1] += 0.001;
        assert!(!reversed(&a, &b));
    }

    #[test]
    fn adjoining_cluster_requires_one_authored_row_or_an_unambiguous_centre() {
        use super::adjoining_cluster;
        let p = [0.; 3];
        let rows = [(2, [0., 6., 0.]), (0, [0., 0.003, 0.])];
        // A centre can belong to the nearest cluster without that cluster
        // owning the other side of this particular polygon.
        assert_eq!(adjoining_cluster(4, 5, p, &rows, || Some(2)).unwrap(), 2);
        assert_eq!(adjoining_cluster(4, 5, p, &rows, || Some(0)).unwrap(), 0);
        assert!(adjoining_cluster(4, 5, p, &rows, || None).is_err());
        assert!(adjoining_cluster(4, 5, p, &rows, || Some(9)).is_err());
        assert!(adjoining_cluster(4, 5, p, &[rows[0]; 2], || Some(2)).is_err());
        assert!(adjoining_cluster(4, 5, p, &[(2, p), (0, p)], || Some(2)).is_err());
        assert!(adjoining_cluster(4, 5, [f32::NAN; 3], &rows, || Some(2)).is_err());
        assert_eq!(
            adjoining_cluster(4, 5, p, &[(2, p)], || panic!("centre resolved")).unwrap(),
            2
        );
    }

    #[test]
    #[ignore = "reads Halo campaign seam pairs from the Halo 3 disc ($H3_ISO)"]
    fn disc_halo_noncoincident_centres_follow_the_opposing_collision_leaf() {
        use h3_map::{campaign, disc};
        let Some(path) = crate::tests::iso_path() else {
            return;
        };
        let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
        let inventory = campaign::inventory(open().unwrap()).unwrap();
        let entry = inventory
            .iter()
            .find(|m| m.info.scenario == "120_halo")
            .unwrap();
        let mut set = disc::open_set(open, "120_halo").unwrap();
        let mission = campaign::read_mission(&mut set.main, entry).unwrap();
        for (i, j, expected) in [
            (2usize, 3usize, vec![(5, 0, 5), (15, 2, 1)]),
            (3, 6, vec![(0, 19, 5), (2, 15, 1)]),
            (8, 9, vec![(0, 9, 2)]),
        ] {
            let [left, right] = [i, j].map(|k| set.main.read_typed(mission.bsps[k].tag).unwrap());
            let [a, b] = [i, j].map(|k| crate::structure::convert(&mut set, k, "halo3\\").unwrap());
            let seam = super::read([&left.root, &right.root], [&a, &b]).unwrap();
            let mut pairs = std::collections::BTreeMap::new();
            for portal in seam.portals {
                let mut ids = portal.clusters;
                ids.sort();
                assert!((ids[0] as usize) < a.source_clusters);
                let other = ids[1] as usize - a.source_clusters;
                *pairs.entry((ids[0], other)).or_insert(0usize) += 1;
            }
            let counts: Vec<_> = pairs.into_iter().map(|((l, r), n)| (l, r, n)).collect();
            assert_eq!(counts, expected, "BSPs {i} and {j}");
        }
    }
}
