//! Rig and pose authoring on an animation document: the skeleton as a
//! searchable tree, the value a channel holds at a frame (its keys, or the
//! rest it falls back to), keying a pose in one undo step, key edits over a
//! frame range, and whether a document is saved. The Animation window
//! (`ui/anim`) and the agent API (`anim.nodes`, `anim.key_pose`,
//! `anim.keys`, the `status` of `anim.read {doc}`) share these, so the
//! window and an agent make the same document
//! (docs/apps/studio/animation-editor.md).

use std::collections::BTreeSet;

use anim_edit::{AnimDoc, Key, Node};
use tags::anim_keys::Kind;
use tags::anim_sample::NodeDefault;

use super::super::model_defaults;
use super::{AnimError, App};

/// Which nodes the skeleton lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NodeFilter {
    #[default]
    All,
    /// Nodes with a key on any channel.
    Keyed,
    /// Nodes with a channel that changes (two keys or more).
    Moving,
}

impl NodeFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::Keyed, Self::Moving];

    pub fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Keyed => "keyed",
            Self::Moving => "moving",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.name() == name)
    }

    fn keeps(self, keys: [usize; 3]) -> bool {
        match self {
            Self::All => true,
            Self::Keyed => keys.iter().any(|&k| k > 0),
            Self::Moving => keys.iter().any(|&k| k > 1),
        }
    }
}

/// One row of the skeleton list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkeletonRow {
    pub node: usize,
    /// Steps below its root.
    pub depth: usize,
    pub label: String,
    pub children: bool,
    /// Keys per channel: rotation, translation, scale.
    pub keys: [usize; 3],
    /// False for an ancestor listed only so a match below it reads in
    /// place.
    pub matched: bool,
}

/// A node's name, or `node <index>` for an unnamed one.
pub fn node_label(nodes: &[Node], node: usize) -> String {
    nodes
        .get(node)
        .and_then(|n| n.name.clone())
        .unwrap_or_else(|| format!("node {node}"))
}

/// A node's parent where the link names another node of the skeleton.
pub fn parent_of(nodes: &[Node], node: usize) -> Option<usize> {
    usize::try_from(nodes.get(node)?.parent)
        .ok()
        .filter(|&p| p < nodes.len() && p != node)
}

/// The skeleton depth first, children in index order, with each node's
/// depth. A node whose parent link is out of range is a root; nodes on a
/// parent cycle, which no root reaches, follow as roots of their own.
pub fn tree_order(nodes: &[Node]) -> Vec<(usize, usize)> {
    let n = nodes.len();
    let mut children = vec![Vec::new(); n];
    let mut roots = Vec::new();
    for i in 0..n {
        match parent_of(nodes, i) {
            Some(p) => children[p].push(i),
            None => roots.push(i),
        }
    }
    let mut out = Vec::with_capacity(n);
    let mut seen = vec![false; n];
    let visit = |root: usize, out: &mut Vec<(usize, usize)>, seen: &mut [bool]| {
        let mut stack = vec![(root, 0)];
        while let Some((i, depth)) = stack.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            out.push((i, depth));
            stack.extend(children[i].iter().rev().map(|&c| (c, depth + 1)));
        }
    };
    for root in roots {
        visit(root, &mut out, &mut seen[..]);
    }
    for i in 0..n {
        if !seen[i] {
            visit(i, &mut out, &mut seen[..]);
        }
    }
    out
}

/// `root` and every node below it, in tree order: what Key branch keys.
pub fn branch(nodes: &[Node], root: usize) -> Vec<usize> {
    let order = tree_order(nodes);
    let Some(start) = order.iter().position(|&(n, _)| n == root) else {
        return Vec::new();
    };
    let depth = order[start].1;
    std::iter::once(root)
        .chain(
            order[start + 1..]
                .iter()
                .take_while(|&&(_, d)| d > depth)
                .map(|&(n, _)| n),
        )
        .collect()
}

/// Every word of the query is in the label (any case), or a word is the
/// node's index (`7` or `#7`).
fn matches_query(label: &str, node: usize, words: &[String]) -> bool {
    let label = label.to_lowercase();
    let index = node.to_string();
    words
        .iter()
        .all(|w| label.contains(w.as_str()) || w.trim_start_matches('#') == index)
}

