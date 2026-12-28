//! The air and the mist of the open level (docs/apps/studio/design/fog.md):
//! what the Fog tool, its handles and the `fog.*` calls change, and the fog
//! document that keeps it in a package
//! (docs/tools/scenario-edit/fog-document.md).
//!
//! ```text
//!  a level of the disc:  its air and its mist ─► the fog document
//!  a map made here:      its air ─► its sky document
//!                        its mist ─► a fog document beside it
//!                                          │
//!            Studio's picture ◄── Veils ◄──┴── either
//! ```
//!
//! Mist has keys by the hour. The game's own tags hold one hour, so where they
//! are what is drawn it is shown and changed at that one ([`App::mist_hour`]).
//!
//! An air is two ramps by distance whichever it is kept in ([`Ramps`]), so
//! one curve and one set of numbers change both.
use std::sync::Arc;

use ::content::fog_doc::{
    self, AirFog, Body, Drift, DriftSheets, FogDoc, LevelAir, LevelFog, LevelMist, MistNow, Patches,
};
#[cfg(feature = "native")]
use ::content::package::{Kind, Maps};
use scenario_edit::edit::Op;
use scenario_edit::{BlockKind, Command};
use key_curves::{Curve, Key, Keyed};
use level_mist::Shown;
use scenario_edit::geometry::Vec3;
use sky_edit::fogs::{self, Ground};
use sky_edit::looks::Look;
use sky_edit::{Fog, Op as SkyOp, Pictures, Plane, Ramp, Ramps, Sheets, Sight, Sky, Standing, Veils, day};
use timeline::host_clock::Instant;

use super::App;
#[cfg(feature = "native")]
use super::environment::level_docs;
use super::environment::level_look::Worn;
use super::day_rows::Kept;
use super::fog_shore::Shore;
use super::mist_places::{Placing, Way};
use super::world_tool::WorldTool;
#[cfg(feature = "native")]
use super::{package_doc, patch_store};
use crate::play::engine::Lighting;
use crate::viewport::fog_tool::Drag;
use crate::viewport::stage::Fogs;

/// Why nothing can be done with no level.
pub(super) const NO_LEVEL: &str = "Open a level first";
/// Why the air of a level cannot be changed that has it from its sky.
#[cfg(feature = "native")]
pub const NO_SKY: &str = "The air of a map made here is part of its sky: give it a sky first, with the Sky tool";
#[cfg(not(feature = "native"))]
pub const NO_SKY: &str = "In the browser a level's air is part of its sky: give it a sky first, with the Sky tool";
/// Why a map with a file of its own has no mist.
#[cfg(feature = "native")]
pub const OWN_FILE: &str = "Fog over a level is kept in a package, and this map is saved as a file of its own";
/// The colour air starts in where nothing gives one, in linear light.
const GREY: [f32; 3] = [0.17, 0.22, 0.27];

/// Where the open level's fog is kept, as [`super::plants::PlantsFile`] has it
/// for its plants.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FogFile {
    pub package: Option<String>,
    /// Why that document is not what is shown. Save leaves it alone.
    pub unread: Option<String>,
}

/// How much of the level's fog is in Studio's picture. The document has all of
/// it under each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FogView {
    #[default]
    All,
    /// Without what the game leaves out ([`App::as_in_game_off`]).
    Game,
    /// Clear air, and no mist.
    Off,
}

impl FogView {
    pub const ALL: [FogView; 3] = [FogView::All, FogView::Game, FogView::Off];

    pub fn id(self) -> &'static str {
        match self {
            FogView::All => "all",
            FogView::Game => "game",
            FogView::Off => "off",
        }
    }
}

/// What the Fog tool keeps between frames.
#[derive(Debug, Default)]
pub struct FogTool {
    /// The fog of the sky document whose numbers are shown, of several.
    pub picked: Option<String>,
    /// A handle of it is held in the picture.
    pub(crate) drag: Option<Drag>,
    /// The mist that stands somewhere: what is picked, held and in hand.
    pub placing: Placing,
    /// What is being dragged and the key its steps join by.
    run: Option<(String, u64)>,
    /// What Studio's picture draws, kept while it is the same.
    haze: Haze,
    /// The line where the mist's top meets the level.
    pub(super) shore: Shore,
    /// The preset that is pointed at: Studio's picture has it, and the level
    /// keeps its own ([`fogs::NAMES`]).
    pub trying: Option<&'static str>,
    /// A distance that is pointed at, for a ring of it in the picture.
    pub ringed: Option<f32>,
    /// How much of it Studio's picture has while the tool is in hand.
    pub view: FogView,
    /// No light falls on the picked mist in Studio's picture.
    pub dark: bool,
    /// None falls on the level's air there.
    pub dark_air: bool,
    /// The mists whose keys are dragged, as they were.
    pub(super) day_held: Vec<Kept>,
    /// The run of a drag of keys of the sky's and of a mist's together
    /// ([`App::environment_run`]).
    pub(super) day_run: Option<u64>,
    /// The change of the wind that took mist along, and when: a drag of it is
    /// one step of Undo.
    wind_run: Option<(u64, Instant)>,
    /// How far one sees in the mist, while the pane's number of it is pointed
    /// at: a ring in the picture.
    pub(crate) within: Option<f32>,
    /// The fog the game's play copy was made with.
    pub(crate) in_play: Option<LevelFog>,
}

/// What Studio's picture draws of a level's own air and mist.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Haze {
    /// Its two fogs in place of the ones it came with, and its mist as
    /// Retail has it; `None` for a level as it came.
    pub veils: Option<Arc<Veils>>,
    /// Its mists as the volumes Evolve draws.
    pub mist: Option<Arc<Shown>>,
}

