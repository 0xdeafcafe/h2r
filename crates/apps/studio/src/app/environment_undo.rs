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
use std::time::Duration;

use map::TagId;
use sky_light::world::SkyWorld;
use timeline::host_clock::Instant;

use super::App;
use super::environment::{self as env, CycleKind, EnvDoc};
use super::world_tool::WorldTool;

/// How long a pause ends a drag: changes of one control closer together
/// than this are one step.
pub const MERGE: Duration = Duration::from_millis(500);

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
    /// The level's own sky, with the light it had set.
    LevelSky(env::level_sky::Before),
    /// The level's own water.
    LevelWater(env::level_water::Before),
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

    /// A word for what it changes, for the status line.
    fn what(&self) -> String {
        match self {
            Step::Dial { name, .. } => format!("the {name} dial"),
            Step::Draft { edit, .. } => edit.word(),
            Step::WorldTag(_) | Step::WorldDraft(_) => "the world".into(),
            Step::Clouds => "the clouds".into(),
            Step::LevelSky(_) => "the level's sky".into(),
            Step::LevelWater(_) => "the level's water".into(),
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
            && now.duration_since(*at) < MERGE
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

    /// Drops the steps of a sky and a water that are no longer the ones held:
    /// another package's are.
    pub(super) fn forget_level_docs(&mut self) {
        let other = |step: &Step| !matches!(step, Step::LevelSky(_) | Step::LevelWater(_));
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

impl App {
    /// Whether Undo and Redo are the Sky tool's: it is the level's
    /// tab in front, a pane of the level's own sky or water is
    /// (`App::level_docs_in_front`), the Light tool's is and a dial was the
    /// last thing changed, or the Fog tool's is and the sky, which has the air
    /// of a map made here, was.
    pub(super) fn environment_takes_undo(&self) -> bool {
        use super::level_tab::LevelTab;
        let env = &self.pairing.environment;
        match self.level_tab() {
            Some(LevelTab::Environment) => true,
            Some(LevelTab::Lighting) if env.history.dial_at == Some(self.session.step_serial()) => true,
            _ if self.world_tool() == WorldTool::Fog && env.history.sky_at == Some(self.session.step_serial()) => true,
            _ => env.own.in_front,
        }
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
            Step::Clouds => {
                if !undo {
                    return Err("the clouds' undo has no redo".into());
                }
                if !super::clouds::undo(self) {
                    return Err("nothing to undo in the clouds".into());
                }
                return Ok(());
            }
            Step::LevelSky(before) => Step::LevelSky(before.put_back(self)?),
            Step::LevelWater(before) => Step::LevelWater(before.put_back(self)),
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
