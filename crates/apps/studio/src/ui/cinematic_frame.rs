//! The Cinematics stage's frame (docs/apps/studio/cinematics.md, "Live in
//! a frame"): while it looks through the shot camera the stage is the
//! cutscene's picture, with the action- and title-safe guides and the
//! shot's name, the time and the lens burned in; **Step out** gives it a
//! free camera over every camera setup instead (drawn as frustums,
//! `viewport::cinematics::setup_pick`), and **Shot camera** steps back in.
//! The World camera the stage had before it looked through the shot is
//! kept and given back on the way out.
use std::cell::Cell;

use dear_imgui_rs::{MouseButton, Ui};
use scenario_edit::geometry::Camera;

use crate::app::cinematics::lanes;
use crate::app::cinematics::timeline;
use crate::app::{Action, App, CinematicAction};
use crate::theme;

/// The action-safe and title-safe shares of the picture.
pub const ACTION_SAFE: f32 = 0.9;
pub const TITLE_SAFE: f32 = 0.8;

thread_local! {
    /// The World camera from before the stage looked through the shot.
    static FREE: Cell<Option<Camera>> = const { Cell::new(None) };
}

/// The shot camera at the shown tick (the skim's, else the playhead's),
/// with the script's lens across a picture `aspect` wide over high.
pub fn shot_camera(app: &App, aspect: f32) -> Option<Camera> {
    let tool = &app.cinematics;
    let tick = tool.shown_tick();
    let placed = tool.camera_at_tick(tick)?;
    let mut camera = crate::app::cinematics::camera_at(placed.position, placed.orientation)?;
    let lens = tool.row().map_or(crate::play::camera::DEFAULT_FOV, |r| crate::app::cinematics::lens_at(&r.timeline, tick));
    camera.fov_y = crate::camera::drawn_vertical(crate::camera::vertical_of(lens), aspect);
    Some(camera)
}

/// Whether the stage looks through the shot camera this frame: a cutscene
/// with a camera is shown and the stage has not stepped out.
pub fn in_shot(app: &App) -> bool {
    !app.cinematics.step_out && app.cinematics.camera_at_tick(app.cinematics.shown_tick()).is_some()
}

/// Point the World camera through the shot (keeping the free one to give
/// back), or give the free one back once stepped out. Whether the stage
/// looks through the shot.
pub fn aim(app: &mut App, aspect: f32) -> bool {
    if in_shot(app) {
        if let Some(camera) = shot_camera(app, aspect) {
            if FREE.with(Cell::get).is_none() {
                FREE.with(|f| f.set(Some(*app.session.camera())));
            }
            if *app.session.camera() != camera {
                *app.session.camera_mut() = camera;
            }
            return true;
        }
    }
    if let Some(free) = FREE.with(Cell::take) {
        *app.session.camera_mut() = free;
    }
    false
}

/// The rects of the action-safe and title-safe guides inside the picture
/// at `rect` (`[x, y, w, h]`), as `[min, max]` corners.
pub fn safe_areas(rect: [f32; 4]) -> [[[f32; 2]; 2]; 2] {
    let inset = |share: f32| {
        let (dx, dy) = (rect[2] * (1.0 - share) * 0.5, rect[3] * (1.0 - share) * 0.5);
        [[rect[0] + dx, rect[1] + dy], [rect[0] + rect[2] - dx, rect[1] + rect[3] - dy]]
    };
    [inset(ACTION_SAFE), inset(TITLE_SAFE)]
}

/// The burn-in's corners: the shot (its number and point), the time and
/// the length, the scene, and the lens.
pub fn burn_in(app: &App) -> [String; 4] {
    let tool = &app.cinematics;
    let tick = tool.shown_tick();
    let d = tool.view.time;
    let Some(row) = tool.row() else {
        return Default::default();
    };
    let setups = lanes::setups(&row.timeline, &tool.shown_points());
    let shot = lanes::active(&setups, tick).map_or_else(|| "No shot".to_owned(), |i| format!("Shot {} \u{b7} {}", i + 1, setups[i].name));
    let time = format!("{} / {}", timeline::time_in(tick, d), timeline::time_in(row.timeline.ticks.max(tool.observed_end), d));
    let lens = format!("{:.0}\u{b0}", crate::app::cinematics::lens_at(&row.timeline, tick));
    [shot, time, row.name.clone(), lens]
}

/// The step-out switch's place at the top right of the picture at `rect`.
fn step_rect(ui: &Ui, rect: [f32; 4], label: &str) -> [[f32; 2]; 2] {
    let w = ui.calc_text_size(label)[0] + 34.0;
    let h = ui.text_line_height() + 8.0;
    let a = [rect[0] + rect[2] - w - 8.0, rect[1] + 8.0];
    [a, [a[0] + w, a[1] + h]]
}

fn step_label(app: &App) -> &'static str {
    if app.cinematics.step_out { "Shot camera" } else { "Step out" }
}