impl Haze {
    /// Whether the next picture is another though nothing was changed.
    pub fn moves(&self) -> bool {
        self.veils.as_ref().is_some_and(|v| v.moves()) || self.mist.as_ref().is_some_and(|m| m.moves())
    }
}

/// `now` in the memory `had` is in, while it is the same.
fn same<T: PartialEq>(had: Option<Arc<T>>, now: Option<T>) -> Option<Arc<T>> {
    if had.as_deref() == now.as_ref() { had } else { now.map(Arc::new) }
}

/// Whose the air of a level is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// As its own tags have it.
    Level,
    /// The fog document's.
    Document,
    /// The sky document's, of a map made here.
    Sky,
}

impl Whose {
    pub fn id(self) -> &'static str {
        match self {
            Whose::Level => "level",
            Whose::Document => "document",
            Whose::Sky => "sky",
        }
    }
}

/// The air of a level at the hour it stands at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Air {
    pub whose: Whose,
    /// Its colours are in linear light. With neither the air is clear.
    pub ramps: Ramps,
}

/// A linear level as a screen has it, as [`fog_doc`] keeps a colour. The game
/// has no fog brighter than white.
pub(crate) fn shown(c: [f32; 3]) -> [f32; 3] {
    c.map(|v| v.clamp(0.0, 1.0).powf(1.0 / 2.2))
}

fn kept(ramp: Ramp) -> AirFog {
    let starts = ramp.starts.max(0.0);
    AirFog {
        colour: shown(ramp.colour),
        starts,
        full: ramp.full.max(starts + 0.01),
        thickest: ramp.thickest.clamp(0.0, 1.0),
    }
}

/// The wind of `sky` as it blows at noon, without its gusts: its way, and how
/// fast it goes. Mist takes one wind all day, whatever hour the level is at.
fn wind_of(sky: &Sky) -> [f32; 2] {
    [&sky.wind.towards, &sky.wind.speed].map(|number| day::at(number, 12.0))
}

/// The air `sky` has at the hour it starts at.
fn air_of(sky: &Sky) -> Ramps {
    let hour = sky.day.hour(0.0);
    let horizon = sky.drawn(hour, 0.0, Pictures::default()).map_or(GREY, |now| now.light().horizon);
    sky.fog.first().map_or_else(Ramps::default, |fog| fog.ramps_at(hour, horizon))
}

fn ramp(fog: &AirFog) -> Ramp {
    Ramp { colour: fog_doc::linear(fog.colour), starts: fog.starts, full: fog.full, thickest: fog.thickest }
}

/// [`shown`] of a colour with its keys.
fn shown_all_day(colour: &Keyed<[f32; 3]>) -> Keyed<[f32; 3]> {
    let Some(curve) = colour.curve() else { return shown(colour.at(0.0)).into() };
    let keys = curve.keys().iter().map(|k| Key::eased(k.at, shown(k.value), k.ease)).collect();
    Curve::new(keys).map_or_else(|_| shown(colour.at(0.0)).into(), Keyed::Curve)
}

/// The level's mist as a plane of it is drawn.
fn plane(mist: &MistNow) -> Plane {
    let sheets = mist.sheets.as_ref().map(|s| Sheets { amount: s.amount, far: s.far, speed: s.speed });
    Plane {
        height: mist.height,
        colour: fog_doc::linear(mist.colour),
        thickest: mist.thickest,
        sight: mist.sight,
        deep: mist.deep,
        sheets,
    }
}

/// What goes by in a preset's mist.
fn body(moves: fogs::Moves) -> Body {
    Body {
        glow: moves.glow,
        takes: moves.takes,
        patches: Patches { torn: moves.torn, size: moves.size, seed: 0 },
        drift: Drift { towards: moves.towards, speed: moves.speed, wind: None },
        ..Body::default()
    }
}

/// A preset's mist, whose sheets have the look of `like`: one of the map's own
/// drifting fogs, or there are none.
fn laid(mist: fogs::Daily, like: Option<String>) -> LevelMist {
    let sheets = mist.sheets.zip(like);
    LevelMist {
        hidden: false,
        colour: shown_all_day(&mist.colour),
        height: mist.height,
        thickest: mist.thickest,
        sight: mist.sight,
        amount: mist.amount,
        deep: mist.deep,
        sheets: sheets.map(|(s, like)| DriftSheets { like, amount: s.amount, far: s.far, speed: s.speed }),
        body: body(mist.moves),
    }
}

/// Why what only a volume of mist shows is not offered under a lighting;
/// `None` where it is.
fn no_volumes(lighting: Lighting) -> Option<&'static str> {
    (lighting != Lighting::Dynamic).then_some("Evolve's lighting shows it, and the level is lit as Retail")
}

/// The native game draws no volume of mist on a map of the disc:
/// `crates/apps/boot/src/packages.rs`, `at_boot`, does not call
/// `game::level_mist::install_packaged` (the lines are in
/// docs/engine/native-render/post/mist.md, "From the fog document"). When it
/// does, make this `false`: all Studio says of it goes. The browser's game
/// makes the call.
const GAME_SKIPS_THE_DISCS: bool = cfg!(feature = "native");

