//! Retail interiors cut into chunks at their doorways: a structure BSP's
//! clusters are its rooms and its portals the openings between them, so a
//! roofed group of neighbouring clusters about a play space across is a
//! chunk, and each upright portal out of the group a door socket. Two chunks join where their sockets
//! match: the second turned and moved so its socket meets the first's,
//! facing it (docs/apps/studio-director/retail-interiors.md). Nothing here
//! reads a map: the caller hands in the clusters' bounds, the portals and
//! the collision surfaces.

use crate::geom::{V3, cross, dot, newell, sub};

/// A chunk's seed cluster spans at most this much across, wu: a 32 wu play
/// space and its walls; wider clusters are outdoors.
pub const MAX_SPAN: f32 = 48.;
/// A chunk grows from its seed cluster up to this span across, wu: a play
/// space.
pub const CHUNK_SPAN: f32 = 32.;
/// ...and at least this much: a corridor's width.
pub const MIN_SPAN: f32 = 3.;
/// A chunk is roofed when its downward faces cover at least this share of
/// its floor's area.
pub const ROOFED: f32 = 0.6;
/// A portal is a doorway when its normal is at most this far off level.
pub const UPRIGHT_NZ: f32 = 0.35;
/// A doorway's width and height, wu (a wu is about 3 m; retail doors
/// run about 1 to 1.7 wide and 1 to 1.4 high). Wider portals are the open
/// planes between halls, not doors.
pub const DOOR_WIDTH: [f32; 2] = [0.8, 6.];
pub const DOOR_HEIGHT: [f32; 2] = [0.9, 4.];
/// Two sockets match when their widths and heights differ by at most this
/// share of the larger.
pub const MATCH: f32 = 0.15;
/// A chunk's surface has its centroid within this of one of its clusters'
/// bounds...
const MARGIN: f32 = 0.5;
/// ...and its corners within this of the chunk's bounds: collision surfaces
/// are cut on other planes than the clusters, so a wall runs past them.
const REACH: f32 = 2.;

/// A collision surface: its ring (wound counter-clockwise seen from the
/// side it faces), its shader's tag path and its flags.
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    pub ring: Vec<V3>,
    pub shader: Option<String>,
    pub flags: u8,
}

/// A portal between two clusters: its polygon and the clusters on its two
/// sides (`-1` for none).
#[derive(Clone, Debug, PartialEq)]
pub struct Portal {
    pub clusters: [i16; 2],
    pub points: Vec<V3>,
}

/// A door socket: where a doorway of a chunk opens, facing out of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Socket {
    /// The portal's index in its structure.
    pub portal: usize,
    /// The cluster on the other side.
    pub to: i16,
    /// The doorway's centre on its floor: the polygon's centroid in XY and
    /// its lowest corner's height.
    pub at: V3,
    /// Level and unit, pointing out of the chunk.
    pub normal: V3,
    pub width: f32,
    pub height: f32,
}

/// A roofed room of a structure with its door sockets.
#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    /// The structure's clusters it is made of, its seed first.
    pub clusters: Vec<usize>,
    /// `[x0, x1, y0, y1, z0, z1]`.
    pub bounds: [f32; 6],
    pub surfaces: Vec<Surface>,
    pub sockets: Vec<Socket>,
    /// Downward area over upward area.
    pub roofed: f32,
}

/// How a second chunk is placed to join a first: turned by `yaw` about the
/// world Z axis through the origin, then moved by `offset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Join {
    pub yaw: f32,
    pub offset: V3,
}

impl Join {
    pub fn apply(&self, p: V3) -> V3 {
        let (s, c) = self.yaw.sin_cos();
        [
            c * p[0] - s * p[1] + self.offset[0],
            s * p[0] + c * p[1] + self.offset[1],
            p[2] + self.offset[2],
        ]
    }

    pub fn turn(&self, v: V3) -> V3 {
        let (s, c) = self.yaw.sin_cos();
        [c * v[0] - s * v[1], s * v[0] + c * v[1], v[2]]
    }
}

fn unit(v: V3) -> Option<V3> {
    let l = dot(v, v).sqrt();
    (l > 1e-6).then(|| [v[0] / l, v[1] / l, v[2] / l])
}

fn area(ring: &[V3]) -> f32 {
    let n = newell(ring);
    0.5 * dot(n, n).sqrt()
}

fn centroid(ring: &[V3]) -> V3 {
    let k = ring.len().max(1) as f32;
    let s = ring
        .iter()
        .fold([0.; 3], |a, p| [a[0] + p[0], a[1] + p[1], a[2] + p[2]]);
    [s[0] / k, s[1] / k, s[2] / k]
}

