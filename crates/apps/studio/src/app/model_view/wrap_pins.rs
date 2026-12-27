//! Pinned corners: they stay where they lie while the rest is laid out round
//! them (docs/apps/studio/design/model.md, "Wrap").

use std::collections::{BTreeMap, HashMap};

use geometry_edit::mesh_edit::{FaceId, Mesh, MeshOp, SelectHow, SelectMode};

use super::laid::Laid;
use super::laid::held::Map;
use super::laid::points::fit;

/// A corner by its face and its number round that, and where it lies.
type Lies = (u32, u32, [f32; 2]);

fn corners(mesh: &Mesh, faces: &[u32]) -> Vec<Lies> {
    faces.iter().flat_map(|f| mesh.face_corners(FaceId(*f)).into_iter().enumerate().map(|(k, c)| (*f, k as u32, c.uv))).collect()
}

/// Twice the room of the face whose corners are `at`, under nought when it
/// lies turned over.
fn turned(at: &[[f32; 2]]) -> f32 {
    (0..at.len()).map(|k| (at[k], at[(k + 1) % at.len()])).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum()
}

/// The faces of `mesh` that hang together on the picture, by the first of
/// each.
fn charts(mesh: &Mesh, faces: &[u32]) -> HashMap<u32, u32> {
    let mut of: HashMap<u32, u32> = HashMap::new();
    for first in faces {
        if of.contains_key(first) {
            continue;
        }
        of.insert(*first, *first);
        let mut left = vec![FaceId(*first)];
        while let Some(f) = left.pop() {
            for l in mesh.face_loops(f) {
                let ends = [mesh.corner(l).uv, mesh.corner(mesh.loop_next(l)).uv];
                for other in mesh.edge_loops(mesh.loop_edge(l)) {
                    let mut there = [mesh.corner(other).uv, mesh.corner(mesh.loop_next(other)).uv];
                    if mesh.loop_vert(other) != mesh.loop_vert(l) {
                        there.reverse();
                    }
                    let face = mesh.loop_face(other);
                    if there == ends && faces.contains(&face.0) && !of.contains_key(&face.0) {
                        of.insert(face.0, *first);
                        left.push(face);
                    }
                }
            }
        }
    }
    of
}

/// Where the corners of `faces` go when `ops` lay them out, each piece that
/// comes of it brought to its pinned corners. Nothing when none is pinned.
pub(super) fn round_pins(laid: &Laid, mesh: &Mesh, faces: &[u32], ops: &[MeshOp]) -> Result<Option<Vec<Lies>>, String> {
    let pinned: BTreeMap<(u32, u32), [f32; 2]> = faces
        .iter()
        .flat_map(|f| mesh.face_loops(FaceId(*f)).into_iter().enumerate().map(move |(k, l)| ((*f, k as u32), l)))
        .filter(|(_, l)| mesh.uv_pinned(*l))
        .map(|(at, l)| (at, mesh.corner(l).uv))
        .collect();
    if pinned.is_empty() {
        return Ok(None);
    }
    let mut free = mesh.clone();
    let first = [MeshOp::Mode { mode: SelectMode::Face }, MeshOp::Select { ids: faces.to_vec(), how: SelectHow::Set }, MeshOp::UvPin { pinned: false }];
    for op in first.iter().chain(ops) {
        free.apply(op).map_err(|e| e.to_string())?;
    }
    let of = charts(&free, faces);
    // Each piece: its pinned corners now and before, and whether it is to be
    // turned over.
    let mut pairs: HashMap<u32, (Vec<([f32; 2], [f32; 2])>, bool)> = HashMap::new();
    for ((face, k), was) in &pinned {
        let (now, before) = (free.face_corners(FaceId(*face)), mesh.face_corners(FaceId(*face)));
        let way = |c: &[_]| turned(c) < 0.0;
        let over = way(&now.iter().map(|c| c.uv).collect::<Vec<_>>()) != way(&before.iter().map(|c| c.uv).collect::<Vec<_>>());
        let (all, _) = pairs.entry(of[face]).or_insert((Vec::new(), over));
        all.push((laid.lies(now[*k as usize].uv), laid.lies(*was)));
    }
    let maps: HashMap<u32, Map> = pairs
        .into_iter()
        .map(|(chart, (all, over))| {
            let (from, to) = all[0];
            // One alone says where, and not how large or which way.
            let shift = Map::shift([to[0] - from[0], to[1] - from[1]]);
            (chart, fit(&all, over).unwrap_or(shift))
        })
        .collect();
    let to = corners(&free, faces).into_iter().filter(|(f, k, _)| !pinned.contains_key(&(*f, *k)));
    Ok(Some(to.map(|(f, k, uv)| (f, k, maps.get(&of[&f]).map_or(uv, |m| laid.own(m.at(laid.lies(uv)), [0.0; 2])))).collect()))
}

#[cfg(test)]
mod tests {
    use super::super::laid::Tile;
    use super::super::laid::tests::piece;
    use super::*;
    use geometry_edit::mesh_edit::fixtures;

    #[test]
    fn what_is_laid_out_comes_to_its_pins() {
        let laid = Laid::new(&piece(), 0, Tile::default(), [128, 64]);
        let mut mesh = fixtures::grid(2, 1, 1.0);
        let faces: Vec<u32> = mesh.face_ids().map(|f| f.0).collect();
        // It is laid out as it is, a quarter as large and somewhere else.
        let ops = [MeshOp::UvTransform { matrix: [[0.25, 0.0, 0.5], [0.0, 0.25, 0.1]] }];
        assert_eq!(round_pins(&laid, &mesh, &faces, &ops).unwrap(), None);
        mesh.apply(&MeshOp::UvPinCorners { corners: vec![(faces[0], 0), (faces[0], 1)], pinned: true }).unwrap();
        let to = round_pins(&laid, &mesh, &faces, &ops).unwrap().unwrap();
        assert_eq!(to.len(), 6, "the pinned two are not said");
        for (f, k, uv) in to {
            let was = mesh.face_corners(FaceId(f))[k as usize].uv;
            assert!((0..2).all(|i| (uv[i] - was[i]).abs() < 1e-4), "corner {k} of {f} goes back to {was:?}, not {uv:?}");
        }
        // One pin alone brings it there, and no more.
        mesh.apply(&MeshOp::UvPinCorners { corners: vec![(faces[0], 1)], pinned: false }).unwrap();
        let to = round_pins(&laid, &mesh, &faces, &ops).unwrap().unwrap();
        let (_, _, uv) = to.iter().find(|(f, k, _)| (*f, *k) == (faces[0], 1)).unwrap();
        let from = mesh.face_corners(FaceId(faces[0]));
        assert!((uv[0] - from[0].uv[0] - 0.25 * (from[1].uv[0] - from[0].uv[0])).abs() < 1e-4, "{uv:?}");
    }
}
