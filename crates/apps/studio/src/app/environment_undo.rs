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
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ::content::fog_doc::LevelFog;
use map::TagId;
use sky_edit::Sky;
use sky_light::world::SkyWorld;
use timeline::host_clock::Instant;

use super::{App, clouds};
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
    /// When it was made beside the map's other steps
    /// ([`super::TagDoc::next_step`]): Undo in any of the map's tools takes
    /// it in its turn (`app::map_undo`).
    serial: u64,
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
    done: Vec<(Step, Instant)>,
    undone: Vec<Step>,
    /// The last of the level's own steps when a dial was last set.
    dial_at: Option<Option<u64>>,
    /// The same when the level's own sky last changed.
    sky_at: Option<Option<u64>>,
}

impl History {
    /// Notes an edit whose state before is `step`, made at `now`. A change
    /// of the control the last step is of, soon after it, joins that step.
    pub fn note(&mut self, step: Step, now: Instant) {
        self.undone.clear();
        if let Some((last, at)) = self.done.last_mut()
            && last.same_control(&step)
            && (last.is_held() || now.duration_since(*at) < MERGE)
        {
            *at = now;
            return;
        }
        self.done.push((step, now));
    }

    /// [`Self::note`] for a step of the level's own sky, made when `last` was
    /// the last of the level's own steps.
    pub fn note_sky(&mut self, step: Step, now: Instant, last: Option<u64>) {
        self.note(step, now);
        self.sky_at = Some(last);
    }

    /// Notes a frame of a change of many colours: one step, however long
    /// the change takes. `clock` numbers the steps of the map.
    fn note_many(&mut self, before: ManyBefore, clock: &AtomicU64, now: Instant) {
        self.undone.clear();
        match self.done.last_mut() {
            Some((Step::LevelColours(first), at)) if first.run == before.run && first.serial == clock.load(Ordering::Relaxed) => {
                first.join(before);
                *at = now;
            }
            _ => self.done.push((Step::LevelColours(ManyBefore { serial: clock.fetch_add(1, Ordering::Relaxed) + 1, ..before }), now)),
        }
    }

    /// The number of the change of colours Undo would take next, or Redo.
    fn many_next(&self, undo: bool) -> Option<u64> {
        let step = if undo { self.done.last().map(|(step, _)| step) } else { self.undone.last() };
        match step? {
            Step::LevelColours(many) => Some(many.serial),
            _ => None,
        }
    }

    /// What each step Undo (`undo`), or Redo, takes does, the next one first.
    pub fn names(&self, undo: bool) -> impl Iterator<Item = String> {
        let done = self.done.iter().rev().filter(move |_| undo).map(|(step, _)| step);
        done.chain(self.undone.iter().rev().filter(move |_| !undo)).map(Step::does)
    }

    /// The number of each change of colours the map's Undo, or Redo, can take
    /// before it meets another of the sky's edits, and what it does.
    pub fn many(&self, undo: bool) -> impl Iterator<Item = (u64, String)> {
        let done = self.done.iter().rev().filter(move |_| undo).map(|(step, _)| step);
        done.chain(self.undone.iter().rev().filter(move |_| !undo)).map_while(|step| match step {
            Step::LevelColours(many) => Some((many.serial, step.does())),
            _ => None,
        })
    }

    /// Whether the newest step is the change of colours `run`.
    fn is_many(&self, run: u64) -> bool {
        matches!(self.done.last(), Some((Step::LevelColours(many), _)) if many.run == run)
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
        self.done.retain(|(step, _)| other(step));
        self.undone.retain(other);
    }
}

/// Notes a dial's change: `name` as it stands now, before the edit.
pub fn note_dial(app: &mut App, name: &str) {
    let was = app.pairing.engine.param(name).and_then(|row| row["set"].as_bool().unwrap_or(false).then(|| row["value"].as_f64()).flatten());
    app.pairing.environment.history.note(Step::Dial { name: name.to_owned(), was }, Instant::now());
}

