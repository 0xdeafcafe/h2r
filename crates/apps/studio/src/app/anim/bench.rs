//! What the Clip screen shows of a graph and has in hand
//! (docs/apps/studio/design/animation.md): the clip, the moment, the bones
//! and keys picked, and what can be done to them ([`Act`]). The screen and
//! the agent API (`clip.view`, `clip.do`) both go through here, so a press
//! and a call do the same.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anim_edit::graph::{Edit, EventList, Graph, Pick, What};
use anim_edit::{AnimDoc, Bone, ClipEdit, ClipKind, Gesture, Interp, Key, Node, ik, mirror, turn};
use map::TagId;
use scenario_edit::native_view::preview::ModelMarker;
use serde::{Deserialize, Serialize};
use tags::anim_keys::{self, Kind, Tolerance};
use tags::anim_move::{self, Step};
use tags::anim_sample::NodeDefault;

use super::grab::{self, clip_of_path, clip_path};
use super::sheet::{self, Dot, Held, Row};
use super::view::{Clip, Shown};
use super::{AnimInfo, AnimSummary, DraftPlacement, GraphKey, HZ, PoseAnswer, PoseNode, Transport, channel_value, key_values, node_label};
use crate::app::art_reads::is_reading;
use crate::app::frame;
use crate::app::graph::Address;
use crate::app::pose::View;
use crate::app::shell::Page;

use crate::app::{Action, App, NavAction};

/// What a drag in the picture does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    /// Picks bones, and turns the picture.
    Pick,
    #[default]
    Turn,
    Move,
    Size,
}

impl Tool {
    pub fn kind(self) -> Option<Kind> {
        match self {
            Self::Pick => None,
            Self::Turn => Some(Kind::Rotation),
            Self::Move => Some(Kind::Translation),
            Self::Size => Some(Kind::Scale),
        }
    }
}

/// A key of the clip: its bone, its channel and its frame.
pub type KeyAt = (usize, Kind, usize);

/// A key that was copied: how far after the first of them it stands, and
/// what it is on the other side of the body.
#[derive(Clone, Debug, PartialEq)]
struct Copied {
    node: usize,
    kind: Kind,
    after: usize,
    key: Key,
    across: Option<(usize, [f32; 4])>,
}

/// Which page of a graph's clips is in front.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ClipPage {
    #[default]
    Clip,
    Graph,
    Table,
}

impl ClipPage {
    pub(crate) const ALL: [Self; 3] = [Self::Clip, Self::Graph, Self::Table];

    pub(crate) fn id(self) -> &'static str {
        ["clip", "graph", "table"][self as usize]
    }
}

/// What the Clip screen shows and has in hand.
pub struct Bench {
    pub(crate) tag: Option<TagId>,
    key: Option<GraphKey>,
    pub(crate) info: Option<Result<Arc<AnimInfo>, String>>,
    pub(crate) graph: Option<Result<Arc<Graph>, String>>,
    steps: Option<(usize, Result<Arc<Vec<Step>>, String>)>,
    pub(crate) clip: Clip,
    pub(crate) model: usize,
    /// A weapon shown in the wearer's hand, only in the preview.
    pub(crate) weapon: Option<TagId>,
    /// The clip an overlay is seen over.
    pub(crate) base: Option<usize>,
    pub(crate) head: Transport,
    /// The bones picked, and the one the fields are of.
    pub(crate) bones: BTreeSet<usize>,
    pub(crate) lead: Option<usize>,
    pub(crate) keys: BTreeSet<KeyAt>,
    pub(crate) view: View,
    /// Another clip came in front: he is framed again if he is not where the
    /// one before had him.
    pub(crate) put: bool,
    pub(crate) page: ClipPage,
    pub(crate) hands: Hands,
    /// Only what is picked has tracks.
    pub(crate) only: bool,
    pub(crate) only_missing_overlays: bool,
    pub(crate) curves: bool,
    /// Times are written in frames.
    pub(crate) counts: bool,
    /// The part that repeats, in frames.
    pub(crate) range: Option<[usize; 2]>,
    placements: HashMap<u64, DraftPlacement>,
    /// New clips that began with nothing: no cards over them.
    pub(crate) begun: HashSet<u64>,
    copied: Vec<Copied>,
    /// What the last act did, or why it did not.
    pub(crate) said: Option<Result<String, String>>,
    /// The clip the navigation is on.
    nav: Option<usize>,
    /// The edit under way, by what does it.
    drag: Option<(String, Gesture)>,
    /// The name and the length in frames of the sounds and effects clips
    /// start, by tag.
    starts: HashMap<u32, (String, f32)>,
    /// What was found in the clip ([`super::find`]).
    pub(super) found: Option<(super::find::Of, Result<Arc<super::find::Findings>, String>)>,
}

/// How the picture takes a drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hands {
    pub tool: Tool,
    /// A bone that is turned, moved or sized keys itself at this frame.
    /// Off, it changes for the whole clip.
    pub key_as_i_go: bool,
    /// A hand or a foot is moved by itself and its limb follows.
    pub hold: bool,
    /// The other side does the same.
    pub mirror: bool,
    /// Turns go by 5 degrees.
    pub snap: bool,
    /// What is dragged on the timeline catches on the other keys.
    pub catch: bool,
    /// His bones are drawn over him.
    pub bones: bool,
}

impl Default for Hands {
    fn default() -> Self {
        Self { tool: Tool::Turn, key_as_i_go: true, hold: false, mirror: false, snap: false, catch: true, bones: true }
    }
}

impl Default for Bench {
    fn default() -> Self {
        Self {
            tag: None,
            key: None,
            info: None,
            graph: None,
            steps: None,
            clip: Clip::Retail(0),
            model: 0,
            weapon: None,
            base: None,
            head: Transport { looping: true, ..Transport::default() },
            bones: BTreeSet::new(),
            lead: None,
            keys: BTreeSet::new(),
            view: View::default(),
            put: false,
            page: ClipPage::Clip,
            hands: Hands::default(),
            only: false,
            only_missing_overlays: false,
            curves: false,
            counts: true,
            range: None,
            placements: HashMap::new(),
            begun: HashSet::new(),
            copied: Vec::new(),
            said: None,
            nav: None,
            drag: None,
            starts: HashMap::new(),
            found: None,
        }
    }
}

impl Bench {
    /// Pick one bone, or none.
    pub(crate) fn pick_bone(&mut self, bone: Option<usize>) {
        self.bones = bone.into_iter().collect();
        self.lead = bone;
    }

    /// Pick `bone` as well, or let it go.
    pub(crate) fn also_bone(&mut self, bone: usize) {
        if self.bones.remove(&bone) {
            if self.lead == Some(bone) {
                self.lead = self.bones.iter().next_back().copied();
            }
        } else {
            self.bones.insert(bone);
            self.lead = Some(bone);
        }
    }

    /// The frame the playhead is on.
    pub(crate) fn frame(&self) -> usize {
        self.head.frame.round().max(0.0) as usize
    }

    /// Whether an edit is under way.
    pub(crate) fn busy(&self) -> bool {
        self.drag.is_some()
    }

    pub(crate) fn has_copied(&self) -> bool {
        !self.copied.is_empty()
    }

