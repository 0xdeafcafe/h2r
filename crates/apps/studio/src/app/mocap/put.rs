//! The take in the game: the character's clip, in place of one it has or
//! beside them all, how it joins the clips either side ([`Joined`],
//! [`Joining`]), the weapon he holds ([`hold`]), and the package it is
//! written to and taken out of again.

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use anim_edit::graph::{Graph, Set};
use anim_edit::{AnimDoc, ClipKind};
use map::TagId;
use mocap::{Around, Joins, Legs, Moves, Pose, Solved};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::motion::{Rig, sample};
use super::names::{class_words, mode_words};
use super::with;
use crate::app::App;
use crate::app::anim::{AnimSummary, AnimationPlacement, DraftPlacement, SavedAnimation};
use crate::app::changes_rows::RowKey;
use crate::app::into_package::words;
use crate::app::pose_clip::action_for;

/// How much of the clips either side is shown, at the most, in seconds.
const BESIDE: f32 = 1.0;
const IDLE: &str = "idle";
/// Who he is with nothing in his hands.
const EMPTY: [&str; 3] = ["combat", "unarmed", "any"];
const CHOOSE: &str = "Choose the clip it replaces first, in the list at the left";
const NOBODY: &str = "Choose who you become first";

/// What is decided of how the clip goes into the game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Joined {
    /// It takes the place of [`Self::over`]. Else it is a new clip.
    pub replace: bool,
    /// The name of the clip of his it replaces.
    pub over: Option<String>,
    /// The clips either side, by name. None: his idle.
    pub before: Option<String>,
    pub after: Option<String>,
    /// Frames that go over from the one before, and to the one after.
    pub blend_in: u32,
    pub blend_out: u32,
    pub times: u32,
    pub moves: Moves,
    pub legs: Legs,
    pub on_grip: bool,
    pub on_barrel: bool,
    /// The weapon in his hands, by its tag's path.
    pub holding: Option<String>,
    /// The other weapon classes that get a clip of their own of it.
    pub also: Vec<String>,
}

impl Default for Joined {
    fn default() -> Self {
        Self {
            replace: false,
            over: None,
            before: None,
            after: None,
            blend_in: 6,
            blend_out: 6,
            times: 1,
            moves: Moves::default(),
            legs: Legs::default(),
            on_grip: true,
            on_barrel: true,
            holding: None,
            also: Vec::new(),
        }
    }
}

/// A clip that was written into a package.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Written {
    pub package: String,
    pub source: String,
}

/// Where the clip goes.
#[derive(Default)]
pub struct Put {
    /// What is typed over the list of clips.
    pub find: String,
    /// The list goes to the clip it replaces, or to yours.
    pub(crate) seek: bool,
    /// The clip of his that yours takes the place of is looked at.
    pub his: bool,
    /// Seconds from the start of the clip before.
    pub head: f32,
    /// Play was asked for: the window starts it.
    pub(crate) play: bool,
    of: Option<(u64, u32)>,
    /// What he has, read once for each character.
    clips: Option<Result<Arc<[AnimSummary]>, String>>,
    graph: Option<Result<Arc<Graph>, String>>,
    /// The bodies that have his clips.
    users: Vec<String>,
    /// Those of his clips that were asked for, as the disc has them.
    read: BTreeMap<usize, Result<Arc<AnimDoc>, String>>,
    joining: Option<(Arc<Solved>, Joined, bool, Arc<Joining>)>,
    pub(super) armoury: super::hold::Armoury,
    /// Another number whenever the pose is another.
    pub(super) mark: u64,
    /// What the last pose that was drawn is of.
    pub(super) drawn: Option<(u64, bool, u32, Option<String>)>,
    /// Where it was written last.
    pub done: Option<String>,
    pub(crate) written: Vec<Written>,
}

impl Put {
    /// As it was left, with what it wrote.
    pub(super) fn kept(written: Vec<Written>) -> Self {
        Self { written, ..Self::default() }
    }
}

