//! Fog and mist (docs/apps/studio/design/fog.md): air to start from, the air
//! of the level as a curve by distance over its colours, and the mist that
//! lies on the ground. What the chosen lighting does not draw is not here.

mod places;
mod starts;
mod stops;

use dear_imgui_rs::{MouseButton, Ui};
use content::fog_doc::{Body, DriftSheets, LevelMist};
use sky_edit::{Fog as SkyFog, Op, Ramp, Ramps, Sky, Tint};

use super::day::{Day, Whose as Rows};
use super::hand::Hand;
use super::keyed::{Hour, pointed};
use super::land;
use super::sky::Dials;
use crate::app::environment as env;
use crate::app::level_fog::{Air, FogView, NO_SKY, NOT_ON_THE_DISCS, Whose};
use crate::app::mist_places::Way;
use crate::app::world_tool::WorldTool;
use crate::app::{App, pools, tag_api};
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Button, Tone, Tool};
use crate::ui::kit::colour::{Along, Gradient, Kept, value::display};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::form;
use crate::ui::kit::haze::{HazeLine, Slope, round_past};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Len, Pad, across, column};
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::{Cell, Cx, Pane, Place, Status};
pub(super) use places::under_the_level;
use starts::Starts;

/// The pane under the picture.
const DAY: &str = "fog-day";
/// What the picture leaves out: the bar's id, icon, name, what it does, and its
/// key as `app::shortcuts` has it.
const VIEWS: [(FogView, &str, Icon, &str, &str, &str); 2] = [
    (FogView::Game, "fog-as-in-game", Icon::Controller, "As in game", "Leaves out what the game cannot do", "The mist as the game has it, or all of it"),
    (FogView::Off, "fog-off", Icon::Sun, "Without fog", "Clear air and no mist, in the picture alone. The level keeps its fog", "The level without fog, or with it"),
];
/// What a line of the mist's numbers starts at when nothing gives one.
const SHEETS: (f32, f32, f32) = (0.4, 16.0, 0.4);

fn number(ui: &Ui, id: &str, tip: Tip<'_>, usual: f32, value: &mut f32, ends: [f32; 2], step: f32, unit: &'static str) -> bool {
    land::number(ui, id, tip, usual, value, |n| n.ends(ends).step(step, if step < 1.0 { 2 } else { 0 }).unit(unit))
}

/// How far one sees, in words.
pub(super) fn sight_words(app: &App) -> String {
    app.level_sight().map_or_else(|| "clear".to_owned(), |s| format!("you see {:.0} units", s.far))
}

/// Clear air has no distance to set; the row says so. The distance it was
/// set to.
fn sight(ui: &Ui, app: &App, id: &str, off: Option<&str>) -> Option<f32> {
    let was = app.level_sight()?.far;
    let mut far = was;
    let tip = Tip::new("You see", "How far off a thing is all but gone in the air. Setting it moves all of the fog nearer or further. It is the ring in the picture");
    land::property(ui, id, tip, None, |w| {
        Number::new(id, tip, w).step((was * 0.004).max(0.02), 0).unit("units").off(off).show(ui, &mut far);
    });
    (far != was && far > 0.0).then_some(far)
}

/// The fogs of a sky that has several, to pick one and to hide them. The
/// first of them is what the air mostly is.
pub(super) fn several(cx: &mut Cx<'_, '_>, sky: &Sky, prefix: &str) -> Option<Op> {
    if sky.fog.len() < 2 {
        return None;
    }
    let mut asked = None;
    let on = cx.app.sky_fog().map(|f| f.id.clone());
    for fog in &sky.fog {
        let (name, does) = if fog.hidden { ("Show", "Puts it back in the air") } else { ("Hide", "Takes it out of the air and keeps it here") };
        let row = Row::new(&format!("{prefix}-{}", fog.id), &pools::words(&fog.id))
            .icon(Icon::Fog)
            .list()
            .selected(on.as_ref() == Some(&fog.id), cx.focused)
            .dim(fog.hidden)
            .note(if fog.hidden { "hidden" } else { "" })
            .does("The Fog tool's numbers are of the picked one. Of two, the higher in the list leads")
            .eye(!fog.hidden, name, does)
            .show(cx.ui);
        if row.trail {
            asked = Some(Op::PutFog { fog: SkyFog { hidden: !fog.hidden, ..fog.clone() }, at: None });
        } else if row.clicked {
            cx.app.fog.picked = Some(fog.id.clone());
        }
    }
    asked
}

/// The ramps there are, and which of the air's two each is.
fn slopes(air: &Ramps) -> Vec<(bool, Slope)> {
    let one = |beyond: bool, r: Option<Ramp>| r.map(|r| (beyond, Slope { starts: r.starts, full: r.full, thickest: r.thickest }));
    one(false, air.near).into_iter().chain(one(true, air.beyond)).collect()
}

