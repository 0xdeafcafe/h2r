//! The Map home's Environment tool (docs/apps/studio/light-lens.md). The
//! sky is the page's subject: the day as a bar of sky with the sun on its
//! arc, the times of day as tiles, then one section at a time behind icon
//! tabs (Sun, Sky, Clouds, World, Bounce, Bake, More). Sky leads
//! with the map's **Original sky | 3D sky** choice and the 3D sky's bodies
//! (`ui::light_sky3d`). Clouds is the
//! Clouds editor inline (`ui::clouds_editor::inline`). Every value
//! is set by dragging something that looks like it
//! (docs/apps/studio/design-standards.md, "Visual tools"): a bar's fill, a
//! dial, the ball, a swatch, a tile. Clouds and World edit the map's
//! `clds` and `wrld` tags, each field a tag edit (`ui::light_sky`,
//! docs/apps/studio/light-lens.md, "Clouds and the world as tags").
//!
//! Each dial is a control of its kind (`play::look::Control`), with
//! Reset once set. A dial moved is written to the renderer's own state in
//! this process (`Engine::set_param`, `play::local`) and drawn at the next
//! frame: the tool needs no game. Each save (the clouds' and the world's
//! into their tag sources, the sky light's into its item) shows the files
//! it would change and writes them on **Write**.
use dear_imgui_rs::{Key, Ui};

use super::controls::{self, Mark, ToolItem, ViewState};
use crate::app::App;
use crate::app::{clouds, sky_tags, world_tag};
use crate::play::engine::Lighting;
use crate::play::look::{self, Control, Dial, Group, SavePlan};
use crate::theme::tool_glyph::ToolGlyph;
use crate::theme::{self, ValueBar};

const SAVE_TITLE: &str = "Save to scenario###light-save-review";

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
    Bounce,
    Bake,
    More,
}

impl Tab {
    pub const ALL: [Tab; 7] = [Tab::Sun, Tab::Sky, Tab::Clouds, Tab::World, Tab::Bounce, Tab::Bake, Tab::More];

    pub const fn label(self) -> &'static str {
        match self {
            Tab::Sun => "Sun",
            Tab::Sky => "Sky",
            Tab::Clouds => "Clouds",
            Tab::World => "World",
            Tab::Bounce => "Lightmaps",
            Tab::Bake => "Bake",
            Tab::More => "More",
        }
    }

    /// The id `env.tab` takes (`app::env_tab::IDS`).
    pub const fn id(self) -> &'static str {
        match self {
            Tab::Sun => "sun",
            Tab::Sky => "sky",
            Tab::Clouds => "clouds",
            Tab::World => "world",
            Tab::Bounce => "bounce",
            Tab::Bake => "bake",
            Tab::More => "more",
        }
    }

    /// The sections the strip shows: Bake only when the open map is a
    /// custom one (`custom`).
    pub fn shown(custom: bool) -> Vec<Tab> {
        Tab::ALL.into_iter().filter(|t| custom || *t != Tab::Bake).collect()
    }

    /// What the section holds, as its title line says it.
    pub const fn about(self) -> &'static str {
        match self {
            Tab::Sun => "Where the sun stands and the light it gives",
            Tab::Sky => "The level's sky: original or 3D, and its atmosphere",
            Tab::Clouds => "The cloud layer: styles, cover and wind",
            Tab::World => "What the map stands on (a planet or a ring), its night, exposure and water",
            Tab::Bounce => "How bright the level's baked light is, and which set it shows",
            Tab::Bake => "Bake the level's lightmaps and edit their recipe",
            Tab::More => "Every other value, and A/B compare",
        }
    }

    const fn mark(self) -> Mark {
        match self {
            Tab::Sun => Mark::Drawn(ToolGlyph::Sun),
            Tab::Sky => Mark::Drawn(ToolGlyph::Sky),
            Tab::Clouds => Mark::Drawn(ToolGlyph::Cloud),
            Tab::World => Mark::Font(theme::icon::DISC),
            Tab::Bounce => Mark::Drawn(ToolGlyph::Bounce),
            Tab::Bake => Mark::Font(theme::icon::ZAP),
            Tab::More => Mark::Font(theme::icon::SLIDERS),
        }
    }

    /// The dial groups the section lists, in order.
    pub const fn groups(self) -> &'static [Group] {
        match self {
            Tab::Sky => &[Group::Atmosphere],
            Tab::Bounce => &[Group::Lightmaps],
            Tab::More => &[Group::Other],
            Tab::Sun | Tab::Clouds | Tab::World | Tab::Bake => &[],
        }
    }
}

