//! A character's mouth shapes and the clip of a line
//! (docs/tools/anim-edit/animation-documents.md, "The mouth").
//!
//! A shape is an overlay clip of the character's graph that plays as
//! `mouth_open`, `mouth_wide` and so on, found as the game finds `talk`
//! ([`face::LOOKUP`]), so it is keyed, saved and built like any clip. A
//! draft with that name stands for it until it is in the map. `open` without
//! one is `talk`, or the jaw turned.

use anim_edit::AnimDoc;
pub use anim_edit::mouth::shape_action;
use anim_edit::mouth::{Face, MouthKeys, Shape, change_from_rest};
use map::TagId;
use tags::anim_sample::{NodeTransform, Pose};

use super::super::face::{self, Drive};
use super::super::{AnimError, AnimSummary, App, Loaded, Raw};
use super::rig::{branch, node_label};
use super::{AnimationDocument, doc_index, document_frame, unknown_doc};
use crate::app::anim::MAX_FRAMES;
use crate::app::lipsync_face::head_node;

/// Where a shape's pose comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeFrom {
    /// A draft of the graph.
    Draft(u64),
    /// A clip of the graph, or the open document that edits it.
    Clip(usize),
    /// The graph's `talk` overlay: `open` alone.
    Talk,
    /// The jaw bone turned, which is a guess: `open` alone.
    Jaw,
    /// None. The shape shows as `open`, by as much as it opens the jaw.
    None,
}

impl ShapeFrom {
    pub fn name(self) -> &'static str {
        match self {
            ShapeFrom::Draft(_) => "draft",
            ShapeFrom::Clip(_) => "clip",
            ShapeFrom::Talk => "talk",
            ShapeFrom::Jaw => "jaw",
            ShapeFrom::None => "none",
        }
    }
}

pub struct ShapeRow {
    pub shape: Shape,
    pub from: ShapeFrom,
    /// The clip's place in the graph, the draft's name or the bone; why
    /// there is none.
    pub what: String,
    /// The bones it moves.
    pub bones: Vec<String>,
    /// How far it opens the jaw, of `open`.
    pub jaw: f64,
}

pub struct MouthShapes {
    pub face: Face,
    /// The bones the shapes are of, the graph's.
    pub nodes: Vec<anim_edit::Node>,
    /// Every shape, by name.
    pub rows: Vec<ShapeRow>,
}

fn moves(n: &NodeTransform) -> bool {
    n.has_rotation || n.has_translation || n.has_scale
}

/// Where a shape is in a graph.
enum Found {
    /// A draft of the graph.
    Draft(u64),
    /// Its clip of this index, at this place in the graph.
    Clip(usize, String),
    /// Nowhere, and why.
    None(String),
}

impl App {
    /// The mouth shapes the character of graph `id` has.
    pub fn anim_mouth_shapes(&mut self, id: TagId) -> Result<MouthShapes, AnimError> {
        self.ensure_anim(id)?;
        let loaded = self.anim.loaded.as_ref().expect("loaded");
        let mut wanted = Vec::new();
        for shape in Shape::ALL {
            match self.mouth_found(loaded, shape) {
                Found::Clip(index, _) if self.anim_opened(id, index).is_none() => wanted.push(index),
                Found::None(_) if shape == Shape::Open => wanted.extend(self.face_clips(None, true)),
                _ => {}
            }
        }
        self.clips_here(wanted)?;
        let mut files = self
            .shown_raw_files()
            .map_err(|e| AnimError::Failed(format!("the map's resource files: {e}")))?;
        let mut loaded = self.anim.loaded.take().expect("loaded");
        let shapes = self.mouth_shapes_of(&mut loaded, &mut files);
        self.anim.loaded = Some(loaded);
        shapes
    }

    /// The mouth shapes of the graph `loaded` is, its clips read of `files`.
    pub(in crate::app::anim) fn mouth_shapes_of(&self, loaded: &mut Loaded, files: &mut assets::ResourceFiles) -> Result<MouthShapes, AnimError> {
        let nodes = loaded.skeleton();
        let mut face = Face::default();
        let mut rows = Vec::new();
        for shape in Shape::ALL {
            let (from, what, change) = self.mouth_shape(loaded, files, shape)?;
            let bones = change.iter().flat_map(|c| &c.nodes).enumerate();
            let bones = bones.filter(|(_, n)| moves(n));
            let bones = bones.map(|(i, _)| node_label(&nodes, i)).collect();
            if let Some(change) = change {
                face.set(shape, change);
            }
            rows.push(ShapeRow {
                shape,
                from,
                what,
                bones,
                jaw: 0.0,
            });
        }
        let jaw = face.jaw(face::jaw_node(&loaded.node_names));
        for row in &mut rows {
            row.jaw = jaw.get(row.shape);
        }
        Ok(MouthShapes { face, nodes, rows })
    }

    fn mouth_found(&self, loaded: &Loaded, shape: Shape) -> Found {
        let action = shape_action(shape);
        if let Some(doc) = self.mouth_draft(loaded.key.tag, &action) {
            return Found::Draft(doc);
        }
        let Some(entry) = face::find(&loaded.tree, face::LOOKUP, &action, true) else {
            return Found::None(format!("no {action} overlay"));
        };
        let clips = loaded.graph.animations.len();
        let index = usize::try_from(entry.animation).ok();
        match index.filter(|i| entry.graph_index == -1 && *i < clips) {
            Some(index) => Found::Clip(index, entry.path()),
            None => Found::None(format!("{} is not a clip of this graph", entry.path())),
        }
    }

