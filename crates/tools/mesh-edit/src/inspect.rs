//! Read-only queries the model and level editors share: the live counts a
//! status line and `mesh.stats` show, and which elements lie in a world
//! box (`mesh.select {box}`).

use serde::Serialize;

use crate::math::Vec3;
use crate::mesh::Mesh;
use crate::select::SelectMode;

/// The mesh's counts and its selection's, by kind. `triangles` is what an
/// export draws: each n-gon is n - 2 of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Stats {
    pub verts: usize,
    pub edges: usize,
    pub faces: usize,
    pub triangles: usize,
    pub selected_verts: usize,
    pub selected_edges: usize,
    pub selected_faces: usize,
}

impl Mesh {
    /// The counts now.
    pub fn stats(&self) -> Stats {
        let sel = self.selection();
        Stats {
            verts: self.vert_count(),
            edges: self.edge_count(),
            faces: self.face_count(),
            triangles: self.face_ids().map(|f| self.face_verts(f).len().saturating_sub(2)).sum(),
            selected_verts: sel.verts().filter(|&v| self.is_vert(v)).count(),
            selected_edges: sel.edges().filter(|&e| self.is_edge(e)).count(),
            selected_faces: sel.faces().filter(|&f| self.is_face(f)).count(),
        }
    }

    /// The ids of `mode`'s kind inside the box `[lo, hi]` (corners in any
    /// order), as a box drag takes them: a vertex by its position, an edge
    /// with both ends inside, a face with every corner inside.
    pub fn ids_in_box(&self, mode: SelectMode, lo: Vec3, hi: Vec3) -> Vec<u32> {
        let (a, b) = ([0, 1, 2].map(|k| lo[k].min(hi[k])), [0, 1, 2].map(|k| lo[k].max(hi[k])));
        let inside = |p: Vec3| (0..3).all(|k| p[k] >= a[k] && p[k] <= b[k]);
        match mode {
            SelectMode::Vert => self.vert_ids().filter(|&v| inside(self.position(v))).map(|v| v.0).collect(),
            SelectMode::Edge => self
                .edge_ids()
                .filter(|&e| self.edge_verts(e).iter().all(|&v| inside(self.position(v))))
                .map(|e| e.0)
                .collect(),
            SelectMode::Face => self
                .face_ids()
                .filter(|&f| self.face_verts(f).iter().all(|&v| inside(self.position(v))))
                .map(|f| f.0)
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{MeshOp, SelectHow, SelectMode, fixtures};

    #[test]
    fn stats_count_triangles_and_the_flushed_selection() {
        let mut m = fixtures::cube(1.0);
        let s = m.stats();
        assert_eq!((s.verts, s.edges, s.faces, s.triangles), (8, 12, 6, 12));
        assert_eq!((s.selected_verts, s.selected_edges, s.selected_faces), (0, 0, 0));
        m.apply(&MeshOp::Mode { mode: SelectMode::Face }).unwrap();
        m.apply(&MeshOp::Select { ids: vec![0], how: SelectHow::Set }).unwrap();
        let s = m.stats();
        assert_eq!((s.selected_verts, s.selected_edges, s.selected_faces), (4, 4, 1));
        // An extrude makes 4 verts, 8 edges and 4 side faces.
        m.apply(&MeshOp::ExtrudeFaces { offset: [0.0, 0.0, -1.0] }).unwrap();
        let s = m.stats();
        assert_eq!((s.verts, s.edges, s.faces, s.triangles), (12, 20, 10, 20));
    }

    #[test]
    fn a_world_box_takes_what_lies_wholly_inside() {
        let m = fixtures::cube(2.0);
        // The +z half: the top four verts, the top face's four edges, the
        // top face alone.
        let (lo, hi) = ([5.0, 5.0, 0.5], [-5.0, -5.0, 1.5]);
        assert_eq!(m.ids_in_box(SelectMode::Vert, lo, hi), vec![4, 5, 6, 7]);
        assert_eq!(m.ids_in_box(SelectMode::Edge, lo, hi).len(), 4);
        assert_eq!(m.ids_in_box(SelectMode::Face, lo, hi), vec![1]);
        assert!(m.ids_in_box(SelectMode::Face, [3.0; 3], [4.0; 3]).is_empty());
    }
}
