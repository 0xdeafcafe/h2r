//! The VR page's state (docs/apps/studio/design/vr.md): what its picture
//! shows, the eye frames ([`frames`]), the hold and the scope of each weapon
//! ([`hold`]), the stream's pacing, the key map, and one history of edits
//! over all of it. `play::vr_desk` reads the game and does what is asked for
//! in [`Ask`]; nothing here calls it.

pub mod frames;
pub mod hold;
pub mod runs;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use agent_proto_vr::VrStreamMeasureParams;
use serde_json::Value;
use vr_grip::VrGripDoc;
use workspace::vr_tuning::{self, Pacing};

use crate::play::vr_bench::{Class, Hold as Reach, Slot};
use crate::play::vr_editor::Row;
use crate::play::vr_keys::KeyMap;

use frames::Frames;
use hold::{Docs, Hold};

/// The page is gone when it has not drawn for this long.
const HIDDEN_AFTER: Duration = Duration::from_millis(1500);
/// Steps kept, the oldest go first.
const STEPS: usize = 200;
const TUNING: &str = "tuning.vr.yaml";

/// What the page shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Picture,
    Hold,
    Frames,
}

impl View {
    pub const ALL: [View; 3] = [View::Picture, View::Hold, View::Frames];

    pub fn id(self) -> &'static str {
        match self {
            Self::Picture => "picture",
            Self::Hold => "hold",
            Self::Frames => "frames",
        }
    }

    pub fn parse(id: &str) -> Option<View> {
        Self::ALL.into_iter().find(|v| v.id() == id)
    }
}

/// Which picture of the game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum See {
    /// What the left eye has.
    #[default]
    Eye,
    Both,
    /// The player from outside, hands and gun.
    Body,
    /// The wide shot taken last.
    Wide,
}

impl See {
    pub const ALL: [See; 4] = [See::Eye, See::Both, See::Body, See::Wide];

    pub fn id(self) -> &'static str {
        match self {
            Self::Eye => "eye",
            Self::Both => "both",
            Self::Body => "body",
            Self::Wide => "wide",
        }
    }

    pub fn parse(id: &str) -> Option<See> {
        Self::ALL.into_iter().find(|v| v.id() == id)
    }
}

/// What the page asks of the game. `play::vr_desk` does each in turn.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Hold the weapon as this has it.
    Grip(VrGripDoc),
    Keys(KeyMap),
    /// The key map was written.
    KeysSaved(KeyMap),
    Setting { key: String, value: Value },
    Reach { class: Class, slot: Slot, hold: Reach },
    /// Start the stand-in for a headset, or end it.
    Measure(VrStreamMeasureParams),
}

/// One thing an edit sets: what a step puts back.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Pacing(Pacing),
    Docs { weapon: String, docs: Box<Docs> },
    Keys(KeyMap),
    Setting { key: String, value: Value },
    Reach { class: Class, slot: Slot, hold: Reach },
}