    /// The steps of the edit `by` make one step of Undo for as long as it
    /// goes on.
    fn goes_on(&self, by: &str) -> Option<Gesture> {
        self.drag.as_ref().filter(|(what, _)| what == by).map(|(_, g)| *g)
    }
}

/// The clip shown, looked up once and passed about.
#[derive(Clone, Debug)]
pub struct Showing {
    pub tag: TagId,
    pub clip: Clip,
    /// Its document; an aim grid has none, nor has a clip that does not read.
    pub doc: Option<u64>,
    pub summary: AnimSummary,
    pub frames: usize,
    pub model: Option<String>,
    pub base: Option<usize>,
    /// Why it has no document.
    pub why: Option<String>,
}

impl Showing {
    /// Its number in the graph, when it is one of the graph's own.
    pub fn retail(&self) -> Option<usize> {
        match self.clip {
            Clip::Retail(i) => Some(i),
            Clip::Draft(_) => None,
        }
    }

    pub fn overlay(&self) -> bool {
        self.summary.kind == "overlay"
    }

    fn doc(&self) -> Result<u64, String> {
        self.doc.ok_or_else(|| self.why.clone().unwrap_or_else(|| "It has no keys to change".to_owned()))
    }
}

/// What starts at a moment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Starts {
    /// One of the graph's own moments, by its number
    /// ([`anim_edit::graph::EVENTS`]).
    Event(i16),
    /// A sound, by its path.
    Sound(String),
    /// An effect, by its path.
    Effect(String),
}

fn sixty() -> usize {
    60
}

/// Something done to the clip shown. What it is done to is what is picked,
/// at the playhead, unless it says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    /// Key the bones picked as they stand, or the whole body.
    Key {},
    /// Give a bone a turn (degrees about X, Y and Z), a place or a size.
    Put { bone: Bone, tool: Tool, to: Vec<f32> },
    /// Bring a hand or a foot to a point of the model, its limb following.
    Reach { bone: Bone, to: [f32; 3] },
    /// Take away the keys picked, or those of the bones picked here.
    Unkey {},
    /// Take away every key of the bones picked.
    Clear {},
    /// Take away every other key of the bones picked.
    Thin {},
    /// Give the other side what the bones picked have here, or swap the
    /// sides of the whole clip.
    Mirror {},
    /// Copy the keys picked, or those of the bones picked here, or all here.
    Copy {},
    /// Put what was copied from here on, or on the other side.
    Paste {
        #[serde(default)]
        across: bool,
    },
    /// How the keys picked, or those here, go to the next.
    Between { shape: Interp },
    Length { frames: usize },
    /// Move the keys picked, or those of the bones picked here, this many
    /// frames on, or back.
    Shift { by: i32 },
    /// Take away the keys the clip looks the same without.
    Fewer {},
    /// Something starts at a frame, the playhead's without one.
    Moment {
        starts: Starts,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<usize>,
    },
    MoveMoment { list: EventList, index: usize, frame: usize },
    RemoveMoment { list: EventList, index: usize },
    /// The frame a clip of the graph goes round to.
    Repeats { from: usize },
    /// A new clip's name.
    Name { name: String },
    /// How an unkeyed draft is composed with the rest of the animation.
    Playback { kind: ClipKind },
    /// When a new clip plays: what is not said stays.
    Plays {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        doing: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        holding: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        weapon: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        when: Option<String>,
    },
    /// A clip with nothing in it, shown.
    New {
        name: String,
        #[serde(default = "sixty")]
        frames: usize,
    },
    /// A copy of the clip shown, or of `clip`, shown.
    Duplicate {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// A clip of another body, by its document, on this one, shown.
    From { doc: u64 },
    /// Any other edit of a clip (`anim.clip.edit`): hold the feet, bring its
    /// end round to its start, retime it.
    Edit { edit: ClipEdit },
    /// A JMA of this body, or the first clip of a GLB or glTF file, shown.
    Bring { file: PathBuf },
}

/// The body as it stands at one frame, for what needs all of it.
struct Stood {
    nodes: Vec<Node>,
    rest: Vec<NodeDefault>,
    local: Vec<([f32; 4], [f32; 3])>,
    /// Under an overlay: what its keys are added to.
    base: Option<Vec<PoseNode>>,
}

impl Stood {
    /// The value a key holds for a bone's own turn or place.
    fn key(&self, node: usize, kind: Kind, value: [f32; 4]) -> [f32; 4] {
        let Some(base) = self.base.as_ref().and_then(|b| b.get(node)) else { return value };
        match kind {
            Kind::Rotation => turn::unit(turn::hamilton(turn::conj(base.rotation), value)),
            Kind::Translation => std::array::from_fn(|i| value[i] - base.translation.get(i).copied().unwrap_or(0.0)),
            Kind::Scale => [value[0] / base.scale, 0.0, 0.0, 0.0],
        }
    }

    /// What the bones on the other side of `from` hold to stand as they do.
    fn across(&self, from: &[usize]) -> Vec<KeyValue> {
        let pairs: Vec<(usize, usize)> = from.iter().filter_map(|&n| Some((mirror::opposite(&self.nodes, n)?, n))).collect();
        let made = mirror::mirror_values(&self.nodes, &self.rest, &self.local, &pairs);
        made.into_iter().map(|(node, kind, value)| (node, kind, self.key(node, kind, value))).collect()
    }

    /// The keys that bring a hand or a foot to `to`, its limb bent the way
    /// it is bent now. It keeps its own turn.
    fn reach(&self, end: usize, to: [f32; 3]) -> Result<Vec<KeyValue>, String> {
        let limb = ik::limb(&self.nodes, end).ok_or("Only a hand or a foot can be moved by itself")?;
        let world = ik::world(&self.nodes, &self.local);
        let pole = ik::default_pole(&world, limb);
        let (upper, lower) = ik::solve(&self.nodes, &self.local, limb, to, pole).ok_or("Its limb has no length")?;
        let mut local = self.local.clone();
        local[limb.upper].0 = upper;
        local[limb.lower].0 = lower;
        let held = ik::world(&self.nodes, &local)[limb.lower].0;
        let own = turn::unit(turn::hamilton(turn::conj(held), world[end].0));
        let bones = [(limb.upper, upper), (limb.lower, lower), (end, own)];
        Ok(bones.map(|(n, q)| (n, Kind::Rotation, self.key(n, Kind::Rotation, q))).to_vec())
    }
}

/// A bone's channel and the value a key of it holds.
pub type KeyValue = (usize, Kind, [f32; 4]);

fn verb(kind: Kind) -> &'static str {
    match kind {
        Kind::Rotation => "Turn",
        Kind::Translation => "Move",
        Kind::Scale => "Size",
    }
}

/// `r_upperarm`, or `3 bones`.
fn named(doc: &AnimDoc, bones: &BTreeSet<usize>) -> String {
    match bones.iter().next() {
        Some(one) if bones.len() == 1 => node_label(doc.nodes(), *one),
        _ => format!("{} bones", bones.len()),
    }
}

