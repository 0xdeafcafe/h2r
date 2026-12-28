//! Sky and air (docs/apps/studio/water-and-sky.md, "The Sky tool"): a sky to
//! start from, the day with the sun on it, and then each part of it. A level
//! with no sky of its own has the parts of the one it was made with in their
//! place. The air, the night and the eye are the renderer's, over either.

mod air;
pub(in crate::ui::screens) mod dials;
#[cfg(feature = "native")]
mod game;
pub(in crate::ui::screens) mod layers;
mod looks;
#[cfg(feature = "native")]
pub(in crate::ui::screens) mod own;
/// The world a level was made with is a tag of the game's own, which the
/// browser does not show.
#[cfg(not(feature = "native"))]
mod own {
    #[derive(Default)]
    pub(super) struct Own;

    impl Own {
        pub(super) fn settle(&mut self, _held: bool) {}
    }
}
pub(in crate::ui::screens) mod skies;
pub(in crate::ui::screens) mod volume;

use dear_imgui_rs::Ui;
use key_curves::{Curve, Ease, Key, Keyed};
use sky_edit::{Backdrop, Day, Gradient, Kind, Op, Path, Picture, Sky as Doc};
use timeline::host_clock::Instant;

use super::day::{Day as Rows, TALL, Whose};
use super::hand::Hand;
use super::{fog, land, mode, properties::shown};
use crate::app::App;
use crate::app::environment::level_sky::Built;
use crate::app::environment::{self as env, CycleKind, PERIOD_MAX};
use crate::app::level_tab::LevelTab;
use crate::app::sky_list::{Item, Press, SkyAction, Turns};
use crate::app::world_tool::WorldTool;
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::colour::{Along, Gradient as ColourStrip, Kept};
use crate::ui::kit::day::DayLine;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Pad, column};
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::{Cx, Pane, Place, Status};
pub(super) use dials::Dials;

const SCRIPTED: &str = "The level's script moves its sun";
/// What the older list has that the browser cannot.
#[cfg(not(feature = "native"))]
const NOT_HERE: &str = "Not in the browser: the sun and the planet a level was made with, its air and its night";
/// The pane under the picture, which the Skybox has too.
const DAY: &str = "sky-day";
/// How many places of the day its line has.
const PLACES: usize = 96;

pub(in crate::ui::screens) fn number(ui: &Ui, id: &str, tip: Tip<'_>, usual: f32, value: &mut f32, ends: [f32; 2], step: f32, unit: &'static str) -> bool {
    let decimals = if step < 0.1 { 2 } else { usize::from(step < 1.0) };
    land::number(ui, id, tip, usual, value, |n| n.ends(ends).step(step, decimals).unit(unit))
}

/// Whose a change is too, when other levels read the same.
fn shared(cx: &Cx<'_, '_>, others: Option<&str>) {
    if let Some(others) = others {
        land::say(cx.ui, Level::Warning, &format!("{others} has this too: a change is there as well"));
    }
}

/// The hour the sky stands at now.
pub(in crate::ui::screens) fn hour(app: &App) -> f32 {
    app.pairing.environment.hour_now(Instant::now()).rem_euclid(24.0)
}

/// Why the day cannot be changed here.
pub(in crate::ui::screens) fn held(app: &App) -> Option<&'static str> {
    (app.level_sky().is_none() && app.pairing.environment.draft.kind == CycleKind::Scripted).then_some(SCRIPTED)
}

/// A name of a list, as a line begins.
fn titled(name: &str) -> String {
    let mut words = name.to_owned();
    if let Some(first) = words.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    words
}

/// The bands of the pane, by their place in [`Sky::open`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Looks,
    Skies,
    Day,
    Sun,
    Behind,
    Layers,
    Fog,
    Weather,
    Wind,
    Light,
    /// The ring, the planet and the moon of a level with no sky of its own,
    /// then its clouds and what it stands on.
    Bodies,
    Clouds,
    World,
    /// The renderer's own, over any sky.
    Air,
    Night,
    Eye,
    Settings,
}

const PARTS: usize = Part::Settings as usize + 1;

impl Part {
    /// The band that has section `id` of `app::env_tab`, on a level with a
    /// sky of its own (`own`) or with none.
    fn of(id: &str, own: bool) -> Part {
        match (id, own) {
            ("sun", _) => Part::Sun,
            ("clouds", true) => Part::Layers,
            ("clouds", false) => Part::Clouds,
            ("fog", true) => Part::Fog,
            ("fog", false) => Part::Fog,
            ("world", true) => Part::Day,
            ("world", false) => Part::World,
            _ => Part::Skies,
        }
    }
}

pub(in crate::ui::screens) struct Sky {
    /// It is a tab of the Skybox screen, which has the list, the day and the
    /// ways to the fog and the clouds elsewhere.
    beside: bool,
    open: [bool; PARTS],
    looks: looks::Looks,
    skies: skies::Skies,
    list: layers::List,
    /// The sun was the one picked in the last frame.
    on_sun: bool,
    /// The cloud sheet in the Sun pane. The sun stays picked while editing it.
    cloud_sheet: Option<String>,
    /// Why the last change was not made.
    refused: Option<String>,
    /// The band that was asked for: it opens, and comes into view.
    want: Option<Part>,
    /// Something of the window was held down in the last frame.
    held: bool,
    own: own::Own,
    volume: volume::Volume,
    day_rows: Rows,
    keyframes: bool,
    sun_angles: Option<[f32; 2]>,
    #[cfg(feature = "native")]
    air: game::Air,
}

impl Default for Sky {
    fn default() -> Self {
        let mut open = [true; PARTS];
        for part in [
            Part::Looks,
            Part::Weather,
            Part::Wind,
            Part::Light,
            Part::Bodies,
            Part::World,
            Part::Air,
            Part::Night,
            Part::Eye,
            Part::Settings,
        ] {
            open[part as usize] = false;
        }
        Self {
            beside: false,
            open,
            looks: Default::default(),
            skies: Default::default(),
            list: Default::default(),
            on_sun: false,
            cloud_sheet: None,
            refused: None,
            want: None,
            held: false,
            own: Default::default(),
            volume: Default::default(),
            day_rows: Rows::sky(),
            keyframes: false,
            sun_angles: None,
            #[cfg(feature = "native")]
            air: Default::default(),
        }
    }
}

