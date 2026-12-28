//! What a drag, a turn and a pose from a clip do to the character on
//! the Rig screen (docs/apps/studio/design/rig.md): each is one step of
//! Undo, however long the drag, and with **Mirror** the other side of the
//! character does the same in that step.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use anim_edit::Gesture;
use map::TagId;
use tags::anim_keys::Kind;
use tags::anim_sample::{Pose, hamilton};

use super::App;
use super::anim::AnimError;
use super::anim::player::{Chain, Clip, Entry};
use super::art_reads::is_reading;
use super::pose::{Preset, conj, mirror_values, opposite, unit};

/// The clips of the character's graphs, read once for each change of them.
pub(super) struct PoseChain {
    graph: TagId,
    /// How many documents the graph had.
    docs: usize,
    own: u64,
    chain: Result<Chain, String>,
    clips: Rc<Vec<Entry>>,
    source_bones: HashMap<TagId, Vec<Option<String>>>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// A drag's step: every edit made with it is one Undo.
    pub fn pose_drag(&mut self) -> Result<Gesture, AnimError> {
        self.pose_gesture(None)
    }

    /// `node`'s own turn or place to `value`, as part of `gesture`. The
    /// hands and feet that are held stay where they are.
    pub fn pose_put(&mut self, node: usize, kind: Kind, value: [f32; 4], gesture: Gesture) -> Result<(), AnimError> {
        let before = self.pose_serial();
        let doc = self.pose_character()?.doc;
        let value = if kind == Kind::Rotation { unit(value) } else { value };
        self.anim_doc_mut(doc)?.set_key_during_gesture(node, kind, 0, value, None, Some(gesture)).map_err(AnimError::Refused)?;
        self.pose_hold_pins(gesture, Some(node))?;
        let verb = if kind == Kind::Rotation { "Rotate" } else { "Move" };
        self.pose_title(before, format!("{verb} {}", self.pose_bone_name(node)));
        Ok(())
    }

    /// Each of `set` to its value, or back to rest without one, as part of
    /// `gesture`. The hands and feet that are held are left to the caller.
    pub(crate) fn pose_keys(&mut self, set: &[(usize, Kind, Option<[f32; 4]>)], gesture: Gesture) -> Result<(), AnimError> {
        let doc = self.pose_character()?.doc;
        let clip = self.anim_doc_mut(doc)?;
        for &(node, kind, value) in set {
            match value {
                Some(value) => clip.set_key_during_gesture(node, kind, 0, value, None, Some(gesture)),
                None => clip.replace_keys(node, kind, Vec::new(), Some(gesture)),
            }
            .map_err(AnimError::Refused)?;
        }
        Ok(())
    }

    /// The other side of each of `from` stands as it does, as part of
    /// `gesture`. A bone with no other side is left alone.
    pub fn pose_across(&mut self, from: &[usize], gesture: Gesture) -> Result<(), AnimError> {
        let nodes = self.pose_nodes()?.to_vec();
        let pairs: Vec<(usize, usize)> = from.iter().filter_map(|&n| Some((opposite(&nodes, n)?, n))).collect();
        if pairs.is_empty() {
            return Ok(());
        }
        let local = (0..nodes.len()).map(|i| self.pose_local(i)).collect::<Result<Vec<_>, _>>()?;
        let c = self.pose_character()?;
        let (doc, rest) = (c.doc, c.rest.clone());
        let values = mirror_values(&nodes, &rest, &local, &pairs);
        let clip = self.anim_doc_mut(doc)?;
        for (node, kind, value) in values {
            // A bone that was only turned leaves the other one's place alone.
            let rests = || (0..3).all(|k| (value[k] - rest[node].translation[k]).abs() < 1e-5);
            if kind == Kind::Translation && clip.keys(node, kind).is_empty() && rests() {
                continue;
            }
            clip.set_key_during_gesture(node, kind, 0, value, None, Some(gesture)).map_err(AnimError::Refused)?;
        }
        Ok(())
    }

    /// How `node` differs from rest: its turn since, and how far it moved.
    pub fn pose_off_rest(&self, node: usize) -> Result<([f32; 4], [f32; 3]), AnimError> {
        let (turn, at) = self.pose_local(node)?;
        let rest = &self.pose_character()?.rest[node];
        Ok((unit(hamilton(conj(rest.rotation), turn)), std::array::from_fn(|k| at[k] - rest.translation[k])))
    }