/// What Studio says of a placed mist while that is so.
pub const NOT_ON_THE_DISCS: &str = "The game doesn't draw this on the disc's own maps yet. Maps made here do.";

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The game leaves out this level's volumes of mist, which Studio's own
    /// picture draws.
    pub fn game_skips_volumes(&self) -> bool {
        GAME_SKIPS_THE_DISCS && self.volumes_off().is_none() && !self.fog_in_sky()
    }

    /// Why what only a volume of mist shows is not offered; `None` where it
    /// is.
    pub fn volumes_off(&self) -> Option<&'static str> {
        no_volumes(self.pairing.engine.lighting_shown())
    }

    /// Why there is nothing for "As in game" to leave out; `None` where the
    /// game shows other mist than Studio's picture.
    pub fn as_in_game_off(&self) -> Option<&'static str> {
        let differs = self.game_skips_volumes() || self.mist_waits_for_build();
        (!differs).then_some("The game shows all of it, as the picture here does")
    }

    /// Has so much of the fog in the picture while the Fog tool is in hand.
    pub fn fog_look(&mut self, view: FogView) -> Result<(), String> {
        if view == FogView::Game && let Some(why) = self.as_in_game_off() {
            return Err(why.to_owned());
        }
        self.fog.view = view;
        Ok(())
    }

    /// The same as a switch: `view`, or all of it where that is what is shown.
    pub fn fog_look_or_all(&mut self, view: FogView) -> Result<(), String> {
        let on = self.fog.view == view && (view != FogView::Game || self.as_in_game_off().is_none());
        self.fog_look(if on { FogView::All } else { view })
    }

    /// How much of the fog the picture has. The switches are the Fog tool's,
    /// so without it in hand that is all of it.
    pub fn fog_view(&self) -> FogView {
        match self.fog.view {
            _ if self.world_tool() != WorldTool::Fog => FogView::All,
            FogView::Game if self.as_in_game_off().is_some() => FogView::All,
            view => view,
        }
    }

    /// Volumes of mist are in Studio's picture.
    fn volumes_drawn(&self) -> bool {
        self.volumes_off().is_none() && !(self.fog_view() == FogView::Game && self.game_skips_volumes())
    }

    /// The fog the picture is of: the level's, or what the game has of a map
    /// made here until that is built again.
    fn fog_shown(&self) -> Option<&LevelFog> {
        if self.fog_view() == FogView::Game && self.mist_waits_for_build() {
            return self.pairing.environment.own.built_mist();
        }
        self.session.fog()
    }

    /// The air is the sky document's: the level is a map made here, whose mist
    /// is in a document of its own beside it. In the browser every level's is.
    pub fn fog_in_sky(&self) -> bool {
        cfg!(not(feature = "native")) || self.pairing.environment.own.made_here()
    }

    /// Why the level's mist cannot be changed, and its air where that is not
    /// its sky's.
    pub fn fog_refusal(&self) -> Option<String> {
        if !self.session.is_open() {
            return Some(NO_LEVEL.into());
        }
        self.fog_file_refusal()
    }

    /// [`Self::fog_refusal`] of an open level: the document the page keeps
    /// for it did not open.
    #[cfg(not(feature = "native"))]
    fn fog_file_refusal(&self) -> Option<String> {
        let why = self.pairing.environment.own.mist_unread()?;
        Some(format!("The fog kept for this level did not open ({why}), and a change would replace it"))
    }

    /// [`Self::fog_refusal`] of an open level, by where a save puts it.
    #[cfg(feature = "native")]
    fn fog_file_refusal(&self) -> Option<String> {
        if !self.fog_in_sky() && !self.kept_in_package() {
            return Some(OWN_FILE.into());
        }
        let file = &self.level_file.fog;
        let why = file.unread.as_ref()?;
        Some(format!(
            "{} has fog for this level that did not open ({why}), and saving would replace it",
            file.package.as_deref().unwrap_or("a package")
        ))
    }

    /// Why the level's air cannot be changed.
    pub fn air_refusal(&self) -> Option<String> {
        match self.fog_in_sky() {
            true if self.level_sky().is_some() => None,
            true => Some(NO_SKY.into()),
            false => self.fog_refusal(),
        }
    }

    /// The hour the level's sky stands at.
    pub fn fog_hour(&self) -> f32 {
        self.pairing.environment.hour_now(Instant::now()).rem_euclid(24.0)
    }

    /// The one hour the game's own tags have mist for: a map made here is
    /// built for the hour its sky starts at, and a map of the disc for the
    /// hour there is most of it.
    pub fn tag_hour(&self) -> f32 {
        if self.pairing.environment.own.made_here() {
            return self.level_sky().map_or(starter_map::fog::NOON, |sky| sky.day.hour(0.0));
        }
        self.level_mist().map_or_else(|| self.fog_hour(), LevelMist::fullest)
    }

    /// The hour the level's mist is shown and changed at: the sky's where
    /// volumes draw it, which go by the hour, and else the tags'.
    pub fn mist_hour(&self) -> f32 {
        let hour = match self.volumes_off() {
            Some(_) => self.tag_hour(),
            None => self.fog_hour(),
        };
        // As a key's hour is written.
        (hour * 100.0).round() / 100.0
    }

    /// The colour low over the horizon, which fog of the sky's colour has.
    fn horizon(&self) -> [f32; 3] {
        let sky = self.level_sky_now(Some(self.fog_hour())).map(|now| now.light().horizon);
        let own = || self.tag_air().near.map(|r| r.colour);
        sky.or_else(own).unwrap_or(GREY)
    }

    /// The fog of the sky document that is shown: the picked one, or the first.
    pub fn sky_fog(&self) -> Option<&Fog> {
        let all = &self.level_sky()?.fog;
        let picked = self.fog.picked.as_ref().and_then(|id| all.iter().find(|f| &f.id == id));
        picked.or(all.first())
    }

    /// The two fogs of the sky tag the level came with.
    fn tag_air(&self) -> Ramps {
        let Some(scene) = self.session.scene() else { return Ramps::default() };
        let one = |f: &scenario_edit::scene::Fog| Ramp {
            colour: fog_doc::linear(f.color),
            starts: f.start,
            full: f.opaque.max(f.start + 0.01),
            thickest: f.density,
        };
        let [near, beyond] = &scene.atmosphere.sky_fog;
        Ramps { near: near.as_ref().map(one), beyond: beyond.as_ref().map(one) }
    }

    /// The level's air.
    pub fn level_air(&self) -> Air {
        if self.fog_in_sky() && self.level_sky().is_some() {
            let ramps = self.sky_fog().map(|f| f.ramps_at(self.fog_hour(), self.horizon()));
            return Air { whose: Whose::Sky, ramps: ramps.unwrap_or_default() };
        }
        match self.session.fog().and_then(|f| f.air.as_ref()) {
            Some(air) => {
                let [near, beyond] = air.lit();
                let ramps = Ramps { near: near.as_ref().map(ramp), beyond: beyond.as_ref().map(ramp) };
                Air { whose: Whose::Document, ramps }
            }
            None => Air { whose: Whose::Level, ramps: self.tag_air() },
        }
    }

    /// How much of the light the level's air gives back, 0 to 1, where that is
    /// not a number of its sky's.
    pub fn air_takes(&self) -> Option<f32> {
        if self.fog_in_sky() {
            return None;
        }
        Some(self.session.fog().and_then(|f| f.air.as_ref()).map_or(1.0, |air| air.takes))
    }

    /// The level's air gives back so much of the light that falls on it. Air
    /// the level came with is its own from then on.
    pub fn set_air_takes(&mut self, takes: f32) -> Result<(), String> {
        if let Some(why) = self.air_refusal() {
            return Err(why);
        }
        if self.air_takes().is_none() {
            return Err("The air of a map made here is its sky's: its fog there has this number".into());
        }
        let came = self.tag_air();
        self.fog_edit("the air", |fog| {
            let own = || LevelAir { near: came.near.map(kept), beyond: came.beyond.map(kept), ..LevelAir::default() };
            fog.air.get_or_insert_with(own).takes = takes.clamp(0.0, 1.0);
        })
    }

    /// How far one sees through the level's air; `None` when it is clear.
    pub fn level_sight(&self) -> Option<Sight> {
        self.level_air().ramps.sight()
    }

    /// The mist that lies over the whole level.
    pub fn level_mist(&self) -> Option<&LevelMist> {
        self.session.fog()?.mist.as_ref()
    }

    /// It as it lies at [`Self::mist_hour`]; `None` while there is none.
    pub fn mist_now(&self) -> Option<MistNow> {
        self.level_mist()?.at(self.mist_hour())
    }

    /// The built map has another mist than the level: a map made here takes
    /// what is laid over it when it is built.
    pub fn mist_waits_for_build(&self) -> bool {
        let own = &self.pairing.environment.own;
        let now = self.session.fog().filter(|fog| !fog.is_empty());
        own.made_here() && own.built_mist() != now
    }

    /// The key steps of `what` join by while it is dragged.
    pub(super) fn fog_run(&mut self, what: &str) -> u64 {
        if let Some((held, key)) = &self.fog.run
            && held == what
        {
            return *key;
        }
        let key = self.session.new_key();
        self.fog.run = Some((what.to_owned(), key));
        key
    }

    /// Nothing is dragged any more: the next change is a step of its own.
    pub fn fog_let_go(&mut self) {
        self.fog.run = None;
    }

    /// Changes the fog document. Changes of one `what` are one step of Undo
    /// until [`Self::fog_let_go`].
    pub(super) fn fog_edit(&mut self, what: &str, edit: impl FnOnce(&mut LevelFog)) -> Result<(), String> {
        if let Some(why) = self.fog_refusal() {
            return Err(why);
        }
        let now = self.session.fog().ok_or(NO_LEVEL)?;
        let mut next = now.clone();
        edit(&mut next);
        if let Some([towards, speed]) = self.level_wind() {
            next.blow(towards, speed);
        }
        let next = next.rounded();
        if next == *now {
            return Ok(());
        }
        if let Some(since) = self.mist_before(now) {
            self.fog.placing.since = Some(since);
        }
        let merge = Some(self.fog_run(what));
        // One undo order with the tags' steps (`app::map_undo`).
        self.session.share_steps(self.tags.step_clock());
        let command = Command { label: format!("Change {what}"), ops: vec![Op::Fog(next)], merge };
        self.session.apply(command).map_err(|e| e.to_string())
    }

    /// The way the level's wind goes and how fast, as mist takes it. `None`
    /// for a level with no sky of its own.
    pub fn level_wind(&self) -> Option<[f32; 2]> {
        self.level_sky().map(wind_of)
    }

    /// The level's fog after `ops` of its sky, where they change the wind some
    /// of its mist goes with.
    pub(super) fn fog_in_new_wind(&self, ops: &[SkyOp]) -> Option<LevelFog> {
        let fog = self.session.fog().filter(|fog| fog.takes_wind())?;
        let sky = self.level_sky()?;
        let mut next = sky.clone();
        for op in ops {
            next.apply(op).ok()?;
        }
        let [towards, speed] = wind_of(&next);
        let mut to = fog.clone();
        to.blow(towards, speed);
        let to = to.rounded();
        (to != *fog).then_some(to)
    }

    /// Does `ops` of the sky with the mist that goes along in its wind, `fog`.
    pub(super) fn wind_change(&mut self, ops: &[SkyOp], fog: LevelFog) -> Result<(), String> {
        let now = Instant::now();
        let run = match self.fog.wind_run {
            Some((run, at)) if now.duration_since(at) < super::environment_undo::MERGE => run,
            _ => self.environment_run(),
        };
        self.fog.wind_run = Some((run, now));
        self.level_fog_change(run, ops, fog)
    }

    /// Gives the level this air, in place of its own or of what it has. With
    /// neither ramp it is clear.
    pub fn set_level_air(&mut self, to: Ramps) -> Result<(), String> {
        if let Some(why) = self.air_refusal() {
            return Err(why);
        }
        if !self.fog_in_sky() {
            return self.fog_edit("the air", |fog| {
                let was = fog.air.take().unwrap_or_default();
                let [near, beyond] = was.lit();
                // A ramp has its colour in the light it takes. One that did
                // not change stays as the document has it.
                let one = |to: Option<Ramp>, lit: Option<AirFog>, held: Option<AirFog>| {
                    to.map(|to| {
                        let same = lit.zip(held).filter(|(lit, _)| ramp(lit).colour == to.colour).map(|(_, held)| held.colour);
                        let unlit = if was.takes > 0.0 { to.colour.map(|c| c / was.takes) } else { to.colour };
                        let fog = kept(Ramp { colour: unlit, ..to });
                        AirFog { colour: same.unwrap_or(fog.colour), ..fog }
                    })
                };
                fog.air = Some(LevelAir {
                    near: one(to.near, near, was.near.clone()),
                    beyond: one(to.beyond, beyond, was.beyond.clone()),
                    ..was
                });
            });
        }
        let clear = to.near.is_none() && to.beyond.is_none();
        let (hour, horizon) = (self.fog_hour(), self.horizon());
        let op = match self.sky_fog() {
            None if clear => return Ok(()),
            Some(fog) if clear => SkyOp::Remove { id: fog.id.clone() },
            Some(fog) => {
                let fog = fog.with_ramps(hour, horizon, &to).map_err(|e| e.to_string())?;
                SkyOp::PutFog { fog, at: None }
            }
            None => {
                let id = self.level_sky().ok_or(NO_SKY)?.new_id("fog");
                let fog = Fog::everywhere(id, 40.0, 700.0, 0.5);
                let fog = fog.with_ramps(hour, horizon, &to).map_err(|e| e.to_string())?;
                SkyOp::PutFog { fog, at: Some(0) }
            }
        };
        self.level_sky_edit(&op)
    }

    /// Air to start from: thin near one, and half of what is far off.
    pub fn usual_air(&self) -> Ramps {
        let near = Ramp { colour: self.horizon(), starts: 40.0, full: 700.0, thickest: 0.55 };
        Ramps { near: Some(near), beyond: None }
    }

    /// The level has the air it came with again.
    pub fn drop_level_air(&mut self) -> Result<(), String> {
        if self.fog_in_sky() {
            return Err("The air of a map made here is its sky's: take the fog out of it".into());
        }
        self.fog_edit("the air", |fog| fog.air = None)
    }

    /// Puts the air's distances where one sees `far` world units.
    pub fn set_level_sight(&mut self, far: f32) -> Result<(), String> {
        let ramps = self.level_air().ramps;
        let was = ramps.sight().ok_or("The air is clear: give the level some first")?;
        if !far.is_finite() || far <= 0.0 {
            return Err(format!("{far} is no distance"));
        }
        self.set_level_air(ramps.stretched(far / was.far))
    }

    /// Lays this mist over the level, or takes what there is away.
    pub fn set_level_mist(&mut self, to: Option<LevelMist>) -> Result<(), String> {
        self.fog_edit("the mist", |fog| fog.mist = to)
    }

    /// Mist to start from, on this level's ground.
    pub fn usual_mist(&self) -> LevelMist {
        let plane = Plane::over(self.fog_ground().low);
        LevelMist {
            hidden: false,
            height: plane.height.into(),
            colour: shown(plane.colour).into(),
            thickest: plane.thickest,
            sight: plane.sight.into(),
            amount: 1.0.into(),
            deep: plane.deep,
            sheets: None,
            body: body(fogs::Moves { torn: 0.35, size: 8.0, towards: 0.0, speed: 0.25, glow: 0.0, takes: 1.0 }),
        }
    }

    /// The look of the sheets that can drift in the mist here: the map's own.
    pub fn drifting_fogs(&self) -> Vec<String> {
        self.session.scenario().map_or_else(Vec::new, |s| s.drifting_fogs())
    }

    /// How low and how high the ground is that people stand on: where players
    /// start, or where anything is.
    pub fn fog_ground(&self) -> Ground {
        let range = |only: Option<BlockKind>| {
            let marks = self.session.markers().iter().filter(|m| only.is_none_or(|kind| m.block == kind));
            marks.map(|m| m.position[2]).filter(|z| z.is_finite()).fold(None, |ends: Option<Ground>, z| {
                let was = ends.unwrap_or(Ground { low: z, high: z });
                Some(Ground { low: was.low.min(z), high: was.high.max(z) })
            })
        };
        range(Some(BlockKind::StartingLocations)).or_else(|| range(None)).unwrap_or_else(|| {
            let z = self.session.camera().target[2];
            Ground { low: z, high: z }
        })
    }

    /// Gives the level a preset's air and mist ([`fogs::NAMES`]), as one step
    /// of Undo.
    pub fn fog_preset(&mut self, name: &str) -> Result<(), String> {
        if let Some(why) = self.air_refusal().or_else(|| self.fog_refusal()) {
            return Err(why);
        }
        self.fog_let_go();
        let mist = fogs::mist(name, &self.fog_ground()).map_err(|e| e.to_string())?;
        let mist = laid(mist, self.drifting_fogs().into_iter().next());
        if self.fog_in_sky() {
            let ops = fogs::give(self.level_sky().ok_or(NO_SKY)?, name).map_err(|e| e.to_string())?;
            let fog = LevelFog { mist: Some(mist), ..self.session.fog().cloned().ok_or(NO_LEVEL)? };
            return self.level_fog_change(self.environment_run(), &ops, fog.rounded());
        }
        let air = fogs::air(name).map_err(|e| e.to_string())?.ramps_at(self.fog_hour(), self.horizon());
        let done = self.fog_edit("the fog", |fog| {
            let shafts = fog.air.as_ref().is_some_and(|a| a.shafts);
            fog.air = Some(LevelAir { near: air.near.map(kept), beyond: air.beyond.map(kept), shafts, ..LevelAir::default() });
            fog.mist = Some(mist);
        });
        self.fog_let_go();
        done
    }

    /// The fog a ready-made look with the sky `sky` gives the level. The
    /// mists that were placed stay.
    pub(super) fn fog_of_look(&self, look: &Look, sky: &Sky) -> Result<LevelFog, String> {
        let now = self.session.fog().cloned().ok_or(NO_LEVEL)?;
        let like = self.drifting_fogs().into_iter().next();
        let mist = look.mist(&self.fog_ground()).map_err(|e| e.to_string())?.map(|mist| laid(mist, like));
        // The sky has the air there.
        let air = if self.fog_in_sky() {
            now.air
        } else {
            let shafts = now.air.as_ref().is_some_and(|a| a.shafts);
            let air = air_of(sky);
            Some(LevelAir { near: air.near.map(kept), beyond: air.beyond.map(kept), shafts, ..LevelAir::default() })
        };
        let [towards, speed] = wind_of(sky);
        let mut fog = LevelFog { air, mist, ..now };
        fog.blow(towards, speed);
        Ok(fog.rounded())
    }

    /// The fog a level has under the weather of `sky`: the mist of its own
    /// stays. `air` and `wind` say which of them the weather sets.
    pub(super) fn fog_of_weather(&self, sky: &Sky, air: bool, wind: bool) -> Result<LevelFog, String> {
        let mut fog = self.session.fog().cloned().ok_or(NO_LEVEL)?;
        if air && !self.fog_in_sky() {
            let shafts = fog.air.as_ref().is_some_and(|a| a.shafts);
            let of = air_of(sky);
            fog.air = Some(LevelAir { near: of.near.map(kept), beyond: of.beyond.map(kept), shafts, ..LevelAir::default() });
        }
        if wind {
            let [towards, speed] = wind_of(sky);
            fog.blow(towards, speed);
        }
        Ok(fog.rounded())
    }

    /// The level's mist is as `look` has it.
    pub(super) fn fog_is_of(&self, look: &Look) -> bool {
        let made = self.level_sky().and_then(|sky| self.fog_of_look(look, sky).ok());
        made.is_some_and(|fog| self.session.fog().is_some_and(|now| now.mist == fog.mist))
    }

    /// What Studio's picture draws in place of the level's own air, and the
    /// mist over it: as volumes where the game draws those, or as the plane
    /// its own fog has.
    pub(crate) fn level_haze(&mut self) -> Haze {
        let trying = self.fog.trying.filter(|_| self.world_tool() == WorldTool::Fog);
        let look = self.pairing.environment.own.look();
        let tried = trying.and_then(|name| self.haze_of(name)).or_else(|| self.haze_of_look(look?));
        // Air that is the document's and has no fog in it is clear.
        let clear = || (Some(Veils { by_depth: true, ..Veils::default() }), None);
        let now = || if self.fog_view() == FogView::Off { clear() } else { (self.veils_now(), self.volumes_now()) };
        let (veils, mist) = tried.unwrap_or_else(now);
        let had = std::mem::take(&mut self.fog.haze);
        self.fog.haze = Haze { veils: same(had.veils, veils), mist: same(had.mist, mist) };
        self.fog.haze.clone()
    }

    /// What the picture would be with a preset's air and mist in the level.
    fn haze_of(&self, name: &str) -> Option<(Option<Veils>, Option<Shown>)> {
        let mist = laid(fogs::mist(name, &self.fog_ground()).ok()?, None);
        let ramps = fogs::air(name).ok()?.ramps_at(self.fog_hour(), self.horizon());
        let volumes = self.volumes_drawn();
        // The game's own tags would have it at its own hour, not at the one
        // of the mist that is there.
        let hour = if volumes || self.pairing.environment.own.made_here() { self.mist_hour() } else { mist.fullest() };
        let plane = mist.at(hour).filter(|_| !volumes).map(|m| plane(&m).veil());
        let veils = Veils { airs: Standing::built(ramps).into_iter().collect(), mists: plane.into_iter().collect(), by_depth: true, air_is_drawn: false };
        let places = self.placed_mists().to_vec();
        let shown = volumes.then(|| Shown { fog: LevelFog { air: None, mist: Some(mist), places }, hour });
        Some((Some(veils), shown))
    }

    /// What the picture has of a ready-made look that is pointed at: its mist
    /// as volumes, as the lighting it is given with has them.
    fn haze_of_look(&self, worn: &Worn) -> Option<(Option<Veils>, Option<Shown>)> {
        let fog = match worn.look {
            Some(look) => self.fog_of_look(look, &worn.sky),
            None => self.fog_of_weather(&worn.sky, true, true),
        };
        let fog = fog.ok()?;
        let veils = Veils { airs: Standing::built(air_of(&worn.sky)).into_iter().collect(), by_depth: true, ..Veils::default() };
        let volumes = fog.mist.is_some() || !fog.places.is_empty();
        let shown = volumes.then(|| Shown { fog: LevelFog { air: None, ..fog }, hour: worn.sky.day.hour(0.0) });
        Some((Some(veils), shown))
    }

    fn volumes_now(&self) -> Option<Shown> {
        if !self.volumes_drawn() {
            return None;
        }
        let fog = self.fog_shown().filter(|f| f.mist.is_some() || !f.places.is_empty())?;
        let mut fog = LevelFog { air: None, ..fog.clone() };
        if self.fog.dark && self.world_tool() == WorldTool::Fog {
            let body = match &self.fog.placing.picked {
                Some(id) => fog.places.iter_mut().find(|p| p.id == *id).map(|p| &mut p.body),
                None => fog.mist.as_mut().map(|m| &mut m.body),
            };
            if let Some(body) = body {
                body.takes = 0.0;
            }
        }
        Some(Shown { fog, hour: self.mist_hour() })
    }

    fn veils_now(&self) -> Option<Veils> {
        let dark = self.fog.dark_air && self.world_tool() == WorldTool::Fog;
        let veils = self.veils_lit(dark)?;
        if !dark {
            return Some(veils);
        }
        // Air no light falls on is black, and hides as much.
        let airs = veils.airs.into_iter().map(|air| Standing {
            near: Ramp { colour: [0.0; 3], ..air.near },
            beyond: air.beyond.map(|b| Ramp { colour: [0.0; 3], ..b }),
            heights: None,
            ..air
        });
        Some(Veils { airs: airs.collect(), ..veils })
    }

    /// `own_air` asks for the air though it is as the level came, which the
    /// picture has without it.
    fn veils_lit(&self, own_air: bool) -> Option<Veils> {
        // Where the game has no volumes it has the mist flat, at one hour.
        let at = if self.volumes_off().is_some() { self.mist_hour() } else { self.tag_hour() };
        let flat = self.fog_shown().filter(|_| !self.volumes_drawn()).and_then(|f| f.mist.as_ref()?.at(at));
        let plane = flat.map(|m| plane(&m).veil());
        let mists: Vec<_> = plane.into_iter().collect();
        if let Some(built) = self.pairing.environment.own.built_air().filter(|_| self.fog_in_sky()) {
            return Some(Veils { mists, ..built.clone() });
        }
        let Air { whose, ramps } = self.level_air();
        let own = whose != Whose::Document;
        if own && mists.is_empty() && !own_air {
            return None;
        }
        Some(Veils { airs: Standing::built(ramps).into_iter().collect(), mists, by_depth: true, air_is_drawn: own && !own_air })
    }

    /// Whether the fog is another than the game's play copy has.
    #[cfg(feature = "native")]
    pub fn fog_changed_in_play(&self) -> bool {
        self.fog.in_play.as_ref().is_some_and(|had| self.session.fog().is_some_and(|now| now != had))
    }

    /// Gives the map just opened the fog the enabled packages have for it.
    #[cfg(feature = "native")]
    pub(super) fn open_fog_item(&mut self) {
        let Some(map) = self.session.map_name().map(str::to_owned) else { return };
        let mut docs = self.level_items(&map, Kind::Fog).into_iter();
        let Some((pkg, text)) = docs.next() else { return };
        let read =
            text.and_then(|t| FogDoc::parse(&t)).and_then(|d| self.session.open_fog(&d).map_err(|e| e.to_string()));
        match &read {
            Ok(()) => self.info(format!("{map}: the fog saved in {pkg}")),
            Err(why) => {
                self.notice(format!("{map}: the fog saved in {pkg} is not shown ({why}). Save leaves it as it is"))
            }
        }
        self.level_file.fog = FogFile { package: Some(pkg.clone()), unread: read.err() };
        for (other, _) in docs {
            self.notice(format!("{map}: {other} also has fog for it. A map takes one document, so {pkg}'s is used"));
        }
    }

    /// Gives the map just opened, one made here, the mist its package keeps.
    #[cfg(feature = "native")]
    pub(super) fn open_made_mist(&mut self) {
        let Some(sources) = level_docs::made_sources(self) else { return };
        let read = FogDoc::made_here(&sources).and_then(|doc| match doc {
            Some(doc) => self.session.open_fog(&doc).map_err(|e| e.to_string()),
            None => Ok(()),
        });
        if let Err(why) = &read {
            self.notice(format!("The mist of this map is not shown ({why}). Mend the file or take it away, then open the map again"));
        }
        self.level_file.fog = FogFile { package: self.opened_package().map(str::to_owned), unread: read.err() };
        level_docs::mist_opened(self);
    }

    /// Save the open level's fog: in the package that has it, else in
    /// `target`. Answers what to say of it; none when there was nothing to
    /// write.
    #[cfg(feature = "native")]
    pub(super) fn save_fog(&mut self, target: &str) -> Result<Option<String>, String> {
        if self.fog_in_sky() {
            // It is written as it is changed (`level_docs`).
            return Ok(None);
        }
        let map = self.session.map_name().ok_or("no map is open")?.to_owned();
        let doc = self.session.fog_doc().map_err(|e| format!("the fog ({e})"))?;
        let home = self.level_file.fog.package.clone();
        if home.is_none() {
            if doc.is_none() {
                return Ok(None);
            }
            if let Some((other, _)) = self.level_items(&map, Kind::Fog).first() {
                return Err(format!(
                    "the fog: {other} already has some for {map}, which is not what is shown. Open {map} again to change it"
                ));
            }
        }
        if self.level_file.fog.unread.is_some() {
            // Nothing could be changed over a document that did not open.
            return Ok(None);
        }
        let pkg = home.unwrap_or_else(|| target.to_owned());
        let some = doc.is_some();
        let text = doc.map(|d| d.to_toml()).transpose()?.unwrap_or_default();
        let data = self.data_root();
        if pkg == patch_store::SCRATCH {
            package_doc::ensure_unsorted(&data).map_err(|e| e.to_string())?;
        }
        let maps = Maps::Names(vec![map.clone()]);
        let changed = package_doc::put_item_file(&data, &pkg, Kind::Fog, &fog_doc::file(&map), maps, &text)
            .map_err(|e| format!("the fog ({e})"))?;
        self.level_file.fog.package = some.then(|| pkg.clone());
        if !changed {
            return Ok(None);
        }
        self.packages_changed();
        Ok(Some(if some { format!("saved {map}'s fog in {pkg}") } else { format!("took {map}'s fog out of {pkg}") }))
    }
}

