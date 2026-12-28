//! Placement precision settings, nudge keys and the viewport measurements
//! exposed through the editor's tool API.

use dear_imgui_rs::{Key, Ui};

use crate::app::shortcuts::Command;
use crate::app::{Action, App};
use crate::theme::{self, icon};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::form::Settings;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::rich::{self, MenuItem, MenuRow};
use crate::ui::kit::popup_anchor;
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::viewport::placing::{self, Nudge};
use crate::viewport::{ANGLE_STEPS, GRID_STEPS, ViewportView};

/// The movement and turn steps offered for a nudge key.
pub const NUDGE_STEPS: [f32; 6] = [0.01, 0.05, 0.1, 0.25, 0.5, 1.0];
pub const ANGLE_NUDGE_STEPS: [f32; 6] = [1.0, 5.0, 15.0, 30.0, 45.0, 90.0];

/// Opens the precision settings beside their kit button.
pub(super) fn button(ui: &Ui, app: &mut App, viewport: &mut ViewportView) -> bool {
    let does = "Change nudge steps, snap and ground settings";
    let key = Bound::Shell(Command::Tool("options"));
    if Tool::new("tool-options", Icon::Settings, "Tool options", does).key(key).show(ui) {
        popup_anchor::open_popup_below(ui, "tool-options");
    }
    let hovered = ui.is_item_hovered();
    let _style = popup_anchor::style(ui);
    if let Some(_popup) = popup_anchor::begin_popup_below(ui, "tool-options") {
        controls(ui, app, viewport);
    }
    hovered
}

fn step(ui: &Ui, id: &str, tip: Tip<'_>, suffix: &str, width: f32, value: &mut f32, steps: &[f32]) -> bool {
    let shown = format!("{value}{suffix}");
    let labels: Vec<_> = steps.iter().map(|value| format!("{value}{suffix}")).collect();
    let words: Vec<_> = labels.iter().map(String::as_str).collect();
    let current = steps.iter().position(|step| *step == *value).unwrap_or(steps.len());
    let label = theme::hidden(id);
    let Some(index) = Combo::from_label(&label, tip, &shown, width).choose(ui, &words, current) else { return false };
    *value = steps[index];
    true
}

fn toggle(ui: &Ui, id: &str, glyph: &'static str, tip: Tip<'_>, value: &mut bool, width: f32) {
    let item = MenuItem::new((), id, glyph, tip.name, tip.does).switch(*value);
    if rich::rich_row(ui, &item, width) {
        *value = !*value;
    }
}

/// Settings the tool bars do not show, with independent snap switches
/// for work that needs only the grid or only the angle.
pub(super) fn controls(ui: &Ui, app: &mut App, viewport: &mut ViewportView) {
    let readout_tip = Tip::new("Viewport status line", "Show pointer, camera, speed, selection and picture size");
    let rows = [MenuRow::Item(MenuItem::new((), "options-readout", icon::SCROLL, readout_tip.name, readout_tip.does))];
    let width = rich::rich_width(ui, &rows);
    let snap = &mut viewport.snap;
    let options = &mut app.tool_options;

    rich::menu_group(ui, "Snap", width);
    let settings = Settings::new(ui, &["Grid step", "Angle step", "Move step", "Turn step", "Slope limit"]);
    toggle(ui, "Toggle grid snapping", icon::MAP, Tip::new("Snap to grid", "Moves land on grid steps"), &mut snap.grid, width);
    if settings.show(ui, "Grid step", |w| {
        let tip = Tip::new("Grid step", "How far one snapped move jumps");
        step(ui, "Grid step", tip, " wu", w, &mut snap.grid_step, &GRID_STEPS)
    }) {
        snap.grid = true;
    }
    toggle(ui, "Toggle angle snapping", icon::ROTATE, Tip::new("Snap angles", "Turns land on angle steps"), &mut snap.angle, width);
    if settings.show(ui, "Angle step", |w| {
        let tip = Tip::new("Angle step", "How far one snapped turn jumps");
        step(ui, "Angle step", tip, "°", w, &mut snap.angle_step, &ANGLE_STEPS)
    }) {
        snap.angle = true;
    }

    rich::menu_group(ui, "Nudge", width);
    settings.show(ui, "Move step", |w| {
        let tip = Tip::new("Move step", "How far the arrow and page keys move the selection");
        step(ui, "nudge", tip, " wu", w, &mut options.nudge, &NUDGE_STEPS);
    });
    settings.show(ui, "Turn step", |w| {
        let tip = Tip::new("Turn step", "How far Shift with an arrow or page key turns the selection");
        step(ui, "angle-nudge", tip, "°", w, &mut options.angle_nudge, &ANGLE_NUDGE_STEPS);
    });

    rich::menu_group(ui, "Ground", width);
    let tip = Tip::new("Gravity", "A new or nudged placement rests on the surface below");
    toggle(ui, "options-gravity", icon::MOVE, tip, &mut options.gravity, width);
    let tip = Tip::new("Slide along the ground", "A drag follows the surface. Hold Shift to slide for one drag");
    toggle(ui, "Slide along the ground", icon::MOVE, tip, &mut options.slide, width);
    let tip = Tip::new("Align to the surface", "Snapping and sliding turn a placement to the slope");
    toggle(ui, "Align to the surface", icon::FOCUS, tip, &mut options.ground_align, width);
    settings.show(ui, "Slope limit", |w| {
        let tip = Tip::new("Slope limit", "With gravity, refuses a nudge onto a surface steeper than this");
        if Number::new("max-nudge-slope", tip, w)
            .ends([0.0, 90.0]).step(0.5, 1).unit("°").show(ui, &mut options.max_slope)
            && !options.max_slope.is_finite()
        {
            options.max_slope = 45.0;
        }
    });

    toggle(ui, "options-readout", icon::SCROLL, readout_tip, &mut options.readout, width);
    if options.readout {
        let line = readout(app);
        crate::ui::kit::words::paragraph(ui, &line, theme::TEXT, width);
    }
}

