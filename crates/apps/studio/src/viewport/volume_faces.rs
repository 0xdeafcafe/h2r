//! Face handles on the selected world-space trigger volume.

use dear_imgui_rs::{Key, MouseButton, Ui};
use scenario_edit::geometry::{Camera, Ray, Vec3, add, dot, scale, sub};
use scenario_edit::volumes::{Frame, VolumeKind};

use super::desk::Desk;
use super::stage::Stage;
use super::{Over, StageAction, ViewportView};
use crate::ui::kit::{marks, overlay, tips, tokens, touch};

const MIN_SIDE: f32 = 0.01;
pub(crate) const FACE_NAMES: [&str; 6] = ["Near face", "Far face", "Right face", "Left face", "Bottom face", "Top face"];
const FACE_IDS: [&str; 6] = [
    "##volume-face-0",
    "##volume-face-1",
    "##volume-face-2",
    "##volume-face-3",
    "##volume-face-4",
    "##volume-face-5",
];

/// Moves a face by `delta` world units along its outward local normal.
/// Positive values grow the box. In symmetric mode both faces move by
/// the same distance and the centre stays fixed.
pub(crate) fn resize_face(frame: &Frame, face: usize, delta: f32, keep_opposite: bool) -> Option<Frame> {
    let axis = face / 2;
    let along = *frame.axes()?.get(axis)?;
    let length = frame.size[axis] + if keep_opposite { delta } else { 2.0 * delta };
    if !length.is_finite() {
        return None;
    }
    let mut next = *frame;
    next.size[axis] = length.max(MIN_SIDE);
    let change = next.size[axis] - frame.size[axis];
    let shift = if !keep_opposite {
        -0.5 * change
    } else if face % 2 == 0 {
        -change
    } else {
        0.0
    };
    next.origin = add(next.origin, scale(along, shift));
    next.corners()?.iter().flatten().all(|v| v.is_finite()).then_some(next)
}

fn centre_and_normal(frame: &Frame, face: usize) -> Option<(Vec3, Vec3)> {
    let axis = face / 2;
    let sign = if face % 2 == 0 { -1.0 } else { 1.0 };
    let normal = scale(*frame.axes()?.get(axis)?, sign);
    Some((add(frame.center()?, scale(normal, frame.size[axis] * 0.5)), normal))
}

fn face_corners(face: usize) -> [usize; 4] {
    let axis = face / 2;
    let base = (face % 2) << axis;
    let a = 1 << ((axis + 1) % 3);
    let b = 1 << ((axis + 2) % 3);
    [base, base | a, base | a | b, base | b]
}

fn project(camera: &Camera, aspect: f32, at: Vec3) -> Option<[f32; 2]> {
    if dot(sub(at, camera.eye()), camera.forward()) <= 0.01 {
        return None;
    }
    camera.project(at, aspect).filter(|uv| uv.iter().all(|v| v.is_finite()))
}

/// The plane through the face centre that contains its normal and faces the
/// pointer ray as directly as it can. It stays fixed until the drag ends.
#[derive(Clone, Copy)]
struct DragPlane {
    centre: Vec3,
    axis: Vec3,
    plane: Vec3,
    start: f32,
}

impl DragPlane {
    fn new(centre: Vec3, axis: Vec3, ray: &Ray) -> Option<Self> {
        let plane = sub(ray.dir, scale(axis, dot(ray.dir, axis)));
        if dot(plane, plane) < 1e-4 {
            return None;
        }
        let mut drag = Self { centre, axis, plane, start: 0.0 };
        drag.start = drag.along(ray)?;
        Some(drag)
    }

    fn along(&self, ray: &Ray) -> Option<f32> {
        let toward = dot(self.plane, ray.dir);
        if toward.abs() < 1e-6 {
            return None;
        }
        let t = dot(self.plane, sub(self.centre, ray.origin)) / toward;
        let along = dot(self.axis, sub(add(ray.origin, scale(ray.dir, t)), self.centre));
        (t > 0.0 && along.is_finite()).then_some(along)
    }
}

pub(super) struct FaceDrag {
    world: u64,
    index: usize,
    face: usize,
    before: Frame,
    preview: Frame,
    keep_opposite: bool,
    camera: Camera,
    plane: DragPlane,
}