fn with_slope(air: &Ramps, beyond: bool, to: Slope) -> Ramps {
    let on = |r: Option<Ramp>| r.map(|r| Ramp { starts: to.starts, full: to.full, thickest: to.thickest, ..r });
    if beyond { Ramps { beyond: on(air.beyond), ..*air } } else { Ramps { near: on(air.near), ..*air } }
}

/// One ramp's distances use the same scale as the curve above the fields.
fn ramp_numbers(ui: &Ui, beyond: bool, was: Slope, far: f32) -> Option<Slope> {
    let (at, name) = if beyond { ("beyond", "The second") } else { ("near", "The first") };
    let mut now = was;
    let id = |field: &str| format!("fog-{at}-{field}");
    let starts = format!("{name} fog begins this many world units away");
    let full = format!("{name} fog reaches its thickest at this many world units");
    let tip = Tip::new("Starts, full", "Where fog starts and reaches its thickest, in world units");
    let step = far * 0.002;
    let places = if step < 1.0 { 2 } else { 0 };
    land::property(ui, &id("starts"), tip, None, |width| {
        across(ui, [width, size::field()], &[Len::REST; 2], space::FIELD, |part, cell| {
            if part == 0 {
                Number::new(&id("starts"), Tip::new("Starts", &starts), cell.width())
                    .ends([0.0, was.full * 0.99]).step(step, places)
                    .show_meter(ui, &mut now.starts, Some([0.0, far]));
            } else {
                Number::new(&id("full"), Tip::new("Full at", &full), cell.width())
                    .ends([was.starts + 0.01, far.max(was.full)]).step(step, places)
                    .show_meter(ui, &mut now.full, Some([0.0, far]));
            }
        });
    });
    number(ui, &id("thickest"), Tip::new("Most hidden", "How much of what is there it hides at its thickest"), was.thickest, &mut now.thickest, [0.0, 1.0], 0.005, "");
    (now != was).then_some(now)
}

/// The bands of the pane.
#[derive(Clone, Copy)]
enum Part {
    Starts,
    Air,
    Mist,
    /// The numbers of the picked mist.
    Own,
    Moving,
    Light,
    Painted,
    Game,
}

const IDS: [&str; 8] = ["fog-starts", "fog-air", "fog-mist", "fog-own", "fog-moving", "fog-light", "fog-painted", "fog-game"];

/// Which of the bands are open.
struct Bands([bool; 8]);

impl Bands {
    fn band(&mut self, ui: &Ui, part: Part, words: &str, note: &str) -> bool {
        self.band_with(ui, part, words, note, 0.0, || {})
    }

    /// The same with `more` to say while its heading is pointed at.
    fn band_told(&mut self, ui: &Ui, part: Part, words: &str, more: &str) -> bool {
        form::band_told(ui, IDS[part as usize], words, more, &mut self.0[part as usize])
    }

    fn band_with(&mut self, ui: &Ui, part: Part, words: &str, note: &str, tools_w: f32, tools: impl FnOnce()) -> bool {
        let id = IDS[part as usize];
        let open = &mut self.0[part as usize];
        form::band_with(ui, id, words, note, open, tools_w, tools);
        *open
    }
}

pub(super) struct Fog {
    bands: Bands,
    starts: Starts,
    /// The preset and the distance the pointer is on, for the picture.
    trying: Option<&'static str>,
    ringed: Option<f32>,
    /// The light is held off the mist, for the picture too.
    dark: bool,
    /// And off the air.
    dark_air: bool,
    /// How far one sees in the mist, while that is pointed at.
    within: Option<f32>,
    air_with_mist: bool,
    picked: places::Picked,
    naming: Option<crate::ui::kit::rename::Draft<String>>,
    day: Day,
    /// Where the curve and the colours under it end. A drag does not move it.
    far: f32,
    /// Something of the window was held down in the last frame.
    held: bool,
    /// Why the last change was not made.
    refused: Option<String>,
}

impl Default for Fog {
    fn default() -> Self {
        Self {
            bands: Bands([true; 8]),
            starts: Starts::default(),
            trying: None,
            ringed: None,
            dark: false,
            dark_air: false,
            within: None,
            air_with_mist: false,
            picked: Default::default(),
            naming: None,
            day: Default::default(),
            far: 1.0,
            held: false,
            refused: None,
        }
    }
}

impl Fog {
    fn told(&mut self, done: Result<(), String>) {
        self.refused = done.err();
    }

    /// [`Self::told`] of what may have been asked for nothing: what was
    /// refused before stands.
    fn said(&mut self, done: Result<(), String>) {
        if done.is_err() {
            self.told(done);
        }
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let held = ui.is_any_item_active();
        if held && !self.held {
            self.refused = None;
        }
        self.held = held;
        if let Some(why) = &self.refused {
            land::say(ui, Level::Error, why);
        }
        let placed = cx.app.placed_mist().is_some();
        if !placed || self.air_with_mist {
            self.air_bands(cx);
        }
        self.mist(cx, placed);
    }