/// The channels of `node` that have keys, and its turn, and the place of a
/// bone nothing holds: what a key on the whole bone keys.
pub(super) fn channels(doc: &AnimDoc, node: usize) -> Vec<Kind> {
    let root = super::parent_of(doc.nodes(), node).is_none();
    let wanted = |k: &Kind| *k == Kind::Rotation || (root && *k == Kind::Translation) || !doc.keys(node, *k).is_empty();
    Kind::ALL.into_iter().filter(wanted).collect()
}

/// `keys` without every other one, the first and the last kept.
fn thinned(keys: &[Key]) -> Vec<Key> {
    let last = keys.len().saturating_sub(1);
    keys.iter().enumerate().filter(|(i, _)| i % 2 == 0 || *i == last).map(|(_, k)| *k).collect()
}

fn frame_of(frame: usize) -> Result<i16, String> {
    i16::try_from(frame).map_err(|_| format!("frame {frame} is past what a clip holds"))
}

#[cfg_attr(test, heard_macro::heard(looks(clip_showing, clip_pose, clip_steps, clip_rows)))]
impl App {
    /// Whether the page in front is the Clip screen: a graph, shown as its
    /// clips and not as fields or bytes.
    pub(crate) fn clip_in_front(&self) -> bool {
        let Some(link) = self.frame.chain.current() else { return false };
        let graph = matches!(&link.address, Address::Tag { key, .. } if key.group.0 == *b"jmad");
        let page = matches!(self.front_page(), Page::Link(_) | Page::Scripts | Page::Cinematics | Page::Sky);
        graph && !page && frame::tab_of(&link.address, &link.lens) == "animation"
    }

    /// Which graph takes this file as a new clip, while its Clip page is in front.
    pub(crate) fn clip_drop_target(&self, file: &Path) -> Option<TagId> {
        let takes = file.extension().is_some_and(|ext| ["glb", "gltf", "jma"].iter().any(|e| ext.eq_ignore_ascii_case(*e)));
        (takes && self.clip_in_front()).then(|| self.front_tag_doc()).flatten()
    }

    /// Bring the file into the Clip page if it is in front. The status shows the result.
    #[cfg(not(feature = "native"))]
    pub(crate) fn clip_file_drop(&mut self, file: &Path) -> bool {
        let Some(tag) = self.clip_drop_target(file) else { return false };
        let _said = self.clip_drop_into(tag, file);
        true
    }

    pub(crate) fn clip_drop_into(&mut self, tag: TagId, file: &Path) -> Result<String, String> {
        self.clip_follow(tag);
        if self.anim.bench.tag != Some(tag) {
            return Err("The animation graph could not be read".to_owned());
        }
        self.clip_act(&Act::Bring { file: file.to_owned() })
    }

    /// The graph the Clip screen is of now, when it is in front.
    pub(crate) fn clip_graph(&self) -> Option<TagId> {
        self.anim.bench.tag
    }

    /// The graph a call that names none is about: the one whose Clip screen
    /// is in front, drawn already or not, else the one it showed last.
    pub(crate) fn clip_asked(&self) -> Option<TagId> {
        let front = self.clip_in_front().then(|| self.front_tag_doc()).flatten();
        front.or_else(|| self.clip_graph())
    }

    /// Show graph `tag`, or go on with it as its edits have it by now. Once
    /// a frame, and before a call of the API.
    pub(crate) fn clip_follow(&mut self, tag: TagId) {
        let key = self.anim_graph_key(tag);
        if self.anim.bench.key.as_ref() != Some(&key) {
            let info = self.anim_info(tag).map(Arc::new).map_err(|e| e.to_string());
            #[cfg(feature = "native")]
            if info.is_ok() {
                self.clips_come_back(tag);
            }
            if let Err(why) = &info
                && is_reading(why)
            {
                // The graph shown stays as it was; another one is on its way.
                if self.anim.bench.tag != Some(tag) {
                    let kept = std::mem::take(&mut self.anim.bench);
                    self.anim.bench = Bench { tag: Some(tag), info: Some(info), hands: kept.hands, placements: kept.placements, begun: kept.begun, copied: kept.copied, only: kept.only, curves: kept.curves, counts: kept.counts, ..Bench::default() };
                }
                return;
            }
            let graph = self.anim_graph(tag).map(Arc::new);
            let bench = &self.anim.bench;
            let shown = Shown { clip: bench.clip, model: bench.model, base: bench.base };
            let kept = match (&bench.key, &bench.info, &info) {
                (Some(was), Some(Ok(before)), Ok(after)) => self.anim_still_shown((was, &**before), (&key, &**after), shown),
                _ => None,
            };
            let bench = &mut self.anim.bench;
            if let Some(kept) = kept {
                (bench.clip, bench.model, bench.base) = (kept.clip, kept.model, kept.base);
            } else {
                bench.model = 0;
                bench.page = ClipPage::Clip;
                bench.view.bounds = None;
                bench.starts.clear();
                // The clip a graph opens on is not a pick: it names no element.
                bench.nav = None;
            }
            (bench.tag, bench.key, bench.info, bench.graph, bench.steps, bench.found) = (Some(tag), Some(key), Some(info), Some(graph), None, None);
            if kept.is_none() {
                self.anim.bench.weapon = None;
                self.clip_put_in_front(Clip::Retail(0));
            }
        }
        if let Some((doc, retail)) = self.anim_take_review(tag) {
            self.clip_put_in_front(retail.map_or(Clip::Draft(doc), Clip::Retail));
        }
        // The Animations table's element is the clip, both ways: an element
        // the navigation names picks its clip.
        let location = self.nav_location();
        let named = location.path.as_deref().and_then(clip_of_path).filter(|_| location.tag() == Some(tag));
        if named != self.anim.bench.nav {
            self.anim.bench.nav = named;
            if let Some(i) = named
                && self.anim.bench.clip != Clip::Retail(i)
                && self.clip_info().is_some_and(|info| i < info.animations.len())
            {
                self.clip_put_in_front(Clip::Retail(i));
            }
        }
    }

    pub(crate) fn clip_info(&self) -> Option<Arc<AnimInfo>> {
        self.anim.bench.info.as_ref()?.as_ref().ok().cloned()
    }

    pub(crate) fn clip_wearer(&mut self, model: usize) {
        let bench = &mut self.anim.bench;
        if bench.model != model {
            bench.model = model;
            bench.weapon = None;
            bench.view.bounds = None;
        }
    }

    /// The attachment that the current wearer names for the right hand.
    pub(crate) fn clip_hand_marker(&self) -> Result<ModelMarker, String> {
        let bench = &self.anim.bench;
        let info = self.clip_info().ok_or("The animation graph could not be read")?;
        let wearer = info.users.get(bench.model).ok_or("Nobody in this level wears the clip")?;
        let doc = self.shown_tags();
        let unit = doc.tag(wearer.object).filter(|tag| tag.group.0 == *b"bipd")
            .ok_or("The model wearing this clip is not a character")?;
        let at = unit.address + crate::app::in_hands::UNIT_RIGHT_HAND as u32;
        let hand = doc.read(wearer.object, at, 4)
            .and_then(|bytes| Some(u32::from_le_bytes(bytes.try_into().ok()?)))
            .and_then(|id| doc.string(id))
            .ok_or("The character has no right-hand marker for a weapon")?;
        let mode = self.model_of(wearer.object).and_then(|hlmt| crate::app::model_view::named(doc, hlmt, "render_model"))
            .ok_or("The character has no render model")?;
        let all = self.model_markers(mode)?;
        let marker = all.iter().filter(|m| m.name == hand)
            .min_by_key(|m| (m.region != -1, m.permutation != -1))
            .ok_or_else(|| format!("The model has no marker called {hand}"))?;
        Ok(ModelMarker {
            name: marker.name.clone(),
            node: usize::from(marker.bone),
            translation: marker.at,
            rotation: marker.turn,
        })
    }

