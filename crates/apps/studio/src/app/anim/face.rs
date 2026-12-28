//! The face preview (docs/apps/studio/rich-editors.md, "Sounds and facial
//! animation", slice A3): a model posed with its graph's `talk` overlay
//! at the weight a sound's mouth curve gives at one instant.
//!
//! **What the game does (E).** A speaking unit samples the curve by audio
//! time, one aperture byte per 30 Hz tick scaled by 1/255 (`0x218e50`),
//! and blends frame zero of its `talk` overlay by that weight
//! (`0x1cc150`). The overlay is found in the graph's mode tree like any
//! overlay: mode, weapon class and weapon type, each exact first and then
//! `any` (`0x2963f0`), in the type's overlay block (`0x1db170`).
//!
//! **What the preview does (Design).** The model is not in a game, so it
//! has no mode or weapon: the lookup asks for mode `combat`, class `any`
//! and type `any`, which on a converted biped is where the converter
//! puts `talk` (`h1-assets` `jmad::biped`). The base under it is the
//! `idle` action the same lookup finds, at frame zero, else the model's
//! rest pose. The Sound editor always uses the rest pose, keeping the
//! head steady while the author adjusts the mouth. The unit's `lip_sync_onset_weight` and
//! `lip_sync_release_weight` are not applied: the weight is the tick's
//! byte as stored. Portraits sample the graph referenced by an inherited
//! talk entry and map its channels to the actor's nodes by name.
//!
//! **No `talk` (Schematic).** A graph with no `talk` overlay but a node
//! named like `jaw` drives that node instead: a turn of up to
//! [`JAW_OPEN`] about its local y axis, scaled by the weight. Nothing in
//! the game is known to do this; the axis and the angle are guesses, and
//! [`Drive::Jaw`] says so. With neither, `sound.face` is refused; the
//! lipsync face ([`App::face_pose_with`] with `portrait`) draws the face
//! unmoved and says why ([`Drive::None`]).

use map::TagId;
use tags::anim_sample::{NodeTransform, Pose};
use tags::object::Context;
use tags::sound::MOUTH_HZ;

pub use super::tree::{TreeEntry, find, tree};
use super::{AnimError, Loaded, PoseAnswer, Raw, id_text};
use crate::app::App;
use crate::app::audition::SoundError;
use crate::app::lips::FaceTrack;
use crate::app::pose::{IDENTITY, conj, rotate};
use crate::app::pose_brow::{Brow, brows};

/// The overlay the game blends by the mouth curve.
pub const TALK: &str = "talk";
/// The base action under it.
pub const IDLE: &str = "idle";
/// The mode, weapon class and weapon type the preview looks up from.
pub const LOOKUP: [&str; 3] = ["combat", "any", "any"];

/// The weight the face takes at one instant of a voiced permutation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceWeight {
    /// The 30 Hz tick the instant falls in.
    pub tick: usize,
    /// The curve's length in ticks.
    pub ticks: usize,
    /// That tick's aperture byte; `None` past the curve's end.
    pub byte: Option<u8>,
    /// `byte / 255`, 0 past the end (the mouth closed).
    pub weight: f32,
}

/// The weight at `ms` into a sound whose curve is `curve`: the byte of
/// the tick `ms` falls in, scaled by 1/255, as the game samples it.
pub fn mouth_weight(curve: &[u8], ms: u64) -> FaceWeight {
    let tick = usize::try_from(ms * u64::from(MOUTH_HZ) / 1000).unwrap_or(usize::MAX);
    let byte = curve.get(tick).copied();
    FaceWeight {
        tick,
        ticks: curve.len(),
        byte,
        weight: byte.map_or(0.0, |b| f32::from(b) / 255.0),
    }
}

/// The largest turn the schematic jaw drive gives the jaw, radians (20°).
pub const JAW_OPEN: f32 = 0.349_065_85;

/// What moves the mouth.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Drive {
    /// The graph's `talk` overlay, frame zero, by the weight: the game's.
    Talk,
    /// An animation named in `talk`'s place.
    Overlay,
    /// No `talk`: the node of this name turned by the weight (schematic).
    Jaw(String),
    /// Nothing found to move the mouth: the face is drawn unmoved.
    None,
}

