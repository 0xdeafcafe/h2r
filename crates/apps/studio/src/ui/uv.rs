//! The selected face corners in texture space. One drag is one modeling action.
use dear_imgui_rs::Ui;
use geometry_edit::{
    Target, TargetKind,
    mesh_edit::{MeshOp, Projection},
};
use scenario_edit::scene::{BitmapRole, bitmap_role, shader_bitmaps};
use std::sync::Arc;

use super::map_list::MapListUi;
use crate::app::{Action, map_pack::Picture, modeling::ModelAction};
use crate::{App, theme, viewport::Gpu};

#[derive(Default)]
pub struct Panel {
    binding: Option<((u64, u64, Target, u16), Option<Arc<Picture>>)>,
    tool: usize,
    // Keep the canvas coordinates fixed until the mouse is released.
    drag_view: Option<([f32; 2], f32)>,
}

/// The diffuse picture of `material` of target `t`, as the UV layout and
/// the model editor's Textured shading show it.
pub(super) fn picture(app: &App, t: Target, material: u16) -> Option<Arc<Picture>> {
    let mut map = app.open_shown_map_edited().ok()?;
    let shader = match t.kind {
        TargetKind::ModeSection => {
            let mut raw = scenario_edit::geometry::RawFiles::open(app.session.source()?).ok()?;
            tags::model::RenderModelGeometry::read(&mut map, t.tag, &mut raw)
                .ok()?
                .materials
                .get(material as usize)?
                .shader
                .id
        }
        TargetKind::Cluster | TargetKind::InstanceDef => {
            *scenario_edit::geometry::bsp_shaders(&mut map, t.tag)
                .ok()?
                .get(material as usize)?
        }
        TargetKind::Coll => return None,
    };
    let (_, bitmaps) = shader_bitmaps(&mut map, shader).ok()?;
    let id = bitmaps
        .iter()
        .find(|&&id| {
            map.tag(id)
                .ok()
                .and_then(|t| t.name.as_deref())
                .is_some_and(|name| bitmap_role(name) == BitmapRole::Diffuse)
        })
        .or(bitmaps.first())?;
    app.bitmap_picture(*id, 0).ok().map(Arc::new)
}