impl Sky {
    /// The same for the Skybox screen: what that has places of its own for is
    /// left out.
    pub(in crate::ui::screens) fn beside_the_list() -> Self {
        let mut sky = Self { beside: true, ..Self::default() };
        sky.open[Part::Looks as usize] = true;
        sky.open[Part::Fog as usize] = false;
        sky
    }

    fn band(&mut self, ui: &Ui, part: Part, id: &str, words: &str, note: &str) -> bool {
        self.band_with(ui, part, id, words, note, 0.0, || {})
    }

    fn band_with(&mut self, ui: &Ui, part: Part, id: &str, words: &str, note: &str, tools_w: f32, tools: impl FnOnce()) -> bool {
        let open = &mut self.open[part as usize];
        if self.want.take_if(|want| *want == part).is_some() {
            *open = true;
            ui.set_scroll_here_y(0.0);
        }
        if part != Part::Skies || self.beside {
            form::band_with(ui, id, words, note, open, tools_w, tools);
            return *open;
        }
        let mut settings = self.open[Part::Settings as usize];
        let more = Tool::new("#sky-more-presets", Icon::Down, "More skies", "Shows the rest of the sky presets");
        let details = Tool::new("#sky-settings", Icon::Settings, "More sky settings", "Shows keyframes and sky details below");
        super::swatch::preset_band(ui, id, words, note, &mut self.open[part as usize], (Some(more), &mut self.skies.more_open), (details, &mut settings));
        self.open[Part::Settings as usize] = settings;
        self.open[part as usize]
    }

    fn told(&mut self, done: Result<(), String>) {
        self.refused = done.err();
    }

    /// What a band answers each frame, changed or not: a refusal stands until
    /// the next press.
    fn heard(&mut self, done: Result<(), String>) {
        if done.is_err() {
            self.told(done);
        }
    }

    fn edit(&mut self, cx: &mut Cx<'_, '_>, ops: &[Op]) {
        if !ops.is_empty() {
            let done = cx.app.level_sky_edit_all(ops);
            self.told(done);
        }
    }

