//! A clip made on another skeleton, matched to the character on the Rig
//! screen (docs/apps/studio/design/rig.md, "Match"). `anim_edit` finds which
//! bone is which and carries the clip across; what is picked by hand is kept
//! by the names of the bones, for the next file that has them. The clip it
//! makes is a draft of the character's graph, saved as the pose's are.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anim_edit::{Carried, Fit, GltfClip, Match, Matched, NodeMapping, Skeleton, Why, carry, gltf_clips, is_finger, match_bones, moving, neighbour, read_gltf};
use map::TagId;

use crate::app::App;
use crate::app::anim::{AnimError, DraftPlacement, FacePose, Transport, node_label};
use crate::app::assets::CopyRefusal;
use crate::app::pose::{PoseStudio, RigBench};
use crate::app::pose_clip::{MAX_FRAMES, PoseClips, SavedClip, action_for};
use crate::fields::view_as::WORLD_UNIT_METRES;

/// Where the bones picked by hand are kept, under the data root.
pub const MATCHES_FILE: &str = "studio/rig-matches.json";
/// The files offered to go back to.
const FILES: usize = 8;

/// For each graph, the bones picked by hand: another skeleton's, by name, and
/// the graph's it is, or none.
type Kept = BTreeMap<String, BTreeMap<String, Option<String>>>;

/// A file of clips, and the one of them that is matched.
#[derive(Debug)]
pub struct Opened {
    pub path: PathBuf,
    /// Its clips, by name.
    pub clips: Vec<String>,
    pub clip: usize,
    pub from: GltfClip,
    /// Its bones, by name. No two are the same.
    pub labels: Vec<String>,
    /// The bones the clip moves: those that are matched.
    pub asked: Vec<usize>,
}

impl Opened {
    fn read(path: &Path, clips: Vec<String>, clip: usize) -> Result<Self, String> {
        let from = read_gltf(path, clip)?;
        let asked = moving(&from.clip);
        if asked.is_empty() {
            return Err(format!("{} moves no bone", clips[clip]));
        }
        Ok(Self { path: path.to_owned(), clips, clip, labels: labels(&from), asked, from })
    }

    /// `wave.glb`.
    pub fn file(&self) -> String {
        name_of(&self.path)
    }

    pub fn frames(&self) -> usize {
        self.from.clip.frames()
    }

    fn skeleton(&self) -> Skeleton<'_> {
        Skeleton { nodes: self.from.clip.nodes(), rest: &self.from.rest }
    }

    /// What the clip made of it is called until somebody says otherwise. The
    /// only clip of a file is often called by the program that wrote it.
    fn usual(&self) -> String {
        let stem = self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let own = if self.clips.len() == 1 { stem } else { self.clips[self.clip].clone() };
        action_for(&own)
    }
}

/// `wave.glb`, of a whole path.
pub fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// The bones' names. A bone with none is told by its place in this many, and
/// the second of a name by its number.
fn labels(from: &GltfClip) -> Vec<String> {
    let nodes = from.clip.nodes();
    let mut had: HashMap<String, usize> = HashMap::new();
    (0..nodes.len())
        .map(|n| {
            let name = nodes[n].name.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| format!("bone {n} of {}", nodes.len()));
            let times = had.entry(name.clone()).or_default();
            *times += 1;
            if *times == 1 { name } else { format!("{name} ({times})") }
        })
        .collect()
}

/// The match as it is by now, and the clip it makes.
#[derive(Debug)]
pub struct Worked {
    pub matched: Matched,
    /// What each bone with no match might follow.
    pub follow: BTreeMap<usize, usize>,
    pub made: Result<Carried, String>,
}

impl Worked {
    pub fn row(&self, source: usize) -> Option<&Match> {
        self.matched.rows.iter().find(|m| m.source == source)
    }

    /// How many bones have a match.
    pub fn found(&self) -> usize {
        self.matched.rows.iter().filter(|m| m.target.is_some()).count()
    }

    /// The bones nothing was found or said for.
    pub fn left(&self) -> impl Iterator<Item = usize> + '_ {
        self.matched.rows.iter().filter(|m| m.why.is_none()).map(|m| m.source)
    }
}

