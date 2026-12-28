//! The Light tool over the level (docs/apps/studio/lighting-editor.md, "In the
//! picture"): a dot at each light in its colour, how far the picked one
//! reaches, and what a press does. The arrows of the picked one are
//! [`super::lighting`]'s; what a press makes is `app::light_hand`'s.

use std::hash::{DefaultHasher, Hash, Hasher};

use dear_imgui_rs::{MouseButton, Ui};
use scenario_edit::geometry::{Camera, Vec3, cross, normalize, transform};

use super::picture_depth::Depth;
use super::selection_outline::{Outline, Style};
use super::stage::Stage;
use super::{GizmoOp, Pointer, Press, ViewportView, gizmo_snap};
use crate::app::level_tab::LevelTab;
use crate::app::light_hand::{Grab, placement};
use crate::app::lighting::Row;
use crate::app::rays::ground_hit;
use crate::theme::{ACCENT, faded};

/// How near a light's dot the pointer is to take it, and how far a press
/// moves before it moves something, in points.
const REACH: f32 = 10.0;
const SLOP: f32 = 4.0;
const DOT: f32 = 5.0;
const EDGE: [f32; 4] = [0.05, 0.06, 0.07, 0.9];
const WORDS: [f32; 4] = [1.0; 4];
/// A light whose colour is not known.
const PLAIN: [f32; 3] = [0.8; 3];
/// The pieces of a ring of its reach; every other one is drawn.
const PIECES: usize = 48;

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

    /// The light whose dot is under `pixel`: of several, the nearest to it.
    fn light(&self, rows: &[Row], pixel: [f32; 2]) -> Option<usize> {
        let far = |r: &Row| r.position.and_then(|p| self.at(p)).map(|p| apart(p, pixel)).filter(|d| *d <= REACH);
        let near = rows.iter().enumerate().filter(|(_, r)| dotted(r)).filter_map(|(n, r)| Some((n, far(r)?)));
        near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(n, _)| n)
    }
}

