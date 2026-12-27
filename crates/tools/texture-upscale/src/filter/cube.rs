//! Cube faces use the renderer's order +X, -X, +Y, -Y, +Z, -Z. Work in a
//! common direction space so a turn or flip across an edge is automatic.
use std::collections::BTreeMap;

use super::{Kind, add, offset, pack, unpack};

fn direction(face: usize, s: i32, t: i32, d: i32) -> [i32; 3] {
    match face {
        0 => [d, -t, -s],
        1 => [-d, -t, s],
        2 => [s, d, t],
        3 => [s, -d, -t],
        4 => [s, -t, d],
        _ => [-s, -t, -d],
    }
}

/// Project an outlying tap onto the face it actually sees.
pub(super) fn neighbour(face: usize, u: i32, v: i32, width: u32) -> (usize, u32, u32) {
    let n = width as i32;
    if (0..n).contains(&u) && (0..n).contains(&v) {
        return (face, u as u32, v as u32);
    }
    let [x, y, z] = direction(face, 2 * u + 1 - n, 2 * v + 1 - n, n);
    let d = x.abs().max(y.abs()).max(z.abs());
    let texel = |a: i32| (((a + d) * n / (2 * d)).min(n - 1)) as u32;
    let (to, s, t) = if x == d {
        (0, -z, -y)
    } else if x == -d {
        (1, z, -y)
    } else if y == d {
        (2, x, z)
    } else if y == -d {
        (3, x, -z)
    } else if z == d {
        (4, x, -y)
    } else {
        (5, -x, -y)
    };
    (to, texel(s), texel(t))
}

/// Reconcile matching edge texels at each mip, including all three faces of
/// a corner. Only the perimeter is visited and the result is order independent.
pub(super) fn join(kind: Kind, faces: &mut [Vec<u8>], width: u32) {
    let last = width - 1;
    let mut edges = BTreeMap::<_, Vec<_>>::new();
    for face in 0..6 {
        let mut insert = |u: u32, v: u32| {
            let coord = |a| (2 * a) as i32 - last as i32;
            let dir = direction(face, coord(u), coord(v), last as i32);
            edges
                .entry(dir)
                .or_default()
                .push((face, offset(width, u, v)));
        };
        for u in 0..width {
            insert(u, 0);
            if last > 0 {
                insert(u, last);
            }
        }
        for v in 1..last {
            insert(0, v);
            insert(last, v);
        }
    }
    for group in edges.into_values() {
        let mut sum = [0.0; 4];
        for &(f, i) in &group {
            add(
                &mut sum,
                unpack(kind, &faces[f][i..i + 4]),
                1.0 / group.len() as f32,
            );
        }
        let p = pack(kind, sum);
        for (f, i) in group {
            faces[f][i..i + 4].copy_from_slice(&p);
        }
    }
}