    pub(in crate::ui::screens) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !self.beside && !cx.app.session.is_open() {
            let act = ("Open a level", "Choose a level to change its sky", mode::levels_key());
            if feedback::empty_keyed(ui, "sky-no-level", Icon::Sky, "No level is open", "", Some(act), cx.room) {
                mode::to_levels(cx);
            }
            return;
        }
        // What is set over the level is read from its file the first time.
        let _ = env::ensure(cx.app);
        let held = ui.is_any_item_active();
        if held && !self.held {
            self.refused = None;
        }
        self.held = held;
        self.own.settle(held);
        let has = cx.app.level_sky().is_some();
        if let Some(id) = cx.app.env_tab.take(LevelTab::Environment) {
            self.want = Some(Part::of(id, has));
        }
        // What is picked in the picture opens the band that has its numbers.
        if !self.beside && std::mem::take(&mut cx.app.sky_list.show) {
            self.want = Some(Part::of("clouds", has));
        }
        let on_sun = cx.app.pairing.environment.picked == Some(env::SkyPick::Sun);
        if on_sun && !std::mem::replace(&mut self.on_sun, on_sun) {
            self.want = Some(Part::Sun);
        }
        self.on_sun = on_sun;
        if let Some(why) = cx.app.level_sky_problem().map(str::to_owned) {
            land::say(ui, Level::Error, &why);
        }
        if let Some(why) = &self.refused {
            land::say(ui, Level::Warning, why);
        }
        for missing in cx.app.level_sky_missing().to_vec() {
            land::say(ui, Level::Warning, &missing);
        }
        let sky = cx.app.level_sky().cloned();
        let now = hour(cx.app);
        let runs = cx.app.pairing.environment.playing();
        let dials = sky.as_ref().map(|sky| Dials::new(sky, now, runs));
        if self.beside {
            self.settings(cx, dials.as_ref());
        } else {
            let note = if self.open[Part::Skies as usize] {
                sky.as_ref().map(|_| self.skies.count().to_string())
            } else {
                sky.as_ref().and_then(|sky| self.skies.named(sky))
            };
            if self.band(ui, Part::Skies, "sky-skies", "Sky", note.as_deref().unwrap_or("")) {
                self.skies(cx, sky.as_ref());
                self.sky_tag(cx);
            }
            if self.band(ui, Part::Day, "sky-day", "Day", "") {
                self.day(cx, dials.as_ref(), now, runs);
            }
            if let Some(dials) = &dials {
                self.parts(cx, dials);
            }
            if self.band(ui, Part::Clouds, "sky-clouds", "Clouds", "") {
                self.clouds(cx, dials.as_ref());
            }
            self.fog(cx, dials.as_ref());
            #[cfg(feature = "native")]
            if dials.is_none() && self.band(ui, Part::Night, "sky-night", "Night", "") {
                let done = game::the_night(cx);
                self.heard(done);
            }
            self.weather(cx, dials.as_ref());
            if let Some(dials) = &dials {
                self.wind(cx, dials);
            }
            if self.want.is_some() {
                self.open[Part::Settings as usize] = true;
            }
            if self.open[Part::Settings as usize] {
                self.settings(cx, dials.as_ref());
            }
        }
        self.keep(cx);
    }

    fn sky_tag(&self, cx: &Cx<'_, '_>) {
        let tags = cx.app.pairing.environment.own.sky_tags();
        match tags {
            [] => {}
            [tag] => {
                let name = crate::app::tag_api::path_leaf(tag).unwrap_or(tag);
                shown(cx.ui, "sky-source-tag", Tip::new("Tag", "The sky tag of this level").note(tag), name);
            }
            _ => shown(cx.ui, "sky-source-tag", Tip::new("Tag", "The level has several sky tags"), "Several skies"),
        }
    }

    pub(in crate::ui::screens) fn draw_skybox_air(&mut self, cx: &mut Cx<'_, '_>, dials: &Dials<'_>) {
        if let Some(why) = &self.refused {
            land::say(cx.ui, Level::Warning, why);
        }
        let sheets: Vec<_> = dials.sky.layers.iter().rev().filter(|layer| matches!(layer.kind, Kind::Clouds(_))).collect();
        let count = sheets.len();
        if count > 0 {
            let note = if count == 1 { "1 layer".to_owned() } else { format!("{count} layers") };
            if self.band(cx.ui, Part::Clouds, "sky-clouds", "Clouds", &note) {
                let names: Vec<_> = sheets.iter().map(|layer| crate::app::pools::words(&layer.id)).collect();
                let words: Vec<_> = names.iter().map(String::as_str).collect();
                let mut at = sheets.iter().position(|layer| Some(layer.id.as_str()) == self.cloud_sheet.as_deref()).unwrap_or(0);
                let tip = Tip::new("Layer", "Choose the sheet whose speed and cover to change");
                if let Some(n) = land::one_of(cx.ui, "sky-cloud-sheet", tip, &words, at) {
                    self.cloud_sheet = Some(sheets[n].id.clone());
                    at = n;
                }
                let id = &sheets[at].id;
                let wind = dials.show_named(cx, "wind", &[("towards", "Drifts towards")]);
                let op = dials.show_named(cx, id, &[("drift", "Speed"), ("cover", ""), ("height", "")]);
                self.edit(cx, op.or(wind).as_slice());
                let ui = cx.ui;
                land::acts(ui, |w| {
                    let does = "Pick this layer and show all its settings on the right";
                    if Button::new("sky-cloud-edit", "Edit clouds…", does).width(w).show(ui) {
                        cx.app.sky_press(&Item::Layer(id.clone()), Press::One);
                        cx.show_pane("picked");
                    }
                });
            }
        }
        self.fog(cx, Some(dials));
    }

    /// The fog of a level of the disc is edited in the Fog tool.
    fn fog(&mut self, cx: &mut Cx<'_, '_>, dials: Option<&Dials<'_>>) {
        let ui = cx.ui;
        let own = dials.filter(|_| cx.app.fog_in_sky());
        let note = match own {
            Some(dials) if self.beside => match dials.sky.fog.len() {
                1 => "1 layer".to_owned(),
                n => format!("{n} layers"),
            },
            Some(_) => String::new(),
            None => fog::sight_words(cx.app),
        };
        if !self.band(ui, Part::Fog, "sky-fog", "Fog", &note) {
            return;
        }
        if let Some(dials) = own {
            if let Some(fog) = cx.app.sky_fog() {
                let op = dials.show(cx, &fog.id, &["starts", "thickest", "colour"]);
                self.edit(cx, op.as_slice());
            }
            if let Some(op) = fog::several(cx, dials.sky, "sky-fog") {
                self.edit(cx, &[op]);
            }
        }
        let mut go = false;
        let does = "Edits fog and mist in the level";
        land::acts(ui, |w| go = Button::new("sky-fog-open", "Open the Fog tool", does).width(w).show(ui));
        if go && let Err(why) = cx.app.take_world_tool(WorldTool::Fog) {
            self.told(Err(why));
        }
    }

    fn clouds(&mut self, cx: &mut Cx<'_, '_>, dials: Option<&Dials<'_>>) {
        if let Some(dials) = dials
            && let Some(id) = cloud_layer(dials.sky, cx.app.sky_picked().lead())
        {
            let asked = dials.show(cx, id, &["cover", "height", "drift"]);
            self.edit(cx, asked.as_slice());
        } else if crate::app::clouds::in_its_sky(cx.app) {
            let ui = cx.ui;
            land::acts(ui, |w| {
                let does = "Opens the sky layers list where clouds can be added";
                if Button::new("sky-cloud-add", "Edit sky layers", does).width(w).show(ui) {
                    self.want = Some(Part::Layers);
                }
            });
        } else {
            let done = self.volume.draw_compact(cx);
            self.heard(done);
        }
    }

    fn weather(&mut self, cx: &mut Cx<'_, '_>, dials: Option<&Dials<'_>>) {
        let note = if dials.is_none() { "none" } else { "" };
        let title = if dials.is_some() { "Weather" } else { "Lightning and weather" };
        if self.band(cx.ui, Part::Weather, "sky-weather", title, note) {
            if let Some(dials) = dials {
                let asked = air::weather(cx, dials);
                self.edit(cx, &asked);
                air::not_drawn(cx, dials.sky, &[("rain", "rain"), ("snow", "snow"), ("lightning", "lightning")]);
            } else {
                land::say(cx.ui, Level::Info, "Choose a sky above to add weather.");
            }
        }
    }

    fn settings(&mut self, cx: &mut Cx<'_, '_>, dials: Option<&Dials<'_>>) {
        let ui = cx.ui;
        if self.beside {
            if self.band(ui, Part::Skies, "sky-skies", "Skies", "") {
                self.skies(cx, dials.map(|d| d.sky));
            }
        } else {
            self.sky_actions(cx, dials.map(|d| d.sky));
            let mut timeline = false;
            let does = "Shows every track and key over the day";
            land::acts(ui, |w| timeline = Button::new("sky-keyframes", "Show day keyframes", does).width(w).show(ui));
            if timeline {
                self.keyframes = true;
                cx.show_pane(DAY);
            }
            let off = held(cx.app);
            let on = env::PRESETS.iter().position(|(_, time)| *time == hour(cx.app)).unwrap_or(usize::MAX);
            let names = env::PRESETS.map(|(name, _)| name);
            let tips = ["Sets the hour of the day"];
            if let Some(n) = tabs::segmented_all(ui, &names, &tips, &[off; env::PRESETS.len()], "sky-time", on) {
                let done = env::set_hour(cx.app, env::PRESETS[n].1).map(drop);
                self.told(done);
            }
        }
        if self.band(ui, Part::Looks, "sky-looks", "Ready-made looks", "") {
            let done = self.looks.draw(cx);
            self.heard(done);
        }
        match dials {
            Some(dials) => {
                if self.beside {
                    self.parts(cx, dials);
                    self.weather(cx, Some(dials));
                    self.wind(cx, dials);
                }
                if self.band(ui, Part::Light, "sky-light", "Its light", "") {
                    self.light(cx, dials);
                }
            }
            #[cfg(feature = "native")]
            None => self.made_with(cx),
            #[cfg(not(feature = "native"))]
            None => land::say(ui, Level::Info, NOT_HERE),
        }
        #[cfg(feature = "native")]
        self.any_sky(cx, self.beside || dials.is_some());
    }

    /// The parts of the sky a level was made with, while it has none of its
    /// own.
    #[cfg(feature = "native")]
    fn made_with(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if self.band(ui, Part::Sun, "sky-sun", "Sun", own::sun_note(cx.app)) {
            let done = own::sun_rows(cx, self.beside || !self.open[Part::Day as usize]);
            self.heard(done);
        }
        if self.band(ui, Part::Bodies, "sky-far", "Ring, planet and moon", "") {
            let done = own::bodies(cx);
            self.heard(done);
        }
        if self.band(ui, Part::World, "sky-world", "What it stands on", "") {
            let done = self.own.world(cx);
            self.heard(done);
        }
    }

    /// What the renderer adds to any sky.
    #[cfg(feature = "native")]
    fn any_sky(&mut self, cx: &mut Cx<'_, '_>, night: bool) {
        let ui = cx.ui;
        if self.band(ui, Part::Air, "sky-air", "The air", "") {
            let done = self.air.draw(cx);
            self.heard(done);
        }
        if night && self.band(ui, Part::Night, "sky-night", "Night", "") {
            let done = game::the_night(cx);
            self.heard(done);
        }
        if self.band(ui, Part::Eye, "sky-eye", "Getting used to the light", "") {
            let done = game::the_eye(cx);
            self.heard(done);
        }
    }

    /// Under it all: what is not saved, and the way back to the light the
    /// game has.
    fn keep(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if let Some(said) = cx.app.pairing.environment.said.clone() {
            land::say(ui, Level::Info, &said);
        }
        if let Some(note) = cx.app.pairing.engine.note.clone() {
            land::say(ui, Level::Warning, &note);
        }
        if cx.app.pairing.environment.any_unsaved() {
            land::say(ui, Level::Info, "The day and the light of this level are not saved");
            let (mut save, mut back) = (false, false);
            land::action_row(ui, |w, buttons| {
                let half = land::half(w);
                save = buttons
                    .show(Button::new("sky-save", "Save", "Keeps the day, the night, the clouds and the rest for this level").tone(Tone::Primary).width(half));
                back = buttons.show(Button::new("sky-revert", "Put back", "All of it as it was last saved").width(half));
            });
            if save {
                let done = env::save_all(cx.app).map(|files| cx.app.info(format!("Saved {}", files.join(", "))));
                self.told(done);
            }
            if back {
                let done = env::revert_all(cx.app);
                self.told(done);
            }
        }
        if env::overridden(cx.app) {
            let does = "Every number of the day, the night, the air and the lighting that was changed goes back. What is saved stays saved";
            let mut reset = false;
            land::acts(ui, |w| reset = Button::new("sky-to-game", "As the game has it", does).width(w).show(ui));
            if reset {
                env::reset_to_game(cx.app);
            }
        }
    }

    fn skies(&mut self, cx: &mut Cx<'_, '_>, sky: Option<&Doc>) {
        let choice = if self.beside { self.skies.draw(cx, sky) } else { self.skies.draw_compact(cx, sky) };
        if let Some(name) = choice {
            let done = cx.app.level_sky_start(Some(name));
            self.told(done);
            cx.app.fog.picked = None;
            cx.app.sky_pick(Vec::new());
        }
        if self.beside {
            self.sky_actions(cx, sky);
        }
    }

    fn sky_actions(&mut self, cx: &mut Cx<'_, '_>, sky: Option<&Doc>) {
        let ui = cx.ui;
        land::acts(ui, |w| {
            let does = "The sky the level was made with, each part of it a piece to move, hide, tint or take out";
            if Button::new("sky-take-apart", "Take the level's own apart", does).width(w).show(ui) {
                let done = cx.app.sky_act(&SkyAction::Take { map: None, path: None });
                self.told(done);
            }
        });
        if cx.app.sky_waits() {
            land::say(ui, Level::Info, "The sky is being read from your disc");
        }
        land::acts(ui, |w| {
            let does = "The whole sky on a screen of its own, from the level and from outside, with all of its day";
            if Button::new("sky-skybox", "Open the Skybox", does).width(w).show(ui) {
                let done = cx.app.sky_act(&SkyAction::Open);
                self.told(done);
            }
        });
        if sky.is_none() {
            return;
        }
        match cx.app.level_sky_built() {
            Built::Never => land::say(ui, Level::Info, "Studio's picture shows it. The game keeps the sky this level was made with"),
            Built::Given => land::say(ui, Level::Info, "The game has it the next time it loads this level"),
            Built::No => land::say(ui, Level::Info, "Studio's picture shows it. Build the map to see it in the game"),
            Built::Drawing => land::say(ui, Level::Info, "It is being drawn for the game"),
            Built::Yes => {}
        }
        for note in cx.app.level_sky_notes().to_vec() {
            land::say(ui, Level::Warning, &note);
        }
        land::acts(ui, |w| {
            let does = "The level has the sky and the light it was built with again";
            if Button::new("sky-drop", "Take the sky away", does).width(w).show(ui) {
                let done = cx.app.level_sky_drop();
                self.told(done);
            }
        });
    }

    /// The day with the sun on it, its clock, and the way the sun goes.
    fn day(&mut self, cx: &mut Cx<'_, '_>, dials: Option<&Dials<'_>>, now: f32, runs: bool) {
        let day = dials.map(|d| d.sky.day);
        let keys = dials.map_or_else(Vec::new, Dials::keys);
        let ui = cx.ui;
        let off = held(cx.app);
        let mut heights = match day {
            Some(day) => day.heights(PLACES),
            None => env::path().iter().take(24).map(|(_, pose)| pose.pitch).collect(),
        };
        heights.extend(heights.first().copied());
        let tip = Tip::new("Day", "How high the sun is at each hour. Drag to set the hour").key(Bound::Own("Left Right"));
        let to = column(ui, |body| body.inset(Pad::sides(space::EDGE, 0.0), |line| {
            line.put(|width| DayLine { id: "sky-day-line", tip, width, heights: &heights, hour: now, marks: &keys, off }.show(ui))
        }));
        if let Some(to) = to {
            if ui.is_mouse_clicked(dear_imgui_rs::MouseButton::Left)
                || [dear_imgui_rs::Key::LeftArrow, dear_imgui_rs::Key::RightArrow]
                    .into_iter().any(|key| ui.is_key_pressed_with_repeat(key, false))
            {
                cx.app.pairing.environment.history.begin_gesture();
            }
            let done = env::set_hour(cx.app, to).map(drop);
            self.told(done);
        }
        let authored = env::own_sky(cx.app);
        self.clock(cx, authored, runs);
        let time = env::clock(hour(cx.app));
        let tip = Tip::new("Hour", "Drag the day above to change the hour");
        shown(ui, "sky-hour", tip, &time);
        #[cfg(feature = "native")]
        if dials.is_none() {
            self.heard(own::strength(cx));
        }
        if runs && off.is_none() {
            let mut minutes = cx.app.pairing.environment.draft.period_minutes;
            let speeds = env::speeds(cx.app);
            let labels = speeds.map(|(label, _)| label);
            let on = speeds.iter().position(|&(_, value)| (minutes - value).abs() < 0.001).unwrap_or(usize::MAX);
            let tip = Tip::new("Speed presets", "Sets how many minutes a day takes");
            if let Some(n) = land::one_of(ui, "sky-speed-preset", tip, &labels, on) {
                minutes = speeds[n].1;
                self.told(env::set_speed(cx.app, minutes).map(drop));
            }
            let tip = Tip::new("A day takes", "From one midnight to the next, while one plays");
            if number(ui, "sky-minutes", tip, 24.0, &mut minutes, [0.5, PERIOD_MAX], 0.25, "minutes") {
                let done = env::set_speed(cx.app, minutes).map(drop);
                self.told(done);
            }
        }
        if !authored && cx.app.pairing.environment.draft.sun.is_some() {
            land::acts(ui, |width| {
                if Button::new("sky-reset-sun", "Reset sun", "Puts the sun back on the day's path").width(width).off(off).show(ui) {
                    self.told(env::reset_sun(cx.app).map(drop));
                }
            });
        }
    }

    fn clock(&mut self, cx: &mut Cx<'_, '_>, authored: bool, runs: bool) {
        let ui = cx.ui;
        let kinds = [CycleKind::Static, CycleKind::Cycle, CycleKind::Scripted];
        let labels = ["Stands still", "Runs", "Is a script's"];
        let tip = Tip::new("Clock", "Whether it is always this hour, or the day goes on from it while one plays");
        let on = if authored { usize::from(runs) } else { kinds.iter().position(|&kind| kind == cx.app.pairing.environment.draft.kind).unwrap_or(0) };
        let labels = if authored { &labels[..2] } else { &labels[..] };
        if let Some(n) = land::choice(ui, "sky-clock", tip, labels, on).filter(|n| *n != on) {
            let done = env::set_kind(cx.app, kinds[n]).map(drop);
            self.told(done);
        }
    }

    /// What a sky of the level's own has beside its day.
    fn parts(&mut self, cx: &mut Cx<'_, '_>, dials: &Dials<'_>) {
        let ui = cx.ui;
        let sky = dials.sky;
        let mut day = sky.day;
        let mut path_changed = false;
        if self.band_with(ui, Part::Sun, "sky-sun", "Sun", "", size::TOOL, || {
            form::Settings::popup(ui, "sky-sun-path", || path_changed = path(ui, &mut day.path));
        }) {
            let asked = dials.show_named(cx, "sun", &[("strength", "Strength"), ("colour", "Colour"), ("size", ""), ("glow", ""), ("redden", "")]);
            self.edit(cx, asked.as_slice());
        }
        if path_changed {
            self.edit(cx, &[Op::Day { day }]);
        }
        let kind = match sky.backdrop {
            Backdrop::Gradient(_) => "colours",
            Backdrop::Picture(_) => "a picture",
            Backdrop::Plain(_) => "one colour",
        };
        let mut asked = None;
        let gradient = match &sky.backdrop { Backdrop::Gradient(g) => Some(g), _ => None };
        let mut ground = sky.horizon;
        if self.band_with(ui, Part::Behind, "sky-behind", "Behind it all", kind, size::TOOL, || {
            form::Settings::popup(ui, "sky-backdrop-details", || {
                land::tick(
                    ui, "sky-horizon", "Horizon", "There is ground all round",
                    "The sun, the stars and the clouds stop at it. Off for a map in space", &mut ground,
                );
                if let Some(g) = gradient {
                    let stops = (1..=g.stops.len()).flat_map(|n| [format!("stop{n}"), format!("stop{n}_up")]);
                    let names: Vec<_> = ["top", "horizon", "below", "darkens"].map(str::to_owned).into_iter().chain(stops).collect();
                    let fields: Vec<_> = names.iter().map(String::as_str).collect();
                    asked = dials.show(cx, "sky", &fields);
                }
            });
        }) {
            self.behind(cx, dials);
        }
        if ground != sky.horizon {
            self.edit(cx, &[Op::Horizon { on: ground }]);
        }
        self.edit(cx, asked.as_slice());
        if !self.beside {
            let count = cx.app.sky_items().len().to_string();
            let mut add = Vec::new();
            if self.band_with(ui, Part::Layers, "sky-layers", "In the sky", &count, size::TOOL, || {
                form::Settings::popup(ui, "sky-layer-settings", || layers::add(cx, sky, &mut add));
            }) {
                let (asked, done) = self.list.draw(cx, dials, &mut self.volume);
                self.edit(cx, &asked);
                self.heard(done);
            }
            self.edit(cx, &add);
        }
    }

    fn wind(&mut self, cx: &mut Cx<'_, '_>, dials: &Dials<'_>) {
        let ui = cx.ui;
        if self.band(ui, Part::Wind, "sky-wind", "Wind", "") {
            let asked = dials.show(cx, "wind", &[]);
            self.edit(cx, asked.as_slice());
            air::not_drawn(cx, dials.sky, &[("wind", "the wind")]);
        }
    }

    /// The colours or the picture behind everything.
    fn behind(&mut self, cx: &mut Cx<'_, '_>, dials: &Dials<'_>) {
        let ui = cx.ui;
        let sky = dials.sky;
        let picture = if let Backdrop::Picture(picture) = &sky.backdrop { Some(picture) } else { None };
        let tip = Tip::new("Is", "Colours from overhead down, one picture all round, or one colour");
        let ways = ["Colours", "A picture", "One colour"];
        let way = match sky.backdrop {
            Backdrop::Gradient(_) => 0,
            Backdrop::Picture(_) => 1,
            Backdrop::Plain(_) => 2,
        };
        let mut press = false;
        match land::choice(ui, "sky-backdrop", tip, &ways, way) {
            Some(0) if way != 0 => self.edit(cx, &[Op::Backdrop { backdrop: Backdrop::Gradient(Gradient::default()) }]),
            Some(1) if picture.is_none() => press = true,
            Some(2) if way != 2 => self.edit(cx, &[Op::Backdrop { backdrop: Backdrop::Plain([0.0; 3].into()) }]),
            _ => {}
        }
        if let Some(picture) = picture {
            let tip = Tip::new("Picture", "Twice as wide as it is high: once round, and from straight up to straight down");
            land::property(ui, "sky-picture", tip, None, |w| {
                press = Button::new("sky-picture", &picture.name, "Picks another").width(w).beside_field().show(ui)
            });
            let mut painted = picture.has_sun;
            if land::tick(ui, "sky-has-sun", "Sun", "Is on the picture", "The sun is painted on it, so none is drawn over it", &mut painted) {
                self.edit(cx, &[Op::Backdrop { backdrop: Backdrop::Picture(Picture { has_sun: painted, ..picture.clone() }) }]);
            }
        }
        self.pick_backdrop(cx, press, picture);
        let asked = match &sky.backdrop {
            Backdrop::Gradient(g) => {
                if let Some(ops) = backdrop_colours(cx, dials, g) {
                    self.edit(cx, &ops);
                    dials.show(cx, "sky", &["strength"])
                } else {
                    dials.show(cx, "sky", &[])
                }
            }
            _ => dials.show(cx, "sky", &[]),
        };
        self.edit(cx, asked.as_slice());
        let mut turn = sky.turn;
        let tip = Tip::new("Turned", "Turns all of the sky but the sun: the picture, stars, the ring, hills and planets");
        if number(ui, "sky-turn", tip, 0.0, &mut turn, [-180.0, 180.0], 0.5, "\u{b0}") {
            self.edit(cx, &[Op::Turn { degrees: turn }]);
        }
    }

    fn pick_backdrop(&mut self, cx: &mut Cx<'_, '_>, press: bool, was: Option<&Picture>) {
        let Some(added) = picked_picture(cx, "sky-picture", press) else { return };
        match added {
            Ok(name) => {
                let picture = was.map_or_else(|| Picture::new(name.clone()), |was| Picture { name: name.clone(), ..was.clone() });
                self.edit(cx, &[Op::Backdrop { backdrop: Backdrop::Picture(picture) }]);
            }
            Err(why) => self.refused = Some(why),
        }
    }

    /// The light the sky gives the map, which is built into it.
    fn light(&mut self, cx: &mut Cx<'_, '_>, dials: &Dials<'_>) {
        let ui = cx.ui;
        let mut asked: Vec<Op> = dials.show(cx, "light", &["strength", "moon"]).into_iter().collect();
        let mut next = dials.sky.light.clone();
        let mut changed = false;
        let now = cx.app.level_sky_now(Some(dials.hour)).map(|now| now.light());
        let from = |of: fn(&sky_edit::Light) -> [f32; 3]| now.as_ref().map_or([0.2; 3], of);
        let moonlight = from(|l| l.moon.map_or([0.62, 0.78, 1.0], |m| m.colour.map(|v| v / m.colour.into_iter().fold(1e-6, f32::max))));
        let sides = [
            ("sky-light-above", "From above", "The light from straight up", "above", from(|l| l.above), &mut next.above),
            ("sky-light-below", "From below", "The light the ground gives back", "below", from(|l| l.below), &mut next.below),
            ("sky-light-moon", "Moonlight is", "The colour it has on the ground", "moon_colour", moonlight, &mut next.moon_colour),
        ];
        for (id, name, does, field, colour, side) in sides {
            let picked = land::choice(ui, id, Tip::new(name, does), &["As the sky has it", "Its own"], usize::from(side.is_some()));
            if side.is_some() {
                asked.extend(dials.show(cx, "light", &[field]));
            }
            if let Some(n) = picked {
                *side = (n == 1).then(|| colour.into());
                changed = true;
            }
        }
        let made_here = cx.app.pairing.environment.own.made_here();
        if !made_here {
            let does = "The level is lit as it was made to be, whatever this sky has in it";
            changed |= land::tick(ui, "sky-keeps-level", "The level", "Keeps its own light", does, &mut next.keeps_level);
        }
        let keeps = !made_here && next.keeps_level;
        if changed {
            asked.push(Op::Light { light: next });
        }
        self.edit(cx, &asked);
        let said = match (made_here, keeps) {
            (true, _) => "The ground and the things on it take this light when the map is built",
            (false, false) => "In the game the level takes this light. Its shadows stay where they were baked",
            (false, true) => "In the game the level keeps the light it was made with",
        };
        land::say(ui, Level::Info, said);
    }
}

