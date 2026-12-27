//! Undo and redo for the Sky tool (docs/apps/studio/light-lens.md,
//! "Undo").
//!
//! Cmd+Z in the Sky tool takes back its own last edit, whatever
//! kind: a dial, the time of day or sun (the draft), the map's world, or
//! the clouds. Each kind lives in a different place (the renderer's
//! parameters, [`EnvState::draft`], the `wrld` tag document, the cloud
//! layer's stack), so the edits are listed here in the order they were
//! made and each step puts its own kind back.
//!
//! A drag is one step: a change of the same control within [`MERGE`] of its
//! last change joins the step before it. A typed value commits as one
//! change, so it is a step of its own, and Cmd+Z right after it takes it
//! back: nothing waits for the field to let go.
//!
//! Every step is numbered on the map's counter ([`super::TagDoc::step_clock`]).
//! The Fog tool changes the air, which is a step here, and the mist, which is
//! one of the level's; the Light tool changes the dials and the level's
//! lights. With either in hand these steps are in the map's timeline
//! (`app::map_undo`), so Undo and Redo go in the order the changes were made.
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ::content::fog_doc::LevelFog;
use map::TagId;
use sky_edit::Sky;
use sky_light::world::SkyWorld;
use timeline::host_clock::Instant;

use super::{App, clouds, shell};
use super::environment::{self as env, CycleKind, EnvDoc};
use super::tag_doc::TagBytes;
use super::world_tool::WorldTool;

/// How long a pause ends a drag: changes of one control closer together
/// than this are one step.
pub const MERGE: Duration = Duration::from_millis(500);

/// What a change of many colours is called where the tags list their edits.
const COLOURS: &str = "change colours";

/// What a step puts back.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// A dial: its value before (`None`: not set, the default).
    Dial { name: String, was: Option<f64> },
    /// The time of day, the sun or the sky: the draft and the hour before,
    /// and which kind of edit it was (only the same gesture joins a step).
    Draft { doc: Box<EnvDoc>, hour: f32, edit: DraftEdit },
    /// The map's world, in its `wrld` tag document.
    WorldTag(TagId),
    /// The map's world, in the draft over its source (the world before).
    WorldDraft(Option<SkyWorld>),
    /// The cloud layer (`app::clouds::undo` takes it back; no redo).
    Clouds,
    /// The clouds with depth the page keeps for the level, or none of them.
    LevelClouds(Option<clouds::Layer>),
    /// The level's own sky, with the light it had set.
    LevelSky(env::level_sky::Before),
    /// The level's own water.
    LevelWater(env::level_water::Before),
    /// Many of the level's colours, changed together.
    LevelColours(ManyBefore),
}

/// What a change of many colours puts back.
#[derive(Clone, Debug, PartialEq)]
pub struct ManyBefore {
    /// Every frame of one change has the same.
    run: u64,
    sky: Option<env::level_sky::Before>,
    water: Option<env::level_water::Before>,
    /// The mist of a map made here ([`crate::app::level_fog`]).
    fog: Option<LevelFog>,
    /// The clouds with depth, all of them.
    clouds: Option<clouds::Layer>,
    tags: Vec<TagBytes>,
    /// What was changed, for the status line.
    what: &'static str,
}

impl ManyBefore {
    /// Takes in what a later frame of the run changed first.
    fn join(&mut self, later: ManyBefore) {
        self.sky = self.sky.take().or(later.sky);
        self.water = self.water.take().or(later.water);
        self.fog = self.fog.take().or(later.fog);
        self.clouds = self.clouds.take().or(later.clouds);
        for write in later.tags {
            let same = |b: &TagBytes| (b.0, b.1, b.2.len()) == (write.0, write.1, write.2.len());
            if !self.tags.iter().any(same) {
                self.tags.push(write);
            }
        }
    }
}

