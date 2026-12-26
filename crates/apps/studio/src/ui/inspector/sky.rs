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
//! - **Clouds**: the map's `clds` tag (`ui::light_sky`): where it lives,
//!   Add clouds for a map with none, every field, coverage first, each a
//!   slider that edits the tag live through `app::clouds::set_field` (one
//!   undo step a drag), with Undo and Save into the tag's `content/sky`
//!   source (`app::clouds::save`).
//! - **Sun**: its yaw and pitch (`environment::set_sun`), strength, the hour
//!   and Reset for a custom sun.
use timeline::host_clock::Instant;

use dear_imgui_rs::Ui;

use super::super::controls::{self, ViewState};
use super::super::props::{self, Label};
use crate::app::clouds;
use crate::app::environment::{self as env, CycleKind, SkyPick};
use crate::app::{Action, App, TagAction};
use crate::fields;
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
    "sky_fog",
    "clear_color",
    "fallback_color",
    "indoor_ambient_color",
];

/// What the panels keep between frames.
#[derive(Default)]
pub struct SkyUi {
    /// The sky tag's field panel.
    panel: fields::PanelState,
    editing: Option<(u64, map::TagId)>,
    /// The cloud rows (`ui::light_sky`).
    clouds: super::super::light_sky::SkyTagsUi,
    /// What the panel's last save did ([`wrote_line`]).
    wrote: Option<Wrote>,
}

/// What a save of the panel did: the environment's (Save time of day) or
/// the clouds' (Save clouds), its line or why it failed.
#[derive(Clone, Debug, PartialEq)]
enum Wrote {
    Env(Result<String, String>),
    Clouds(Result<String, String>),
}

const PICKS: [SkyPick; 3] = [SkyPick::Sky, SkyPick::Clouds, SkyPick::Sun];

/// Draws the panel of `pick`, with the Sky | Clouds | Sun control above.
pub(super) fn draw(ui: &Ui, app: &mut App, st: &mut SkyUi, pick: SkyPick) {
    let labels = ["Sky", "Clouds", "Sun"];
    let now = PICKS.iter().position(|p| *p == pick).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &labels, "sky-pick", now) {
        app.pairing.environment.picked = Some(PICKS[i]);
    }
    if let Err(why) = env::ensure(app) {
        controls::readout(ui, &why, None);
        return;
    }
    let mut said = None;
    match pick {
        SkyPick::Sky => {
            theme::section(ui, "Time of day");
            said = time_of_day(ui, app, st).or(said);
            sky_tag(ui, app, st);
        }
        SkyPick::Clouds => said = clouds_panel(ui, app, st),
        SkyPick::Sun => {
            theme::section(ui, "Sun");
            said = sun_panel(ui, app);
            theme::section(ui, "Time of day");
            said = time_of_day(ui, app, st).or(said);
        }
    }
    if let Some(s) = said {
        app.pairing.environment.said = Some(s);
    }
    if let Some(s) = &app.pairing.environment.said {
        controls::readout(ui, s, None);
    }
    wrote_line(ui, app, st);
}

/// Saves the environment, as the Environment tool's Save does.
fn save_env(app: &mut App) -> Wrote {
    Wrote::Env(env::save_for_target(app).map(|s| format!("{} \u{b7} {}", s.package, crate::ui::light_env::short_file(&s.place))))
}

/// A saved line, a long path in it cut in the middle (whole on hover).
fn saved_line(ui: &Ui, line: &str) {
    let shown = theme::fit_middle(ui, line, ui.content_region_avail()[0].max(1.0));
    controls::readout(ui, &shown, Some(theme::DIM));
    if shown != line {
        ui.set_item_tooltip(line);
    }
}