/// The nudge keys over the viewport: the arrows move the selection along
/// the camera's heading, PgUp and PgDn raise and lower it, and with Shift
/// the arrows turn it (left and right yaw, up and down pitch) and PgUp
/// and PgDn roll it. Local axes ([`crate::viewport::ViewportView::local`])
/// move it along its own.
pub(super) fn nudge_keys(ui: &Ui, app: &App, local: bool, actions: &mut Vec<Action>) {
    let io = ui.io();
    if io.want_text_input() || io.key_ctrl() || io.key_super() || io.key_alt() {
        return;
    }
    let table: [(Key, Nudge, Nudge); 6] = [
        (Key::UpArrow, Nudge::Forward, Nudge::PitchUp),
        (Key::DownArrow, Nudge::Back, Nudge::PitchDown),
        (Key::LeftArrow, Nudge::Left, Nudge::YawLeft),
        (Key::RightArrow, Nudge::Right, Nudge::YawRight),
        (Key::PageUp, Nudge::Up, Nudge::RollRight),
        (Key::PageDown, Nudge::Down, Nudge::RollLeft),
    ];
    for (key, plain, shifted) in table {
        if ui.is_key_pressed(key) {
            let nudge = if io.key_shift() { shifted } else { plain };
            actions.extend(nudge_actions(app, nudge, local));
        }
    }
}

/// The actions one nudge key makes of the selection: its new position and
/// turn as one gesture, or nothing (with the reason in the log) when
/// nothing is selected or the slope limit refuses.
pub fn nudge_actions(app: &App, key: Nudge, local: bool) -> Vec<Action> {
    match nudge_result(app, key, local) {
        Ok((position, ypr)) => vec![Action::GestureSet { position, ypr }, Action::EndGesture],
        Err(_) => Vec::new(),
    }
}

/// What a nudge key makes of the selected placement (position, then yaw,
/// pitch, roll in radians), or why it makes nothing.
pub fn nudge_result(app: &App, key: Nudge, local: bool) -> Result<([f32; 3], [f32; 3]), String> {
    let at = app
        .session
        .selected_transform()
        .ok_or("nothing is selected")?;
    placing::nudge(
        &app.tool_options,
        app.session.world().0,
        &at,
        key,
        app.session.camera().yaw,
        local,
    )
}

pub(crate) fn selection_count(app: &App) -> usize {
    if app.blockout.on {
        return app.blockout.picked().len();
    }
    if app.areas.mode == crate::app::bsp_areas::AreaMode::Geometry {
        return usize::from(app.areas.selected.is_some());
    }
    app.session.selection().len()
        + usize::from(app.session.selected_volume().is_some()
            || app.session.selected_surface().is_some()
            || app.session.selected_nav().is_some()
            || app.session.selected_stood().is_some())
}

pub(crate) fn readout_eye(app: &App) -> Option<[f32; 3]> {
    app.tool_options.shown.map_or_else(|| Some(app.session.camera().eye()), |v| v.eye)
}