/// `portal` as a socket of the chunk whose bounds' centre is `centre`,
/// opening to cluster `to`: `None` unless it is an upright doorway of a door's size.
pub fn socket(index: usize, portal: &Portal, to: i16, centre: V3) -> Option<Socket> {
    let n = unit(newell(&portal.points))?;
    if n[2].abs() > UPRIGHT_NZ {
        return None;
    }
    let mut normal = unit([n[0], n[1], 0.])?;
    let c = centroid(&portal.points);
    if dot(normal, sub(c, centre)) < 0. {
        normal = [-normal[0], -normal[1], 0.];
    }
    let side = [-normal[1], normal[0], 0.];
    let along: Vec<f32> = portal
        .points
        .iter()
        .map(|p| dot(sub(*p, c), side))
        .collect();
    let width = along.iter().cloned().fold(f32::MIN, f32::max)
        - along.iter().cloned().fold(f32::MAX, f32::min);
    let floor = portal.points.iter().map(|p| p[2]).fold(f32::MAX, f32::min);
    let height = portal.points.iter().map(|p| p[2]).fold(f32::MIN, f32::max) - floor;
    let inside = |v: f32, [a, b]: [f32; 2]| (a..=b).contains(&v);
    if !inside(width, DOOR_WIDTH) || !inside(height, DOOR_HEIGHT) {
        return None;
    }
    Some(Socket {
        portal: index,
        to,
        at: [c[0], c[1], floor],
        normal,
        width,
        height,
    })
}

/// The chunks of a structure. Retail rooms are often several clusters (a
/// hall, its alcoves, the pockets in its doorways), so a chunk grows from
/// the widest unclaimed cluster of at most [`MAX_SPAN`] across, taking the
/// neighbours through its portals while the group spans at most
/// [`CHUNK_SPAN`] (or the seed's own span) across. A group of at least
/// [`MIN_SPAN`] that is [`ROOFED`] and has a doorway to outside it is a
/// chunk, with the surfaces centred in its clusters' bounds.
pub fn cut(bounds: &[[f32; 6]], portals: &[Portal], surfaces: &[Surface]) -> Vec<Chunk> {
    let span = |b: &[f32; 6]| (b[1] - b[0]).max(b[3] - b[2]);
    let union = |a: &[f32; 6], b: &[f32; 6]| {
        [
            a[0].min(b[0]),
            a[1].max(b[1]),
            a[2].min(b[2]),
            a[3].max(b[3]),
            a[4].min(b[4]),
            a[5].max(b[5]),
        ]
    };
    let fits = |c: usize| c < bounds.len() && span(&bounds[c]) <= MAX_SPAN;
    let mut neighbours = vec![Vec::new(); bounds.len()];
    for p in portals {
        let [a, b] = p.clusters.map(|c| c as i64);
        if a >= 0 && b >= 0 && a != b && fits(a as usize) && fits(b as usize) {
            neighbours[a as usize].push(b as usize);
            neighbours[b as usize].push(a as usize);
        }
    }
    let mut order: Vec<usize> = (0..bounds.len()).filter(|&c| fits(c)).collect();
    order.sort_by(|&a, &b| {
        span(&bounds[b])
            .total_cmp(&span(&bounds[a]))
            .then(a.cmp(&b))
    });
    let mut claimed = vec![false; bounds.len()];
    let mut out = Vec::new();
    for seed in order {
        if claimed[seed] {
            continue;
        }
        let cap = CHUNK_SPAN.max(span(&bounds[seed]));
        let (mut group, mut b, mut next) = (vec![seed], bounds[seed], 0);
        claimed[seed] = true;
        while next < group.len() {
            for &n in &neighbours[group[next]] {
                let grown = union(&b, &bounds[n]);
                if !claimed[n] && span(&grown) <= cap {
                    claimed[n] = true;
                    group.push(n);
                    b = grown;
                }
            }
            next += 1;
        }
        if span(&b) < MIN_SPAN {
            continue;
        }
        let within = |p: &V3| {
            group.iter().any(|&c| {
                let k = &bounds[c];
                p[0] >= k[0] - MARGIN
                    && p[0] <= k[1] + MARGIN
                    && p[1] >= k[2] - MARGIN
                    && p[1] <= k[3] + MARGIN
                    && p[2] >= k[4] - MARGIN
                    && p[2] <= k[5] + MARGIN
            })
        };
        let near = |p: &V3| {
            p[0] >= b[0] - REACH
                && p[0] <= b[1] + REACH
                && p[1] >= b[2] - REACH
                && p[1] <= b[3] + REACH
                && p[2] >= b[4] - REACH
                && p[2] <= b[5] + REACH
        };
        let mine: Vec<Surface> = surfaces
            .iter()
            .filter(|s| s.ring.len() >= 3 && within(&centroid(&s.ring)) && s.ring.iter().all(near))
            .cloned()
            .collect();
        let (mut up, mut down) = (0., 0.);
        for s in &mine {
            let Some(n) = unit(newell(&s.ring)) else {
                continue;
            };
            if n[2] > 0.7 {
                up += area(&s.ring);
            } else if n[2] < -0.5 {
                down += area(&s.ring);
            }
        }
        let roofed = if up > 0. { down / up } else { 0. };
        if roofed < ROOFED {
            continue;
        }
        let centre = [(b[0] + b[1]) / 2., (b[2] + b[3]) / 2., (b[4] + b[5]) / 2.];
        let member = |c: i16| c >= 0 && group.contains(&(c as usize));
        let sockets: Vec<Socket> = portals
            .iter()
            .enumerate()
            .filter_map(|(i, p)| match p.clusters.map(member) {
                [true, false] => socket(i, p, p.clusters[1], centre),
                [false, true] => socket(i, p, p.clusters[0], centre),
                _ => None,
            })
            .collect();
        if sockets.is_empty() {
            continue;
        }
        out.push(Chunk {
            clusters: group,
            bounds: b,
            surfaces: mine,
            sockets,
            roofed,
        });
    }
    out
}

