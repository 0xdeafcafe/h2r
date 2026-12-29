//! What lies round the open level and on it in its picture in the browser
//! (docs/apps/studio-web/viewport-desk.md, "The level's sky, decals and
//! plants"): its sky model, its fog, the decals its structures place and the
//! plants it ships with, by the layers `level-view` draws them by. One of them
//! is read at a time.
//!
//! ```text
//!  level_art: its colours ─> fog ─> sky
//!  level_art: its last ────────────────> decals ─> plants
//! ```

use std::sync::{Arc, Mutex};

use level_view::decals::Decals;
use level_view::fog::{Fog, Haze};
use level_view::plants::Plants;
use level_view::scene::{Files, Sky, Tables};
use map::TagId;
use native_render::program::ViewFog;
use scenario_edit::native_view::materials::fog_ramp;
use scenario_edit::render::AtmosphereUniforms;
use scenario_edit::scene::{self, Atmosphere};

use super::App;
use super::art_reads::{Got, READING, is_reading};

/// What of it is loaded.
#[derive(Clone, Default)]
pub(crate) struct Scenery {
    pub(crate) sky: Option<Arc<Mutex<Sky>>>,
    /// The haze over the whole picture, and the fog its surfaces take.
    pub(crate) fog: Option<Arc<Mutex<Fog>>>,
    pub(crate) view_fog: ViewFog,
    pub(crate) decals: Option<Arc<Mutex<Decals>>>,
    pub(crate) plants: Option<Arc<Mutex<Plants>>>,
    /// Why the others are not, each named.
    pub(crate) missing: Vec<String>,
}

/// What is read next.
#[derive(Clone, Copy, Default)]
enum Step {
    #[default]
    Fog,
    Sky,
    Decals,
    Plants,
    Done,
}

impl Step {
    fn name(self) -> &'static str {
        match self {
            Self::Fog => "screen fog",
            Self::Sky => "sky model",
            Self::Decals => "decals",
            Self::Plants => "decorators",
            Self::Done => "",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Fog => Self::Sky,
            Self::Sky => Self::Decals,
            Self::Decals => Self::Plants,
            Self::Plants | Self::Done => Self::Done,
        }
    }
}

/// How far the open level's is.
#[derive(Default)]
pub(super) struct LevelScenery {
    /// The level it is of: its number, and the session's count of what it
    /// opened.
    of: (u64, u64),
    step: Step,
    made: Scenery,
}

/// The sun and the fog of the first sky of `map` that reads.
pub(super) fn atmosphere(map: &mut map::NativeMap) -> Option<Atmosphere> {
    let skies = scene::scenario_skies(map).into_iter().filter(|&id| id != TagId::NULL);
    let (id, sky) = skies.into_iter().find_map(|id| Some((id, map::sky::Sky::read_from_map(map, id).ok()?)))?;
    let name = map.tag(id).ok().and_then(|tag| tag.name.clone()).unwrap_or_default();
    Some(scene::atmosphere_of(&sky, &name))
}

fn shared<T>(layer: T) -> Option<Arc<Mutex<T>>> {
    Some(Arc::new(Mutex::new(layer)))
}

impl App {
    /// The level's scenery as far as it is read, and one more of it. Called in
    /// the frames that draw the level, after its art.
    pub(crate) fn read_level_scenery(&mut self, ctx: Option<&gfx::GfxContext>) -> Scenery {
        let Some(ctx) = ctx else { return Scenery::default() };
        let of = (self.level, self.session.world_rev());
        if self.level_scenery.of != of {
            self.level_scenery = LevelScenery { of, ..LevelScenery::default() };
        }
        let step = self.level_scenery.step;
        let ready = match step {
            Step::Fog | Step::Sky => self.tables_in() && self.level_art_off().is_none(),
            // Their structures and the materials do not fit beside each other.
            Step::Decals | Step::Plants => self.level_art_read(),
            Step::Done => false,
        };
        if ready {
            match self.read_scenery(step, ctx) {
                Err(why) if is_reading(&why) => {}
                read => {
                    if let Err(why) = read {
                        let why = format!("{}: {why}", step.name());
                        self.info(format!("Not in the level's picture: {why}"));
                        self.level_scenery.made.missing.push(why);
                    }
                    self.level_scenery.step = step.next();
                }
            }
            crate::perf::keep_drawing("the level's scenery");
        }
        self.level_scenery.made.clone()
    }

    /// Whether all there is of it is read.
    pub(crate) fn level_scenery_read(&self) -> bool {
        matches!(self.level_scenery.step, Step::Done)
    }

    fn read_scenery(&mut self, step: Step, ctx: &gfx::GfxContext) -> Got<()> {
        let tables = self.level_tables().ok_or("the game's own tables did not read")?;
        match step {
            Step::Fog => return self.read_level_fog(ctx, &tables),
            Step::Sky => {
                let sky = self.disc().read(("level sky", self.level), || Sky::of(ctx, self.level_files()?, &tables))?;
                self.level_scenery.made.sky = shared(sky);
            }
            Step::Decals => {
                let disc = self.disc();
                let decals = disc.read(("level decals", self.level), || {
                    let mut files = self.level_files()?;
                    Decals::touch(&mut files)?;
                    // They are laid on the level's collision.
                    if disc.lacks() {
                        return Err(READING.to_owned());
                    }
                    Decals::of(ctx, files, &tables)
                })?;
                self.level_scenery.made.decals = shared(decals);
            }
            Step::Plants => {
                let disc = self.disc();
                let plants = disc.read(("level plants", self.level), || {
                    Plants::touch(self.level_files()?)?;
                    // Each cell they stand in is a read of its own.
                    if disc.lacks() {
                        return Err(READING.to_owned());
                    }
                    Plants::of(ctx, self.level_files()?, &tables)
                })?;
                self.level_scenery.made.plants = shared(plants);
            }
            Step::Done => {}
        }
        Ok(())
    }

    fn level_files(&self) -> Got<Files> {
        self.shown_map()?.open_native()
    }

    fn read_level_fog(&mut self, ctx: &gfx::GfxContext, tables: &Tables) -> Got<()> {
        let palette = self.session.scene_palette.as_ref();
        let (air, ramp) = self.disc().read(("level fog", self.level), || {
            let (mut map, mut files) = self.level_files()?;
            Ok((atmosphere(&mut map), fog_ramp(&mut map, &mut files, palette)))
        })?;
        let air = air.as_ref().map_or(AtmosphereUniforms::NONE, AtmosphereUniforms::of);
        self.level_scenery.made.view_fog = air.view_fog;
        let haze = Haze { image: tables.fog.clone(), sky: air.screen_sky };
        self.level_scenery.made.fog = shared(Fog::load(ctx, &haze, ramp.as_ref().map_err(String::clone))?);
        Ok(())
    }
}