/// A clip either side of yours.
#[derive(Clone)]
pub(crate) struct Side {
    pub name: String,
    pub clip: Arc<AnimDoc>,
}

/// Where in the joined clips a time is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Moment {
    /// A frame of the clip before, of yours, or of the clip after.
    Before(f32),
    Yours(usize),
    After(f32),
}

/// Yours between the clips either side of it.
pub(crate) struct Joining {
    pub before: Result<Side, String>,
    pub after: Result<Side, String>,
    /// Yours as it is written.
    pub clip: Arc<Solved>,
    /// What he holds in it: a stance's name, or why there is none.
    pub stance: Result<String, String>,
    size: OnceCell<Result<usize, String>>,
    slides: OnceCell<Option<f32>>,
}

fn seconds(frames: usize, fps: u32) -> f32 {
    frames as f32 / fps.max(1) as f32
}

impl Joining {
    /// How long each of the three is shown for.
    pub fn parts(&self) -> [f32; 3] {
        let side = |s: &Result<Side, String>| s.as_ref().map_or(0.0, |s| seconds(s.clip.frames(), mocap::FPS).min(BESIDE));
        [side(&self.before), seconds(self.clip.rotations.len(), self.clip.fps), side(&self.after)]
    }

    pub fn long(&self) -> f32 {
        self.parts().iter().sum()
    }

    pub fn at(&self, time: f32) -> Moment {
        let [lead, mine, _] = self.parts();
        let fps = mocap::FPS as f32;
        if time < lead
            && let Ok(side) = &self.before
        {
            // It ends where yours starts.
            return Moment::Before((side.clip.frames() as f32 - 1.0 - (lead - time) * fps).max(0.0));
        }
        let last = self.clip.rotations.len().saturating_sub(1);
        match &self.after {
            Ok(_) if time > lead + mine => Moment::After((time - lead - mine) * fps),
            _ => Moment::Yours((((time - lead).max(0.0) * fps + 1e-3) as usize).min(last)),
        }
    }

    /// How large the clip is as the game has it, in bytes.
    pub fn size(&self, rig: &Rig) -> &Result<usize, String> {
        self.size.get_or_init(|| {
            let clip = anim_edit::to_clip(&self.clip, &rig.skeleton)?;
            anim_edit::encode(&clip, ClipKind::Base).map(|e| e.bytes.len())
        })
    }

    pub fn sized(&self) -> bool {
        self.size.get().is_some()
    }

    /// How far a foot slides while it is down, in metres. None when none is.
    pub fn slides(&self, rig: &Rig, start: f64) -> Option<f32> {
        *self.slides.get_or_init(|| mocap::sliding(&self.clip, start, &rig.skeleton, &rig.map))
    }
}

/// A frame of his on the bones of `rig`, for a take to join.
fn pose_of(rig: &Rig, pose: &tags::anim_sample::Pose) -> Pose {
    let bones = &rig.skeleton.bones;
    let first = bones.iter().position(|b| b.parent.is_none());
    let root = first.and_then(|n| Some((bones.get(n)?, pose.nodes.get(n)?))).filter(|(_, node)| node.has_translation);
    Pose {
        root: root.map_or([0.0; 3], |(bone, node)| std::array::from_fn(|k| node.translation[k] - bone.translation[k])),
        rotations: bones.iter().enumerate().map(|(n, bone)| pose.nodes.get(n).filter(|t| t.has_rotation).map_or(bone.rotation, |t| t.rotation)).collect(),
    }
}

/// The place in his graph a use of a clip names, and what is asked for there:
/// `combat:rifle:br idle`.
fn use_of(words: &str) -> Option<(Set, &str)> {
    let (set, state) = words.split_once(' ')?;
    Some((set.parse().ok()?, state))
}