impl Drive {
    /// `talk`, `overlay`, `jaw` or `none`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Talk => "talk",
            Self::Overlay => "overlay",
            Self::Jaw(_) => "jaw",
            Self::None => "none",
        }
    }

    /// Whether the game is not known to drive a mouth this way.
    pub fn schematic(&self) -> bool {
        matches!(self, Self::Jaw(_))
    }
}

/// The node the schematic jaw drive turns: one named `jaw` (any case),
/// else the first whose name holds `jaw`.
pub fn jaw_node(names: &[Option<String>]) -> Option<usize> {
    let lower = |n: &Option<String>| n.as_deref().map(str::to_ascii_lowercase);
    names
        .iter()
        .position(|n| lower(n).is_some_and(|n| n.trim() == "jaw"))
        .or_else(|| names.iter().position(|n| lower(n).is_some_and(|n| n.contains("jaw"))))
}

/// An overlay of `nodes` nodes that turns node `jaw` by [`JAW_OPEN`] about
/// its local y axis; blended by the weight it opens the jaw that far. A
/// `jaw` past the nodes gives an overlay that moves nothing.
pub fn jaw_overlay(nodes: usize, jaw: usize) -> Pose {
    let mut pose = Pose {
        nodes: vec![NodeTransform::default(); nodes],
    };
    if let Some(n) = pose.nodes.get_mut(jaw) {
        let (s, c) = (JAW_OPEN * 0.5).sin_cos();
        n.rotation = [0.0, s, 0.0, c];
        n.has_rotation = true;
    }
    pose
}

/// A face posed: what was found and the pose.
#[derive(Clone)]
pub struct FacePose {
    /// What moves the mouth.
    pub drive: Drive,
    /// The overlay posed: where the lookup found it (`mode:class:type:talk`),
    /// or the animation named in its place.
    pub talk: String,
    /// The base action's path, `None` for the model's rest pose.
    pub base: Option<String>,
    pub weight: f32,
    pub pose: PoseAnswer,
}

/// The brow and eyelid channels present on a particular portrait rig.
pub(crate) struct FaceRig {
    brows: Vec<Brow>,
    lids: Vec<(usize, [f32; 3])>,
}

impl FaceRig {
    fn read(piece: &scenario_edit::native_view::preview::Piece) -> Self {
        let rest = super::model_defaults(piece);
        let nodes: Vec<_> = rest.iter().enumerate().map(|(i, node)| anim_edit::Node {
            name: piece.node_names.get(i).cloned().flatten(),
            parent: node.parent,
        }).collect();
        let lids = [true, false].into_iter().filter_map(|left| {
            let find = |upper| nodes.iter().position(|node| {
                let Some(name) = &node.name else { return false };
                let name = name.to_ascii_lowercase();
                let words: Vec<_> = name.split(|c: char| !c.is_ascii_alphanumeric()).collect();
                words.iter().any(|word| matches!(*word, "eyelid" | "lid"))
                    && words.iter().find_map(|word| crate::app::pose::side_of(word)) == Some(left)
                    && words.contains(&if upper { "upper" } else { "lower" })
            });
            Some((find(true)?, find(false)?))
        }).collect::<Vec<_>>();
        let mut moves = Vec::new();
        if !lids.is_empty() {
            let local: Vec<_> = rest.iter().map(|r| (r.rotation, r.translation)).collect();
            let world = crate::app::pose_ik::world(&nodes, &local);
            for (upper, lower) in lids {
                let close = std::array::from_fn(|i| world[lower].1[i] - world[upper].1[i]);
                let parent = super::parent_of(&nodes, upper).map_or(IDENTITY, |i| world[i].0);
                if close.iter().any(|value| value.abs() > 1e-5) {
                    moves.push((upper, rotate(conj(parent), close)));
                }
            }
        }
        Self { brows: brows(&nodes, &rest), lids: moves }
    }

    pub(crate) fn moves(&self, track: FaceTrack) -> bool {
        match track {
            FaceTrack::Brows => !self.brows.is_empty(),
            FaceTrack::Blinks => !self.lids.is_empty(),
        }
    }

