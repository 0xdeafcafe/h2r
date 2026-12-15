//! A Halo 3 structure's portals as Halo 2's (docs/games/h3/geometry.md,
//! "Visibility").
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
}

/// Halo 2's visibility from Halo 3's `portals` and `lists`, one per
/// cluster.
///
/// Each Halo 3 portal keeps its clusters, plane, sphere, flags and polygon.
/// Every vertex must lie within [`PLANE_FIT`] of its `collision` plane; the
/// polygon is turned when it winds against the plane, as the flood clips
/// a portal seen from the front in its stored order and one seen from the
/// back reversed.
pub fn build(mut portals: Vec<Portal>, lists: Vec<Vec<u16>>, collision: &Bsp) -> Result<Built> {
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
    })
}