/// A place in the graph in words: `combat, rifle, br`.
pub(crate) fn set_words(set: &Set) -> String {
    let parts = [(&set.mode, mode_words(&set.mode)), (&set.class, class_words(&set.class)), (&set.kind, class_words(&set.kind))];
    let words: Vec<String> = parts.into_iter().filter(|(code, _)| *code != "any").map(|(_, words)| words).collect();
    if words.is_empty() { "anything".to_owned() } else { words.join(", ") }
}

/// Where one clip of a Save goes.
enum Goes {
    Over(usize),
    New { name: String, place: DraftPlacement },
}

#[cfg_attr(test, heard_macro::heard(looks(mocap_users, mocap_clips, mocap_graph, mocap_replaced, mocap_joining, mocap_grip_off, mocap_classes, mocap_game_long)))]
impl App {
    /// Another character has other clips.
    fn mocap_his(&mut self) -> Result<(TagId, &mut Put), String> {
        let c = self.pose_character().map_err(|_| NOBODY.to_owned())?;
        let (graph, of) = (c.graph, (c.doc, c.object.0));
        let put = &mut self.mocap.put;
        if put.of != Some(of) {
            put.of = Some(of);
            (put.clips, put.graph, put.joining, put.his) = (None, None, None, false);
            put.read.clear();
        }
        Ok((graph, put))
    }

    /// The bodies of the level that have his clips, by name.
    pub(crate) fn mocap_users(&mut self) -> String {
        let _read = self.mocap_clips();
        let names = &self.mocap.put.users;
        match names.as_slice() {
            [] => "Nobody".to_owned(),
            [one] => one.clone(),
            [one, two] => format!("{one}, {two}"),
            [one, two, rest @ ..] => format!("{one}, {two} and {} more", rest.len()),
        }
    }

    /// The clips the character has, for the list. What goes over a body that
    /// is moving already, and a grid of aims, are no clips to act out.
    pub(crate) fn mocap_clips(&mut self) -> Result<Arc<[AnimSummary]>, String> {
        let (graph, put) = self.mocap_his()?;
        if let Some(clips) = &put.clips {
            return clips.clone();
        }
        let info = self.anim_info(graph).map_err(|e| e.to_string());
        let mut users: Vec<String> = Vec::new();
        let clips: Result<Arc<[AnimSummary]>, String> = info.map(|info| {
            users = info.users.iter().map(|u| u.name.rsplit('\\').next().unwrap_or(&u.name).replace('_', " ")).collect();
            info.animations.into_iter().filter(|a| a.kind == "base" && !a.aim_grid).collect()
        });
        users.sort_unstable();
        users.dedup();
        self.mocap.put.users = users;
        self.mocap.put.clips = Some(clips.clone());
        clips
    }

    pub(crate) fn mocap_graph(&mut self) -> Result<Arc<Graph>, String> {
        let (tag, put) = self.mocap_his()?;
        if let Some(graph) = &put.graph {
            return graph.clone();
        }
        let graph = self.anim_graph(tag).map(Arc::new);
        self.mocap.put.graph = Some(graph.clone());
        graph
    }

    /// His clip numbered `index`, as the disc has it.
    fn mocap_read(&mut self, index: usize) -> Result<Arc<AnimDoc>, String> {
        let (graph, put) = self.mocap_his()?;
        if let Some(clip) = put.read.get(&index) {
            return clip.clone();
        }
        let clip = self.anim_on_disc(graph, index).map(Arc::new).map_err(|e| e.to_string());
        self.mocap.put.read.insert(index, clip.clone());
        clip
    }

    fn mocap_index(&mut self, name: &str) -> Result<usize, String> {
        let clips = self.mocap_clips()?;
        clips.iter().find(|c| c.name == name).map(|c| c.index).ok_or_else(|| format!("He has no clip called {name}. Choose another"))
    }

