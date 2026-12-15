//! The map's `clds` and `wrld` tags as rows (docs/apps/studio/light-lens.md,
//! "Clouds and the world as tags"), drawn by the Environment tool's Clouds
//! and World groups and by the inspector's Clouds panel: where the tag
//! lives, **Add clouds** / **Add world** for a map with none, and a row a
//! field (a bar, a switch, a swatch for a colour; no number box), each an
//! edit of the tag through `app::clouds` and
//! `app::world_tag` (one undo step a drag, live on a paired game).
use dear_imgui_rs::Ui;
use sky_light::world::WorldKind;

use super::controls;
use super::props::{self, Label};
use crate::app::App;
use crate::app::sky_tags::{CLDS, WRLD};
use crate::app::{clouds, world_tag};
use crate::play::look::Control;
use crate::theme::ValueBar;

/// What the rows keep between frames: the field being dragged, whose
/// first frame begins an undo step.
#[derive(Default)]
pub struct SkyTagsUi {
    dragging: Option<String>,
}

impl SkyTagsUi {
    /// Whether this frame's change of `id` starts a gesture.
    fn begin(&mut self, id: &str) -> bool {
        let begin = self.dragging.as_deref() != Some(id);
        self.dragging = Some(id.to_owned());
        begin
    }

    fn end(&mut self, ui: &Ui, id: &str) {
        if ui.is_item_deactivated() && self.dragging.as_deref() == Some(id) {
            self.dragging = None;
        }
    }
}

/// A bar across the value column, dragged along its fill
/// (docs/apps/studio/design-standards.md, "Visual tools"); the new value
/// while it changes.
fn slider(ui: &Ui, id: &str, value: f32, min: f32, max: f32) -> Option<f32> {
    let mut v = value;
    let width = ui.content_region_avail()[0].clamp(80.0, 220.0);
    let decimals = super::light::decimals(f64::from(min), f64::from(max));
    let bar = ValueBar { label: "", lo: min, hi: max, decimals, unit: "" };
    controls::value_bar(ui, id, &mut v, width, bar).then_some(v)
}

/// A colour of three channel fields as one row: its name and its swatch.
fn colour_row(ui: &Ui, app: &mut App, st: &mut SkyTagsUi, stem: &str, rgb: [&clouds::Field; 3], now: [f32; 3]) -> Option<String> {
    let id = format!("sky-cloud-{stem}");
    let name = super::light::channel(&rgb[0].label).map_or(rgb[0].label.as_str(), |(n, _)| n);
    let set = rgb.iter().any(|f| f.set);
    let hit = props::label(
        ui,
        &id,
        &Label { text: name, unit: "", help: &rgb[0].about, mixed: false, shipped: set.then_some("the saved tag's") },
    );
    let mut said = None;
    if hit.reset {
        let fields: Vec<(&str, Option<f32>)> = rgb.iter().map(|f| (f.field.as_str(), None)).collect();
        said = clouds::set_fields(app, &fields, "reset cloud colour", true).err();
    }
    let (mut shown, scale) = super::light::swatch_scale(now);
    if controls::swatch(ui, &id, &mut shown, &format!("{name}: click to pick")) {
        let fields: Vec<(&str, Option<f32>)> = rgb.iter().zip(shown).map(|(f, c)| (f.field.as_str(), Some(c * scale))).collect();
        let begin = st.begin(&id);
        said = clouds::set_fields(app, &fields, "cloud colour", begin).err().or(said);
    }
    said
}

/// Where the map's cloud layer lives, and **Add clouds** when it has none.
/// `false` when there is no layer to draw rows of.
pub(super) fn clouds_head(ui: &Ui, app: &mut App, said: &mut Option<String>) -> bool {
    let t = match clouds::find(app) {
        Ok(t) => t,
        Err(why) => {
            controls::note(ui, &why, None);
            return false;
        }
    };
    let tag = t.doc.and_then(|id| app.tags.tag(id)).map(|e| e.name.clone());
    let line = match (&tag, &t.item) {
        (Some(name), Some(item)) => format!("Cloud tag {name} \u{b7} kept in {}", item.source),
        (Some(name), None) => format!("Cloud tag {name} is in the open scenario, but no content/sky item gives it: no clouds from its next build"),
        (None, Some(item)) => format!("Cloud tag kept in {}: in the open scenario from its next build", item.source),
        (None, None) => format!("{} has no cloud tag: it draws no clouds", t.map),
    };
    controls::note(ui, &line, None);
    if let Some(others) = t.item.as_ref().and_then(|i| i.shared(&t.map)) {
        controls::note(ui, &format!("Shared with {others}: a save changes theirs too"), None);
    }
    if let Some(p) = &t.problem {
        controls::note(ui, p, Some(crate::theme::WARN));
    }
    if t.item.is_none() {
        if controls::action(ui, CLDS.add, "sky-clouds-add") {
            *said = Some(clouds::add(app).unwrap_or_else(|why| why));
        }
        ui.set_item_tooltip(
            "Give this scenario its own cloud tag, from the open scenario's layer or the defaults",
        );
    } else {
        let off = clouds::plan_remove(app).err();
        if controls::action_off(ui, "Remove clouds", "sky-clouds-remove", off.as_deref()) {
            *said = Some(clouds::remove(app).unwrap_or_else(|why| why));
        }
        if off.is_none() {
            ui.set_item_tooltip("Take the cloud layer off this scenario (its source stays, for Add clouds)");
        }
    }
    let overrides = clouds::overrides(app);
    if !overrides.is_empty() {
        let over = if t.found() { "forced over the tag" } else { "forced, but no cloud layer draws them" };
        let n = overrides.len();
        controls::note(ui, &format!("{n} cloud value{} {over}", if n == 1 { "" } else { "s" }), Some(crate::theme::WARN));
        ui.same_line();
        if controls::ghost(ui, "Clear", "sky-clouds-overrides") {
            clouds::clear_overrides(app);
        }
        ui.set_item_tooltip(format!("Values forced by clouds.set win over the tag until cleared: {}", overrides.join(", ")));
    }
    t.found()
}