/// The UI and tool.readout describe the same displayed picture.
fn readings(app: &App) -> [String; 5] {
    let xyz = |point: Option<[f32; 3]>| point.map_or_else(
        || "—".to_owned(),
        |[x, y, z]| format!("{x:.1}, {y:.1}, {z:.1}"),
    );
    let shown = app.tool_options.shown;
    let pointer = shown.filter(|_| app.tool_options.readout).and_then(|v| v.hit);
    let dimensions = shown.map_or_else(|| "—".to_owned(), |v| {
        let [w, h] = v.pixels;
        format!("{w}×{h}")
    });
    [
        xyz(pointer),
        xyz(readout_eye(app)),
        format!("{:.1} wu/s", app.fly_speed()),
        selection_count(app).to_string(),
        dimensions,
    ]
}

fn full_line([hit, camera, speed, count, size]: &[String; 5]) -> String {
    format!("Pointer {hit}  ·  Camera {camera}  ·  Speed {speed}  ·  {count} selected  ·  {size} px")
}

pub fn readout(app: &App) -> String {
    full_line(&readings(app))
}

const FIELD_GAP: f32 = 12.0;

fn visible_fields(mut room: f32, widths: [f32; 5]) -> [bool; 5] {
    let mut gap = 0.0;
    widths.map(|width| {
        if width + gap > room {
            return false;
        }
        room -= width + gap;
        gap = FIELD_GAP;
        true
    })
}

/// Measurements overlay the picture, with no row reserved beneath it.
pub(crate) fn footer_height(_app: &App) -> f32 {
    0.0
}

pub(super) fn footer(ui: &Ui, app: &App, fonts: &theme::Fonts, rect: super::frame::Rect) {
    if !app.tool_options.readout || app.tool_options.shown.is_none() {
        return;
    }
    let inset = space::WORD;
    let room = rect.size[0] - 4.0 * inset;
    if room < size::TOOL {
        return;
    }
    let values = readings(app);
    let [hit, eye, speed, count, pixels] = &values;
    let fields = [format!("Pointer {hit}"), format!("Camera {eye}"), speed.clone(), format!("{count} selected"), format!("{pixels} px")];
    let _font = ui.push_font(fonts.caption);
    let widths = fields.each_ref().map(|field| ui.calc_text_size(field)[0].ceil());
    let visible = visible_fields(room, widths);
    let count = visible.iter().filter(|&&on| on).count();
    let width: f32 = widths.into_iter().zip(visible).filter_map(|(w, on)| on.then_some(w)).sum();
    let y = rect.pos[1] + rect.size[1] - inset - size::TOOL;
    let x = rect.pos[0] + inset;
    ui.set_cursor_screen_pos([x, y]);
    let content = if count == 0 { ui.calc_text_size("…")[0] } else { width + (count - 1) as f32 * FIELD_GAP };
    bar::glass(ui, [content + 2.0 * inset, size::TOOL]);
    ui.set_cursor_screen_pos([x + inset, y + ((size::TOOL - ui.text_line_height()) * 0.5).round()]);
    ui.group(|| {
        if count == 0 {
            crate::ui::kit::words::readout(ui, "…", None);
        } else {
            bar::action_group_spaced(ui, FIELD_GAP, |row| {
                for ((field, width), on) in fields.iter().zip(widths).zip(visible) {
                    if on {
                        row.item(width, |ui| crate::ui::kit::words::readout(ui, field, None));
                    }
                }
            });
        }
    });
    tips::says(ui, format!("{} · X, Y, Z in world units", full_line(&values)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates_are_never_cut_between_axes() {
        let widths = [150.0, 140.0, 85.0, 65.0, 78.0];
        assert_eq!(visible_fields(227.0, widths), [true, false, false, true, false]);
        assert_eq!(visible_fields(226.0, widths), [true, false, false, false, false]);
        assert_eq!(visible_fields(566.0, widths), [true; 5]);
        assert_eq!(visible_fields(0.0, widths), [false; 5]);
    }

    #[test]
    fn readout_keeps_all_measurements_in_its_details() {
        let values = ["1, 2, 3", "4, 5, 6", "10 wu/s", "2", "1280×720"].map(str::to_owned);
        assert_eq!(
            full_line(&values),
            "Pointer 1, 2, 3  ·  Camera 4, 5, 6  ·  Speed 10 wu/s  ·  2 selected  ·  1280×720 px",
        );
    }
}
