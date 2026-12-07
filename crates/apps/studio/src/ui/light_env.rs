//! The Environment tool's time of day (docs/apps/studio/light-lens.md,
//! "Time and weather"). The hour, the day's length and the cycle type
//! (Static, Cycle, Scripted) are set on the viewport's time bar
//! (`viewport::daylight`); here they are read back in one line, with the
//! sun's strength, the sky's own sun, Save and Revert, and the sun's path
//! over the day. The state and the store are `app::environment`'s.
use std::time::Instant;

use dear_imgui_rs::Ui;
use native_render::sun_cycle;

use super::controls;
use crate::app::App;
use crate::app::environment::{self as env, CycleKind};
use crate::play::engine::Lighting;
use crate::theme;

const PATH_HEIGHT: f32 = 96.0;
const WIDTH_MAX: f32 = 420.0;

/// Draws the rows; with no map it says why and draws nothing else.
pub(super) fn time(ui: &Ui, app: &mut App) {
    let map = match env::ensure(app) {
        Ok(m) => m,
        Err(why) => {
            controls::readout(ui, &why, None);
            return;
        }
    };
    let paired = app.pairing.published.is_some();
    let place = env::store(app).place(&map);
    let kind = app.pairing.environment.draft.kind;
    let hour = app.pairing.environment.hour_now(Instant::now());
    let own = kind == CycleKind::Static && app.pairing.environment.draft.hour.is_none();
    let now = match kind {
        CycleKind::Scripted => "Scripted: the map's script moves the sun".to_owned(),
        CycleKind::Cycle => {
            format!("{} \u{b7} a day takes {:.0} min", env::clock(hour), app.pairing.environment.draft.period_minutes)
        }
        CycleKind::Static if own => "The sky's own sun".to_owned(),
        CycleKind::Static => format!("{} \u{b7} the sun stands still", env::clock(hour)),
    };
    let saved = if app.pairing.environment.saved.is_some() { "saved" } else { "not saved" };
    controls::readout(ui, &format!("{now} \u{b7} {saved}"), None);
    ui.set_item_tooltip(format!(
        "Set on the time bar along the viewport's foot: drag its track for the hour, its menus for the day's \
         length and Static, Cycle or Scripted, its slider for the cloud cover. Kept in {place}"
    ));
    let mut said = None;
    if kind != CycleKind::Scripted {
        said = strength_row(ui, app);
        if kind == CycleKind::Static {
            said = own_row(ui, app, own).or(said);
        }
    }
    if paired && app.pairing.engine.lighting != Some(Lighting::Dynamic) && kind != CycleKind::Scripted {
        controls::readout(ui, "The sun draws under Lighting \u{b7} Dynamic: a change here chooses it", None);
    }
    said = save_row(ui, app).or(said);
    if let Some(s) = said {
        app.pairing.environment.said = Some(s);
    }
    if let Some(s) = &app.pairing.environment.said {
        controls::readout(ui, s, None);
    }
}

/// A static sun's **Sky's own**: the sun the sky tag gives, as retail draws it.
fn own_row(ui: &Ui, app: &mut App, own: bool) -> Option<String> {
    let off = own.then_some("The sun is the sky's own");
    let mut said = None;
    if controls::action_off(ui, "Sky's own sun", "env-preset-own", off) {
        app.pairing.environment.draft.hour = None;
        if app.pairing.published.is_some() {
            said = env::apply(app).err();
        }
    }
    if !own {
        ui.set_item_tooltip("The sky's own sun, as retail draws it");
    }
    said
}

/// The sun's strength at full daylight.
fn strength_row(ui: &Ui, app: &mut App) -> Option<String> {
    let mut v = app.pairing.environment.draft.strength;
    ui.set_next_item_width(220.0);
    if ui.slider_f32("Sun strength###env-strength", &mut v, 0.0, crate::play::sun::SCALE_MAX) {
        app.pairing.environment.draft.strength = v;
        if app.pairing.published.is_some() {
            return env::apply(app).err();
        }
    }
    ui.set_item_tooltip("The sun's strength by day (1: the sky's); night fades it to 0");
    None
}

/// The sun's path: elevation over the day's hours, the horizon, and the
/// sun now; its azimuth at the marker.
pub(super) fn sun_path(ui: &Ui, app: &App) {
    let width = ui.content_region_avail()[0].clamp(120.0, WIDTH_MAX);
    let origin = ui.cursor_screen_pos();
    ui.dummy([width, PATH_HEIGHT]);
    let dl = ui.get_window_draw_list();
    let bottom = origin[1] + PATH_HEIGHT;
    dl.add_rect(origin, [origin[0] + width, bottom], theme::INPUT).filled(true).build();
    let at = |hour: f32, pitch: f32| {
        [origin[0] + width * (hour / 24.0), origin[1] + PATH_HEIGHT * (0.5 - pitch / 180.0)]
    };
    let horizon = at(0.0, 0.0)[1];
    dl.add_line([origin[0], horizon], [origin[0] + width, horizon], theme::RULE_STRONG).build();
    let points: Vec<[f32; 2]> = (0..=96)
        .map(|i| {
            let h = i as f32 / 4.0;
            at(h, sun_cycle::pose(h).pitch)
        })
        .collect();
    dl.add_polyline(points, theme::DIM).thickness(1.5).build();
    let kind = app.pairing.environment.draft.kind;
    let own = kind == CycleKind::Static && app.pairing.environment.draft.hour.is_none();
    if kind != CycleKind::Scripted && !own {
        let hour = app.pairing.environment.hour_now(Instant::now());
        let p = sun_cycle::pose(hour);
        let c = at(hour, p.pitch);
        dl.add_circle(c, 5.0, theme::WARN).filled(true).build();
        dl.add_text(
            [origin[0] + 4.0, origin[1] + 2.0],
            theme::FAINT,
            format!("{} \u{b7} azimuth {:.0}\u{b0} \u{b7} elevation {:.0}\u{b0} \u{b7} daylight {:.0}%",
                env::clock(hour), p.yaw, p.pitch, p.light * 100.0),
        );
    } else {
        let why = if own { "the sky's own sun" } else { "the map's script moves the sun" };
        dl.add_text([origin[0] + 4.0, origin[1] + 2.0], theme::FAINT, why);
    }
    dl.add_text([origin[0] + 4.0, horizon + 1.0], theme::FAINT, "horizon");
}

/// Save environment and Revert.
fn save_row(ui: &Ui, app: &mut App) -> Option<String> {
    let dirty = app.pairing.environment.dirty();
    let off = (!dirty).then_some("Nothing changed since the last save");
    let mut said = None;
    if controls::action_off(ui, "Save environment", "env-save", off) {
        said = Some(match env::save(app) {
            Ok(place) => format!("Saved to {place}"),
            Err(why) => why,
        });
    }
    if dirty {
        ui.set_item_tooltip("Keep the time of day and the cycle type for this map");
        ui.same_line();
        if controls::ghost(ui, "Revert", "env-revert") {
            env::revert(app);
            if app.pairing.published.is_some() {
                said = env::apply(app).err();
            }
        }
    }
    said
}