    fn air_bands(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let refusal = cx.app.air_refusal();
        let count = sky_edit::fogs::NAMES.len().to_string();
        if self.bands.band(ui, Part::Starts, "Ready-made", &count) {
            let [pressed, over] = self.starts.draw(cx, refusal.as_deref());
            self.trying = over.filter(|_| refusal.is_none() && cx.app.fog_refusal().is_none());
            if let Some(name) = pressed {
                let done = cx.app.fog_preset(name);
                self.told(done);
            }
        }
        let air = cx.app.level_air();
        if !self.held {
            let far = air.ramps.near.into_iter().chain(air.ramps.beyond)
                .map(|ramp| ramp.full).fold(0.0, f32::max);
            self.far = round_past(far);
        }
        let mut done = None;
        let clear = air.ramps == Ramps::default();
        let mut dark = false;
        let tools = if clear { size::TOOL } else { 2.0 * size::TOOL + bar::NEXT };
        let open = self.bands.band_with(ui, Part::Air, "The air", "", tools, || {
            if !clear {
                let does = "Hold it down: the picture has the air without the light in it, until you let go";
                Tool::new("fog-air-light-off", Icon::Light, "Without its light", does).key(Bound::None).show(ui);
                dark = ui.is_item_active();
                bar::next(ui);
            }
            done = air_menu(ui, cx.app, &air, self.far, refusal.as_deref());
        });
        self.dark_air = dark;
        if let Some(done) = done {
            self.told(done);
        }
        if open {
            self.air(cx, &air, refusal.as_deref());
        }
    }

    fn set_air(&mut self, cx: &mut Cx<'_, '_>, to: Ramps) {
        let done = cx.app.set_level_air(to);
        self.told(done);
    }

    fn air(&mut self, cx: &mut Cx<'_, '_>, air: &Air, off: Option<&str>) {
        let ui = cx.ui;
        if let Some(why) = off {
            land::say(ui, Level::Info, why);
            if why == NO_SKY {
                let mut go = false;
                land::acts(ui, |w| go = Button::new("fog-to-sky", "Open the Sky tool", "A sky to start from is there").width(w).show(ui));
                if go && let Err(why) = cx.app.take_world_tool(WorldTool::Sky) {
                    cx.app.info(why);
                }
                return;
            }
        }
        let sky = cx.app.level_sky().filter(|_| air.whose == Whose::Sky).cloned();
        if let Some(op) = sky.as_ref().and_then(|sky| several(cx, sky, "fog-air")) {
            let done = cx.app.level_sky_edit(&op);
            self.told(done);
        }
        let ramps = air.ramps;
        if ramps == Ramps::default() {
            land::say(ui, Level::Info, "The air is clear");
        } else {
            self.curve(cx, &ramps, off);
            match (&sky, cx.app.sky_fog().cloned()) {
                (Some(sky), Some(fog)) => self.by_the_hour(cx, sky, &fog),
                _ => {
                    if off.is_none()
                        && let Some((beyond, was)) = slopes(&ramps).into_iter().next()
                        && let Some(now) = ramp_numbers(ui, beyond, was, self.far)
                    {
                        self.set_air(cx, with_slope(&ramps, beyond, now));
                    }
                    if let Some(mut takes) = cx.app.air_takes().filter(|_| off.is_none()) {
                        let was = takes;
                        let tip = Tip::new("Takes the light", "How much of the light that falls on it the air gives back. 0 is black");
                        number(ui, "fog-air-takes", tip, 1.0, &mut takes, [0.0, 1.0], 0.005, "");
                        if takes != was {
                            let done = cx.app.set_air_takes(takes);
                            self.told(done);
                        }
                    }
                }
            }
        }
    }