fn key_counts(doc: &AnimDoc, node: usize) -> [usize; 3] {
    Kind::ALL.map(|kind| doc.keys(node, kind).len())
}

/// The skeleton list. With no query and the `All` filter it is the whole
/// tree, a collapsed node's descendants hidden. A query or filter lists
/// the nodes that pass with their ancestors (`matched` false), ignoring
/// collapse, so a match always shows.
pub fn skeleton_rows(
    doc: &AnimDoc,
    query: &str,
    filter: NodeFilter,
    collapsed: &BTreeSet<usize>,
) -> Vec<SkeletonRow> {
    let nodes = doc.nodes();
    let order = tree_order(nodes);
    let mut children = vec![false; nodes.len()];
    for i in 0..nodes.len() {
        if let Some(p) = parent_of(nodes, i) {
            children[p] = true;
        }
    }
    let row = |node: usize, depth: usize, matched: bool| SkeletonRow {
        node,
        depth,
        label: node_label(nodes, node),
        children: children[node],
        keys: key_counts(doc, node),
        matched,
    };
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() && filter == NodeFilter::All {
        let mut rows = Vec::with_capacity(order.len());
        let mut hide_below = None;
        for (node, depth) in order {
            if let Some(d) = hide_below {
                if depth > d {
                    continue;
                }
                hide_below = None;
            }
            rows.push(row(node, depth, true));
            if children[node] && collapsed.contains(&node) {
                hide_below = Some(depth);
            }
        }
        return rows;
    }
    let mut keep = vec![false; nodes.len()];
    let mut matched = vec![false; nodes.len()];
    for i in 0..nodes.len() {
        if !(filter.keeps(key_counts(doc, i)) && matches_query(&node_label(nodes, i), i, &words)) {
            continue;
        }
        matched[i] = true;
        let mut at = Some(i);
        while let Some(a) = at {
            if std::mem::replace(&mut keep[a], true) {
                break;
            }
            at = parent_of(nodes, a);
        }
    }
    order
        .into_iter()
        .filter(|&(node, _)| keep[node])
        .map(|(node, depth)| row(node, depth, matched[node]))
        .collect()
}

/// The value a channel adds nothing with: identity rotation, zero
/// translation, unit scale.
pub fn identity(kind: Kind) -> [f32; 4] {
    let mut value = [0.0; 4];
    match kind {
        Kind::Rotation => value[3] = 1.0,
        Kind::Scale => value[0] = 1.0,
        Kind::Translation => {}
    }
    value
}

/// A rest node's value for one channel, in the key's layout.
pub fn rest_value(kind: Kind, rest: &NodeDefault) -> [f32; 4] {
    match kind {
        Kind::Rotation => rest.rotation,
        Kind::Translation => {
            let [x, y, z] = rest.translation;
            [x, y, z, 0.0]
        }
        Kind::Scale => [rest.scale, 0.0, 0.0, 0.0],
    }
}

/// Where a channel's value at a frame comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueFrom {
    /// The channel's keys (interpolated between them).
    Keys,
    /// An overlay channel without keys adds nothing.
    Identity,
    /// A base channel without keys: the model's rest pose.
    Rest,
    /// A base channel without keys and no model to rest it: the clip's
    /// own channel, as `anim.pose` answers without a model.
    NoModel,
}

impl ValueFrom {
    pub fn name(self) -> &'static str {
        match self {
            Self::Keys => "keys",
            Self::Identity => "identity",
            Self::Rest => "rest",
            Self::NoModel => "no_model",
        }
    }
}

/// The value channel `kind` of `node` holds at `frame` in the document's
/// own (local, for an overlay delta) coordinates, and where it comes from.
pub fn channel_value(
    doc: &AnimDoc,
    node: usize,
    kind: Kind,
    frame: f32,
    overlay: bool,
    rest: Option<&[NodeDefault]>,
) -> ([f32; 4], ValueFrom) {
    if let Some(value) = doc.value_at(node, kind, frame) {
        return (value, ValueFrom::Keys);
    }
    if overlay {
        return (identity(kind), ValueFrom::Identity);
    }
    match rest.and_then(|r| r.get(node)) {
        Some(rest) => (rest_value(kind, rest), ValueFrom::Rest),
        None => (identity(kind), ValueFrom::NoModel),
    }
}