impl Step {
    /// Whether a change of the same control joins `self`'s step.
    fn same_control(&self, other: &Step) -> bool {
        match (self, other) {
            (Step::Dial { name: a, .. }, Step::Dial { name: b, .. }) => a == b,
            (Step::Draft { edit: a, .. }, Step::Draft { edit: b, .. }) => a.joins(b),
            (Step::LevelSky(a), Step::LevelSky(b)) => a.joins(b),
            (Step::LevelWater(a), Step::LevelWater(b)) => a.joins(b),
            _ => false,
        }
    }

    /// It is of one numbered drag, which is one step however long the pointer
    /// rests on its way.
    fn is_held(&self) -> bool {
        matches!(self, Step::LevelSky(before) if before.is_drag())
    }

    /// What it does, for the name of an undo step.
    fn does(&self) -> String {
        match self {
            Step::Draft { edit: DraftEdit::Reset, .. } => "reset to the preset".into(),
            Step::Draft { edit: DraftEdit::Read, .. } => "read the sky again".into(),
            step => format!("change {}", step.what()),
        }
    }

    /// A word for what it changes, for the status line.
    fn what(&self) -> String {
        match self {
            Step::Dial { name, .. } => format!("the {name} dial"),
            Step::Draft { edit, .. } => edit.word(),
            Step::WorldTag(_) | Step::WorldDraft(_) => "the world".into(),
            Step::Clouds | Step::LevelClouds(_) => "the clouds".into(),
            Step::LevelSky(_) => "the level's sky".into(),
            Step::LevelWater(_) => "the level's water".into(),
            Step::LevelColours(many) => many.what.into(),
        }
    }
}

/// What kind of edit of the draft a step is. A discrete action (a choice, a
/// pick, a reset, a read) is a step of its own; a time edit joins a time
/// edit and a drag of one body's control joins that same drag, within
/// [`MERGE`]; nothing else joins.
#[derive(Clone, Debug, PartialEq)]
pub enum DraftEdit {
    /// The time of day, the sun or its strength.
    Time,
    /// Original sky or 3D sky.
    Choice,
    /// A preset picked.
    Pick,
    /// **Reset to preset**.
    Reset,
    /// **Read again**: the bodies from the level's sky.
    Read,
    /// One body's controls: its place in the sky and the fields moved.
    Body { index: usize, fields: String },
}

impl DraftEdit {
    /// Whether a change of `other`, soon after, is the same gesture.
    fn joins(&self, other: &DraftEdit) -> bool {
        match (self, other) {
            (DraftEdit::Time, DraftEdit::Time) => true,
            (DraftEdit::Body { index: a, fields: f }, DraftEdit::Body { index: b, fields: g }) => a == b && f == g,
            _ => false,
        }
    }

    /// A word for the status line.
    fn word(&self) -> String {
        match self {
            DraftEdit::Time => "the time of day".into(),
            DraftEdit::Choice => "the sky choice".into(),
            DraftEdit::Pick => "the sky preset".into(),
            DraftEdit::Reset => "the reset to the preset".into(),
            DraftEdit::Read => "reading the sky again".into(),
            DraftEdit::Body { index, fields } => format!("the {fields} of sky body {index}"),
        }
    }
}

/// The edits made, newest last, and those undone.
#[derive(Debug, Default)]
pub struct History {
    done: Vec<Made>,
    undone: Vec<Undone>,
}

/// A step, when it was made or last joined, and its number on the map's
/// counter. Undo and Redo keep the number.
type Made = (Step, Instant, u64);

/// An undone step, its number, and the last number the counter had given when
/// it was undone: any step with a later one was made since.
type Undone = (Step, u64, u64);

/// The number of a step made now.
fn next_on(clock: &AtomicU64) -> u64 {
    clock.fetch_add(1, Ordering::Relaxed) + 1
}

