//! The Map home's Environment tool (docs/apps/studio/light-lens.md). The
//! sky is the page's subject: the day as a bar of sky with the sun on its
//! arc, the times of day as tiles, then one section at a time behind icon
//! tabs (Sun, Sky, Clouds, World, Fog, Bounce, Bake, More). Every value
//! is set by dragging something that looks like it
//! (docs/apps/studio/design-standards.md, "Visual tools"): a bar's fill, a
//! dial, the ball, a swatch, a tile. Clouds and World edit the map's
//! `clds` and `wrld` tags, each field a tag edit (`ui::light_sky`,
//! docs/apps/studio/light-lens.md, "Clouds and the world as tags").
//!
//! Each dial is a control of its kind (`play::look::Control`), with
//! Reset once set. A dial moved is one `render.param` a frame
//! (`Engine::set_param`, `Play::engine_pump`); the game draws it at its
//! next frame. Each save (the clouds' and the world's into their tag
//! sources, the sky light's into its item) shows the files it would change
//! and writes them on **Write**.
//!
//! With no game paired the map's own settings (time, clouds, bake) still
//! show, and a section of live dials offers the scenario's run action.
use dear_imgui_rs::{Ui, WindowFlags};

use super::controls::{self, Mark, Thumb, ToolItem};
use crate::app::App;
use crate::app::{clouds, sky_tags, world_tag};
use crate::play::engine::Lighting;
use crate::play::look::{self, Control, Dial, Group, SavePlan};
use crate::theme::tool_glyph::ToolGlyph;
use crate::theme::{self, ValueBar};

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

/// The widest a dial's bar grows.
const BAR_MAX: f32 = 220.0;

/// The tool's sections, one shown at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Sun,
    Sky,
    Clouds,
    World,
    Fog,
    Bounce,
    Bake,
    More,
}

impl Tab {
    pub const ALL: [Tab; 8] = [Tab::Sun, Tab::Sky, Tab::Clouds, Tab::World, Tab::Fog, Tab::Bounce, Tab::Bake, Tab::More];

    pub const fn label(self) -> &'static str {
        match self {
            Tab::Sun => "Sun",
            Tab::Sky => "Sky",
            Tab::Clouds => "Clouds",
            Tab::World => "World",
            Tab::Fog => "Fog",
            Tab::Bounce => "Bounce",
            Tab::Bake => "Bake",
            Tab::More => "More",
        }
    }

    const fn mark(self) -> Mark {
        match self {
            Tab::Sun => Mark::Drawn(ToolGlyph::Sun),
            Tab::Sky => Mark::Drawn(ToolGlyph::Sky),
            Tab::Clouds => Mark::Drawn(ToolGlyph::Cloud),
            Tab::World => Mark::Font(theme::icon::DISC),
            Tab::Fog => Mark::Drawn(ToolGlyph::Fog),
            Tab::Bounce => Mark::Drawn(ToolGlyph::Bounce),
            Tab::Bake => Mark::Font(theme::icon::ZAP),
            Tab::More => Mark::Font(theme::icon::SLIDERS),
        }
    }

    /// The dial groups the section lists, in order.
    pub const fn groups(self) -> &'static [Group] {
        match self {
            Tab::Sky => &[Group::Atmosphere],
            Tab::Fog => &[Group::Volumes],
            Tab::Bounce => &[Group::Lightmaps, Group::Bounce],
            Tab::More => &[Group::Other],
            Tab::Sun | Tab::Clouds | Tab::World | Tab::Bake => &[],
        }
    }
}