/// The values to key a pose at `frame` with: each listed node's listed
/// channels, as [`channel_value`] gives them.
pub fn pose_values(
    doc: &AnimDoc,
    frame: usize,
    nodes: &[usize],
    kinds: &[Kind],
    overlay: bool,
    rest: Option<&[NodeDefault]>,
) -> Vec<(usize, Kind, [f32; 4])> {
    let mut out = Vec::with_capacity(nodes.len() * kinds.len());
    for &node in nodes {
        for &kind in kinds {
            let (value, _) = channel_value(doc, node, kind, frame as f32, overlay, rest);
            out.push((node, kind, value));
        }
    }
    out
}

/// The keyed channels of `nodes` at `frame`: what Copy pose holds.
pub fn copy_pose(doc: &AnimDoc, frame: usize, nodes: &[usize]) -> Vec<(usize, Kind, [f32; 4])> {
    let mut out = Vec::new();
    for &node in nodes {
        for kind in Kind::ALL {
            if let Some(value) = doc.value_at(node, kind, frame as f32) {
                out.push((node, kind, value));
            }
        }
    }
    out
}

fn check_track(doc: &AnimDoc, node: usize) -> Result<(), String> {
    if node >= doc.nodes().len() {
        return Err(format!("no node {node} of {}", doc.nodes().len()));
    }
    Ok(())
}

fn check_frame(doc: &AnimDoc, frame: usize) -> Result<(), String> {
    if frame >= doc.frames() {
        return Err(format!("no frame {frame} of {}", doc.frames()));
    }
    Ok(())
}

/// Key every value at `frame` as one undo step; how many keys changed.
/// Everything is checked before the first write, so a refusal leaves the
/// document as it was.
pub fn key_values(
    doc: &mut AnimDoc,
    frame: usize,
    values: &[(usize, Kind, [f32; 4])],
) -> Result<usize, String> {
    check_frame(doc, frame)?;
    for &(node, kind, value) in values {
        check_track(doc, node)?;
        let used = &value[..kind.width()];
        if !used.iter().all(|v| v.is_finite()) {
            return Err(format!(
                "node {node} {}: the value is not finite",
                kind.name()
            ));
        }
        if kind == Kind::Rotation && used.iter().map(|v| v * v).sum::<f32>() < 1e-12 {
            return Err(format!("node {node} rotation: a zero quaternion"));
        }
    }
    let gesture = doc.begin_gesture();
    let mut changed = 0;
    for &(node, kind, value) in values {
        if doc.set_key_during_gesture(node, kind, frame, value, None, Some(gesture))? {
            changed += 1;
        }
    }
    Ok(changed)
}

/// A key edit over the frames `from..=to` of some tracks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RangeEdit {
    /// Remove the keys in the range.
    Delete,
    /// Move the keys in the range by this many frames; a moved key
    /// replaces one already on its new frame.
    Shift(i64),
    /// Copy the keys in the range so the range starts at `to`; a copy
    /// replaces a key already on its frame.
    Copy { to: usize },
}

/// Apply `edit` to every track as one undo step; how many keys it
/// removed, moved or wrote. A key leaving the clip refuses the whole
/// edit before anything changes.
pub fn edit_range(
    doc: &mut AnimDoc,
    tracks: &[(usize, Kind)],
    from: usize,
    to: usize,
    edit: RangeEdit,
) -> Result<usize, String> {
    if from > to {
        return Err(format!("the range {from}..{to} is backwards"));
    }
    check_frame(doc, to)?;
    let frames = doc.frames() as i64;
    let mut planned = Vec::with_capacity(tracks.len());
    let mut count = 0;
    for &(node, kind) in tracks {
        check_track(doc, node)?;
        let keys = doc.keys(node, kind);
        let inside = |k: &&Key| (from..=to).contains(&k.frame);
        let next: Vec<Key> = match edit {
            RangeEdit::Delete => {
                count += keys.iter().filter(inside).count();
                keys.iter().filter(|k| !inside(k)).copied().collect()
            }
            RangeEdit::Shift(_) | RangeEdit::Copy { .. } => {
                let (by, keep_source) = match edit {
                    RangeEdit::Shift(by) => (by, false),
                    RangeEdit::Copy { to: at } => (at as i64 - from as i64, true),
                    RangeEdit::Delete => unreachable!(),
                };
                let mut moved = Vec::new();
                for key in keys.iter().filter(inside) {
                    let frame = key.frame as i64 + by;
                    if !(0..frames).contains(&frame) {
                        return Err(format!(
                            "frame {} would move to {frame}, outside the clip's 0..{}",
                            key.frame,
                            frames - 1
                        ));
                    }
                    moved.push(Key {
                        frame: frame as usize,
                        ..*key
                    });
                }
                count += moved.len();
                let mut next: Vec<Key> = keys
                    .iter()
                    .filter(|k| keep_source || !inside(k))
                    .filter(|k| moved.iter().all(|m| m.frame != k.frame))
                    .copied()
                    .collect();
                next.extend(moved);
                next.sort_unstable_by_key(|k| k.frame);
                next
            }
        };
        planned.push((node, kind, next));
    }
    let gesture = doc.begin_gesture();
    for (node, kind, keys) in planned {
        doc.replace_keys(node, kind, keys, Some(gesture))?;
    }
    Ok(count)
}