impl Edit {
    /// The two set the same thing.
    fn same(&self, other: &Edit) -> bool {
        match (self, other) {
            (Self::Pacing(_), Self::Pacing(_)) | (Self::Keys(_), Self::Keys(_)) => true,
            (Self::Docs { weapon: a, .. }, Self::Docs { weapon: b, .. }) => a == b,
            (Self::Setting { key: a, .. }, Self::Setting { key: b, .. }) => a == b,
            (Self::Reach { class: a, slot: x, .. }, Self::Reach { class: b, slot: y, .. }) => (a, x) == (b, y),
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Step {
    /// As the Edit menu says it: "Move Left hand".
    name: String,
    was: Edit,
    now: Edit,
}

/// The stream's pacing: as it is edited, as the file has it, as the game has it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PacingDesk {
    pub now: Pacing,
    pub saved: Pacing,
    /// What the game said it goes by, `None` before it did.
    pub in_force: Option<Pacing>,
}

#[derive(Debug, Default)]
pub struct VrDesk {
    pub view: View,
    pub see: See,
    pub frames: Frames,
    pub hold: Hold,
    pub pacing: PacingDesk,
    /// Why the game does not take the pacing, in its words.
    pub pacing_trouble: Option<String>,
    /// The reach of the hands and the aim's steadying the game was last
    /// seen to go by, whether that was chosen here, and what the file has.
    reach: Option<Reach>,
    reach_chosen: bool,
    reach_saved: Option<Reach>,
    pub keys: KeyMap,
    pub keys_saved: KeyMap,
    /// The action picked to be put on another button, by its slot.
    pub action: Option<&'static str>,
    /// The game's Video settings, as it lists them.
    pub settings: Vec<Row>,
    steps: Vec<Step>,
    undone: Vec<Step>,
    /// The last step still grows: a handle or a field is held.
    growing: bool,
    asks: Vec<Ask>,
    /// The `content/vr` edited.
    root: Option<PathBuf>,
    opened: bool,
    /// Why the files did not read.
    pub trouble: Option<String>,
    seen: Option<Instant>,
    lease: Option<Instant>,
}

impl VrDesk {
    /// Edit the files of `root`, a `content/vr`.
    pub fn open(&mut self, root: PathBuf) {
        self.opened = true;
        self.hold.list(&root);
        match std::fs::read_to_string(root.join(TUNING)).map_err(|e| format!("{TUNING}: {e}")).and_then(|t| read_tuning(&t)) {
            Ok((pacing, reach)) => {
                (self.pacing.now, self.pacing.saved) = (pacing, pacing);
                self.reach_saved = reach;
            }
            Err(why) => self.trouble = Some(why),
        }
        if self.hold.weapon.is_none()
            && let Some(first) = self.hold.names.first().cloned()
            && let Err(why) = self.hold.choose(&root, &first)
        {
            self.trouble = Some(why);
        }
        self.root = Some(root);
    }

    /// Open the `content/vr` this was started in or under, the first time.
    pub fn open_here(&mut self) {
        if std::mem::replace(&mut self.opened, true) {
            return;
        }
        let here = std::env::current_dir().unwrap_or_default();
        match here.ancestors().map(|d| d.join("content/vr")).find(|d| d.join(TUNING).is_file()) {
            Some(root) => self.open(root),
            None => self.trouble = Some("There is no content/vr here, so no weapon's hold can be edited".into()),
        }
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    fn at(&self) -> Result<PathBuf, String> {
        self.root.clone().ok_or_else(|| "there is no content/vr to edit".to_owned())
    }

    /// The page is drawn: it is read for.
    pub fn look(&mut self, now: Instant) {
        self.seen = Some(now);
    }

    pub fn looked_at(&self, now: Instant) -> bool {
        self.seen.is_some_and(|t| now.saturating_duration_since(t) < HIDDEN_AFTER)
    }

    /// Read the frames for `time` more though no page shows.
    pub fn watch(&mut self, now: Instant, time: Duration) {
        self.lease = (time > Duration::ZERO).then(|| now + time);
    }

    pub fn leased(&self, now: Instant) -> Duration {
        self.lease.map_or(Duration::ZERO, |end| end.saturating_duration_since(now))
    }

    /// Whether the frames should be read now.
    pub fn wants_frames(&self, now: Instant) -> bool {
        let page = self.looked_at(now) && self.view == View::Frames && self.frames.reads();
        page || self.frames.measuring() || !self.leased(now).is_zero()
    }

    pub fn ask(&mut self, what: Ask) {
        self.asks.push(what);
    }

    pub fn take_asks(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.asks)
    }

    /// Bring a weapon in front.
    pub fn choose_weapon(&mut self, name: &str) -> Result<(), String> {
        let root = self.at()?;
        self.hold.choose(&root, name)?;
        Ok(())
    }

    /// Bring the weapon of the tag at path `tag` in front.
    pub fn choose_tag(&mut self, tag: &str) -> Result<(), String> {
        let root = self.at()?;
        let is = |name: &&String| hold::read(&root, name).is_ok_and(|d| d.grip.weapon.eq_ignore_ascii_case(tag));
        let name = self.hold.names.iter().find(is).cloned();
        self.choose_weapon(&name.ok_or("No grip in content/vr is this weapon's")?)
    }

    // The history.

    /// A step from `was` to what is there now, called `name`. One that is
    /// still `held` grows with the next of the same thing.
    fn record(&mut self, name: String, was: Edit, now: Edit, held: bool) {
        if was == now {
            return;
        }
        self.undone.clear();
        match self.steps.last_mut() {
            Some(last) if self.growing && last.name == name && last.now.same(&now) => last.now = now,
            _ => {
                self.steps.push(Step { name, was, now });
                if self.steps.len() > STEPS {
                    self.steps.remove(0);
                }
            }
        }
        self.growing = held;
    }

    /// Nothing is held any more: the next edit is a step of its own.
    pub fn settle(&mut self) {
        self.growing = false;
        // A handle that came back to where it was is no step.
        if self.steps.last().is_some_and(|s| s.was == s.now) {
            self.steps.pop();
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.steps.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    /// What Undo or Redo would take.
    pub fn step_name(&self, undo: bool) -> Option<&str> {
        self.steps(undo).next()
    }

    /// Each step Undo or Redo takes, the next one first.
    pub fn steps(&self, undo: bool) -> impl Iterator<Item = &str> {
        let from = if undo { &self.steps } else { &self.undone };
        from.iter().rev().map(|s| s.name.as_str())
    }

    /// Take a step. Its name.
    pub fn step(&mut self, undo: bool) -> Option<String> {
        self.settle();
        let (from, to) = if undo { (&mut self.steps, &mut self.undone) } else { (&mut self.undone, &mut self.steps) };
        let step = from.pop()?;
        to.push(step.clone());
        self.put(if undo { step.was } else { step.now });
        Some(step.name)
    }

    /// Make what `edit` sets so, here and in the game.
    fn put(&mut self, edit: Edit) {
        match edit {
            Edit::Pacing(p) => self.pacing.now = p,
            Edit::Docs { weapon, docs } => {
                self.hold.weapon = Some(weapon.clone());
                self.set_docs(&weapon, *docs);
            }
            Edit::Keys(map) => {
                self.keys = map.clone();
                self.ask(Ask::Keys(map));
            }
            Edit::Setting { key, value } => self.ask(Ask::Setting { key, value }),
            Edit::Reach { class, slot, hold } => self.ask(Ask::Reach { class, slot, hold }),
        }
    }

    /// `weapon`'s docs are `docs`. The game takes the hand's hold at once.
    fn set_docs(&mut self, weapon: &str, docs: Docs) {
        let Some(open) = self.hold.open.get_mut(weapon) else { return };
        let moved = open.docs.grip.grip.p != docs.grip.grip.p;
        open.docs = docs;
        if moved {
            let grip = open.docs.grip.clone();
            // Only the newest matters.
            self.asks.retain(|a| !matches!(a, Ask::Grip(_)));
            self.ask(Ask::Grip(grip));
        }
    }

    // The edits.

    /// The weapon in front is held as `docs`: a step called `name`.
    pub fn edit_docs(&mut self, name: &str, docs: Docs, held: bool) -> Result<(), String> {
        docs.check()?;
        let (weapon, open) = self.hold.front().ok_or("no weapon is open")?;
        let (weapon, was) = (weapon.to_owned(), Box::new(open.docs.clone()));
        let step = |docs| Edit::Docs { weapon: weapon.clone(), docs };
        self.record(name.to_owned(), step(was), step(Box::new(docs.clone())), held);
        self.set_docs(&weapon, docs);
        Ok(())
    }

    pub fn edit_pacing(&mut self, key: &str, v: f32, held: bool) -> Result<(), String> {
        let to = self.pacing.now.with(key, v)?;
        let name = Pacing::ROWS.iter().find(|r| r.key == key).map_or(key, |r| r.name);
        self.put_pacing(&format!("Set {name}"), to, held)
    }

    pub fn put_pacing(&mut self, name: &str, to: Pacing, held: bool) -> Result<(), String> {
        to.check()?;
        self.record(name.to_owned(), Edit::Pacing(self.pacing.now), Edit::Pacing(to), held);
        (self.pacing.now, self.pacing_trouble) = (to, None);
        Ok(())
    }

    /// One of the game's own settings.
    pub fn edit_setting(&mut self, name: &str, key: &str, was: Value, value: Value) {
        let step = |value| Edit::Setting { key: key.to_owned(), value };
        self.record(format!("Set {name}"), step(was), step(value.clone()), false);
        self.ask(Ask::Setting { key: key.to_owned(), value });
    }

    /// The keys are `now` in the game's page: a press on the controller, or
    /// a call, moved one.
    pub fn keys_moved(&mut self, now: &KeyMap) {
        if *now != self.keys {
            self.record("Change a button".into(), Edit::Keys(self.keys.clone()), Edit::Keys(now.clone()), false);
            self.keys = now.clone();
        }
    }

    /// Set the key map.
    pub fn edit_keys(&mut self, name: &str, to: KeyMap) {
        if to != self.keys {
            self.record(name.to_owned(), Edit::Keys(self.keys.clone()), Edit::Keys(to.clone()), false);
            self.keys = to.clone();
            self.ask(Ask::Keys(to));
        }
    }

    /// The reach of one kind of weapon.
    pub fn edit_reach(&mut self, name: &str, of: (Class, Slot), was: Reach, to: Reach, held: bool) -> Result<(), String> {
        to.check()?;
        let step = |hold| Edit::Reach { class: of.0, slot: of.1, hold };
        self.record(format!("Set {name}"), step(was), step(to), held);
        self.ask(Ask::Reach { class: of.0, slot: of.1, hold: to });
        self.reach_chosen = true;
        Ok(())
    }

    /// The set in force was chosen here: Save writes it.
    pub fn choose_reach(&mut self) {
        self.reach_chosen = true;
    }

    /// The reach in force in the game. The last one stays when it goes.
    pub fn reach_is(&mut self, now: Option<Reach>) {
        self.reach = now.or(self.reach);
    }

    // What is not saved.

    pub fn reach_dirty(&self) -> bool {
        self.reach_chosen && self.reach.is_some() && self.reach != self.reach_saved
    }

    pub fn pacing_dirty(&self) -> bool {
        self.pacing.now != self.pacing.saved
    }

    pub fn keys_dirty(&self) -> bool {
        self.keys != self.keys_saved
    }

    /// What has unsaved edits, by name.
    pub fn unsaved(&self) -> Vec<String> {
        let mut out: Vec<String> = self.hold.dirty().map(|n| format!("{}'s hold", words(n))).collect();
        out.extend(self.pacing_dirty().then(|| "pacing".into()));
        out.extend(self.reach_dirty().then(|| "reach".into()));
        out.extend(self.keys_dirty().then(|| "buttons".into()));
        out
    }

    pub fn dirty(&self) -> bool {
        self.pacing_dirty() || self.keys_dirty() || self.reach_dirty() || self.hold.dirty().next().is_some()
    }

    /// Write everything that changed. The files written.
    pub fn save(&mut self) -> Result<Vec<PathBuf>, String> {
        self.settle();
        let root = self.at()?;
        let mut wrote = Vec::new();
        let names: Vec<String> = self.hold.dirty().map(str::to_owned).collect();
        for name in names {
            wrote.extend(self.hold.save(&root, &name)?);
        }
        let why = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
        if self.pacing_dirty() || self.reach_dirty() {
            let path = root.join(TUNING);
            let text = std::fs::read_to_string(&path).map_err(|e| why(&path, e))?;
            let mut text = vr_tuning::set_pacing(&text, &self.pacing.now)?;
            if let Some(reach) = self.reach.filter(|_| self.reach_dirty()) {
                text = vr_tuning::set_fields(&text, &reach.edits())?;
            }
            content::store::write_atomic(&path, text.as_bytes()).map_err(|e| why(&path, e))?;
            self.pacing.saved = self.pacing.now;
            if std::mem::take(&mut self.reach_chosen) {
                self.reach_saved = self.reach;
            }
            wrote.push(path);
        }
        if self.keys_dirty() {
            let path = root.join("bindings.yaml");
            let old = std::fs::read_to_string(&path).unwrap_or_default();
            content::store::write_atomic(&path, self.keys.render(&old).as_bytes()).map_err(|e| why(&path, e))?;
            self.keys_saved = self.keys.clone();
            self.ask(Ask::KeysSaved(self.keys.clone()));
            wrote.push(path);
        }
        Ok(wrote)
    }

    /// Everything as its file has it, and no history.
    pub fn discard(&mut self) {
        let names: Vec<String> = self.hold.dirty().map(str::to_owned).collect();
        let root = self.root.clone();
        for name in names {
            // The file's own, which may be newer than what was read.
            let docs = root.as_deref().and_then(|r| hold::read(r, &name).ok());
            let Some(open) = self.hold.open.get_mut(&name) else { continue };
            open.saved = docs.unwrap_or_else(|| open.saved.clone());
            let saved = open.saved.clone();
            self.set_docs(&name, saved);
        }
        self.pacing.now = self.pacing.saved;
        if self.keys_dirty() {
            self.put(Edit::Keys(self.keys_saved.clone()));
        }
        // The game goes on with the reach it has until it loads a level.
        self.reach_chosen = false;
        self.steps.clear();
        self.undone.clear();
        self.growing = false;
    }
}

impl crate::app::App {
    /// Write what changed on the VR page, and say where.
    pub fn save_vr(&mut self) -> Result<(), String> {
        let wrote = self.vr_desk.save()?;
        let names: Vec<String> = wrote.iter().filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned())).collect();
        match names.as_slice() {
            [] => self.info("Nothing on the VR page has changed since it was saved"),
            [one] => self.info(format!("Saved {one} in content/vr")),
            many => self.info(format!("Saved {} files in content/vr: {}", many.len(), many.join(", "))),
        }
        Ok(())
    }
}

/// A weapon's file name as words.
pub fn words(name: &str) -> String {
    let mut out = name.replace('_', " ");
    if let Some(first) = out.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    out
}

fn read_tuning(text: &str) -> Result<(Pacing, Option<Reach>), String> {
    let tuning = vr_tuning::json(text)?;
    Ok((vr_tuning::pacing(text)?, Reach::of(&tuning)))
}

#[cfg(test)]
#[path = "vr_desk/tests.rs"]
mod tests;