    /// How thick the air is by distance, over the colours it has there.
    fn curve(&mut self, cx: &mut Cx<'_, '_>, air: &Ramps, off: Option<&str>) {
        let ui = cx.ui;
        let all = slopes(air);
        let tip = Tip::new("How thick it is", "How much is hidden, by how far off it is. Drag where a fog starts, and where it is full")
            .note("The dashed line is how far you see, and all of the fog goes with it. The distance under the pointer is a ring in the picture");
        let first = air.near.or(air.beyond).map_or([0.0; 3], |r| r.colour);
        let given: Vec<Slope> = all.iter().map(|(_, s)| *s).collect();
        let (hides, colour) = (|far: f32| air.hides(far), |far: f32| air.colour(far).unwrap_or(first).map(display));
        let (hazed, painted) = column(ui, |body| body.inset(Pad::sides(space::EDGE, 0.0), |graph| {
            let hazed = graph.put(|width| HazeLine {
                id: "fog-curve", tip, width, far: self.far, slopes: &given, hides: &hides, colour: &colour,
                mark: cx.app.level_sight().map(|s| s.far), off,
            }.show(ui));
            let painted = stops::of(air).and_then(|was| graph.put(|width| {
                let tip = Tip::new("Its colours", "The colour of the fog that is full at each stop. A level has one fog, or two");
                let along = Along::units("Distance", [0.0, f64::from(self.far)]);
                let mut now = was.clone();
                let changed = (Gradient { along, kept: Kept::Light, off, ..Gradient::new("fog-colours", tip, width) }).show(ui, &mut now).changed;
                if changed { stops::back(air, &was, &now) } else { None }
            }));
            (hazed, painted)
        }));
        self.ringed = hazed.over;
        if let Some((n, to)) = hazed.slope {
            self.set_air(cx, with_slope(air, all[n].0, to));
        } else if let Some(far) = hazed.mark {
            let done = cx.app.set_level_sight(far);
            self.told(done);
        } else if let Some(to) = painted {
            self.set_air(cx, to);
        }
    }

    /// The numbers of a sky's fog, each with its keys over the day.
    fn by_the_hour(&mut self, cx: &mut Cx<'_, '_>, sky: &Sky, fog: &SkyFog) {
        let (hour, runs) = (cx.app.fog_hour(), cx.app.pairing.environment.playing());
        let dials = Dials::new(sky, hour, runs);
        let mut asked: Vec<Op> = dials.show(cx, &fog.id, &["starts", "full", "thickest", "takes"]).into_iter().collect();
        let own = matches!(fog.colour, Tint::Own(_));
        let tip = Tip::new("Takes", "The colour of the sky low over the horizon, whichever way one looks, or one of its own");
        let picked = land::choice(cx.ui, "fog-takes", tip, &["The sky's colour", "Its own"], usize::from(own));
        if own {
            asked.extend(dials.show(cx, &fog.id, &["colour"]));
        }
        if let Some(n) = picked {
            let now = cx.app.level_air().ramps.near.map_or([0.2; 3], |r| r.colour);
            let colour = if n == 0 { Tint::Sky } else { Tint::Own(now.into()) };
            asked.push(Op::PutFog { fog: SkyFog { colour, ..fog.clone() }, at: None });
        }
        if fog.beyond.is_some() {
            asked.extend(dials.show(cx, &fog.id, &["beyond_starts", "beyond_full", "beyond_thickest", "beyond_colour"]));
        }
        if !asked.is_empty() {
            let done = cx.app.level_sky_edit_all(&asked);
            self.told(done);
        }
    }

    /// All the mist there is, and the bands of the picked one.
    fn mist(&mut self, cx: &mut Cx<'_, '_>, picked_place: bool) {
        let ui = cx.ui;
        let (refusal, volumes) = (cx.app.fog_refusal(), cx.app.volumes_off());
        let placed = cx.app.placed_mists().len();
        let count = placed + usize::from(cx.app.level_mist().is_some());
        let note = if count == 0 { "none".to_owned() } else { count.to_string() };
        let mut asked = None;
        let mut toggle_air = false;
        let air_with_mist = self.air_with_mist;
        let tools = if picked_place { 2.0 * size::TOOL + bar::NEXT } else { size::TOOL };
        let open = self.bands.band_with(ui, Part::Mist, "Mist", &note, tools, || {
            if picked_place {
                let id = "fog-mist-options";
                let hit = Tool::new(id, Icon::Settings, "Mist settings", "Show the air and ready-made fog alongside this mist").more().show(ui);
                button::fly_out(ui, id, hit, || {
                    toggle_air = MenuRow::new("fog-air-with-mist", "Show the air").check(air_with_mist).show(ui);
                });
                bar::next(ui);
            }
            asked = places::add(ui, cx.app, refusal.as_deref(), volumes);
        });
        if toggle_air {
            self.air_with_mist = !self.air_with_mist;
        }
        if let Some(what) = asked {
            let done = places::added(cx.app, what);
            self.told(done);
        }
        if let Some(why) = refusal {
            if open {
                land::say(ui, Level::Info, &why);
            }
            return;
        }
        let skipped = cx.app.game_skips_volumes();
        if open {
            let done = places::list(cx, volumes, &mut self.naming);
            self.said(done);
            let laying = cx.app.fog.placing.way != Way::Air || cx.app.fog.placing.brush.is_some();
            if skipped && laying && placed == 0 {
                land::say(ui, Level::Warning, NOT_ON_THE_DISCS);
            }
            if count == 0 {
                self.lay(cx);
            }
        }
        if let Some(place) = cx.app.placed_mist().cloned() {
            let done = self.picked.draw(cx, &place, volumes, &mut self.bands, &mut self.dark, &mut self.within);
            self.said(done);
        } else if let Some(was) = cx.app.level_mist().cloned() {
            self.over_all(cx, &was, volumes, skipped);
        }
        if open && cx.app.mist_waits_for_build() {
            land::say(ui, Level::Info, "Studio's picture shows it. Build the map to see it in the game");
        }
    }