/// Every channel of `nodes` (all nodes when `None`) and `kinds`.
pub fn tracks(doc: &AnimDoc, nodes: Option<&[usize]>, kinds: &[Kind]) -> Vec<(usize, Kind)> {
    let all: Vec<usize> = (0..doc.nodes().len()).collect();
    let nodes = nodes.unwrap_or(&all);
    nodes
        .iter()
        .flat_map(|&node| kinds.iter().map(move |&kind| (node, kind)))
        .collect()
}

/// A document's last save: where, and at which revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedMark {
    pub package: String,
    /// The package-relative `.anim.yaml` path.
    pub source: String,
    pub revision: u64,
}

/// What a document is against the package: the editor states it beside
/// the clip so a preview is never taken for a save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocStatus {
    /// It stands for one of the graph's own clips (a save replaces it).
    pub source_clip: bool,
    /// Changed since it opened or since its last save.
    pub edited: bool,
    pub saved: Option<SavedMark>,
}

impl DocStatus {
    /// Its keys are what the package holds.
    pub fn in_package(&self) -> bool {
        self.saved.is_some() && !self.edited
    }

    pub fn state(&self) -> &'static str {
        match (&self.saved, self.edited, self.source_clip) {
            (Some(_), false, _) => "saved",
            (Some(_), true, _) => "edited_since_save",
            (None, false, true) => "source",
            (None, true, true) => "edited",
            (None, _, false) => "new",
        }
    }

    /// One line for the window.
    pub fn text(&self) -> String {
        match (&self.saved, self.edited, self.source_clip) {
            (Some(m), false, _) => format!("Saved · {} · {}", m.package, m.source),
            (Some(m), true, _) => {
                format!("Edited since saved · {} holds the older keys", m.package)
            }
            (None, false, true) => {
                "Source clip · a preview: edits stay in this session until saved".to_owned()
            }
            (None, true, true) => "Edited · in this session only, not saved".to_owned(),
            (None, _, false) => "New clip · in this session only, not saved".to_owned(),
        }
    }
}

/// A pose keyed by [`App::anim_key_pose`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyedPose {
    pub keys: usize,
    pub revision: u64,
    /// The model whose rest filled unkeyed base channels, if one did.
    pub rest: Option<String>,
}

impl App {
    /// Whether the document is an overlay (its keys are deltas).
    pub fn anim_doc_overlay(&self, doc: u64) -> Result<bool, AnimError> {
        Ok(self.anim_document(doc)?.summary.kind == "overlay")
    }

    /// The rest pose the selected model gives the document's skeleton, and
    /// the model's name; `None` when no model of the map uses the graph.
    pub fn anim_rest(
        &mut self,
        doc: u64,
        model: Option<&str>,
    ) -> Result<Option<(String, Vec<NodeDefault>)>, AnimError> {
        let tag = self.anim_doc_tag(doc)?;
        self.ensure_anim(tag)?;
        let nodes = self.anim_doc(doc)?.nodes().len();
        let loaded = self.anim.loaded.as_ref().expect("loaded");
        let Some(i) = loaded.pick_model(model)? else {
            return Ok(None);
        };
        let (user, piece) = &loaded.models[i];
        let piece = piece
            .as_deref()
            .map_err(|e| AnimError::Refused(format!("{}: {e}", user.name)))?;
        let rest = model_defaults(piece);
        if rest.len() != nodes {
            return Err(AnimError::Refused(format!(
                "{}: the document has {nodes} nodes, the render model {}",
                user.name,
                rest.len()
            )));
        }
        Ok(Some((user.name.clone(), rest)))
    }