/// Reads the real sky gradient into the colour picker. Each handle is a
/// colour dial at this hour. Heights and the colours' keys stay editable
/// in the backdrop band and the Skybox's upright strip.
fn backdrop_colours(cx: &Cx<'_, '_>, dials: &Dials<'_>, gradient: &Gradient) -> Option<Vec<Op>> {
    let up = |height: f32| f64::from(1.0 - height / 90.0) * 100.0;
    let mut stops = vec![("sky.top".to_owned(), 0.0, &gradient.top), ("sky.horizon".to_owned(), 100.0, &gradient.horizon)];
    for (n, stop) in gradient.stops.iter().enumerate() {
        let height = sky_edit::day::at(&stop.up, dials.hour).clamp(sky_edit::gradient::STOP_UP[0], sky_edit::gradient::STOP_UP[1]);
        stops.push((format!("sky.stop{}", n + 1), up(height), &stop.colour));
    }
    let colour_at = |colour: &sky_edit::Colour| sky_edit::day::at(colour, dials.hour);
    let keys = stops.iter().map(|(_, at, colour)| Key::eased(*at, colour_at(colour), Ease::Smooth)).collect();
    let mut strip = Keyed::Curve(Curve::new(keys).ok()?);
    let off = (dials.runs && stops.iter().any(|(_, _, colour)| colour.is_keyed())).then_some("Hold the day before changing a colour with keys");
    let tip = Tip::new("From overhead", "The colours of the sky from overhead down to the horizon");
    let mut changed = false;
    land::property(cx.ui, "sky-backdrop-colours", tip, None, |width| {
        let picker = Tip::new("Behind it all, overhead to horizon", tip.does);
        let along = Along { unit: "%", ..Along::units("Height", [0.0, 100.0]) };
        changed = (ColourStrip { along, kept: Kept::Light, most: crate::fields::colour::STRONGEST, fixed: true, off, ..ColourStrip::new("sky-backdrop-colours", picker, width) })
            .show_as(cx.ui, &mut strip, |_, at| gradient.colour(((1.0 - at / 100.0) * 90.0) as f32, dials.hour)).changed;
    });
    Some(if changed {
        stops.into_iter().filter_map(|(name, at, was)| {
            let now = strip.at(at);
            if now == colour_at(was) { None } else { dials.sky.turn_dial(&name, dials.hour, sky_edit::Worth::Colour(now)).ok() }
        }).collect()
    } else {
        Vec::new()
    })
}