/// The step-out switch's press, taken before the stage draws so the
/// picture under it does not take it: whether it was clicked, and whether
/// the pointer is on it. Its look is [`frame`]'s.
pub fn step_press(ui: &Ui, app: &App, rect: [f32; 4]) -> (bool, bool) {
    if app.cinematics.row().is_none() {
        return (false, false);
    }
    let [a, z] = step_rect(ui, rect, step_label(app));
    let back = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos(a);
    ui.invisible_button("cine-step-out", [z[0] - a[0], z[1] - a[1]]);
    let hot = ui.is_item_hovered();
    let clicked = ui.is_item_clicked_with_button(MouseButton::Left);
    if hot {
        ui.set_item_tooltip(if app.cinematics.step_out {
            "Look through the shot camera again"
        } else {
            "Step out to a free camera over every camera setup: click a frustum to go to its shot"
        });
    }
    ui.set_cursor_screen_pos(back);
    (clicked, hot)
}

/// Over the stage's picture at `rect`: in the shot, the frame's guides and
/// the burn-in; always the step-out switch (`hot` under the pointer).
pub fn frame(ui: &Ui, app: &App, rect: [f32; 4], shot: bool, hot: bool) {
    if app.cinematics.row().is_none() {
        return;
    }
    let dl = ui.get_window_draw_list();
    let (lo, hi) = ([rect[0], rect[1]], [rect[0] + rect[2], rect[1] + rect[3]]);
    let _clip = dl.push_clip_rect(lo, hi, true);
    let line = ui.text_line_height();
    if shot {
        let [action, title] = safe_areas(rect);
        dl.add_rect(action[0], action[1], theme::faded(theme::TEXT, 0.28)).build();
        dl.add_rect(title[0], title[1], theme::faded(theme::TEXT, 0.16)).build();
        let c = [rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5];
        for (a, b) in [([c[0] - 8.0, c[1]], [c[0] + 8.0, c[1]]), ([c[0], c[1] - 8.0], [c[0], c[1] + 8.0])] {
            dl.add_line(a, b, theme::faded(theme::TEXT, 0.35)).build();
        }
        let [shot_name, time, scene, lens] = burn_in(app);
        let chip = |at: [f32; 2], text: &str, colour: [f32; 4]| {
            let w = ui.calc_text_size(text)[0];
            dl.add_rect(at, [at[0] + w + 10.0, at[1] + line + 4.0], theme::BURN_IN_CHIP).rounding(theme::pill_r(2.0, line + 4.0)).filled(true).build();
            dl.add_text([at[0] + 5.0, at[1] + 2.0], colour, text);
        };
        chip([action[0][0], action[0][1]], &shot_name, theme::TEXT);
        let tw = ui.calc_text_size(&time)[0] + 10.0;
        let skim = app.cinematics.skim.is_some_and(|t| t != app.cinematics.playhead);
        chip([action[1][0] - tw, action[1][1] - line - 4.0], &time, if skim { theme::ACCENT } else { theme::TEXT });
        chip([action[0][0], action[1][1] - line - 4.0], &scene, theme::DIM);
        let lw = ui.calc_text_size(&lens)[0] + 10.0;
        chip([action[1][0] - lw - tw - 6.0, action[1][1] - line - 4.0], &lens, theme::DIM);
        if skim {
            chip([action[1][0] - tw, action[1][1] - 2.0 * line - 10.0], "Skimming", theme::ACCENT);
        }
    }
    dl.add_rect(lo, hi, theme::faded(theme::TEXT, if shot { 0.35 } else { 0.15 })).build();
    // The step-out switch.
    let label = step_label(app);
    let [a, z] = step_rect(ui, rect, label);
    dl.add_rect(a, z, if hot { theme::faded(theme::RAISED, 1.0) } else { theme::OVER_PICTURE_SWITCH }).rounding(theme::control_r(theme::CONTROL_R)).filled(true).build();
    dl.add_rect(a, z, theme::faded(theme::TEXT, if hot { 0.6 } else { 0.25 })).rounding(theme::control_r(theme::CONTROL_R)).build();
    drop(_clip);
    drop(dl);
    let glyph = crate::theme::tool_glyph::ToolGlyph::StepOut;
    super::controls::paint_mark(ui, &theme::paint(), super::controls::Mark::Drawn(glyph), [a[0] + 14.0, (a[1] + z[1]) * 0.5], theme::TEXT);
    let dl = ui.get_window_draw_list();
    dl.add_text([a[0] + 26.0, a[1] + 4.0], theme::TEXT, label);
}

/// What the step-out switch's click asks.
pub fn step_action(app: &App) -> Action {
    Action::Cinematic(CinematicAction::StepOut(!app.cinematics.step_out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_safe_areas_sit_inside_the_picture() {
        let [action, title] = safe_areas([100.0, 50.0, 1600.0, 900.0]);
        let near = |got: [[f32; 2]; 2], want: [[f32; 2]; 2]| {
            got.iter().flatten().zip(want.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-3)
        };
        assert!(near(action, [[180.0, 95.0], [1620.0, 905.0]]), "{action:?}");
        assert!(near(title, [[260.0, 140.0], [1540.0, 860.0]]), "{title:?}");
    }
}