    /// Key `kinds` of `nodes` (every node when `None`) at `frame` with the
    /// values they hold there, one undo step: a keyed channel keeps its
    /// interpolated value (so the pose is pinned), an unkeyed one takes the
    /// rest it shows (identity for an overlay, the model's rest for a base
    /// clip). The model's rest is read only when an unkeyed base channel
    /// needs it.
    pub fn anim_key_pose(
        &mut self,
        doc: u64,
        frame: usize,
        nodes: Option<&[usize]>,
        kinds: &[Kind],
        model: Option<&str>,
    ) -> Result<KeyedPose, AnimError> {
        let overlay = self.anim_doc_overlay(doc)?;
        let wanted = tracks(self.anim_doc(doc)?, nodes, kinds);
        let clip = self.anim_doc(doc)?;
        let needs_rest = !overlay
            && wanted
                .iter()
                .any(|&(node, kind)| node < clip.nodes().len() && clip.keys(node, kind).is_empty());
        let rest = if needs_rest {
            self.anim_rest(doc, model)?
        } else {
            None
        };
        let clip = self.anim_doc_mut(doc)?;
        let values: Vec<_> = wanted
            .iter()
            .map(|&(node, kind)| {
                let rest = rest.as_ref().map(|r| r.1.as_slice());
                let (value, _) = channel_value(&*clip, node, kind, frame as f32, overlay, rest);
                (node, kind, value)
            })
            .collect();
        let keys = key_values(clip, frame, &values).map_err(AnimError::Refused)?;
        Ok(KeyedPose {
            keys,
            revision: clip.revision(),
            rest: rest.map(|r| r.0),
        })
    }