    /// `node`'s own turn and place when it differs from rest by these, for
    /// [`App::pose_put`].
    pub fn pose_on_rest(&self, node: usize, turn: [f32; 4], moved: [f32; 3]) -> Result<([f32; 4], [f32; 4]), AnimError> {
        let c = self.pose_character()?;
        let rest = c.rest.get(node).ok_or_else(|| AnimError::Refused(format!("no bone {node}")))?;
        let [x, y, z]: [f32; 3] = std::array::from_fn(|k| rest.translation[k] + moved[k]);
        Ok((unit(hamilton(rest.rotation, turn)), [x, y, z, 0.0]))
    }

    /// These of each of `nodes` back to rest, one step.
    pub fn pose_rest(&mut self, nodes: &[usize], kinds: &[Kind]) -> Result<(), AnimError> {
        let before = self.pose_serial();
        let doc = self.pose_character()?.doc;
        let gesture = self.pose_drag()?;
        let clip = self.anim_doc_mut(doc)?;
        for &node in nodes {
            for &kind in kinds {
                clip.replace_keys(node, kind, Vec::new(), Some(gesture)).map_err(AnimError::Refused)?;
            }
        }
        let name = nodes.first().map_or_else(String::new, |n| self.pose_bone_name(*n));
        self.pose_title(before, format!("Reset {name}"));
        Ok(())
    }

    /// Every bone back to rest and then `values`, one step called `title`.
    pub(super) fn pose_replace(&mut self, values: &[(usize, Kind, [f32; 4])], title: String) -> Result<usize, String> {
        let before = self.pose_serial();
        let doc = self.pose_character().map_err(|e| e.to_string())?.doc;
        let clip = self.anim_doc_mut(doc).map_err(|e| e.to_string())?;
        let mut tracks = BTreeMap::new();
        let mut bones = std::collections::BTreeSet::new();
        for &(node, kind, value) in values {
            if node >= clip.nodes().len() || clip.frames() == 0 || !value.into_iter().all(f32::is_finite) {
                return Err("The pose contains an invalid bone transform".into());
            }
            let value = if kind == Kind::Rotation { unit(value) } else { value };
            tracks.insert((node, kind), vec![anim_edit::Key { frame: 0, value, interp: Default::default(), tangent: [0.0; 4] }]);
            bones.insert(node);
        }
        for (node, kind, _) in clip.channels() {
            tracks.entry((node, kind)).or_default();
        }
        let gesture = clip.begin_gesture();
        for ((node, kind), keys) in tracks {
            clip.replace_keys(node, kind, keys, Some(gesture))?;
        }
        self.pose_title(before, title);
        Ok(bones.len())
    }

    /// Keep a copy of the saved pose `name`. What the copy is called.
    pub fn pose_preset_copy(&mut self, name: &str) -> Result<String, String> {
        let mut presets = self.pose_presets()?.to_vec();
        let mut copy = presets.iter().find(|p| p.name.eq_ignore_ascii_case(name.trim())).cloned().ok_or_else(|| format!("no preset {name:?}"))?;
        let taken = |n: &str| presets.iter().any(|p| p.name.eq_ignore_ascii_case(n));
        let to = (2..).map(|n| format!("{} {n}", copy.name)).find(|n| !taken(n)).unwrap_or_default();
        copy.name.clone_from(&to);
        presets.push(copy);
        presets.sort_by_key(|p| p.name.to_lowercase());
        self.pose_presets_write(presets)?;
        Ok(to)
    }

    /// Forget the saved pose `name`.
    pub fn pose_preset_delete(&mut self, name: &str) -> Result<(), String> {
        let mut presets = self.pose_presets()?.to_vec();
        let had = presets.len();
        presets.retain(|p| !p.name.eq_ignore_ascii_case(name.trim()));
        if presets.len() == had {
            return Err(format!("no preset {name:?}"));
        }
        self.pose_presets_write(presets)
    }