    pub(crate) fn clip_hold_weapon(&mut self, weapon: Option<TagId>) -> Result<(), String> {
        if let Some(weapon) = weapon {
            self.clip_hand_marker()?;
            let doc = self.shown_tags();
            if !doc.tag(weapon).is_some_and(|tag| tag.group.0 == *b"weap") {
                return Err("Choose a weapon from this level".to_owned());
            }
            if self.model_of(weapon).and_then(|hlmt| crate::app::model_view::named(doc, hlmt, "render_model")).is_none() {
                return Err("That weapon has no render model in this level".to_owned());
            }
        }
        self.anim.bench.weapon = weapon;
        Ok(())
    }

    fn clip_put_in_front(&mut self, clip: Clip) {
        let overlay = match clip {
            Clip::Retail(i) => self.clip_info().and_then(|info| Some(info.animations.get(i)?.kind == "overlay")).unwrap_or(false),
            Clip::Draft(doc) => self.anim_doc_overlay(doc).unwrap_or(false),
        };
        let under = self.clip_base();
        let bench = &mut self.anim.bench;
        bench.put |= bench.clip != clip;
        bench.clip = clip;
        bench.base = if overlay { bench.base.or(under) } else { None };
        bench.head.frame = 0.0;
        bench.range = None;
        bench.keys.clear();
        bench.said = None;
        bench.drag = None;
    }

    fn clip_base(&self) -> Option<usize> {
        self.clip_info()?.animations.iter()
            .find(|a| a.kind == "base" && !a.aim_grid && a.error.is_none())
            .map(|a| a.index)
    }

    pub(super) fn clip_kind_changed(&mut self, doc: u64, kind: &str) {
        if self.anim.bench.clip == Clip::Draft(doc) {
            self.anim.bench.base = if kind == "overlay" { self.clip_base() } else { None };
        }
    }

    /// Restore a named clip without changing the navigation or keyboard focus.
    pub(crate) fn clip_restore(&mut self, clip: Clip) {
        self.clip_put_in_front(clip);
    }

    /// Show another clip of the graph.
    pub(crate) fn clip_pick(&mut self, clip: Clip) {
        if self.anim.bench.clip == clip {
            return;
        }
        self.clip_put_in_front(clip);
        if let (Clip::Retail(i), Some(tag)) = (clip, self.anim.bench.tag) {
            self.anim.bench.nav = Some(i);
            self.dispatch(Action::Navigate(NavAction::Go { tag, path: Some(clip_path(i)), element: None }));
        }
    }

    /// What is shown, or nothing when the graph has no clips.
    pub(crate) fn clip_showing(&mut self) -> Option<Showing> {
        let tag = self.anim.bench.tag?;
        let info = self.clip_info()?;
        let clip = self.anim.bench.clip;
        let mut why = None;
        let (doc, summary) = match clip {
            Clip::Draft(doc) => (Some(doc), self.anim_doc_info(doc).ok()?.clone()),
            Clip::Retail(i) => {
                let row = info.animations.get(i)?.clone();
                let doc = if row.aim_grid {
                    why = Some("It is a grid of aims, picked by where he looks: there is no time in it".to_owned());
                    None
                } else if let Some(bad) = &row.error {
                    why = Some(bad.clone());
                    None
                } else {
                    self.anim_open(tag, i).map_err(|e| why = Some(e.to_string())).ok()
                };
                (doc, row)
            }
        };
        let mut head = self.anim.bench.head;
        let frames = self.anim_timeline(doc, &summary, &mut head);
        self.anim.bench.head = head;
        let model = info.users.get(self.anim.bench.model).map(|m| m.name.clone());
        Some(Showing { tag, clip, doc, summary, frames, model, base: self.anim.bench.base, why })
    }

    /// The document Save, Undo and the unsaved list are about.
    pub(crate) fn clip_hold(&mut self, s: Option<&Showing>) {
        self.anim.save_selection = s.and_then(|s| {
            let doc = s.doc?;
            // With none of its keys changed, Save is for the graph's edits:
            // a moment, where it goes round to.
            let same = s.retail().is_some() && self.anim_doc_status(doc).is_ok_and(|d| !d.edited);
            if same && self.tags.is_changed(s.tag) {
                return None;
            }
            Some((s.tag, doc, s.retail().is_none().then(|| self.clip_placement(doc))))
        });
    }

    /// Say when a new clip plays.
    pub(crate) fn clip_plays(&mut self, doc: u64, place: DraftPlacement) {
        self.anim.bench.placements.insert(doc, place);
    }

    /// When a new clip plays.
    pub(crate) fn clip_placement(&self, doc: u64) -> DraftPlacement {
        self.anim.bench.placements.get(&doc).cloned().unwrap_or_default()
    }

    /// The body at `frame` of the clip.
    pub(crate) fn clip_pose(&mut self, s: &Showing, frame: f32) -> Result<PoseAnswer, String> {
        let model = s.model.as_deref();
        match (s.doc, s.base, s.clip) {
            (Some(doc), Some(base), _) => self.anim_doc_pose_over(doc, frame, base, model),
            (Some(doc), None, _) => self.anim_doc_pose(doc, frame, None, model),
            (None, _, Clip::Retail(index)) => self.anim_pose(s.tag, index, frame, None, model),
            (None, _, Clip::Draft(_)) => return Err("The clip is gone".to_owned()),
        }
        .map_err(|e| e.to_string())
    }

    fn clip_stood(&mut self, s: &Showing, frame: usize) -> Result<Stood, String> {
        let doc = s.doc()?;
        let rest = self.anim_rest(doc, s.model.as_deref()).map_err(|e| e.to_string())?;
        let rest = rest.ok_or("No model of this level plays these clips, so there is no body to work from")?.1;
        let pose = self.clip_pose(s, frame as f32)?;
        let nodes = self.anim_doc(doc).map_err(|e| e.to_string())?.nodes().to_vec();
        let local = pose.nodes.iter().map(|n| (n.rotation, n.translation)).collect();
        Ok(Stood { nodes, rest, local, base: pose.base_nodes })
    }

    /// How far a clip of the graph moves him, a frame at a time.
    pub(crate) fn clip_steps(&mut self, s: &Showing) -> Result<Arc<Vec<Step>>, String> {
        let Some(index) = s.retail() else { return Ok(Arc::default()) };
        if let Some((at, steps)) = &self.anim.bench.steps
            && *at == index
        {
            return steps.clone();
        }
        let steps = self.anim_movement(s.tag, index).map(Arc::new).map_err(|e| e.to_string());
        if steps.as_ref().is_err_and(|why| is_reading(why)) {
            return steps;
        }
        self.anim.bench.steps = Some((index, steps.clone()));
        steps
    }

