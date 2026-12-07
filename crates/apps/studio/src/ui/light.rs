//! The Map home's Environment tool (docs/apps/studio/light-lens.md), in
//! the order a user reaches for it. **Time and weather**: the hour and
//! cycle the viewport's time bar sets, the sun's strength, Save, and the
//! clouds. **Sky**: the atmosphere, the haze and shafts, the sun's path.
//! **Lighting and bake**: the lighting choice, the lightmap and bounce
//! dials, Bake and Recipe. **Power tools**, folded: the Quick row, A/B,
//! the term views, any other parameter and the per-light inspector.
//! The cloud layer is the map's `clds` tag, saved as a tag edit
//! (docs/engine/native-render/post/clouds.md, "The cloud tag"); Save to
//! map writes the sky light.
//!
//! Each dial is a control of its kind (`play::look::Control`), with
//! **Reset** once set. A dial moved is one `render.param` a frame
//! (`Engine::set_param`, `Play::engine_pump`); the game draws it at its
//! next frame. **Save to map…** shows the files the tuned clouds would
//! change and writes them on **Write**.
//!
//! With no game paired the map's own settings (time, bake, recipe) still
//! show, and the tool offers the scenario's run action for the live dials.
use dear_imgui_rs::{Ui, WindowFlags};

use super::controls;
use crate::app::App;
use crate::play::engine::Lighting;
use crate::play::look::{self, Control, Dial, Group, SavePlan};
use crate::theme;

const SAVE_TITLE: &str = "Save sky light to map###light-save-review";

/// What the tool keeps between frames.
#[derive(Default)]
pub struct LightUi {
    /// The save shown for review: its plan, or why there is none.
    plan: Option<Result<SavePlan, String>>,
    opening: bool,
    /// The last save's outcome, under the button.
    said: Option<String>,
    /// The Quick row, A/B and term views (`ui::light_ab`).
    ab: super::light_ab::AbUi,
}

/// What the tool asks of the window: start a game for the level.
pub enum Request {
    Start,
}

/// Draws the tool, in the order a user reaches for it: time and weather,
/// the sky, lighting and bake, then the power tools folded. `run` is the
/// scenario's run action's name (`Start round`, `Run mission`) for the
/// no-game state.
pub fn draw(ui: &Ui, app: &mut App, st: &mut LightUi, run: &str, offered: bool) -> Option<Request> {
    app.pairing.engine.params_wanted = true;
    let paired = app.pairing.published.is_some();
    let live = paired && offered && app.pairing.engine.params.is_some();
    let dials = if live { look::dials(&app.pairing.engine) } else { Vec::new() };
    let dynamic = app.pairing.engine.lighting == Some(Lighting::Dynamic);
    let of = |group: Group| dials.iter().filter(|d| d.group == group).collect::<Vec<&Dial>>();

    // The game's lighting mode first: the live sun, day cycle and clouds
    // need Dynamic; with or without a game, the choice waits for the next.
    theme::section(ui, "Lighting");
    super::play::lighting_menu(ui, app);
    if let Some((line, warn)) = app.pairing.engine.dynamic_line() {
        controls::readout(ui, &line, warn.then_some(theme::WARN));
    }
    theme::section(ui, "Time and weather");
    super::light_env::time(ui, app);
    let asked = if !paired || !offered {
        no_game(ui, run, paired)
    } else {
        if !live {
            controls::readout(ui, "Waiting for the game's values", None);
        }
        None
    };
    if live {
        theme::group_header(ui, Group::Clouds.label());
        clouds_head(ui, app);
        for d in of(Group::Clouds) {
            dial(ui, app, d);
        }
        save_row(ui, app, st);
    }

    theme::section(ui, "Sky");
    for d in of(Group::Atmosphere) {
        dial(ui, app, d);
    }
    let haze = of(Group::Volumes);
    if !haze.is_empty() {
        theme::group_header(ui, Group::Volumes.label());
        if !dynamic {
            controls::readout(ui, "The haze and shafts draw under Lighting \u{b7} Dynamic", None);
        }
        for d in haze {
            dial(ui, app, d);
        }
    }
    if theme::fold(ui, "Sun path", !live) {
        super::light_env::sun_path(ui, app);
    }

    theme::section(ui, "Lighting and bake");
    if live {
        if dynamic {
            controls::readout(ui, "Lighting \u{b7} Dynamic: the sun, the bounce and the haze draw live", None);
        } else {
            live_sun_off(ui, app);
        }
        for group in [Group::Lightmaps, Group::Bounce] {
            let rows = of(group);
            if rows.is_empty() {
                continue;
            }
            theme::group_header(ui, group.label());
            if group == Group::Bounce && !dynamic {
                controls::readout(ui, "The live bounce draws under Lighting \u{b7} Dynamic", None);
            }
            for d in rows {
                dial(ui, app, d);
            }
        }
    }
    super::light_bake::draw(ui, app);

    if live {
        super::light_ab::keys(ui, app, &mut st.ab);
        if theme::fold(ui, "Power tools", false) {
            super::light_ab::draw(ui, app, &mut st.ab);
            let other = of(Group::Other);
            if !other.is_empty()
                && let Some(_node) =
                    theme::tree_node(ui, "light-other", Group::Other.label(), dear_imgui_rs::TreeNodeFlags::empty())
            {
                for d in other {
                    dial(ui, app, d);
                }
            }
            super::light_inspect::draw(ui, app);
        }
    }
    if let Some(note) = &app.pairing.engine.note {
        controls::readout(ui, note, Some(theme::WARN));
    }
    save_dialog(ui, st);
    asked
}