/// **Open the Clouds editor**: the layer in 3D, its styles and its
/// handles (`super::clouds_editor`).
pub(super) fn editor_button(ui: &Ui, app: &mut App) {
    if controls::action(ui, "Open the Clouds editor", "sky-clouds-editor") {
        clouds::open_editor(app);
    }
    ui.set_item_tooltip("The clouds drawn in 3D: pick a style, drag the layer and its handles");
}

/// A row a cloud field, coverage first, each a tag edit.
pub(super) fn cloud_rows(ui: &Ui, app: &mut App, st: &mut SkyTagsUi) -> Option<String> {
    let mut said = None;
    let rows = clouds::fields(app);
    for r in &rows {
        // No row for a value that is not there.
        if r.value.is_none() {
            continue;
        }
        // The three channels of a colour are one swatch, at its red.
        if let Some((stem, c)) = super::light::channel(&r.field) {
            let of = |c: usize| rows.iter().find(|o| super::light::channel(&o.field) == Some((stem, c)));
            if let (Some(red), Some(green), Some(blue)) = (of(0), of(1), of(2))
                && let (Some(rv), Some(gv), Some(bv)) = (red.value, green.value, blue.value)
            {
                if c == 0 {
                    said = colour_row(ui, app, st, stem, [red, green, blue], [rv, gv, bv]).or(said);
                }
                continue;
            }
        }
        let id = format!("sky-cloud-{}", r.field);
        let hit = props::label(
            ui,
            &id,
            &Label { text: &r.label, unit: "", help: &r.about, mixed: false, shipped: r.set.then_some("the saved tag's") },
        );
        if hit.reset {
            said = clouds::set_field(app, &r.field, None, true).err().or(said);
        }
        match (&r.control, r.value) {
            (_, None) => {}
            (Control::Switch, Some(v)) => {
                if controls::switch(ui, "", &id, v >= 0.5) {
                    said = clouds::set_field(app, &r.field, Some(if v >= 0.5 { 0.0 } else { 1.0 }), true).err().or(said);
                }
            }
            (Control::Slider { min, max }, Some(v)) => {
                if let Some(x) = slider(ui, &id, v, *min as f32, *max as f32) {
                    let begin = st.begin(&id);
                    said = clouds::set_field(app, &r.field, Some(x), begin).err().or(said);
                }
                st.end(ui, &id);
            }
            (Control::Choice(_), Some(v)) => ui.text(format!("{v}")),
        }
        if !r.about.is_empty() {
            ui.set_item_tooltip(&r.about);
        }
    }
    said
}

/// The world's values in words: a field name, its label, its help, and
/// its slider's range.
const WORLD_ROWS: [(&str, &str, &str, f32, f32); 6] = [
    ("latitude", "Latitude", "Planet: degrees north; clear, the latitude whose noon sun is the sky tag's", -90.0, 90.0),
    ("tilt", "Tilt", "Planet: the axial tilt (clear: Earth's). Ring: the star's angle off the spin plane (clear: from the sky tag's sun)", -90.0, 90.0),
    ("day", "Day of year", "Planet: days from 1 January (clear: the spring equinox, 79)", 0.0, 366.0),
    ("day_length_hours", "Day length", "One day in real hours (clear: a planet's 24, a ring's 1.25); the time bar's Real time", 0.1, 48.0),
    ("axis", "Axis", "The yaw of a planet's north or a ring's spin axis, degrees (clear: from the sky tag's sun)", 0.0, 360.0),
    ("ring_width", "Ring width", "Ring: its width over its radius (clear: Installation 04's, 0.064)", 0.0, 1.0),
];