impl History {
    /// Notes an edit whose state before is `step`, made at `now`. A change
    /// of the control the last step is of, soon after it, joins that step
    /// unless another step was made between them, here or anywhere `clock`
    /// numbers the steps of.
    pub fn note(&mut self, step: Step, clock: &AtomicU64, now: Instant) {
        self.undone.clear();
        if let Some((last, at, serial)) = self.done.last_mut()
            && last.same_control(&step)
            && (last.is_held() || (now.duration_since(*at) < MERGE && *serial == clock.load(Ordering::Relaxed)))
        {
            *at = now;
            return;
        }
        self.push(step, next_on(clock), now);
    }

    /// Adds a step that joins no other.
    fn push(&mut self, step: Step, serial: u64, now: Instant) {
        self.undone.clear();
        self.done.push((step, now, serial));
    }

    /// Notes a frame of a change of many colours: one step, however long
    /// the change takes. `clock` numbers the steps of the map.
    fn note_many(&mut self, before: ManyBefore, clock: &AtomicU64, now: Instant) {
        self.undone.clear();
        match self.done.last_mut() {
            Some((Step::LevelColours(first), at, serial)) if first.run == before.run && *serial == clock.load(Ordering::Relaxed) => {
                first.join(before);
                *at = now;
            }
            _ => self.push(Step::LevelColours(before), next_on(clock), now),
        }
    }

    /// The steps Undo (`undo`), or Redo, takes, the next one first.
    fn steps(&self, undo: bool) -> impl Iterator<Item = &Step> {
        let done = self.done.iter().rev().filter(move |_| undo).map(|(step, ..)| step);
        done.chain(self.undone.iter().rev().filter(move |_| !undo).map(|(step, ..)| step))
    }

    /// What each step Undo (`undo`), or Redo, takes does, the next one first.
    pub fn names(&self, undo: bool) -> impl Iterator<Item = String> {
        self.steps(undo).map(Step::does)
    }

    /// The steps the map's Undo, or Redo, takes in their turn, each with its
    /// number: `all` of them, or the changes of colours it can take before it
    /// meets another of the sky's edits. An undone one the level's own step
    /// `newest` was made after is gone.
    fn in_turn(&self, undo: bool, all: bool, newest: u64) -> impl Iterator<Item = (u64, &Step)> {
        let done = self.done.iter().rev().filter(move |_| undo).map(|(step, _, serial)| (*serial, step));
        let undone = self.undone.iter().rev().take_while(move |(.., last)| !undo && *last >= newest);
        done.chain(undone.map(|(step, serial, _)| (*serial, step))).take_while(move |(_, step)| all || matches!(step, Step::LevelColours(_)))
    }

