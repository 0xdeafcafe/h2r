//! World Select's outline follows the triangles of the placed model. Union
//! their projected spans before painting, so neither seams between parts
//! nor the faces behind the front one get a second coat of selection ink.

use dear_imgui_rs::Ui;
use scenario_edit::geometry::{Camera, Marker, Vec3, transform};
use scenario_edit::scene::model_to_world;
use scenario_edit::Session;

use super::picture_depth::{Depth, clip_near};
use crate::theme;

type Span = [f32; 2];

/// One screen row of the silhouette, in order, without overlaps.
#[derive(Default)]
struct Row(Vec<Span>);

impl Row {
    fn cover(&mut self, [mut l, mut r]: Span) {
        let start = self.0.partition_point(|s| s[1] < l);
        let mut end = start;
        while end < self.0.len() && self.0[end][0] <= r {
            l = l.min(self.0[end][0]);
            r = r.max(self.0[end][1]);
            end += 1;
        }
        if start == end {
            self.0.insert(start, [l, r]);
        } else {
            self.0[start] = [l, r];
            self.0.drain(start + 1..end);
        }
    }

    /// The horizontal edges: the parts of this row missing from the next.
    fn exposed(&self, next: &Self, mut paint: impl FnMut(Span)) {
        for &[mut l, r] in &self.0 {
            for &[a, b] in &next.0 {
                if a >= r || l >= r { break }
                if a > l { paint([l, a]) }
                l = l.max(b);
            }
            if l < r { paint([l, r]) }
        }
    }
}

#[derive(Default)]
pub(super) struct Outline {
    rows: Vec<Row>,
    vertices: Vec<[f32; 4]>,
}

impl Outline {
    pub(super) fn clear(&mut self) {
        for row in &mut self.rows {
            row.0.clear();
        }
    }

    /// Read the same model the viewport uses for picking. Never start a
    /// native art load to show an outline.
    pub(super) fn project(&mut self, session: &Session, marker: &Marker, camera: &Camera, size: [u32; 2], depth: &Depth) {
        let [w, h] = size.map(|n| n as f32);
        let matrix = camera.view_proj(w / h.max(1.0));
        self.rows.resize_with(size[1] as usize, Row::default);
        let clip = |p: Vec3| {
            let [x, y, z] = model_to_world(marker, p);
            transform(&matrix, [x, y, z, 1.0])
        };
        if let Some(scene) = session.scene()
            && let Some(mesh) = scene.model_of(marker).and_then(|i| scene.models.get(i))
            && !mesh.bounds.is_empty()
        {
            for batch in mesh.batches.iter().filter(|batch| !batch.blend.see_through()) {
                self.vertices.clear();
                self.vertices.extend(batch.vertices.iter().map(|v| clip(v.position)));
                self.batch(&batch.indices, [w, h], depth);
            }
        } else if session.native_loaded()
            && let Some(tag) = marker.object
            && let Some(model) = session.native_models().and_then(|n| n.of(tag))
        {
            self.vertices.clear();
            self.vertices.extend(model.model.vertices.iter().map(|v| clip(v.position)));
            for draw in &model.model.draws {
                let start = draw.first_index as usize;
                self.batch(&model.model.indices[start..start + draw.index_count as usize], [w, h], depth);
            }
        }
    }

    fn batch(&mut self, indices: &[u32], [w, h]: [f32; 2], depth: &Depth) {
        for ids in indices.as_chunks::<3>().0 {
            let tri = ids.map(|i| self.vertices[i as usize]);
            if tri.iter().all(|&p| !depth.visible_clip(p)) { continue }
            for clipped in clip_near(&tri) {
                let points = clipped.map(|[x, y, _, d]| [(1.0 + x / d) * w * 0.5, (1.0 - y / d) * h * 0.5]);
                self.triangle(points, w);
            }
        }
    }

    /// Intersect a horizontal line through each row's centre with the two
    /// edges spanning that height. A flat edge never needs a division.
    fn triangle(&mut self, mut points: [[f32; 2]; 3], width: f32) {
        if !points.iter().flatten().all(|x| x.is_finite()) { return }
        points.sort_unstable_by(|a, b| a[1].total_cmp(&b[1]));
        let [top, mid, bottom] = points;
        let y0 = (top[1] - 0.5).ceil() as usize;
        let y1 = ((bottom[1] - 0.5).ceil() as usize).min(self.rows.len());
        for y in y0..y1 {
            let at = y as f32 + 0.5;
            let x = |a: [f32; 2], b: [f32; 2]| a[0] + (b[0] - a[0]) * ((at - a[1]) / (b[1] - a[1]));
            let a = x(top, bottom);
            let b = if at < mid[1] { x(top, mid) } else { x(mid, bottom) };
            // Round outwards to keep shared edges and narrow spokes joined.
            let (l, r) = (a.min(b).floor().max(-2.0), a.max(b).ceil().min(width + 2.0));
            if l < r { self.rows[y].cover([l, r]) }
        }
    }

    pub(super) fn draw(&self, ui: &Ui, [x, y, w, h]: [f32; 4]) {
        if self.rows.iter().all(|row| row.0.is_empty()) { return }
        let list = ui.get_window_draw_list();
        let _clip = list.push_clip_rect([x, y], [x + w, y + h], true);
        let edge = theme::ACCENT_BRIGHT;
        let mut tint = edge;
        tint[3] = 0.10;
        let empty = Row::default();
        for (i, row) in self.rows.iter().enumerate() {
            if row.0.is_empty() { continue }
            let top = y + i as f32;
            for &[l, r] in &row.0 {
                list.add_rect([x + l, top], [x + r, top + 1.0], tint).filled(true).build();
                for xx in [x + l, x + r] {
                    list.add_rect([xx - 1.0, top], [xx + 1.0, top + 1.0], edge).filled(true).build();
                }
            }
            for (neighbour, yy) in [(i.wrapping_sub(1), top), (i + 1, top + 1.0)] {
                row.exposed(self.rows.get(neighbour).unwrap_or(&empty), |[l, r]| {
                    list.add_rect([x + l, yy - 1.0], [x + r, yy + 1.0], edge).filled(true).build();
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbouring_triangles_leave_no_diagonal_but_keep_the_gap_to_another_part() {
        let mut mask = Outline::default();
        mask.rows.resize_with(4, Row::default);
        mask.triangle([[0., 0.], [4., 0.], [4., 4.]], 10.);
        mask.triangle([[0., 0.], [4., 4.], [0., 4.]], 10.);
        for row in &mask.rows {
            assert_eq!(row.0, [[0., 4.]]);
        }
        mask.rows[0].cover([6., 8.]);
        let mut visible = Vec::new();
        mask.rows[0].exposed(&mask.rows[1], |span| visible.push(span));
        assert_eq!(visible, [[6., 8.]]);
        mask.clear();
        assert!(mask.rows.iter().all(|row| row.0.is_empty()));
    }

    #[test]
    fn overlapping_spans_join_but_the_outline_follows_the_recess_between_them() {
        let mut row = Row::default();
        row.cover([4., 6.]);
        row.cover([0., 2.]);
        row.cover([1., 5.]);
        assert_eq!(row.0, [[0., 6.]]);
        let mut visible = Vec::new();
        row.exposed(&Row(vec![[0., 2.], [4., 7.]]), |span| visible.push(span));
        assert_eq!(visible, [[2., 4.]]);
    }
}
