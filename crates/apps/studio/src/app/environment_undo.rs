//! Undo and redo for the Sky tool (docs/apps/studio/light-lens.md,
//! "Undo").
//!
//! Cmd+Z in the Sky tool takes back its own last edit, whatever
//! kind: a dial, the time of day or sun (the draft), the map's world, or
//! the clouds. Each kind lives in a different place (the renderer's
//! parameters, [`EnvState::draft`], the drafts over the sources of the world
//! and the clouds), so the edits are listed here in the order they were
//! made and each step puts its own kind back.
//!
//! An edit of the clouds or the world of an open map that holds their tag is
//! not listed: it is the tag document's own step, which the Sky tool takes in
//! its turn ([`App::environment_step`]) and the map's timeline has whatever
//! tool is in hand. One edit is one step in one list.
//!
//! A drag is one step: a change of the same control within [`MERGE`] of its
//! last change joins the step before it. A typed value commits as one
//! change, so it is a step of its own, and Cmd+Z right after it takes it
//! back: nothing waits for the field to let go.
//!
//! Every step is numbered on the map's counter ([`super::TagDoc::step_clock`]).
//! The Fog tool changes the air, which is a step here, and the mist, which is
//! one of the level's; the Light tool changes the dials and the level's
//! lights; the Water tool the level's water, its rectangles and the ground.
//! With one of them in hand these steps are in the map's timeline
//! (`app::map_undo`), so Undo and Redo go in the order the changes were made.
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ::content::fog_doc::LevelFog;
use level_packs::water_authored::Doc as Placed;
use sky_edit::Sky;
use sky_light::world::SkyWorld;
use timeline::host_clock::Instant;

use super::{App, clouds, shell};
use super::environment::{self as env, CycleKind, EnvDoc};
use super::step_order::{Steps, next_on};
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
    /// The map's world, in the draft over its source (the world before).
    WorldDraft(Option<SkyWorld>),
    /// The cloud layer, in the draft over its source (the layer before).
    Clouds(clouds::Layer),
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
    /// The styles of placed water and of what the level came with.
    placed: Option<Box<Placed>>,
    /// The mist of a map made here ([`crate::app::level_fog`]).
    fog: Option<LevelFog>,
    /// The clouds with depth, all of them.
    clouds: Option<clouds::Layer>,
    tags: Vec<TagBytes>,
    /// The mood the level has, and what of it no other part keeps.
    mood: Option<Box<super::mood::Before>>,
    /// What was changed, for the status line.
    what: &'static str,
}