    /// The step of Undo that the edit `by` makes: one for as long as it goes
    /// on, until [`Self::clip_let_go`].
    pub(crate) fn clip_gesture(&mut self, s: &Showing, by: &str) -> Result<Gesture, String> {
        if let Some(step) = self.anim.bench.goes_on(by) {
            return Ok(step);
        }
        let step = self.anim_doc_mut(s.doc()?).map_err(|e| e.to_string())?.begin_gesture();
        self.anim.bench.drag = Some((by.to_owned(), step));
        Ok(step)
    }

    /// The edit under way is done.
    pub(crate) fn clip_let_go(&mut self) {
        self.anim.bench.drag = None;
    }

    /// Whether the edit `by` is under way.
    pub(crate) fn clip_goes_on(&self, by: &str) -> bool {
        self.anim.bench.goes_on(by).is_some()
    }

    /// Give bones values at the playhead: a key there, or, with Key as I go
    /// off, the whole of the clip changed by as much. `both` does the same
    /// on the other side.
    pub(crate) fn clip_put(&mut self, s: &Showing, by: &str, values: &[KeyValue], both: bool) -> Result<(), String> {
        let id = s.doc()?;
        let step = self.clip_gesture(s, by)?;
        let frame = self.anim.bench.frame().min(s.frames.saturating_sub(1));
        self.anim.bench.head.scrub(frame as f32, s.frames);
        self.clip_write(id, frame, values, step)?;
        if both {
            let from: Vec<usize> = values.iter().map(|v| v.0).collect();
            let kinds: Vec<Kind> = values.iter().map(|v| v.1).collect();
            let mut other = self.clip_stood(s, frame)?.across(&from);
            other.retain(|(_, kind, _)| kinds.contains(kind));
            self.clip_write(id, frame, &other, step)?;
        }
        Ok(())
    }

    fn clip_write(&mut self, id: u64, frame: usize, values: &[KeyValue], step: Gesture) -> Result<(), String> {
        let here = self.anim.bench.hands.key_as_i_go;
        let doc = self.anim_doc_mut(id).map_err(|e| e.to_string())?;
        let since = doc.step_serial();
        for &(node, kind, value) in values {
            match doc.value_at(node, kind, frame as f32).filter(|_| !here) {
                Some(was) => {
                    let keys = grab::shifted(kind, doc.keys(node, kind), was, value);
                    doc.replace_keys(node, kind, keys, Some(step))?;
                }
                None => {
                    doc.set_key_during_gesture(node, kind, if here { frame } else { 0 }, value, None, Some(step))?;
                }
            }
        }
        if let Some((node, kind, _)) = values.first() {
            let words = format!("{} {}", verb(*kind), node_label(doc.nodes(), *node));
            doc.name_step(since, words);
        }
        Ok(())
    }

    /// Bring the hand or foot `end` to `to`, its limb following.
    pub(crate) fn clip_reach(&mut self, s: &Showing, by: &str, end: usize, to: [f32; 3], both: bool) -> Result<(), String> {
        let frame = self.anim.bench.frame().min(s.frames.saturating_sub(1));
        let values = self.clip_stood(s, frame)?.reach(end, to)?;
        self.clip_put(s, by, &values, both)
    }

    /// The keys an act is about: those picked, or those of the bones picked
    /// at the playhead, or, with `all`, every one there.
    fn clip_targets(&self, doc: &AnimDoc, all: bool) -> Vec<KeyAt> {
        let bench = &self.anim.bench;
        let there = |(n, k, f): &KeyAt| doc.key(*n, *k, *f).is_some();
        let picked: Vec<KeyAt> = bench.keys.iter().copied().filter(there).collect();
        if !picked.is_empty() {
            return picked;
        }
        let frame = bench.frame();
        let on = |n: usize| if bench.bones.is_empty() { all } else { bench.bones.contains(&n) };
        doc.channels().filter(|(n, ..)| on(*n)).filter(|(.., keys)| keys.iter().any(|k| k.frame == frame)).map(|(n, k, _)| (n, k, frame)).collect()
    }

    /// The graph with its unsaved edits.
    pub(crate) fn clip_graph_read(&self) -> Option<Arc<Graph>> {
        self.anim.bench.graph.as_ref()?.as_ref().ok().cloned()
    }

    fn sound_ticks(&mut self, path: &str) -> f32 {
        self.cinematic_heard(path).map_or(0.0, |h| h.ticks as f32)
    }

    /// The name and the length in frames of the sound or effect `id`.
    fn clip_starts(&mut self, id: u32, sound: bool) {
        if self.anim.bench.starts.contains_key(&id) {
            return;
        }
        let Some(path) = self.shown_tags().tag(TagId(id)).map(|t| t.name.clone()) else { return };
        let long = if sound { self.sound_ticks(&path) } else { 0.0 };
        let name = path.rsplit('\\').next().unwrap_or(&path).to_owned();
        self.anim.bench.starts.insert(id, (name, long));
    }

    /// The tracks of the clip shown, the bones of `open` with their curves.
    pub(crate) fn clip_rows(&mut self, s: &Showing, open: &BTreeSet<usize>, held: Option<&Held>) -> Vec<Row> {
        let steps = self.clip_steps(s);
        let graph = self.clip_graph_read();
        let clip = graph.as_deref().and_then(|g| g.clips.get(s.retail()?));
        let tag_of = |what: &What| {
            let graph = graph.as_deref()?;
            let (list, at) = match what {
                What::Frame(_) => return None,
                What::Sound { sound, .. } => (&graph.sounds, *sound),
                What::Effect(at) => (&graph.effects, *at),
            };
            list.get(usize::try_from(at).ok()?).copied()
        };
        for e in clip.into_iter().flat_map(|c| &c.events) {
            if let Some(id) = tag_of(&e.what) {
                self.clip_starts(id, matches!(e.what, What::Sound { .. }));
            }
        }
        let bench = &self.anim.bench;
        let named = |what: &What| tag_of(what).and_then(|id| bench.starts.get(&id).cloned()).unwrap_or_else(|| (sheet::plain(what), 0.0));
        sheet::rows(&sheet::Ask {
            doc: s.doc.and_then(|d| self.anim_doc(d).ok()),
            clip,
            named: &named,
            steps: steps.as_ref().map(|s| s.as_slice()).map_err(String::as_str),
            open,
            curves: bench.curves,
            only: bench.only,
            bones: &bench.bones,
            held,
        })
    }

    /// The keys of a clip that `dots` stand for.
    pub(crate) fn clip_keys_of(&self, doc: u64, dots: impl IntoIterator<Item = Dot>) -> BTreeSet<KeyAt> {
        let Ok(doc) = self.anim_doc(doc) else { return BTreeSet::new() };
        let mut out = BTreeSet::new();
        for dot in dots {
            match dot {
                Dot::Bone { node, frame } => out.extend(Kind::ALL.into_iter().filter(|k| doc.key(node, *k, frame).is_some()).map(|k| (node, k, frame))),
                Dot::Axis { node, kind, frame, .. } => out.extend(doc.key(node, kind, frame).map(|_| (node, kind, frame))),
            }
        }
        out
    }

