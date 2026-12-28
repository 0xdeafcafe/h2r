//! Retargeting and glTF import for Studio's animation documents.
//! See docs/apps/studio/studio-redesign.md, "The animation editor".

use std::path::Path;

use anim_edit::{AnimDoc, ClipKind, GltfClip, Node, NodeMapping, RetargetReport, retarget, retarget_report};
use map::TagId;
use tags::anim_keys::{self, Tolerance};
use tags::anim_sample::{NodeTransform, Pose};

use super::super::{AnimError, AnimSummary};
use super::{AnimationDocument, App, authored_summary};

#[derive(Clone, Copy, Default)]
pub struct RetargetOptions<'a> {
    pub mapping: &'a [NodeMapping],
    pub name: Option<&'a str>,
    pub from_model: Option<&'a str>,
    pub to_model: Option<&'a str>,
    /// Report the mapping without opening a document or choosing models.
    pub preview: bool,
}

pub struct Transfer {
    pub doc: Option<u64>,
    pub name: String,
    pub source: Vec<Node>,
    pub target: Vec<Node>,
    pub report: RetargetReport,
    pub notes: Vec<String>,
}

#[derive(Clone, Copy)]
enum Input<'a> {
    Document(u64),
    Gltf(&'a GltfClip),
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// JMA describes local transforms directly on the destination skeleton.
    /// It does not carry a rest pose for remapping to a different body.
    pub(crate) fn anim_import_jma(&mut self, tag: TagId, file: &Path) -> Result<u64, String> {
        let text = hostfs::read_to_string(file).map_err(|why| format!("{}: {why}", file.display()))?;
        let read = jma::parse(&text).map_err(|why| format!("{}: {why}", file.display()))?;
        self.ensure_anim(tag).map_err(|why| why.to_string())?;
        let loaded = self.anim.loaded.as_ref().expect("animation graph loaded");
        let skeleton = loaded.skeleton();
        let name = file.file_stem().and_then(|name| name.to_str()).ok_or("The clip needs a file name")?;
        let clip = jma_clip(name, &read, skeleton)?;
        let summary = AnimSummary {
            index: 0,
            name: clip.name().to_owned(),
            kind: "base",
            frames: clip.frames(),
            codecs: [None, None],
            aim_grid: false,
            error: None,
        };
        let graph = loaded.key.clone().place();
        Ok(self.anim_add(AnimationDocument { graph, summary, retail_index: None, clip }))
    }

    pub fn anim_retarget(
        &mut self,
        from: u64,
        to: TagId,
        options: RetargetOptions<'_>,
    ) -> Result<Transfer, AnimError> {
        self.transfer_animation(Input::Document(from), to, options)
    }

    pub fn anim_import(
        &mut self,
        imported: &GltfClip,
        to: TagId,
        options: RetargetOptions<'_>,
    ) -> Result<Transfer, AnimError> {
        self.transfer_animation(Input::Gltf(imported), to, options)
    }

    fn transfer_animation(
        &mut self,
        input: Input<'_>,
        to: TagId,
        options: RetargetOptions<'_>,
    ) -> Result<Transfer, AnimError> {
        self.ensure_anim(to)?;
        let destination = self.anim.loaded.as_ref().expect("graph loaded");
        let to_key = destination.key.clone().place();
        let target = destination.skeleton();

        let (source, kind, source_graph, notes) = match input {
            Input::Document(id) => {
                let entry = self.anim_document(id)?;
                (
                    &entry.clip,
                    entry.summary.kind,
                    Some(&entry.graph),
                    Vec::new(),
                )
            }
            Input::Gltf(imported) => (&imported.clip, "base", None, imported.notes.clone()),
        };
        let name = options.name.unwrap_or_else(|| source.name()).to_owned();
        if name.trim().is_empty() {
            return Err(AnimError::Refused("the animation needs a name".to_owned()));
        }
        let mut output = Transfer {
            doc: None,
            name,
            source: source.nodes().to_vec(),
            report: retarget_report(source, &target, options.mapping)
                .map_err(AnimError::Refused)?,
            target,
            notes,
        };
        if options.preview {
            return Ok(output);
        }
        let kind_id = match kind {
            "base" => ClipKind::Base,
            "overlay" => ClipKind::Overlay,
            "replacement" => ClipKind::Replacement,
            _ => {
                return Err(AnimError::Refused(format!(
                    "animation type {kind:?} cannot be retargeted"
                )));
            }
        };
        let from_rest = match input {
            Input::Document(_) => {
                let graph = source_graph.expect("document graph");
                self.anim
                    .graph_rests
                    .get(graph)
                    .ok_or_else(|| {
                        AnimError::Refused(
                            "the source graph has no cached rest skeleton".to_owned(),
                        )
                    })?
                    .model(options.from_model)?
            }
            Input::Gltf(imported) => imported.rest.as_slice(),
        };
        let to_rest = self
            .anim
            .graph_rests
            .get(&to_key)
            .expect("loaded rest skeleton")
            .model(options.to_model)?;
        let (clip, report) = retarget(
            source,
            from_rest,
            &output.target,
            to_rest,
            options.mapping,
            output.name.clone(),
            kind_id,
        )
        .map_err(AnimError::Refused)?;
        let summary = AnimSummary {
            index: 0,
            name: output.name.clone(),
            kind,
            frames: clip.frames(),
            codecs: [None, None],
            aim_grid: false,
            error: None,
        };
        output.report = report;
        output.doc = Some(self.anim_add(AnimationDocument {
            graph: to_key,
            summary: authored_summary(summary, &clip),
            retail_index: None,
            clip,
        }));
        Ok(output)
    }
}