impl Panel {
    pub fn draw(
        &mut self,
        ui: &Ui,
        app: &App,
        target: Target,
        gpu: &mut Gpu<'_>,
        pictures: &mut MapListUi,
        actions: &mut Vec<Action>,
    ) {
        if !theme::fold(ui, "UV layout", false) {
            return;
        }
        let Some(mesh) = app.modeling.session.mesh(target) else {
            return;
        };
        let mut lo = [0.0f32; 2];
        let mut hi = [1.0f32; 2];
        let mut sum = [0.0; 2];
        let mut movable = 0;
        let mut points = Vec::new();
        let mut edges = Vec::new();
        let mut material = None;
        let mut mixed = false;
        for f in mesh.face_ids() {
            for l in mesh
                .face_loops(f)
                .into_iter()
                .filter(|&l| mesh.uv_selected(l))
            {
                let uv = mesh.corner(l).uv;
                for k in 0..2 {
                    lo[k] = lo[k].min(uv[k]);
                    hi[k] = hi[k].max(uv[k]);
                    if !mesh.uv_pinned(l) {
                        sum[k] += uv[k];
                    }
                }
                movable += usize::from(!mesh.uv_pinned(l));
                points.push((uv, mesh.uv_pinned(l)));
                let next = mesh.loop_next(l);
                if mesh.uv_selected(next) {
                    edges.push((uv, mesh.corner(next).uv));
                }
                mixed |= *material.get_or_insert(mesh.face_material(f)) != mesh.face_material(f);
            }
        }
        let Some(material) = material else {
            crate::ui::states::empty(ui, "Select mesh elements to edit their UVs");
            return;
        };
        for (i, label) in ["Move", "Rotate", "Scale"].into_iter().enumerate() {
            if i > 0 {
                ui.same_line();
            }
            if ui.radio_button_bool(format!("{label}##uv"), self.tool == i) {
                self.tool = i;
            }
        }
        let side = ui.content_region_avail()[0].clamp(32., 400.);
        let (lo, span) = self
            .drag_view
            .unwrap_or((lo, (hi[0] - lo[0]).max(hi[1] - lo[1])));
        let origin = ui.cursor_screen_pos();
        let at = |p: [f32; 2]| {
            [
                origin[0] + (p[0] - lo[0]) * side / span,
                origin[1] + (p[1] - lo[1]) * side / span,
            ]
        };
        ui.invisible_button("##uv-layout", [side; 2]);
        let draw = ui.get_window_draw_list();
        let clip = draw.push_clip_rect(origin, [origin[0] + side, origin[1] + side], true);
        draw.add_rect(origin, [origin[0] + side, origin[1] + side], theme::BAR_BG)
            .filled(true)
            .build();
        let key = (
            app.session.world_rev(),
            app.shown_tags().rev(),
            target,
            material,
        );
        if !mixed {
            if self.binding.as_ref().is_none_or(|(k, _)| k != &key) {
                self.binding = Some((key, picture(app, target, material)));
            }
            if let Some((_, Some(pic))) = &self.binding {
                if let Some(id) = pictures.picture(gpu, "uv-layout", pic) {
                    draw.add_image(id, at([0.; 2]), at([1.; 2]), [0.; 2], [1.; 2], theme::IMAGE);
                }
            }
        }
        for (a, b) in edges {
            draw.add_line(at(a), at(b), theme::ACCENT).build();
        }
        for &(p, pinned) in &points {
            draw.add_circle(at(p), if pinned { 4. } else { 2. }, theme::WIDGET_FOCUS)
                .filled(true)
                .build();
        }
        drop(clip);
        let apply = |op, merge| {
            Action::Model(ModelAction::Apply {
                target,
                ops: vec![op],
                merge,
            })
        };
        if ui.is_item_active() {
            self.drag_view = Some((lo, span));
            let [dx, dy] = ui.io().mouse_delta();
            if movable > 0 && (dx != 0. || dy != 0.) && !ui.is_item_activated() {
                let [u, v] = sum.map(|x| x / movable as f32);
                let matrix = match self.tool {
                    1 => {
                        let (s, c) = (dx * 0.015).sin_cos();
                        [[c, -s, u - c * u + s * v], [s, c, v - s * u - c * v]]
                    }
                    2 => {
                        let k = (dx * 0.01).exp();
                        [[k, 0., u * (1. - k)], [0., k, v * (1. - k)]]
                    }
                    _ => [[1., 0., dx * span / side], [0., 1., dy * span / side]],
                };
                actions.push(apply(MeshOp::UvTransform { matrix }, Some(0x55564c34)));
            }
        } else if self.drag_view.take().is_some() {
            actions.push(Action::Model(ModelAction::Seal));
        }
        if ui.button("Select island") {
            actions.push(apply(MeshOp::UvSelectIsland, None));
        }
        for (label, pinned) in [("Pin", true), ("Unpin", false)] {
            ui.same_line();
            if ui.button(label) {
                actions.push(apply(MeshOp::UvPin { pinned }, None));
            }
        }
        if mixed {
            crate::ui::states::empty(ui, "The selection spans several materials: select faces of one");
        } else if matches!(&self.binding, Some((_, None))) {
            crate::ui::states::empty(ui, "This material has no texture Studio can read");
        }
        for (i, projection) in [Projection::Planar, Projection::Box, Projection::Cylindrical]
            .into_iter()
            .enumerate()
        {
            if i > 0 {
                ui.same_line();
            }
            if ui.button(format!("{projection:?}##uv-project")) {
                actions.push(apply(MeshOp::UvProject { projection }, None));
            }
        }
    }
}