/// Why a row is as it is, in words.
pub fn because(row: &Match, label: &str) -> &'static str {
    match row.why {
        Some(Why::Name) => "Same name",
        Some(Why::Place) => "Same place",
        Some(Why::Choice) => "Your choice",
        None if is_finger(label) => "No such finger",
        None => "No such bone",
    }
}

/// What a match was made of: the pose's document and its character, which
/// draft of his bones, how many he has, and how often anything was changed.
type Of = (u64, TagId, u64, usize, u64);

/// The Match bench's state.
#[derive(Default)]
pub struct Matching {
    /// The files opened, the last first.
    pub files: Vec<PathBuf>,
    open: Option<Arc<Opened>>,
    pub play: Transport,
    /// The other skeleton's bone picked.
    pub picked: Option<usize>,
    fit: Fit,
    /// What the clip is called.
    pub name: String,
    changes: u64,
    worked: Option<(Of, Result<Arc<Worked>, String>)>,
    kept: Option<Result<Kept, String>>,
    /// The drafts it made ([`App::clip_keep`]).
    made: PoseClips,
}

impl Matching {
    pub fn open(&self) -> Option<&Arc<Opened>> {
        self.open.as_ref()
    }

    pub fn fit(&self) -> Fit {
        self.fit
    }

    pub fn set_fit(&mut self, fit: Fit) {
        if fit != self.fit {
            self.fit = fit;
            self.changes += 1;
        }
    }

    /// Which picture of the clip is drawn.
    pub(crate) fn mark(&self) -> (u64, u32) {
        (self.changes, self.play.frame.to_bits())
    }

    pub fn frames(&self) -> usize {
        self.open.as_ref().map_or(0, |o| o.frames())
    }

    /// The clip that is open, with nothing made of it yet: another map is
    /// open.
    #[cfg(not(feature = "native"))]
    pub(crate) fn another_map(self) -> Self {
        Self { picked: None, worked: None, made: PoseClips::default(), ..self }
    }

    fn take(&mut self, opened: Opened) {
        self.name = opened.usual();
        self.play = Transport { looping: self.open.is_none() || self.play.looping, ..Transport::default() };
        self.picked = None;
        self.changes += 1;
        self.open = Some(Arc::new(opened));
    }
}

/// A clip's place in the graph, as its name says it: `posing:wave`, and what
/// he holds between the two.
fn placed(name: &str) -> DraftPlacement {
    let mut words: Vec<&str> = name.split(':').map(str::trim).collect();
    let action = action_for(words.pop().unwrap_or_default());
    let mut at = DraftPlacement { action, ..DraftPlacement::default() };
    for (field, word) in [&mut at.mode, &mut at.class, &mut at.weapon_type].into_iter().zip(words) {
        word.clone_into(field);
    }
    at
}

fn words(e: AnimError) -> String {
    e.to_string()
}

#[cfg_attr(test, heard_macro::heard(looks(match_worked, match_lit, match_picture)))]
impl App {
    /// Opens a file of clips to match, on its first.
    pub fn match_open(&mut self, path: &Path) -> Result<(), String> {
        let clips = gltf_clips(path)?;
        if clips.is_empty() {
            return Err(format!("{} has no clips", name_of(path)));
        }
        let opened = Opened::read(path, clips, 0)?;
        let m = &mut self.pose.matching;
        m.take(opened);
        m.files.retain(|p| p != path);
        m.files.insert(0, path.to_owned());
        m.files.truncate(FILES);
        self.pose.bench = RigBench::Match;
        Ok(())
    }

    /// Goes on with another clip of the file.
    pub fn match_clip(&mut self, clip: usize) -> Result<(), String> {
        let open = self.match_opened()?;
        if clip >= open.clips.len() {
            return Err(format!("{} has {} clips, no {clip}", open.file(), open.clips.len()));
        }
        if clip != open.clip {
            let opened = Opened::read(&open.path, open.clips.clone(), clip)?;
            self.pose.matching.take(opened);
        }
        Ok(())
    }

    fn match_opened(&self) -> Result<Arc<Opened>, String> {
        self.pose.matching.open.clone().ok_or_else(|| "no clip is open to match".to_owned())
    }

    /// What the character's graph is called where the choices are kept.
    fn match_graph(&self) -> Result<String, String> {
        let graph = self.pose_character().map_err(words)?.graph;
        Ok(self.shown_tags().tag(graph).map_or_else(|| format!("{:#010x}", graph.0), |t| t.name.clone()))
    }

