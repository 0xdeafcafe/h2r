//! The Environment tool's power rows (docs/apps/studio/light-lens.md, "Quick
//! row", "A/B" and "Term views"), drawn above its groups: the Quick row of
//! the owner's dials, the A|B flip between lightings and named dial sets
//! (the `\` key flips), and one-click term views. The state and the sets'
//! store are `app::light_sets`'s; this draws them.
use dear_imgui_rs::{Key, Ui};

use super::controls;
use crate::app::App;
use crate::app::light_sets::{self, Quick, Snapshot, SunDial, Term};
use crate::play::engine::Lighting;
use crate::play::look::{self, Control, Dial};
use crate::theme;

/// What the rows keep between frames.
#[derive(Default)]
pub struct AbUi {
    /// The name typed for **Save set**.
    name: String,
    /// The last action's outcome, under the rows.
    said: Option<String>,
}

/// The A/B flip's key (\\), taken while the tool shows, its rows folded or not.
pub fn keys(ui: &Ui, app: &mut App, st: &mut AbUi) {
    if !ui.io().want_text_input() && ui.is_key_pressed(Key::Backslash) {
        st.said = Some(outcome("Flipped", light_sets::flip(app)));
    }
}

/// Draws the Quick row, A/B and the term views. Call once the game has
/// listed its dials.
pub fn draw(ui: &Ui, app: &mut App, st: &mut AbUi) {
    quick_row(ui, app);
    ab_row(ui, app, st);
    term_row(ui, app, st);
    if let Some(said) = &st.said {
        controls::readout(ui, said, None);
    }
}

fn outcome(what: &str, r: Result<light_sets::Apply, String>) -> String {
    match r {
        Ok(a) if a.missing.is_empty() => format!("{what}: {} dials set", a.params.len()),
        Ok(a) => format!("{what}: {} dials set; the game no longer lists {}", a.params.len(), a.missing.join(", ")),
        Err(why) => why,
    }
}

/// The Quick row: the owner's dials the game lists, in their order, each
/// labelled with its parameter's name.
fn quick_row(ui: &Ui, app: &mut App) {
    let params = app.pairing.engine.params.clone().unwrap_or_default();
    let row = light_sets::quick(&params);
    if row.is_empty() {
        return;
    }
    theme::section(ui, "Quick");
    let dials = look::dials(&app.pairing.engine);
    for q in row {
        match q {
            Quick::Param(name) => {
                if let Some(d) = dials.iter().find(|d| d.name == name) {
                    quick_dial(ui, app, d);
                }
            }
            Quick::Sun(s) => quick_sun(ui, app, s),
        }
    }
}

/// One Quick dial: its control under its parameter's name (the groups
/// below show the same dial under its short label).
fn quick_dial(ui: &Ui, app: &mut App, d: &Dial) {
    let id = format!("quick-{}", d.name);
    let Some(value) = d.value.filter(|v| v.is_finite()) else {
        controls::readout(ui, &format!("{}: the game's own", d.name), None);
        return;
    };
    let mut set = None;
    match &d.control {
        Control::Slider { min, max } => {
            ui.set_next_item_width(180.0);
            let mut v = value as f32;
            if ui.slider_f32(format!("{}###{id}", d.name), &mut v, *min as f32, *max as f32) {
                set = Some(f64::from(v));
            }
        }
        Control::Switch => {
            if controls::switch(ui, &d.name, &id, value >= 0.5) {
                set = Some(if value >= 0.5 { 0.0 } else { 1.0 });
            }
        }
        Control::Choice(choices) => {
            let now = choices.iter().find(|(v, _)| (*v - value).abs() < 0.5).map_or("?", |(_, l)| *l);
            if let Some(_list) = controls::menu(ui, &format!("{}: {now}", d.name), &id, &d.about) {
                for (v, label) in choices.iter() {
                    if ui.selectable_config(label).selected(*label == now).build() {
                        set = Some(*v);
                    }
                }
            }
        }
    }
    if !d.about.is_empty() && !matches!(d.control, Control::Choice(_)) {
        ui.set_item_tooltip(&d.about);
    }
    if let Some(v) = set {
        app.pairing.engine.set_param(&d.name, Some(v));
    }
}

/// The sun's yaw, pitch and time of day in the Quick row, through the Sun
/// strip's `render.sun` (sent under Lighting Dynamic).
fn quick_sun(ui: &Ui, app: &mut App, s: SunDial) {
    use crate::play::sun::{PITCH_MAX, PITCH_MIN};
    let sun = &mut app.pairing.engine.sun;
    ui.set_next_item_width(180.0);
    match s {
        SunDial::Yaw => {
            let mut v = sun.yaw;
            if ui.slider_f32("sun.yaw###quick-sun-yaw", &mut v, -180.0, 360.0) {
                sun.set_yaw(v);
            }
        }
        SunDial::Pitch => {
            let mut v = sun.pitch;
            if ui.slider_f32("sun.pitch###quick-sun-pitch", &mut v, PITCH_MIN, PITCH_MAX) {
                sun.set_pitch(v);
            }
        }
        SunDial::Time => {
            let mut v = sun.time;
            if ui.slider_f32("sun time###quick-sun-time", &mut v, 0.0, 1.0) {
                sun.set_time(v);
            }
            ui.set_item_tooltip("Time of day: dawn at the left, noon in the middle, dusk at the right");
        }
    }
}