    /// Run `f` on the character's clips, out of the app while it runs.
    fn with_pose_chain<T>(&mut self, f: impl FnOnce(&App, &mut PoseChain) -> Result<T, String>) -> Result<T, String> {
        let c = self.pose_character().map_err(|e| e.to_string())?;
        let (graph, own) = (c.graph, c.doc);
        let docs = self.anim_docs(graph).len();
        let kept = self.pose.chain.take();
        let had = kept.as_ref().is_some_and(|c| c.graph == graph && c.chain.is_ok());
        let kept = kept.filter(|c| {
            (c.graph, c.own, c.docs) == (graph, own, docs)
                && match &c.chain {
                    Ok(chain) => !chain.stale(self),
                    Err(why) => !is_reading(why),
                }
        });
        let mut chain = match kept {
            Some(chain) => chain,
            None => {
                // The first look has them read on a thread. After an edit
                // they are read here, so the shelf keeps its poses.
                let chain = if had { self.inline(|app| app.chain_read(graph)) } else { self.chain_read(graph) };
                // A clip laid over another holds changes, not a pose; the
                // pose itself is a document of the graph too.
                let stands = |e: &&Entry| e.kind == "base" && e.clip != Clip::Doc(own);
                let mut names = std::collections::HashSet::new();
                let clips = chain.iter().flat_map(|c| c.animations.iter())
                    .filter(|e| names.insert(e.name.clone()) && stands(e)).cloned().collect();
                PoseChain { graph, docs, own, chain, clips: Rc::new(clips), source_bones: HashMap::new() }
            }
        };
        let out = f(self, &mut chain);
        self.pose.chain = Some(chain);
        out
    }

    /// The clips whose first frame the character can stand as: its graph's
    /// and those of the graphs it inherits from.
    pub fn pose_clips(&mut self) -> Result<Rc<Vec<Entry>>, String> {
        self.with_pose_chain(|_, c| c.chain.as_ref().map(|_| c.clips.clone()).map_err(Clone::clone))
    }
}

#[cfg(all(test, feature = "native"))]
#[path = "pose_hand_tests.rs"]
mod tests;

/// The same local channels drive the thumbnail, the temporary picture and Apply.
pub(crate) struct ShelfPose {
    pub(crate) sample: Pose,
    pub(crate) unmatched: Vec<String>,
}

impl ShelfPose {
    pub(crate) fn has_keys(&self) -> bool {
        self.sample.nodes.iter().any(|n| n.has_rotation || n.has_translation)
    }
}

fn saved_pose(preset: &Preset, nodes: &[anim_edit::Node], same_character: bool) -> ShelfPose {
    let mut sample = super::anim::player::rest(nodes.len());
    let mut unmatched = Vec::new();
    for bone in &preset.nodes {
        let index = nodes.iter().position(|node| node.name.as_deref().is_some_and(|name| name.eq_ignore_ascii_case(&bone.node)));
        // Older presets address unnamed bones by their saved index. Only
        // accept that convention where the destination is also unnamed.
        let index = index.or_else(|| {
            if !same_character { return None }
            let at = bone.node.strip_prefix("node ")?.parse::<usize>().ok()?;
            nodes.get(at)?.name.is_none().then_some(at)
        });
        let Some(index) = index else {
            unmatched.push(bone.node.clone());
            continue;
        };
        let node = &mut sample.nodes[index];
        if let Some(rotation) = bone.rotation {
            node.rotation = unit(rotation);
            node.has_rotation = true;
        }
        if let Some(translation) = bone.translation {
            node.translation = translation;
            node.has_translation = true;
        }
    }
    ShelfPose { sample, unmatched }
}

fn unmatched_bones(from: &[Option<String>], to: &[Option<String>]) -> Vec<String> {
    let matching = |a: &Option<String>, b: &Option<String>| match (a, b) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => true,
    };
    // This is the index-aligned case used by the player's remap.
    if from.len() == to.len() && from.iter().zip(to).all(|(a, b)| matching(a, b)) {
        return Vec::new();
    }
    from.iter().enumerate().filter_map(|(i, name)| {
        match name {
            Some(name) if to.iter().flatten().any(|to| to.eq_ignore_ascii_case(name)) => None,
            Some(name) => Some(name.clone()),
            None => Some(format!("Bone {}", i + 1)),
        }
    }).collect()
}

fn graph_bone_names(app: &App, tag: TagId) -> Option<Vec<Option<String>>> {
    let address = app.shown_tags().tag(tag)?.address;
    let draft = app.shown_tags().draft_space()?;
    let graph = tags::anim::AnimationGraph::decode_in(&draft.bytes, draft.base, address).ok()?;
    Some(graph.nodes.iter().map(|n| n.name.resolve(&draft.strings).ok().flatten().map(str::to_owned)).collect())
}

impl App {
    pub(crate) fn pose_saved_start(&self, preset: &Preset) -> Result<ShelfPose, String> {
        let nodes = self.pose_nodes().map_err(|e| e.to_string())?;
        let same_character = self.pose_character().map_err(|e| e.to_string())?.name == preset.from;
        Ok(saved_pose(preset, nodes, same_character))
    }