    /// With no mist at all, some to start with.
    fn lay(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        land::say(ui, Level::Info, "Mist lies over all the level, up to one height");
        let mut lay = false;
        land::acts(ui, |w| lay = Button::new("fog-lay", "Lay mist", "Thin mist over the lowest ground, for you to change").tone(Tone::Primary).width(w).show(ui));
        if lay {
            let done = places::added(cx.app, places::Add::Whole);
            self.told(done);
        }
    }

    /// The bands of the mist over the whole level.
    fn over_all(&mut self, cx: &mut Cx<'_, '_>, was: &LevelMist, volumes: Option<&str>, skipped: bool) {
        let ui = cx.ui;
        let mut now = was.clone();
        let usual = cx.app.usual_mist();
        let hour = Hour { at: cx.app.mist_hour(), runs: cx.app.pairing.environment.playing(), keys: volumes.is_none() };
        let wind = cx.app.level_wind();
        let mut lift = false;
        if self.bands.band_with(ui, Part::Own, places::OVER_ALL, "", size::TOOL, || {
            form::Settings::popup(ui, "fog-ground-options", || {
                if hour.keys {
                    amount(ui, hour, &mut now);
                    drift(ui, &usual.body, &mut now.body, wind);
                    patch_size(ui, &usual.body, &mut now.body);
                    shadows(ui, &usual.body, &mut now.body);
                }
                lift = MenuRow::from_label("Take the mist away###fog-lift").does("The level has no mist but its own").show(ui);
                if skipped {
                    let at = env::clock(cx.app.tag_hour());
                    land::say(ui, Level::Info, &format!("On the disc's own maps the game draws it flat, as Retail does, and as it is at {at} all day"));
                }
            });
        }) {
            self.within = lies(ui, &usual, &mut now, hour);
            if volumes.is_some() {
                // The game's own fog planes, which have sheets.
                sheets(ui, &cx.app.drifting_fogs(), &mut now);
            } else {
                patches(ui, &usual.body, &mut now.body);
                self.dark = takes_light(ui, &usual.body, &mut now.body);
                glow(ui, &usual.body, &mut now.body);
            }
            if let Some(why) = volumes {
                if was.is_keyed() {
                    land::say(ui, Level::Info, &format!("It is the same all day in the game, as it is at {}", env::clock(hour.at)));
                }
                land::say(ui, Level::Info, &format!("Mist in one place, a glow, and patches that drift are not here: {}", lower(why)));
            }
        }
        if lift {
            let done = cx.app.set_level_mist(None);
            self.told(done);
        } else if now != *was {
            let done = cx.app.set_level_mist(Some(now));
            self.told(done);
        }
    }
}

fn air_menu(ui: &Ui, app: &mut App, air: &Air, far: f32, off: Option<&str>) -> Option<Result<(), String>> {
    let mut done = None;
    form::Settings::popup(ui, "fog-air-options", || {
        let whose = match air.whose {
            Whose::Level => "Air from the level as it came.",
            Whose::Document => "Air set for this level.",
            Whose::Sky => "Air from the level's sky.",
        };
        land::say(ui, Level::Info, whose);
        if let Some(far) = sight(ui, app, "fog-sight", off) {
            done = Some(app.set_level_sight(far));
        }
        if air.whose != Whose::Sky && off.is_none()
            && let Some((beyond, was)) = slopes(&air.ramps).into_iter().nth(1)
        {
            land::say(ui, Level::Info, "The second fog");
            if let Some(now) = ramp_numbers(ui, beyond, was, far) {
                done = Some(app.set_level_air(with_slope(&air.ramps, beyond, now)));
            }
        }
        if air.ramps == Ramps::default() {
            if MenuRow::from_label("Add fog###fog-add").does("Thin fog over the whole level, for you to change").off(off).show(ui) {
                let to = app.usual_air();
                done = Some(app.set_level_air(to));
            }
        } else if MenuRow::from_label("Clear the air###fog-clear").does("Takes this fog out of the level").off(off).show(ui) {
            done = Some(app.set_level_air(Ramps::default()));
        }
        if air.whose == Whose::Document
            && MenuRow::from_label("As it came###fog-drop").does("The level has the air it came with again").off(off).show(ui)
        {
            done = Some(app.drop_level_air());
        }
    });
    done
}

fn lower(words: &str) -> String {
    let mut out = words.to_owned();
    if words.starts_with("The ") {
        out.replace_range(..1, "t");
    }
    out
}