/// Sets a dial as a step of the history: the one place a dial of the tool
/// is changed (the UI's and `light.set`'s).
pub fn set_dial(app: &mut App, name: &str, value: Option<f64>) {
    note_dial(app, name);
    app.pairing.environment.history.dial_at = Some(app.session.step_serial());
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
    let env = &mut app.pairing.environment;
    let step = Step::Draft { doc: Box::new(env.draft.clone()), hour: env.hour, edit };
    env.history.note(step, Instant::now());
}

/// Notes an edit of the map's world: its tag document's, or (no such tag
/// in the open map) the draft's `before`.
pub fn note_world(app: &mut App, tag: Option<TagId>, before: Option<SkyWorld>) {
    let step = tag.map_or(Step::WorldDraft(before), Step::WorldTag);
    app.pairing.environment.history.done.push((step, Instant::now()));
    app.pairing.environment.history.undone.clear();
}

/// Notes a cloud edit (`app::clouds`' own stack holds the layer before).
pub fn note_clouds(app: &mut App) {
    app.pairing.environment.history.done.push((Step::Clouds, Instant::now()));
    app.pairing.environment.history.undone.clear();
}

/// Notes an edit of the clouds the page keeps for the level, which were
/// `before`.
#[cfg_attr(all(feature = "native", not(test)), allow(dead_code))]
pub(super) fn note_level_clouds(app: &mut App, before: Option<clouds::Layer>) {
    app.pairing.environment.history.done.push((Step::LevelClouds(before), Instant::now()));
    app.pairing.environment.history.undone.clear();
}

/// The clouds the newest step goes back to, when it is one of theirs.
#[cfg(any(test, not(feature = "native")))]
pub(super) fn last_level_clouds(app: &App) -> Option<Option<clouds::Layer>> {
    match app.pairing.environment.history.done.last() {
        Some((Step::LevelClouds(before), _)) => Some(*before),
        _ => None,
    }
}

/// Drops the clouds' last step, which was taken back where it was made.
pub(super) fn forget_clouds(app: &mut App) {
    let done = &mut app.pairing.environment.history.done;
    if matches!(done.last(), Some((Step::Clouds | Step::LevelClouds(_), _))) {
        done.pop();
    }
}

impl App {
    /// Whether Undo and Redo are the Sky tool's: it is the level's
    /// tab in front, a pane of the level's own sky or water is
    /// (`App::level_docs_in_front`), many of their colours are being changed
    /// together (`app::colours`), the Light tool's is and a dial was the
    /// last thing changed, or the Fog tool's is and the sky, which has the air
    /// of a map made here, was.
    pub(super) fn environment_takes_undo(&self) -> bool {
        use super::level_tab::LevelTab;
        let env = &self.pairing.environment;
        match self.level_tab() {
            Some(LevelTab::Environment | LevelTab::Sky) => true,
            Some(LevelTab::Lighting) if env.history.dial_at == Some(self.session.step_serial()) => true,
            _ if self.world_tool() == WorldTool::Fog && env.history.sky_at == Some(self.session.step_serial()) => true,
            _ => env.own.in_front || self.colours_on_level_docs(),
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
        let before = ManyBefore { run, serial: 0, sky: sky_was, water: water_was, fog: None, clouds: None, tags: tags_were, what };
        if before.sky.is_some() || before.water.is_some() || !before.tags.is_empty() {
            let clock = self.tags.step_clock();
            self.pairing.environment.history.note_many(before, &clock, Instant::now());
        }
        Ok(())
    }

    /// Changes the air of a map made here, which is its sky's, and its mist as
    /// one step of Undo. Both are done, or neither.
    pub(super) fn level_fog_change(&mut self, sky: &[sky_edit::Op], fog: LevelFog) -> Result<(), String> {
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
            let clock = self.tags.step_clock();
            // No other change has this number, so none joins it.
            let run = clock.load(Ordering::Relaxed);
            let what = "the level's fog";
            let before = ManyBefore { run, serial: 0, sky: sky_was, water: None, fog: fog_was, clouds: None, tags: Vec::new(), what };
            self.pairing.environment.history.note_many(before, &clock, Instant::now());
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
            let clock = self.tags.step_clock();
            // No other change has this number, so none joins it.
            let run = clock.load(Ordering::Relaxed);
            let what = "the ready-made look";
            let before = ManyBefore { run, serial: 0, sky: sky_was, water: None, fog: fog_was, clouds: clouds_was, tags: Vec::new(), what };
            self.pairing.environment.history.note_many(before, &clock, Instant::now());
        }
        Ok(())
    }