    /// Put the keys in hand at their new frames and heights. All of a drag
    /// is one step of Undo.
    pub(crate) fn clip_keys_moved(&mut self, s: &Showing, held: &mut Held, to: &[(Dot, usize, Option<f32>)], done: bool) -> Result<(), String> {
        let id = s.doc()?;
        let step = self.clip_gesture(s, "keys")?;
        let doc = self.anim_doc_mut(id).map_err(|e| e.to_string())?;
        let since = doc.step_serial();
        for (node, kind, keys) in held.moved(to, s.frames.saturating_sub(1)) {
            doc.replace_keys(node, kind, keys, Some(step))?;
        }
        doc.name_step(since, "Move keys");
        if done {
            self.clip_let_go();
        }
        Ok(())
    }

    /// Put moments, sounds and effects at other frames, one step of Undo.
    pub(crate) fn clip_moments_moved(&mut self, s: &Showing, to: &[(EventList, usize, usize)]) -> Result<String, String> {
        let clip = self.clip_pick_of(s)?;
        let last = s.frames.saturating_sub(1);
        let edits: Vec<Edit> = to
            .iter()
            .map(|&(list, index, frame)| Ok(Edit::MoveEvent { clip: clip.clone(), list, index, frame: frame_of(frame.min(last))? }))
            .collect::<Result<_, String>>()?;
        self.edit_anim_graph(s.tag, &edits).map(|done| done.join(". "))
    }

    /// Do something to the clip shown: what was done, in words.
    pub(crate) fn clip_act(&mut self, act: &Act) -> Result<String, String> {
        let done = self.clip_do(act);
        self.anim.bench.said = Some(done.clone());
        done
    }

