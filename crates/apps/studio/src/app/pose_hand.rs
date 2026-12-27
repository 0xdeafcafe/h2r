//! What a drag, a typed turn and a pose from a clip do to the character on
//! the Rig screen (docs/apps/studio/design/rig.md): each is one step of
//! Undo, however long the drag, and with **Mirror** the other side of the
//! character does the same in that step.

use std::rc::Rc;

use anim_edit::Gesture;
use map::TagId;
use tags::anim_keys::Kind;
use tags::anim_sample::hamilton;

use super::App;
use super::anim::AnimError;
use super::anim::player::{Chain, Clip, Entry};
use super::pose::{Space, conj, mirror_values, opposite, unit};

/// The clips of the character's graphs, read once for each change of them.
pub(super) struct PoseChain {
    graph: TagId,
    /// How many documents the graph had.
    docs: usize,
    chain: Result<Chain, String>,
    clips: Rc<Vec<Entry>>,
}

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

    /// Turn `node` by `degrees` about `axis` (0 x, 1 y, 2 z), of its own or
    /// of the scene, one step; with `both`, its other side the same way.
    pub fn pose_turn_by(&mut self, node: usize, axis: usize, degrees: f32, space: Space, both: bool) -> Result<(), AnimError> {
        let (local, _) = self.pose_local(node)?;
        let (s, c) = (degrees.to_radians() * 0.5).sin_cos();
        let mut turn = [0.0, 0.0, 0.0, c];
        turn[axis.min(2)] = s;
        let to = match space {
            Space::Local => hamilton(local, turn),
            Space::World => {
                // Turned in the scene, then seen from its parent again.
                let now = self.pose_world()?[node].0;
                let above = hamilton(now, conj(local));
                hamilton(conj(above), hamilton(turn, now))
            }
        };
        let gesture = self.pose_drag()?;
        self.pose_put(node, Kind::Rotation, to, gesture)?;
        if both {
            self.pose_across(&[node], gesture)?;
        }
        Ok(())
    }

    /// Every bone back to rest and then `values`, one step called `title`.
    /// How many bones it posed.
    pub(super) fn pose_replace(&mut self, values: &[(usize, Kind, [f32; 4])], title: String) -> Result<usize, String> {
        let before = self.pose_serial();
        let doc = self.pose_character().map_err(|e| e.to_string())?.doc;
        let clip = self.anim_doc_mut(doc).map_err(|e| e.to_string())?;
        // One gesture: the clear and the keys undo together.
        let gesture = clip.begin_gesture();
        let keyed: Vec<(usize, Kind)> = clip.channels().map(|(n, k, _)| (n, k)).collect();
        for (n, k) in keyed {
            clip.replace_keys(n, k, Vec::new(), Some(gesture))?;
        }
        let mut bones: Vec<usize> = Vec::new();
        for &(node, kind, value) in values {
            clip.set_key_during_gesture(node, kind, 0, value, None, Some(gesture))?;
            if !bones.contains(&node) {
                bones.push(node);
            }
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
        let kept = kept.filter(|c| (c.graph, c.docs) == (graph, docs) && !c.chain.as_ref().is_ok_and(|c| c.stale(self)));
        let mut chain = match kept {
            Some(chain) => chain,
            None => {
                let chain = Chain::read(self, graph).map_err(|e| e.to_string());
                // A clip laid over another holds changes, not a pose; the
                // pose itself is a document of the graph too.
                let stands = |e: &&Entry| e.kind == "base" && e.clip != Clip::Doc(own);
                let clips = chain.iter().flat_map(|c| c.animations.iter()).filter(stands).cloned().collect();
                PoseChain { graph, docs, chain, clips: Rc::new(clips) }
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

    /// Stand as clip `name` does in its first frame, one step. How many
    /// bones it posed.
    pub fn pose_from_clip(&mut self, name: &str) -> Result<usize, String> {
        let names: Vec<Option<String>> = self.pose_nodes().map_err(|e| e.to_string())?.iter().map(|n| n.name.clone()).collect();
        let mut files = self.shown_raw_files()?;
        let pose = self.with_pose_chain(|app, c| {
            if !c.clips.iter().any(|e| e.name == name) {
                return Err(format!("its graph has no clip {name:?} that stands by itself"));
            }
            let chain = c.chain.as_mut().map_err(|e| e.clone())?;
            let at = chain.find(name).ok_or_else(|| format!("no clip {name:?}"))?;
            chain.sample(app, &mut files, at, 0.0, &names).map_err(|e| e.to_string())
        })?;
        let mut values = Vec::new();
        for (node, n) in pose.nodes.iter().enumerate() {
            if n.has_rotation {
                values.push((node, Kind::Rotation, unit(n.rotation)));
            }
            if n.has_translation {
                let [x, y, z] = n.translation;
                values.push((node, Kind::Translation, [x, y, z, 0.0]));
            }
        }
        self.pose_replace(&values, format!("Stand as {name}"))
    }
}

#[cfg(test)]
#[path = "pose_hand_tests.rs"]
mod tests;
