//! The ready-made structures that stand in the map, in the picture
//! (docs/apps/studio/structure-pack.md, "Moved by hand"). The picture has
//! the map as it was built last, so one that was moved since is drawn over
//! it where it is to stand: its largest faces, seen through, and its edges.
//! A box marks where the map still has it.

use std::sync::Arc;

use dear_imgui_rs::Ui;
use scenario_edit::Stood;
use scenario_edit::geometry::{self, Vec3};

use super::bsp_area::{Outlines, draw_triangles};
use super::desk::Desk;
use super::picture_depth::Depth;
use super::selection_outline::Style;
use super::Over;
use super::world_marks::{MARK_WIDTH, Marks};
use crate::app::standing::{Shape, Standing};

const FACE: [f32; 3] = [0.62, 0.76, 0.92];
const FACE_ALPHA: f32 = 0.3;
const EDGE: [f32; 4] = [0.8, 0.9, 1.0, 0.8];
/// Where the map still has one that is moved or gone.
const LEFT: [f32; 4] = [1.0, 0.45, 0.35, 0.7];
/// Where the light comes from that tells one side from another.
const LIGHT: Vec3 = [0.36, 0.48, 0.8];

pub(super) fn world(desk: &Desk<'_>, marks: &mut Marks) {
    let shown = desk.session.stood();
    // Forge mode shows none of them.
    if desk.forge_mode {
        return;
    }
    draw(desk.standing, shown, marks, false);
}

/// The same for Studio's own picture, but for what the level's renderer draws
/// solid (`play::level_view::stood`).
pub(super) fn unshown(desk: &Desk<'_>, marks: &mut Marks) {
    if !desk.forge_mode {
        draw(desk.standing, desk.session.stood(), marks, true);
    }
}

fn draw(standing: &Standing, shown: &[Stood], marks: &mut Marks, own: bool) {
    for s in shown.iter().filter(|s| !standing.is_built(s) && !(own && standing.solid.contains(&s.id))) {
        if let Some(shape) = standing.get(s.id).and_then(|p| standing.shape_of(p)) {
            ghost(s, shape, marks);
        }
    }
    for s in standing.left(shown) {
        marks.wire_box(s.corners(), LEFT, MARK_WIDTH);
    }
}

/// The lines round the picked structure and the one under the pointer.
/// What the Slice tool cuts wears its two sides' colours instead.
pub(super) fn outlines(outlines: &mut Outlines, ui: &Ui, desk: &Desk<'_>, over: &Over<'_>, hover: Option<u32>, is_cut: bool, depth: Option<&Depth>) {
    if desk.forge_mode {
        return;
    }
    let picked = desk.session.selected_stood();
    let hovered = hover.filter(|id| picked.is_none_or(|s| s.id != *id))
        .and_then(|id| desk.session.stood().iter().find(|s| s.id == id));
    for (outline, structure, style) in [(&mut outlines.selected, picked.filter(|_| !is_cut), Style::Selected), (&mut outlines.hovered, hovered, Style::Hovered)] {
        let Some(s) = structure else { continue };
        let key = (desk.session.world_rev(), s.id, s.position.map(f32::to_bits), s.yaw.to_bits(), Arc::as_ptr(&s.faces));
        draw_triangles(outline, ui, over.camera, over.rect(), key, style, depth, || s.faces.iter().map(|face| face.map(|p| s.point(p))));
    }
}

fn ghost(s: &Stood, shape: &Shape, marks: &mut Marks) {
    for face in &shape.large {
        let [a, b, c] = face.map(|p| s.point(p));
        let up = geometry::normalize(geometry::cross(geometry::sub(b, a), geometry::sub(c, a)));
        let lit = 0.6 + 0.4 * geometry::dot(up, LIGHT).max(0.0);
        let [r, g, blue] = FACE.map(|v| v * lit);
        marks.tri(a, b, c, [r, g, blue, FACE_ALPHA]);
    }
    for [a, b] in &shape.edges {
        marks.line(s.point(*a), s.point(*b), EDGE, 1.0);
    }
}