impl ManyBefore {
    /// Takes in what a later frame of the run changed first.
    fn join(&mut self, later: ManyBefore) {
        self.sky = self.sky.take().or(later.sky);
        self.water = self.water.take().or(later.water);
        self.placed = self.placed.take().or(later.placed);
        self.fog = self.fog.take().or(later.fog);
        self.clouds = self.clouds.take().or(later.clouds);
        self.mood = self.mood.take().or(later.mood);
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
        match self {
            Step::LevelSky(before) => before.is_drag(),
            Step::LevelWater(before) => before.is_drag(),
            _ => false,
        }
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
            Step::WorldDraft(_) => "the world".into(),
            Step::Clouds(_) | Step::LevelClouds(_) => "the clouds".into(),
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

/// The edits made and those undone.
#[derive(Debug, Default)]
pub struct History {
    steps: Steps<Step>,
    /// When the newest step was made or last joined; `None` once one was
    /// undone or done again, which ends a drag.
    at: Option<Instant>,
}

impl History {
    /// A fresh press on a dial or a key starts another gesture even within MERGE.
    pub(crate) fn begin_gesture(&mut self) {
        self.at = None;
    }

    /// Notes an edit whose state before is `step`, made at `now`. A change
    /// of the control the last step is of, soon after it, joins that step
    /// unless another step was made between them, here or anywhere `clock`
    /// numbers the steps of.
    pub fn note(&mut self, step: Step, clock: &AtomicU64, now: Instant) {
        let soon = self.at.is_some_and(|at| now.duration_since(at) < MERGE);
        let joins = self.steps.newest().is_some_and(|last| {
            last.step.same_control(&step) && (last.step.is_held() || (soon && last.number == clock.load(Ordering::Relaxed)))
        });
        if joins {
            self.steps.join();
            self.at = Some(now);
        } else {
            self.push(step, next_on(clock), now);
        }
    }

    /// Adds a step that joins no other.
    fn push(&mut self, step: Step, number: u64, now: Instant) {
        self.steps.push(step, number);
        self.at = Some(now);
    }

    /// Notes a frame of a change of many colours: one step, however long
    /// the change takes. `clock` numbers the steps of the map.
    fn note_many(&mut self, before: ManyBefore, clock: &AtomicU64, now: Instant) {
        let newest = self.steps.newest().map(|last| last.number);
        if self.is_many(before.run)
            && newest == Some(clock.load(Ordering::Relaxed))
            && let Some(Step::LevelColours(first)) = self.steps.join()
        {
            first.join(before);
            self.at = Some(now);
        } else {
            self.push(Step::LevelColours(before), next_on(clock), now);
        }
    }

    /// The steps Undo (`undo`), or Redo, takes, the next one first.
    fn steps(&self, undo: bool) -> impl Iterator<Item = &Step> {
        self.steps.steps(undo).map(|made| &made.step)
    }

    /// The steps the map's Undo, or Redo, takes in their turn, each with its
    /// number: `all` of them, or the changes of colours it can take before it
    /// meets another of the sky's edits. `made` is the number of the newest
    /// step of the timeline ([`Steps::in_turn`]).
    fn in_turn(&self, undo: bool, all: bool, made: u64) -> impl Iterator<Item = (u64, &Step)> {
        let steps = self.steps.in_turn(undo, made).map(|made| (made.number, &made.step));
        steps.take_while(move |(_, step)| all || matches!(step, Step::LevelColours(_)))
    }

    /// Whether the newest step is the change of colours `run`.
    fn is_many(&self, run: u64) -> bool {
        self.steps(true).next().is_some_and(|step| matches!(step, Step::LevelColours(many) if many.run == run))
    }

    pub fn can_undo(&self) -> bool {
        self.steps.can(true)
    }

    pub fn can_redo(&self) -> bool {
        self.steps.can(false)
    }

    pub fn clear(&mut self) {
        self.steps.clear();
    }

    /// Drops the steps of the documents that are no longer the ones held:
    /// another package's are.
    pub(super) fn forget_level_docs(&mut self) {
        self.steps.retain(|step| !matches!(step, Step::LevelSky(_) | Step::LevelWater(_) | Step::LevelClouds(_) | Step::LevelColours(_)));
    }
}

/// Notes an edit whose state before is `step`.
pub(super) fn note(app: &mut App, step: Step) {
    let clock = app.tags.step_clock();
    app.pairing.environment.history.note(step, &clock, Instant::now());
}

/// Notes a frame of a change of many colours.
fn note_many(app: &mut App, before: ManyBefore) {
    let clock = app.tags.step_clock();
    app.pairing.environment.history.note_many(before, &clock, Instant::now());
}

/// Notes an edit that joins no other.
fn note_alone(app: &mut App, step: Step) {
    let number = next_on(&app.tags.step_clock());
    app.pairing.environment.history.push(step, number, Instant::now());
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

/// Notes an edit of the draft of the map's world, which was `before`.
pub fn note_world(app: &mut App, before: Option<SkyWorld>) {
    note_alone(app, Step::WorldDraft(before));
}

/// Notes an edit of the draft of the map's clouds, which were `before`.
pub fn note_clouds(app: &mut App, before: clouds::Layer) {
    note_alone(app, Step::Clouds(before));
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
    match app.pairing.environment.history.steps(true).next() {
        Some(Step::LevelClouds(before)) => Some(*before),
        _ => None,
    }
}

/// Takes the newest step out of the list, when it is one of the clouds', for
/// who puts them back: the clouds it goes back to.
pub(super) fn take_clouds(app: &mut App) -> Option<Option<clouds::Layer>> {
    let history = &mut app.pairing.environment.history;
    let before = match history.steps(true).next()? {
        Step::Clouds(before) => Some(*before),
        Step::LevelClouds(before) => *before,
        _ => return None,
    };
    history.steps.take(true);
    Some(before)
}

impl App {
    /// The level's own sky as it was before the newest change of it that Undo
    /// can take back.
    pub(super) fn sky_step(&self) -> Option<&env::level_sky::Before> {
        self.pairing.environment.history.steps(true).find_map(|step| match step {
            Step::LevelSky(before) => Some(before),
            Step::LevelColours(many) => many.sky.as_ref(),
            _ => None,
        })
    }

    /// Whether Undo and Redo are the Sky tool's: it is the level's
    /// tab in front, a pane of the level's own sky or water is
    /// (`App::level_docs_in_front`), or many of their colours are being changed
    /// together (`app::colours`). In the Fog, the Light and the Water tool its
    /// steps are taken with the map's, each in its turn
    /// ([`Self::environment_turn`]).
    pub(super) fn environment_takes_undo(&self) -> bool {
        use super::level_tab::LevelTab;
        match self.level_tab() {
            _ if self.water_in_turn() => false,
            Some(LevelTab::Environment | LevelTab::Sky) => true,
            _ => self.pairing.environment.own.in_front || self.colours_on_level_docs(),
        }
    }

    /// Which of the steps are changes of the tool in hand, when its other
    /// changes are the level's own steps or another document's: with the Fog
    /// tool those of the sky, which has the air of a map made here, with the
    /// Light tool the dials, and with the Water tool those of the level's
    /// water.
    pub(super) fn environment_turn(&self) -> Option<fn(&Step) -> bool> {
        use super::level_tab::LevelTab;
        if self.front_page() != shell::Page::World {
            return None;
        }
        match self.level_tab() {
            _ if self.world_tool() == WorldTool::Fog => Some(|step| matches!(step, Step::LevelSky(_))),
            _ if self.world_tool() == WorldTool::Water => Some(|step| matches!(step, Step::LevelWater(_))),
            Some(LevelTab::Lighting) => Some(|step| matches!(step, Step::Dial { .. })),
            _ => None,
        }
    }

    /// The steps the map's Undo, or Redo, takes in their turn, each with its
    /// number, the next one first. They are all of them once the tool in hand
    /// has made one ([`Self::environment_turn`]), for what lies over it is
    /// taken first; else the changes of many colours, and one another of the
    /// sky's edits lies over waits. `made` is the number of the newest step of
    /// the timeline.
    fn environment_in_turn(&self, undo: bool, made: u64) -> impl Iterator<Item = (u64, &Step)> {
        let history = &self.pairing.environment.history;
        let all = self.environment_turn().is_some_and(|own| history.steps(true).chain(history.steps(false)).any(own));
        history.in_turn(undo, all, made)
    }

    /// The number of the step of this history the map's Undo, or Redo, takes
    /// next.
    pub(super) fn environment_next(&self, undo: bool) -> Option<u64> {
        self.environment_in_turn(undo, self.map_made()).next().map(|(number, _)| number)
    }

    /// The newest number a step of this history in the map's timeline has,
    /// undone or not.
    pub(super) fn environment_made(&self) -> Option<u64> {
        let steps = self.environment_in_turn(true, 0).chain(self.environment_in_turn(false, 0));
        steps.map(|(number, _)| number).max()
    }

    /// The number of each of those steps, the next one first, and what it does.
    pub(super) fn environment_steps(&self, undo: bool) -> impl Iterator<Item = (u64, String)> {
        self.environment_in_turn(undo, self.map_made()).map(|(number, step)| (number, step.does()))
    }

    /// The same of every step of the list, whatever tool is in hand. `made` is
    /// the number of the newest step of the timeline it is asked for.
    pub(super) fn environment_list(&self, undo: bool, made: u64) -> impl Iterator<Item = (u64, String)> {
        self.pairing.environment.history.in_turn(undo, true, made).map(|(number, step)| (number, step.does()))
    }

    /// The number of the step Undo (`undo`), or Redo, takes next, when that is
    /// a change of the level's own sky, water or clouds.
    #[cfg(feature = "native")]
    pub(super) fn level_docs_next(&self, undo: bool, made: u64) -> Option<u64> {
        let (number, step) = self.pairing.environment.history.in_turn(undo, true, made).next()?;
        matches!(step, Step::LevelSky(_) | Step::LevelWater(_) | Step::LevelClouds(_)).then_some(number)
    }

    /// The newest number a step of the list has, undone or not.
    pub(super) fn environment_list_made(&self) -> Option<u64> {
        self.pairing.environment.history.steps.made()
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
        let before = ManyBefore { run, sky: sky_was, water: water_was, placed: None, fog: None, clouds: None, mood: None, tags: tags_were, what };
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

    /// Changes the level's own water with `ops` and the document of its placed
    /// and built-in water to `placed`, as one step of Undo, and every call
    /// with the same `run` ([`Self::environment_run`]) as that step. Both are
    /// done, or neither.
    pub(super) fn level_waters_change(&mut self, run: u64, ops: &[water_edit::Op], placed: Option<Placed>) -> Result<(), String> {
        let water_was = env::level_water::unlisted(self, ops)?;
        let placed_was = match placed.map(|doc| self.desk_mut().water_swap(doc)).transpose() {
            Ok(was) => was.map(Box::new),
            Err(why) => {
                if let Some(was) = water_was {
                    was.put_back(self);
                }
                return Err(why);
            }
        };
        if water_was.is_some() || placed_was.is_some() {
            let what = "the level's water";
            note_many(self, ManyBefore { run, sky: None, water: water_was, placed: placed_was, fog: None, clouds: None, mood: None, tags: Vec::new(), what });
        }
        Ok(())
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
            note_many(self, ManyBefore { run, sky: sky_was, water: None, placed: None, fog: fog_was, clouds: None, mood: None, tags: Vec::new(), what });
        }
        Ok(())
    }

    /// Gives the level a sky, its fog and, with `clouds`, another layer of them as
    /// one step of Undo, and every call with the same `run`
    /// ([`Self::environment_run`]) as that step. All of it is done, or none.
    /// `what` names it in the status line.
    pub(super) fn level_look_change(&mut self, run: u64, what: &'static str, sky: Sky, fog: LevelFog, clouds: Option<clouds::Layer>) -> Result<(), String> {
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
            note_many(self, ManyBefore { run, sky: sky_was, water: None, placed: None, fog: fog_was, clouds: clouds_was, mood: None, tags: Vec::new(), what });
        }
        Ok(())
    }

    /// Notes that the level had another mood, as part of the change `run`.
    pub(super) fn level_mood_noted(&mut self, run: u64, what: &'static str, before: super::mood::Before) {
        let mood = Some(Box::new(before));
        note_many(self, ManyBefore { run, sky: None, water: None, placed: None, fog: None, clouds: None, mood, tags: Vec::new(), what });
    }

    /// Takes the change `run` back and forgets it. Whether it was the newest
    /// step: one that is not is left.
    pub(super) fn level_colours_take_back(&mut self, run: u64) -> Result<bool, String> {
        if !self.pairing.environment.history.is_many(run) {
            return Ok(false);
        }
        let Some(taken) = self.pairing.environment.history.steps.take(true) else { return Ok(false) };
        self.take_step(taken.step, taken.number, true)?;
        self.pairing.environment.history.steps.take(false);
        Ok(true)
    }

    /// One step of the list, with none of the tags' own
    /// ([`Self::environment_step`] has them in their turn). `false` with none
    /// to take.
    pub(super) fn environment_undo_redo(&mut self, undo: bool) -> bool {
        // A step is of the level that is open.
        let _ = env::level_docs::follow(self);
        let Some(taken) = self.pairing.environment.history.steps.take(undo) else { return false };
        let what = taken.step.what();
        match self.take_step(taken.step, taken.number, undo) {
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
    fn take_step(&mut self, step: Step, number: u64, undo: bool) -> Result<(), String> {
        self.pairing.environment.history.at = None;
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
            Step::WorldDraft(before) => {
                let env = &mut self.pairing.environment;
                let now = Step::WorldDraft(env.world_draft);
                env.world_draft = before;
                env.world = None;
                env::sync_world(self);
                now
            }
            // `None` is that they are the same already.
            Step::Clouds(before) => Step::Clouds(clouds::put_unlisted(self, before)?.unwrap_or(before)),
            Step::LevelClouds(before) => Step::LevelClouds(env::level_clouds::swap(self, before)),
            Step::LevelSky(before) => Step::LevelSky(before.put_back(self)?),
            Step::LevelWater(before) => Step::LevelWater(before.put_back(self)),
            Step::LevelColours(ManyBefore { run, sky, water, placed, fog, clouds, mood, tags, what }) => {
                // The parts that can be refused go first. No step has tags and
                // one of the others.
                let placed = placed.map(|before| self.desk_mut().water_swap(*before)).transpose()?.map(Box::new);
                let clouds = clouds.map(|before| clouds::put_unlisted(self, before)).transpose()?.flatten();
                let tags = self.tags.write_unlisted(COLOURS, tags)?;
                if !tags.is_empty() {
                    self.push_tag_patches();
                }
                let fog = fog.map(|before| self.session.swap_fog(before)).transpose().map_err(|e| e.to_string())?;
                // The sky puts back all of the draft, some of which is the
                // mood's: that is read before it and put back after it.
                let mood_now = mood.is_some().then(|| Box::new(super::mood::Before::now(self)));
                let sky = sky.map(|before| before.put_back(self)).transpose()?;
                if let Some(before) = mood {
                    before.put_back(self)?;
                }
                Step::LevelColours(ManyBefore {
                    run,
                    sky,
                    water: water.map(|before| before.put_back(self)),
                    placed,
                    fog,
                    clouds,
                    mood: mood_now,
                    tags,
                    what,
                })
            }
        };
        let clock = self.tags.step_clock();
        self.pairing.environment.history.steps.took(inverse, number, undo, &clock);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dial(name: &str, was: Option<f64>) -> Step {
        Step::Dial { name: name.into(), was }
    }

    /// The steps made, oldest first, each with its number.
    fn done(h: &History) -> Vec<(Step, u64)> {
        let mut done: Vec<_> = h.steps.steps(true).map(|made| (made.step.clone(), made.number)).collect();
        done.reverse();
        done
    }

    #[test]
    fn a_fresh_press_ends_the_previous_gesture_at_the_same_instant() {
        let mut history = History::default();
        let clock = AtomicU64::new(0);
        let now = Instant::now();
        history.note(dial("hour", None), &clock, now);
        history.begin_gesture();
        history.note(dial("hour", Some(18.0)), &clock, now);
        assert_eq!(done(&history).len(), 2);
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
        assert_eq!(done(&h).len(), 1, "each change within half a second of the last joins the drag");
        assert_eq!(done(&h)[0].0, dial("atmo.mie", None), "the step holds the value before the drag");
        note(&mut h, dial("atmo.mie", Some(2.0)), 1200);
        assert_eq!(done(&h).len(), 2, "a pause ends the drag");
        note(&mut h, dial("sky.cloud", None), 1250);
        assert_eq!(done(&h).len(), 3, "another control is a step of its own");
        assert_eq!(done(&h).iter().map(|made| made.1).collect::<Vec<_>>(), [7, 8, 9], "a number each");
        next_on(&clock);
        note(&mut h, dial("sky.cloud", Some(1.0)), 1300);
        assert_eq!((done(&h).len(), done(&h)[3].1), (4, 11), "a step made elsewhere came between");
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
        assert_eq!(done(&h).len(), 2, "the pick, then the one drag");
        h.note(draft(body(1, "size")), &clock, at(200));
        h.note(draft(body(2, "size")), &clock, at(250));
        assert_eq!(done(&h).len(), 4, "another control and another body are their own");
        h.note(draft(DraftEdit::Reset), &clock, at(300));
        h.note(draft(DraftEdit::Choice), &clock, at(350));
        assert_eq!(done(&h).len(), 6, "a reset and a switch back to the original");
        h.note(draft(DraftEdit::Time), &clock, at(400));
        h.note(draft(DraftEdit::Time), &clock, at(450));
        let done = done(&h);
        assert_eq!(done.len(), 7, "time edits join each other, not the sky's");
        assert_eq!(done[0].0.what(), "the sky preset");
        assert_eq!(done[6].0.what(), "the time of day");
        assert_eq!(done[1].0.what(), "the yaw of sky body 1");
    }

    #[test]
    fn an_edit_clears_what_was_undone() {
        let t0 = Instant::now();
        let clock = AtomicU64::default();
        let mut h = History::default();
        h.note(dial("a", None), &clock, t0);
        h.note(dial("b", None), &clock, t0);
        let taken = h.steps.take(true).unwrap();
        h.steps.took(taken.step, taken.number, true, &clock);
        assert!(h.steps.can(false));
        h.note(dial("a", Some(1.0)), &clock, t0);
        assert!(!h.steps.can(false) && h.steps.can(true));
    }

    #[test]
    fn a_dial_is_not_in_its_turn_with_another_tool_in_hand() {
        let clock = AtomicU64::default();
        let mut h = History::default();
        h.note(dial("a", None), &clock, Instant::now());
        let taken = |all| h.in_turn(true, all, 0).map(|(number, _)| number).collect::<Vec<_>>();
        assert_eq!((taken(true), taken(false)), (vec![1], vec![]));
    }
}
