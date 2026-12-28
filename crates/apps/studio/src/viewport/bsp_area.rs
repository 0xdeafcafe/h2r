//! The geometry mode's picture of BSP areas (docs/tools/mesh-edit/modeling.md,
//! "Picking an area"): the pointer picks the one cluster under it, the
//! hovered area gets one thin outline and a one-line name chip at the
//! cursor, the selected one a solid outline. What is picked is said by the
//! World's own chip (`ui::screens::world::geometry`). Nothing else is boxed.
//! The picking, names and outline are `geometry_edit::areas`; the state is
//! `app::bsp_areas`.

use std::hash::{DefaultHasher, Hash, Hasher};

use dear_imgui_rs::Ui;
use geometry_edit::{Target, TargetKind};
use scenario_edit::geometry::{Camera, Vec3, transform};
#[cfg(feature = "native")]
use scenario_edit::geometry::RawFiles;

use super::desk::{Desk, DeskMut};
use super::picture_depth::Depth;
use super::selection_outline::{Outline, Style};
use super::{Pointer, Press, StageAction, ViewportView};
use crate::app::bsp_areas::{AreaAction, AreaMode};
use crate::app::bsp_edit::BspAction;
use crate::app::geometry_kind::GeometryKind;
use crate::app::level_tab::LevelTab;

/// The Map home's Geometry tool is the one shown: a click in the World
/// edits the level's geometry.
pub(crate) fn bsp_tab(desk: &Desk<'_>) -> bool {
    desk.level_tab == Some(LevelTab::Geometry)
}

/// A chip on the picture: the hover chip here, and the kind labels of edit
/// mode and the sculpt brush.
pub(super) const CHIP_TEXT: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
pub(super) const CHIP_FILL: [f32; 4] = [0.05, 0.06, 0.08, 0.82];
/// The twelve edges of a box, as pairs of corners; corner `i` takes the
/// high value on axis `k` where bit `k` of `i` is set.
const BOX_EDGES: [(usize, usize); 12] =
    [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)];
/// Draw the silhouette of world-space triangles using the picture's camera.
pub(super) fn draw_triangles<T: IntoIterator<Item = [Vec3; 3]>>(
    outline: &mut Outline,
    ui: &Ui,
    camera: &Camera,
    rect: [f32; 4],
    object: impl Hash,
    style: Style,
    depth: Option<&Depth>,
    triangles: impl FnOnce() -> T,
) {
    let [_, _, w, h] = rect;
    let matrix = camera.view_proj(w / h.max(1.0));
    let mut key = DefaultHasher::new();
    object.hash(&mut key);
    matrix.map(|row| row.map(f32::to_bits)).hash(&mut key);
    depth.is_some().hash(&mut key);
    outline.update(key.finish(), [w.round().max(1.0) as u32, h.round().max(1.0) as u32], |outline| {
        if depth.is_some() {
            outline.enable_depth();
        }
        for tri in triangles() {
            outline.push_clip(tri.map(|[x, y, z]| transform(&matrix, [x, y, z, 1.0])));
        }
        if let Some(depth) = depth {
            outline.apply_visibility(|clip| depth.visible_clip(clip));
        }
    });
    outline.draw(ui, rect, style);
}

/// The selected area and the pointer's area have independent masks.
#[derive(Default)]
pub(super) struct Outlines {
    pub selected: Outline,
    pub hovered: Outline,
}

#[derive(Default)]
pub(super) struct AreaOutline {
    pub mask: Outline,
    #[cfg(feature = "native")]
    surface: Option<SurfaceMesh>,
}

#[cfg(feature = "native")]
struct SurfaceMesh {
    key: (u64, Target, Option<u16>, Option<u32>),
    triangles: Vec<[Vec3; 3]>,
}

impl AreaOutline {
    pub(super) fn draw(
        &mut self,
        ui: &Ui,
        desk: &Desk<'_>,
        camera: &Camera,
        rect: [f32; 4],
        (target, placement, part): (Target, Option<u16>, Option<u32>),
        style: Style,
        depth: Option<&Depth>,
    ) {
        let key = (desk.session.world_rev(), target, placement, part);
        if target.kind == TargetKind::Cluster && part.is_none() {
            if let Some(g) = desk.areas.geom(target) {
                draw_triangles(&mut self.mask, ui, camera, rect, key, style, depth, || g.tris.iter().copied());
            }
            return;
        }
        #[cfg(feature = "native")]
        {
            if self.surface.as_ref().is_none_or(|mesh| mesh.key != key) {
                let read = || {
                    let source = desk.session.source()?;
                    let mut map = source.open().ok()?;
                    let mut raw = RawFiles::open(source).ok()?;
                    let areas = geometry_edit::areas::StructureAreas::open(&mut map, &mut raw, target.tag)?;
                    Some(areas.surface(&mut raw, target, placement, part))
                };
                self.surface = Some(SurfaceMesh { key, triangles: read().unwrap_or_default() });
            }
            if let Some(mesh) = &self.surface {
                draw_triangles(&mut self.mask, ui, camera, rect, key, style, depth, || mesh.triangles.iter().copied());
            }
        }
    }
}

