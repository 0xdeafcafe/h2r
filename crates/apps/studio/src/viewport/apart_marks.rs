//! The last look at a level that runs with no picture, over the open level
//! (docs/apps/studio/playtest.md, "A campaign level with no picture"): a post
//! for each character and vehicle, with the way it aims and a tick at each
//! joint of its pose, and a small cross for anything else. Where the picture
//! has their own models (`play::bodies`), only what it lacks is marked.
use dear_imgui_rs::Ui;
use scenario_edit::geometry::{Camera, Vec3};

use super::desk::Desk;
use crate::play::apart::Look;
use crate::theme;

/// How far an aim reaches, half a joint's tick and half a thing's cross, in
/// world units.
const AIM: f32 = 0.8;
const JOINT: f32 = 0.02;
const CROSS: f32 = 0.08;

struct Stroke {
    points: [Vec3; 2],
    colour: [f32; 4],
    width: f32,
}

/// `undrawn` is what the picture lacks of a run it draws, `None` when it
/// draws none.
fn strokes(look: &Look, undrawn: Option<&[u32]>) -> Vec<Stroke> {
    let rgb = |[r, g, b]: [u8; 3]| [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, 1.0];
    let mut out = Vec::new();
    for t in look.things.iter().filter(|t| undrawn.is_none_or(|lacks| lacks.contains(&t.id))) {
        let [x, y, z] = t.at;
        if !t.is_unit() {
            let colour = theme::faded(rgb(theme::NEUTRAL_COLOR), 0.5);
            out.push(Stroke { points: [[x - CROSS, y, z], [x + CROSS, y, z]], colour, width: 1.5 });
            out.push(Stroke { points: [[x, y - CROSS, z], [x, y + CROSS, z]], colour, width: 1.5 });
            continue;
        }
        let colour = rgb(t.team.map_or(theme::NEUTRAL_COLOR, |n| theme::team_color(i64::from(n))));
        out.push(Stroke { points: [[x, y, z - t.round], [x, y, z + t.round]], colour, width: if t.player { 6.0 } else { 3.0 } });
        if let Some(a) = t.aim {
            out.push(Stroke { points: [t.at, std::array::from_fn(|i| t.at[i] + a[i] * AIM)], colour, width: 2.0 });
        }
        out.extend(t.joints.iter().map(|j| Stroke { points: [[j[0], j[1], j[2] - JOINT], [j[0], j[1], j[2] + JOINT]], colour, width: 3.0 }));
    }
    out
}

/// In world space, for the game to draw (`super::world_marks`).
pub(super) fn world(desk: &Desk<'_>, marks: &mut super::world_marks::Marks) {
    for s in desk.apart.map(|look| strokes(look, None)).into_iter().flatten() {
        marks.polyline(&s.points, false, s.colour, s.width);
    }
}

/// Over the picture at `rect` (origin and size), when the game does not
/// draw it.
pub(super) fn overlay(ui: &Ui, desk: &Desk<'_>, cam: &Camera, rect: [f32; 4], by_game: bool) {
    let Some(look) = desk.apart.filter(|_| !by_game) else { return };
    let aspect = rect[2] / rect[3].max(1.0);
    let screen = |p: Vec3| cam.project(p, aspect).map(|[x, y]| [rect[0] + x * rect[2], rect[1] + y * rect[3]]);
    let dl = ui.get_window_draw_list();
    let _clip = dl.push_clip_rect([rect[0], rect[1]], [rect[0] + rect[2], rect[1] + rect[3]], true);
    for s in strokes(look, desk.undrawn) {
        if let (Some(a), Some(b)) = (screen(s.points[0]), screen(s.points[1])) {
            dl.add_line(a, b, s.colour).thickness(s.width).build();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_is_a_post_with_its_aim_and_joints_and_a_crate_a_cross() {
        let all = strokes(&crate::play::apart::tests::look(), None);
        // A post, an aim and two joints, then the crate's two lines.
        assert_eq!(all.len(), 6);
        assert_eq!(all[0].points, [[1.0, 2.0, 2.5], [1.0, 2.0, 3.5]]);
        assert_eq!(all[1].points[1], [1.0, 2.8, 3.0]);
        let lacks = |ids: &[u32]| strokes(&crate::play::apart::tests::look(), Some(ids)).len();
        assert_eq!((lacks(&[]), lacks(&[7])), (0, 4), "only what has no model yet");
    }
}