    /// The number of the change of many colours the map's Undo, or Redo,
    /// takes in its turn: one another of the sky's edits lies over waits.
    pub(super) fn level_colours_next(&self, undo: bool) -> Option<u64> {
        self.pairing.environment.history.many_next(undo)
    }

    /// Takes the change `run` back and forgets it. Whether it was the newest
    /// step: one that is not is left.
    pub(super) fn level_colours_take_back(&mut self, run: u64) -> Result<bool, String> {
        if !self.pairing.environment.history.is_many(run) {
            return Ok(false);
        }
        let Some((step, _)) = self.pairing.environment.history.done.pop() else { return Ok(false) };
        self.take_step(step, true)?;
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
            if undo { h.done.pop().map(|(s, _)| s) } else { h.undone.pop() }
        };
        let Some(step) = step else { return false };
        let what = step.what();
        match self.take_step(step, undo) {
            Ok(()) => {
                let verb = if undo { "undid" } else { "redid" };
                self.info(format!("{verb} {what}"));
            }
            Err(why) => self.error(why),
        }
        true
    }

    /// Puts `step` back and keeps its inverse for the other direction.
    fn take_step(&mut self, step: Step, undo: bool) -> Result<(), String> {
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
            Step::LevelColours(ManyBefore { run, serial, sky, water, fog, clouds, tags, what }) => {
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
                    serial,
                    sky: sky.map(|before| before.put_back(self)).transpose()?,
                    water: water.map(|before| before.put_back(self)),
                    fog,
                    clouds,
                    tags,
                    what,
                })
            }
        };
        let h = &mut self.pairing.environment.history;
        if undo { h.undone.push(inverse) } else { h.done.push((inverse, Instant::now().checked_sub(MERGE).unwrap_or_else(Instant::now))) }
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
        let mut h = History::default();
        h.note(dial("atmo.mie", None), t0);
        h.note(dial("atmo.mie", Some(1.0)), t0 + Duration::from_millis(100));
        h.note(dial("atmo.mie", Some(1.5)), t0 + Duration::from_millis(550));
        assert_eq!(h.done.len(), 1, "each change within half a second of the last joins the drag");
        assert_eq!(h.done[0].0, dial("atmo.mie", None), "the step holds the value before the drag");
        h.note(dial("atmo.mie", Some(2.0)), t0 + Duration::from_millis(1200));
        assert_eq!(h.done.len(), 2, "a pause ends the drag");
        h.note(dial("sky.cloud", None), t0 + Duration::from_millis(1250));
        assert_eq!(h.done.len(), 3, "another control is a step of its own");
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
        let mut h = History::default();
        h.note(draft(DraftEdit::Pick), at(0));
        h.note(draft(body(1, "yaw")), at(50));
        h.note(draft(body(1, "yaw")), at(100));
        h.note(draft(body(1, "yaw")), at(150));
        assert_eq!(h.done.len(), 2, "the pick, then the one drag");
        h.note(draft(body(1, "size")), at(200));
        h.note(draft(body(2, "size")), at(250));
        assert_eq!(h.done.len(), 4, "another control and another body are their own");
        h.note(draft(DraftEdit::Reset), at(300));
        h.note(draft(DraftEdit::Choice), at(350));
        assert_eq!(h.done.len(), 6, "a reset and a switch back to the original");
        h.note(draft(DraftEdit::Time), at(400));
        h.note(draft(DraftEdit::Time), at(450));
        assert_eq!(h.done.len(), 7, "time edits join each other, not the sky's");
        assert_eq!(h.done[0].0.what(), "the sky preset");
        assert_eq!(h.done[6].0.what(), "the time of day");
        assert_eq!(h.done[1].0.what(), "the yaw of sky body 1");
    }

    #[test]
    fn an_edit_clears_what_was_undone() {
        let t0 = Instant::now();
        let mut h = History::default();
        h.note(dial("a", None), t0);
        h.undone.push(dial("b", None));
        h.note(dial("c", None), t0);
        assert!(!h.can_redo() && h.can_undo());
    }
}