impl FaceDrag {
    pub(super) fn changed_volume(&self) -> Option<usize> {
        (self.preview != self.before).then_some(self.index)
    }

    fn update(&mut self, mouse: [f32; 2], aspect: f32) {
        let ray = self.camera.ray(mouse[0], mouse[1], aspect);
        if let Some(along) = self.plane.along(&ray) {
            let delta = along - self.plane.start;
            if delta.abs() < 1e-5 {
                self.preview = self.before;
            } else if let Some(frame) = resize_face(&self.before, self.face, delta, self.keep_opposite) {
                self.preview = frame;
            }
        }
    }
}

pub(super) fn selected(desk: &Desk<'_>) -> Option<(usize, Frame)> {
    let index = desk.session.selected_volume()?;
    let frame = desk.session.selected_volume_frame()?;
    let editable = frame.axes().is_some()
        && desk.session.scenario()?.volume_refusal(VolumeKind::Trigger).is_none();
    editable.then_some((index, frame))
}

impl ViewportView {
    /// Updates the viewport-only preview. Release or Return sends one edit
    /// through the box-frame command. Escape drops the preview.
    pub(super) fn volume_face_input(
        &mut self,
        ui: &Ui,
        stage: &mut dyn Stage,
        picture: &Over<'_>,
        hovered: bool,
        cancel: bool,
    ) -> bool {
        self.volume_hover_face = None;
        let desk = stage.desk();
        let candidate = self.volume_faces.then(|| selected(&desk)).flatten();
        let was_dragging = self.volume_drag.is_some();
        let Some((index, frame)) = candidate else {
            self.volume_drag = None;
            return was_dragging;
        };
        let io = ui.io();
        let mouse = io.mouse_pos();
        let mouse_uv = [0, 1].map(|i| (mouse[i] - picture.origin[i]) / picture.size[i].max(1.0));
        let aspect = picture.size[0] / picture.size[1].max(1.0);
        let popup = ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP);
        if let Some(mut drag) = self.volume_drag.take() {
            if cancel || ui.is_key_pressed_with_repeat(Key::Escape, false) || popup
                || drag.world != desk.session.world_rev() || drag.index != index || drag.before != frame
            {
                return true;
            }
            drag.update(mouse_uv, aspect);
            let accept = ui.is_mouse_released(MouseButton::Left)
                || ui.is_key_pressed_with_repeat(Key::Enter, false)
                || ui.is_key_pressed_with_repeat(Key::KeypadEnter, false);
            if accept {
                if drag.preview != drag.before {
                    stage.dispatch(StageAction::SetVolumeFrame { index, frame: drag.preview, merge: None });
                }
            } else if ui.is_mouse_down(MouseButton::Left) {
                self.volume_drag = Some(drag);
            }
            return true;
        }