    /// Whether the newest step is the change of colours `run`.
    fn is_many(&self, run: u64) -> bool {
        matches!(self.done.last(), Some((Step::LevelColours(many), ..)) if many.run == run)
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    pub fn clear(&mut self) {
        self.done.clear();
        self.undone.clear();
    }

    /// Drops the steps of the documents that are no longer the ones held:
    /// another package's are.
    pub(super) fn forget_level_docs(&mut self) {
        let other = |step: &Step| !matches!(step, Step::LevelSky(_) | Step::LevelWater(_) | Step::LevelClouds(_) | Step::LevelColours(_));
        self.done.retain(|(step, ..)| other(step));
        self.undone.retain(|(step, ..)| other(step));
    }
}

/// Notes an edit whose state before is `step`.
pub(super) fn note(app: &mut App, step: Step) {
    let clock = app.tags.step_clock();
    app.pairing.environment.history.note(step, &clock, Instant::now());
    app.environment_noted();
}

/// Notes a frame of a change of many colours.
fn note_many(app: &mut App, before: ManyBefore) {
    let clock = app.tags.step_clock();
    app.pairing.environment.history.note_many(before, &clock, Instant::now());
    app.environment_noted();
}

/// Notes an edit that joins no other.
fn note_alone(app: &mut App, step: Step) {
    let serial = next_on(&app.tags.step_clock());
    app.pairing.environment.history.push(step, serial, Instant::now());
    app.environment_noted();
}

/// Notes a dial's change: `name` as it stands now, before the edit.
pub fn note_dial(app: &mut App, name: &str) {
    let was = app.pairing.engine.param(name).and_then(|row| row["set"].as_bool().unwrap_or(false).then(|| row["value"].as_f64()).flatten());
    note(app, Step::Dial { name: name.to_owned(), was });
}

/// Sets a dial as a step of the history: the one place a dial of the tool
/// is changed (the UI's and `light.set`'s).
pub fn set_dial(app: &mut App, name: &str, value: Option<f64>) {
    note_dial(app, name);
    app.pairing.engine.set_param(name, value);
}

/// Notes a change of the time of day or sun: the draft and the hour as
/// they stand, before the edit.
pub fn note_draft(app: &mut App) {
    note_draft_as(app, DraftEdit::Time);
}

/// [`note_draft`] for an edit of the sky: `edit` says which kind, so a pick,
/// a tune, a reset and a switch back to the original are each a step.
pub fn note_draft_as(app: &mut App, edit: DraftEdit) {
    let env = &app.pairing.environment;
    let step = Step::Draft { doc: Box::new(env.draft.clone()), hour: env.hour, edit };
    note(app, step);
}

/// Notes an edit of the map's world: its tag document's, or (no such tag
/// in the open map) the draft's `before`.
pub fn note_world(app: &mut App, tag: Option<TagId>, before: Option<SkyWorld>) {
    let Some(tag) = tag else { return note_alone(app, Step::WorldDraft(before)) };
    // It is the tag's own step, which was made just before, so it has the
    // number of that one: a new one would end the tag's drag.
    let serial = app.tags.step_clock().load(Ordering::Relaxed);
    app.pairing.environment.history.push(Step::WorldTag(tag), serial, Instant::now());
    app.environment_noted();
}

/// Notes a cloud edit (`app::clouds`' own stack holds the layer before).
pub fn note_clouds(app: &mut App) {
    note_alone(app, Step::Clouds);
}

/// Notes an edit of the clouds the page keeps for the level, which were
/// `before`.
#[cfg_attr(all(feature = "native", not(test)), allow(dead_code))]
pub(super) fn note_level_clouds(app: &mut App, before: Option<clouds::Layer>) {
    note_alone(app, Step::LevelClouds(before));
}

/// The clouds the newest step goes back to, when it is one of theirs.
#[cfg(any(test, not(feature = "native")))]
pub(super) fn last_level_clouds(app: &App) -> Option<Option<clouds::Layer>> {
    match app.pairing.environment.history.done.last() {
        Some((Step::LevelClouds(before), ..)) => Some(*before),
        _ => None,
    }
}

/// Drops the clouds' last step, which was taken back where it was made.
pub(super) fn forget_clouds(app: &mut App) {
    let done = &mut app.pairing.environment.history.done;
    if matches!(done.last(), Some((Step::Clouds | Step::LevelClouds(_), ..))) {
        done.pop();
    }
}

impl App {
    /// Whether Undo and Redo are the Sky tool's: it is the level's
    /// tab in front, a pane of the level's own sky or water is
    /// (`App::level_docs_in_front`), or many of their colours are being changed
    /// together (`app::colours`). In the Fog and the Light tool its steps are
    /// taken with the map's, each in its turn ([`Self::environment_turn`]).
    pub(super) fn environment_takes_undo(&self) -> bool {
        use super::level_tab::LevelTab;
        match self.level_tab() {
            Some(LevelTab::Environment | LevelTab::Sky) => true,
            _ => self.pairing.environment.own.in_front || self.colours_on_level_docs(),
        }
    }