/// A picture the author picks from their disk for `id`, once `press` asked for
/// one, put in the package. None when they picked none.
#[cfg(feature = "native")]
pub(in crate::ui::screens) fn picked_picture(cx: &mut Cx<'_, '_>, _id: &str, press: bool) -> Option<Result<String, String>> {
    if !press {
        return None;
    }
    let file = FileDialog::new().set_title("A picture for the sky").add_filter("Pictures", &["png", "jpg", "jpeg"]).pick_file()?;
    Some(cx.app.level_sky_add_picture(&file))
}

/// The browser's picker answers a later frame: a press asks, and what was
/// picked for `id` is taken when it is here.
#[cfg(not(feature = "native"))]
fn picked_picture(cx: &mut Cx<'_, '_>, id: &str, press: bool) -> Option<Result<String, String>> {
    if press {
        cx.app.ask_picture(id);
    }
    let (name, bytes) = cx.app.take_picture(id)?;
    Some(cx.app.level_sky_take_picture(std::path::Path::new(&name), &bytes))
}

/// The picture a moon, a planet or the ring wears, if it has one.
pub(in crate::ui::screens) fn art(cx: &mut Cx<'_, '_>, id: &str, tip: Tip<'_>, name: &mut Option<String>) -> bool {
    let ui = cx.ui;
    let was = name.is_some().then_some("Plain");
    let mut press = false;
    let shown = name.clone().unwrap_or_else(|| "Plain".to_owned());
    if land::property(ui, id, tip, was, |w| press = Button::new(id, &shown, "Picks a picture for it").width(w).beside_field().show(ui)) {
        *name = None;
        return true;
    }
    match picked_picture(cx, id, press) {
        Some(Ok(added)) => {
            *name = Some(added);
            true
        }
        Some(Err(why)) => {
            cx.app.error(why);
            false
        }
        None => false,
    }
}

