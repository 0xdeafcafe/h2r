//! The inspector's Sky, Clouds and Sun panels (docs/apps/studio/light-lens.md,
//! "Sky, clouds and sun in the viewport"), shown while the viewport has
//! picked the sky, the clouds or the sun (`EnvState::picked`, set by a
//! click there, by the sun's handle or by `view.pick {select: true}`).
//!
//! - **Sky**: the time of day (the hour, Play, the speed and the cycle
//!   type, through `app::environment` as the viewport's bar) and the sky
//!   tag's fields that matter up front ([`SKY_FIELDS`]: the dome model,
//!   the sun lights' direction and colour, the fog and atmosphere colours),
//!   drawn by the field panel (`fields::panel_only`), so an edit, its undo
//!   and its scope are any tag field's.
//! - **Clouds**: every cloud field, coverage first (`app::clouds::fields`),
//!   each a slider that drags live through `app::clouds::set_field` (one
//!   undo step a drag), with Undo and Save through the cloud store's seam
//!   (`app::clouds::save`).
//! - **Sun**: its yaw and pitch (`environment::set_sun`), strength, the hour
//!   and Reset for a custom sun.
use std::time::Instant;

use dear_imgui_rs::Ui;

use super::super::controls;
use super::super::props::{self, Label};
use crate::app::clouds;
use crate::app::environment::{self as env, CycleKind, SPEEDS, SkyPick};
use crate::app::{Action, App, TagAction};
use crate::fields;
use crate::play::look::Control;
use crate::theme;

/// The sky tag's root fields the Sky panel shows, by definition name
/// (`crates/formats/tag-defs-data/defs/sky_.txt`): the dome's model, the
/// sky lights (direction, lens flare, colour and power), the fogs and the
/// atmosphere's colour, the fallback and clear colours and the dome's turn.
pub const SKY_FIELDS: &[&str] = &[
    "model",
    "rotation",
    "lights",
    "fog_a",
    "fog_b",
    "block_58",
    "clear_color",
    "fallback_color",
    "indoor_ambient_color",
];

/// What the panels keep between frames.
#[derive(Default)]
pub struct SkyUi {
    /// The sky tag's field panel.
    panel: fields::PanelState,
    /// The cloud field being dragged: its first frame begins an undo step.
    dragging: Option<String>,
}

const PICKS: [SkyPick; 3] = [SkyPick::Sky, SkyPick::Clouds, SkyPick::Sun];

/// Draws the panel of `pick`, with the Sky | Clouds | Sun control above.
pub(super) fn draw(ui: &Ui, app: &mut App, st: &mut SkyUi, pick: SkyPick) {
    let labels = ["Sky", "Clouds", "Sun"];
    let now = PICKS.iter().position(|p| *p == pick).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &labels, "sky-pick", now) {
        app.pairing.environment.picked = Some(PICKS[i]);
    }
    let map = match env::ensure(app) {
        Ok(m) => m,
        Err(why) => {
            controls::readout(ui, &why, None);
            return;
        }
    };
    let mut said = None;
    match pick {
        SkyPick::Sky => {
            theme::section(ui, "Time of day");
            said = time_of_day(ui, app).or(said);
            sky_tag(ui, app, st);
        }
        SkyPick::Clouds => said = clouds_panel(ui, app, st, &map),
        SkyPick::Sun => {
            theme::section(ui, "Sun");
            said = sun_panel(ui, app);
            theme::section(ui, "Time of day");
            said = time_of_day(ui, app).or(said);
        }
    }
    if let Some(s) = said {
        app.pairing.environment.said = Some(s);
    }
    if let Some(s) = &app.pairing.environment.said {
        controls::readout(ui, s, None);
    }
}

/// A slider across the value column; the new value while it changes.
fn slider(ui: &Ui, id: &str, value: f32, min: f32, max: f32) -> Option<f32> {
    let mut v = value;
    ui.set_next_item_width(ui.content_region_avail()[0].max(60.0));
    ui.slider_f32(format!("##{id}"), &mut v, min, max).then_some(v)
}