    /// The clip as it stands at frame zero, without writing the pose document.
    pub(crate) fn pose_clip_start(&mut self, name: &str) -> Result<ShelfPose, String> {
        let names: Vec<_> = self.pose_nodes().map_err(|e| e.to_string())?.iter().map(|n| n.name.clone()).collect();
        self.with_pose_chain(|app, c| {
            // One that is on its way has no clips yet.
            let chain = c.chain.as_mut().map_err(|e| e.clone())?;
            let entry = c.clips.iter().find(|e| e.name == name).ok_or_else(|| format!("No clip named {name:?} can stand by itself"))?;
            let at = chain.find(name).ok_or_else(|| format!("No clip named {name:?}"))?;
            let here = chain.has(at);
            let mut read = || {
                let mut files = app.shown_raw_files()?;
                chain.sample(app, &mut files, at, 0.0, &names).map_err(|e| e.to_string())
            };
            let graph_key = u64::from(c.graph.0) << 32 | at as u64;
            let result = if here { read() } else { app.disc().read(("pose clip", graph_key), read) };
            if result.as_ref().is_err_and(|why| is_reading(why)) {
                chain.forget(at);
            }
            let mut sample = result?;
            let from = match entry.clip {
                Clip::Doc(doc) => app.anim_doc(doc).ok().map(|clip| clip.nodes().iter().map(|n| n.name.clone()).collect()),
                Clip::Retail { .. } => {
                    let names = c.source_bones.entry(entry.graph).or_insert_with(|| graph_bone_names(app, entry.graph).unwrap_or_default());
                    Some(names.clone())
                }
            };
            let unmatched = from.filter(|from: &Vec<_>| !from.is_empty()).map_or_else(Vec::new, |from| unmatched_bones(&from, &names));
            // The pose document stores rotation and translation.
            for node in &mut sample.nodes {
                node.rotation = unit(node.rotation);
                node.has_scale = false;
            }
            Ok(ShelfPose { sample, unmatched })
        })
    }

    pub(crate) fn pose_apply_start(&mut self, start: &ShelfPose, title: String) -> Result<usize, String> {
        let mut values = Vec::new();
        for (index, node) in start.sample.nodes.iter().enumerate() {
            if node.has_rotation {
                values.push((index, Kind::Rotation, node.rotation));
            }
            if node.has_translation {
                let [x, y, z] = node.translation;
                values.push((index, Kind::Translation, [x, y, z, 0.0]));
            }
        }
        self.pose_replace(&values, title)
    }

    /// Stand as clip `name` does in its first frame, one undo step.
    pub fn pose_from_clip(&mut self, name: &str) -> Result<usize, String> {
        let start = self.pose_clip_start(name)?;
        self.pose_apply_start(&start, format!("Stand as {name}"))
    }
}

#[cfg(test)]
mod shelf_tests {
    use super::*;
    use crate::app::pose::PresetNode;

    #[test]
    fn saved_pose_matches_names_and_reports_the_bones_it_skipped() {
        let nodes = [
            anim_edit::Node { name: Some("left hand".into()), parent: -1 },
            anim_edit::Node { name: None, parent: 0 },
        ];
        let bone = |node: &str| PresetNode { node: node.into(), rotation: None, translation: Some([1.0, 2.0, 3.0]) };
        let preset = Preset {
            name: "Wave".into(), from: "Marine".into(),
            nodes: vec![bone("Left Hand"), bone("helmet"), bone("node 1")],
        };
        let different_rig = saved_pose(&preset, &nodes, false);
        assert!(different_rig.sample.nodes[0].has_translation);
        assert!(!different_rig.sample.nodes[1].has_translation);
        assert_eq!(different_rig.unmatched, ["helmet", "node 1"]);
        let same_rig = saved_pose(&preset, &nodes, true);
        assert_eq!(same_rig.sample.nodes[1].translation, [1.0, 2.0, 3.0]);
        assert_eq!(same_rig.unmatched, ["helmet"]);
    }

    #[test]
    fn a_clip_reports_source_bones_missing_from_the_target() {
        let names = |names: &[&str]| names.iter().map(|name| Some((*name).to_owned())).collect::<Vec<_>>();
        let source = names(&["body", "left hand", "Helmet"]);
        assert_eq!(unmatched_bones(&source, &names(&["Left Hand", "Body", "right hand"])), ["Helmet"]);
        assert!(unmatched_bones(&source, &names(&["Body", "LEFT HAND", "helmet"])).is_empty());
    }
}