/// What the tool keeps between frames.
#[derive(Default)]
pub struct LightUi {
    clock: super::light_env::Clock,
    /// The section shown.
    tab: Tab,
    /// The save shown for review: which, and its plan or why there is none.
    plan: Option<(Saving, Result<SavePlan, String>)>,
    opening: bool,
    /// What the last add, remove or sky change said, at the foot.
    said: Option<String>,
    /// What the last Write of the clouds, the world or the sky light did,
    /// under its Save ([`wrote_line`]).
    wrote: Option<Wrote>,
    /// The Quick row, A/B and term views (`ui::light_ab`).
    ab: super::light_ab::AbUi,
    /// The clouds' and the world's rows (`ui::light_sky`).
    sky: super::light_sky::SkyTagsUi,
    /// The BSPs' atlas thumbnails in Bake (`ui::light_bake`).
    pics: super::map_list::MapListUi,
    /// Why the last Save of the environment failed, shown as a Failed band
    /// under the header until a save goes through or nothing is unsaved.
    failed: Option<String>,
}

/// Whether a dial has a value to show: one the game has not said draws
/// nothing.
pub(super) fn valued(d: &Dial) -> bool {
    d.value.is_some_and(f64::is_finite)
}

/// Draws the tool: the lighting choice with Save and Revert beside it,
/// the day's sky and its presets, the section tabs and the section
/// shown (Clouds and World are the map's `clds` and `wrld` tags).
pub fn draw(
    ui: &Ui, app: &mut App, st: &mut LightUi, gpu: &mut crate::viewport::Gpu<'_>,
    clouds_ui: &mut super::clouds_editor::CloudsEditorUi,
) {
    app.pairing.engine.params_wanted = true;
    app.pairing.engine.refresh(std::time::Instant::now());
    let dials = look::dials(&app.pairing.engine);
    // The per-map controls under World own the night dials. A second
    // raw slider in More would bypass draft history and saving.
    let of = |group: Group| {
        dials.iter()
            .filter(|d| d.group == group && valued(d) && sky_light::night::dial(&d.name).is_none())
            .collect::<Vec<&Dial>>()
    };

    head(ui, app, st);

    // The subject: the day's sky, and the times of day as tiles.
    super::light_env::day(ui, app, &mut st.clock);

    // Bake is there only for a custom map: Halo 1, 2 and 3 maps keep the
    // lighting they shipped with (`app::light_bake::gate`).
    let tabs = Tab::shown(app.light_bake_custom_map().is_some());
    if let Some(want) = app.env_tab.want.take()
        && let Some(tab) = tabs.iter().find(|t| t.id() == want)
    {
        st.tab = *tab;
    }
    if !tabs.contains(&st.tab) {
        st.tab = Tab::default();
    }
    let marks: Vec<(Mark, &str)> = tabs.iter().map(|t| (t.mark(), t.label())).collect();
    let at = tabs.iter().position(|t| *t == st.tab).unwrap_or(0);
    if let Some(i) = controls::icon_tabs(ui, "light-tab", &marks, at) {
        st.tab = tabs[i];
    }
    app.env_tab.now = st.tab.id();
    // The section's title: the strip is icons, so its name and what it holds
    // are written out under it.
    theme::group_header(ui, st.tab.label());
    controls::note(ui, st.tab.about(), Some(theme::FAINT));

    match st.tab {
        Tab::Sun => {
            super::light_env::sun(ui, app);
            super::light_env::shadows(ui, app);
        }
        Tab::Clouds => {
            // Where the tag lives (Add, Remove), the covers, then the
            // Clouds editor itself: the layer in 3D, its styles, handles,
            // wind and light (docs/apps/studio/design-standards.md,
            // "Visual tools"), and Save.
            let mut said = None;
            if super::light_sky::clouds_head(ui, app, &mut said) {
                super::light_env::cloud_presets(ui, app);
                super::clouds_editor::inline(ui, app, clouds_ui, gpu);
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
            super::light_env::night_controls(ui, app);
            // Water is the level's own (docs/apps/studio/water.md): the
            // World tab is its home. What Place water does, where the
            // water is kept, and why it is off when it is.
            theme::group_header(ui, "Water");
            let target = app.water_target();
            controls::note(ui, &water_about(target.as_ref().ok().map(|(p, m)| (p.as_str(), m.as_str()))), Some(theme::DIM));
            let off = target.err();
            if controls::action_off(ui, "Place water", "env-place-water", off.as_deref()) {
                app.dispatch(crate::app::Action::PlaceWater);
            }
            if let Some(why) = &off {
                controls::note(ui, &format!("Off: {why}"), Some(theme::WARN));
            }
        }
        Tab::Sky | Tab::Bounce => {
            // The Sky section leads with the map's sky: the original, or
            // the 3D sky and its bodies.
            if st.tab == Tab::Sky
                && let Some(said) = super::light_sky3d::draw(ui, app)
            {
                st.said = Some(said);
            }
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
                rows(ui, app, &list, &dials);
            }
            if !any {
                nothing_listed(ui);
            }
            if st.tab == Tab::Sky {
                save_row(ui, app, st);
            }
        }
        Tab::Bake => super::light_bake::draw(ui, app, &mut st.pics, gpu),
        Tab::More => {
            super::light_ab::draw(ui, app, &mut st.ab);
            let other = of(Group::Other);
            if !other.is_empty() {
                theme::section(ui, Group::Other.label());
                rows(ui, app, &other, &dials);
            }
            super::light_inspect::draw(ui, app);
        }
    }
    super::light_ab::keys(ui, app, &mut st.ab);

    super::light_env::foot(ui, app);
    if let Some(note) = &app.pairing.engine.note {
        controls::note(ui, note, Some(theme::WARN));
    }
    save_dialog(ui, app, st);
    if let Some(said) = &st.said {
        controls::note(ui, said, None);
    }
}