    /// The document's state against the package ([`DocStatus`]).
    pub fn anim_doc_status(&self, doc: u64) -> Result<DocStatus, AnimError> {
        let entry = self.anim_document(doc)?;
        let saved = self.anim.saved.get(&doc).cloned();
        let revision = entry.clip.revision();
        let edited = match &saved {
            Some(mark) => mark.revision != revision,
            None => revision != 0,
        };
        Ok(DocStatus {
            source_clip: entry.retail_index.is_some(),
            edited,
            saved,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(name: &str, parent: i16) -> Node {
        Node {
            name: Some(name.to_owned()),
            parent,
        }
    }

    /// pelvis ─┬─ spine ── head
    ///         └─ l_thigh ── l_foot
    /// plus an unnamed node whose parent is out of range.
    fn biped() -> AnimDoc {
        AnimDoc::new(
            "invented".to_owned(),
            10,
            vec![
                node("pelvis", -1),
                node("spine", 0),
                node("l_thigh", 0),
                node("head", 1),
                node("l_foot", 2),
                Node {
                    name: None,
                    parent: 40,
                },
            ],
        )
        .unwrap()
    }

    fn labels(rows: &[SkeletonRow]) -> Vec<(&str, usize, bool)> {
        rows.iter()
            .map(|r| (r.label.as_str(), r.depth, r.matched))
            .collect()
    }

    #[test]
    fn the_tree_is_depth_first_and_a_cycle_still_lists() {
        let doc = biped();
        assert_eq!(
            tree_order(doc.nodes()),
            [(0, 0), (1, 1), (3, 2), (2, 1), (4, 2), (5, 0)]
        );
        assert_eq!(branch(doc.nodes(), 2), [2, 4]);
        assert_eq!(branch(doc.nodes(), 0), [0, 1, 3, 2, 4]);
        assert!(branch(doc.nodes(), 9).is_empty());
        let cycle = [node("a", 1), node("b", 0)];
        let order = tree_order(&cycle);
        assert_eq!(order.len(), 2, "{order:?}");
    }

    #[test]
    fn a_search_keeps_ancestors_dim_and_ignores_collapse() {
        let doc = biped();
        let collapsed = BTreeSet::from([0]);
        let rows = skeleton_rows(&doc, "FOOT", NodeFilter::All, &collapsed);
        assert_eq!(
            labels(&rows),
            [
                ("pelvis", 0, false),
                ("l_thigh", 1, false),
                ("l_foot", 2, true)
            ]
        );
        let rows = skeleton_rows(&doc, "#5", NodeFilter::All, &collapsed);
        assert_eq!(labels(&rows), [("node 5", 0, true)]);
        let rows = skeleton_rows(&doc, "l_ foot", NodeFilter::All, &collapsed);
        assert_eq!(rows.last().unwrap().label, "l_foot");
        assert!(skeleton_rows(&doc, "tail", NodeFilter::All, &collapsed).is_empty());
    }

    #[test]
    fn collapse_hides_descendants_only() {
        let doc = biped();
        let rows = skeleton_rows(&doc, "", NodeFilter::All, &BTreeSet::from([1]));
        assert_eq!(
            rows.iter().map(|r| r.node).collect::<Vec<_>>(),
            [0, 1, 2, 4, 5]
        );
        assert!(rows[1].children && !rows[3].children);
    }

    #[test]
    fn the_filter_lists_keyed_and_moving_nodes() {
        let mut doc = biped();
        doc.set_key(4, Kind::Translation, 0, [0.0; 4], None)
            .unwrap();
        doc.set_key(3, Kind::Rotation, 0, [0.0, 0.0, 0.0, 1.0], None)
            .unwrap();
        doc.set_key(3, Kind::Rotation, 5, [0.0, 0.0, 1.0, 0.0], None)
            .unwrap();
        let keyed = skeleton_rows(&doc, "", NodeFilter::Keyed, &BTreeSet::new());
        let matched: Vec<_> = keyed.iter().filter(|r| r.matched).map(|r| r.node).collect();
        assert_eq!(matched, [3, 4]);
        let moving = skeleton_rows(&doc, "", NodeFilter::Moving, &BTreeSet::new());
        assert_eq!(
            labels(&moving),
            [("pelvis", 0, false), ("spine", 1, false), ("head", 2, true)]
        );
        assert_eq!(moving[2].keys, [2, 0, 0]);
        assert_eq!(NodeFilter::parse("moving"), Some(NodeFilter::Moving));
        assert_eq!(NodeFilter::parse("loud"), None);
    }

    #[test]
    fn an_unkeyed_channel_shows_its_rest_identity_or_no_model() {
        let mut doc = biped();
        let rest: Vec<_> = (0..6)
            .map(|i| NodeDefault {
                parent: -1,
                rotation: [0.0, 0.0, 0.0, 1.0],
                translation: [i as f32, 0.0, 0.0],
                scale: 2.0,
            })
            .collect();
        let at = |doc: &AnimDoc, overlay, rest| {
            channel_value(doc, 4, Kind::Translation, 3.0, overlay, rest)
        };
        assert_eq!(
            at(&doc, false, Some(&rest[..])),
            ([4.0, 0.0, 0.0, 0.0], ValueFrom::Rest)
        );
        assert_eq!(
            at(&doc, true, Some(&rest[..])),
            ([0.0; 4], ValueFrom::Identity)
        );
        assert_eq!(at(&doc, false, None), ([0.0; 4], ValueFrom::NoModel));
        doc.set_key(4, Kind::Translation, 0, [0.0; 4], None)
            .unwrap();
        doc.set_key(4, Kind::Translation, 6, [6.0, 0.0, 0.0, 0.0], None)
            .unwrap();
        assert_eq!(
            at(&doc, false, Some(&rest[..])),
            ([3.0, 0.0, 0.0, 0.0], ValueFrom::Keys)
        );
        let values = pose_values(&doc, 3, &[4], &[Kind::Scale], false, Some(&rest[..]));
        assert_eq!(values, [(4, Kind::Scale, [2.0, 0.0, 0.0, 0.0])]);
    }

    #[test]
    fn keying_a_pose_is_one_undo_step_and_a_bad_value_writes_nothing() {
        let mut doc = biped();
        let values = pose_values(&doc, 2, &[0, 1, 2], &Kind::ALL, true, None);
        assert_eq!(key_values(&mut doc, 2, &values), Ok(9));
        assert_eq!(copy_pose(&doc, 2, &[0, 1, 2]).len(), 9);
        assert!(doc.undo());
        assert!(!doc.can_undo());
        assert!(copy_pose(&doc, 2, &[0, 1, 2]).is_empty());

        let revision = doc.revision();
        let bad = [
            (0, Kind::Translation, [1.0, 0.0, 0.0, 0.0]),
            (1, Kind::Rotation, [0.0; 4]),
        ];
        assert!(key_values(&mut doc, 2, &bad).is_err());
        assert!(key_values(&mut doc, 10, &bad[..1]).is_err());
        assert!(key_values(&mut doc, 0, &[(9, Kind::Scale, [1.0; 4])]).is_err());
        assert_eq!(doc.revision(), revision);
    }

    fn frames(doc: &AnimDoc, node: usize, kind: Kind) -> Vec<usize> {
        doc.keys(node, kind).iter().map(|k| k.frame).collect()
    }

    #[test]
    fn range_edits_shift_copy_and_delete_across_tracks_in_one_step() {
        let mut doc = biped();
        for frame in [0, 2, 4, 6] {
            let x = frame as f32;
            doc.set_key(0, Kind::Translation, frame, [x, 0.0, 0.0, 0.0], None)
                .unwrap();
            doc.set_key(1, Kind::Scale, frame, [1.0 + x, 0.0, 0.0, 0.0], None)
                .unwrap();
        }
        let both = [(0, Kind::Translation), (1, Kind::Scale)];
        let undo_depth = |doc: &mut AnimDoc| {
            let mut n = 0;
            while doc.undo() {
                n += 1;
            }
            while doc.redo() {}
            n
        };
        let before = undo_depth(&mut doc);

        // A shift onto frame 6 replaces the key that was there.
        assert_eq!(
            edit_range(&mut doc, &both, 2, 4, RangeEdit::Shift(2)),
            Ok(4)
        );
        assert_eq!(frames(&doc, 0, Kind::Translation), [0, 4, 6]);
        assert_eq!(
            doc.value_at(0, Kind::Translation, 6.0),
            Some([4.0, 0.0, 0.0, 0.0])
        );
        assert_eq!(undo_depth(&mut doc), before + 1);

        // A copy keeps the source and writes over the target frames.
        assert_eq!(
            edit_range(&mut doc, &both, 0, 0, RangeEdit::Copy { to: 9 }),
            Ok(2)
        );
        assert_eq!(frames(&doc, 1, Kind::Scale), [0, 4, 6, 9]);
        assert_eq!(
            doc.value_at(1, Kind::Scale, 9.0),
            Some([1.0, 0.0, 0.0, 0.0])
        );

        // Leaving the clip refuses everything.
        let revision = doc.revision();
        assert!(edit_range(&mut doc, &both, 4, 9, RangeEdit::Shift(1)).is_err());
        assert!(edit_range(&mut doc, &both, 6, 9, RangeEdit::Copy { to: 7 }).is_err());
        assert!(edit_range(&mut doc, &both, 5, 4, RangeEdit::Delete).is_err());
        assert_eq!(doc.revision(), revision);

        assert_eq!(edit_range(&mut doc, &both, 4, 6, RangeEdit::Delete), Ok(4));
        assert_eq!(frames(&doc, 0, Kind::Translation), [0, 9]);
        assert_eq!(
            tracks(&doc, Some(&[2][..]), &[Kind::Scale]),
            [(2, Kind::Scale)]
        );
        assert_eq!(tracks(&doc, None, &Kind::ALL).len(), 18);
    }

    #[test]
    fn the_status_never_calls_a_preview_saved() {
        let mark = SavedMark {
            package: "mine".to_owned(),
            source: "anims/wave.anim.yaml".to_owned(),
            revision: 4,
        };
        let status = |source_clip, edited, saved: Option<SavedMark>| DocStatus {
            source_clip,
            edited,
            saved,
        };
        assert_eq!(status(true, false, None).state(), "source");
        assert!(status(true, false, None).text().contains("preview"));
        assert_eq!(status(true, true, None).state(), "edited");
        assert_eq!(status(false, false, None).state(), "new");
        assert!(status(false, false, Some(mark.clone())).in_package());
        assert!(
            status(false, false, Some(mark.clone()))
                .text()
                .contains("anims/wave.anim.yaml")
        );
        assert!(!status(false, true, Some(mark.clone())).in_package());
        assert_eq!(status(false, true, Some(mark)).state(), "edited_since_save");
    }
}
