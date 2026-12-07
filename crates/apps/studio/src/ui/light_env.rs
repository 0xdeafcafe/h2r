//! The Light lens's Environment section (docs/apps/studio/light-lens.md,
//! "Time of day"), the first thing the lens shows: the map's time of day
//! on a 24-hour timeline with presets, its cycle type (Static, Cycle,
//! Scripted), the sun's path over the day, Save and Revert, then the
//! sub-panels that gather the game's own dials by name (sky and
//! atmosphere, clouds, fog and volumetrics, lightmaps) and the dynamic
//! lights. The state and the store are `app::environment`'s.
use std::time::Instant;

use dear_imgui_rs::{MouseButton, SliderFlags, TreeNodeFlags, Ui};
use native_render::sun_cycle;

use super::controls;
use crate::app::App;
use crate::app::environment::{self as env, CycleKind, PANELS, PRESETS};
use crate::play::engine::Lighting;
use crate::play::look;
use crate::theme;

const TIMELINE_HEIGHT: f32 = 26.0;
const PATH_HEIGHT: f32 = 96.0;
const WIDTH_MAX: f32 = 420.0;

/// Draws the section; with no map it says why and draws nothing else.
pub fn draw(ui: &Ui, app: &mut App) {
    theme::section(ui, "Environment");
    let map = match env::ensure(app) {
        Ok(m) => m,
        Err(why) => {
            controls::readout(ui, &why, None);
            return;
        }
    };
    let paired = app.pairing.published.is_some();
    let place = env::store(app).place(&map);
    let saved = if app.pairing.environment.saved.is_some() { "saved" } else { "not saved" };
    controls::readout(ui, &format!("{map} \u{b7} {saved}"), None);
    ui.set_item_tooltip(&place);

    kind_row(ui, app, paired);
    let kind = app.pairing.environment.draft.kind;
    let mut said = None;
    if kind == CycleKind::Scripted {
        controls::readout(ui, "The map's script moves the sun: time_of_day_set, time_of_day_fade, sun_set, sun_sweep, cloud_cover_set", None);
    } else {
        if let Some(h) = timeline(ui, app) {
            said = outcome(env::set_hour(app, h));
        }
        said = presets(ui, app).or(said);
        if kind == CycleKind::Cycle {
            said = cycle_row(ui, app).or(said);
        }
        said = strength_row(ui, app).or(said);
    }
    sun_path(ui, app);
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
    panels(ui, app, paired);
}

/// A refusal of a live change, for the line under the section.
fn outcome(r: Result<Option<env::Sent>, String>) -> Option<String> {
    r.err()
}

/// Static | Cycle | Scripted.
fn kind_row(ui: &Ui, app: &mut App, paired: bool) {
    let labels: Vec<&str> = CycleKind::ALL.iter().map(|k| k.label()).collect();
    let no_cycle = (paired && !env::cycle_declared(app))
        .then_some("This game lists no sun.time.speed: it has no day/night cycle");
    let off = [None, no_cycle, None];
    let now = CycleKind::ALL.iter().position(|k| *k == app.pairing.environment.draft.kind).unwrap_or(0);
    if let Some(i) = controls::segmented_off(ui, &labels, &off, "env-kind", now) {
        let kind = CycleKind::ALL[i];
        app.pairing.environment.said = env::set_kind(app, kind).err();
    }
    ui.set_item_tooltip(app.pairing.environment.draft.kind.blurb());
}

/// The 24-hour timeline: night dark, day light, ticks at 00, 06, 12, 18
/// and 24, the hour marked; a click or drag picks the hour.
fn timeline(ui: &Ui, app: &App) -> Option<f32> {
    let width = ui.content_region_avail()[0].clamp(120.0, WIDTH_MAX);
    let origin = ui.cursor_screen_pos();
    ui.invisible_button("##env-timeline", [width, TIMELINE_HEIGHT]);
    let active = ui.is_item_active();
    let hovered = ui.is_item_hovered();
    let dl = ui.get_window_draw_list();
    let x_of = |h: f32| origin[0] + width * (h / 24.0);
    let bottom = origin[1] + TIMELINE_HEIGHT;
    dl.add_rect(origin, [origin[0] + width, bottom], theme::INPUT).filled(true).build();
    // Daylight as a band: each hour's fill by its light.
    for h in 0..24 {
        let light = sun_cycle::pose(h as f32 + 0.5).light;
        if light > 0.0 {
            let mut c = theme::RAISED_HOVER;
            c[3] = light;
            dl.add_rect([x_of(h as f32), origin[1]], [x_of(h as f32 + 1.0), bottom], c).filled(true).build();
        }
    }
    for h in [0.0, 6.0, 12.0, 18.0, 24.0] {
        let x = x_of(h).min(origin[0] + width - 1.0);
        dl.add_line([x, bottom - 6.0], [x, bottom], theme::RULE_STRONG).build();
        if h < 24.0 {
            dl.add_text([x + 2.0, origin[1] + 1.0], theme::FAINT, env::clock(h));
        }
    }
    let state = &app.pairing.environment;
    let hour = state.hour_now(Instant::now());
    let x = x_of(hour);
    dl.add_line([x, origin[1]], [x, bottom], theme::ACCENT).thickness(2.0).build();
    dl.add_text([x + 3.0, bottom - 14.0], theme::TEXT, env::clock(hour));
    if hovered {
        let at = ((ui.io().mouse_pos()[0] - origin[0]) / width * 24.0).clamp(0.0, 24.0);
        ui.set_item_tooltip(format!(
            "{}: click or drag to set the hour{}",
            env::clock(at),
            if state.draft.kind == CycleKind::Cycle { " the cycle carries on from" } else { "" }
        ));
    }
    if active && ui.is_mouse_down(MouseButton::Left) {
        let at = ((ui.io().mouse_pos()[0] - origin[0]) / width * 24.0).clamp(0.0, 24.0);
        let step = (at * 4.0).round() / 4.0;
        if (step - state.hour).abs() > 1e-4 || (state.draft.kind == CycleKind::Cycle && state.cycle_from.is_some()) {
            return Some(step);
        }
    }
    None
}

