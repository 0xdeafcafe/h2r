//! The round of a clanker's training that is watched, over the level
//! (docs/apps/studio/design/training.md, "Watching a round"): each bot as a
//! post in its team's colour with the way it looks and the way it came,
//! ringed when it is one that learns, and a cross where one was killed. One
//! whose own model is in the picture (`play::bodies`) has no post.
use dear_imgui_rs::Ui;
use scenario_edit::geometry::{Camera, Vec3};

use super::desk::Desk;
use crate::app::training::Watching;
use crate::theme;

/// How tall a bot's post is, how far its look reaches, the ring at the feet
/// of one that learns and half a cross, in world units.
const TALL: f32 = 0.7;
const LOOK: f32 = 0.8;
const RING: f32 = 0.35;
const CROSS: f32 = 0.25;
const RING_SIDES: usize = 16;

/// A line through the level.
struct Stroke {
    points: Vec<Vec3>,
    colour: [f32; 4],
    width: f32,
}

fn up(p: Vec3, by: f32) -> Vec3 {
    [p[0], p[1], p[2] + by]
}

/// `undrawn` is what the picture lacks of a run it draws, `None` when it
/// draws none.
fn strokes(round: &Watching, undrawn: Option<&[u32]>) -> Vec<Stroke> {
    let ink = |team: u8| {
        let [r, g, b] = theme::team_color(i64::from(team)).map(|v| f32::from(v) / 255.0);
        [r, g, b, 1.0]
    };
    let mut out = Vec::new();
    for (track, at, yaw) in round.now() {
        let colour = ink(track.team);
        let head = up(at, TALL);
        let mut way: Vec<Vec3> = round.trail(track);
        way.push(at);
        out.push(Stroke { points: way, colour: theme::faded(colour, 0.5), width: 1.5 });
        if !round.has_model(track, undrawn) {
            out.push(Stroke { points: vec![at, head], colour, width: 5.0 });
            out.push(Stroke { points: vec![head, [head[0] + LOOK * yaw.cos(), head[1] + LOOK * yaw.sin(), head[2]]], colour, width: 2.0 });
        }
        if track.learner {
            let side = |n: usize| std::f32::consts::TAU * n as f32 / RING_SIDES as f32;
            let ring = (0..=RING_SIDES).map(|n| [at[0] + RING * side(n).cos(), at[1] + RING * side(n).sin(), at[2] + 0.02]).collect();
            out.push(Stroke { points: ring, colour, width: 2.0 });
        }
    }
    for fell in round.just_fell() {
        let Some(at) = fell.place else { continue };
        for (x, y) in [(CROSS, CROSS), (CROSS, -CROSS)] {
            out.push(Stroke { points: vec![[at[0] - x, at[1] - y, at[2] + CROSS], [at[0] + x, at[1] + y, at[2] + CROSS]], colour: theme::ERROR, width: 3.0 });
        }
    }
    out
}

/// In world space, for the game to draw (`super::world_marks`).
pub(super) fn world(desk: &Desk<'_>, marks: &mut super::world_marks::Marks) {
    for s in desk.round.map(|round| strokes(round, None)).into_iter().flatten() {
        marks.polyline(&s.points, false, s.colour, s.width);
    }
}

/// Over the picture at `rect` (origin and size), when the game does not
/// draw it.
pub(super) fn overlay(ui: &Ui, desk: &Desk<'_>, cam: &Camera, rect: [f32; 4], by_game: bool) {
    let Some(round) = desk.round else { return };
    if round.playing {
        crate::perf::keep_drawing("training-round");
    }
    if by_game {
        return;
    }
    let aspect = rect[2] / rect[3].max(1.0);
    let screen = |p: Vec3| cam.project(p, aspect).map(|[x, y]| [rect[0] + x * rect[2], rect[1] + y * rect[3]]);
    let dl = ui.get_window_draw_list();
    let _clip = dl.push_clip_rect([rect[0], rect[1]], [rect[0] + rect[2], rect[1] + rect[3]], true);
    for s in strokes(round, desk.undrawn) {
        for pair in s.points.windows(2) {
            if let (Some(a), Some(b)) = (screen(pair[0]), screen(pair[1])) {
                dl.add_line(a, b, s.colour).thickness(s.width).build();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bot_is_a_post_with_its_look_and_one_that_learns_has_a_ring() {
        let mut round = crate::app::training::watch::tests::round();
        round.at = 2.0;
        let all = strokes(&round, Some(&[]));
        assert_eq!(all.len(), 7, "nothing is known of its characters");
        let all = strokes(&round, None);
        // A way, a post and a look each, and the learner's ring.
        assert_eq!(all.len(), 7);
        let rings = all.iter().filter(|s| s.points.len() == RING_SIDES + 1).count();
        assert_eq!(rings, 1);
        // The red one was just killed: its place is crossed, and it is gone.
        round.at = 5.0;
        let all = strokes(&round, None);
        assert_eq!(all.iter().filter(|s| s.colour == theme::ERROR).count(), 2);
        assert_eq!(all.len(), 6);
    }
}
