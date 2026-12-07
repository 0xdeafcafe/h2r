//! The Map home's Environment tool (docs/apps/studio/light-lens.md), in
//! the order a user reaches for it. **Time and weather**: the hour and
//! cycle the viewport's time bar sets, the sun's strength, Save, the
//! clouds (the map's `clds` tag) and the world (its `wrld` tag), each
//! field a tag edit (`ui::light_sky`, docs/apps/studio/light-lens.md,
//! "Clouds and the world as tags"). **Sky**: the atmosphere and its Save to
//! map, the haze and shafts, the sun's path.
//! **Lighting and bake**: the lighting choice, the lightmap and bounce
//! dials, Bake and Recipe. **Power tools**, folded: the Quick row, A/B,
//! the term views, any other parameter and the per-light inspector.
//!
//! Each dial is a control of its kind (`play::look::Control`), with
//! **Reset** once set. A dial moved is one `render.param` a frame
//! (`Engine::set_param`, `Play::engine_pump`); the game draws it at its
//! next frame. Each save (the clouds' and the world's into their tag
//! sources, the sky light's into its item) shows the files it would change
//! and writes them on **Write**.
//!
//! With no game paired the map's own settings (time, bake, recipe) still
//! show, and the tool offers the scenario's run action for the live dials.
use dear_imgui_rs::{Ui, WindowFlags};

use super::controls;
use crate::app::App;
use crate::app::{clouds, sky_tags, world_tag};
use crate::play::engine::Lighting;
use crate::play::look::{self, Control, Dial, Group, SavePlan};
use crate::theme;

const SAVE_TITLE: &str = "Save to map###light-save-review";

/// Which save the review shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Saving {
    /// The map's `clds` tag's source.
    Clouds,
    /// The map's `wrld` tag's source.
    World,
    /// The sky light's `content/sky` item.
    SkyLight,
}

/// What the tool keeps between frames.
#[derive(Default)]
pub struct LightUi {
    /// The save shown for review: which, and its plan or why there is none.
    plan: Option<(Saving, Result<SavePlan, String>)>,
    opening: bool,
    /// The last save's outcome, under the button.
    said: Option<String>,
    /// The Quick row, A/B and term views (`ui::light_ab`).
    ab: super::light_ab::AbUi,
    /// The clouds' and the world's rows (`ui::light_sky`).
    sky: super::light_sky::SkyTagsUi,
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
    let mut said = None;
    theme::group_header(ui, Group::Clouds.label());
    if super::light_sky::clouds_head(ui, app, &mut said) {
        super::light_sky::editor_button(ui, app);
        said = super::light_sky::cloud_rows(ui, app, &mut st.sky).or(said);
        tag_save_row(ui, app, st, Saving::Clouds);
    }
    theme::group_header(ui, "World");
    if super::light_sky::world_head(ui, app, &mut said) {
        said = super::light_sky::world_rows(ui, app, &mut st.sky).or(said);
        tag_save_row(ui, app, st, Saving::World);
    }
    if said.is_some() {
        st.said = said;
    }

    theme::section(ui, "Sky");
    for d in of(Group::Atmosphere) {
        dial(ui, app, d);
    }
    if live {
        save_row(ui, app, st);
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
    save_dialog(ui, app, st);
    if let Some(said) = &st.said {
        controls::readout(ui, said, None);
    }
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

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// One dial: its control, its line as the tooltip, and Reset once set.
pub(super) fn dial(ui: &Ui, app: &mut App, d: &Dial) {
    let id = format!("dial-{}", d.name);
    // A dial with no value yet is not listed: no row of "X: unset".
    let Some(value) = d.value.filter(|v| v.is_finite()) else {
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
        let back = if d.group == Group::Atmosphere {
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

/// **Save clouds…** or **Save world…**: the review of the save into the
/// tag's source, off with its reason (nothing changed, no item).
fn tag_save_row(ui: &Ui, app: &mut App, st: &mut LightUi, which: Saving) {
    let (label, id, pending) = match which {
        Saving::Clouds => ("Save clouds", "light-save-clouds", clouds::pending(app)),
        _ => ("Save world", "light-save-world", world_tag::pending(app)),
    };
    let off = pending.as_ref().err().cloned();
    let clicked = {
        let _grey = ui.begin_disabled_with_cond(off.is_some());
        controls::picker(ui, label, id)
    };
    match (&off, &pending) {
        (Some(why), _) if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) => {
            ui.set_item_tooltip(why);
        }
        (None, Ok((file, fields))) => {
            ui.set_item_tooltip(format!("Write {} into {}; shows the change first", fields.join(", "), file.display()));
        }
        _ => {}
    }
    if clicked && off.is_none() {
        let plan = match which {
            Saving::Clouds => clouds::plan_save(app),
            _ => world_tag::plan_save(app),
        };
        st.plan = Some((which, plan));
        st.opening = true;
        st.said = None;
    }
}

/// **Save to map…** for the sky light, off with its reason.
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
        st.plan = e.cloud_layer.as_ref().map(|layer| (Saving::SkyLight, look::plan_save_all(layer, e.sky_dir().as_deref())));
        st.opening = true;
        st.said = None;
    }
    if off.is_none() {
        ui.set_item_tooltip(
            "Write the sky and atmosphere fields to this map's content/sky item; shows the change first",
        );
    }
}

/// The save's review: each file and the fields it changes, Write and
/// Cancel.
fn save_dialog(ui: &Ui, app: &mut App, st: &mut LightUi) {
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
        Some((_, Err(why))) => {
            ui.text_wrapped(why);
            close = controls::action(ui, "Close", "light-save-close");
        }
        Some((which, Ok(plan))) => {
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
                let written = match which {
                    Saving::SkyLight => look::write(plan),
                    Saving::Clouds => sky_tags::write(plan).map(|()| clouds::wrote(app)),
                    Saving::World => sky_tags::write(plan).map(|()| world_tag::wrote(app)),
                };
                st.said = Some(match written {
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