/// No game to tune: what the live dials need and how to start one.
fn no_game(ui: &Ui, run: &str, paired: bool) -> Option<Request> {
    if paired {
        controls::readout(ui, "The paired game offers no render values to tune (it answers no render.passes)", None);
        return None;
    }
    ui.text_wrapped(
        "Clouds, sky, haze, live bounce and lightmap brightness are the running game's own dials. Start a game \
         on this level and they list here, changed live while you look.",
    );
    let start = controls::action(ui, run, "light-start");
    ui.set_item_tooltip("Starts the level in the World, as the scenario's run action does");
    start.then_some(Request::Start)
}

/// While the lighting is not Dynamic: the live sun needs it.
fn live_sun_off(ui: &Ui, app: &mut App) {
    controls::readout(ui, "The live sun runs under Lighting \u{b7} Dynamic", None);
    if controls::action(ui, "Use Dynamic lighting", "light-dynamic") {
        app.pairing.engine.choose_lighting(Lighting::Dynamic);
    }
    ui.set_item_tooltip(Lighting::Dynamic.blurb());
}

/// The cloud layer's map and where it came from: the map's `clds` tag, a
/// converted level's file, or nothing.
fn clouds_head(ui: &Ui, app: &App) {
    let Some(layer) = app.pairing.engine.cloud_layer.as_ref() else {
        controls::readout(ui, "Waiting for the game's cloud layer", None);
        return;
    };
    let map = layer["map"].as_str().unwrap_or("no map");
    let from = match (layer["source"].as_str(), layer["path"].as_str()) {
        (Some("tag"), _) => format!("clds tag {}", layer["tag"].as_str().unwrap_or("?")),
        (Some("level"), Some(p)) => format!("the level's {}", file_name(p)),
        _ => "no clds tag: this map draws no clouds".to_owned(),
    };
    controls::readout(ui, &format!("{map} \u{b7} {from}"), None);
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// One dial: its control, its line as the tooltip, and Reset once set.
pub(super) fn dial(ui: &Ui, app: &mut App, d: &Dial) {
    let id = format!("dial-{}", d.name);
    let Some(value) = d.value.filter(|v| v.is_finite()) else {
        controls::readout(ui, &format!("{}: the game's own", d.label), None);
        if !d.about.is_empty() {
            ui.set_item_tooltip(&d.about);
        }
        return;
    };
    let mut set = None;
    match &d.control {
        Control::Slider { min, max } => {
            ui.set_next_item_width(180.0);
            let mut v = value as f32;
            if ui.slider_f32(&format!("{}###{id}", d.label), &mut v, *min as f32, *max as f32) {
                set = Some(f64::from(v));
            }
        }
        Control::Switch => {
            if controls::switch(ui, &d.label, &id, value >= 0.5) {
                set = Some(if value >= 0.5 { 0.0 } else { 1.0 });
            }
        }
        Control::Choice(choices) => {
            let now = choices.iter().find(|(v, _)| (*v - value).abs() < 0.5).map_or("?", |(_, l)| *l);
            if let Some(_list) = controls::menu(ui, &format!("{}: {now}", d.label), &id, &d.about) {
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
    if d.set {
        ui.same_line();
        if controls::ghost(ui, "Reset", &format!("{id}-reset")) {
            app.pairing.engine.set_param(&d.name, None);
        }
        let back = if matches!(d.group, Group::Clouds | Group::Atmosphere) {
            "Back to the map's item's value"
        } else {
            "Back to the game's default"
        };
        ui.set_item_tooltip(back);
    }
    if let Some(v) = set {
        app.pairing.engine.set_param(&d.name, Some(v));
    }
}

/// **Save to map…**, off with its reason, and the last save's outcome.
fn save_row(ui: &Ui, app: &App, st: &mut LightUi) {
    let off = look::save_off(&app.pairing.engine);
    // A picker (it opens the save's review), greyed with its reason.
    let clicked = {
        let _grey = ui.begin_disabled_with_cond(off.is_some());
        controls::picker(ui, "Save to map", "light-save")
    };
    if let Some(why) = &off
        && ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED)
    {
        ui.set_item_tooltip(why);
    }
    if clicked && off.is_none() {
        let e = &app.pairing.engine;
        st.plan = e.cloud_layer.as_ref().map(|layer| look::plan_save_all(layer, e.sky_dir().as_deref()));
        st.opening = true;
        st.said = None;
    }
    if off.is_none() {
        ui.set_item_tooltip(
            "Write the sky and atmosphere fields to this map's content/sky item; shows the change first",
        );
    }
    if let Some(said) = &st.said {
        controls::readout(ui, said, None);
    }
}

/// The save's review: each file and the fields it changes, Write and
/// Cancel.
fn save_dialog(ui: &Ui, st: &mut LightUi) {
    if std::mem::take(&mut st.opening) {
        ui.open_popup(SAVE_TITLE);
    }
    let Some(_popup) = ui
        .begin_modal_popup_config(SAVE_TITLE)
        .flags(WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_SAVED_SETTINGS)
        .begin()
    else {
        return;
    };
    let mut close = false;
    match &st.plan {
        None => close = true,
        Some(Err(why)) => {
            ui.text_wrapped(why);
            close = controls::action(ui, "Close", "light-save-close");
        }
        Some(Ok(plan)) => {
            ui.text(format!("Map {}", plan.map));
            for f in &plan.files {
                let what = if f.before.is_none() { "new" } else { "changed" };
                controls::readout(ui, &format!("{}  ({what})", f.path.display()), None);
            }
            if plan.new_item {
                ui.text_wrapped(format!(
                    "{} shares its item with other maps, or has none: it gets its own, added last to package.toml, and the other maps keep theirs.",
                    plan.map
                ));
            }
            ui.separator();
            if plan.changes.is_empty() {
                controls::readout(ui, "The item already has these values", None);
            }
            for line in &plan.changes {
                ui.text(line);
            }
            ui.separator();
            if controls::action(ui, "Write", "light-save-write") {
                st.said = Some(match look::write(plan) {
                    Ok(()) => format!(
                        "Saved to {}. The next load of {} reads it.",
                        file_name(&plan.file.to_string_lossy()),
                        plan.map
                    ),
                    Err(why) => why,
                });
                close = true;
            }
            ui.same_line();
            close |= controls::ghost(ui, "Cancel", "light-save-cancel");
        }
    }
    if close {
        st.plan = None;
        ui.close_current_popup();
    }
}
