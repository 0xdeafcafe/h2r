//! Left for right. Bones are paired by a side word in their names, and a
//! mirrored bone takes its source's turn and move from rest, reflected
//! across the model's y = 0 plane, on its own rest.

use std::collections::HashMap;
use std::sync::Arc;

use tags::anim_keys::Kind;
use tags::anim_sample::NodeDefault;

use crate::skeleton::{parent_of, tree_order};
use crate::turn::{IDENTITY, conj, hamilton, rotate, unit};
use crate::{Key, Node, Tracks};

/// Whether `word` names a side, and which: `Some(true)` for left.
pub fn side_of(word: &str) -> Option<bool> {
    match word.to_ascii_lowercase().as_str() {
        "l" | "left" | "lf" => Some(true),
        "r" | "right" | "rt" => Some(false),
        _ => None,
    }
}

/// `word` for the other side, in the same case.
fn swap_side(word: &str, left: bool) -> String {
    let other = match (word.to_ascii_lowercase().as_str(), left) {
        ("l", _) => "r",
        ("r", _) => "l",
        ("lf", _) => "rt",
        ("rt", _) => "lf",
        (_, true) => "right",
        (_, false) => "left",
    };
    if word.chars().all(|c| c.is_ascii_uppercase()) {
        other.to_ascii_uppercase()
    } else if word.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
        let mut s = other.to_owned();
        s[..1].make_ascii_uppercase();
        s
    } else {
        other.to_owned()
    }
}

/// The name of the bone on the other side: the first side word of `name`
/// (words split at spaces, `_`, `-` and `.`) swapped, or a leading
/// `left`/`right` run into the next word (`LeftArm`). `None` for a bone
/// with no side.
pub fn opposite_name(name: &str) -> Option<String> {
    let mut start = 0;
    for (i, c) in name.char_indices().chain(std::iter::once((name.len(), ' '))) {
        if matches!(c, ' ' | '_' | '-' | '.') {
            let word = &name[start..i];
            if let Some(left) = side_of(word) {
                return Some(format!("{}{}{}", &name[..start], swap_side(word, left), &name[i..]));
            }
            // A side run into its word: `LeftArm`, `rightHand`.
            for (prefix, left) in [("left", true), ("right", false)] {
                if word.len() > prefix.len() && word.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(prefix)) {
                    let swapped = swap_side(&word[..prefix.len()], left);
                    return Some(format!("{}{}{}{}", &name[..start], swapped, &word[prefix.len()..], &name[i..]));
                }
            }
            start = i + c.len_utf8();
        }
    }
    None
}

/// The bone on the other side of `node`: the node named [`opposite_name`]
/// (any case). `None` for a bone with no side or no partner.
pub fn opposite(nodes: &[Node], node: usize) -> Option<usize> {
    let want = opposite_name(nodes.get(node)?.name.as_deref()?)?;
    nodes
        .iter()
        .position(|n| n.name.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(&want)))
        .filter(|&o| o != node)
}

/// The turn `q` seen in a mirror across the y = 0 plane.
fn reflect([x, y, z, w]: [f32; 4]) -> [f32; 4] {
    [-x, y, -z, w]
}

/// Each node's model-space rotation from its local ones, parents first.
fn world_rotations(nodes: &[Node], local: impl Fn(usize) -> [f32; 4]) -> Vec<[f32; 4]> {
    let mut world = vec![IDENTITY; nodes.len()];
    for (i, _) in tree_order(nodes) {
        world[i] = match parent_of(nodes, i) {
            Some(p) => unit(hamilton(world[p], local(i))),
            None => local(i),
        };
    }
    world
}

