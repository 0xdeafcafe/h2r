//! The Water tool over the World (docs/apps/studio/water.md): drag a
//! rectangle on the ground, drag its height by the handle over its centre
//! (Shift and the wheel raise and lower it too), drag a corner to resize it,
//! drag its body to move it, Delete removes it. The list of them and what
//! the picked one looks like are the World's Water pane
//! (`ui::screens::world`). The state and the writes are `app::water`; the
//! water itself is the game's picture: a gesture lets go into a package
//! write and a reload of the level's world, so this draws only the outline
//! and the handles.

use dear_imgui_rs::{Key, MouseButton, Ui};
use scenario_edit::geometry::{Camera, Vec3};

use super::desk::{Desk, DeskMut};
use super::{Pointer, Press};
use crate::app::blockout::{axis_param, ground_hit};
use crate::app::water::{self as w, Drag, snap};
use crate::ui::controls;

const ACCENT: [f32; 4] = crate::theme::ACCENT;
const OUTLINE: [f32; 4] = [0.45, 0.80, 1.0, 0.95];
const GHOST: [f32; 4] = [0.45, 0.80, 1.0, 0.55];
/// How near a handle the pointer is to take it, pixels.
const HANDLE_REACH: f32 = 10.0;
/// How far one notch of Shift and the wheel moves the height, world units.
const WHEEL_STEP: f32 = 0.125;
/// The least a gesture moves a height, a corner or a body to count, world
/// units.
const LEAST: f32 = 0.01;

struct Screen<'a> {
    camera: &'a Camera,
    aspect: f32,
    origin: [f32; 2],
    size: [f32; 2],
}

impl Screen<'_> {
    fn at(&self, p: Vec3) -> Option<[f32; 2]> {
        let s = self.camera.project(p, self.aspect)?;
        Some([self.origin[0] + s[0] * self.size[0], self.origin[1] + s[1] * self.size[1]])
    }
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The pointer while the Water tool is in hand. Answers whether the tool
/// took it (the ordinary tools then skip this frame).
pub(crate) fn input(ui: &Ui, desk: &mut DeskMut<'_>, pointer: &Pointer, press: Press, hovered: bool, size: [f32; 2]) -> bool {
    if !desk.water.on {
        return false;
    }
    let inside = hovered && pointer.uv.iter().all(|c| (0.0..=1.0).contains(c));
    let down = ui.is_mouse_down(MouseButton::Left);
    let here = [pointer.uv[0] * size[0], pointer.uv[1] * size[1]];

    // A gesture in hand: follow the pointer, and let go with the button.
    if let Some(drag) = desk.water.drag.clone() {
        let next = follow(&desk.read(), pointer, &drag);
        desk.water.drag = Some(next.unwrap_or(drag));
        if press.released || !down {
            if let Some(done) = desk.water.drag.take() {
                if counts(desk.water, &done) {
                    desk.water_finish(done);
                } else if matches!(done, Drag::Rect { .. }) {
                    // A click that made no water may be on the level's own.
                    desk.water.pick_ray = Some(pointer.ray);
                }
            }
        }
        crate::perf::keep_drawing("water gesture");
        return true;
    }
    if press.cancel {
        return false;
    }
    if !inside {
        return false;
    }
    if (ui.is_key_pressed(Key::Delete) || ui.is_key_pressed(Key::Backspace)) && desk.water.selected.is_some() {
        desk.water_remove_selected();
        return true;
    }
    // Shift and the wheel over the picked surface raise or lower it.
    let io = ui.io();
    if io.key_shift()
        && io.mouse_wheel() != 0.0
        && let Some(s) = desk.water.selected.as_deref().and_then(|id| desk.water.doc().get(id)).cloned()
    {
        let height = snap(s.height + io.mouse_wheel().signum() * WHEEL_STEP);
        if let Err(e) = desk.water_set(&s.id, None, Some(height), None) {
            desk.error(e);
        }
        return true;
    }
    if !press.pressed {
        return false;
    }

    // A press: a handle of the picked surface, its body, another surface,
    // or bare ground for a new rectangle.
    let on = |p: Vec3| {
        pointer
            .camera
            .project(p, pointer.aspect)
            .is_some_and(|s| dist([s[0] * size[0], s[1] * size[1]], here) <= HANDLE_REACH)
    };
    let picked = desk.water.selected.as_deref().and_then(|id| desk.water.doc().get(id)).cloned();
    if let Some(s) = &picked {
        if on(w::height_handle(s)) {
            desk.water.drag = Some(Drag::Height { id: s.id.clone(), height: s.height });
            return true;
        }
        if let Some(corner) = w::corners(s).iter().position(|c| on(*c)) {
            let c = w::corners(s)[corner];
            desk.water.drag = Some(Drag::Corner { id: s.id.clone(), corner, at: [c[0], c[1]] });
            return true;
        }
        if let Some(g) = ground_hit(&pointer.ray, s.height).filter(|g| s.covers([g[0], g[1]])) {
            desk.water.drag = Some(Drag::Move { id: s.id.clone(), grab: [g[0], g[1]], at: [g[0], g[1]] });
            return true;
        }
    }
    if let Some(id) = desk.water.pick(&pointer.ray) {
        let g = desk.water.doc().get(&id).and_then(|s| ground_hit(&pointer.ray, s.height));
        desk.water.select_placed(Some(id.clone()));
        if let Some(g) = g {
            desk.water.drag = Some(Drag::Move { id, grab: [g[0], g[1]], at: [g[0], g[1]] });
        }
        return true;
    }
    desk.water.deselect();
    if let Some(g) = desk.session.surface_hit_visible(&pointer.ray, desk.layers) {
        let from = [snap(g[0]), snap(g[1]), snap(g[2])];
        desk.water.drag = Some(Drag::Rect { from, to: from });
    } else {
        desk.water.pick_ray = Some(pointer.ray);
    }
    true
}