        if popup || self.modal.is_some() || self.tool_armed() || self.flying || self.orbiting || self.panning {
            return false;
        }
        let over = marks::Over::new(picture.origin, picture.size);
        let mut handles = [None; 6];
        for (face, handle) in handles.iter_mut().enumerate() {
            *handle = centre_and_normal(&frame, face).and_then(|(centre, normal)| {
                let uv = project(picture.camera, aspect, centre)?;
                uv.iter().all(|v| (0.0..=1.0).contains(v)).then_some((uv, centre, normal))
            });
        }
        let nearest = hovered.then(|| {
            handles.iter().enumerate().filter_map(|(face, handle)| {
                let (uv, centre, _) = (*handle)?;
                if !over.on_handle(uv, mouse) {
                    return None;
                }
                let distance = ((uv[0] - mouse_uv[0]) * picture.size[0])
                    .hypot((uv[1] - mouse_uv[1]) * picture.size[1]);
                let depth = dot(sub(centre, picture.camera.eye()), picture.camera.forward());
                Some((face, distance, depth))
            }).min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2))).map(|(face, _, _)| face)
        }).flatten();

        if hovered && !io.want_text_input() && !io.key_alt() && !io.key_super() && !io.key_ctrl()
            && ui.is_key_pressed_with_repeat(Key::Tab, false)
        {
            self.volume_face = (self.volume_face.min(5) + if io.key_shift() { 5 } else { 1 }) % 6;
        }
        if io.key_alt() {
            return false;
        }

        // Register each on-screen square through the kit. Give an overlapping
        // hit to the nearest centre, breaking ties towards the camera.
        let cursor = ui.cursor_screen_pos();
        for face in nearest.into_iter().chain((0..6).filter(|&face| Some(face) != nearest)) {
            let Some((uv, _, _)) = handles[face] else { continue };
            let at = [0, 1].map(|i| picture.origin[i] + uv[i] * picture.size[i]);
            let min = [0, 1].map(|i| (at[i] - 10.0).max(picture.origin[i]));
            let size = [0, 1].map(|i| (at[i] + 10.0).min(picture.origin[i] + picture.size[i]) - min[i]);
            let tip = tips::Tip::new(FACE_NAMES[face], "Drag along the face normal to resize. Tab changes face. Return keeps the drag and Escape cancels it.");
            ui.set_cursor_screen_pos(min);
            let hit = touch::touch(ui, FACE_IDS[face], size, &tip);
            if hit.clicked {
                self.volume_face = face;
            }
        }
        ui.set_cursor_screen_pos(cursor);

        // The picture itself can already hold the mouse when its overlay is
        // submitted, so use the kit's projected hit for the press.
        if ui.is_mouse_clicked(MouseButton::Left)
            && let Some(face) = nearest
            && let Some((_, centre, normal)) = handles[face]
        {
            self.volume_face = face;
            let ray = picture.camera.ray(mouse_uv[0], mouse_uv[1], aspect);
            if let Some(plane) = DragPlane::new(centre, normal, &ray) {
                self.volume_drag = Some(FaceDrag {
                    world: desk.session.world_rev(),
                    index,
                    face,
                    before: frame,
                    preview: frame,
                    keep_opposite: self.volume_keep_opposite,
                    camera: *picture.camera,
                    plane,
                });
            }
        }
        self.volume_hover_face = nearest;
        nearest.is_some()
    }

    pub(super) fn draw_volume_faces(&self, ui: &Ui, desk: &Desk<'_>, picture: &Over<'_>) -> Vec<[f32; 4]> {
        if !self.volume_faces {
            return Vec::new();
        }
        let Some((index, stored)) = selected(desk) else { return Vec::new() };
        let frame = self.volume_drag.as_ref().map_or(stored, |drag| drag.preview);
        let Some(corners) = frame.corners() else { return Vec::new() };
        let over = marks::Over::new(picture.origin, picture.size);
        let aspect = picture.size[0] / picture.size[1].max(1.0);
        let project_to_picture = |at| project(picture.camera, aspect, at);
        let projected = corners.map(project_to_picture);
        let edges = |corners: [Option<[f32; 2]>; 4]| -> Vec<_> {
            (0..4).filter_map(|i| Some([corners[i]?, corners[(i + 1) % 4]?])).collect()
        };
        if let Some(drag) = &self.volume_drag
            && drag.changed_volume().is_some()
        {
            if let Some(start) = drag.before.corners() {
                let original = face_corners(drag.face).map(|i| project_to_picture(start[i]));
                over.dashed(&edges(original), tokens::LABEL);
            }
            if let Some((from, normal)) = centre_and_normal(&drag.before, drag.face)
                && let Some((to, _)) = centre_and_normal(&drag.preview, drag.face)
                && let (Some(a), Some(b)) = (project_to_picture(from), project_to_picture(to))
            {
                let delta = dot(sub(to, from), normal);
                let direction = if delta < 0.0 { "In" } else { "Out" };
                over.measure(ui, a, b, &format!("{direction} {:.2} units", delta.abs()));
            }
        }
        if let Some(outline) = frame.edges() {
            let lines: Vec<_> = outline.into_iter().filter_map(|[a, b]| {
                Some([project_to_picture(a)?, project_to_picture(b)?])
            }).collect();
            over.lines(&lines, tokens::GOLD, false);
        }
        // The name stands over its highest corner.
        let top = projected.iter().flatten().min_by(|a, b| a[1].total_cmp(&b[1]));
        if let Some(volumes) = desk.session.volumes()
            && let Some(top) = top.filter(|uv| uv.iter().all(|v| (0.0..=1.0).contains(v)))
        {
            let at = [0, 1].map(|i| picture.origin[i] + top[i] * picture.size[i]);
            over.chip(ui, [at[0], at[1] - tokens::size::TOOL - tokens::space::ICON], &volumes.label(index), tokens::TEXT);
        }
        let face = self.volume_face.min(5);
        let quad = face_corners(face).map(|i| projected[i]);
        if let [Some(a), Some(b), Some(c), Some(d)] = quad {
            over.wash(&[[a, b, c], [a, c, d]], tokens::MESH_FACE);
        }
        over.lines(&edges(quad), tokens::LINK, true);
        over.corners(&projected.into_iter().flatten().collect::<Vec<_>>());

        let mut bounds = Vec::new();
        for n in (0..6).filter(|&n| n != face).chain(std::iter::once(face)) {
            let Some(uv) = centre_and_normal(&frame, n).and_then(|(at, _)| project_to_picture(at)) else { continue };
            if !uv.iter().all(|v| (0.0..=1.0).contains(v)) {
                continue;
            }
            let at = [0, 1].map(|i| picture.origin[i] + uv[i] * picture.size[i]);
            let min = [at[0] - 5.0, at[1] - 5.0];
            overlay::record_overlay_block(FACE_NAMES[n], min, [10.0; 2]);
            bounds.push([min[0], min[1], at[0] + 5.0, at[1] + 5.0]);
            over.square(uv, n == face || self.volume_hover_face == Some(n));
        }
        bounds
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Frame {
        Frame {
            origin: [4.0, 5.0, 6.0],
            forward: [0.0, 2.0, 0.0],
            up: [0.0, 0.0, 3.0],
            size: [4.0, 6.0, 8.0],
        }
    }

    #[test]
    fn both_signs_on_every_rotated_axis_keep_the_opposite_face() {
        let before = frame();
        for face in 0..6 {
            let after = resize_face(&before, face, 2.0, true).unwrap();
            let (start, normal) = centre_and_normal(&before, face).unwrap();
            assert_eq!(centre_and_normal(&after, face).unwrap().0, add(start, scale(normal, 2.0)));
            assert_eq!(centre_and_normal(&after, face ^ 1), centre_and_normal(&before, face ^ 1));
            assert_eq!(after.size[face / 2], before.size[face / 2] + 2.0);
        }
    }

    #[test]
    fn symmetric_sizing_keeps_the_centre_and_moves_each_face_by_the_delta() {
        let before = frame();
        let after = resize_face(&before, 2, -1.0, false).unwrap();
        let (start, normal) = centre_and_normal(&before, 2).unwrap();
        assert_eq!(after.center(), before.center());
        assert_eq!(after.size, [4.0, 4.0, 8.0]);
        assert_eq!(centre_and_normal(&after, 2).unwrap().0, sub(start, normal));
    }

    #[test]
    fn shrinking_clamps_and_bad_input_is_rejected() {
        let before = frame();
        let after = resize_face(&before, 0, -100.0, true).unwrap();
        assert_eq!(after.size[0], MIN_SIDE);
        let a = centre_and_normal(&after, 1).unwrap().0;
        let b = centre_and_normal(&before, 1).unwrap().0;
        assert!(sub(a, b).iter().all(|v| v.abs() < 1e-5));
        assert_eq!(resize_face(&before, 6, 1.0, false), None);
        assert_eq!(resize_face(&before, 0, f32::NAN, false), None);
        assert_eq!(resize_face(&before, 0, f32::MAX, false), None);
        assert_eq!(resize_face(&Frame { up: before.forward, ..before }, 0, 1.0, true), None);
    }

    #[test]
    fn drag_plane_measures_along_the_axis_and_ignores_crosswise_motion() {
        let ray = |y, z| Ray { origin: [0.0, y, z], dir: [1.0, 0.0, 0.0] };
        let centre = [5.0, 2.0, 0.0];
        let axis = [0.0, 1.0, 0.0];
        let plane = DragPlane::new(centre, axis, &ray(2.5, 0.0)).unwrap();
        assert_eq!(plane.along(&ray(4.5, 7.0)).unwrap() - plane.start, 2.0);
        assert_eq!(plane.along(&ray(1.5, 7.0)).unwrap() - plane.start, -1.0);
        assert!(DragPlane::new(centre, [1.0, 0.0, 0.0], &ray(2.5, 0.0)).is_none());
    }
}