/// Under the panel, what its last save did: **Saved to <file>** while
/// nothing has changed since (an edit takes the line away, so a draft
/// never reads as saved), or a Failed band with the reason and **Save
/// again** while there is still something to save.
fn wrote_line(ui: &Ui, app: &mut App, st: &mut SkyUi) {
    let Some(wrote) = st.wrote.clone() else {
        return;
    };
    let env_dirty = app.pairing.environment.dirty();
    let clouds_pending = clouds::pending(app).is_ok();
    let (keep, again) = match &wrote {
        Wrote::Env(Ok(to)) if !env_dirty => {
            saved_line(ui, &format!("Saved to {to}"));
            (true, false)
        }
        Wrote::Clouds(Ok(line)) if !clouds_pending => {
            saved_line(ui, line);
            (true, false)
        }
        Wrote::Env(Err(why)) if env_dirty => {
            let again = controls::view_state(ui, ViewState::Failed, "The environment was not saved", why, Some(("Save again", "sky-env-save-again")));
            (true, again)
        }
        Wrote::Clouds(Err(why)) if clouds_pending => {
            let again = controls::view_state(ui, ViewState::Failed, "The clouds were not saved", why, Some(("Save again", "sky-clouds-save-again")));
            (true, again)
        }
        _ => (false, false),
    };
    st.wrote = keep.then_some(wrote.clone());
    if again {
        st.wrote = Some(match wrote {
            Wrote::Env(_) => save_env(app),
            Wrote::Clouds(_) => Wrote::Clouds(clouds::save(app)),
        });
    }
}

/// A slider across the value column; the new value while it changes.
fn slider(ui: &Ui, id: &str, value: f32, min: f32, max: f32) -> Option<f32> {
    let mut v = value;
    let width = ui.content_region_avail()[0].clamp(80.0, 220.0);
    let decimals = crate::ui::light::decimals(f64::from(min), f64::from(max));
    let bar = crate::theme::ValueBar { label: "", lo: min, hi: max, decimals, unit: "" };
    controls::value_bar(ui, id, &mut v, width, bar).then_some(v)
}

/// The hour, Play or Pause, the speed and the cycle type: the viewport
/// bar's controls, through the same functions.
fn time_of_day(ui: &Ui, app: &mut App, st: &mut SkyUi) -> Option<String> {
    let mut said = None;
    let speeds = env::speeds(app);
    let state = &app.pairing.environment;
    let kind = state.draft.kind;
    let scripted = kind == CycleKind::Scripted;
    let hour = state.hour_now(Instant::now());
    let playing = state.playing();
    let period = state.draft.period_minutes;
    let help = "The hour the sun stands at (a cycle carries on from it); 0 and 24 are midnight";
    props::label(ui, "sky-hour", &Label { text: "Hour", unit: "h", help, mixed: false, shipped: None });
    {
        let _off = crate::theme::off_if(ui, scripted, "The scenario's script sets the sun");
        if let Some(h) = slider(ui, "sky-hour", hour, 0.0, 24.0) {
            said = env::set_hour(app, h).err();
        }
    }
    ui.set_item_tooltip(env::clock(hour));

    props::indent(ui);
    let off = scripted.then_some("This scenario's sun is its script's");
    if controls::action_off(ui, if playing { "Pause" } else { "Play" }, "sky-play", off) {
        said = env::set_playing(app, !playing).err().or(said);
    }
    if !scripted {
        ui.set_item_tooltip(if playing { "Pause the day here" } else { "Play the day from here" });
    }
    ui.same_line();
    let speed = speeds
        .iter()
        .find(|(_, m)| (m - period).abs() < 1e-3)
        .map_or_else(|| format!("Day = {period:.0} min"), |(n, _)| (*n).to_owned());
    if let Some(_list) = controls::menu(ui, &speed, "sky-speed", "Real minutes one whole day lasts while it plays") {
        for (name, minutes) in speeds {
            if controls::option_row(ui, name, (minutes - period).abs() < 1e-3) {
                said = env::set_speed(app, minutes).err().or(said);
            }
        }
    }

    props::label(ui, "sky-cycle", &Label { text: "Cycle", unit: "", help: kind.blurb(), mixed: false, shipped: None });
    let options: Vec<&str> = CycleKind::ALL.iter().map(|k| k.label()).collect();
    let now = CycleKind::ALL.iter().position(|k| *k == kind).unwrap_or(0);
    if let Some(i) = controls::segmented_off(ui, &options, &[None, None, None], "sky-cycle", now) {
        said = env::set_kind(app, CycleKind::ALL[i]).err().or(said);
    }

    props::indent(ui);
    let dirty = app.pairing.environment.dirty();
    if controls::action_off(ui, "Save time of day", "sky-env-save", (!dirty).then_some("Nothing changed since the last save")) {
        st.wrote = Some(save_env(app));
    }
    said
}