/// A slot's menu: the three lightings and the map's sets.
fn slot_menu(ui: &Ui, app: &mut App, b: bool, sets: &[light_sets::DialSet]) -> Option<Snapshot> {
    let slot = if b { "B" } else { "A" };
    let now = app.pairing.light_tools.slot(b).clone();
    let id = format!("light-ab-slot-{}", slot.to_ascii_lowercase());
    let tip = "What this slot flips to: a lighting, the dials as they are, or a saved set";
    let _list = controls::menu(ui, &format!("{slot}: {}", now.label()), &id, tip)?;
    let mut picked = None;
    for l in Lighting::ALL {
        let s = Snapshot::Lighting(l);
        if ui.selectable_config(l.label()).selected(s == now).build() {
            picked = Some(s);
        }
    }
    if !sets.is_empty() {
        ui.separator();
    }
    for set in sets {
        let s = Snapshot::Set(set.name.clone());
        if ui.selectable_config(format!("{}##set", set.name)).selected(s == now).build() {
            picked = Some(s);
        }
    }
    picked
}

/// A|B: the toggle, each slot's menu, and the map's sets.
fn ab_row(ui: &Ui, app: &mut App, st: &mut AbUi) {
    theme::section(ui, "A/B");
    let listed = light_sets::sets(app);
    let (map, sets) = match &listed {
        Ok((m, s)) => (Some(m.clone()), s.clone()),
        Err(_) => (None, Vec::new()),
    };
    let on_b = app.pairing.light_tools.on_b;
    if let Some(i) = controls::segmented(ui, &["A", "B"], "light-ab", usize::from(on_b)) {
        st.said = Some(outcome("Flipped", light_sets::choose(app, i == 1)));
    }
    ui.set_item_tooltip("Flip between the two slots; the \\ key flips too");
    for b in [false, true] {
        ui.same_line();
        if let Some(s) = slot_menu(ui, app, b, &sets) {
            app.pairing.light_tools.set_slot(b, s);
            if app.pairing.light_tools.on_b == b {
                st.said = Some(outcome("Applied", light_sets::choose(app, b)));
            }
        }
    }

    // The map's sets: save the dials as they are, apply or delete one.
    ui.set_next_item_width(140.0);
    ui.input_text("##light-set-name", &mut st.name).hint("Set name").build();
    ui.same_line();
    let off = match (&map, st.name.trim().is_empty()) {
        (None, _) => Some("No level open and no game paired: sets are kept per map"),
        (_, true) => Some("Type a name for the set"),
        _ => None,
    };
    if controls::action_off(ui, "Save set", "light-set-save", off) {
        st.said = Some(match light_sets::save(app, &st.name) {
            Ok(s) => format!("Saved {} ({} dials) for {}", s.name, s.values.len(), map.as_deref().unwrap_or("")),
            Err(why) => why,
        });
    }
    if off.is_none() {
        ui.set_item_tooltip("Keep every dial set now, the lighting and the sun as a named set of this map's");
    }
    if sets.is_empty() {
        return;
    }
    ui.same_line();
    if let Some(_list) = controls::menu(ui, "Apply set", "light-set-apply", "Put a saved set on the game: its dials, and every other dial back to the game's") {
        for set in &sets {
            if ui.selectable_config(format!("{}##apply", set.name)).build() {
                st.said = Some(outcome(&format!("Applied {}", set.name), light_sets::apply(app, &Snapshot::Set(set.name.clone()))));
            }
        }
    }
    ui.same_line();
    if let Some(_list) = controls::menu(ui, "Delete set", "light-set-delete", "Delete a saved set of this map's") {
        for set in &sets {
            if ui.selectable_config(format!("{}##delete", set.name)).build() {
                st.said = Some(match light_sets::delete(app, &set.name) {
                    Ok(()) => format!("Deleted {}", set.name),
                    Err(why) => why,
                });
            }
        }
    }
}

/// The term views: Dynamic's whole light, or one term alone.
fn term_row(ui: &Ui, app: &mut App, st: &mut AbUi) {
    let params = app.pairing.engine.params.as_deref().unwrap_or_default();
    let offs: Vec<Option<String>> = Term::ALL.iter().map(|t| light_sets::plan_term(*t, params).err()).collect();
    if offs.iter().all(Option::is_some) {
        return;
    }
    let now = light_sets::term_now(params);
    theme::section(ui, "Term view");
    let labels: Vec<&str> = Term::ALL.iter().map(|t| t.label()).collect();
    let off: Vec<Option<&str>> = offs.iter().map(|o| o.as_deref()).collect();
    let selected = now.and_then(|t| Term::ALL.iter().position(|x| *x == t)).unwrap_or(usize::MAX);
    if let Some(i) = controls::segmented_off(ui, &labels, &off, "light-term", selected) {
        let term = Term::ALL[i];
        st.said = Some(match light_sets::view(app, term) {
            Ok(_) => format!("Showing {}", term.label()),
            Err(why) => why,
        });
    }
    ui.set_item_tooltip("Dynamic's light whole, or one term alone (puts Lighting on Dynamic)");
}