/// Whether two sockets are of a size: widths and heights within [`MATCH`].
pub fn matches(a: &Socket, b: &Socket) -> bool {
    let close = |x: f32, y: f32| (x - y).abs() <= MATCH * x.max(y);
    close(a.width, b.width) && close(a.height, b.height)
}

/// How to place the chunk of socket `b` so `b` meets `a`, facing it.
pub fn join(a: &Socket, b: &Socket) -> Join {
    let angle = |n: V3| n[1].atan2(n[0]);
    let yaw = angle([-a.normal[0], -a.normal[1], 0.]) - angle(b.normal);
    let turned = Join {
        yaw,
        offset: [0.; 3],
    }
    .apply(b.at);
    Join {
        yaw,
        offset: sub(a.at, turned),
    }
}

/// The share of `b`'s surfaces, placed by `j`, whose centroids fall inside
/// `a`'s bounds shrunk by 1 wu: 0 when the two rooms don't overlap.
pub fn overlap(a: &Chunk, b: &Chunk, j: &Join) -> f32 {
    let r = &a.bounds;
    let inside = |p: V3| {
        p[0] > r[0] + 1.
            && p[0] < r[1] - 1.
            && p[1] > r[2] + 1.
            && p[1] < r[3] - 1.
            && p[2] > r[4] + 1.
            && p[2] < r[5] - 1.
    };
    let n = b.surfaces.len().max(1) as f32;
    b.surfaces
        .iter()
        .filter(|s| inside(j.apply(centroid(&s.ring))))
        .count() as f32
        / n
}

/// A convex hull for a surface: its ring pushed `depth` back from the face,
/// as faces wound counter-clockwise from outside and outward planes
/// `[nx, ny, nz, d]`. `None` for a degenerate ring.
pub fn slab(ring: &[V3], depth: f32) -> Option<(Vec<Vec<V3>>, Vec<[f32; 4]>)> {
    let n = unit(newell(ring))?;
    let back: Vec<V3> = ring
        .iter()
        .map(|p| {
            [
                p[0] - n[0] * depth,
                p[1] - n[1] * depth,
                p[2] - n[2] * depth,
            ]
        })
        .collect();
    let mut faces = vec![ring.to_vec(), back.iter().rev().cloned().collect()];
    let mut planes = vec![
        [n[0], n[1], n[2], dot(n, ring[0])],
        [-n[0], -n[1], -n[2], -dot(n, back[0])],
    ];
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        let Some(m) = unit(cross(sub(b, a), n)) else {
            continue;
        };
        faces.push(vec![a, back[i], back[(i + 1) % ring.len()], b]);
        planes.push([m[0], m[1], m[2], dot(m, a)]);
    }
    Some((faces, planes))
}

#[cfg(test)]
#[path = "interior_tests.rs"]
mod tests;