/// The two handles in the picture ([`crate::viewport::fog_tool`]). They stand
/// down for a mist that stands somewhere, and for what is in hand to make one.
impl Fogs for App {
    fn mist_height(&self) -> Option<f32> {
        let placing = &self.fog.placing;
        let free = placing.way == Way::Air
            && placing.brush.is_none()
            && placing.outline.is_empty()
            && self.placed_mist().is_none();
        self.mist_now().filter(|_| free || self.mist_off().is_some()).map(|m| m.height)
    }

    fn set_mist_height(&mut self, z: f32) {
        let hour = self.mist_hour();
        if let Some(mist) = self.level_mist().cloned()
            && let Some(height) = day::turned(&mist.height, hour, z)
        {
            let done = self.set_level_mist(Some(LevelMist { height, ..mist }));
            self.fog_said(done);
        }
    }

    fn sight(&self) -> Option<f32> {
        let placing = &self.fog.placing;
        let free = placing.brush.is_none() && placing.way == Way::Air;
        self.level_sight().filter(|_| free || self.mist_off().is_some()).map(|s| s.far)
    }

    fn set_sight(&mut self, far: f32) {
        let done = self.set_level_sight(far);
        self.fog_said(done);
    }

    fn ringed(&self) -> Option<f32> {
        self.fog.ringed
    }

