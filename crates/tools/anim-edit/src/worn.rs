//! A clip as a body wears it: every frame's turns and places, and the way
//! back from them to keys.

use std::collections::BTreeMap;
use std::sync::Arc;

use tags::anim_keys::Kind;
use tags::anim_sample::{NodeTransform, Pose};

use crate::clip::Body;
use crate::fit::fit;
use crate::layers::{key_at, unkeyed};
use crate::turn::{conj, hamilton};
use crate::{AnimDoc, Key};

/// One frame's local turn and place, by bone.
pub(crate) type Local = Vec<([f32; 4], [f32; 3])>;

/// Each frame's local turns and places on `body`.
pub(crate) fn worn(doc: &AnimDoc, body: &Body) -> Result<Vec<Local>, String> {
    let bad = |err: tags::Error| err.to_string();
    let rest = Pose {
        nodes: vec![NodeTransform::default(); body.rest.len()],
    }
    .merged(body.rest)
    .map_err(bad)?;
    let one = |f: usize| -> Result<Local, String> {
        let sample = doc.sample(f as f32);
        let pose = if body.overlay {
            let mut pose = rest.clone();
            pose.add_overlay(&sample, 1.0).map_err(bad)?;
            pose
        } else {
            sample.merged(body.rest).map_err(bad)?
        };
        Ok(pose
            .nodes
            .iter()
            .map(|n| (n.rotation, n.translation))
            .collect())
    };
    (0..doc.frames()).map(one).collect()
}

/// Key what `local` shows of `bone` at the frames that `moved`. The rest
/// play as they did.
pub(crate) fn rekey(
    doc: &mut AnimDoc,
    body: &Body,
    bone: usize,
    kind: Kind,
    local: &[Local],
    moved: &dyn Fn(usize) -> bool,
) {
    let frames = doc.frames();
    let rest = &body.rest[bone];
    let mut had = doc.keys(bone, kind).to_vec();
    if had.is_empty() {
        let value = unkeyed(kind, (!body.overlay).then_some(rest));
        had.push(Key {
            frame: 0,
            value,
            interp: crate::Interp::Linear,
            tangent: [0.0; 4],
        });
    }
    let shown = |f: usize| {
        let (turn, at) = local[f][bone];
        match (kind, body.overlay) {
            (Kind::Rotation, false) => turn,
            (Kind::Rotation, true) => hamilton(conj(rest.rotation), turn),
            (_, false) => [at[0], at[1], at[2], 0.0],
            (_, true) => {
                let by: [f32; 3] = std::array::from_fn(|k| at[k] - rest.translation[k]);
                [by[0], by[1], by[2], 0.0]
            }
        }
    };
    let was = |f: usize| crate::value_at(kind, &had, f as f32).unwrap_or(had[0].value);
    let want: Vec<[f32; 4]> = (0..frames)
        .map(|f| if moved(f) { shown(f) } else { was(f) })
        .collect();
    // A key on the last frame left alone keeps the shape before it.
    let mut like: BTreeMap<usize, Key> = had.iter().map(|k| (k.frame, *k)).collect();
    let beside = |f: usize| (f + 1 < frames && moved(f + 1)) || (f > 0 && moved(f - 1));
    for f in (0..frames).filter(|f| !moved(*f) && beside(*f)) {
        like.entry(f)
            .or_insert_with(|| key_at(kind, &had, f, f as f64, f as f64, 1.0));
    }
    let like: Vec<Key> = like.into_values().collect();
    doc.tracks
        .insert((bone, kind), Arc::new(fit(kind, &like, &want)));
}