/// The way the sun goes. Whether it changed.
fn path(ui: &Ui, path: &mut Path) -> bool {
    let mut changed = false;
    let still = matches!(path, Path::Fixed { .. });
    let tip = Tip::new("The sun", "Goes across the sky with the hours, or stands where it is put. Its handle in the picture drags it");
    if let Some(n) = land::choice(ui, "sky-path", tip, &["Goes across", "Stays in one place"], usize::from(still)).filter(|n| (*n == 1) != still) {
        *path = if n == 0 { Day::default().path } else { Path::Fixed { azimuth: 180.0, up: 45.0 } };
        changed = true;
    }
    match path {
        Path::Arc { noon, high, rise } => {
            let Path::Arc { noon: usual_noon, high: usual_high, rise: usual_rise } = Day::default().path else { return changed };
            changed |=
                number(ui, "sky-noon", Tip::new("At noon it is", "Which way: 0 is north, 90 west, 180 south"), usual_noon, noon, [0.0, 360.0], 0.5, "\u{b0}");
            changed |= number(ui, "sky-high", Tip::new("Height at noon", "How far up it is when it is highest"), usual_high, high, [1.0, 90.0], 0.25, "\u{b0}");
            changed |= number(ui, "sky-rise", Tip::new("Rises at", "The hour. It sets as long after noon"), usual_rise, rise, [0.5, 11.5], 0.02, "h");
        }
        Path::Fixed { azimuth, up } => {
            changed |= number(
                ui,
                "sky-azimuth",
                Tip::new("Towards", "Which way it is: 0 is north, 90 west, 180 south"),
                180.0,
                azimuth,
                [-360.0, 360.0],
                0.5,
                "\u{b0}",
            );
            changed |= number(ui, "sky-up", Tip::new("Height", "How far up it is"), 45.0, up, [-90.0, 90.0], 0.25, "\u{b0}");
        }
    }
    changed
}

