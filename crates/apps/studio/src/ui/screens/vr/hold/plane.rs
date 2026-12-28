//! Root-local views of the first-person mesh. The camera, contact points
//! and grid all use the same orthographic projection.

use std::sync::Weak;

use scenario_edit::geometry::Ortho;

use super::*;
use crate::app::map_pack::Picture;
use crate::app::model_view::raster;
use crate::ui::kit::stage::Over as Mark;
use crate::ui::kit::tokens as t;

#[derive(Default)]
pub(super) struct Projection {
    view: usize,
    pub(super) rotate: bool,
    model: Weak<Held>,
    bounds: [[f32; 3]; 2],
    drawn: Option<(Camera, [u32; 2], Arc<Picture>)>,
}

impl Projection {
    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let desk = &mut cx.app.vr_desk;
        let Some(docs) = desk.hold.docs() else { return };
        let points: Vec<_> = Point::ALL.into_iter().filter(|p| p.at(docs).is_some()).collect();
        let names: Vec<_> = points.iter().map(|p| p.name()).collect();
        let on = points.iter().position(|p| *p == desk.hold.point).unwrap_or(0);
        let io = ui.io();
        if cx.focused && super::super::free(ui) && !io.key_super() && !io.key_ctrl() && !io.key_alt() {
            if ui.is_key_pressed_with_repeat(Key::Y, false) {
                self.view = (self.view + 1) % 3;
                desk.hold.orbit = None;
                self.rotate = false;
            }
            if self.view != 2 && desk.hold.held().is_some() && ui.is_key_pressed_with_repeat(Key::X, false) {
                self.rotate = !self.rotate;
            }
        }
        let mut undo = false;
        bar::pane_bar(ui, "vr-grip-tools", cx.room[0], size::TOOL, |end, _| {
            if end == bar::End::Right {
                let off = (!desk.can_undo()).then_some("There are no edits to undo");
                undo = Tool::new("vr-grip-undo", Icon::Undo, "Undo", "Undo the last VR edit")
                    .key(Bound::Own("⌘Z")).off(off).show(ui);
                return;
            }
            let views = [
                ("Side", "Look at the left side. Y cycles the views"),
                ("Top", "Look straight down at the weapon. Y cycles the views"),
                ("Orbit", "Drag beside the weapon to see it from any angle. Y cycles the views"),
            ];
            if let Some(view) = tabs::switch(ui, "vr-grip-view", &views, self.view) {
                self.view = view;
                desk.hold.orbit = None;
                self.rotate = false;
            }
            bar::gap(ui);
            let tip = Tip::new("Point", "Choose which point the arrows move").key(Bound::Own("P"));
            if let Some(n) = Combo::new("vr-grip-point", tip, names[on], size::COMBO_MIN).bar().choose(ui, &names, on) {
                desk.hold.point = points[n];
                self.rotate = false;
            }
            if self.view != 2 {
                bar::gap(ui);
                let off = desk.hold.held().is_none().then_some("Open a level with this weapon to drag on the model");
                if Tool::new("vr-grip-move", Icon::Move, "Move", "Drag a point in the grid. Hold Shift to slide along the barrel")
                    .key(Bound::Own("X")).on(!self.rotate).off(off).show(ui)
                {
                    self.rotate = false;
                }
                bar::next(ui);
                if Tool::new("vr-grip-rotate", Icon::Rotate, "Rotate", "Drag across the model to change the roll about the barrel")
                    .key(Bound::Own("X")).on(self.rotate).off(off).show(ui)
                {
                    self.rotate = true;
                }
            }
        });
        if undo {
            desk.step(true);
        }
    }

    /// Keep a fixed frame through a drag. Fit clears the orbit and includes
    /// points moved beyond the mesh since the last fit.
    pub(super) fn camera(&mut self, desk: &mut VrDesk, held: &Arc<Held>, docs: &Docs, size: [f32; 2]) -> Option<Camera> {
        if self.view == 2 {
            return None;
        }
        let model = Arc::downgrade(held);
        if !self.model.ptr_eq(&model) || desk.hold.orbit.is_none() {
            self.drawn = None;
            self.model = model;
            let mesh = &held.gun.0.model.model;
            let vertices = mesh.vertices.iter().map(|v| held.on_gun(mesh.skin(v, &held.gun.1)));
            let points = Point::ALL.into_iter().filter_map(|p| p.at(docs));
            let mut bounds = [[0.0_f32; 3]; 2]; // Include the root.
            for p in vertices.chain(points) {
                for k in 0..3 {
                    bounds[0][k] = bounds[0][k].min(p[k]);
                    bounds[1][k] = bounds[1][k].max(p[k]);
                }
            }
            self.bounds = bounds;
            desk.hold.orbit = Some(beside());
        }
        let zoom = desk.hold.orbit.unwrap_or_else(beside).zoom;
        Some(camera(&held.root, self.bounds, size, self.view == 1, zoom))
    }

    /// Studio's Shaded path projects the skinned mesh with Camera::project,
    /// just like the contact markers. The textured preview takes a perspective
    /// lens even when given an orthographic camera.
    pub(super) fn picture(&mut self, cx: &mut Cx<'_, '_>, held: &Held, camera: Camera, size: [u32; 2]) -> Option<TextureId> {
        if self.drawn.as_ref().is_none_or(|(last, pixels, _)| *last != camera || *pixels != size) {
            let mut canvas = raster::Canvas::new(size, model_view::BACKGROUND);
            raster::surface(&mut canvas, &held.gun.0, &held.gun.1, &camera, false);
            let picture = Picture { width: canvas.width, height: canvas.height, rgba: canvas.rgba };
            self.drawn = Some((camera, size, Arc::new(picture)));
        }
        cx.studio.map_list.picture(cx.gpu, "vr-grip-plane", &self.drawn.as_ref()?.2)
    }
}