    /// Which of the steps are changes of the tool in hand, when its other
    /// changes are the level's own steps: with the Fog tool those of the sky,
    /// which has the air of a map made here, and with the Light tool the
    /// dials.
    fn environment_turn(&self) -> Option<fn(&Step) -> bool> {
        use super::level_tab::LevelTab;
        if self.front_page() != shell::Page::World {
            return None;
        }
        match self.level_tab() {
            _ if self.world_tool() == WorldTool::Fog => Some(|step| matches!(step, Step::LevelSky(_))),
            Some(LevelTab::Lighting) => Some(|step| matches!(step, Step::Dial { .. })),
            _ => None,
        }
    }

    /// The steps the map's Undo, or Redo, takes in their turn, each with its
    /// number, the next one first. They are all of them once the tool in hand
    /// has made one ([`Self::environment_turn`]), for what lies over it is
    /// taken first; else the changes of many colours, and one another of the
    /// sky's edits lies over waits.
    fn environment_in_turn(&self, undo: bool) -> impl Iterator<Item = (u64, &Step)> {
        let history = &self.pairing.environment.history;
        let turn = self.environment_turn();
        let all = turn.is_some_and(|own| history.steps(true).chain(history.steps(false)).any(own));
        // Undone or not, a step of the level's drops the ones undone before it
        // was made.
        let level = turn.and_then(|_| self.session.steps(true).chain(self.session.steps(false)).map(|(serial, _)| serial).max());
        history.in_turn(undo, all, level.unwrap_or(0))
    }

    /// The number of the step of this history the map's Undo, or Redo, takes
    /// next.
    pub(super) fn environment_next(&self, undo: bool) -> Option<u64> {
        self.environment_in_turn(undo).next().map(|(serial, _)| serial)
    }

    /// The number of each of those steps, the next one first, and what it does.
    /// One that is a tag's own step is in the tags' list.
    pub(super) fn environment_steps(&self, undo: bool) -> impl Iterator<Item = (u64, String)> {
        let own = |(_, step): &(u64, &Step)| !matches!(step, Step::WorldTag(_));
        self.environment_in_turn(undo).filter(own).map(|(serial, step)| (serial, step.does()))
    }

    /// A step was made here. While these steps are in the map's timeline the
    /// level's undone ones are gone with it.
    fn environment_noted(&mut self) {
        if self.environment_turn().is_some() && self.environment_next(true).is_some() {
            self.session.forget_undone();
        }
    }

    /// Whether many colours of the level's sky or water are being changed
    /// together.
    #[cfg(feature = "native")]
    fn colours_on_level_docs(&self) -> bool {
        self.colours.on_level_docs()
    }

    /// The page changes no colours together.
    #[cfg(not(feature = "native"))]
    fn colours_on_level_docs(&self) -> bool {
        false
    }

    /// Changes many colours of the level at once: its sky, its water and its
    /// tags. Every call with the same `run` is one step of Undo. All of it
    /// is done, or none.
    pub(super) fn level_colours_change(&mut self, run: u64, sky: &[sky_edit::Op], water: &[water_edit::Op], tags: Vec<TagBytes>) -> Result<(), String> {
        let sky_was = env::level_sky::unlisted(self, sky)?;
        let water_was = match env::level_water::unlisted(self, water) {
            Ok(was) => was,
            Err(why) => {
                if let Some(was) = sky_was {
                    was.put_back(self)?;
                }
                return Err(why);
            }
        };
        let tags_were = match self.tags.write_unlisted(COLOURS, tags) {
            Ok(were) => were,
            Err(why) => {
                if let Some(was) = water_was {
                    was.put_back(self);
                }
                if let Some(was) = sky_was {
                    was.put_back(self)?;
                }
                return Err(why);
            }
        };
        if !tags_were.is_empty() {
            self.push_tag_patches();
        }
        let what = "the level's colours";
        let before = ManyBefore { run, sky: sky_was, water: water_was, fog: None, clouds: None, tags: tags_were, what };
        if before.sky.is_some() || before.water.is_some() || !before.tags.is_empty() {
            note_many(self, before);
        }
        Ok(())
    }