    fn apply(&self, sample: &mut Pose, [brow, blink]: [f32; 2]) {
        let mut translate = |index: usize, offset: [f32; 3]| {
            if let Some(node) = sample.nodes.get_mut(index) && offset != [0.0; 3] {
                for (value, by) in node.translation.iter_mut().zip(offset) {
                    *value += by;
                }
                node.has_translation = true;
            }
        };
        for bone in &self.brows {
            translate(bone.node, bone.offset(brow * 2.0 - 1.0));
        }
        for &(node, close) in &self.lids {
            translate(node, close.map(|value| value * blink));
        }
    }
}

/// A graph's identity for the face cache, by the object posed.
type ObjectKey = super::GraphKey;

impl App {
    /// The animation graph `object`'s model names, read once per object.
    pub fn face_graph(&mut self, object: TagId) -> Result<TagId, AnimError> {
        let key: ObjectKey = self.anim_graph_key(object);
        if let Some(found) = self.anim.face_graphs.get(&key) {
            return found.clone();
        }
        let found = (|| {
            let mut map = self
                .open_shown_map()
                .map_err(|e| AnimError::Failed(format!("the map: {e}")))?;
            let ctx = Context::read(&mut map)
                .map_err(|e| AnimError::Failed(format!("the map's tags: {e}")))?;
            let (_, model) = scenario_edit::object_collision::resolve(&ctx, object)
                .map_err(|e| AnimError::Refused(format!("{}: {e}", id_text(object))))?;
            model
                .and_then(|m| m.animation.map(|a| a.id))
                .filter(|id| *id != TagId::NULL)
                .ok_or_else(|| {
                    AnimError::Refused(format!(
                        "{}: its model names no animation graph",
                        id_text(object)
                    ))
                })
        })();
        // A failure to read is asked again next time; an answer is kept.
        if !matches!(found, Err(AnimError::Failed(_))) {
            self.anim.face_graphs.insert(key, found.clone());
        }
        found
    }

    /// `object` posed with its graph's `talk` overlay at `weight` (0 to 1)
    /// over its `idle` (module docs). `overlay` names another of the
    /// graph's animations to blend in its place.
    pub fn face_pose(
        &mut self,
        object: TagId,
        weight: f32,
        overlay: Option<usize>,
    ) -> Result<FacePose, AnimError> {
        self.face_pose_with(object, weight, overlay, false)
    }

    /// A portrait uses the rest pose beneath the mouth overlay. Without
    /// either a talk clip or a schematic jaw it shows the unmoving face.
    pub fn face_pose_with(
        &mut self,
        object: TagId,
        weight: f32,
        overlay: Option<usize>,
        portrait: bool,
    ) -> Result<FacePose, AnimError> {
        self.face_pose_at(object, weight, overlay, portrait, None)
    }

    pub(crate) fn face_rig(&mut self, object: TagId) -> Result<FaceRig, AnimError> {
        let graph = self.face_graph(object)?;
        self.ensure_anim_view(graph, Some(object))?;
        let loaded = self.anim.loaded.as_ref().expect("loaded");
        let index = loaded.pick_model(Some(&id_text(object)))?
            .ok_or_else(|| AnimError::Refused("The speaker has no model to draw".into()))?;
        let piece = loaded.models[index].1.as_ref().map_err(|why| AnimError::Refused(why.clone()))?;
        Ok(FaceRig::read(piece))
    }