    fn mouth_shape(
        &self,
        loaded: &mut Loaded,
        files: &mut assets::ResourceFiles,
        shape: Shape,
    ) -> Result<(ShapeFrom, String, Option<Pose>), AnimError> {
        let why = match self.mouth_found(loaded, shape) {
            Found::Draft(doc) => {
                let pose = self.anim_doc(doc)?.sample(0.0);
                return Ok((ShapeFrom::Draft(doc), shape_action(shape), Some(pose)));
            }
            Found::Clip(index, path) => {
                let pose = match self.anim_opened(loaded.key.tag, index) {
                    Some(doc) => self.anim_doc(doc)?.sample(0.0),
                    None => loaded.sample_played(index, 0.0, &mut Raw(&mut *files))?,
                };
                return Ok((ShapeFrom::Clip(index), path, Some(pose)));
            }
            Found::None(why) => why,
        };
        if shape != Shape::Open {
            return Ok((ShapeFrom::None, why, None));
        }
        let (pose, what, drive) = loaded.mouth(&mut Raw(&mut *files))?;
        let from = match drive {
            Drive::Talk | Drive::Overlay => ShapeFrom::Talk,
            Drive::Jaw(_) => ShapeFrom::Jaw,
            Drive::None => ShapeFrom::None,
        };
        Ok((from, what, pose))
    }

    /// The newest overlay draft of graph `id` named `action`.
    fn mouth_draft(&self, id: TagId, action: &str) -> Option<u64> {
        self.anim_docs(id).into_iter().rev().find(|doc| {
            self.anim_document(*doc)
                .is_ok_and(|d| d.summary.kind == "overlay" && d.clip.name() == action)
        })
    }

    /// Keep what document `from` shows at `frame` as the character's
    /// `shape`: `bones`, or those under the head. It goes into the shape's
    /// clip as one undo step, or a new draft. The document that holds it.
    pub fn anim_mouth_keep(
        &mut self,
        id: TagId,
        shape: Shape,
        from: u64,
        frame: f32,
        bones: Option<&[usize]>,
        model: Option<&str>,
    ) -> Result<u64, AnimError> {
        if self.anim_doc_tag(from)? != id {
            return Err(AnimError::Refused(format!(
                "document {from} is a clip of another graph"
            )));
        }
        let clip = self.anim_doc(from)?;
        let nodes = clip.nodes().to_vec();
        let pose = clip.sample(document_frame(clip, frame));
        let mut change = if self.anim_doc_overlay(from)? {
            pose
        } else {
            let rest = self.rest_of(from, model)?;
            change_from_rest(&pose, &rest).map_err(AnimError::Refused)?
        };
        let kept = match bones {
            Some(bones) => bones.to_vec(),
            None => {
                let names: Vec<_> = nodes.iter().map(|n| n.name.clone()).collect();
                let below = |head| branch(&nodes, head).into_iter().skip(1).collect::<Vec<_>>();
                let below = head_node(&names).map(below).unwrap_or_default();
                if below.is_empty() {
                    (0..nodes.len()).collect()
                } else {
                    below
                }
            }
        };
        for (i, n) in change.nodes.iter_mut().enumerate() {
            if !kept.contains(&i) {
                *n = NodeTransform::default();
            }
        }
        let action = shape_action(shape);
        let mut held = AnimDoc::new(action.clone(), 1, nodes).map_err(AnimError::Refused)?;
        if !held.hold_change(&change).map_err(AnimError::Refused)? {
            return Err(AnimError::Refused(format!(
                "document {from} has the face at rest there"
            )));
        }
        self.ensure_anim(id)?;
        let found = self.mouth_found(self.anim.loaded.as_ref().expect("loaded"), shape);
        let into = match found {
            Found::Draft(doc) => Some(doc),
            Found::Clip(index, _) => Some(self.anim_open(id, index)?),
            Found::None(_) => None,
        };
        let Some(into) = into else {
            // A copy, so the draft starts with nothing to undo.
            let clip = held.duplicate(action).map_err(AnimError::Refused)?;
            return Ok(self.mouth_add(id, clip));
        };
        let entry = self
            .anim
            .docs
            .get_mut(doc_index(into)?)
            .ok_or_else(|| unknown_doc(into))?;
        let since = entry.clip.step_serial();
        entry
            .clip
            .hold_change(&change)
            .map_err(AnimError::Refused)?;
        entry
            .clip
            .name_step(since, format!("Keep the {} mouth", shape.name()));
        Ok(into)
    }

    /// A draft overlay of graph `id`: `keys` over `ticks` ticks with the
    /// character's own shapes.
    pub fn anim_mouth_clip(
        &mut self,
        id: TagId,
        name: &str,
        keys: &MouthKeys,
        ticks: usize,
    ) -> Result<u64, AnimError> {
        if !(1..=MAX_FRAMES).contains(&ticks) {
            return Err(AnimError::Refused(format!(
                "a line is 1 to {MAX_FRAMES} ticks"
            )));
        }
        let shapes = self.anim_mouth_shapes(id)?;
        let nodes = self.anim.loaded.as_ref().expect("loaded").skeleton();
        let clip = shapes
            .face
            .clip(name.to_owned(), nodes, keys, ticks)
            .map_err(AnimError::Refused)?;
        Ok(self.mouth_add(id, clip))
    }

    fn mouth_add(&mut self, id: TagId, clip: AnimDoc) -> u64 {
        self.anim_add(AnimationDocument {
            graph: self.anim_graph_place(id),
            summary: AnimSummary {
                index: 0,
                name: clip.name().to_owned(),
                kind: "overlay",
                frames: clip.frames(),
                codecs: [None, None],
                aim_grid: false,
                error: None,
            },
            retail_index: None,
            clip,
        })
    }
}