/// `drag` moved to where the pointer is now; `None` when the pointer meets
/// nothing to move it to.
fn follow(desk: &Desk<'_>, pointer: &Pointer, drag: &Drag) -> Option<Drag> {
    match drag {
        Drag::Rect { from, .. } => {
            let g = desk.session.surface_hit_visible(&pointer.ray, desk.layers)?;
            Some(Drag::Rect { from: *from, to: [snap(g[0]), snap(g[1]), from[2]] })
        }
        Drag::Height { id, .. } => {
            let s = desk.water.doc().get(id)?;
            let t = axis_param(&pointer.ray, s.centre(), [0.0, 0.0, 1.0])?;
            Some(Drag::Height { id: id.clone(), height: snap(s.centre()[2] + t) })
        }
        Drag::Corner { id, corner, .. } => {
            let s = desk.water.doc().get(id)?;
            let g = ground_hit(&pointer.ray, s.height)?;
            Some(Drag::Corner { id: id.clone(), corner: *corner, at: [snap(g[0]), snap(g[1])] })
        }
        Drag::Move { id, grab, .. } => {
            let s = desk.water.doc().get(id)?;
            let g = ground_hit(&pointer.ray, s.height)?;
            Some(Drag::Move { id: id.clone(), grab: *grab, at: [grab[0] + snap(g[0] - grab[0]), grab[1] + snap(g[1] - grab[1])] })
        }
    }
}

/// Whether letting go of `drag` changes anything: a rectangle needs both
/// sides, the others a move.
fn counts(water: &w::Water, drag: &Drag) -> bool {
    match drag {
        Drag::Rect { from, to } => (to[0] - from[0]).abs() >= level_packs::water_authored::MIN_SIDE && (to[1] - from[1]).abs() >= level_packs::water_authored::MIN_SIDE,
        Drag::Height { id, height } => water.doc().get(id).is_some_and(|s| (s.height - height).abs() >= LEAST),
        Drag::Corner { id, corner, at } => water
            .doc()
            .get(id)
            .is_some_and(|s| w::corner_moved(s.rect, *corner, *at).iter().zip(s.rect).any(|(a, b)| (a - b).abs() >= LEAST)),
        Drag::Move { grab, at, .. } => (at[0] - grab[0]).abs() >= LEAST || (at[1] - grab[1]).abs() >= LEAST,
    }
}

/// The outline of each surface, and the picked one's handles, for the game
/// to draw in its own frame (`super::world_marks`).
pub(crate) fn world(desk: &Desk<'_>, marks: &mut super::world_marks::Marks) {
    if !desk.water.on {
        return;
    }
    for s in desk.water.shown() {
        let picked = desk.water.selected.as_deref() == Some(s.id.as_str());
        marks.polyline(&s.ring(), true, if picked { ACCENT } else { OUTLINE }, 2.0);
    }
}

/// The surfaces' outlines and the picked one's handles, over the picture
/// `camera` drew.
pub(crate) fn overlay(ui: &Ui, desk: &mut DeskMut<'_>, camera: &Camera, origin: [f32; 2], size: [f32; 2], by_game: bool) {
    if !desk.water.on {
        return;
    }
    let s = Screen { camera, aspect: size[0] / size[1].max(1.0), origin, size };
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
    let shown = desk.water.shown();
    let making = matches!(desk.water.drag, Some(Drag::Rect { .. }));
    for (i, surface) in shown.iter().enumerate() {
        let picked = desk.water.selected.as_deref() == Some(surface.id.as_str());
        let ghost = making && i + 1 == shown.len();
        if !by_game {
            let ring: Vec<[f32; 2]> = surface.ring().into_iter().filter_map(|p| s.at(p)).collect();
            let colour = if ghost { GHOST } else if picked { ACCENT } else { OUTLINE };
            if ring.len() == 4 {
                for k in 0..4 {
                    list.add_line(ring[k], ring[(k + 1) % 4], colour).thickness(2.0).build();
                }
            }
        }
        if picked && !ghost {
            for c in w::corners(surface) {
                if let Some(p) = s.at(c) {
                    list.add_rect([p[0] - 4.0, p[1] - 4.0], [p[0] + 4.0, p[1] + 4.0], ACCENT).filled(true).build();
                    controls::record_overlay_block("water corner", [p[0] - 4.0, p[1] - 4.0], [8.0, 8.0]);
                }
            }
            // The height handle: a stem down to the ground under the
            // surface's centre, and a ring on the surface.
            let at = w::height_handle(surface);
            if let Some(p) = s.at(at) {
                if let Some(foot) = s.at([at[0], at[1], at[2] - 1.0]) {
                    list.add_line(p, foot, ACCENT).thickness(1.0).build();
                }
                list.add_circle(p, 7.0, ACCENT).thickness(2.0).build();
                list.add_circle(p, 2.5, ACCENT).filled(true).build();
                controls::record_overlay_block("water height handle", [p[0] - 7.0, p[1] - 7.0], [14.0, 14.0]);
            }
        }
    }
    if let Some(b) = desk.water.builtin_selected.as_deref().and_then(|id| desk.water.built_in.iter().find(|b| b.id == id))
        && let Some(p) = s.at(b.centre)
    {
        list.add_circle(p, 7.0, ACCENT).thickness(2.0).build();
        controls::record_overlay_block("built-in water", [p[0] - 7.0, p[1] - 7.0], [14.0, 14.0]);
    }
}