    /// Pose the portrait with the timing sheet's facial keys over its mouth.
    pub(crate) fn face_pose_at(
        &mut self,
        object: TagId,
        weight: f32,
        overlay: Option<usize>,
        portrait: bool,
        facial: Option<(&FaceRig, [f32; 2])>,
    ) -> Result<FacePose, AnimError> {
        let graph = self.face_graph(object)?;
        self.ensure_anim_view(graph, portrait.then_some(object))?;
        self.clips_here(self.face_clips(overlay, portrait))?;
        let mut files = self
            .shown_raw_files()
            .map_err(|e| AnimError::Failed(format!("the map's resource files: {e}")))?;
        let mut reader = Raw(&mut files);
        let loaded = self.anim.loaded.as_mut().expect("loaded");
        let own = |e: &TreeEntry, what: &str| -> Result<usize, AnimError> {
            if e.graph_index != -1 {
                return Err(AnimError::Refused(format!(
                    "{}: its {what} ({}) is in inherited graph {}, which the preview does not follow",
                    loaded.name,
                    e.path(),
                    e.graph_index
                )));
            }
            usize::try_from(e.animation)
                .ok()
                .filter(|&i| i < loaded.graph.animations.len())
                .ok_or_else(|| {
                    AnimError::Failed(format!(
                        "{}: {} names animation {}, past the graph's {}",
                        loaded.name,
                        e.path(),
                        e.animation,
                        loaded.graph.animations.len()
                    ))
                })
        };
        // What drives the mouth: the animation named, else `talk`, else
        // (schematic) a jaw node, else (with `portrait`) nothing.
        enum Source {
            Clip(usize),
            Inherited,
            Jaw(usize),
            Still,
        }
        let (source, talk, drive) = match overlay {
            Some(i) => {
                let name = loaded.animation_names.get(i).cloned().ok_or_else(|| {
                    AnimError::Refused(format!(
                        "no animation {i} of {}",
                        loaded.graph.animations.len()
                    ))
                })?;
                (Source::Clip(i), name, Drive::Overlay)
            }
            None => match find(&loaded.tree, LOOKUP, TALK, true) {
                Some(e) if portrait && e.graph_index >= 0 => (Source::Inherited, e.path(), Drive::Talk),
                Some(e) => (Source::Clip(own(e, "talk overlay")?), e.path(), Drive::Talk),
                None => {
                    let refusal = format!(
                        "{}: no {TALK} overlay at {m}:{c}:{t} or any:any:any",
                        loaded.name,
                        m = LOOKUP[0],
                        c = LOOKUP[1],
                        t = LOOKUP[2],
                    );
                    match jaw_node(&loaded.node_names) {
                        Some(j) => {
                            let name = loaded.node_names[j].clone().unwrap_or_default();
                            (Source::Jaw(j), format!("node {name} (schematic)"), Drive::Jaw(name))
                        }
                        None if portrait => {
                            (Source::Still, format!("{refusal} and no jaw node"), Drive::None)
                        }
                        None => return Err(AnimError::Refused(refusal)),
                    }
                }
            },
        };
        let base = match find(&loaded.tree, LOOKUP, IDLE, false).filter(|_| !portrait) {
            Some(e) => Some((own(e, "idle")?, e.path())),
            None => None,
        };
        let nodes = loaded.graph.nodes.len();
        // Frame zero of the overlay, as the game blends it.
        let (sample, summary) = match source {
            Source::Inherited => loaded.inherited_talk.clone().ok_or_else(|| {
                AnimError::Refused(format!("{} has no inherited talk sample", loaded.name))
            })??,
            Source::Clip(i) => (loaded.sample_clip(i, 0.0, &mut reader)?, loaded.summary(i)),
            Source::Jaw(_) | Source::Still => {
                let index = base.as_ref().map_or(0, |b| b.0);
                if index >= loaded.graph.animations.len() {
                    return Err(AnimError::Refused(format!(
                        "{}: the graph has no animations to pose the face on",
                        loaded.name
                    )));
                }
                let jaw = if let Source::Jaw(j) = source { j } else { usize::MAX };
                (jaw_overlay(nodes, jaw), loaded.summary(index))
            }
        };
        let base_pose = match &base {
            Some((i, _)) => loaded.sample_clip(*i, 0.0, &mut reader)?,
            None => Pose {
                nodes: vec![NodeTransform::default(); sample.nodes.len()],
            },
        };
        let weight = if weight.is_finite() {
            weight.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let combined;
        let blend = if let Some((rig, value)) = facial {
            let mut mouth = Pose { nodes: vec![NodeTransform::default(); nodes] };
            mouth.add_overlay(&sample, weight).map_err(|why| AnimError::Failed(why.to_string()))?;
            rig.apply(&mut mouth, value);
            combined = mouth;
            (&combined, 1.0)
        } else {
            (&sample, weight)
        };
        let mut pose = loaded.pose(
            summary,
            0.0,
            base_pose,
            Some(blend),
            Some(&id_text(object)),
        )?;
        if base.is_none() && !portrait {
            pose.notes.push(format!(
                "no {IDLE} action: the overlay is on the model's rest pose"
            ));
        }
        if drive == Drive::None {
            pose.notes.push(format!("{talk}: the mouth does not move"));
        }
        Ok(FacePose {
            drive,
            talk,
            base: base.map(|(_, path)| path),
            weight,
            pose,
        })
    }

    /// The clips of the graph read last that a face is posed from: what
    /// moves the mouth, and what is under it.
    pub(super) fn face_clips(&self, overlay: Option<usize>, portrait: bool) -> Vec<usize> {
        let Some(loaded) = self.anim.loaded.as_ref() else { return Vec::new() };
        let own = |e: &TreeEntry| usize::try_from(e.animation).ok().filter(|_| e.graph_index == -1);
        let talk = overlay.or_else(|| find(&loaded.tree, LOOKUP, TALK, true).and_then(own));
        let idle = find(&loaded.tree, LOOKUP, IDLE, false).filter(|_| !portrait).and_then(own);
        talk.into_iter().chain(idle).collect()
    }

    /// The face's weight `ms` into permutation `permutation` of pitch range
    /// `range` of the sound `id`; `None` when the permutation is unvoiced.
    pub fn face_weight(
        &mut self,
        id: TagId,
        range: usize,
        permutation: usize,
        ms: u64,
    ) -> Result<Option<FaceWeight>, SoundError> {
        Ok(self
            .sound_mouth(id, range, permutation)?
            .map(|curve| mouth_weight(&curve, ms)))
    }
}

impl Loaded {
    /// What moves the mouth of a character posed by hand (the Pose page):
    /// frame zero of the graph's own `talk` overlay at the preview's lookup
    /// (module docs), else the schematic jaw turn, else nothing. A `talk`
    /// in an inherited graph is not followed here: the mouth stays still
    /// and the label says why.
    pub(super) fn mouth(&mut self, reader: &mut dyn tags::sound::ResourceReader) -> Result<(Option<Pose>, String, Drive), AnimError> {
        match find(&self.tree, LOOKUP, TALK, true).cloned() {
            Some(e) if e.graph_index == -1 => {
                let index = usize::try_from(e.animation)
                    .ok()
                    .filter(|&i| i < self.graph.animations.len())
                    .ok_or_else(|| {
                        AnimError::Failed(format!(
                            "{}: {} names animation {}, past the graph's {}",
                            self.name,
                            e.path(),
                            e.animation,
                            self.graph.animations.len()
                        ))
                    })?;
                Ok((Some(self.sample_clip(index, 0.0, reader)?), e.path(), Drive::Talk))
            }
            Some(e) => Ok((
                None,
                format!("{} is in inherited graph {}, which the Pose page does not follow", e.path(), e.graph_index),
                Drive::None,
            )),
            None => match jaw_node(&self.node_names) {
                Some(j) => {
                    let name = self.node_names[j].clone().unwrap_or_default();
                    Ok((Some(jaw_overlay(self.graph.nodes.len(), j)), format!("node {name} (schematic)"), Drive::Jaw(name)))
                }
                None => Ok((None, format!("no {TALK} overlay and no jaw node"), Drive::None)),
            },
        }
    }
}

impl App {
    /// `object`, whose clip is `doc`, at rest on the bones it has by now.
    pub(crate) fn anim_doc_at_rest(&mut self, doc: u64, object: TagId) -> Result<FacePose, AnimError> {
        let id = self.anim_doc_tag(doc)?;
        self.ensure_anim(id)?;
        let summary = self.anim_doc_info(doc)?.clone();
        let pose = self.anim.loaded.as_ref().expect("loaded").at_rest(summary, object)?;
        Ok(FacePose { drive: Drive::None, talk: String::new(), base: None, weight: 0.0, pose })
    }

