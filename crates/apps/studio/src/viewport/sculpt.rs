//! The sculpt brush in the viewport (docs/tools/mesh-edit/modeling.md,
//! "Sculpting"). While Modeling's brush is on and a structure cluster is
//! in edit mode, the cursor's hit on the edit mesh carries the brush ring
//! and its falloff rings; a left drag collects the stroke's path (a point
//! each quarter radius), drawn as it goes, and the release applies it as
//! one `MeshOp::Sculpt`, one undo step. The kernel does the work
//! (`mesh_edit::Stroke`); this turns the mouse into points of the mesh.
use dear_imgui_rs::{MouseButton, Ui};
use geometry_edit::TargetKind;
use geometry_edit::mesh_edit::MeshOp;
use scenario_edit::geometry::Camera;

use super::StageAction;
use super::stage::Stage;
use crate::app::modeling::ModelAction;

/// Segments of a drawn ring.
const SEGMENTS: usize = 48;
/// The falloff rings: where the weight is each of these.
const RINGS: [f32; 3] = [0.75, 0.5, 0.25];
use super::bsp_area::{CHIP_FILL as LABEL_FILL, CHIP_TEXT as LABEL_TEXT};
const PATH: [f32; 4] = [1.0, 1.0, 1.0, 0.8];

/// The stroke being dragged.
#[derive(Default)]
pub struct SculptBrush {
    points: Vec<[f32; 3]>,
    drawing: bool,
}

impl SculptBrush {
    fn reset(&mut self) -> (bool, bool) {
        self.points.clear();
        self.drawing = false;
        (false, false)
    }

    /// Draws the brush and runs its stroke. Returns whether the mouse is
    /// over the mesh with the brush on, and whether a stroke is being
    /// dragged, so the camera and picking leave the mouse alone.
    pub fn run(&mut self, ui: &Ui, stage: &mut dyn Stage, origin: [f32; 2], size: [f32; 2], camera: &Camera) -> (bool, bool) {
        let aspect = size[0] / size[1].max(1.0);
        let settings = stage.desk().modeling.brush.clone();
        let target = stage.desk().modeling.session.active.filter(|t| t.kind == TargetKind::Cluster);
        let (Some(target), true) = (target, settings.on) else {
            return self.reset();
        };
        let Some(mesh) = stage.desk().modeling.session.mesh(target) else {
            return self.reset();
        };
        let mouse = ui.io().mouse_pos();
        let uv = [(mouse[0] - origin[0]) / size[0], (mouse[1] - origin[1]) / size[1]];
        let inside = (0.0..=1.0).contains(&uv[0]) && (0.0..=1.0).contains(&uv[1]);
        let ray = camera.ray(uv[0], uv[1], aspect);
        let hit = inside
            .then(|| mesh.raycast(ray.origin, ray.dir))
            .flatten()
            .map(|(t, _)| [0, 1, 2].map(|k| ray.origin[k] + ray.dir[k] * t));
        let alt = ui.io().key_alt();

        if !self.drawing && !alt && ui.is_mouse_clicked(MouseButton::Left) && let Some(h) = hit {
            self.points = vec![h];
            self.drawing = true;
        }
        if self.drawing && ui.is_mouse_down(MouseButton::Left) && let Some(h) = hit {
            let last = *self.points.last().expect("a stroke starts with a point");
            let step = (h[0] - last[0]).hypot(h[1] - last[1]);
            if step > settings.radius / 4.0 {
                self.points.push(h);
            }
        }
        if self.drawing && !ui.is_mouse_down(MouseButton::Left) {
            self.drawing = false;
            let points = std::mem::take(&mut self.points);
            stage.dispatch(StageAction::Model(ModelAction::Seal));
            stage.dispatch(StageAction::Model(ModelAction::Apply {
                target,
                ops: vec![MeshOp::Sculpt(settings.stroke(points))],
                merge: None,
            }));
        }

        let px = |p: [f32; 3]| {
            camera
                .project(p, aspect)
                .map(|s| [origin[0] + s[0] * size[0], origin[1] + s[1] * size[1]])
        };
        let list = ui.get_window_draw_list();
        let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
        let ring = |c: [f32; 3], r: f32, colour: [f32; 4], thickness: f32| {
            let at = |k: usize| {
                let a = k as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
                px([c[0] + r * a.cos(), c[1] + r * a.sin(), c[2]])
            };
            for k in 0..SEGMENTS {
                if let (Some(a), Some(b)) = (at(k), at(k + 1)) {
                    list.add_line(a, b, colour).thickness(thickness).build();
                }
            }
        };
        for pair in self.points.windows(2) {
            if let (Some(a), Some(b)) = (px(pair[0]), px(pair[1])) {
                list.add_line(a, b, PATH).thickness(2.0).build();
            }
        }
        // A stroke moves the visual surface and rebuilds the level's
        // collision under it: the brush wears both kinds' colours and
        // says so at the cursor (`app::geometry_kind`).
        let kind = crate::app::geometry_kind::SCULPT;
        let rim = kind.outline();
        if let Some(c) = hit {
            if let Some(second) = kind.second_outline() {
                ring(c, settings.radius * 1.04, second, 2.0);
            }
            ring(c, settings.radius, rim, 2.0);
            for w in RINGS {
                let r = settings.radius * settings.falloff.radius_at(w);
                ring(c, r, [rim[0], rim[1], rim[2], 0.25 + 0.6 * w], 1.0);
            }
            if let Some(p) = px(c) {
                list.add_circle(p, 2.5, rim).filled(true).build();
                let text = kind.hover_label("Sculpt");
                let [w, h] = ui.calc_text_size(&text);
                let at = [p[0] + 14.0, p[1] + 16.0];
                list.add_rect([at[0] - 5.0, at[1] - 3.0], [at[0] + w + 5.0, at[1] + h + 3.0], LABEL_FILL)
                    .filled(true)
                    .rounding(4.0)
                    .build();
                list.add_text(at, LABEL_TEXT, &text);
            }
        }
        (inside && hit.is_some(), self.drawing)
    }
}
