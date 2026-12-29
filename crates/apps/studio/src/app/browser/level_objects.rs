//! The open level's placed objects for its picture in the browser
//! (docs/apps/studio-web/viewport-desk.md, "The level's objects"): the layer
//! `level-view` draws them by, on the game's own object loader and stage. A
//! page has one thread and little memory, so it loads one definition at a
//! time, those the most stand of first, for as long as they fit.
//!
//! ```text
//!  level_art: its floors ─> open ─> read one ─> add it ─> place all ─> Lit
//!                                    ^── the next ──┘
//! ```
//!
//! What is not loaded yet, or does not fit, keeps its mark.

use std::collections::{BTreeSet, HashMap};
use std::mem::take;
use std::sync::{Arc, Mutex};

use level_objects::host::{HostLoader, HostRead};
use level_view::scene::{Light, Lit, Tables, Wanted};
use map::TagId;
use scenario_edit::render::lock;
use scenario_edit::BlockKind;
use scenario_edit::geometry::Marker;

use super::App;
use super::art_reads::{Got, is_reading};
use super::level_art::{self, Floors};
use super::level_scenery::atmosphere;
use super::model_view::named;
use crate::web::shell::{SPARE, room_for};

/// The most the models and their pictures take on the device.
const MODELS: u64 = 96 << 20;

const NO_ROOM: &str = "the page keeps 96 MiB of models, and those there are more of come first. h2studio draws them all";

/// The placements the picture has no model of.
pub(crate) type Marked = Arc<BTreeSet<(BlockKind, usize)>>;

struct Reading {
    loader: HostLoader,
    wanted: Wanted,
    lit: Arc<Mutex<Lit>>,
    /// The object tags `wanted` is of, in order.
    placed: Vec<TagId>,
    /// The definitions that are not read, the next one last.
    left: Vec<TagId>,
    /// What the models take on the device.
    bytes: u64,
    /// Why a definition is not drawn.
    refused: HashMap<TagId, String>,
    /// The session's count of the placements as they were put there.
    stands: Option<u64>,
    marked: Marked,
    /// What was left out has been said.
    said: bool,
}

#[derive(Default)]
enum Work {
    #[default]
    Waiting,
    Reading(Box<Reading>),
    /// Why there is none of it.
    Not(String),
}

/// How far the open level's objects are.
#[derive(Default)]
pub(super) struct LevelObjects {
    /// The level they are of: its number, and the session's count of what it
    /// opened.
    of: (u64, u64),
    work: Work,
}

/// The tag of the level's own that `object` is drawn as: a copy that a
/// package adds is drawn as the tag it is of, while it wears the same model.
fn drawn_as(app: &App, object: TagId) -> TagId {
    let root = app.tags.root_like(object);
    let model = |id| named(&app.tags, id, "model").map(|m| app.tags.root_like(m));
    if root != object && model(root) == model(object) { root } else { object }
}

/// The object tags that are placed, in order.
fn placed(app: &App) -> Vec<TagId> {
    let objects = app.session.markers().iter().filter_map(|m| m.object).filter(|&o| o != TagId::NULL);
    let placed: BTreeSet<u32> = objects.map(|o| drawn_as(app, o).0).collect();
    placed.into_iter().map(TagId).collect()
}

/// The level's tags, with nothing of its objects read.
fn open(app: &App, tables: &Tables, placed: &[TagId]) -> Got<(HostLoader, Wanted, Option<Light>)> {
    app.disc().read(("level objects", app.level), || {
        let (mut map, files) = app.shown_map()?.open_native()?;
        let sun = atmosphere(&mut map).and_then(|air| air.sun).map(|sun| sun.light());
        let mut loader = tables.loader((map, files))?;
        loader.share();
        loader.release();
        let wanted = Wanted::of(loader.tags(), placed);
        Ok((loader, wanted, sun))
    })
}

