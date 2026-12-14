//! A Halo 3 structure's portals as Halo 2's, and the link portals that let
//! Halo 2's portal flood reach the extra clusters a full cluster spills
//! into (docs/games/h3/geometry.md, "Visibility").
//!
//! Halo 2's main view draws the clusters its portal flood reaches from the
//! camera's cluster (mode 0, docs/engine/native-render/world/native-visibility.md);
//! the potentially visible set is not read there. A structure with no
//! portals draws only the camera's cluster.

use h1_convert::clusters::{MAX_PORTALS, Portal, Visibility};
use h3_map::tag::Struct;
use tags::collision::{Bsp, Plane};

use crate::structure::{block, floats, int};
use crate::{Result, invalid};

/// How far a portal's vertex may lie off its collision plane.
pub const PLANE_FIT: f32 = 0.01;

/// How far the link box stands outside the world bounds.
pub const LINK_MARGIN: f32 = 16.0;

/// Link portals per extra cluster: the link box's six faces.
pub const LINK_FACES: usize = 6;

/// Halo 3's portals (`cluster_portals`) and each of its `clusters`
/// clusters' portal list (`portals`), checked: a portal joins two clusters
/// there are, its plane is one of the `planes` collision planes, and a
/// list names portals there are.
pub fn read(root: &Struct, clusters: usize, planes: usize) -> Result<(Vec<Portal>, Vec<Vec<u16>>)> {
    let mut portals = Vec::new();
    for (i, p) in block(root, "cluster_portals")?.iter().enumerate() {
        let cluster = |name: &str| -> Result<u16> {
            let c = int(p, name)?;
            u16::try_from(c)
                .ok()
                .filter(|&c| usize::from(c) < clusters)
                .ok_or_else(|| invalid(format!("portal {i}: {name} {c} of {clusters} clusters")))
        };
        let plane = int(p, "plane_index")?;
        let plane = u32::try_from(plane)
            .ok()
            .filter(|&k| (k as usize) < planes)
            .ok_or_else(|| invalid(format!("portal {i}: plane {plane} of {planes}")))?;
        let vertices = block(p, "vertices")?
            .iter()
            .map(|v| floats::<3>(v, "point"))
            .collect::<Result<Vec<_>>>()?;
        portals.push(Portal {
            clusters: [cluster("back_cluster")?, cluster("front_cluster")?],
            plane,
            centroid: floats(p, "centroid")?,
            radius: p
                .float("bounding_radius")
                .ok_or_else(|| invalid(format!("portal {i} has no bounding_radius")))?,
            flags: int(p, "flags")? as u32,
            vertices,
        });
    }
    let mut lists = Vec::with_capacity(clusters);
    for (c, cl) in block(root, "clusters")?.iter().enumerate() {
        let list = block(cl, "portals")?
            .iter()
            .map(|e| {
                let k = int(e, "portal_index")?;
                u16::try_from(k)
                    .ok()
                    .filter(|&k| usize::from(k) < portals.len())
                    .ok_or_else(|| {
                        invalid(format!("cluster {c} names portal {k} of {}", portals.len()))
                    })
            })
            .collect::<Result<_>>()?;
        lists.push(list);
    }
    lists.resize(clusters, Vec::new());
    Ok((portals, lists))
}