/// Where the map's world lives, and **Add world** when it has none.
pub(super) fn world_head(ui: &Ui, app: &mut App, said: &mut Option<String>) -> bool {
    let t = match world_tag::find(app) {
        Ok(t) => t,
        Err(why) => {
            controls::note(ui, &why, None);
            return false;
        }
    };
    let tag = t.doc.and_then(|id| app.tags.tag(id)).map(|e| e.name.clone());
    let line = match (&tag, &t.item) {
        (Some(name), Some(item)) => format!("World tag {name} \u{b7} kept in {}", item.source),
        (Some(name), None) => format!("World tag {name} is in the open scenario, but no content/sky item gives it: a planet from its next build"),
        (None, Some(item)) => format!("World tag kept in {}: in the open scenario from its next build", item.source),
        (None, None) => format!("{} has no world tag: it turns as a planet whose noon sun is the sky tag's", t.map),
    };
    controls::note(ui, &line, None);
    if let Some(others) = t.item.as_ref().and_then(|i| i.shared(&t.map)) {
        controls::note(ui, &format!("Shared with {others}: a save changes theirs too"), None);
    }
    if let Some(p) = &t.problem {
        controls::note(ui, p, Some(crate::theme::WARN));
    }
    if t.item.is_none() {
        if controls::action(ui, WRLD.add, "sky-world-add") {
            *said = Some(world_tag::add(app).unwrap_or_else(|why| why));
        }
        ui.set_item_tooltip("Give this scenario its own world tag: a content/sky item and its tags/<map>.wrld.yaml file");
    } else {
        let off = world_tag::plan_remove(app).err();
        if controls::action_off(ui, "Remove world", "sky-world-remove", off.as_deref()) {
            *said = Some(world_tag::remove(app).unwrap_or_else(|why| why));
        }
        if off.is_none() {
            ui.set_item_tooltip("Take the world off this scenario (its source stays, for Add world)");
        }
    }
    t.found()
}

/// The world's kind and each value that means anything on it, each a tag
/// edit; a value left clear shows the kind's default.
pub(super) fn world_rows(ui: &Ui, app: &mut App, st: &mut SkyTagsUi) -> Option<String> {
    let w = world_tag::world_now(app)?;
    let mut said = None;
    let kinds = [WorldKind::Planet, WorldKind::Ring, WorldKind::Fixed];
    let help = "What the map stands on: a planet (the solar position), a Halo ring (its spin) or fixed (the sky tag's sun at every hour)";
    props::label(ui, "sky-world-kind", &Label { text: "Kind", unit: "", help, mixed: false, shipped: None });
    let now = kinds.iter().position(|k| *k == w.kind).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &["Planet", "Ring", "Fixed"], "sky-world-kind", now) {
        said = world_tag::set(app, world_tag::with_kind(&w, kinds[i]), true).err();
    }
    let defaults = crate::app::environment::world_of(&sky_light::world::SkyWorld::of(w.kind));
    let shown = |name: &str| -> f32 {
        match name {
            "tilt" => defaults.tilt.unwrap_or(0.0),
            "day" => defaults.day,
            "day_length_hours" => defaults.day_length_hours,
            "ring_width" => defaults.ring_width,
            _ => 0.0,
        }
    };
    for (name, label, help, lo, hi) in WORLD_ROWS {
        if !world_tag::fits(w.kind, name) {
            continue;
        }
        let set = world_tag::value(&w, name);
        let id = format!("sky-world-{name}");
        let unit = match name {
            "day_length_hours" => "h",
            "day" | "ring_width" => "",
            _ => "\u{b0}",
        };
        let lo = if name == "tilt" && w.kind != WorldKind::Ring { 0.0 } else { lo };
        let hit = props::label(ui, &id, &Label { text: label, unit, help, mixed: false, shipped: set.is_some().then_some("the kind's default") });
        if hit.reset {
            let mut next = w;
            world_tag::set_value(&mut next, name, None);
            said = world_tag::set(app, next, true).err().or(said);
        }
        let v = set.unwrap_or_else(|| shown(name));
        if let Some(x) = slider(ui, &id, v, lo.min(v), hi.max(v)) {
            let begin = st.begin(&id);
            let mut next = w;
            world_tag::set_value(&mut next, name, Some(x));
            said = world_tag::set(app, next, begin).err().or(said);
        }
        st.end(ui, &id);
        if set.is_none() {
            ui.set_item_tooltip(format!("{help}. Clear: drag to set it for this scenario"));
        }
    }
    if world_tag::fits(w.kind, "ring_shadow") {
        props::label(ui, "sky-world-shadow", &Label { text: "Ring shadow", unit: "", help: "The ring's far side eclipses the sun as it passes behind the arch", mixed: false, shipped: None });
        if controls::switch(ui, "", "sky-world-shadow", w.ring_shadow) {
            said = world_tag::set(app, sky_light::world::SkyWorld { ring_shadow: !w.ring_shadow, ..w }, true).err().or(said);
        }
    }
    said
}