    fn within(&self) -> Option<(Option<Vec3>, f32)> {
        let middle = self.placed_mist().map(|place| {
            let [x, y] = place.shape.middle();
            let under = place.ground.as_ref().map_or(0.0, |g| g.at([0.5; 2]));
            [x, y, place.heights(self.mist_hour())[0] + under]
        });
        self.fog.within.map(|far| (self.fog.placing.last.or(middle), far))
    }

    fn drift(&self) -> Option<(Option<Vec3>, Drift)> {
        if self.mist_off().is_some() || self.fog.placing.brush.is_some() {
            return None;
        }
        // An even mist has no patches to move.
        let moves = |body: &Body| (body.patches.torn > 0.0).then_some(body.drift);
        if let Some(place) = self.placed_mist() {
            let at = place.shape.middle();
            let under = place.ground.as_ref().map_or(0.0, |g| g.at([0.5; 2]));
            let z = place.heights(self.mist_hour())[0] + under;
            return moves(&place.body).filter(|_| !place.keeps_out).map(|drift| (Some([at[0], at[1], z]), drift));
        }
        // It stands down with the arrow of its height.
        self.mist_height()?;
        moves(&self.level_mist()?.body).map(|drift| (None, drift))
    }

    fn set_drift(&mut self, drift: Drift) {
        let done = if let Some(mut place) = self.placed_mist().cloned() {
            place.body.drift = drift;
            self.mist_put(place)
        } else if let Some(mut mist) = self.level_mist().cloned() {
            mist.body.drift = drift;
            self.set_level_mist(Some(mist))
        } else {
            Ok(())
        };
        self.fog_said(done);
    }

    fn shore(&mut self, eye: Vec3) -> Arc<Vec<[Vec3; 2]>> {
        self.mist_shore(eye)
    }

    fn under(&mut self, at: [f32; 2], near: f32) -> Option<f32> {
        self.mist_ground(at, near)
    }

    fn held(&self) -> Option<Drag> {
        self.fog.drag
    }

    fn hold(&mut self, drag: Option<Drag>) {
        self.fog_let_go();
        let why = match drag {
            Some(Drag::Height { .. } | Drag::Drift { .. }) => self.fog_refusal(),
            Some(Drag::Sight { .. }) => self.air_refusal(),
            None => None,
        };
        self.fog.drag = drag.filter(|_| why.is_none());
        self.fog_said(why.map_or(Ok(()), Err));
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Says why a handle did nothing, and lets go of it.
    pub(super) fn fog_said(&mut self, done: Result<(), String>) {
        if let Err(why) = done {
            self.fog.drag = None;
            self.fog.placing.hold = None;
            self.error(why);
        }
    }
}

#[cfg(test)]
#[path = "level_fog_tests.rs"]
mod tests;