/// The polygon's normal by Newell's method, not normalised: it points to
/// the side the polygon winds counter-clockwise seen from.
pub fn newell(points: &[[f32; 3]]) -> [f32; 3] {
    let mut n = [0.0f32; 3];
    for (i, a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    n
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// What [`build`] made.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Built {
    /// The portals and lists the structure writer takes.
    pub visibility: Visibility,
    /// Halo 3 portals whose polygons were turned to wind counter-clockwise
    /// seen from their plane's front.
    pub rewound: usize,
    /// Link portals added for the extra clusters.
    pub links: usize,
}

/// Halo 2's visibility from Halo 3's `portals` and `lists` (of the first
/// `lists.len()` clusters) and `spill_parents`, the cluster each extra
/// cluster after them takes its overflow from.
///
/// Each Halo 3 portal keeps its clusters, plane, sphere, flags and polygon.
/// Every vertex must lie within [`PLANE_FIT`] of its collision plane; the
/// polygon is turned when it winds against the plane, as the flood clips
/// a portal seen from the front in its stored order and one seen from the
/// back reversed.
///
/// An extra cluster has no collision leaf and no portal of its own, so the
/// flood would never reach it. It gets [`LINK_FACES`] link portals from its
/// parent, the faces of the world `bounds` grown by [`LINK_MARGIN`], each
/// facing out: a camera inside the box is behind every face, so the flood
/// crosses a face it sees from the parent (the first cluster) to the extra
/// cluster wherever it reaches the parent. The six planes are appended to
/// `collision`'s planes, which no node or surface names.
pub fn build(
    portals: Vec<Portal>,
    lists: Vec<Vec<u16>>,
    spill_parents: &[u16],
    collision: &mut Bsp,
    bounds: [f32; 6],
) -> Result<Built> {
    let faces = if spill_parents.is_empty() {
        Vec::new()
    } else {
        link_faces(bounds)
    };
    build_with_faces(portals, lists, spill_parents, collision, &faces)
}

pub(crate) type LinkFace = ([f32; 3], f32, Vec<[f32; 3]>);

pub(crate) fn build_with_faces(
    mut portals: Vec<Portal>,
    mut lists: Vec<Vec<u16>>,
    spill_parents: &[u16],
    collision: &mut Bsp,
    faces: &[LinkFace],
) -> Result<Built> {
    let mut rewound = 0;
    for (i, p) in portals.iter_mut().enumerate() {
        let Plane([nx, ny, nz, d]) = *collision.planes.get(p.plane as usize).ok_or_else(|| {
            invalid(format!(
                "portal {i}: plane {} of {}",
                p.plane,
                collision.planes.len()
            ))
        })?;
        let n = [nx, ny, nz];
        if let Some(v) = p
            .vertices
            .iter()
            .find(|v| (dot(n, **v) - d).abs() > PLANE_FIT)
        {
            return Err(invalid(format!(
                "portal {i}: vertex {v:?} is {} off its plane {}",
                dot(n, *v) - d,
                p.plane
            )));
        }
        if p.vertices.len() >= 3 && dot(newell(&p.vertices), n) < 0.0 {
            p.vertices.reverse();
            rewound += 1;
        }
    }
    let source = lists.len();
    let clusters = source + spill_parents.len();
    lists.resize(clusters, Vec::new());
    let mut links = 0;
    if !spill_parents.is_empty() {
        let first = collision.planes.len();
        for (n, d, _) in faces {
            collision.planes.push(Plane([n[0], n[1], n[2], *d]));
        }
        for (k, &parent) in spill_parents.iter().enumerate() {
            let spill = u16::try_from(source + k).map_err(|_| invalid("over 65535 clusters"))?;
            if usize::from(parent) >= source {
                return Err(invalid(format!(
                    "extra cluster {spill}'s parent {parent} of {source}"
                )));
            }
            for (f, (_, _, polygon)) in faces.iter().enumerate() {
                let index =
                    u16::try_from(portals.len()).map_err(|_| invalid("over 65535 portals"))?;
                portals.push(Portal {
                    clusters: [parent, spill],
                    plane: (first + f) as u32,
                    centroid: centre(polygon),
                    radius: radius(polygon),
                    flags: 0,
                    vertices: polygon.clone(),
                });
                lists[usize::from(parent)].push(index);
                links += 1;
            }
        }
    }
    if portals.len() > MAX_PORTALS {
        return Err(invalid(format!(
            "{} portals, over Halo 2's {MAX_PORTALS}",
            portals.len()
        )));
    }
    Ok(Built {
        visibility: Visibility {
            portals,
            clusters: lists,
            skies: Vec::new(),
            pvs: Vec::new(),
        },
        rewound,
        links,
    })
}

/// The link box's faces: the outward normal, the plane distance and the
/// quad, counter-clockwise seen from outside.
pub fn link_faces(bounds: [f32; 6]) -> Vec<([f32; 3], f32, Vec<[f32; 3]>)> {
    let lo: [f32; 3] = std::array::from_fn(|a| bounds[2 * a] - LINK_MARGIN);
    let hi: [f32; 3] = std::array::from_fn(|a| bounds[2 * a + 1] + LINK_MARGIN);
    let mut out = Vec::with_capacity(LINK_FACES);
    for a in 0..3 {
        let (u, v) = ((a + 1) % 3, (a + 2) % 3);
        for outward in [false, true] {
            let mut n = [0.0; 3];
            n[a] = if outward { 1.0 } else { -1.0 };
            let at = if outward { hi[a] } else { lo[a] };
            let corner = |cu: f32, cv: f32| {
                let mut p = [0.0; 3];
                p[a] = at;
                p[u] = cu;
                p[v] = cv;
                p
            };
            let mut quad = vec![
                corner(lo[u], lo[v]),
                corner(hi[u], lo[v]),
                corner(hi[u], hi[v]),
                corner(lo[u], hi[v]),
            ];
            if dot(newell(&quad), n) < 0.0 {
                quad.reverse();
            }
            out.push((n, n[a] * at, quad));
        }
    }
    out
}

/// A closed tetrahedron for joined zones that cannot fit a box per spill.
/// Each sign triple is an outward normal before normalization. Its plane
/// contains the three vertices opposite the negated triple. No point in
/// the expanded box can project past the sum of its three half-extents.
pub(crate) fn compact_link_faces(bounds: [f32; 6]) -> [LinkFace; 4] {
    let centre: [f32; 3] = std::array::from_fn(|a| (bounds[2 * a] + bounds[2 * a + 1]) * 0.5);
    let reach: f32 = (0..3)
        .map(|a| (bounds[2 * a + 1] - bounds[2 * a]) * 0.5 + LINK_MARGIN)
        .sum();
    let signs = [[1., 1., 1.], [1., -1., -1.], [-1., 1., -1.], [-1., -1., 1.]];
    let vertices: [[f32; 3]; 4] = signs.map(|s| std::array::from_fn(|a| centre[a] - reach * s[a]));
    std::array::from_fn(|i| {
        let n = signs[i].map(|v| v / 3.0f32.sqrt());
        let mut triangle = vertices.to_vec();
        triangle.remove(i);
        if dot(newell(&triangle), n) < 0.0 {
            triangle.reverse();
        }
        (n, dot(n, triangle[0]), triangle)
    })
}

fn centre(polygon: &[[f32; 3]]) -> [f32; 3] {
    let k = polygon.len().max(1) as f32;
    std::array::from_fn(|a| polygon.iter().map(|p| p[a]).sum::<f32>() / k)
}

fn radius(polygon: &[[f32; 3]]) -> f32 {
    let c = centre(polygon);
    polygon
        .iter()
        .map(|p| {
            dot(
                [p[0] - c[0], p[1] - c[1], p[2] - c[2]],
                [p[0] - c[0], p[1] - c[1], p[2] - c[2]],
            )
            .sqrt()
        })
        .fold(0.0, f32::max)
}