/// The other lighting: the one a mode is compared against.
pub(super) fn other_lighting(l: Lighting) -> Lighting {
    match l {
        Lighting::Retail => Lighting::Dynamic,
        Lighting::Dynamic => Lighting::Retail,
    }
}

/// What a lighting draws, in a few plain words.
pub(super) fn lighting_words(l: Lighting) -> &'static str {
    match l {
        Lighting::Retail => "the game's own lighting, as it shipped",
        Lighting::Dynamic => "a live sun that follows the time of day, over the level's lightmaps",
    }
}

/// The line under the lighting choice: the mode shown, what it draws, and
/// the mode it is compared against.
pub(super) fn mode_line(shown: Lighting) -> String {
    let other = other_lighting(shown);
    format!(
        "{}: {}. Compared against {}: {}.",
        shown.label(),
        lighting_words(shown),
        other.label(),
        lighting_words(other),
    )
}

/// The head: the kit's header (the tool's name, the environment's file,
/// the write chip, Save, Revert and Reset to game; a failed save's band),
/// then the lighting as named segments with the line that says what the
/// one shown draws and what it is compared against.
fn head(ui: &Ui, app: &mut App, st: &mut LightUi) {
    super::light_env::header(ui, app, &mut st.failed);
    let shown = app.pairing.engine.lighting_shown();
    let names: Vec<&str> = Lighting::ALL.iter().map(|l| l.label()).collect();
    let mut at = Lighting::ALL.iter().position(|l| *l == shown).unwrap_or(usize::MAX);
    if theme::segmented(ui, "light-lighting", &names, &mut at)
        && let Some(l) = Lighting::ALL.get(at)
    {
        app.pairing.engine.choose_lighting(*l);
    }
    // The label sits on the segments' centre line, not their top.
    let ([_, top], h) = (ui.item_rect_min(), ui.item_rect_size()[1]);
    ui.same_line();
    let [x, _] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x, top + ((h - theme::CAPTION_SIZE) * 0.5).round()]);
    theme::caption_label(ui, "Lighting");
    controls::note(ui, &mode_line(app.pairing.engine.lighting_shown()), Some(theme::DIM));
}

/// What **Place water** does, and where the water is kept when the level
/// can take it (`target`: the package and the map, `App::water_target`).
fn water_about(target: Option<(&str, &str)>) -> String {
    let what = "Puts the water tool in hand: drag a rectangle on the ground in the World for a surface, then drag its height and pick its look. The game draws it at once";
    match target {
        Some((package, map)) => format!("{what}. Kept in {package}/{}.", level_packs::water_authored::file_for(map)),
        None => format!("{what}."),
    }
}