fn camera(root: &preview::Matrix, [lo, hi]: [[f32; 3]; 2], size: [f32; 2], top: bool, zoom: f32) -> Camera {
    let centre = root.point(std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5));
    let scale = root.scale.abs().max(1e-6);
    let span = |i: usize| (hi[i] - lo[i]).max(1.0 / CM_PER_UNIT) * scale;
    let height = span(if top { 1 } else { 2 });
    let aspect = size[0].max(1.0) / size[1].max(1.0);
    let across = span(0).max(height * aspect) * 1.25 * zoom;
    let (forward, up) = if top {
        (root.up.map(|v| -v), root.left.map(|v| -v))
    } else {
        (root.left.map(|v| -v), root.up)
    };
    let eye = std::array::from_fn(|k| centre[k] - forward[k] * (1.0 + span(if top { 2 } else { 1 })));
    let mut camera = at_eye(eye, forward, up, 1.0);
    camera.ortho = Some(Ortho { span: across, near: 0.01, far: 100.0 });
    camera
}

/// One centimetre per square, thinning the lines when zoomed out. The
/// stronger lines cross at the root and every fifth square.
pub(super) fn grid(seen: &Seen, root: &preview::Matrix) -> (Vec<Mark>, f32) {
    let Some(ortho) = seen.camera.ortho else { return (Vec::new(), 0.0) };
    let Some(origin) = seen.at(root.position) else { return (Vec::new(), 0.0) };
    let cm = seen.size[0] * root.scale.abs() / (ortho.span * CM_PER_UNIT);
    let step = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0].into_iter().find(|step| cm * step >= 4.0).unwrap_or(100.0);
    let mut lines = Vec::new();
    for k in 0..2 {
        let gap = step * cm / seen.size[k].max(1.0);
        if !(gap.is_finite() && gap > 0.0) {
            continue;
        }
        let first = (-origin[k] / gap).ceil() as i32;
        let last = ((1.0 - origin[k]) / gap).floor() as i32;
        for n in first..=last {
            let at = origin[k] + n as f32 * gap;
            let mut ink = if n == 0 { t::LINK } else { t::LABEL };
            ink[3] = if n == 0 { 0.75 } else if n % 5 == 0 { 0.26 } else { 0.10 };
            let point = |v| if k == 0 { [at, v] } else { [v, at] };
            lines.push(Mark::Line { from: point(0.0), to: point(1.0), ink });
        }
    }
    (lines, step)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_views_measure_a_centimetre_in_the_weapon_frame() {
        let root = preview::Matrix {
            forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0],
            position: [1.0, 2.0, 3.0], scale: 1.5, ..preview::Matrix::IDENTITY
        };
        for top in [false, true] {
            let size = [800.0, 400.0];
            let camera = camera(&root, [[-0.1; 3], [0.1; 3]], size, top, 1.0);
            let seen = Seen { camera, size };
            let (lines, step) = grid(&seen, &root);
            assert_eq!(step, 1.0);
            let at = seen.at(root.point([1.0 / CM_PER_UNIT, 0.0, 0.0])).unwrap();
            assert!(lines.iter().any(|line| matches!(line, Mark::Line { from, to, .. }
                if from[0] == to[0] && (from[0] - at[0]).abs() < 1e-5)));
            let pixels = (0.5 - at[0]) * size[0];
            let moved = seen.slide(root.position, [-pixels, -pixels]);
            let expected = root.point(if top { [1.0, -1.0, 0.0] } else { [1.0, 0.0, 1.0] }.map(|v| v / CM_PER_UNIT));
            for k in 0..3 {
                assert!((moved[k] - expected[k]).abs() < 1e-5);
            }
        }
    }
}