impl Reading {
    /// What is placed is `placed`: reads what is new of it.
    fn want(&mut self, app: &App, placed: Vec<TagId>) {
        self.wanted = Wanted::of(self.loader.tags(), &placed);
        self.placed = placed;
        let mut count: HashMap<TagId, usize> = HashMap::new();
        for marker in app.session.markers() {
            if let Some(definition) = marker.object.and_then(|o| self.wanted.definition(drawn_as(app, o))) {
                *count.entry(definition).or_default() += 1;
            }
        }
        let lit = lock(&self.lit);
        let new = self.wanted.all.iter().copied().filter(|d| !lit.has(*d) && !self.refused.contains_key(d));
        self.left = new.collect();
        drop(lit);
        self.left.sort_by_key(|d| (count.get(d).copied().unwrap_or(0), std::cmp::Reverse(d.0)));
        self.said = false;
    }

    /// Reads one definition more, once its bytes are here, and puts what is
    /// loaded where it stands.
    fn step(&mut self, app: &App, ctx: &gfx::GfxContext) {
        let rev = app.session.placement_rev();
        if self.stands != Some(rev) {
            let now = placed(app);
            if now != self.placed {
                self.want(app, now);
            }
        }
        let mut new = None;
        if !self.left.is_empty() && !room_for(SPARE) {
            self.refused.extend(self.left.drain(..).map(|definition| (definition, level_art::NO_ROOM.to_owned())));
        }
        if let Some(&definition) = self.left.last() {
            let loader = &mut self.loader;
            let place = ("level object", app.level << 32 | u64::from(definition.0));
            let read = app.disc().read(place, || Ok(loader.read(definition)));
            // A run that lacked bytes decoded what is not there.
            self.loader.release();
            let came = match read {
                Err(why) if is_reading(&why) => None,
                Err(why) => Some(Err(why)),
                Ok(read) => Some(self.add(read, ctx)),
            };
            if came.is_some() {
                self.left.pop();
            }
            match came {
                Some(Ok(())) => new = Some(definition),
                Some(Err(why)) => {
                    self.refused.insert(definition, why);
                }
                None => {}
            }
        }
        if new.is_some() || self.stands != Some(rev) {
            self.place(app);
            self.stands = Some(rev);
        }
        if let Some(definition) = new {
            // One that does not build is said by the frame that wants it.
            let _ = lock(&self.lit).build(definition);
        }
    }

    fn add(&mut self, read: HostRead, ctx: &gfx::GfxContext) -> Result<(), String> {
        let bytes = self.loader.bytes(&read, &ctx.device);
        if self.bytes + bytes > MODELS {
            return Err(NO_ROOM.to_owned());
        }
        self.loader.add(read, (&ctx.device, &ctx.queue))?;
        // What is written goes out before the models draw.
        ctx.queue.submit([]);
        self.bytes += bytes;
        lock(&self.lit).take(self.loader.objects(), self.loader.tags(), &self.wanted);
        Ok(())
    }

    /// Puts the objects that are loaded where the level has them, and marks
    /// the others.
    fn place(&mut self, app: &App) {
        let mut lit = lock(&self.lit);
        let drawn = |object| self.wanted.definition(object).is_some_and(|d| lit.has(d));
        let (mut stand, mut marked) = (Vec::new(), BTreeSet::new());
        for marker in app.session.markers() {
            match marker.object.map(|o| drawn_as(app, o)) {
                Some(object) if drawn(object) => stand.push(Marker { object: Some(object), ..*marker }),
                Some(object) if object != TagId::NULL => {
                    marked.insert((marker.block, marker.index));
                }
                _ => {}
            }
        }
        lit.place(&stand);
        if *self.marked != marked {
            self.marked = Arc::new(marked);
        }
    }

    /// Why the model of `object` is not in the picture.
    fn why(&self, object: TagId) -> String {
        let Some(definition) = self.wanted.definition(object) else {
            return "Its tag names no model".to_owned();
        };
        match self.refused.get(&definition) {
            Some(why) => format!("Its model is not drawn: {why}"),
            None => "Its model is being read from the disc".to_owned(),
        }
    }
}