/// What the tool keeps between frames.
#[derive(Default)]
pub struct LightUi {
    /// The section shown.
    tab: Tab,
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

/// Whether a dial has a value to show: one the game has not said draws
/// nothing.
pub(super) fn valued(d: &Dial) -> bool {
    d.value.is_some_and(f64::is_finite)
}

/// Draws the tool: the lighting choice with Save and Revert beside it,
/// the day's sky and its presets, the section tabs and the section
/// shown (Clouds and World are the map's `clds` and `wrld` tags). `run` is the scenario's run action's name (`Start round`,
/// `Run mission`) for the no-game state.
pub fn draw(ui: &Ui, app: &mut App, st: &mut LightUi, run: &str, offered: bool) -> Option<Request> {
    app.pairing.engine.params_wanted = true;
    let paired = app.pairing.published.is_some();
    let live = paired && offered && app.pairing.engine.params.is_some();
    let dials = if live { look::dials(&app.pairing.engine) } else { Vec::new() };
    let of = |group: Group| dials.iter().filter(|d| d.group == group && valued(d)).collect::<Vec<&Dial>>();

    head(ui, app);

    // The subject: the day's sky, and the times of day as tiles.
    super::light_env::day(ui, app);

    let marks: Vec<(Mark, &str)> = Tab::ALL.iter().map(|t| (t.mark(), t.label())).collect();
    let at = Tab::ALL.iter().position(|t| *t == st.tab).unwrap_or(0);
    if let Some(i) = controls::icon_tabs(ui, "light-tab", &marks, at) {
        st.tab = Tab::ALL[i];
    }
    ui.spacing();

    let dynamic = app.pairing.engine.lighting == Some(Lighting::Dynamic);
    let mut asked = None;
    match st.tab {
        Tab::Sun => super::light_env::sun(ui, app),
        Tab::Clouds => {
            // The covers and the door to the 3D editor, then the tag.
            super::light_env::cloud_presets(ui, app);
            clouds_editor(ui, app);
            let mut said = None;
            if super::light_sky::clouds_head(ui, app, &mut said) {
                said = super::light_sky::cloud_rows(ui, app, &mut st.sky).or(said);
                tag_save_row(ui, app, st, Saving::Clouds);
            }
            if said.is_some() {
                st.said = said;
            }
        }
        Tab::World => {
            let mut said = None;
            if super::light_sky::world_head(ui, app, &mut said) {
                said = super::light_sky::world_rows(ui, app, &mut st.sky).or(said);
                tag_save_row(ui, app, st, Saving::World);
            }
            if said.is_some() {
                st.said = said;
            }
        }
        Tab::Sky | Tab::Fog | Tab::Bounce => {
            if live {
                let groups = st.tab.groups();
                let mut any = false;
                for group in groups {
                    let list = of(*group);
                    if list.is_empty() {
                        continue;
                    }
                    if any {
                        theme::group_header(ui, group.label());
                    }
                    any = true;
                    if !dynamic && matches!(group, Group::Volumes | Group::Bounce) {
                        controls::readout(ui, "Drawn under Lighting \u{b7} Dynamic", None);
                    }
                    rows(ui, app, &list, &dials);
                }
                if !any {
                    nothing_listed(ui, dials.iter().any(|d| groups.contains(&d.group)));
                }
                if st.tab == Tab::Sky {
                    save_row(ui, app, st);
                }
            } else {
                asked = needs_game(ui, run, paired, offered);
            }
        }
        Tab::Bake => super::light_bake::draw(ui, app),
        Tab::More => {
            if live {
                super::light_ab::draw(ui, app, &mut st.ab);
                let other = of(Group::Other);
                if !other.is_empty() {
                    theme::section(ui, Group::Other.label());
                    rows(ui, app, &other, &dials);
                }
                super::light_inspect::draw(ui, app);
            } else {
                asked = needs_game(ui, run, paired, offered);
            }
        }
    }
    if live {
        super::light_ab::keys(ui, app, &mut st.ab);
    }

    super::light_env::foot(ui, app);
    if let Some(note) = &app.pairing.engine.note {
        controls::readout(ui, note, Some(theme::WARN));
    }
    save_dialog(ui, app, st);
    if let Some(said) = &st.said {
        controls::readout(ui, said, None);
    }
    asked
}

/// The head row: the lighting as segments, then Save environment and
/// Revert as icons; under it Dynamic's one status line, when it has one.
fn head(ui: &Ui, app: &mut App) {
    let chosen = app.pairing.engine.lighting;
    app.pairing.engine.dynamic_wanted |= chosen == Some(Lighting::Dynamic);
    let names: Vec<&str> = Lighting::ALL.iter().map(|l| l.label()).collect();
    let mut at = chosen.and_then(|c| Lighting::ALL.iter().position(|l| *l == c)).unwrap_or(usize::MAX);
    if theme::segmented(ui, "light-lighting", &names, &mut at)
        && let Some(l) = Lighting::ALL.get(at)
    {
        app.pairing.engine.choose_lighting(*l);
    }
    // Each lighting in a line; Dynamic's says what it turns on.
    let about: Vec<String> = Lighting::ALL.iter().map(|l| format!("{}: {}", l.label(), l.blurb())).collect();
    ui.set_item_tooltip(about.join("\n"));
    super::light_env::save_tools(ui, app);
    if let Some((line, warn)) = app.pairing.engine.dynamic_line() {
        controls::readout(ui, &line, warn.then_some(theme::WARN));
    }
}

/// A section with no dial to draw: one quiet line while the game has yet
/// to say its values (`waiting`), else that it lists none of this kind.
fn nothing_listed(ui: &Ui, waiting: bool) {
    if waiting {
        controls::readout(ui, "Waiting for the game's values", None);
    } else {
        theme::empty_inline(ui, "", "Nothing to tune here", "The running game lists no value of this kind.", None);
    }
}

/// No game to tune: what the live dials need and how to start one.
fn needs_game(ui: &Ui, run: &str, paired: bool, offered: bool) -> Option<Request> {
    if paired && offered {
        controls::readout(ui, "Waiting for the game's values", None);
        return None;
    }
    if paired {
        theme::empty_inline(
            ui,
            theme::icon::ALERT,
            "Nothing to tune",
            "The paired game offers no render values (it answers no render.passes).",
            None,
        );
        return None;
    }
    let start = theme::empty_inline(
        ui,
        theme::icon::PLAY,
        "Tune it live",
        "These values come from the running game. Start the level and drag them while you look.",
        Some(&format!("{run}###light-start")),
    );
    start.then_some(Request::Start)
}

/// The cloud layer as one picture of the sky now under its cover: the
/// door to the Clouds editor (`ui::clouds_editor`, the layer in 3D with
/// its styles and handles), as `light_sky::editor_button` opens it. Drawn
/// only for a map with a cloud layer.
fn clouds_editor(ui: &Ui, app: &mut App) {
    let Some((cover, _)) = clouds::cover(app) else {
        return;
    };
    let hour = app.pairing.environment.hour_now(std::time::Instant::now());
    let width = ui.content_region_avail()[0].clamp(120.0, 320.0);
    let tip = "Open the Clouds editor: the clouds drawn in 3D; pick a style, drag the layer and its handles";
    let tile = [Thumb::new("light-clouds-editor", "Clouds editor", tip)];
    let picked = controls::thumbnail_grid(ui, &tile, None, [width, 120.0], |dl, _, a, b| {
        controls::sky_thumb(dl, a, b, hour / 24.0, cover);
    });
    if picked.is_some() {
        clouds::open_editor(app);
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The places a bar's hint shows for a value between `min` and `max`.
pub(super) fn decimals(min: f64, max: f64) -> usize {
    let span = (max - min).abs();
    if span >= 100.0 {
        0
    } else if span >= 10.0 {
        1
    } else {
        2
    }
}

/// The stem of a colour's channel and which channel it is: the name
/// ends in `r`, `g` or `b` after a `.`, a `_` or a space
/// (`clouds.sun_tint.r`, `clouds.ambient_g`, `Lit tone b`).
pub(super) fn channel(name: &str) -> Option<(&str, usize)> {
    let at = match name.chars().last()? {
        'r' => 0,
        'g' => 1,
        'b' => 2,
        _ => return None,
    };
    let stem = &name[..name.len() - 1];
    let stem = stem.strip_suffix(['.', '_', ' '])?;
    (!stem.is_empty()).then_some((stem, at))
}

/// The three channel dials of the colour `d` is a channel of, when `all`
/// lists all three.
pub(super) fn triple<'a>(d: &Dial, all: &'a [Dial]) -> Option<[&'a Dial; 3]> {
    let (stem, _) = channel(&d.name)?;
    let find = |c: usize| all.iter().find(|o| o.group == d.group && channel(&o.name) == Some((stem, c)));
    Some([find(0)?, find(1)?, find(2)?])
}

/// A swatch shows 0 to 1; a tint may run past it. The swatch's colour for
/// `rgb` and the scale that puts a picked colour back in its range.
pub(super) fn swatch_scale(rgb: [f32; 3]) -> ([f32; 3], f32) {
    let most = rgb.iter().copied().fold(1.0f32, f32::max);
    (rgb.map(|c| (c / most).clamp(0.0, 1.0)), most)
}

/// A list of dials, one a row; the three channels of a colour are one
/// swatch.
fn rows(ui: &Ui, app: &mut App, list: &[&Dial], all: &[Dial]) {
    for d in list {
        dial_or_colour(ui, app, d, all, false);
    }
}

/// One dial of a section or (`quick`) of the Quick row. A channel of a
/// colour draws the colour's swatch at its red channel and nothing at
/// the others; a colour with a channel the game has not said draws
/// nothing. A dial with no value draws nothing.
pub(super) fn dial_or_colour(ui: &Ui, app: &mut App, d: &Dial, all: &[Dial], quick: bool) {
    let Some(rgb) = triple(d, all) else {
        if quick {
            dial_as(ui, app, d, &format!("quick-{}", d.name), &d.name, false);
        } else {
            dial_as(ui, app, d, &format!("dial-{}", d.name), &d.label, true);
        }
        return;
    };
    if rgb[0].name == d.name && rgb.iter().all(|c| valued(c)) {
        colour(ui, app, rgb, quick);
    }
}

/// A colour of three channel dials: its swatch, its name, and Reset once
/// any channel is set.
fn colour(ui: &Ui, app: &mut App, rgb: [&Dial; 3], quick: bool) {
    let stem = channel(&rgb[0].name).map_or(rgb[0].name.as_str(), |(s, _)| s);
    let id = format!("{}-{stem}", if quick { "quick" } else { "dial" });
    let name = if quick { stem } else { channel(&rgb[0].label).map_or(rgb[0].label.as_str(), |(n, _)| n) };
    let now = rgb.map(|d| d.value.unwrap_or(0.0) as f32);
    let (mut shown, scale) = swatch_scale(now);
    if controls::swatch(ui, &id, &mut shown, &format!("{name}: click to pick")) {
        for (d, c) in rgb.iter().zip(shown) {
            app.pairing.engine.set_param(&d.name, Some(f64::from(c * scale)));
        }
    }
    ui.same_line();
    theme::caption_label(ui, name);
    if !quick && rgb.iter().any(|d| d.set) {
        ui.same_line();
        if controls::icon_tool(ui, &ToolItem::new(Mark::Font(theme::icon::UNDO), format!("{id}-reset"), "Back to the map's item's value")) {
            for d in rgb {
                app.pairing.engine.set_param(&d.name, None);
            }
        }
    }
}

/// One dial under `label` with the ID `id`: a slider is a bar dragged
/// along its fill, a switch a switch, a choice of a few a row of
/// segments (a menu past four); `reset` offers Reset once it is set. A
/// dial the game has given no value draws nothing.
pub(super) fn dial_as(ui: &Ui, app: &mut App, d: &Dial, id: &str, label: &str, reset: bool) {
    let Some(value) = d.value.filter(|v| v.is_finite()) else {
        return;
    };
    let room = if reset && d.set { theme::control_h() + 8.0 } else { 0.0 };
    let mut set = None;
    let mut tipped = false;
    match &d.control {
        Control::Slider { min, max } => {
            let width = (ui.content_region_avail()[0] - room).clamp(80.0, BAR_MAX);
            let mut v = value as f32;
            let bar = ValueBar { label, lo: *min as f32, hi: *max as f32, decimals: decimals(*min, *max), unit: "" };
            if controls::value_bar(ui, id, &mut v, width, bar) {
                set = Some(f64::from(v));
            }
        }
        Control::Switch => {
            if controls::switch(ui, label, id, value >= 0.5) {
                set = Some(if value >= 0.5 { 0.0 } else { 1.0 });
            }
        }
        Control::Choice(choices) if choices.len() <= 4 => {
            let names: Vec<&str> = choices.iter().map(|(_, l)| *l).collect();
            let mut at = choices.iter().position(|(v, _)| (*v - value).abs() < 0.5).unwrap_or(usize::MAX);
            if theme::segmented(ui, id, &names, &mut at) {
                set = choices.get(at).map(|(v, _)| *v);
            }
            if !d.about.is_empty() {
                ui.set_item_tooltip(&d.about);
            }
            tipped = true;
            ui.same_line();
            theme::caption_label(ui, label);
        }
        Control::Choice(choices) => {
            let now = choices.iter().find(|(v, _)| (*v - value).abs() < 0.5).map_or("?", |(_, l)| *l);
            if let Some(_list) = controls::menu(ui, &format!("{label}: {now}"), id, &d.about) {
                for (v, name) in choices.iter() {
                    if ui.selectable_config(name).selected(*name == now).build() {
                        set = Some(*v);
                    }
                }
            }
            tipped = true;
        }
    }
    if !d.about.is_empty() && !tipped {
        ui.set_item_tooltip(&d.about);
    }
    if reset && d.set {
        ui.same_line();
        let back = if d.group == Group::Atmosphere {
            "Back to the map's item's value"
        } else {
            "Back to the game's default"
        };
        if controls::icon_tool(ui, &ToolItem::new(Mark::Font(theme::icon::UNDO), format!("{id}-reset"), back)) {
            app.pairing.engine.set_param(&d.name, None);
        }
    }
    if let Some(v) = set {
        app.pairing.engine.set_param(&d.name, Some(v));
    }
}

/// **Save clouds** or **Save world**: the review of the save into the
/// tag's source, off with its reason (nothing changed, no item).
fn tag_save_row(ui: &Ui, app: &mut App, st: &mut LightUi, which: Saving) {
    let (label, id, pending) = match which {
        Saving::Clouds => ("Save clouds", "light-save-clouds", clouds::pending(app)),
        _ => ("Save world", "light-save-world", world_tag::pending(app)),
    };
    let off = pending.as_ref().err().cloned();
    let clicked = controls::action_off(ui, label, id, off.as_deref());
    if let Ok((file, fields)) = &pending {
        ui.set_item_tooltip(format!("Write {} into {}; shows the change first", fields.join(", "), file.display()));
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

/// **Save to map…** for the sky light as an icon, off with its reason,
/// beside the item it writes.
fn save_row(ui: &Ui, app: &App, st: &mut LightUi) {
    let off = look::save_off(&app.pairing.engine);
    let tip = "Save to map\u{2026} Writes the sky and atmosphere fields to this map's content/sky item; shows the change first";
    let save = ToolItem::new(Mark::Font(theme::icon::SAVE), "light-save", tip).off(off);
    if controls::icon_tool(ui, &save) {
        let e = &app.pairing.engine;
        st.plan = e.cloud_layer.as_ref().map(|layer| (Saving::SkyLight, look::plan_save_all(layer, e.sky_dir().as_deref())));
        st.opening = true;
        st.said = None;
    }
    if let Some(layer) = app.pairing.engine.cloud_layer.as_ref() {
        let map = layer["map"].as_str().unwrap_or("no map");
        let from = match (layer["source"].as_str(), layer["path"].as_str()) {
            (Some("package"), Some(p)) => format!("content/sky/{}", file_name(p)),
            (Some("level"), Some(p)) => format!("the level's {}", file_name(p)),
            _ => "no item yet: the save adds one".to_owned(),
        };
        ui.same_line();
        controls::readout(ui, &format!("{map} \u{b7} {from}"), None);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hint_has_fewer_places_the_wider_its_range() {
        assert_eq!(decimals(0.0, 1.0), 2);
        assert_eq!(decimals(-90.0, 90.0), 0);
        assert_eq!(decimals(0.0, 40.0), 1);
    }

    #[test]
    fn a_channel_names_its_colour_and_place() {
        assert_eq!(channel("clouds.sun_tint.r"), Some(("clouds.sun_tint", 0)));
        assert_eq!(channel("clouds.ambient.b"), Some(("clouds.ambient", 2)));
        assert_eq!(channel("clouds.ambient_g"), Some(("clouds.ambient", 1)));
        assert_eq!(channel("Lit tone r"), Some(("Lit tone", 0)));
        assert_eq!(channel("clouds.wind.x"), None);
        // A name that only ends in the letter is no channel.
        assert_eq!(channel("coverage"), None);
        assert_eq!(channel("clouds.blur"), None);
        assert_eq!(channel("r"), None);
    }

    #[test]
    fn a_tint_past_one_keeps_its_strength_through_the_swatch() {
        let (shown, scale) = swatch_scale([2.0, 1.0, 0.5]);
        assert_eq!((shown, scale), ([1.0, 0.5, 0.25], 2.0));
        // Within 0 to 1 the swatch is the colour itself.
        assert_eq!(swatch_scale([0.2, 0.4, 0.6]), ([0.2, 0.4, 0.6], 1.0));
    }

    #[test]
    fn every_section_has_its_own_name_and_the_groups_fall_in_one_each() {
        for (i, a) in Tab::ALL.iter().enumerate() {
            for b in &Tab::ALL[i + 1..] {
                assert_ne!(a.label(), b.label());
                assert_ne!(a.mark(), b.mark());
            }
        }
        // The clouds are the clds tag's rows, not dials of a group.
        for group in Group::ALL.into_iter().filter(|g| !matches!(g, Group::Sun | Group::Clouds)) {
            let n = Tab::ALL.iter().filter(|t| t.groups().contains(&group)).count();
            assert_eq!(n, 1, "{group:?}");
        }
    }
}