    fn matches_kept(&mut self) -> Result<&Kept, String> {
        if self.pose.matching.kept.is_none() {
            let path = self.data_root().join(MATCHES_FILE);
            let at = |e: String| format!("{}: {e}", path.display());
            let read = match hostfs::read(&path) {
                Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| at(e.to_string())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Kept::new()),
                Err(e) => Err(at(e.to_string())),
            };
            self.pose.matching.kept = Some(read);
        }
        self.pose.matching.kept.as_ref().expect("read").as_ref().map_err(Clone::clone)
    }

    fn matches_write(&mut self, kept: Kept) -> Result<(), String> {
        let path = self.data_root().join(MATCHES_FILE);
        let at = |e: std::io::Error| format!("{}: {e}", path.display());
        if let Some(dir) = path.parent() {
            hostfs::create_dir_all(dir).map_err(at)?;
        }
        let text = serde_json::to_vec_pretty(&kept).map_err(|e| e.to_string())?;
        hostfs::write(&path, text).map_err(at)?;
        self.pose.matching.kept = Some(Ok(kept));
        self.pose.matching.changes += 1;
        Ok(())
    }

    /// Says which of his bones `source` is: `Some(None)` leaves it out, and
    /// `None` takes back what was said. A bone that was said to be another's
    /// is that one's no more.
    pub fn match_choose(&mut self, source: usize, to: Option<Option<usize>>) -> Result<(), String> {
        let open = self.match_opened()?;
        if !open.asked.contains(&source) {
            return Err(format!("the clip moves no bone {source}"));
        }
        let nodes = self.pose_nodes().map_err(words)?;
        if let Some(Some(t)) = to
            && t >= nodes.len()
        {
            return Err(format!("he has {} bones, no {t}", nodes.len()));
        }
        let to = to.map(|to| to.map(|t| node_label(nodes, t)));
        let graph = self.match_graph()?;
        let mut kept = self.matches_kept()?.clone();
        let of = kept.entry(graph).or_default();
        match to {
            Some(to) => {
                if to.is_some() {
                    of.retain(|label, was| *was != to || !open.labels.contains(label));
                }
                of.insert(open.labels[source].clone(), to);
            }
            None => {
                of.remove(&open.labels[source]);
            }
        }
        self.matches_write(kept)
    }

    /// Finds every bone again by name and place, whatever was picked.
    pub fn match_again(&mut self) -> Result<(), String> {
        let open = self.match_opened()?;
        let graph = self.match_graph()?;
        let mut kept = self.matches_kept()?.clone();
        if let Some(of) = kept.get_mut(&graph) {
            of.retain(|label, _| !open.labels.contains(label));
        }
        self.matches_write(kept)
    }

    /// The match as it is by now.
    pub fn match_worked(&mut self) -> Result<Arc<Worked>, String> {
        let open = self.match_opened()?;
        let c = self.pose_character().map_err(words)?;
        let (doc, object, graph) = (c.doc, c.object, c.graph);
        let bones = self.anim_doc(doc).map_err(words)?.nodes().len();
        let of = (doc, object, self.bones_mark(graph), bones, self.pose.matching.changes);
        if let Some((was, worked)) = &self.pose.matching.worked
            && *was == of
        {
            return worked.clone();
        }
        let worked = self.match_work(&open).map(Arc::new);
        self.pose.matching.worked = Some((of, worked.clone()));
        worked
    }

    fn match_work(&mut self, open: &Opened) -> Result<Worked, String> {
        let graph = self.match_graph()?;
        let said = self.matches_kept()?.get(&graph).cloned().unwrap_or_default();
        let c = self.pose_character().map_err(words)?;
        let doc = self.anim_doc(c.doc).map_err(words)?;
        let (from, to) = (open.skeleton(), Skeleton { nodes: doc.nodes(), rest: &c.rest });
        let mut chosen: Vec<NodeMapping> = Vec::new();
        for &source in &open.asked {
            let target = match said.get(&open.labels[source]) {
                None => continue,
                Some(None) => None,
                // A bone he has no more is found again.
                Some(Some(name)) => match (0..to.nodes.len()).find(|&n| node_label(to.nodes, n) == *name) {
                    Some(n) if chosen.iter().all(|c| c.target != Some(n)) => Some(n),
                    _ => continue,
                },
            };
            chosen.push(NodeMapping { source, target });
        }
        let matched = match_bones(from, to, &open.asked, &chosen)?;
        let unfound = matched.rows.iter().filter(|m| m.target.is_none());
        let follow = unfound.filter_map(|m| Some((m.source, neighbour(from, to, &matched, m.source)?))).collect();
        let made = carry(&open.from.clip, &open.from.rest, to, &matched, &self.pose.matching.fit, "matched".to_owned());
        Ok(Worked { matched, follow, made })
    }

    /// Our units in one of the file's, for a clip that keeps its own size:
    /// a glTF is in metres.
    pub fn match_own_size() -> f32 {
        1.0 / WORLD_UNIT_METRES
    }

    /// The bone of his that stands for `source`: the one it is, or the one
    /// that what it hangs from is.
    pub fn match_lit(&mut self, source: usize) -> Option<usize> {
        let worked = self.match_worked().ok()?;
        let open = self.pose.matching.open.as_ref()?;
        let nodes = open.from.clip.nodes();
        let mut at = Some(source);
        for _ in 0..nodes.len() {
            let n = at?;
            if let Some(t) = worked.row(n).and_then(|m| m.target) {
                return Some(t);
            }
            at = usize::try_from(nodes.get(n)?.parent).ok();
        }
        None
    }

    /// Picks a bone of the clip's, and the one of his that stands for it.
    pub fn match_pick(&mut self, source: usize) {
        self.pose.matching.picked = Some(source);
        self.pose.selected = self.match_lit(source);
    }

    /// The row goes to the bone picked in the picture or in the tree.
    /// Whether it went.
    pub fn match_follow(&mut self) -> bool {
        let (was, node) = (self.pose.matching.picked, self.pose.selected);
        let lit = was.and_then(|s| self.match_lit(s));
        if was.is_some() && lit == node {
            return false;
        }
        let row = node.and_then(|n| Some(self.match_worked().ok()?.matched.rows.iter().find(|m| m.target == Some(n))?.source));
        self.pose.matching.picked = row;
        row != was
    }

    /// He as the clip has him at the frame shown, or at rest with none.
    pub(crate) fn match_picture(&mut self) -> Result<FacePose, AnimError> {
        let c = self.pose_character()?;
        let (doc, object) = (c.doc, c.object);
        let frame = self.pose.matching.play.frame;
        let worked = self.match_worked().ok();
        match worked.as_ref().and_then(|w| w.made.as_ref().ok()) {
            Some(made) => {
                let pose = made.clip.sample(frame);
                self.anim_doc_drawn(doc, object, pose, frame)
            }
            None => self.anim_doc_at_rest(doc, object),
        }
    }

    /// Makes the clip in `package`, under the name it was given. The name
    /// may say where it goes in the graph: `posing:wave`.
    pub fn match_make(&mut self, package: &str) -> Result<SavedClip, CopyRefusal> {
        let name = self.pose.matching.name.trim().to_owned();
        let frames = self.pose.matching.frames();
        if frames > MAX_FRAMES {
            return Err(CopyRefusal::Refused(format!("the clip has {frames} frames: {MAX_FRAMES} is the most")));
        }
        let placement = Self::clip_place(&name, frames.max(1), &placed(&name))?;
        let worked = self.match_worked().map_err(CopyRefusal::Refused)?;
        let made = worked.made.as_ref().map_err(|why| CopyRefusal::Refused(why.clone()))?;
        let clip = made.clip.duplicate(name).map_err(CopyRefusal::Refused)?;
        let bones = clip.channels().map(|(node, ..)| node).collect::<std::collections::BTreeSet<_>>().len();
        let on = self.pose_character().map_err(|e| CopyRefusal::Refused(words(e)))?.doc;
        let (doc, saved) = self.clip_keep(on, clip, &placement, package, |pose: &mut PoseStudio| &mut pose.matching.made)?;
        Ok(SavedClip { doc, saved, action: placement.action, frames, bones, mouth_left_out: false })
    }
}

#[cfg(all(test, feature = "native"))]
#[path = "matching_tests.rs"]
mod tests;