/// The hour, Play or Pause, the speed and the cycle type: the viewport
/// bar's controls, through the same functions.
fn time_of_day(ui: &Ui, app: &mut App) -> Option<String> {
    let mut said = None;
    let state = &app.pairing.environment;
    let kind = state.draft.kind;
    let scripted = kind == CycleKind::Scripted;
    let hour = state.hour_now(Instant::now());
    let playing = state.playing();
    let period = state.draft.period_minutes;
    let help = "The hour the sun stands at (a cycle carries on from it); 0 and 24 are midnight";
    props::label(ui, "sky-hour", &Label { text: "Hour", unit: "h", help, mixed: false, shipped: None });
    {
        let _off = ui.begin_disabled_with_cond(scripted);
        if let Some(h) = slider(ui, "sky-hour", hour, 0.0, 24.0) {
            said = env::set_hour(app, h).err();
        }
    }
    ui.set_item_tooltip(env::clock(hour));

    props::indent(ui);
    let off = scripted.then_some("This map's sun is its script's");
    if controls::action_off(ui, if playing { "Pause" } else { "Play" }, "sky-play", off) {
        said = env::set_playing(app, !playing).err().or(said);
    }
    if !scripted {
        ui.set_item_tooltip(if playing { "Pause the day here" } else { "Play the day from here" });
    }
    ui.same_line();
    let speed = SPEEDS
        .iter()
        .find(|(_, m)| (m - period).abs() < 1e-3)
        .map_or_else(|| format!("{period:.0} min a day"), |(n, _)| (*n).to_owned());
    if let Some(_list) = controls::menu(ui, &speed, "sky-speed", "How long a day takes in game time") {
        for (name, minutes) in SPEEDS {
            if ui.selectable_config(name).selected((minutes - period).abs() < 1e-3).build() {
                said = env::set_speed(app, minutes).err().or(said);
            }
        }
    }

    props::label(ui, "sky-cycle", &Label { text: "Cycle", unit: "", help: kind.blurb(), mixed: false, shipped: None });
    let options: Vec<&str> = CycleKind::ALL.iter().map(|k| k.label()).collect();
    let no_cycle = (app.pairing.published.is_some() && !env::cycle_declared(app))
        .then_some("This game lists no sun.time.speed: it has no day/night cycle");
    let now = CycleKind::ALL.iter().position(|k| *k == kind).unwrap_or(0);
    if let Some(i) = controls::segmented_off(ui, &options, &[None, no_cycle, None], "sky-cycle", now) {
        said = env::set_kind(app, CycleKind::ALL[i]).err().or(said);
    }

    props::indent(ui);
    let dirty = app.pairing.environment.dirty();
    if controls::action_off(ui, "Save time of day", "sky-env-save", (!dirty).then_some("Nothing changed since the last save")) {
        said = Some(env::save(app).map_or_else(|why| why, |place| format!("Saved to {place}")));
    }
    said
}

/// The sky tag's fields that matter up front, edited as any tag field.
fn sky_tag(ui: &Ui, app: &mut App, st: &mut SkyUi) {
    app.sync_tags();
    let Some(sky) = crate::ui::sky::sky_tag(&app.tags) else {
        theme::section(ui, "Sky tag");
        controls::readout(ui, "The open scenario names no sky this map holds", None);
        return;
    };
    let name = crate::app::tag_api::display_name(&app.tags, sky);
    theme::section(ui, "Sky tag");
    controls::readout(ui, &name, None);
    ui.same_line();
    let open = controls::ghost(ui, "Open tag", "sky-open-tag");
    ui.set_item_tooltip("Every field of the sky tag, in the inspector");
    let mut actions = Vec::new();
    st.panel.follow(app);
    fields::panel_only(ui, &app.tags, sky, SKY_FIELDS, &mut st.panel, &mut actions);
    st.panel.store(app);
    for action in actions {
        app.dispatch(super::tag_action(action));
    }
    if open {
        app.pairing.environment.picked = None;
        app.dispatch(Action::InspectorTag(TagAction::Select(sky)));
    }
}