/// The keys that mirror a pose: for each `(target, source)` of `pairs`,
/// the target's rotation and translation so that it is the source's turn
/// and move from rest, reflected across the model's y = 0 plane, on the
/// target's own rest. `local` holds every node's current local rotation
/// and translation; `rest` the model's rest. Nodes are walked parents
/// first, so a mirrored parent carries its children as they were.
pub fn mirror_values(
    nodes: &[Node],
    rest: &[NodeDefault],
    local: &[([f32; 4], [f32; 3])],
    pairs: &[(usize, usize)],
) -> Vec<(usize, Kind, [f32; 4])> {
    let n = nodes.len().min(rest.len()).min(local.len());
    if n < nodes.len() {
        return Vec::new();
    }
    let current = world_rotations(nodes, |i| local[i].0);
    let at_rest = world_rotations(nodes, |i| rest[i].rotation);
    let source: HashMap<usize, usize> = pairs.iter().copied().filter(|&(t, s)| t < n && s < n).collect();
    let mut placed = vec![IDENTITY; n];
    let mut out = Vec::new();
    for (i, _) in tree_order(nodes) {
        let parent = parent_of(nodes, i).map(|p| placed[p]);
        let Some(&s) = source.get(&i) else {
            placed[i] = parent.map_or(local[i].0, |p| unit(hamilton(p, local[i].0)));
            continue;
        };
        // The source's turn from rest, in the model frame, reflected.
        let turn = unit(hamilton(current[s], conj(at_rest[s])));
        let world = unit(hamilton(reflect(turn), at_rest[i]));
        let rotation = parent.map_or(world, |p| unit(hamilton(conj(p), world)));
        // The source's move from rest, in the model frame, reflected, in
        // the target's new parent frame.
        let from = parent_of(nodes, s).map_or(IDENTITY, |p| current[p]);
        let moved = rotate(from, std::array::from_fn(|k| local[s].1[k] - rest[s].translation[k]));
        let back = rotate(conj(parent.unwrap_or(IDENTITY)), [moved[0], -moved[1], moved[2]]);
        let t: [f32; 3] = std::array::from_fn(|k| rest[i].translation[k] + back[k]);
        placed[i] = world;
        out.push((i, Kind::Rotation, rotation));
        out.push((i, Kind::Translation, [t[0], t[1], t[2], 0.0]));
    }
    out
}

/// `tracks` for the other side, key for key: each bone's go to its opposite
/// ([`whole_pairs`]). It is [`mirror_values`] over every frame. With every
/// bone mirrored, its parents' turns drop out and what is left is one
/// rigid change of each value from rest, so slopes go through it too and
/// the clip keeps its keys. `overlay` tracks hold changes from rest.
pub(crate) fn mirror_tracks(nodes: &[Node], rest: &[NodeDefault], overlay: bool, tracks: &Tracks) -> Tracks {
    let at_rest = world_rotations(nodes, |i| rest[i].rotation);
    let above = |i: usize| parent_of(nodes, i).map_or(IDENTITY, |p| at_rest[p]);
    let mut out = Tracks::new();
    for (&(from, kind), keys) in tracks {
        let to = opposite(nodes, from).unwrap_or(from);
        let turn = |q: [f32; 4]| {
            let q = if overlay { hamilton(rest[from].rotation, q) } else { q };
            let seen = reflect(hamilton(hamilton(above(from), q), conj(at_rest[from])));
            let q = hamilton(hamilton(conj(above(to)), seen), at_rest[to]);
            if overlay { hamilton(conj(rest[to].rotation), q) } else { q }
        };
        let shift = |v: [f32; 4]| {
            let [x, y, z] = rotate(above(from), [v[0], v[1], v[2]]);
            let [x, y, z] = rotate(conj(above(to)), [x, -y, z]);
            [x, y, z, 0.0]
        };
        let moved = |v: [f32; 4]| {
            if overlay {
                return shift(v);
            }
            let [x, y, z, _] = shift(std::array::from_fn(|k| if k < 3 { v[k] - rest[from].translation[k] } else { 0.0 }));
            let to = rest[to].translation;
            [to[0] + x, to[1] + y, to[2] + z, 0.0]
        };
        let keys = keys.iter().map(|k| match kind {
            Kind::Rotation => Key { value: unit(turn(k.value)), tangent: turn(k.tangent), ..*k },
            Kind::Translation => Key { value: moved(k.value), tangent: shift(k.tangent), ..*k },
            Kind::Scale => *k,
        });
        // Two bones with one opposite between them: the first keeps it.
        out.entry((to, kind)).or_insert_with(|| Arc::new(keys.collect()));
    }
    out
}

/// The pairs that mirror a whole pose: every bone takes its opposite's
/// (a bone with no side, its own).
pub fn whole_pairs(nodes: &[Node]) -> Vec<(usize, usize)> {
    (0..nodes.len()).map(|i| (i, opposite(nodes, i).unwrap_or(i))).collect()
}