impl App {
    /// The level's objects as far as they are read, and one more of them.
    /// Called in the frames that draw the level.
    pub(crate) fn read_level_objects(&mut self, ctx: Option<&gfx::GfxContext>) -> Option<Arc<Mutex<Lit>>> {
        let ctx = ctx?;
        let of = (self.level, self.session.world_rev());
        if self.level_objects.of != of {
            self.level_objects = LevelObjects { of, work: Work::Waiting };
        }
        let mut work = take(&mut self.level_objects.work);
        if matches!(work, Work::Waiting) && self.tables_in() {
            work = match self.open_level_objects(ctx) {
                Ok(reading) => Work::Reading(Box::new(reading)),
                Err(why) if is_reading(&why) => Work::Waiting,
                Err(why) => {
                    self.info(format!("The level's objects are shown as marks: {why}"));
                    Work::Not(why)
                }
            };
        }
        let mut lit = None;
        if let Work::Reading(reading) = &mut work {
            reading.step(self, ctx);
            if !reading.left.is_empty() {
                crate::perf::keep_drawing("the level's objects");
            } else if !reading.said && !reading.refused.is_empty() {
                reading.said = true;
                let kinds = reading.refused.len();
                let first = reading.refused.values().next().cloned().unwrap_or_default();
                self.info(format!("{kinds} of the level's objects are shown as marks. One is because {first}"));
            }
            lit = Some(Arc::clone(&reading.lit));
        }
        self.level_objects.work = work;
        lit
    }

    /// Whether all of them that can be drawn are read.
    pub(crate) fn level_objects_read(&self) -> bool {
        match &self.level_objects.work {
            Work::Reading(reading) => reading.left.is_empty(),
            Work::Not(_) => true,
            _ => false,
        }
    }

    /// It waits for the level's art, whose floors light what stands on them.
    fn open_level_objects(&mut self, ctx: &gfx::GfxContext) -> Got<Reading> {
        self.level_floors_in()?;
        let tables = self.level_tables().ok_or("the game's own tables did not read")?;
        let placed = placed(self);
        let (loader, wanted, sun) = open(self, &tables, &placed)?;
        let Floors { lights, ground } = self.take_level_floors();
        let mut lit = Lit::over(&ctx.device, loader.objects(), &tables, lights, sun);
        if let Some(ground) = ground {
            lit.stand_on(ground);
        }
        let mut reading = Reading {
            loader,
            wanted,
            lit: Arc::new(Mutex::new(lit)),
            placed: Vec::new(),
            left: Vec::new(),
            bytes: 0,
            refused: HashMap::new(),
            stands: None,
            marked: Marked::default(),
            said: false,
        };
        reading.want(self, placed);
        Ok(reading)
    }

    /// The placements whose marks stand in for a model that is not drawn.
    pub(crate) fn marked_objects(&self) -> Marked {
        match &self.level_objects.work {
            Work::Reading(reading) => Arc::clone(&reading.marked),
            _ => {
                let objects = self.session.markers().iter().filter(|m| m.object.is_some_and(|o| o != TagId::NULL));
                Arc::new(objects.map(|m| (m.block, m.index)).collect())
            }
        }
    }

    /// Why a placement is a mark in the picture, when it is one in place of
    /// its model.
    pub(crate) fn mark_why(&self, block: BlockKind, index: usize) -> Option<String> {
        let marker = self.session.markers().iter().find(|m| (m.block, m.index) == (block, index))?;
        let object = marker.object.filter(|&o| o != TagId::NULL)?;
        match &self.level_objects.work {
            Work::Reading(reading) => reading.marked.contains(&(block, index)).then(|| reading.why(drawn_as(self, object))),
            Work::Waiting => Some("Its model is being read from the disc".to_owned()),
            Work::Not(why) => Some(format!("Its model is not drawn: {why}")),
        }
    }
}