/// What both the game's plane and a volume take of a mist. Answers how far one
/// sees in it while that is pointed at.
fn lies(ui: &Ui, usual: &LevelMist, mist: &mut LevelMist, hour: Hour) -> Option<f32> {
    hour.colour(ui, "fog-colour", Tip::new("Colour", "What it is seen in. The game has none brighter than white"), &mut mist.colour);
    let tip = Tip::new("Ceiling", "Everything below this height in world units is in the mist. It is the arrow in the picture");
    hour.number(ui, "fog-height", tip, &mut mist.height, |n| n.step(0.05, 2));
    let tip = Tip::new("See in it", "World units before a thing disappears in the mist for someone standing in it");
    let on = pointed(ui, || {
        hour.number(ui, "fog-in-sight", tip, &mut mist.sight, |n| n.ends([0.5, 200.0]).step(0.05, 2));
    });
    let tip = Tip::new("Thins upwards", "It is whole this many world units under its ceiling, and thins from there up. More is a softer top");
    number(ui, "fog-deep", tip, usual.deep, &mut mist.deep, [0.05, 40.0], 0.02, "");
    if !hour.keys {
        // A volume hides by how much of it one looks through alone.
        let tip = Tip::new("Hides", "How much of a thing it hides at the most");
        number(ui, "fog-thickest", tip, usual.thickest, &mut mist.thickest, [0.0, 1.0], 0.005, "");
    }
    on.then(|| sky_edit::day::at(&mist.sight, hour.at))
}

fn amount(ui: &Ui, hour: Hour, mist: &mut LevelMist) {
    let tip = Tip::new("Amount", "0 is none of it, 1 all of it. Keys make it come and go over the day");
    hour.number(ui, "fog-amount", tip, &mut mist.amount, |n| n.ends([0.0, 1.0]).step(0.005, 2));
}

/// Torn sheets that go by, which look like one of the level's own.
fn sheets(ui: &Ui, own: &[String], mist: &mut LevelMist) {
    if own.is_empty() {
        // The game draws them with a level's own drifting fog alone.
        return;
    }
    let mut words = vec!["None".to_owned()];
    words.extend(own.iter().map(|tag| tag_api::path_leaf(tag).unwrap_or(tag).replace('_', " ")));
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let on = mist.sheets.as_ref().map_or(0, |s| own.iter().position(|tag| *tag == s.like).map_or(0, |n| n + 1));
    let tip = Tip::new("Sheets", "Torn sheets of it that drift by, with the look of a fog this level came with");
    if let Some(n) = land::choice(ui, "fog-sheets", tip, &words, on) {
        let (amount, far, speed) = mist.sheets.as_ref().map_or(SHEETS, |s| (s.amount, s.far, s.speed));
        mist.sheets = n.checked_sub(1).map(|n| DriftSheets { like: own[n].clone(), amount, far, speed });
    }
    let Some(s) = &mut mist.sheets else { return };
    number(ui, "fog-sheets-amount", Tip::new("How thick", "How much the sheets hide"), SHEETS.0, &mut s.amount, [0.0, 1.0], 0.005, "");
    number(ui, "fog-sheets-far", Tip::new("Whole at", "How far off they are whole. Nearer than that they fade"), SHEETS.1, &mut s.far, [0.5, 200.0], 0.05, "units");
    number(ui, "fog-sheets-speed", Tip::new("Go by at", "How fast they drift"), SHEETS.2, &mut s.speed, [0.0, 20.0], 0.01, "units a second");
}

/// What a fog volume draws of a mist besides: how it moves, and the light in
/// it. Whether that light is held off.
fn body(ui: &Ui, bands: &mut Bands, was: &Body, body: &mut Body, wind: Option<[f32; 2]>) -> bool {
    let mut dark = false;
    if bands.band(ui, Part::Moving, "Torn and moving", "") {
        patches(ui, was, body);
        drift(ui, was, body, wind);
    }
    if bands.band(ui, Part::Light, "Light in it", "") {
        dark = takes_light(ui, was, body);
        shadows(ui, was, body);
        glow(ui, was, body);
    }
    dark
}

/// How much of the wind mist takes to start with, and at the most.
const BLOWN: f32 = 0.2;
const SHARE: f32 = 4.0;

fn patches(ui: &Ui, was: &Body, body: &mut Body) {
    let tip = Tip::new("Patches", "0 is even, 1 patches with clear air between them");
    number(ui, "fog-torn", tip, was.patches.torn, &mut body.patches.torn, [0.0, 1.0], 0.005, "");
}