/// The sky tag's fields that matter up front, edited as any tag field.
fn sky_tag(ui: &Ui, app: &mut App, st: &mut SkyUi) {
    app.sync_tags();
    let skies = crate::ui::sky::sky_tags(&app.tags);
    theme::section(ui, "Sky tag");
    let Some(&first) = skies.first() else {
        controls::note(ui, "This map has no editable sky tags.", None);
        return;
    };
    let world = app.session.world_rev();
    let mut sky = st.editing.filter(|(rev, id)| *rev == world && skies.contains(id))
        .map_or(first, |(_, id)| id);
    if skies.len() > 1 {
        controls::note(ui, "Choose a tag to edit. The game shows the sky assigned to each area.", None);
        for &id in &skies {
            let path = crate::app::tag_api::display_name(&app.tags, id);
            let label = controls::fit_text(ui, &path, (ui.content_region_avail()[0] - 16.).max(1.));
            if controls::list_row(ui, &format!("{label}###sky-tag-{}", id.0), id == sky) {
                sky = id;
            }
            ui.set_item_tooltip(&path);
        }
    }
    st.editing = Some((world, sky));
    let name = app.tags.tag(sky).map(|t| t.name.as_str()).unwrap_or_default();
    controls::note(ui, name, Some(theme::TEXT));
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

/// The map's `clds` tag: where it lives, every field, coverage first,
/// each a live tag edit; Undo and Save.
fn clouds_panel(ui: &Ui, app: &mut App, st: &mut SkyUi) -> Option<String> {
    use super::super::light_sky;
    let mut said = None;
    theme::section(ui, "Clouds");
    if !light_sky::clouds_head(ui, app, &mut said) {
        return said;
    }
    light_sky::editor_button(ui, app);
    let live = app.pairing.published.is_some() && clouds::find(app).is_ok_and(|t| t.doc.is_some());
    controls::readout(
        ui,
        if live { "Changes are tag edits: the game shows them as you drag" } else { "Changes are kept for the map's source; Save writes them" },
        None,
    );
    said = light_sky::cloud_rows(ui, app, &mut st.clouds).or(said);
    props::indent(ui);
    let undo_off = app.pairing.environment.cloud_undo.is_empty().then_some("Nothing to undo");
    if controls::action_off(ui, "Undo", "sky-clouds-undo", undo_off) {
        clouds::undo(app);
    }
    if undo_off.is_none() {
        ui.set_item_tooltip("Take back the last cloud change (a whole drag), in the tag too");
    }
    ui.same_line();
    let pending = clouds::pending(app);
    let save_off = pending.as_ref().err().cloned();
    if controls::action_off(ui, "Save clouds", "sky-clouds-save", save_off.as_deref()) {
        st.wrote = Some(Wrote::Clouds(clouds::save(app)));
    }
    if let Ok((file, fields)) = &pending {
        ui.set_item_tooltip(format!("Write {} into {}", fields.join(", "), file.display()));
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
        let _off = crate::theme::off_if(ui, scripted, "The scenario's script sets the sun");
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
        controls::readout(ui, "This scenario's sun is its script's", None);
    }
    said
}