impl Hand for Sky {
    fn tool(&self) -> WorldTool {
        WorldTool::Sky
    }

    fn icon(&self) -> Icon {
        Icon::Sky
    }

    fn name(&self) -> &'static str {
        "Sky"
    }

    fn does(&self) -> &'static str {
        "Sets the time of day, the sky, the clouds and the air"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let off = held(cx.app).or((!cx.app.session.is_open()).then_some("Open a level first"));
        bar::word(ui, "Drag turns");
        let moon = cx.app.level_sky().and_then(|sky| moon_layer(sky, cx.app.sky_picked().lead())).map(str::to_owned);
        let now = cx.app.sky_list.turns;
        let picked_moon =
            moon.as_deref().is_some_and(|id| cx.app.sky_picked().all().len() == 1 && cx.app.sky_picked().lead().and_then(Item::layer) == Some(id));
        let selected = match now {
            Turns::Sky => 0,
            Turns::Sun => 1,
            Turns::Picked if picked_moon => 2,
            Turns::Picked => 3,
        };
        let picked = (cx.app.sky_picked().lead().is_some() && !picked_moon) || selected == 3;
        let names = ["Sky", "Sun", "Moon", "Picked"];
        let tips = ["Turns the whole sky", "Turns the sun", "Turns the moon", "Turns the selected layers"];
        let stops = [
            cx.app.sky_turns_off(Turns::Sky),
            cx.app.sky_turns_off(Turns::Sun),
            moon.is_none().then_some("Choose a sky with a moon layer first"),
            cx.app.sky_turns_off(Turns::Picked),
        ];
        let n = if picked { names.len() } else { names.len() - 1 };
        bar::next(ui);
        if let Some(n) = tabs::segmented_all(ui, &names[..n], &tips[..n], &stops[..n], "sky-turns", selected)
            && n != selected
        {
            cx.app.sky_list.turns = match n {
                0 => Turns::Sky,
                1 => Turns::Sun,
                _ => Turns::Picked,
            };
            if n == 2
                && let Some(id) = moon
            {
                cx.app.sky_press(&Item::Layer(id), Press::One);
            }
        }
        bar::gap(ui);
        let runs = cx.app.pairing.environment.playing();
        let label = if runs { "Pause the day" } else { "Run the day" };
        let run = Button::new("sky-run", label, "Starts or pauses the clock at this hour")
            .item_label("##sky-run").icon(if runs { Icon::Pause } else { Icon::Play }).tone(Tone::Ghost).off(off);
        if run.show(ui) {
            let done = env::set_playing(cx.app, !runs).map(drop);
            self.told(done);
        }
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        let mut panes = vec![Pane::new("sky", "Sky and air", Icon::Sky, Place::Right).size(size::RIGHT.0)];
        if self.keyframes {
            panes.push(Pane::new(DAY, "Day keyframes", Icon::Clock, Place::Foot).size(TALL));
        }
        panes
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == DAY {
            if let Err(why) = self.day_rows.draw(cx, Whose::Sky) {
                cx.app.info(why);
            }
            return;
        }
        let (ui, room) = (cx.ui, cx.room);
        land::inspector(ui, "##sky-pane", room, || self.draw(cx));
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        self.sun_angles =
            if cx.app.session.is_open() { crate::app::sky_pick::lights(cx.app, Instant::now()).map(|lights| sky_edit::angles(lights.sun)) } else { None };
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let angles = self.sun_angles.filter(|_| app.session.is_open())?;
        let time = env::clock(hour(app));
        let scope = if app.level_sky_kept() {
            "Kept for this level"
        } else if app.level_sky().is_some() {
            "Unsaved"
        } else {
            app.pairing.environment.status_word()
        };
        Some((time, format!("Sun {}   {scope}", sun_words(angles))))
    }

    fn status(&self, app: &App) -> Status {
        let hint = if !app.session.is_open() {
            ""
        } else {
            match app.sky_list.turns {
                Turns::Sun if held(app).is_some() => SCRIPTED,
                Turns::Sun => "Drag the sun or drag in the sky to turn it.",
                Turns::Sky if held(app).is_none() => "Drag the sun along its path, or drag in the picture to turn the sky.",
                Turns::Sky => "Drag in the picture to turn the sky.",
                Turns::Picked => "Click a layer to pick it, then drag to turn it.",
            }
        }
        .to_owned();
        Status { hint, cells: Vec::new() }
    }
}

