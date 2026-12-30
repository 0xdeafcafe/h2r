//! The VR page's state (docs/apps/studio/design/vr.md): what its picture
//! shows, the eye frames ([`frames`]), the hold and the scope of each weapon
//! ([`hold`]), the stream's pacing, comfort, the menu and the HUD
//! ([`dials`]) and the buttons, all three in one tuning, the headset that is
//! not there ([`wear`]), and one history of edits over all of it.
//! `play::vr_desk` reads the game and does what is asked for in [`Ask`];
//! nothing here calls it.

pub mod dials;
pub mod frames;
pub mod hold;
pub mod level;
pub mod runs;
mod shipped;
pub mod trial;
pub mod wear;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use agent_proto_vr::{VrFitDid, VrFitEdit, VrStreamMeasureParams};
use serde_json::Value;
use vr_grip::VrGripDoc;
use workspace::vr_tuning::{self, Act, Controls, Input, Pacing, Place, Tuning};

use crate::play::vr_bench::{Class, Hold as Reach, Slot};
use crate::play::vr_editor::Row;

use frames::Frames;
use hold::{Docs, Hold, Point};

/// The page is gone when it has not drawn for this long.
const HIDDEN_AFTER: Duration = Duration::from_millis(1500);
/// Steps kept, the oldest go first.
const STEPS: usize = 200;
const TUNING: &str = "tuning.vr.yaml";

/// This game's resolution row scales the centre as well as the edges.
/// The graphics presets leave it alone. Studio edits only the periphery.
pub fn fixed_setting(key: &str) -> bool {
    key == "graphics.vr_resolution"
}

pub(crate) const FIXED_RESOLUTION: &str = "VR resolution changes the centre too. Adjust edge detail instead.";
const WARPED_EYE: &str = "The headset uses a warped picture with no separate edge setting";

/// What the page shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    /// Through the headset.
    #[default]
    Look,
    /// A weapon in the hands.
    Weapons,
    /// The buttons.
    Controls,
    /// The frames, and whether they come in time.
    Speed,
}

impl View {
    pub const ALL: [View; 4] = [View::Look, View::Weapons, View::Controls, View::Speed];

    pub fn id(self) -> &'static str {
        match self {
            Self::Look => "look",
            Self::Weapons => "weapons",
            Self::Controls => "controls",
            Self::Speed => "speed",
        }
    }

    pub fn parse(id: &str) -> Option<View> {
        Self::ALL.into_iter().find(|v| v.id() == id)
    }
}

/// Whose picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum See {
    /// The open level through a headset that is not there. No game.
    #[default]
    Here,
    /// What the left eye of the running game has.
    Eye,
    Both,
    /// The player from outside, hands and gun.
    Body,
    /// The wide shot taken last.
    Wide,
}

impl See {
    pub const ALL: [See; 5] = [See::Here, See::Eye, See::Both, See::Body, See::Wide];

    pub fn id(self) -> &'static str {
        match self {
            Self::Here => "here",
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
    Setting { key: String, value: Value },
    Reach { class: Class, slot: Slot, hold: Reach },
    /// Start the stand-in for a headset, or end it.
    Measure(VrStreamMeasureParams),
}

/// One thing an edit sets: what a step puts back.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Pacing(Pacing),
    /// How one weapon or several are held.
    Docs(Vec<(String, Docs)>),
    Tuning(Box<Tuning>),
    Setting { key: String, value: Value },
    Reach { class: Class, slot: Slot, hold: Reach },
}