fn jma_clip(name: &str, read: &jma::Jma, skeleton: Vec<Node>) -> Result<AnimDoc, String> {
    if read.nodes.len() != skeleton.len() || !read.nodes.iter().zip(&skeleton).all(|(from, to)| {
        to.name.as_ref().is_some_and(|name| name.eq_ignore_ascii_case(&from.name))
            && from.parent == usize::try_from(to.parent).ok()
    }) {
        return Err("The JMA bones and their parents must match this graph in order".to_owned());
    }
    if read.actors.len() != 1 {
        return Err("A clip takes a JMA of a single actor".to_owned());
    }
    if read.frame_rate == 0 || read.frames.is_empty() {
        return Err("The JMA needs a frame rate and at least one frame".to_owned());
    }
    let hz = super::super::HZ as f64;
    let rate = f64::from(read.frame_rate);
    let last = read.frames.len() - 1;
    let frames = ((last as f64 * hz / rate).round() as usize).saturating_add(1);
    if frames > super::super::bench::LONGEST {
        return Err(format!("The JMA is longer than {} frames at 30 fps", super::super::bench::LONGEST));
    }
    let local = |t: &jma::Transform| -> Result<NodeTransform, String> {
        let length: f32 = t.rotation.iter().map(|v| v * v).sum();
        if !length.is_finite() || length <= 0.0 || t.scale <= 0.0 {
            return Err("The JMA has a bone with an invalid rotation or size".to_owned());
        }
        let rotation = if read.conjugated() { jma::conj(t.rotation) } else { t.rotation };
        Ok(NodeTransform {
            rotation: jma::normalise(rotation),
            translation: t.translation.map(|v| v * jma::WORLD_PER_UNIT),
            scale: t.scale,
            has_rotation: true,
            has_translation: true,
            has_scale: true,
        })
    };
    let mut poses = Vec::with_capacity(frames);
    for frame in 0..frames {
        let source = (frame as f64 * rate / hz).min(last as f64);
        let first = source.floor() as usize;
        let second = source.ceil() as usize;
        let amount = (source - first as f64) as f32;
        let nodes = read.frames[first].iter().zip(&read.frames[second]).map(|(from, to)| {
            let mut value = local(from)?;
            value.mix(&local(to)?, amount);
            Ok(value)
        }).collect::<Result<_, String>>()?;
        poses.push(Pose { nodes });
    }
    let keys = anim_keys::reduce(&poses, Tolerance::DEFAULT);
    AnimDoc::from_reduced(name.to_owned(), skeleton, keys)
}