/// Sunrise, Noon, Sunset, Night; and for a static sun the sky's own.
fn presets(ui: &Ui, app: &mut App) -> Option<String> {
    let mut said = None;
    for (i, (name, hour)) in PRESETS.iter().enumerate() {
        if i > 0 {
            ui.same_line();
        }
        if controls::ghost(ui, name, &format!("env-preset-{i}")) {
            said = outcome(env::set_hour(app, *hour)).or(said);
        }
        ui.set_item_tooltip(format!("The sun at {}", env::clock(*hour)));
    }
    if app.pairing.environment.draft.kind == CycleKind::Static {
        ui.same_line();
        let own = app.pairing.environment.draft.hour.is_none();
        let off = own.then_some("The sun is the sky's own");
        if controls::action_off(ui, "Sky's own", "env-preset-own", off) {
            app.pairing.environment.draft.hour = None;
            if app.pairing.published.is_some() {
                said = env::apply(app).err();
            }
        }
        if !own {
            ui.set_item_tooltip("The sky's own sun, as retail draws it");
        }
    }
    said
}

/// The cycle's period, in minutes of game time a day takes.
fn cycle_row(ui: &Ui, app: &mut App) -> Option<String> {
    let mut minutes = app.pairing.environment.draft.period_minutes;
    ui.set_next_item_width(220.0);
    let changed = ui
        .slider_config("Day length###env-period", 1.0, env::PERIOD_MAX)
        .display_format(dear_imgui_rs::NumericFormat::new("%.1f min").expect("a valid float format"))
        .flags(SliderFlags::LOGARITHMIC | SliderFlags::ALWAYS_CLAMP)
        .build(&mut minutes);
    ui.set_item_tooltip("Minutes of game time one day and night take; a pause stops the clock");
    if changed {
        let now = Instant::now();
        let state = &mut app.pairing.environment;
        // Carry on from the hour the cycle is at.
        state.draft.start_hour = state.hour_now(now);
        state.hour = state.draft.start_hour;
        state.draft.period_minutes = minutes;
        if app.pairing.published.is_some() {
            return env::apply(app).err();
        }
    }
    None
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
fn sun_path(ui: &Ui, app: &App) {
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

/// The sub-panels: the game's dials by name, the lightmaps' bake state and
/// the dynamic lights.
fn panels(ui: &Ui, app: &mut App, paired: bool) {
    let dials = if paired && app.pairing.engine.params.is_some() { look::dials(&app.pairing.engine) } else { Vec::new() };
    let _id = ui.push_id("env");
    for (label, _) in PANELS {
        let Some(_node) = theme::tree_node(ui, &format!("env-{label}"), label, TreeNodeFlags::empty()) else {
            continue;
        };
        let rows: Vec<&look::Dial> = dials.iter().filter(|d| env::panel_of(&d.name) == Some(label)).collect();
        if rows.is_empty() {
            let why = if paired { "The game lists none of these values" } else { "Start a game to tune these live" };
            controls::readout(ui, why, None);
        }
        for d in rows {
            super::light::dial(ui, app, d);
        }
        if label == "Lightmaps" {
            let mark = if app.light_bake.rebake_needed { "Rebake needed" } else { "Bake and Recipe below" };
            controls::readout(ui, mark, if app.light_bake.rebake_needed { Some(theme::WARN) } else { None });
        }
    }
    if let Some(_node) = theme::tree_node(ui, "env-lights", "Dynamic lights", TreeNodeFlags::empty()) {
        let inspect = &mut app.pairing.light_tools.inspect;
        inspect.wanted = true;
        let line = match &inspect.lights {
            Some(l) => {
                let drawn = l.iter().filter(|x| x.drawn == Some(true)).count();
                format!("{} live lights, {drawn} drawn by the main view", l.len())
            }
            None if paired => "Reading the game's lights".to_owned(),
            None => "Start a game to list its lights".to_owned(),
        };
        controls::readout(ui, &line, None);
        if paired && controls::ghost(ui, "Pick at centre", "env-pick-centre") {
            inspect.pick([0.5, 0.5], true);
        }
        controls::readout(ui, "The Lights inspector below shows the light picked", None);
    }
}