    /// The clip yours takes the place of. None for a new one.
    pub(crate) fn mocap_replaced(&mut self) -> Option<AnimSummary> {
        let joined = self.mocap.joined();
        let name = joined.over.clone().filter(|_| joined.replace)?;
        self.mocap_clips().ok()?.iter().find(|c| c.name == name).cloned()
    }

    /// Why the clip it replaces cannot be looked at.
    pub(crate) fn mocap_his_off(&self) -> Option<&'static str> {
        let joined = self.mocap.joined();
        match (joined.replace, &joined.over) {
            (false, _) => Some("A new clip takes the place of none of his"),
            (true, None) => Some(CHOOSE),
            _ => None,
        }
    }

    /// Where the clip is played from, and the name it is asked for by. A
    /// weapon in his hands decides the class; else the clip it replaces.
    pub(crate) fn mocap_place(&mut self) -> Option<(Set, String)> {
        let replaced = self.mocap_replaced();
        let used = replaced.and_then(|clip| {
            let uses = self.mocap_graph().ok()?.uses(clip.index);
            uses.iter().find_map(|u| use_of(&u.words)).map(|(set, state)| (set, state.to_owned()))
        });
        let held = self.mocap_held();
        match (used, held) {
            (Some(used), None) => Some(used),
            (Some((set, state)), Some((class, kind))) => Some((Set::new(&set.mode, &class, &kind), state)),
            (None, Some((class, kind))) => Some((Set::new(EMPTY[0], &class, &kind), action_for(&self.mocap.name))),
            (None, None) => None,
        }
    }

    /// How he stands while he does it: his idle for `class`, or for what he
    /// holds.
    fn mocap_stance(&mut self, class: Option<&str>) -> Result<(Set, Side), String> {
        let set = match (self.mocap_place(), class) {
            (Some((set, _)), Some(class)) => Set::new(&set.mode, class, "any"),
            (None, Some(class)) => Set::new(EMPTY[0], class, "any"),
            (Some((set, _)), None) => set,
            (None, None) => Set::new(EMPTY[0], EMPTY[1], EMPTY[2]),
        };
        let graph = self.mocap_graph()?;
        // Only standing has an idle of its own in some of his ways to move.
        let standing = Set::new(EMPTY[0], &set.class, &set.kind);
        let found = [&set, &standing].into_iter().find_map(|s| graph.find(s, false, IDLE)?.clip.local());
        let index = found.ok_or_else(|| format!("He has no idle for {}", set_words(&set)))?;
        let name = graph.clips.get(index).map(|c| c.name.clone()).unwrap_or_default();
        Ok((set, Side { name, clip: self.mocap_read(index)? }))
    }

    /// Yours between the clips either side, as it is decided now: while the
    /// take is worked out, the last one that was.
    pub(crate) fn mocap_joining(&mut self) -> Result<Arc<Joining>, String> {
        let rig = self.mocap_rig()?;
        let solved = self.mocap_solved().ok_or("It is being worked out on his bones")?;
        self.mocap_join_of(&rig, solved)
    }

    fn mocap_join_of(&mut self, rig: &Rig, solved: Arc<Solved>) -> Result<Arc<Joining>, String> {
        self.mocap_his()?;
        let joined = self.mocap.joined().clone();
        let looping = self.mocap.clean().is_some_and(|c| c.looping);
        // What he holds is read beside the page: how he stands waits for it.
        let known = joined.holding.is_none() || self.mocap_held().is_some();
        let same = self.mocap.put.joining.as_ref().filter(|(s, j, l, _)| Arc::ptr_eq(s, &solved) && *j == joined && *l == looping);
        if let Some((.., joining)) = same.filter(|_| known) {
            return Ok(joining.clone());
        }
        let joining = Arc::new(self.mocap_joined_for(rig, &solved, None)?);
        self.mocap.put.joining = Some((solved, joined, looping, joining.clone()));
        self.mocap.put.mark += 1;
        Ok(joining)
    }

    /// The same for the weapon class `class`, or for what he holds.
    fn mocap_joined_for(&mut self, rig: &Rig, solved: &Solved, class: Option<&str>) -> Result<Joining, String> {
        let joined = self.mocap.joined().clone();
        let stance = self.mocap_stance(class);
        let side = |app: &mut Self, name: &Option<String>| -> Result<Side, String> {
            match name {
                None => stance.as_ref().map(|(_, side)| side.clone()).map_err(Clone::clone),
                Some(name) => {
                    let index = app.mocap_index(name)?;
                    Ok(Side { name: name.clone(), clip: app.mocap_read(index)? })
                }
            }
        };
        let (before, after) = (side(self, &joined.before), side(self, &joined.after));
        let still = |side: &Result<Side, String>, last: bool| {
            let side = side.as_ref().ok()?;
            Some(pose_of(rig, &side.clip.sample(if last { side.clip.frames().saturating_sub(1) as f32 } else { 0.0 })))
        };
        let (from, to) = (still(&before, true), still(&after, false));
        let armed = stance.as_ref().is_ok_and(|(set, _)| set.class != EMPTY[1] && set.class != "any");
        let stands: Vec<Pose> = stance.as_ref().map(|(_, side)| (0..side.clip.frames()).map(|n| pose_of(rig, &side.clip.sample(n as f32))).collect()).unwrap_or_default();
        // One that is joined to itself is repeated by the game, whole.
        let blends = self.mocap_blend_off().is_none();
        let joins = Joins {
            blend_in: if blends { joined.blend_in } else { 0 },
            blend_out: if blends { joined.blend_out } else { 0 },
            times: joined.times,
            moves: joined.moves,
            legs: joined.legs,
            on_grip: joined.on_grip && armed,
            on_barrel: joined.on_barrel && armed,
        };
        let around = Around { before: from.as_ref(), after: to.as_ref(), stance: &stands };
        let clip = Arc::new(mocap::into_game(solved, &rig.skeleton, &rig.map, &joins, around));
        Ok(Joining { before, after, clip, stance: stance.map(|(set, _)| set_words(&set)), size: OnceCell::new(), slides: OnceCell::new() })
    }

    /// Why it has no blend at its ends.
    pub(crate) fn mocap_blend_off(&self) -> Option<&'static str> {
        let round = self.mocap.clean().is_some_and(|c| c.looping) && self.mocap.joined().times <= 1;
        round.then_some("Its end is joined to its start in Clean up, so the game repeats it whole")
    }

    /// Why his hands have nothing to stay on.
    pub(crate) fn mocap_grip_off(&mut self) -> Option<&'static str> {
        let set = self.mocap_place().map(|(set, _)| set);
        set.is_none_or(|s| s.class == EMPTY[1] || s.class == "any").then_some("He holds no weapon. Choose one under Holding, or replace a clip with one")
    }

    /// The weapon classes he has an idle for, besides the one it is for.
    pub(crate) fn mocap_classes(&mut self) -> Vec<String> {
        let mode = self.mocap_place();
        let (mode, own) = mode.map_or((EMPTY[0].to_owned(), String::new()), |(set, _)| (set.mode, set.class));
        let Ok(graph) = self.mocap_graph() else { return Vec::new() };
        let mut all: Vec<String> = graph
            .sets()
            .into_iter()
            .filter(|(set, _, kind)| set.mode == mode && set.class != own && set.class != "any" && kind.actions.iter().any(|a| a.name == IDLE))
            .map(|(set, ..)| set.class)
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Change how it joins the game's clips, as one step. Edits with the same
    /// `run` are one.
    pub(crate) fn mocap_joins(&mut self, name: &str, run: Option<u64>, change: impl FnOnce(&mut Joined)) -> bool {
        self.mocap.edits.edit(name, run, |e| change(&mut e.joined))
    }

    /// [`super::Act::Join`].
    pub(super) fn mocap_join(&mut self, set: &serde_json::Map<String, Value>) -> Result<String, String> {
        let next = with(self.mocap.joined(), set, "how it joins the game")?;
        if next.blend_in.max(next.blend_out) > Joins::MOST_BLEND {
            return Err(format!("A blend is {} frames at the most", Joins::MOST_BLEND));
        }
        if !(1..=Joins::MOST_TIMES).contains(&next.times) {
            return Err(format!("It goes round 1 to {} times", Joins::MOST_TIMES));
        }
        for name in [&next.over, &next.before, &next.after].into_iter().flatten() {
            self.mocap_index(name)?;
        }
        if let Some(path) = &next.holding {
            self.mocap_weapon_known(path)?;
        }
        if !next.also.is_empty() {
            let classes = self.mocap_classes();
            if let Some(none) = next.also.iter().find(|c| !classes.contains(c)) {
                return Err(format!("He has no idle for {none}. Those he has are {}", classes.join(", ")));
            }
        }
        self.mocap_joins("How it joins the game", None, |j| *j = next);
        self.mocap_keep()?;
        Ok(String::new())
    }

    /// [`super::Act::Over`].
    pub(super) fn mocap_over(&mut self, clip: Option<usize>) -> Result<String, String> {
        let Some(index) = clip else {
            self.mocap_joins("Add a new clip", None, |j| j.replace = false);
            self.mocap.put.his = false;
            return self.mocap_keep().map(|()| String::new());
        };
        let clips = self.mocap_clips()?;
        let clip = clips.iter().find(|c| c.index == index).ok_or("He has no such clip")?;
        if let Some(why) = &clip.error {
            return Err(why.clone());
        }
        let name = clip.name.clone();
        self.mocap_joins("The clip it replaces", None, |j| (j.replace, j.over) = (true, Some(name)));
        self.mocap_keep()?;
        Ok(String::new())
    }

    /// Him in the game at the playhead: in the clip before, in yours, in the
    /// clip after, or in the one yours takes the place of.
    pub(super) fn mocap_in_game(&mut self, rig: &Rig) -> Result<tags::anim_sample::Pose, String> {
        let head = self.mocap.put.head;
        if self.mocap.put.his {
            let clip = self.mocap_replaced().ok_or(CHOOSE)?;
            let clip = self.mocap_read(clip.index)?;
            let last = clip.frames().saturating_sub(1) as f32;
            return Ok(clip.sample((head * mocap::FPS as f32).min(last)));
        }
        let joining = self.mocap_joining()?;
        Ok(match (joining.at(head), &joining.before, &joining.after) {
            (Moment::Before(at), Ok(side), _) | (Moment::After(at), _, Ok(side)) => side.clip.sample(at.min(side.clip.frames().saturating_sub(1) as f32)),
            (Moment::Yours(n), ..) => sample(rig, joining.clip.root.get(n).copied().unwrap_or_default(), joining.clip.rotations.get(n).map_or(&[], Vec::as_slice)),
            _ => return Err("There is nothing to show here".to_owned()),
        })
    }

    /// How long what is played in "Put it in the game" is.
    pub(crate) fn mocap_game_long(&mut self) -> f32 {
        if self.mocap.put.his {
            return self.mocap_replaced().map_or(0.0, |c| seconds(c.frames, mocap::FPS));
        }
        self.mocap_joining().map_or(0.0, |j| j.long())
    }

    /// Why it cannot be written now.
    pub(crate) fn mocap_put_off(&self) -> Option<&'static str> {
        let joined = self.mocap.joined();
        if self.mocap.busy() {
            Some("Stop the recording first")
        } else if self.mocap.taken().is_none() {
            Some("Record a take first")
        } else if self.pose.character.is_none() {
            Some(NOBODY)
        } else if joined.replace && joined.over.is_none() {
            Some(CHOOSE)
        } else {
            None
        }
    }

    /// Write the clip into the package that is saved to, and one for each
    /// other class it is for.
    pub(super) fn mocap_put(&mut self) -> Result<String, String> {
        if let Some(why) = self.mocap_put_off() {
            return Err(why.to_owned());
        }
        let rig = self.mocap_rig()?;
        if rig.map.bones.is_empty() {
            return Err("None of his bones is one of a person's, so he cannot be acted out".to_owned());
        }
        if let Some(path) = self.mocap.joined().holding.clone() {
            self.mocap_weapon_known(&path)?;
            self.mocap_held().ok_or("The weapon he holds is still being read. Try again in a moment")?;
        }
        let solved = self.mocap_solved_now()?;
        let joined = self.mocap.joined().clone();
        // Every one is made before the first is written.
        let mut all = Vec::new();
        for class in std::iter::once(None).chain(joined.also.iter().map(|c| Some(c.as_str()))) {
            let goes = self.mocap_goes(class)?;
            let joining = self.mocap_joined_for(&rig, &solved, class)?;
            all.push((goes, anim_edit::to_clip(&joining.clip, &rig.skeleton)?, joining.clip.rotations.len()));
        }
        let package = self.save_package(None)?;
        let mut said = Vec::new();
        for (goes, clip, frames) in all {
            let (words, saved) = self.mocap_write(goes, clip, frames, &package)?;
            said.push(words);
            let written = Written { package: saved.package, source: saved.source };
            self.mocap.put.written.retain(|w| *w != written);
            self.mocap.put.written.push(written);
        }
        self.mocap_keep()?;
        let done = said.join(". ");
        self.mocap.put.done = Some(done.clone());
        Ok(done)
    }

    /// Where the clip for `class` goes: over the one of his that is asked for
    /// by the same name there, or to a new one.
    fn mocap_goes(&mut self, class: Option<&str>) -> Result<Goes, String> {
        let joined = self.mocap.joined().clone();
        let place = self.mocap_place();
        let Some(class) = class else {
            if joined.replace {
                return Ok(Goes::Over(self.mocap_index(joined.over.as_deref().ok_or(CHOOSE)?)?));
            }
            let place = place.map(|(set, action)| DraftPlacement { mode: set.mode, class: set.class, weapon_type: set.kind, action });
            return Ok(Goes::New { name: self.mocap.name.clone(), place: place.unwrap_or_default() });
        };
        let (mode, action) = place.map_or_else(|| (EMPTY[0].to_owned(), action_for(&self.mocap.name)), |(set, action)| (set.mode, action));
        let graph = self.mocap_graph()?;
        let set = Set::new(&mode, class, "any");
        // One that is found under another class is not this one's.
        let own = graph.find(&set, false, &action).filter(|f| f.set.class == class).and_then(|f| f.clip.local());
        Ok(match own.filter(|_| joined.replace) {
            Some(index) => Goes::Over(index),
            None => Goes::New { name: format!("{}_{class}", self.mocap.name), place: DraftPlacement { mode, class: class.to_owned(), weapon_type: "any".to_owned(), action } },
        })
    }

    fn mocap_write(&mut self, goes: Goes, clip: AnimDoc, frames: usize, package: &str) -> Result<(String, SavedAnimation), String> {
        let on = self.pose_character().map_err(|e| e.to_string())?;
        let (doc, graph) = (on.doc, on.graph);
        match goes {
            Goes::Over(index) => {
                let was = self.mocap_read(index)?.frames();
                let into = self.anim_open(graph, index).map_err(|e| e.to_string())?;
                let name = self.anim_doc(into).map_err(|e| e.to_string())?.name().to_owned();
                self.anim_put(doc, clip, Some(into)).map_err(|e| e.to_string())?;
                let saved = self.anim_save(into, package, AnimationPlacement::default()).map_err(words)?;
                Ok((format!("{name} is yours in {}: {frames} frames, was {was}", saved.package), saved))
            }
            Goes::New { name, place } => {
                let clip = clip.duplicate(name.clone())?;
                let placement = Self::clip_place(&name, frames, &place).map_err(words)?;
                let (_, saved) = self.clip_keep(doc, clip, &placement, package, |pose| &mut pose.mocap).map_err(words)?;
                Ok((format!("{name} is a clip of his in {}: {frames} frames", saved.package), saved))
            }
        }
    }

    /// Why it cannot be played in the game.
    pub(crate) fn mocap_try_off(&self) -> Option<String> {
        if let Some(why) = self.mocap_put_off() {
            return Some(why.to_owned());
        }
        if !self.mocap.joined().replace {
            return Some("Nothing in the game plays a new clip by itself. Replace one of his to see it there".to_owned());
        }
        if !cfg!(feature = "native") {
            return Some("The page does not start the level from here. Put it in the game, then open the package in ick on your computer to play it".to_owned());
        }
        let (Some(his), Some(open)) = (self.shown_map_name(), self.session.map_name()) else {
            return Some("Open the level he is in first: Play starts the level that is open".to_owned());
        };
        (!his.eq_ignore_ascii_case(open)).then(|| format!("He is from {his}, and {open} is open. Open {his} to play it there"))
    }

    /// [`super::Act::Try`]: the window starts the level, with the package.
    pub(super) fn mocap_try(&mut self) -> Result<String, String> {
        if let Some(why) = self.mocap_try_off() {
            return Err(why);
        }
        let done = self.mocap_put()?;
        self.mocap.put.play = true;
        Ok(format!("{done}. The level starts with it"))
    }

    /// Whether the level is to be played now. Asked once.
    #[cfg(feature = "native")]
    pub(crate) fn mocap_plays_level(&mut self) -> bool {
        std::mem::take(&mut self.mocap.put.play)
    }

    /// Why there is nothing to take out of the package.
    pub(crate) fn mocap_put_back_off(&self) -> Option<&'static str> {
        self.mocap.put.written.is_empty().then_some("Nothing was put in the game from here yet")
    }

    /// [`super::Act::PutBack`]: what was written leaves its package, and the
    /// clips of his are the disc's again.
    pub(super) fn mocap_put_back(&mut self) -> Result<String, String> {
        if let Some(why) = self.mocap_put_back_off() {
            return Err(why.to_owned());
        }
        let written = self.mocap.put.written.clone();
        let mut gone = 0;
        for w in &written {
            gone += self.revert_rows(&w.package, &[RowKey::Item(w.source.clone())])?;
            self.anim_not_saved(&w.package, &w.source).map_err(|e| e.to_string())?;
            self.mocap.put.written.retain(|left| left != w);
        }
        self.mocap.put.done = None;
        self.mocap_keep()?;
        Ok(match gone {
            0 => "It was taken out of the package already".to_owned(),
            1 => "The old one is back: yours is out of the package. The take is still here".to_owned(),
            n => format!("The old ones are back: {n} clips are out of the package. The take is still here"),
        })
    }

    /// File > Save on the page: the clip on the last part. The takes are
    /// kept as they are made.
    pub(crate) fn mocap_save(&mut self) {
        let _said = self.mocap_act(&super::Act::Put {});
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_use_names_a_place_and_what_is_asked_for() {
        assert_eq!(use_of("combat:rifle:br reload_1"), Some((Set::new("combat", "rifle", "br"), "reload_1")));
        assert_eq!(use_of("suspension"), None);
        assert_eq!(set_words(&Set::new("combat", "rifle", "any")), "combat, rifle");
        assert_eq!(set_words(&Set::new("any", "any", "any")), "anything");
        assert_eq!(set_words(&Set::new("warthog_g", "any", "any")), "Warthog gunner");
    }

    #[test]
    fn what_was_decided_before_a_setting_was_there_still_reads() {
        assert_eq!(serde_json::from_str::<Joined>("{}").unwrap(), Joined::default());
    }
}
