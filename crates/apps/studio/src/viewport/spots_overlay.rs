//! The Bot superbounce spots layer over the game's picture, so it stays
//! visible while a level plays (docs/apps/studio/editor-play.md, "Walk
//! here and Launch"): the same posts, strips and lips as the viewport's
//! overlay ([`super::nav`]), coloured by what the files say of each spot,
//! drawn on the CPU through the draw list with the picture's camera.
use dear_imgui_rs::Ui;
use scenario_edit::geometry::Camera;
use scenario_edit::layers::LayerId;
use scenario_edit::nav_view::NavPick;

use super::desk::Desk;

/// The farthest a line's end may be from the eye (world units): the
/// nearer spots are the ones to try, and a whole map's would hide the game.
pub const REACH: f32 = 70.0;

/// Whether the layer draws over the picture now.
pub fn shown(desk: &Desk<'_>) -> bool {
    desk.layers.visible(LayerId::BotSpots) && desk.session.bot_nav().is_some()
}

/// The spots' posts, strips and lips in world space, for the game to draw
/// (`super::world_marks`). They carry no distance limit ([`REACH`]
/// belongs to the camera): the game's depth test hides what the level
/// covers.
pub(super) fn world(desk: &Desk<'_>, marks: &mut super::world_marks::Marks) {
    if !shown(desk) {
        return;
    }
    let Some(bots) = desk.session.bot_nav() else { return };
    let selected = match desk.session.selected_nav() {
        Some(NavPick::Spot(i)) => Some(i),
        _ => None,
    };
    for pair in super::nav::spot_lines(bots, selected).chunks_exact(2) {
        let [r, g, b] = pair[0].color;
        marks.line(pair[0].position, pair[1].position, [r, g, b, 0.9], 2.0);
    }
}

/// Draw the spots over the picture at `rect` (origin and size) seen from
/// `cam`.
pub(super) fn overlay(ui: &Ui, desk: &Desk<'_>, cam: &Camera, rect: [f32; 4], by_game: bool) {
    if !shown(desk) || by_game {
        return;
    }
    let Some(bots) = desk.session.bot_nav() else { return };
    let selected = match desk.session.selected_nav() {
        Some(NavPick::Spot(i)) => Some(i),
        _ => None,
    };
    let aspect = rect[2] / rect[3].max(1.0);
    let eye = cam.eye();
    let screen = |p: [f32; 3]| {
        cam.project(p, aspect)
            .map(|[x, y]| [rect[0] + x * rect[2], rect[1] + y * rect[3]])
    };
    let near = |p: [f32; 3]| {
        let d = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
        d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= REACH * REACH
    };
    let dl = ui.get_window_draw_list();
    let _clip = dl.push_clip_rect([rect[0], rect[1]], [rect[0] + rect[2], rect[1] + rect[3]], true);
    for pair in super::nav::spot_lines(bots, selected).chunks_exact(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if !near(a.position) && !near(b.position) {
            continue;
        }
        let (Some(from), Some(to)) = (screen(a.position), screen(b.position)) else { continue };
        let [r, g, bl] = a.color;
        dl.add_line(from, to, [r, g, bl, 0.9]).thickness(2.0).build();
    }
}