/// How it goes by: with the wind of the level, `wind`, or a way of its own.
fn drift(ui: &Ui, was: &Body, body: &mut Body, wind: Option<[f32; 2]>) {
    // Even mist looks the same wherever it drifts to.
    if body.patches.torn <= 0.0 {
        return;
    }
    let tip = Tip::new("Drift", "With the wind it goes the way the Sky tool's wind blows, as strong as you say");
    let off = (wind.is_none() && body.drift.wind.is_none()).then_some("The level has no sky of its own, so it has no wind");
    let (words, on) = (["With the wind", "Its own way"], usize::from(body.drift.wind.is_none()));
    let mut picked = None;
    land::property(ui, "fog-drift-way", tip, None, |w| picked = Combo::new("fog-drift-way", tip, words[on], w).off(off).choose(ui, &words, on));
    match picked.filter(|n| *n != on) {
        // It goes on as fast as it went, where the wind allows that.
        Some(0) => {
            let share = wind.filter(|[_, speed]| *speed > 0.0).map_or(BLOWN, |[_, speed]| body.drift.speed / speed);
            body.drift.wind = Some(share.clamp(0.0, SHARE));
        }
        Some(_) => body.drift.wind = None,
        None => {}
    }
    if let Some(share) = &mut body.drift.wind {
        let tip = Tip::new("How much", "How much of the wind's speed it goes at. The gold arrow gives it a way of its own");
        number(ui, "fog-drift-share", tip, BLOWN, share, [0.0, SHARE], 0.005, "×");
        return;
    }
    let tip = Tip::new("How much", "How fast the patches go by. It is the gold arrow in the picture");
    number(ui, "fog-drift", tip, was.drift.speed, &mut body.drift.speed, [0.0, 20.0], 0.01, "units a second");
    let tip = Tip::new("Drifts towards", "0 is north, 90 west. It is the way the gold arrow points");
    number(ui, "fog-towards", tip, was.drift.towards, &mut body.drift.towards, [-360.0, 360.0], 0.5, "\u{b0}");
}

fn patch_size(ui: &Ui, was: &Body, body: &mut Body) {
    if body.patches.torn > 0.0 {
        number(ui, "fog-patch", Tip::new("A patch is", "How large the patches are"), was.patches.size, &mut body.patches.size, [0.5, 100.0], 0.05, "units");
    }
}

fn takes_light(ui: &Ui, was: &Body, body: &mut Body) -> bool {
    let mut dark = false;
    let tip = Tip::new("Takes the light", "How much of the light that falls on it it gives back. 1 is as mist does");
    let usual = (body.takes != was.takes).then(|| was.takes.to_string());
    let reset = land::property(ui, "fog-takes-light", tip, usual.as_deref(), |w| {
        bar::action_group_spaced(ui, space::icon(), |row| {
            let w = (w - size::field() - space::icon()).max(1.0);
            row.item(w, |ui| Number::new("fog-takes-light", tip, w).ends([0.0, 8.0]).step(0.01, 2).unit("×").show(ui, &mut body.takes));
            let does = "Hold it down: the picture has this mist without the light in it, until you let go";
            row.item(size::field(), |ui| Tool::new("fog-light-off", Icon::Light, "Without its light", does).key(Bound::None).side(size::field()).show(ui));
            dark = ui.is_item_active();
        });
    });
    if reset {
        body.takes = was.takes;
    }
    dark
}

fn shadows(ui: &Ui, was: &Body, body: &mut Body) {
    let tip = Tip::new("Towards the light", "0 is as bright from every side, and more is brighter where one looks towards the sun or the moon");
    number(ui, "fog-towards-light", tip, was.towards, &mut body.towards, [0.0, 0.9], 0.005, "");
    land::tick(ui, "fog-shafts", "Shadows in it", "from the level", "Walls and trees stand in its light, and it shows as shafts between them", &mut body.shafts);
}

fn glow(ui: &Ui, was: &Body, body: &mut Body) {
    let tip = Tip::new("Its own glow", "The light it gives by itself, over the light that falls on it");
    number(ui, "fog-glow", tip, was.glow, &mut body.glow, [0.0, 4.0], 0.01, "×");
}

impl Hand for Fog {
    fn tool(&self) -> WorldTool {
        WorldTool::Fog
    }

    fn icon(&self) -> Icon {
        Icon::Fog
    }