    /// `object`, a user of `doc`'s graph, as `pose` has him: a frame of a
    /// clip that is no document yet.
    pub(crate) fn anim_doc_drawn(&mut self, doc: u64, object: TagId, pose: Pose, frame: f32) -> Result<FacePose, AnimError> {
        let id = self.anim_doc_tag(doc)?;
        self.ensure_anim(id)?;
        let summary = self.anim_doc_info(doc)?.clone();
        let loaded = self.anim.loaded.as_ref().expect("loaded");
        let pose = loaded.pose(summary, frame, pose, None, Some(&id_text(object)))?;
        Ok(FacePose { drive: Drive::None, talk: String::new(), base: None, weight: 0.0, pose })
    }

    /// Base document `doc` posed on `object` (a user of its graph) with the
    /// mouth open by `weight` (0 to 1) over it: the Pose page's picture.
    /// The mouth is [`Loaded::mouth`]'s; with none the pose is the
    /// document's alone and a note says the mouth does not move.
    pub fn anim_doc_pose_mouth(&mut self, doc: u64, object: TagId, weight: f32) -> Result<FacePose, AnimError> {
        let id = self.anim_doc_tag(doc)?;
        self.ensure_anim(id)?;
        let sample = self.anim_doc(doc)?.sample(0.0);
        let summary = self.anim_doc_info(doc)?.clone();
        self.clips_here(self.face_clips(None, true))?;
        let mut files = self
            .shown_raw_files()
            .map_err(|e| AnimError::Failed(format!("the map's resource files: {e}")))?;
        let loaded = self.anim.loaded.as_mut().expect("loaded");
        let (overlay, talk, drive) = loaded.mouth(&mut Raw(&mut files))?;
        let weight = if weight.is_finite() { weight.clamp(0.0, 1.0) } else { 0.0 };
        let mut pose = loaded.pose(
            summary,
            0.0,
            sample,
            overlay.as_ref().map(|o| (o, weight)),
            Some(&id_text(object)),
        )?;
        if drive == Drive::None {
            pose.notes.push(format!("{talk}: the mouth does not move"));
        }
        Ok(FacePose { drive, talk, base: None, weight, pose })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, overlay: bool, animation: i16) -> TreeEntry {
        let p: Vec<&str> = path.split(':').collect();
        TreeEntry {
            mode: p[0].into(),
            class: p[1].into(),
            kind: p[2].into(),
            name: p[3].into(),
            overlay,
            graph_index: -1,
            animation,
        }
    }