/// A section with no dial to draw: one quiet line.
fn nothing_listed(ui: &Ui) {
    controls::note(ui, "Nothing to tune here", None);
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
            dial_as(ui, app, d, &format!("quick-{}", d.name), &d.label, false);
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
    let name = channel(&rgb[0].label).map_or(rgb[0].label.as_str(), |(n, _)| n);
    let now = rgb.map(|d| d.value.unwrap_or(0.0) as f32);
    let (mut shown, scale) = swatch_scale(now);
    if controls::swatch(ui, &id, &mut shown, &format!("{name}: click to pick")) {
        for (d, c) in rgb.iter().zip(shown) {
            crate::app::environment_undo::set_dial(app, &d.name, Some(f64::from(c * scale)));
        }
    }
    ui.same_line();
    theme::caption_label(ui, name);
    if !quick && rgb.iter().any(|d| d.set) {
        ui.same_line();
        if controls::icon_tool(ui, &ToolItem::new(Mark::Font(theme::icon::UNDO), format!("{id}-reset"), "Back to the map's item's value")) {
            for d in rgb {
                crate::app::environment_undo::set_dial(app, &d.name, None);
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
            let unit = look::unit_of(&d.name);
            let bar = ValueBar { label, lo: *min as f32, hi: *max as f32, decimals: decimals(*min, *max), unit };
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
                    if crate::ui::controls::option_row(ui, name, *name == now) {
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
            "Back to the default"
        };
        if controls::icon_tool(ui, &ToolItem::new(Mark::Font(theme::icon::UNDO), format!("{id}-reset"), back)) {
            crate::app::environment_undo::set_dial(app, &d.name, None);
        }
    }
    if let Some(v) = set {
        crate::app::environment_undo::set_dial(app, &d.name, Some(v));
    }
}

/// What the last Write of a section's save did, shown under its Save.
#[derive(Clone, Debug, PartialEq)]
enum Wrote {
    /// Written: the package and file it went to (`package_file`), the
    /// map that reads it, and what the save covered (the sky light's set
    /// dials), so a later edit takes the line away.
    Saved { which: Saving, to: String, map: String, covered: serde_json::Value },
    /// Not written, and why.
    Failed { which: Saving, why: String },
}

impl Saving {
    /// What the save writes, as its lines name it.
    const fn noun(self) -> &'static str {
        match self {
            Saving::Clouds => "The clouds",
            Saving::World => "The world",
            Saving::SkyLight => "The sky light",
        }
    }
}

/// `path` as `<package>/<path in it>`, the package being the folder above
/// it that holds a manifest (`content/sky`'s `package.toml`); its file name
/// where none does.
fn package_file(path: &std::path::Path) -> String {
    let root = path.ancestors().skip(1).find(|d| d.join(content::package::MANIFEST_FILE).is_file());
    let named = root.and_then(|r| Some((r.file_name()?.to_string_lossy().into_owned(), path.strip_prefix(r).ok()?)));
    match named {
        Some((package, inner)) => format!("{package}/{}", inner.to_string_lossy().replace('\\', "/")),
        None => file_name(&path.to_string_lossy()).to_owned(),
    }
}

/// What a sky light save covers now: the dials set over its item.
fn sky_light_covered(app: &App) -> serde_json::Value {
    app.pairing.engine.cloud_layer.as_ref().map_or(serde_json::Value::Null, |l| l["sky_light"]["overrides"].clone())
}

/// Whether what `which` wrote still stands: nothing changed since.
fn still_saved(app: &mut App, which: Saving, covered: &serde_json::Value) -> bool {
    match which {
        Saving::Clouds => clouds::pending(app).is_err(),
        Saving::World => world_tag::pending(app).is_err(),
        Saving::SkyLight => sky_light_covered(app) == *covered,
    }
}

/// The plan of `which`'s save, for the review.
fn plan_of(app: &mut App, which: Saving) -> Option<Result<SavePlan, String>> {
    match which {
        Saving::Clouds => Some(clouds::plan_save(app)),
        Saving::World => Some(world_tag::plan_save(app)),
        Saving::SkyLight => {
            let e = &app.pairing.engine;
            e.cloud_layer.as_ref().map(|layer| look::plan_save_all(layer, e.sky_dir().as_deref()))
        }
    }
}

/// Opens the review of `which`'s save.
fn review(app: &mut App, st: &mut LightUi, which: Saving) {
    st.plan = plan_of(app, which).map(|p| (which, p));
    st.opening = true;
    st.wrote = None;
}

/// Under a section's Save, what its last Write did: **Saved to
/// <package>/<file>** while nothing has changed since (an edit takes the
/// line away, so a draft never reads as saved), or a Failed band with the
/// reason and **Review again**.
fn wrote_line(ui: &Ui, app: &mut App, st: &mut LightUi, which: Saving) {
    let again = match &st.wrote {
        Some(Wrote::Saved { which: w, to, map, covered }) if *w == which => {
            if still_saved(app, which, covered) {
                controls::note(ui, &format!("Saved to {to}. The next load of {map} reads it."), Some(theme::DIM));
            } else {
                st.wrote = None;
            }
            false
        }
        Some(Wrote::Failed { which: w, why }) if *w == which => {
            let title = format!("{} was not saved", which.noun());
            controls::view_state(ui, ViewState::Failed, &title, why, Some(("Review again", "light-save-again")))
        }
        _ => false,
    };
    if again {
        review(app, st, which);
    }
}

/// **Save clouds** or **Save world**: the review of the save into the
/// tag's source, off with its reason (nothing changed, no item); under
/// it what the last Write did.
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
        review(app, st, which);
    }
    wrote_line(ui, app, st, which);
}