    /// A run no change has: the number the last step was given, which each
    /// change makes an old one.
    pub(super) fn environment_run(&self) -> u64 {
        self.tags.step_clock().load(Ordering::Relaxed)
    }

    /// Changes the air of a map made here, which is its sky's, and its mist as
    /// one step of Undo, and every call with the same `run`
    /// ([`Self::environment_run`]) as that step. Both are done, or neither.
    pub(super) fn level_fog_change(&mut self, run: u64, sky: &[sky_edit::Op], fog: LevelFog) -> Result<(), String> {
        let sky_was = env::level_sky::unlisted(self, sky)?;
        let fog_was = match self.session.swap_fog(fog) {
            Ok(was) => Some(was).filter(|was| self.session.fog() != Some(was)),
            Err(why) => {
                if let Some(was) = sky_was {
                    was.put_back(self)?;
                }
                return Err(why.to_string());
            }
        };
        if sky_was.is_some() || fog_was.is_some() {
            let what = "the level's fog";
            note_many(self, ManyBefore { run, sky: sky_was, water: None, fog: fog_was, clouds: None, tags: Vec::new(), what });
        }
        Ok(())
    }

    /// Gives the level a sky, its fog and, with `clouds`, clouds with depth as
    /// one step of Undo. All of it is done, or none.
    pub(super) fn level_look_change(&mut self, sky: Sky, fog: LevelFog, clouds: Option<clouds::Layer>) -> Result<(), String> {
        let sky_was = env::level_sky::wear_unlisted(self, sky)?;
        let back = |app: &mut App, was: Option<env::level_sky::Before>| was.map_or(Ok(()), |was| was.put_back(app).map(drop));
        let fog_was = match self.session.swap_fog(fog) {
            Ok(was) => was,
            Err(why) => {
                back(self, sky_was)?;
                return Err(why.to_string());
            }
        };
        let clouds_was = match clouds.map(|layer| clouds::put_unlisted(self, layer)).transpose() {
            Ok(was) => was.flatten(),
            Err(why) => {
                self.session.swap_fog(fog_was).map_err(|e| e.to_string())?;
                back(self, sky_was)?;
                return Err(why);
            }
        };
        let fog_was = Some(fog_was).filter(|was| self.session.fog() != Some(was));
        if sky_was.is_some() || fog_was.is_some() || clouds_was.is_some() {
            let (run, what) = (self.environment_run(), "the ready-made look");
            note_many(self, ManyBefore { run, sky: sky_was, water: None, fog: fog_was, clouds: clouds_was, tags: Vec::new(), what });
        }
        Ok(())
    }

    /// Takes the change `run` back and forgets it. Whether it was the newest
    /// step: one that is not is left.
    pub(super) fn level_colours_take_back(&mut self, run: u64) -> Result<bool, String> {
        if !self.pairing.environment.history.is_many(run) {
            return Ok(false);
        }
        let Some((step, _, serial)) = self.pairing.environment.history.done.pop() else { return Ok(false) };
        self.take_step(step, serial, true)?;
        self.pairing.environment.history.undone.pop();
        Ok(true)
    }

    pub(super) fn environment_can_undo(&self, undo: bool) -> bool {
        let h = &self.pairing.environment.history;
        if undo { h.can_undo() } else { h.can_redo() }
    }

    /// One step of the Sky tool's history. `false` with none to
    /// take (the map's own undo follows).
    pub(crate) fn environment_undo_redo(&mut self, undo: bool) -> bool {
        // A step is of the level that is open.
        let _ = env::level_docs::follow(self);
        let step = {
            let h = &mut self.pairing.environment.history;
            if undo { h.done.pop().map(|(step, _, serial)| (step, serial)) } else { h.undone.pop().map(|(step, serial, _)| (step, serial)) }
        };
        let Some((step, serial)) = step else { return false };
        let what = step.what();
        match self.take_step(step, serial, undo) {
            Ok(()) => {
                let verb = if undo { "undid" } else { "redid" };
                self.info(format!("{verb} {what}"));
            }
            Err(why) => self.error(why),
        }
        true
    }