    fn clip_do(&mut self, act: &Act) -> Result<String, String> {
        let tag = self.anim.bench.tag.ok_or("No animation graph is in front")?;
        // What makes a clip needs none.
        match act {
            Act::New { name, frames } => {
                let made = self.anim_new(tag, name, *frames).map_err(|e| e.to_string())?;
                return self.clip_made(made);
            }
            Act::From { doc } => {
                let named = self.anim_doc(*doc).map_err(|e| e.to_string())?.name().to_owned();
                // Several bodies may share a graph: the one being looked at.
                let model = self.clip_info().and_then(|i| Some(i.users.get(self.anim.bench.model)?.name.clone()));
                let same = self.anim_doc_tag(*doc).is_ok_and(|from| from == tag);
                let from_model = model.as_deref().filter(|_| same);
                let options = super::RetargetOptions { from_model, ..self::options(Some(&named), model.as_deref()) };
                let made = self.anim_retarget(*doc, tag, options).map_err(|e| e.to_string())?;
                return self.clip_made(made.doc.ok_or("Nothing came of it")?);
            }
            Act::Bring { file } => {
                if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("jma")) {
                    let doc = self.anim_import_jma(tag, file)?;
                    return self.clip_made(doc);
                }
                let clip = anim_edit::read_gltf(file, 0)?;
                let model = self.clip_info().and_then(|i| Some(i.users.get(self.anim.bench.model)?.name.clone()));
                let made = self.anim_import(&clip, tag, self::options(None, model.as_deref())).map_err(|e| e.to_string())?;
                return self.clip_made(made.doc.ok_or("Nothing came of it")?);
            }
            _ => {}
        }
        let s = self.clip_showing().ok_or("There is no clip to work on")?;
        if let Act::Duplicate { clip, name } = act {
            let index = clip.or(s.retail());
            let from = match index {
                Some(i) => self.anim_open(tag, i).map_err(|e| e.to_string())?,
                None => s.doc()?,
            };
            let name = match name {
                Some(name) => name.clone(),
                None => format!("{} copy", self.anim_doc(from).map_err(|e| e.to_string())?.name()),
            };
            let made = self.anim_duplicate_doc(from, &name).map_err(|e| e.to_string())?;
            return self.clip_made(made);
        }
        self.clip_edit(&s, act)
    }

    fn clip_made(&mut self, doc: u64) -> Result<String, String> {
        self.clip_put_in_front(Clip::Draft(doc));
        Ok(format!("{} is a new clip", self.anim_doc(doc).map_err(|e| e.to_string())?.name()))
    }

    fn clip_edit(&mut self, s: &Showing, act: &Act) -> Result<String, String> {
        let frame = self.anim.bench.frame().min(s.frames.saturating_sub(1));
        match act {
            Act::Moment { starts, frame: at } => return self.clip_moment(s, starts, at.unwrap_or(frame)),
            Act::MoveMoment { list, index, frame } => {
                let edit = Edit::MoveEvent { clip: self.clip_pick_of(s)?, list: *list, index: *index, frame: frame_of(*frame)? };
                return self.edit_anim_graph(s.tag, &[edit]).map(|done| done.join(". "));
            }
            Act::RemoveMoment { list, index } => {
                let edit = Edit::RemoveEvent { clip: self.clip_pick_of(s)?, list: *list, index: *index };
                return self.edit_anim_graph(s.tag, &[edit]).map(|done| done.join(". "));
            }
            Act::Repeats { from } => {
                let edit = Edit::LoopFrom { clip: self.clip_pick_of(s)?, frame: frame_of(*from)? };
                return self.edit_anim_graph(s.tag, &[edit]).map(|done| done.join(". "));
            }
            _ => {}
        }
        let id = s.doc()?;
        let bones = self.anim.bench.bones.clone();
        match act {
            Act::Key {} => {
                let rest = if s.overlay() { None } else { self.anim_rest(id, s.model.as_deref()).map_err(|e| e.to_string())?.map(|r| r.1) };
                let doc = self.anim_doc(id).map_err(|e| e.to_string())?;
                let on: Vec<usize> = if bones.is_empty() { (0..doc.nodes().len()).collect() } else { bones.iter().copied().collect() };
                let value = |n: usize, k: Kind| channel_value(doc, n, k, frame as f32, s.overlay(), rest.as_deref()).0;
                let values: Vec<KeyValue> = on.iter().flat_map(|&n| channels(doc, n).into_iter().map(move |k| (n, k))).map(|(n, k)| (n, k, value(n, k))).collect();
                let what = if bones.is_empty() { "the whole body".to_owned() } else { named(doc, &bones) };
                self.anim.bench.begun.insert(id);
                self.clip_named(id, format!("Key {what}"), |doc| key_values(doc, frame, &values).map(|_| ()))?;
                Ok(format!("Keyed {what} at frame {frame}"))
            }
            Act::Put { bone, tool, to } => {
                let kind = tool.kind().ok_or("Say turn, move or size")?;
                let node = bone.find(self.anim_doc(id).map_err(|e| e.to_string())?.nodes())?;
                if to.len() != grab::axes(kind) || to.iter().any(|v| !v.is_finite()) {
                    return Err(format!("A {} is {} numbers", verb(kind).to_lowercase(), grab::axes(kind)));
                }
                let shown: [f32; 3] = std::array::from_fn(|i| to.get(i).copied().unwrap_or(0.0));
                let both = self.anim.bench.hands.mirror;
                let done = self.clip_put(s, "put", &[(node, kind, grab::stored(kind, shown))], both);
                self.clip_let_go();
                done.map(|()| format!("{} at frame {frame}", verb(kind)))
            }
            Act::Reach { bone, to } => {
                let end = bone.find(self.anim_doc(id).map_err(|e| e.to_string())?.nodes())?;
                let both = self.anim.bench.hands.mirror;
                let done = self.clip_reach(s, "reach", end, *to, both);
                self.clip_let_go();
                done.map(|()| format!("Its limb follows at frame {frame}"))
            }
            Act::Unkey {} => {
                let targets = self.clip_targets(self.anim_doc(id).map_err(|e| e.to_string())?, false);
                if targets.is_empty() {
                    return Err("Pick keys first, or a bone with one here".to_owned());
                }
                let gone: BTreeSet<KeyAt> = targets.into_iter().collect();
                self.anim.bench.keys.clear();
                self.clip_tracks(id, "Take away keys", |n, k, keys| {
                    let left: Vec<Key> = keys.iter().filter(|key| !gone.contains(&(n, k, key.frame))).copied().collect();
                    (left.len() != keys.len()).then_some(left)
                })
                .map(|n| frame::plural(n, "key gone", "keys gone"))
            }
            Act::Clear {} | Act::Thin {} => {
                if bones.is_empty() {
                    return Err("Pick a bone first".to_owned());
                }
                self.anim.bench.keys.clear();
                let clear = matches!(act, Act::Clear {});
                let words = if clear { "Clear" } else { "Every other key of" };
                let label = format!("{words} {}", named(self.anim_doc(id).map_err(|e| e.to_string())?, &bones));
                self.clip_tracks(id, &label, |n, _, keys| {
                    let left = if clear { Vec::new() } else { thinned(keys) };
                    (bones.contains(&n) && left.len() != keys.len()).then_some(left)
                })
                .map(|n| frame::plural(n, "key gone", "keys gone"))
            }
            Act::Mirror {} if bones.is_empty() => {
                if self.anim_doc(id).map_err(|e| e.to_string())?.channels().next().is_none() {
                    return Err("Nothing is keyed yet. Pick a bone, or key the body first".to_owned());
                }
                let done = self.anim_edit_clip(id, &[ClipEdit::Mirror {}], s.model.as_deref()).map_err(|e| e.to_string())?;
                Ok(done.words.join(". "))
            }
            Act::Mirror {} => {
                let from: Vec<usize> = bones.iter().copied().collect();
                let values = self.clip_stood(s, frame)?.across(&from);
                if values.is_empty() {
                    return Err("It has no bone on the other side".to_owned());
                }
                let doc = self.anim_doc(id).map_err(|e| e.to_string())?;
                let wanted: Vec<KeyValue> = values.into_iter().filter(|(n, k, _)| channels(doc, *n).contains(k)).collect();
                let label = format!("Mirror {}", named(doc, &bones));
                self.clip_named(id, label, |doc| key_values(doc, frame, &wanted).map(|_| ()))?;
                Ok("The other side is the same here".to_owned())
            }
            Act::Copy {} => self.clip_keys_copy(s, id),
            Act::Paste { across } => self.clip_keys_paste(id, frame, *across),
            Act::Between { shape } => {
                let targets = self.clip_targets(self.anim_doc(id).map_err(|e| e.to_string())?, false);
                if targets.is_empty() {
                    return Err("Pick keys first, or a bone with one here".to_owned());
                }
                self.clip_tracks(id, "Between keys", |n, k, keys| {
                    let on = |key: &Key| targets.contains(&(n, k, key.frame));
                    keys.iter().any(on).then(|| keys.iter().map(|key| if on(key) { Key { interp: *shape, ..*key } } else { *key }).collect())
                })?;
                Ok(format!("{} to the next key", shape.name()))
            }
            Act::Shift { by } => {
                let doc = self.anim_doc(id).map_err(|e| e.to_string())?;
                let targets = self.clip_targets(doc, false);
                if targets.is_empty() {
                    return Err("Pick keys first, or a bone with one here".to_owned());
                }
                let to = |f: usize| (f as i64 + i64::from(*by)).max(0) as usize;
                let dots: Vec<(Dot, usize, Option<f32>)> = targets.iter().map(|&(node, kind, frame)| (Dot::Axis { node, kind, axis: 0, frame }, to(frame), None)).collect();
                let mut held = Held::new(id, doc, &dots.iter().map(|d| d.0).collect::<Vec<_>>());
                self.clip_keys_moved(s, &mut held, &dots, true)?;
                self.anim.bench.keys = targets.into_iter().map(|at| (at.0, at.1, held.now(at))).collect();
                Ok(frame::plural(dots.len(), "key moved", "keys moved"))
            }
            Act::Length { frames } => self.clip_length(s, id, *frames),
            Act::Edit { edit } => self.clip_change(s, id, edit.clone()),
            Act::Fewer {} => {
                let doc = self.anim_doc(id).map_err(|e| e.to_string())?;
                if !doc.layers().is_empty() {
                    return Err("Its layers have to go into its keys first (anim.clip.layers, flatten)".to_owned());
                }
                let few = anim_keys::reduce(&doc.bake(), FEWER);
                let gone = self.clip_tracks(id, "Keep fewer keys", |n, k, keys| {
                    let channel = few.channels.iter().find(|c| c.node == n && c.kind == k)?;
                    let left: Vec<Key> = channel.keys.iter().map(|key| Key { frame: key.frame, value: key.value, interp: Interp::Linear, tangent: [0.0; 4] }).collect();
                    (left.len() < keys.len()).then_some(left)
                })?;
                Ok(if gone == 0 { "It has as few keys as it looks the same with".to_owned() } else { frame::plural(gone, "key gone", "keys gone") })
            }
            Act::Name { name } => {
                if s.retail().is_some() {
                    return Err("A clip of the game keeps its name. Make a copy to give it another".to_owned());
                }
                self.anim_rename(id, name)?;
                Ok(format!("Named {name}"))
            }
            Act::Playback { kind } => {
                self.clip_change_kind(id, super::document::kept::kind_name(*kind))?;
                Ok("Changed how the clip plays".to_owned())
            }
            Act::Plays { doing, holding, weapon, when } => {
                if s.retail().is_some() {
                    return Err("A clip of the game plays where its graph says. Make a copy to play it elsewhere".to_owned());
                }
                let mut place = self.clip_placement(id);
                for (field, said) in [(&mut place.mode, doing), (&mut place.class, holding), (&mut place.weapon_type, weapon), (&mut place.action, when)] {
                    if let Some(said) = said {
                        said.trim().clone_into(field);
                    }
                }
                self.clip_change_placement(id, place)?;
                Ok("Changed when the clip plays".to_owned())
            }
            _ => Err("That makes a clip, or is of the graph".to_owned()),
        }
    }

    /// The clip as the graph's edits name it.
    fn clip_pick_of(&self, s: &Showing) -> Result<Pick, String> {
        let index = s.retail().ok_or("A new clip gets its moments once it is saved and built into the graph")?;
        Ok(Pick::Index(frame_of(index)?))
    }

    fn clip_moment(&mut self, s: &Showing, starts: &Starts, frame: usize) -> Result<String, String> {
        self.clip_pick_of(s)?;
        let index = s.retail().unwrap_or_default();
        self.anim_cue(s.tag, index, frame_of(frame)?, starts)
    }

    /// One edit of the document, one step of Undo, by its name.
    fn clip_named(&mut self, id: u64, label: impl Into<String>, edit: impl FnOnce(&mut AnimDoc) -> Result<(), String>) -> Result<(), String> {
        let doc = self.anim_doc_mut(id).map_err(|e| e.to_string())?;
        let since = doc.step_serial();
        edit(doc)?;
        doc.name_step(since, label);
        Ok(())
    }

    /// Give every track what `edit` makes of its keys, one step of Undo: how
    /// many keys fewer there are.
    fn clip_tracks(&mut self, id: u64, label: &str, edit: impl Fn(usize, Kind, &[Key]) -> Option<Vec<Key>>) -> Result<usize, String> {
        let doc = self.anim_doc(id).map_err(|e| e.to_string())?;
        let count = |doc: &AnimDoc| doc.channels().map(|(.., keys)| keys.len()).sum::<usize>();
        let was = count(doc);
        let next: Vec<(usize, Kind, Vec<Key>)> = doc.channels().filter_map(|(n, k, keys)| Some((n, k, edit(n, k, keys)?))).collect();
        self.clip_named(id, label, |doc| {
            let step = doc.begin_gesture();
            next.into_iter().try_for_each(|(n, k, keys)| doc.replace_keys(n, k, keys, Some(step)).map(|_| ()))
        })?;
        Ok(was.saturating_sub(count(self.anim_doc(id).map_err(|e| e.to_string())?)))
    }

    fn clip_keys_copy(&mut self, s: &Showing, id: u64) -> Result<String, String> {
        let doc = self.anim_doc(id).map_err(|e| e.to_string())?;
        let targets = self.clip_targets(doc, true);
        let first = targets.iter().map(|t| t.2).min().ok_or("There is no key here to copy")?;
        let mut copied: Vec<Copied> = targets.iter().filter_map(|&(node, kind, f)| Some(Copied { node, kind, after: f - first, key: doc.key(node, kind, f)?, across: None })).collect();
        // The other side of each, while there is a body to see it on.
        let frames: BTreeSet<usize> = targets.iter().map(|t| t.2).collect();
        for frame in frames {
            let nodes: Vec<usize> = targets.iter().filter(|t| t.2 == frame).map(|t| t.0).collect();
            let Ok(stood) = self.clip_stood(s, frame) else { break };
            let other = stood.across(&nodes);
            for c in copied.iter_mut().filter(|c| c.after == frame - first) {
                let to = mirror::opposite(&stood.nodes, c.node);
                c.across = to.and_then(|to| other.iter().find(|(n, k, _)| *n == to && *k == c.kind)).map(|(n, _, v)| (*n, *v));
            }
        }
        let words = frame::plural(copied.len(), "key copied", "keys copied");
        self.anim.bench.copied = copied;
        Ok(words)
    }

    fn clip_keys_paste(&mut self, id: u64, frame: usize, across: bool) -> Result<String, String> {
        let copied = self.anim.bench.copied.clone();
        if copied.is_empty() {
            return Err("Copy some keys first".to_owned());
        }
        let doc = self.anim_doc(id).map_err(|e| e.to_string())?;
        let (last, nodes) = (doc.frames().saturating_sub(1), doc.nodes().len());
        let mut tracks: HashMap<(usize, Kind), Vec<Key>> = HashMap::new();
        let mut put = BTreeSet::new();
        for c in &copied {
            let (node, value) = match (across, c.across) {
                (false, _) => (c.node, c.key.value),
                (true, Some(other)) => other,
                (true, None) => continue,
            };
            let at = frame + c.after;
            if at > last || node >= nodes {
                continue;
            }
            // A slope is of the side it was made on.
            let tangent = if across { [0.0; 4] } else { c.key.tangent };
            let keys = tracks.entry((node, c.kind)).or_insert_with(|| doc.keys(node, c.kind).to_vec());
            keys.retain(|k| k.frame != at);
            keys.push(Key { frame: at, value, tangent, ..c.key });
            put.insert((node, c.kind, at));
        }
        if put.is_empty() {
            return Err(if across { "None of them has a bone on the other side" } else { "They would all be past the end of the clip" }.to_owned());
        }
        self.clip_named(id, "Paste keys", |doc| {
            let step = doc.begin_gesture();
            tracks.into_iter().try_for_each(|((n, k), mut keys)| {
                keys.sort_unstable_by_key(|k| k.frame);
                doc.replace_keys(n, k, keys, Some(step)).map(|_| ())
            })
        })?;
        let words = frame::plural(put.len(), "key put here", "keys put here");
        self.anim.bench.keys = put;
        Ok(words)
    }

    /// Make the clip longer, holding its last pose, or shorter, from its end.
    fn clip_length(&mut self, s: &Showing, id: u64, frames: usize) -> Result<String, String> {
        if !(1..=LONGEST).contains(&frames) {
            return Err(format!("A clip is 1 to {LONGEST} frames"));
        }
        let last = s.frames.saturating_sub(1);
        let edit = match frames.cmp(&s.frames) {
            std::cmp::Ordering::Equal => return Ok(format!("{frames} frames")),
            std::cmp::Ordering::Greater => ClipEdit::Insert { at: last, frames: frames - s.frames },
            std::cmp::Ordering::Less => ClipEdit::Cut { from: frames, to: last },
        };
        self.clip_change(s, id, edit)
    }

    /// An edit of the clip as a whole, and of its moments, which move with
    /// the frames they are at.
    fn clip_change(&mut self, s: &Showing, id: u64, edit: ClipEdit) -> Result<String, String> {
        let done = self.anim_edit_clip(id, &[edit], s.model.as_deref()).map_err(|e| e.to_string())?;
        let after = self.anim_clip_followers(id, &done).map_err(|e| e.to_string())?;
        if !after.edits.is_empty() {
            self.edit_anim_graph(s.tag, &after.edits)?;
        }
        self.anim.bench.keys.clear();
        self.anim.bench.range = None;
        let mut words = done.words;
        words.extend(after.notes);
        Ok(words.join(". "))
    }
}

/// The longest clip: ten minutes.
pub(crate) const LONGEST: usize = 18_000;

/// What Keep fewer keys may be off by: half a degree, and what is not seen
/// from a few steps away.
const FEWER: Tolerance = Tolerance { rotation: 0.5 * std::f32::consts::PI / 180.0, translation: 0.003, scale: 0.005 };

fn options<'a>(name: Option<&'a str>, model: Option<&'a str>) -> super::RetargetOptions<'a> {
    super::RetargetOptions { name, to_model: model, ..Default::default() }
}

/// Seconds of a frame, on the timeline.
pub(crate) fn secs(frame: usize) -> f32 {
    frame as f32 / HZ
}

/// How the root travels a frame, on average: what the feet are checked
/// against.
pub(crate) fn travel(steps: &[Step]) -> [f32; 3] {
    let path = anim_move::path(steps);
    match path.last() {
        Some([x, y, z, _]) if path.len() > 1 => [*x, *y, *z].map(|v| v / (path.len() - 1) as f32),
        _ => [0.0; 3],
    }
}

#[cfg(test)]
#[path = "bench_tests.rs"]
mod tests;