#[derive(Default)]
pub(super) struct AreaOutlines {
    pub selected: AreaOutline,
    pub hovered: AreaOutline,
}

/// The collision box the tool would add, in world space for the game.
pub(super) fn world(desk: &Desk<'_>, frame: usize, marks: &mut super::world_marks::Marks) {
    if (desk.areas.mode == AreaMode::Geometry || bsp_tab(desk))
        && let Some((lo, hi)) = desk.areas.box_preview_at(frame)
    {
        marks.aabb(lo, hi, crate::theme::geo::COLLISION, 2.0);
    }
}

impl ViewportView {
    /// One frame of the pointer in the geometry mode with nothing open:
    /// the area under it becomes the hover, and a press selects it (and
    /// opens it for editing); a press on nothing clears the selection.
    pub(crate) fn area_input(&mut self, desk: &mut DeskMut<'_>, pointer: &Pointer, press: Press, actions: &mut Vec<StageAction>) {
        if !pointer.uv.iter().all(|c| (0.0..=1.0).contains(c)) {
            desk.areas.hover = None;
            return;
        }
        let hit = desk.areas.hover_at(desk.session, pointer.ray.origin, pointer.ray.dir);
        if !press.pressed {
            return;
        }
        // In the BSP tab one click opens the area and picks its element
        // under the pointer (docs/apps/studio/bsp-editing.md).
        if bsp_tab(&desk.read()) && hit.is_some() {
            actions.push(StageAction::Bsp(BspAction::Pick {
                origin: pointer.ray.origin,
                dir: pointer.ray.dir,
                extend: press.extend,
                mode: None,
            }));
        } else {
            actions.push(StageAction::Area(AreaAction::Select(hit.map(|h| h.0))));
        }
    }

    /// The hovered and selected areas over the picture drawn by `camera`.
    pub(crate) fn area_overlay(&mut self, ui: &Ui, desk: &Desk<'_>, camera: &Camera, origin: [f32; 2], size: [f32; 2], by_game: bool) {
        if desk.areas.mode != AreaMode::Geometry && !bsp_tab(desk) {
            return;
        }
        let aspect = size[0] / size[1].max(1.0);
        let list = ui.get_window_draw_list();
        let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
        let depth = Some(self.picture_marks.depth());
        let draw_area = |outline: &mut AreaOutline, t, style| {
            outline.draw(ui, desk, camera, [origin[0], origin[1], size[0], size[1]], (t, None, None), style, depth);
        };
        // A chip leads with its geometry kind's dot (two for both).
        let chip = |at: [f32; 2], text: &str, kind: GeometryKind| {
            let [w, h] = ui.calc_text_size(text);
            let lead = if kind.second_outline().is_some() { 26.0 } else { 16.0 };
            list.add_rect([at[0] - 5.0, at[1] - 3.0], [at[0] + lead + w + 5.0, at[1] + h + 3.0], CHIP_FILL)
                .filled(true)
                .rounding(4.0)
                .build();
            list.add_circle([at[0] + 5.0, at[1] + h * 0.5], 4.0, kind.outline()).filled(true).build();
            if let Some(second) = kind.second_outline() {
                list.add_circle([at[0] + 15.0, at[1] + h * 0.5], 4.0, second).filled(true).build();
            }
            list.add_text([at[0] + lead, at[1]], CHIP_TEXT, text);
        };
        if let Some(t) = desk.areas.selected {
            draw_area(&mut self.tools.area_outlines.selected, t, Style::Selected);
        }
        // The area under the pointer, in the World or in the picker's grid.
        let now = ui.frame_count();
        // A whole-level gesture belongs to the edited mesh. Keep the
        // structure list and collision tool's own previews available.
        let under_pointer = desk.areas.hover.filter(|_| desk.bsp.whole.is_none());
        let hover = under_pointer.or(desk.areas.list_hover_at(now));
        if let Some(t) = hover.filter(|t| Some(*t) != desk.areas.selected) {
            draw_area(&mut self.tools.area_outlines.hovered, t, Style::Hovered);
        }
        // The collision box its tool would add, while the tool is hovered.
        if let Some((lo, hi)) = desk.areas.box_preview_at(now).filter(|_| !by_game) {
            let corner = |i: usize| -> Option<[f32; 2]> {
                let p = std::array::from_fn(|k| if (i >> k) & 1 == 1 { hi[k] } else { lo[k] });
                camera.project(p, aspect).map(|s| [origin[0] + s[0] * size[0], origin[1] + s[1] * size[1]])
            };
            for (a, b) in BOX_EDGES {
                if let (Some(a), Some(b)) = (corner(a), corner(b)) {
                    list.add_line(a, b, crate::theme::geo::COLLISION).thickness(2.0).build();
                }
            }
        }
        // What a click picks, at the cursor.
        if let Some((t, text)) = under_pointer.and_then(|t| Some((t, desk.areas.chip(t)?))) {
            let kind = desk.geometry_kind(t);
            let m = ui.io().mouse_pos();
            chip([m[0] + 14.0, m[1] + 16.0], &kind.hover_label(&text), kind);
        }
    }
}