    /// The preview at a tick uses that tick's byte: 33 ms is tick 0, 34 ms
    /// tick 1, and past the curve the mouth is closed.
    #[test]
    fn the_weight_at_an_instant_is_its_ticks_byte() {
        let curve = [0u8, 51, 255];
        let at = |ms| mouth_weight(&curve, ms);
        assert_eq!((at(0).tick, at(0).byte, at(0).weight), (0, Some(0), 0.0));
        assert_eq!(at(33).tick, 0);
        assert_eq!(
            (at(34).tick, at(34).byte, at(34).weight),
            (1, Some(51), 0.2)
        );
        assert_eq!((at(67).tick, at(67).weight), (2, 1.0));
        let past = at(100);
        assert_eq!(
            (past.tick, past.ticks, past.byte, past.weight),
            (3, 3, None, 0.0)
        );
    }

    /// `talk` is found in the overlay block, exact mode first, then `any`;
    /// an action of the same name is not an overlay.
    #[test]
    fn talk_follows_the_engines_lookup_order() {
        let tree = vec![
            entry("combat:any:any:talk", false, 9),
            entry("any:any:any:talk", true, 2),
            entry("combat:any:any:idle", false, 0),
        ];
        let talk = find(&tree, LOOKUP, TALK, true).unwrap();
        assert_eq!(
            (talk.path(), talk.animation),
            ("any:any:any:talk".to_owned(), 2)
        );
        let mut tree = tree;
        tree.push(entry("combat:any:any:talk", true, 3));
        assert_eq!(find(&tree, LOOKUP, TALK, true).unwrap().animation, 3);
        assert_eq!(find(&tree, LOOKUP, IDLE, false).unwrap().animation, 0);
        // Another mode's or class's talk is not this lookup's.
        let other = vec![
            entry("patrol:any:any:talk", true, 4),
            entry("combat:rifle:any:talk", true, 5),
        ];
        assert_eq!(find(&other, LOOKUP, TALK, true), None);
    }
}