    /// Puts `step` back and keeps its inverse for the other direction, under
    /// its number.
    fn take_step(&mut self, step: Step, serial: u64, undo: bool) -> Result<(), String> {
        let inverse = match step {
            Step::Dial { name, was } => {
                let now = self
                    .pairing
                    .engine
                    .param(&name)
                    .and_then(|row| row["set"].as_bool().unwrap_or(false).then(|| row["value"].as_f64()).flatten());
                self.pairing.engine.set_param(&name, was);
                Step::Dial { name, was: now }
            }
            Step::Draft { doc, hour, edit } => {
                let env = &mut self.pairing.environment;
                let now = Step::Draft { doc: Box::new(env.draft.clone()), hour: env.hour, edit };
                env.draft = *doc;
                env.hour = hour;
                env.cycle_from = (env.draft.kind == CycleKind::Cycle).then(|| (Instant::now(), hour));
                env::apply(self)?;
                now
            }
            #[cfg(feature = "native")]
            Step::WorldTag(id) => {
                self.sync_tags();
                self.doc_step(id, undo).map(|_| ())?;
                self.pairing.environment.world = None;
                env::sync_world(self);
                Step::WorldTag(id)
            }
            Step::WorldDraft(before) => {
                let env = &mut self.pairing.environment;
                let now = Step::WorldDraft(env.world_draft);
                env.world_draft = before;
                env.world = None;
                env::sync_world(self);
                now
            }
            #[cfg(feature = "native")]
            Step::Clouds => {
                if !undo {
                    return Err("the clouds' undo has no redo".into());
                }
                if !super::clouds::undo(self) {
                    return Err("nothing to undo in the clouds".into());
                }
                return Ok(());
            }
            // The browser makes neither.
            #[cfg(not(feature = "native"))]
            Step::WorldTag(_) | Step::Clouds => return Err("Not in the browser: the page edits no world tag, and keeps a level's clouds itself".into()),
            Step::LevelClouds(before) => Step::LevelClouds(env::level_clouds::swap(self, before)),
            Step::LevelSky(before) => Step::LevelSky(before.put_back(self)?),
            Step::LevelWater(before) => Step::LevelWater(before.put_back(self)),
            Step::LevelColours(ManyBefore { run, sky, water, fog, clouds, tags, what }) => {
                // The parts that can be refused go first. No step has tags and
                // one of the others.
                let clouds = clouds.map(|before| clouds::put_unlisted(self, before)).transpose()?.flatten();
                let tags = self.tags.write_unlisted(COLOURS, tags)?;
                if !tags.is_empty() {
                    self.push_tag_patches();
                }
                let fog = fog.map(|before| self.session.swap_fog(before)).transpose().map_err(|e| e.to_string())?;
                Step::LevelColours(ManyBefore {
                    run,
                    sky: sky.map(|before| before.put_back(self)).transpose()?,
                    water: water.map(|before| before.put_back(self)),
                    fog,
                    clouds,
                    tags,
                    what,
                })
            }
        };
        let last = self.environment_run();
        let h = &mut self.pairing.environment.history;
        if undo { h.undone.push((inverse, serial, last)) } else { h.done.push((inverse, Instant::now().checked_sub(MERGE).unwrap_or_else(Instant::now), serial)) }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dial(name: &str, was: Option<f64>) -> Step {
        Step::Dial { name: name.into(), was }
    }

    #[test]
    fn a_drag_is_one_step_and_a_pause_or_another_control_starts_the_next() {
        let t0 = Instant::now();
        let clock = AtomicU64::new(6);
        let mut h = History::default();
        let note = |h: &mut History, step, ms| h.note(step, &clock, t0 + Duration::from_millis(ms));
        note(&mut h, dial("atmo.mie", None), 0);
        note(&mut h, dial("atmo.mie", Some(1.0)), 100);
        note(&mut h, dial("atmo.mie", Some(1.5)), 550);
        assert_eq!(h.done.len(), 1, "each change within half a second of the last joins the drag");
        assert_eq!(h.done[0].0, dial("atmo.mie", None), "the step holds the value before the drag");
        note(&mut h, dial("atmo.mie", Some(2.0)), 1200);
        assert_eq!(h.done.len(), 2, "a pause ends the drag");
        note(&mut h, dial("sky.cloud", None), 1250);
        assert_eq!(h.done.len(), 3, "another control is a step of its own");
        assert_eq!(h.done.iter().map(|made| made.2).collect::<Vec<_>>(), [7, 8, 9], "a number each");
        next_on(&clock);
        note(&mut h, dial("sky.cloud", Some(1.0)), 1300);
        assert_eq!((h.done.len(), h.done[3].2), (4, 11), "a step made elsewhere came between");
    }

    fn draft(edit: DraftEdit) -> Step {
        Step::Draft { doc: Box::new(EnvDoc::default()), hour: 12.0, edit }
    }

    /// A pick, a tune, a reset and a switch back are four steps even when
    /// they come within the merge time; the drag of one body's one control
    /// and a run of time edits are one each.
    #[test]
    fn discrete_sky_actions_are_steps_of_their_own() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let body = |i: usize, f: &str| DraftEdit::Body { index: i, fields: f.to_owned() };
        let clock = AtomicU64::default();
        let mut h = History::default();
        h.note(draft(DraftEdit::Pick), &clock, at(0));
        h.note(draft(body(1, "yaw")), &clock, at(50));
        h.note(draft(body(1, "yaw")), &clock, at(100));
        h.note(draft(body(1, "yaw")), &clock, at(150));
        assert_eq!(h.done.len(), 2, "the pick, then the one drag");
        h.note(draft(body(1, "size")), &clock, at(200));
        h.note(draft(body(2, "size")), &clock, at(250));
        assert_eq!(h.done.len(), 4, "another control and another body are their own");
        h.note(draft(DraftEdit::Reset), &clock, at(300));
        h.note(draft(DraftEdit::Choice), &clock, at(350));
        assert_eq!(h.done.len(), 6, "a reset and a switch back to the original");
        h.note(draft(DraftEdit::Time), &clock, at(400));
        h.note(draft(DraftEdit::Time), &clock, at(450));
        assert_eq!(h.done.len(), 7, "time edits join each other, not the sky's");
        assert_eq!(h.done[0].0.what(), "the sky preset");
        assert_eq!(h.done[6].0.what(), "the time of day");
        assert_eq!(h.done[1].0.what(), "the yaw of sky body 1");
    }

    #[test]
    fn an_edit_clears_what_was_undone() {
        let t0 = Instant::now();
        let clock = AtomicU64::default();
        let mut h = History::default();
        h.note(dial("a", None), &clock, t0);
        h.undone.push((dial("b", None), 2, 2));
        h.note(dial("c", None), &clock, t0);
        assert!(!h.can_redo() && h.can_undo());
    }

    /// Redo in the map's timeline leaves out what was undone before the
    /// level's newest step was made.
    #[test]
    fn a_step_of_the_level_drops_what_was_undone_before_it() {
        let h = History { done: Vec::new(), undone: vec![(dial("late", None), 3, 3), (dial("early", None), 1, 5)] };
        let redo = |newest| h.in_turn(false, true, newest).map(|(serial, _)| serial).collect::<Vec<_>>();
        assert_eq!((redo(3), redo(5), redo(6)), (vec![1, 3], vec![1], vec![]));
        assert!(h.in_turn(false, false, 0).next().is_none(), "a dial is not in its turn with another tool in hand");
    }
}