/// Every cloud field, coverage first, each dragging live; Undo and Save.
fn clouds_panel(ui: &Ui, app: &mut App, st: &mut SkyUi, map: &str) -> Option<String> {
    let mut said = None;
    theme::section(ui, "Clouds");
    let paired = app.pairing.published.is_some();
    let rows = clouds::fields(app);
    let listed = crate::app::sky_pick::has_clouds(app);
    let line = match (paired, listed) {
        (true, true) => "Changes show in the game as you drag",
        (true, false) => "This game lists no clouds values: changes are kept and saved for the map",
        (false, _) => "No game paired: changes are kept and saved for the map; start one to see them",
    };
    controls::readout(ui, line, None);
    for r in &rows {
        let id = format!("sky-cloud-{}", r.field);
        let hit = props::label(
            ui,
            &id,
            &Label { text: &r.label, unit: "", help: &r.about, mixed: false, shipped: r.set.then_some("the layer's own") },
        );
        if hit.reset {
            said = clouds::set_field(app, &r.field, None, true).err().or(said);
        }
        match (&r.control, r.value) {
            (_, None) => ui.text_disabled("The game's own"),
            (Control::Switch, Some(v)) => {
                if controls::switch(ui, "", &id, v >= 0.5) {
                    said = clouds::set_field(app, &r.field, Some(if v >= 0.5 { 0.0 } else { 1.0 }), true).err().or(said);
                }
            }
            (Control::Slider { min, max }, Some(v)) => {
                if let Some(x) = slider(ui, &id, v, *min as f32, *max as f32) {
                    let begin = st.dragging.as_deref() != Some(r.field.as_str());
                    st.dragging = Some(r.field.clone());
                    said = clouds::set_field(app, &r.field, Some(x), begin).err().or(said);
                }
                if ui.is_item_deactivated() && st.dragging.as_deref() == Some(r.field.as_str()) {
                    st.dragging = None;
                }
            }
            (Control::Choice(_), Some(v)) => ui.text(format!("{v}")),
        }
        if !r.about.is_empty() {
            ui.set_item_tooltip(&r.about);
        }
    }
    props::indent(ui);
    let state = &app.pairing.environment;
    let undo_off = state.cloud_undo.is_empty().then_some("Nothing to undo");
    let saved = state.saved.as_ref().map(|s| &s.clouds);
    let changed = saved.map_or(!state.draft.clouds.is_empty(), |s| *s != state.draft.clouds);
    if controls::action_off(ui, "Undo", "sky-clouds-undo", undo_off) {
        clouds::undo(app);
    }
    if undo_off.is_none() {
        ui.set_item_tooltip("Take back the last cloud change (a whole drag), on the game too");
    }
    ui.same_line();
    let save_off = (!changed).then_some("Nothing changed since the last save");
    if controls::action_off(ui, "Save clouds", "sky-clouds-save", save_off) {
        said = Some(clouds::save(app).map_or_else(|why| why, |place| format!("Saved to {place}")));
    }
    if save_off.is_none() {
        ui.set_item_tooltip(format!("Keep the cloud fields for this map: {}", clouds::store(app).place(map)));
    }
    said
}

/// The sun's yaw, pitch and strength, and Reset for a custom sun.
fn sun_panel(ui: &Ui, app: &mut App) -> Option<String> {
    let mut said = None;
    let lights = crate::app::sky_pick::lights(app, Instant::now());
    let state = &app.pairing.environment;
    let scripted = state.draft.kind == CycleKind::Scripted;
    let custom = state.draft.sun;
    let [yaw, pitch] = custom.or_else(|| lights.map(|l| env::angles_of(l.sun))).unwrap_or([0.0, 45.0]);
    let strength = state.draft.strength;
    {
        let _off = ui.begin_disabled_with_cond(scripted);
        let help = "The sun's direction about the vertical, from +x; on the day's path the hour follows";
        props::label(ui, "sky-sun-yaw", &Label { text: "Yaw", unit: "\u{b0}", help, mixed: false, shipped: None });
        if let Some(y) = slider(ui, "sky-sun-yaw", yaw, 0.0, 360.0) {
            said = env::set_sun(app, y, pitch).err();
        }
        let help = "The sun's height above the horizon; below it, night";
        props::label(ui, "sky-sun-pitch", &Label { text: "Pitch", unit: "\u{b0}", help, mixed: false, shipped: None });
        if let Some(p) = slider(ui, "sky-sun-pitch", pitch, -90.0, 90.0) {
            said = env::set_sun(app, yaw, p).err().or(said);
        }
    }
    let help = "The sun's strength by day (1: the sky's); night fades it to 0";
    props::label(ui, "sky-sun-strength", &Label { text: "Strength", unit: "", help, mixed: false, shipped: None });
    if let Some(s) = slider(ui, "sky-sun-strength", strength, 0.0, crate::play::sun::SCALE_MAX) {
        said = env::set_strength(app, s).err().or(said);
    }
    props::indent(ui);
    let off = custom.is_none().then_some("The sun is on the day's path");
    if controls::action_off(ui, "Reset", "sky-sun-reset", off) {
        said = env::reset_sun(app).err().or(said);
    }
    if custom.is_some() {
        ui.set_item_tooltip("Put the sun back on the day's path at the bar's hour");
    }
    if scripted {
        controls::readout(ui, "This map's sun is its script's", None);
    }
    said
}