    fn name(&self) -> &'static str {
        "Fog"
    }

    fn does(&self) -> &'static str {
        "Sets the fog in the air, and lays mist on the ground"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let refusal = cx.app.air_refusal();
        let off = refusal.as_deref();
        if cx.app.mist_off().is_none() {
            places::tools(cx);
        }
        if let Some(was) = cx.app.level_sight() {
            bar::gap(ui);
            bar::word(ui, "You see");
            let tip = Tip::new("You see", "How far off a thing is all but gone in the air. It is the ring in the picture");
            let mut far = was.far;
            let field = Number::new("fog-bar-sight", tip, size::DIAL_ENTRY).step((was.far * 0.004).max(0.02), 0).unit("units").off(off);
            if bar::centred(ui, size::FIELD, || field.show(ui, &mut far)) && far > 0.0 {
                let done = cx.app.set_level_sight(far);
                self.told(done);
            }
        }
        bar::gap(ui);
        let refusal = cx.app.fog_refusal();
        let lies = cx.app.level_mist().is_some();
        if Tool::new("fog-mist-on", Icon::Water, "Mist", "Lays mist over the level's low ground. Again, it is taken away").switch(lies).off(refusal.as_deref()).show(ui) {
            let to = (!lies).then(|| cx.app.usual_mist());
            let done = cx.app.set_level_mist(to);
            self.told(done);
        }
        bar::gap(ui);
        // The picture answers their keys where it has mist in one place.
        let keyed = cx.app.mist_off().is_none();
        for (n, (view, id, icon, name, does, key)) in VIEWS.into_iter().enumerate() {
            if n > 0 {
                bar::next(ui);
            }
            let off = cx.app.as_in_game_off().filter(|_| view == FogView::Game);
            let key = if keyed { Bound::Panel(key) } else { Bound::None };
            if Tool::new(id, icon, name, does).key(key).switch(cx.app.fog_view() == view).off(off).show(ui) {
                let done = cx.app.fog_look_or_all(view);
                self.told(done);
            }
        }
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        let day = Pane::new(DAY, "The day", Icon::Clock, Place::Foot).size(size::FOG_DAY);
        vec![Pane::new("fog", "Fog", Icon::Fog, Place::Right).size(size::RIGHT.0), day]
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == DAY {
            if let Err(why) = self.day.draw(cx, Rows::Fog) {
                cx.app.info(why);
            }
            return;
        }
        let (ui, room) = (cx.ui, cx.room);
        Area::here(ui, room).scroll(ui, "##fog-pane", |body| body.put(|_| self.draw(cx)));
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        if let Some(place) = app.placed_mist() {
            let mut detail = places::kind(place);
            if place.hidden {
                detail.push_str(", hidden");
            } else if app.level_mist().is_some_and(|mist| mist.hidden) {
                detail.push_str(", ground mist hidden");
            }
            return Some((pools::words(&place.id), detail));
        }
        if app.level_mist().is_some_and(|mist| mist.hidden) {
            return Some((places::OVER_ALL.to_owned(), "whole level, hidden".to_owned()));
        }
        if let Some(mist) = app.mist_now() {
            return Some((places::OVER_ALL.to_owned(), format!("whole level, up to {:.2}", mist.height)));
        }
        Some(("The air".to_owned(), sight_words(app)))
    }

    fn status(&self, app: &App) -> Status {
        let name = app.placed_mist().map(|place| pools::words(&place.id))
            .or_else(|| app.level_mist().map(|_| places::OVER_ALL.to_owned()));
        let cells = name.map(|name| Cell {
            id: "fog-scope", words: format!("{name}, this level only"),
            does: "The mist belongs to this level", acts: false,
        }).into_iter().collect();
        if let Some(hint) = places::hint(app) {
            return Status { hint: hint.to_owned(), cells };
        }
        let hint = match (app.level_sight().is_some(), app.mist_now().is_some()) {
            (true, true) => "Drag the ring to set how far you see, and the arrow for how high the mist lies.",
            (true, false) => "Drag the ring to set how far you see.",
            (false, true) => "Drag the arrow for how high the mist lies. The gold arrow is which way it drifts.",
            (false, false) => "Pick air and mist to start from in the Fog pane.",
        };
        Status { hint: hint.to_owned(), cells }
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        (cx.app.fog.trying, cx.app.fog.ringed) = (self.trying.take(), self.ringed.take());
        cx.app.fog.dark = std::mem::take(&mut self.dark);
        cx.app.fog.dark_air = std::mem::take(&mut self.dark_air);
        cx.app.fog.within = self.within.take();
        // What is let go of was one step of Undo.
        if !cx.ui.is_mouse_down(MouseButton::Left) && !cx.ui.is_any_item_active() && cx.app.fog.placing.hold.is_none() {
            cx.app.fog_let_go();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEAR: Ramp = Ramp { colour: [0.2; 3], starts: 5.0, full: 100.0, thickest: 0.6 };

    #[test]
    fn a_dragged_ramp_changes_its_own_fog() {
        let far = Ramp { full: 400.0, ..NEAR };
        let both = Ramps { near: Some(NEAR), beyond: Some(far) };
        let to = Slope { starts: 1.0, full: 9.0, thickest: 0.2 };
        assert_eq!(slopes(&both).iter().map(|(b, s)| (*b, s.full)).collect::<Vec<_>>(), [(false, 100.0), (true, 400.0)]);
        let next = with_slope(&both, true, to);
        assert_eq!((next.near, next.beyond), (Some(NEAR), Some(Ramp { starts: 1.0, full: 9.0, thickest: 0.2, ..far })));
        let alone = Ramps { near: None, beyond: Some(far) };
        assert_eq!(slopes(&alone).len(), 1);
        assert_eq!(with_slope(&alone, true, to).near, None);
    }
}