fn first_layer<'a>(sky: &'a Doc, picked: Option<&Item>, matches: impl Fn(&Kind) -> bool) -> Option<&'a str> {
    let picked = picked.and_then(Item::layer).and_then(|id| sky.layer(id)).filter(|layer| matches(&layer.kind));
    picked.or_else(|| sky.layers.iter().find(|layer| matches(&layer.kind))).map(|layer| layer.id.as_str())
}

fn cloud_layer<'a>(sky: &'a Doc, picked: Option<&Item>) -> Option<&'a str> {
    first_layer(sky, picked, |kind| matches!(kind, Kind::Clouds(_)))
}

fn moon_layer<'a>(sky: &'a Doc, picked: Option<&Item>) -> Option<&'a str> {
    first_layer(sky, picked, |kind| matches!(kind, Kind::Moon(_)))
}

fn compass(towards: f32) -> &'static str {
    let compass = ["north", "north-west", "west", "south-west", "south", "south-east", "east", "north-east"];
    compass[(towards.rem_euclid(360.0) / 45.0).round() as usize % compass.len()]
}

fn sun_words([towards, height]: [f32; 2]) -> String {
    let direction = compass(towards);
    let side = if height < 0.0 { "down" } else { "up" };
    format!("{:.0}° {side}, {direction}", height.abs())
}

#[cfg(test)]
mod tests {
    use sky_edit::Clock;

    use super::*;

    #[test]
    fn the_first_bands_are_the_ones_a_new_map_needs() {
        let sky = Sky::default();
        for part in [Part::Skies, Part::Day, Part::Clouds, Part::Fog] {
            assert!(sky.open[part as usize]);
        }
        assert!(!sky.open[Part::Air as usize]);
        assert!(!sky.keyframes);
        assert_eq!(sky.panes(&App::new()).iter().map(|pane| pane.id).collect::<Vec<_>>(), ["sky"]);
    }

    #[test]
    fn sky_turn_controls_use_the_picked_moon_or_the_first_moon() {
        let moon = sky_edit::presets::named("night under the ring").unwrap().layers.into_iter().find(|layer| matches!(&layer.kind, Kind::Moon(_))).unwrap();
        let mut sky = Doc::default();
        sky.layers = vec![moon.clone(), sky_edit::Layer { id: "another-moon".to_owned(), ..moon }];
        let picked = Item::Layer("another-moon".to_owned());
        assert_eq!(moon_layer(&sky, Some(&picked)), Some("another-moon"));
        assert_eq!(moon_layer(&sky, Some(&Item::Volume)), Some(sky.layers[0].id.as_str()));
        assert_eq!(cloud_layer(&sky, Some(&picked)), None);
    }

    #[test]
    fn sky_sun_facts_use_actual_position_and_compass_direction() {
        assert_eq!(sun_words([90.0, 28.0]), "28° up, west");
        assert_eq!(sun_words([-90.0, -6.0]), "6° down, east");
    }

    #[test]
    fn a_section_that_is_asked_for_is_a_band_of_either_sky() {
        assert_eq!(["sun", "sky", "clouds", "world"].map(|id| Part::of(id, true)), [Part::Sun, Part::Skies, Part::Layers, Part::Day]);
        assert_eq!(["sun", "sky", "clouds", "world"].map(|id| Part::of(id, false)), [Part::Sun, Part::Skies, Part::Clouds, Part::World]);
    }

    #[test]
    fn a_day_the_sun_can_make_is_what_the_pane_starts_with() {
        let mut sky = Doc::default();
        let day = Day { clock: Clock::Still { hour: 8.0 }, path: Path::Fixed { azimuth: 180.0, up: 45.0 } };
        sky.apply(&Op::Day { day }).unwrap();
        sky.apply(&Op::Day { day: Day { path: Day::default().path, ..day } }).unwrap();
    }
}