impl Edit {
    /// The two set the same thing.
    fn same(&self, other: &Edit) -> bool {
        match (self, other) {
            (Self::Pacing(_), Self::Pacing(_)) | (Self::Tuning(_), Self::Tuning(_)) => true,
            (Self::Docs(a), Self::Docs(b)) => a.iter().map(|(n, _)| n).eq(b.iter().map(|(n, _)| n)),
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

/// Comfort, the menu, the HUD, the stand-in's lens and the buttons: as they
/// are edited and as the file has them. The pacing and the reach in it are
/// not read here: they have desks of their own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TuningDesk {
    pub now: Tuning,
    pub saved: Tuning,
}

/// A value as a tuning file has it, a float as short as it goes.
fn yaml(v: &Value) -> String {
    match v {
        Value::Number(n) if n.is_f64() => format!("{:?}", n.as_f64().unwrap_or_default() as f32),
        Value::Array(all) => format!("[{}]", all.iter().map(yaml).collect::<Vec<_>>().join(", ")),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The sections a tuning has as one block or a desk of their own.
const APART: [&str; 2] = ["controls", "pacing"];

impl TuningDesk {
    pub fn dirty(&self) -> bool {
        self.now != self.saved
    }

    pub fn dials_dirty(&self) -> bool {
        Tuning { controls: self.saved.controls, ..self.now } != self.saved
    }

    pub fn controls_dirty(&self) -> bool {
        self.now.controls != self.saved.controls
    }

    /// A dial of one of `groups` is not as the file has it.
    pub fn group_dirty(&self, groups: &[dials::Group]) -> bool {
        (groups.contains(&dials::Group::Menu) && self.now.menu != self.saved.menu)
            || dials::DIALS.iter().any(|d| groups.contains(&d.group) && d.of(&self.now) != d.of(&self.saved))
    }

    /// Each value that is not as the file has it: its section, its key and
    /// itself. The buttons are one value, `controls`, with no key.
    pub fn changed(&self) -> Vec<(String, String, Value)> {
        let [now, was] = [self.now, self.saved].map(|t| serde_json::to_value(t).unwrap_or_default());
        let mut out = Vec::new();
        for (section, keys) in now.as_object().into_iter().flatten() {
            if APART.contains(&section.as_str()) {
                continue;
            }
            for (key, v) in keys.as_object().into_iter().flatten().filter(|(k, v)| was[section][k.as_str()] != **v) {
                out.push((section.clone(), key.clone(), v.clone()));
            }
        }
        if self.controls_dirty() {
            out.push(("controls".into(), String::new(), now["controls"].clone()));
        }
        out
    }

    /// `text` of the tuning's file with what changed in it.
    fn write(&self, text: &str) -> Result<String, String> {
        // The saved baseline is already safe for comparisons and Discard.
        // Apply the same corrections to an older file on explicit save.
        let file = Tuning::parse(text)?;
        let mut changed = Self { now: dials::loaded(file, dials::inset_ppd(&self.now)), saved: file }.changed();
        changed.extend(self.changed());
        let edits: Vec<(&str, &str, String)> = changed.iter().filter(|(_, key, _)| !key.is_empty()).map(|(s, k, v)| (s.as_str(), k.as_str(), yaml(v))).collect();
        let text = if edits.is_empty() { text.to_owned() } else { vr_tuning::set_fields(text, &edits)? };
        if self.controls_dirty() { vr_tuning::set_controls(&text, &self.now.controls) } else { Ok(text) }
    }
}

/// The hold is moved by the player's own hands, with the headset on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fitting {
    pub on: bool,
    /// The left hand has the gun at this moment.
    pub moving: bool,
    /// Why the last move was not taken.
    pub trouble: Option<String>,
}

#[derive(Debug)]
pub(crate) struct HeadsetStandIn {
    pub stream: agent_proto_vr::VrStreamStatus,
    pub hands: [bool; 2],
    pub grip_revision: Option<u64>,
}

#[derive(Debug, Default)]
pub struct VrDesk {
    pub view: View,
    pub see: See,
    pub frames: Frames,
    pub(crate) tour_eye: Option<crate::play::vr::Shot>,
    pub(crate) tour_headset: Option<HeadsetStandIn>,
    pub hold: Hold,
    pub fitting: Fitting,
    pub pacing: PacingDesk,
    pub tuning: TuningDesk,
    /// An older profile has fixed choices to write on the next save.
    fix_on_save: bool,
    /// Absent until the game answers. A warped eye has no inset.
    pub(crate) game_centre: Option<dials::Centre>,
    /// Why the game does not take the pacing or the tuning, in its words.
    pub live_trouble: Option<String>,
    /// The two measurements under way.
    pub trial: Option<trial::Trial>,
    /// The headset that is not there.
    pub wear: wear::Wear,
    /// The reach of the hands and the aim's steadying the game was last
    /// seen to go by, whether that was chosen here, and what the file has.
    reach: Option<Reach>,
    reach_chosen: bool,
    reach_saved: Option<Reach>,
    /// Whose buttons are shown: on foot, in a vehicle, with two weapons.
    pub place: Place,
    /// The action picked to be put on another button.
    pub action: Option<Act>,
    /// The game's Video settings, as it lists them.
    pub settings: Vec<Row>,
    /// Those asked for here, until the game has them.
    asked_settings: Vec<String>,
    steps: Vec<Step>,
    undone: Vec<Step>,
    /// The last step still grows: a handle or a field is held.
    growing: bool,
    asks: Vec<Ask>,
    /// Distinguish a new edit from an old answer at the same coordinates.
    pub(crate) grip_revision: u64,
    /// The `content/vr` edited.
    root: Option<PathBuf>,
    opened: bool,
    /// Why the files did not read.
    pub trouble: Option<String>,
    seen: Option<Instant>,
    document: bool,
    lease: Option<Instant>,
}

impl VrDesk {
    /// A hold supplied by the isolated tour, with the same undo and dirty
    /// state as a locally opened grip.
    pub(crate) fn show_tour_grip(&mut self, name: &str, saved: Docs, draft: Docs) -> Result<(), String> {
        self.opened = true;
        self.hold.names = vec![name.to_owned()];
        self.hold.weapon = Some(name.to_owned());
        self.hold.open.insert(name.to_owned(), hold::Open { docs: saved.clone(), saved });
        self.edit_docs("Raise the right hand", draft, false)
    }

    /// Edit the files of `root`, a `content/vr`.
    pub fn open(&mut self, root: PathBuf) {
        self.opened = true;
        self.hold.list(&root);
        match std::fs::read_to_string(root.join(TUNING)).map_err(|e| format!("{TUNING}: {e}")).and_then(|t| read_tuning(&t)) {
            Ok((tuning, reach)) => {
                (self.pacing.now, self.pacing.saved) = (tuning.pacing, tuning.pacing);
                let active = self.root.as_ref().and_then(|_| dials::inset_ppd(&self.tuning.now));
                let fixed = dials::loaded(tuning, active);
                self.fix_on_save = fixed != tuning;
                self.tuning = TuningDesk { now: fixed, saved: fixed };
                self.reach_saved = reach;
            }
            Err(why) => self.trouble = Some(why),
        }
        if self.hold.weapon.is_none()
            && let Some(first) = self.hold.first().cloned()
            && let Err(why) = self.hold.choose(&root, &first)
        {
            self.trouble = Some(why);
        }
        self.root = Some(root);
    }

    /// Open the `content/vr` this was started in or under, the first time.
    /// Without one it is the person's own in `data_root`, which the game
    /// reads over its own.
    pub fn open_here(&mut self, data_root: &Path) {
        if std::mem::replace(&mut self.opened, true) {
            return;
        }
        let here = std::env::current_dir().unwrap_or_default();
        match here.ancestors().map(|d| d.join("content/vr")).find(|d| d.join(TUNING).is_file()) {
            Some(root) => self.open(root),
            None => {
                let own = content::own_vr::dir(data_root);
                match content::own_vr::lay_out(&own, shipped::FILES) {
                    Ok(()) => self.open(own),
                    Err(e) => self.trouble = Some(format!("No weapon's hold can be edited: {}: {e}", own.display())),
                }
            }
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

    /// Only the visible document needs eye pictures. A pane may stay open
    /// beside another document, and the measurements have a separate lease.
    pub fn look_document(&mut self, now: Instant) {
        self.look(now);
        self.document = true;
    }

    /// Consume one frame of demand before the editor asks for an eye.
    pub(crate) fn take_eyes(&mut self) -> bool {
        std::mem::take(&mut self.document)
            && (self.view == View::Weapons || (self.view == View::Look && matches!(self.see, See::Eye | See::Both)))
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
        let page = self.looked_at(now) && self.view == View::Speed && self.frames.reads();
        page || self.frames.measuring() || !self.leased(now).is_zero()
    }

    pub fn ask(&mut self, what: Ask) {
        if matches!(what, Ask::Grip(_)) {
            self.grip_revision += 1;
        }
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
            Edit::Docs(all) => {
                // Of several, the one the others were made from comes first.
                self.hold.weapon = all.first().map(|(weapon, _)| weapon.clone()).or(self.hold.weapon.take());
                for (weapon, docs) in all {
                    self.set_docs(&weapon, docs);
                }
            }
            Edit::Tuning(t) => self.tuning.now = self.for_desk(*t),
            Edit::Setting { key, value } => self.ask_setting(&key, value),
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
        let (weapon, was) = (weapon.to_owned(), open.docs.clone());
        let step = |docs| Edit::Docs(vec![(weapon.clone(), docs)]);
        self.record(name.to_owned(), step(was), step(docs.clone()), held);
        self.set_docs(&weapon, docs);
        Ok(())
    }

    /// Hold every weapon of `to` as the one in front is held, as one step:
    /// the hand, the turn, how soon it follows and the way the left palm is
    /// off where the game's own rests. Where each gun's own parts are stays.
    pub fn copy_hold(&mut self, to: &[String]) -> Result<usize, String> {
        let root = self.at()?;
        let (from, open) = self.hold.front().ok_or("no weapon is open")?;
        let (from, docs) = (from.to_owned(), open.docs.clone());
        let mut was = vec![(from.clone(), docs.clone())];
        let mut now = was.clone();
        for name in to.iter().filter(|n| **n != from) {
            let other = self.hold.load(&root, name)?;
            let made = hold::held_like(&docs, other);
            made.check().map_err(|why| format!("{name}: {why}"))?;
            if made != *other {
                was.push((name.clone(), other.clone()));
                now.push((name.clone(), made));
            }
        }
        let changed = now.len() - 1;
        if changed == 0 {
            return Err("They are held like it already".into());
        }
        self.settle();
        for (name, docs) in &now[1..] {
            self.set_docs(name, docs.clone());
        }
        self.record("Copy the hold".into(), Edit::Docs(was), Edit::Docs(now), false);
        Ok(changed)
    }

    /// The other weapons held the same way as the one in front, by name.
    pub fn alike(&mut self) -> Vec<String> {
        self.at().map(|root| self.hold.alike(&root)).unwrap_or_default()
    }

    /// Hold every weapon held the same way as the one in front is held.
    pub fn copy_to_alike(&mut self) -> Result<usize, String> {
        let root = self.at()?;
        let to = self.hold.alike(&root);
        if to.is_empty() {
            return Err("No other weapon is held this way".into());
        }
        self.copy_hold(&to)
    }

    pub fn edit_pacing(&mut self, key: &str, v: f32, held: bool) -> Result<(), String> {
        let to = self.pacing.now.with(key, v)?;
        let name = Pacing::ROWS.iter().find(|r| r.key == key).map_or(key, |r| r.name);
        self.put_pacing(&format!("Set {name}"), to, held)
    }

    pub fn put_pacing(&mut self, name: &str, to: Pacing, held: bool) -> Result<(), String> {
        to.check()?;
        self.record(name.to_owned(), Edit::Pacing(self.pacing.now), Edit::Pacing(to), held);
        (self.pacing.now, self.live_trouble) = (to, None);
        Ok(())
    }

    /// The game's inset plan scales the tuning by the active VR Resolution.
    /// Before it answers, show the package at its reference resolution.
    pub fn centre_ppd(&self) -> Option<f32> {
        let ppd = match self.game_centre {
            Some(dials::Centre::Inset(ppd)) => ppd,
            Some(dials::Centre::Warp) => return None,
            None => dials::inset_ppd(&self.tuning.now)?,
        };
        let reference = frame_types::vr_resolution::DEFAULT as f32;
        let percent = self.settings.iter().find(|r| fixed_setting(&r.key)).and_then(|r| r.value.as_u64());
        Some(ppd * (percent.map_or(reference, |p| p as f32) / reference))
    }

    pub fn dial_off(&self, dial: &dials::Dial) -> Option<&'static str> {
        if dial.group == dials::Group::Edges && self.game_centre == Some(dials::Centre::Warp) {
            return Some(WARPED_EYE);
        }
        dial.off(&self.tuning.now)
    }

    /// Keep the active projection and centre intact even when applying
    /// an entire snapshot. Only the edge dial changes the stream.
    fn for_desk(&self, mut to: Tuning) -> Tuning {
        let edge = to.stream.periphery_ppd;
        to.stream = self.tuning.now.stream;
        if dials::inset_ppd(&to).is_some() {
            to.stream.periphery_ppd = edge;
        }
        dials::fixed(to)
    }

    /// Everything the tuning has is `to`: a step called `name`.
    pub fn put_tuning(&mut self, name: &str, to: Tuning, held: bool) -> Result<(), String> {
        let to = self.for_desk(to);
        if to.stream.periphery_ppd != self.tuning.now.stream.periphery_ppd && self.game_centre == Some(dials::Centre::Warp) {
            return Err(WARPED_EYE.into());
        }
        to.check()?;
        self.record(name.to_owned(), Edit::Tuning(Box::new(self.tuning.now)), Edit::Tuning(Box::new(to)), held);
        (self.tuning.now, self.live_trouble) = (to, None);
        Ok(())
    }

    /// Set one of [`dials::DIALS`].
    pub fn turn_dial(&mut self, id: &str, v: f32, held: bool) -> Result<(), String> {
        let dial = dials::dial(id).ok_or_else(|| format!("nothing here is called {id}"))?;
        if let Some(why) = self.dial_off(dial) {
            return Err(why.to_owned());
        }
        self.put_tuning(&format!("Set {}: {}", dial.group.name().to_lowercase(), dial.name.to_lowercase()), dial.put(&self.tuning.now, v)?, held)
    }

    /// Begin from a named set of comfort.
    pub fn start_from(&mut self, id: &str) -> Result<(), String> {
        let start = dials::start(id).ok_or_else(|| format!("no set {id}"))?;
        self.settle();
        self.put_tuning(&format!("Start from {}", start.name), start.put(&self.tuning.now)?, false)
    }

    pub fn put_controls(&mut self, name: &str, controls: Controls) -> Result<(), String> {
        self.settle();
        self.put_tuning(name, Tuning { controls, ..self.tuning.now }, false)
    }

    /// Put `act` on `input` where the player is `place`. What was there goes
    /// to the button it leaves, or stays too with `both`.
    pub fn put_button(&mut self, place: Place, act: Act, input: Input, both: bool) -> Result<(), String> {
        let mut to = self.tuning.now.controls;
        if both {
            to.put(place, act, input);
        } else {
            to.swap(place, act, input);
        }
        self.action = None;
        self.put_controls(&format!("Move {}", act.name()), to)
    }

    /// One action where it ships, or every one of `place`.
    pub fn button_back(&mut self, place: Place, act: Option<Act>) -> Result<(), String> {
        let mut to = self.tuning.now.controls;
        for a in Act::ALL.into_iter().filter(|a| act.is_none_or(|one| one == *a)) {
            to.reset(place, a);
        }
        let name = act.map_or_else(|| "Put every button back".to_owned(), |a| format!("Put {} back", a.name()));
        self.put_controls(&name, to)
    }

    /// One of the game's own settings.
    pub fn edit_setting(&mut self, name: &str, key: &str, was: Value, value: Value) {
        if fixed_setting(key) {
            return;
        }
        let step = |value| Edit::Setting { key: key.to_owned(), value };
        self.record(format!("Set {name}"), step(was), step(value.clone()), false);
        self.ask_setting(key, value);
    }

    /// The game's settings are `now`. One that was changed in the headset,
    /// in the game's own menu, is a step that can be undone here.
    pub fn settings_are(&mut self, now: &[Row]) {
        if self.settings == now {
            return;
        }
        let was = std::mem::replace(&mut self.settings, now.to_vec());
        for row in now.iter().filter(|row| !fixed_setting(&row.key)) {
            let Some(old) = was.iter().find(|r| r.key == row.key).filter(|r| r.value != row.value) else { continue };
            if let Some(n) = self.asked_settings.iter().position(|k| *k == row.key) {
                self.asked_settings.remove(n);
                continue;
            }
            self.settle();
            let step = |value: &Value| Edit::Setting { key: row.key.clone(), value: value.clone() };
            self.record(format!("Set {} in the headset", row.label), step(&old.value), step(&row.value), false);
        }
    }

    /// Ask the game for a setting: the change that comes back is no edit
    /// made in the headset.
    fn ask_setting(&mut self, key: &str, value: Value) {
        if self.settings.iter().any(|r| r.key == key && r.value != value) && !self.asked_settings.iter().any(|k| k == key) {
            self.asked_settings.push(key.to_owned());
        }
        self.ask(Ask::Setting { key: key.to_owned(), value });
    }

    /// What the player did to a hold in the headset, as a step here.
    pub fn fitted(&mut self, edit: &VrFitEdit) -> Result<(), String> {
        let point = match edit.did {
            VrFitDid::Right => Point::Hand,
            VrFitDid::Left => Point::Support,
            VrFitDid::Undo => return self.step(true).map(|_| ()).ok_or_else(|| "nothing to take back".into()),
        };
        self.choose_tag(&edit.weapon)?;
        self.hold.point = point;
        let (weapon, open) = self.hold.front().ok_or("no weapon is open")?;
        let (weapon, was) = (weapon.to_owned(), open.docs.clone());
        let mut docs = was.clone();
        if !point.put(&mut docs, edit.at) {
            return Err(format!("{} is held in one hand. Hold it in two first", words(&weapon)));
        }
        docs.check()?;
        self.settle();
        let step = |docs| Edit::Docs(vec![(weapon.clone(), docs)]);
        self.record(format!("Move {} in the headset", point.name().to_lowercase()), step(was), step(docs.clone()), false);
        // The game has it: it is where the change was made.
        if point == Point::Hand {
            self.grip_revision += 1;
            self.asks.retain(|a| !matches!(a, Ask::Grip(_)));
        }
        if let Some(open) = self.hold.open.get_mut(&weapon) {
            open.docs = docs;
        }
        Ok(())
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

    /// What has unsaved edits, by name.
    pub fn unsaved(&self) -> Vec<String> {
        let mut out: Vec<String> = self.hold.dirty().map(|n| format!("{}'s hold", words(n))).collect();
        out.extend(self.pacing_dirty().then(|| "pacing".into()));
        out.extend(self.reach_dirty().then(|| "reach".into()));
        out.extend(self.tuning.dials_dirty().then(|| "comfort, menus and HUD".into()));
        out.extend(self.tuning.controls_dirty().then(|| "buttons".into()));
        out
    }

    pub fn dirty(&self) -> bool {
        self.pacing_dirty() || self.tuning.dirty() || self.reach_dirty() || self.hold.dirty().next().is_some()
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
        if self.pacing_dirty() || self.reach_dirty() || self.tuning.dirty() || self.fix_on_save {
            let path = root.join(TUNING);
            let text = std::fs::read_to_string(&path).map_err(|e| why(&path, e))?;
            let mut text = vr_tuning::set_pacing(&text, &self.pacing.now)?;
            if let Some(reach) = self.reach.filter(|_| self.reach_dirty()) {
                text = vr_tuning::set_fields(&text, &reach.edits())?;
            }
            text = self.tuning.write(&text)?;
            content::store::write_atomic(&path, text.as_bytes()).map_err(|e| why(&path, e))?;
            self.pacing.saved = self.pacing.now;
            self.tuning.saved = self.tuning.now;
            self.fix_on_save = false;
            if std::mem::take(&mut self.reach_chosen) {
                self.reach_saved = self.reach;
            }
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
        self.tuning.now = self.tuning.saved;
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

fn read_tuning(text: &str) -> Result<(Tuning, Option<Reach>), String> {
    let tuning = Tuning::parse(text)?;
    let reach = serde_json::to_value(tuning).ok().and_then(|t| Reach::of(&t));
    Ok((tuning, reach))
}

#[cfg(test)]
#[test]
fn old_comfort_profiles_stay_fixed_through_edits_undo_discard_and_save() {
    let temp = crate::play::testing::Temp::new("vr-fixed-profile");
    let path = temp.0.join(TUNING);
    let text = "\
hand_aim:
  walk_by: hand # old profile
  turn_rate: 0.0
arm_ik:
  enabled: false
  upper_arm: false
own_body:
  enabled: false
  only: true
stream:
  inset_ppd: 23.0
  periphery_ppd: 9.0
";
    std::fs::write(&path, text).unwrap();
    let mut desk = VrDesk::default();
    desk.open(temp.0.clone());
    let fixed = dials::fixed(Tuning::parse(text).unwrap());
    assert_eq!(desk.tuning.now, fixed);
    assert_eq!(desk.tuning.saved, fixed, "the baseline for a trial");
    assert_eq!(desk.centre_ppd(), Some(23.0));
    assert!(desk.tuning.now.hand_aim.turn_rate > 0.0);
    let mut snapshot = Tuning::parse(text).unwrap();
    snapshot.stream.inset_ppd = 8.0;
    snapshot.stream.periphery_ppd = 5.0;
    desk.put_tuning("Change the edges", snapshot, false).unwrap();
    assert_eq!(desk.centre_ppd(), Some(23.0));
    assert_eq!(desk.tuning.now.stream.periphery_ppd, 5.0);
    assert_eq!(desk.tuning.changed().len(), 1);
    desk.step(true);
    assert_eq!(desk.tuning.now, fixed);
    desk.step(false);
    desk.discard();
    assert_eq!(desk.tuning.now, fixed);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    desk.save().unwrap();
    let written = std::fs::read_to_string(path).unwrap();
    assert!(written.contains("walk_by: head # old profile"));
    assert_eq!(Tuning::parse(&written).unwrap(), fixed);
    std::fs::write(temp.0.join(TUNING), "stream:\n  inset_ppd: 17.0\n").unwrap();
    desk.open(temp.0.clone());
    assert_eq!(desk.centre_ppd(), Some(23.0));
    desk.save().unwrap();
    let reread = Tuning::parse(&std::fs::read_to_string(temp.0.join(TUNING)).unwrap()).unwrap();
    assert_eq!(reread.stream.inset_ppd, 23.0);
    desk.game_centre = Some(dials::Centre::Warp);
    assert_eq!(desk.centre_ppd(), None);
    assert!(desk.dial_off(dials::dial("edge_detail").unwrap()).is_some());
    assert!(desk.turn_dial("edge_detail", 4.0, false).is_err());
}

#[cfg(test)]
#[path = "vr_desk/tests.rs"]
mod tests;