/// **Save to scenario…** for the sky light as an icon, off with its
/// reason, beside the item it would write; under it what the last Write
/// did.
fn save_row(ui: &Ui, app: &mut App, st: &mut LightUi) {
    let off = look::save_off(&app.pairing.engine);
    let tip = "Save to scenario\u{2026} Writes the sky and atmosphere fields to this scenario's content/sky item; shows the change first";
    let save = ToolItem::new(Mark::Font(theme::icon::SAVE), "light-save", tip).off(off);
    if controls::icon_tool(ui, &save) {
        review(app, st, Saving::SkyLight);
    }
    if let Some(layer) = app.pairing.engine.cloud_layer.as_ref() {
        let map = layer["map"].as_str().unwrap_or("no map");
        let to = match (layer["source"].as_str(), layer["path"].as_str()) {
            (Some("package"), Some(p)) => format!("writes {map}'s content/sky/{}", file_name(p)),
            (Some("level"), Some(p)) => format!("writes over the level's {}", file_name(p)),
            _ => format!("adds {map} an item of its own in content/sky"),
        };
        ui.same_line();
        let line = format!("Save {to}");
        let room = ui.content_region_avail()[0].max(1.0);
        controls::note(ui, &controls::fit_text(ui, &line, room), None);
        ui.set_item_tooltip(&line);
    }
    wrote_line(ui, app, st, Saving::SkyLight);
}

/// The widest a file's path grows in the review before it is cut in the
/// middle (whole on hover).
const PATH_MAX: f32 = 460.0;