fn apart(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// A light tag's place is one of the lights that use it, which have their
/// own dots.
fn dotted(row: &Row) -> bool {
    use crate::app::lighting::LightKind;
    matches!(row.kind(), LightKind::Placed | LightKind::Emitter)
}

/// `to` in steps of `step` from `from`; anywhere with none.
fn stepped(from: Vec3, to: Vec3, step: Option<[f32; 3]>) -> Vec3 {
    let Some(step) = step else { return to };
    std::array::from_fn(|i| if step[i] > 0.0 { from[i] + ((to[i] - from[i]) / step[i]).round() * step[i] } else { to[i] })
}

/// A ring of `radius` round `at`, across `axis`.
fn ring(at: Vec3, axis: Vec3, radius: f32) -> Vec<Vec3> {
    let side = if axis[2].abs() > 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
    let u = normalize(cross(axis, side));
    let v = cross(axis, u);
    let turn = std::f32::consts::TAU / PIECES as f32;
    (0..PIECES)
        .map(|n| {
            let (s, c) = (n as f32 * turn).sin_cos();
            std::array::from_fn(|i| at[i] + (u[i] * c + v[i] * s) * radius)
        })
        .collect()
}

/// How far `row` reaches: rings, and the lines between them. A point has one
/// ring level with it and one upright; a cone its far end and its sides.
fn reach(row: &Row) -> (Vec<Vec<Vec3>>, Vec<[Vec3; 2]>) {
    let Some((at, far)) = row.position.zip(row.radius.filter(|r| *r > 0.0)) else { return Default::default() };
    let Some((aim, cone)) = row.aim.zip(row.cone) else {
        return (vec![ring(at, [0.0, 0.0, 1.0], far), ring(at, [1.0, 0.0, 0.0], far)], Vec::new());
    };
    let end = std::array::from_fn(|i| at[i] + aim[i] * far);
    // Past a right angle the sides would run off the level.
    let wide = far * (cone * 0.5).min(75.0).to_radians().tan();
    let end = ring(end, aim, wide);
    let sides = (0..4).map(|n| [at, end[n * PIECES / 4]]).collect();
    (vec![end], sides)
}

impl ViewportView {
    /// The pointer while the Light tool is in hand. Answers whether the tool
    /// took it.
    pub(super) fn light_input(&mut self, ui: &Ui, stage: &mut dyn Stage, pointer: &Pointer, press: Press, hovered: bool, size: [f32; 2]) -> bool {
        if stage.desk().level_tab != Some(LevelTab::Lighting) || self.tool_armed() {
            return false;
        }
        let pixel: [f32; 2] = std::array::from_fn(|i| pointer.uv[i] * size[i]);
        let under_way = stage.desk_mut().lighting_tool.grab.take();
        if let Some(grab) = under_way {
            crate::perf::keep_drawing("light gesture");
            if press.cancel {
                stage.desk_mut().lighting_tool.drag = None;
                return true;
            }
            let step = gizmo_snap(GizmoOp::Translate, &self.snap_now(ui));
            let next = follow(stage, pointer, grab, pixel, step);
            if ui.is_mouse_down(MouseButton::Left) && !press.released {
                stage.desk_mut().lighting_tool.grab = Some(next);
            } else {
                finish(stage, next);
            }
            return true;
        }
        if !press.pressed || !hovered || pointer.uv.iter().any(|c| !(0.0..=1.0).contains(c)) {
            return false;
        }
        stage.desk_mut().lighting_tool.said = None;
        let screen = Screen { camera: &pointer.camera, aspect: pointer.aspect, origin: [0.0; 2], size };
        let desk = stage.desk();
        let on = screen.light(&desk.lighting_tool.rows, pixel).map(|n| desk.lighting_tool.rows[n].clone());
        let ground = desk.session.surface_hit_visible(&pointer.ray, desk.layers);
        let nothing = on.is_none() && ground.is_none();
        let grab = match on {
            Some(row) => {
                stage.pick_light(Some(row.id.clone()));
                let held = placement(&row.id).zip(row.position);
                held.and_then(|(light, was)| {
                    let from = ground_hit(&pointer.ray, was[2])?;
                    Some(Grab::Light { light, from, was, pixel, moved: false })
                })
            }
            None => ground.map(|at| Grab::Next { at, ray: pointer.ray.dir, pixel, moved: false }),
        };
        if nothing {
            // The sky: let go of what was picked.
            stage.pick_light(None);
        }
        stage.desk_mut().lighting_tool.grab = grab;
        true
    }
}

/// `grab` with the pointer where it is now. The list and the picture show a
/// dragged light where it is held; the level changes when it is let go of.
fn follow(stage: &mut dyn Stage, pointer: &Pointer, grab: Grab, pixel: [f32; 2], step: Option<[f32; 3]>) -> Grab {
    match grab {
        Grab::Light { light, from, was, pixel: began, moved } => {
            let moved = moved || apart(pixel, began) > SLOP;
            if moved && let Some(p) = ground_hit(&pointer.ray, was[2]) {
                let to = stepped(was, [was[0] + p[0] - from[0], was[1] + p[1] - from[1], was[2]], step);
                stage.desk_mut().lighting_tool.drag = Some((light, to));
            }
            Grab::Light { light, from, was, pixel: began, moved }
        }
        Grab::Next { at, ray, pixel: began, moved } => Grab::Next { at, ray, pixel: began, moved: moved || apart(pixel, began) > SLOP },
    }
}

/// The button came up.
fn finish(stage: &mut dyn Stage, grab: Grab) {
    let done = match grab {
        Grab::Light { light, moved: true, .. } => {
            let Some((_, to)) = stage.desk().lighting_tool.drag.filter(|(d, _)| *d == light) else { return };
            let done = stage.move_light(&format!("placed:{light}"), to);
            stage.desk_mut().lighting_tool.drag = None;
            done
        }
        Grab::Next { at, ray, moved: false, .. } => stage.lay_light(at, ray),
        _ => Ok(()),
    };
    if let Err(why) = done {
        stage.desk_mut().lighting_tool.said = Some(why);
    }
}

#[derive(Default)]
pub(super) struct LightOutlines {
    picked: Outline,
    pointed: Outline,
}

/// The dots of the lights, and how far the picked one reaches, over the
/// picture `camera` drew.
pub(super) fn overlay(ui: &Ui, stage: &dyn Stage, camera: &Camera, origin: [f32; 2], size: [f32; 2], ink: &mut LightOutlines, depth: &Depth) {
    let desk = stage.desk();
    if desk.level_tab != Some(LevelTab::Lighting) {
        return;
    }
    let tool = desk.lighting_tool;
    let s = Screen { camera, aspect: size[0] / size[1].max(1.0), origin, size };
    let list = ui.get_window_draw_list();
    let mouse = ui.io().mouse_pos();
    let over = (0..2).all(|a| mouse[a] >= origin[a] && mouse[a] <= origin[a] + size[a]);
    let under = over.then(|| s.light(&tool.rows, mouse)).flatten();
    if let Some(row) = tool.selected.as_ref().and_then(|id| tool.rows.iter().find(|r| &r.id == id)).filter(|r| dotted(r)) {
        let ink = faded(ACCENT, 0.8);
        let (rings, sides) = reach(row);
        for ring in &rings {
            for n in (0..ring.len()).step_by(2) {
                if let Some((a, b)) = s.at(ring[n]).zip(s.at(ring[(n + 1) % ring.len()])) {
                    list.add_line(a, b, ink).thickness(1.5).build();
                }
            }
        }
        for [a, b] in &sides {
            if let Some((a, b)) = s.at(*a).zip(s.at(*b)) {
                list.add_line(a, b, faded(ACCENT, 0.5)).thickness(1.0).build();
            }
        }
    }
    let matrix = camera.view_proj(s.aspect);
    let mut picked_center = None;
    let mut pointed_center = None;
    for (n, row) in tool.rows.iter().enumerate().filter(|(_, r)| dotted(r)) {
        let drag = tool.drag.filter(|(i, _)| placement(&row.id) == Some(*i)).map(|(_, p)| p);
        let Some(p) = drag.or(row.position) else { continue };
        let Some(at) = s.at(p) else { continue };
        let picked = tool.selected.as_ref() == Some(&row.id);
        let center = transform(&matrix, [p[0], p[1], p[2], 1.0]);
        if picked {
            picked_center = Some(center);
        } else if under == Some(n) {
            pointed_center = Some(center);
        } else if depth.visible_clip(center) {
            list.add_circle(at, DOT + 1.5, EDGE).filled(true).build();
        }
        let [r, g, b] = row.colour.unwrap_or(PLAIN).map(|c| c.clamp(0.0, 1.0));
        let wide = DOT;
        if depth.visible_clip(center) {
            list.add_circle(at, wide, [r, g, b, 1.0]).filled(true).build();
        }
        crate::ui::kit::overlay::record_overlay_block("light", [at[0] - wide, at[1] - wide], [2.0 * wide; 2]);
        if under == Some(n) && !picked {
            let [w, h] = ui.calc_text_size(&row.name);
            let [x, y] = [at[0] + wide + 6.0, at[1] - h * 0.5];
            list.add_rect([x - 4.0, y - 2.0], [x + w + 4.0, y + h + 2.0], EDGE).filled(true).rounding(3.0).build();
            list.add_text([x, y], WORDS, &row.name);
        }
    }
    let rect = [origin[0], origin[1], size[0], size[1]];
    for (center, outline, style) in [
        (pointed_center, &mut ink.pointed, Style::Hovered),
        (picked_center, &mut ink.picked, Style::Selected),
    ] {
        let mut key = DefaultHasher::new();
        matrix.map(|v| v.map(f32::to_bits)).hash(&mut key);
        desk.session.world_rev().hash(&mut key);
        desk.layers.visible(scenario_edit::layers::LayerId::Structure).hash(&mut key);
        center.map(|p| p.map(f32::to_bits)).hash(&mut key);
        outline.update(key.finish(), size.map(|n| n.max(1.0) as u32), |o| {
            if let Some(center) = center {
                o.enable_depth();
                o.push_disc(center, DOT);
                o.apply_visibility(|p| depth.visible_clip(p));
            }
        });
        outline.draw(ui, rect, style);
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
    }

    #[test]
    fn a_ring_is_flat_across_its_axis_and_as_wide_as_it_says() {
        for axis in [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.6, 0.0, -0.8]] {
            for p in ring([1.0, 2.0, 3.0], axis, 5.0) {
                let d: Vec3 = std::array::from_fn(|i| p[i] - [1.0, 2.0, 3.0][i]);
                assert!((d.iter().map(|v| v * v).sum::<f32>().sqrt() - 5.0).abs() < 1e-3);
                assert!(d.iter().zip(axis).map(|(a, b)| a * b).sum::<f32>().abs() < 1e-3);
            }
        }
    }

    #[test]
    fn a_point_reaches_all_round_and_a_spot_where_it_shines() {
        let point = Row { position: Some([0.0; 3]), radius: Some(4.0), ..Row::default() };
        let (rings, sides) = reach(&point);
        assert_eq!((rings.len(), sides.len()), (2, 0));
        let spot = Row { aim: Some([0.0, 0.0, -1.0]), cone: Some(90.0), ..point.clone() };
        let (rings, sides) = reach(&spot);
        assert_eq!((rings.len(), sides.len()), (1, 4));
        assert!(rings[0].iter().all(|p| (p[2] + 4.0).abs() < 1e-3 && (p[0].hypot(p[1]) - 4.0).abs() < 1e-3));
        assert_eq!(reach(&Row { radius: None, ..point }).0.len(), 0, "it does not say how far");
    }

    #[test]
    fn a_dragged_light_goes_in_steps_from_where_it_was() {
        let from = [0.1, 0.0, 3.0];
        assert!(close(stepped(from, [1.3, 0.2, 3.0], Some([0.5; 3])), [1.1, 0.0, 3.0]));
        assert!(close(stepped(from, [1.3, 0.2, 3.0], None), [1.3, 0.2, 3.0]));
    }
}