/// The save's review: each file and the fields it changes, Write and
/// Cancel. A Write's outcome is the section's [`wrote_line`].
fn save_dialog(ui: &Ui, app: &mut App, st: &mut LightUi) {
    if std::mem::take(&mut st.opening) {
        ui.open_popup(SAVE_TITLE);
    }
    let mut shown = true;
    let Some(_popup) = controls::auto_dialog(ui, SAVE_TITLE, Some(&mut shown)) else {
        if !shown {
            st.plan = None;
        }
        return;
    };
    let mut close = ui.is_key_pressed(Key::Escape);
    match &st.plan {
        None => close = true,
        Some((_, Err(why))) => {
            ui.text_wrapped(why);
            close |= controls::action(ui, "Close", "light-save-close");
        }
        Some((which, Ok(plan))) => {
            ui.text(format!("Map {}", plan.map));
            for f in &plan.files {
                let what = if f.before.is_none() { "new" } else { "changed" };
                let path = f.path.display().to_string();
                let room = (PATH_MAX - ui.calc_text_size(&format!("  ({what})"))[0]).max(80.0);
                controls::note(ui, &format!("{}  ({what})", theme::fit_middle(ui, &path, room)), None);
                ui.set_item_tooltip(&path);
            }
            if plan.new_item {
                ui.text_wrapped(format!(
                    "{} shares its item with other maps, or has none: it gets its own, added last to package.toml, and the other maps keep theirs.",
                    plan.map
                ));
            }
            ui.separator();
            if plan.changes.is_empty() {
                controls::note(ui, "The item already has these values", None);
            }
            for line in &plan.changes {
                ui.text(line);
            }
            ui.separator();
            close |= controls::ghost(ui, "Cancel", "light-save-cancel");
            ui.same_line();
            if controls::primary_action_off(ui, "Write", "light-save-write", None) && !close {
                let which = *which;
                let written = match which {
                    Saving::SkyLight => look::write(plan),
                    Saving::Clouds => sky_tags::write(plan).map(|()| clouds::wrote(app)),
                    Saving::World => sky_tags::write(plan).map(|()| world_tag::wrote(app)),
                };
                st.wrote = Some(match written {
                    Ok(()) => Wrote::Saved {
                        which,
                        to: package_file(&plan.file),
                        map: plan.map.clone(),
                        covered: if which == Saving::SkyLight { sky_light_covered(app) } else { serde_json::Value::Null },
                    },
                    Err(why) => Wrote::Failed { which, why },
                });
                close = true;
            }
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

    /// Bake is shown for a custom map only; the rest keep their order.
    #[test]
    fn bake_is_a_section_of_custom_maps_only() {
        assert_eq!(Tab::shown(true), Tab::ALL.to_vec());
        let kept = Tab::shown(false);
        assert!(!kept.contains(&Tab::Bake));
        assert_eq!(kept.len(), Tab::ALL.len() - 1);
        assert!(kept.contains(&Tab::default()), "the tool falls back to a section it shows");
    }

    /// The ids `env.tab` takes are the strip's, in its order, and each
    /// section says what it holds.
    #[test]
    fn the_strips_ids_are_env_tabs_ids() {
        let ids: Vec<&str> = Tab::ALL.iter().map(|t| t.id()).collect();
        assert_eq!(ids, crate::app::env_tab::IDS);
        for t in Tab::ALL {
            assert!(!t.about().is_empty() && t.about().len() <= 90, "{}", t.label());
        }
    }

    /// Each lighting is named on screen with what it draws and the one it
    /// is compared against, and the compare goes to that other one.
    #[test]
    fn each_lighting_names_what_it_is_compared_against() {
        for l in Lighting::ALL {
            let other = other_lighting(l);
            assert_ne!(other, l);
            assert_eq!(other_lighting(other), l);
            let line = mode_line(l);
            assert!(line.starts_with(&format!("{}: ", l.label())), "{line}");
            assert!(line.contains(&format!("Compared against {}: {}", other.label(), lighting_words(other))), "{line}");
        }
    }

    /// A Write names where it went as `<package>/<file in it>`, the package
    /// the folder above that holds a manifest; a file in none by its name.
    #[test]
    fn a_save_names_its_package_and_file() {
        let root = std::env::temp_dir().join(format!("c8-package-file-{}", std::process::id()));
        let sky = root.join("content").join("sky");
        std::fs::create_dir_all(sky.join("tags")).unwrap();
        std::fs::write(sky.join(content::package::MANIFEST_FILE), "").unwrap();
        assert_eq!(package_file(&sky.join("tags").join("ascension.clds.yaml")), "sky/tags/ascension.clds.yaml");
        assert_eq!(package_file(&sky.join("ascension.light.yaml")), "sky/ascension.light.yaml");
        assert_eq!(package_file(&root.join("loose.yaml")), "loose.yaml");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Place water says what it does, and where the water is kept once the
    /// level can take it.
    #[test]
    fn place_water_says_what_it_does_and_where_it_goes() {
        let open = water_about(Some(("my_mod", "ascension")));
        assert!(open.starts_with("Puts the water tool in hand"), "{open}");
        assert!(open.ends_with(&format!("Kept in my_mod/{}.", level_packs::water_authored::file_for("ascension"))), "{open}");
        let closed = water_about(None);
        assert!(closed.starts_with("Puts the water tool in hand") && !closed.contains("Kept in"), "{closed}");
    }

    /// Each save names what it writes in its outcome lines.
    #[test]
    fn each_save_names_what_it_writes() {
        let nouns = [Saving::Clouds, Saving::World, Saving::SkyLight].map(Saving::noun);
        assert!(nouns.iter().all(|n| n.starts_with("The ")));
        assert_ne!(nouns[0], nouns[1]);
        assert_ne!(nouns[1], nouns[2]);
    }
}
