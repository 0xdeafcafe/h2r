//! Feet that stay where they are put. A clip that was blended, retimed or
//! made for another body slides its feet; each run on the ground gets one
//! place, and the leg is bent to it ([`ik::solve`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use tags::anim_keys::Kind;
use tags::anim_sample::{NodeTransform, Pose};

use crate::clip::{Body, ease_over};
use crate::fit::fit;
use crate::ik::{self, Limb, add, len, scale, sub};
use crate::layers::{key_at, unkeyed};
use crate::skeleton::parent_of;
use crate::turn::{IDENTITY, conj, hamilton, unit};
use crate::{AnimDoc, Key};

/// A foot on the ground from one frame to another, both included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contact {
    pub foot: usize,
    pub from: usize,
    pub to: usize,
}

/// How high above its lowest an ankle on the ground may be, and how far it
/// may slide in a frame, both of the leg's length.
const LOW: f32 = 0.05;
const SLOW: f32 = 0.02;
/// Shorter than this is a foot passing through.
const FRAMES: usize = 3;

type Local = Vec<([f32; 4], [f32; 3])>;

/// Each frame's local turns and places on `body`.
fn worn(doc: &AnimDoc, body: &Body) -> Result<Vec<Local>, String> {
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

fn legs(doc: &AnimDoc) -> Vec<Limb> {
    let foot = |l: &Limb| {
        doc.nodes()[l.end]
            .name
            .as_deref()
            .is_some_and(|n| n.to_ascii_lowercase().contains("foot"))
    };
    ik::limbs(doc.nodes()).into_iter().filter(foot).collect()
}

/// When each foot is on the ground: near its lowest and hardly moving,
/// while the game moves the model `travel` a frame.
pub fn contacts(doc: &AnimDoc, body: &Body, travel: [f32; 3]) -> Result<Vec<Contact>, String> {
    let legs = legs(doc);
    if legs.is_empty() {
        return Err("the skeleton has no foot under a calf and a thigh".into());
    }
    let places: Vec<_> = worn(doc, body)?
        .iter()
        .map(|local| ik::world(doc.nodes(), local))
        .collect();
    let mut out = Vec::new();
    for leg in legs {
        let long = |w: &[([f32; 4], [f32; 3])]| {
            len(sub(w[leg.upper].1, w[leg.lower].1)) + len(sub(w[leg.lower].1, w[leg.end].1))
        };
        let length = places.first().map_or(0.0, |w| long(w));
        let ground: Vec<[f32; 3]> = places
            .iter()
            .enumerate()
            .map(|(f, w)| add(w[leg.end].1, scale(travel, f as f32)))
            .collect();
        let lowest = ground.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
        let low = |f: usize| ground[f][2] - lowest <= LOW * length;
        let still = |f: usize| len(sub(ground[f], ground[f - 1])) <= SLOW * length;
        let mut from = None;
        for f in 0..=ground.len() {
            let on = f < ground.len() && low(f);
            if let Some(start) = from.filter(|_| !on || !still(f)) {
                if f - start >= FRAMES {
                    out.push(Contact {
                        foot: leg.end,
                        from: start,
                        to: f - 1,
                    });
                }
                from = None;
            }
            if on && from.is_none() {
                from = Some(f);
            }
        }
    }
    Ok(out)
}

/// Hold each contact's foot at the middle of where it was, and bend its leg
/// to it. The foot keeps its turn. `ease` frames either side bring it there
/// and away.
pub(crate) fn lock(
    doc: &mut AnimDoc,
    body: &Body,
    contacts: &[Contact],
    travel: [f32; 3],
    ease: usize,
) -> Result<(), String> {
    let nodes = doc.nodes().to_vec();
    let frames = doc.frames();
    let mut local = worn(doc, body)?;
    let mut feet: BTreeMap<usize, Vec<Contact>> = BTreeMap::new();
    for c in contacts {
        feet.entry(c.foot).or_default().push(*c);
    }
    for (foot, contacts) in feet {
        let leg = ik::limb(&nodes, foot)
            .ok_or_else(|| format!("bone {foot} is not a foot under a calf and a thigh"))?;
        let place = |local: &Local, f: usize| {
            add(ik::world(&nodes, local)[foot].1, scale(travel, f as f32))
        };
        let at: Vec<[f32; 3]> = local.iter().enumerate().map(|(f, l)| place(l, f)).collect();
        // How far to move the foot at each frame, and how sure that is: a
        // frame between two footfalls goes with the nearer.
        let mut by = vec![(0.0_f32, [0.0_f32; 3]); frames];
        for c in &contacts {
            let count = (c.to - c.from + 1) as f32;
            let sum = at[c.from..=c.to]
                .iter()
                .fold([0.0; 3], |sum, p| add(sum, *p));
            let anchor = scale(sum, 1.0 / count);
            let off = |f: usize| sub(anchor, at[f]);
            for f in c.from..=c.to {
                by[f] = (1.0, off(f));
            }
            if ease == 0 {
                continue;
            }
            let ramp = ease_over(0.0, (ease + 1) as f64)?;
            for i in 1..=ease {
                let w = ramp.at((ease + 1 - i) as f64);
                let sides = [
                    c.from.checked_sub(i).map(|f| (f, off(c.from))),
                    Some((c.to + i, off(c.to))).filter(|(f, _)| *f < frames),
                ];
                for (f, off) in sides.into_iter().flatten() {
                    if by[f].0 < w {
                        by[f] = (w, scale(off, w));
                    }
                }
            }
        }
        for (f, (weight, by)) in by.iter().enumerate() {
            if *weight == 0.0 {
                continue;
            }
            let world = ik::world(&nodes, &local[f]);
            let target = add(world[foot].1, *by);
            let pole = ik::default_pole(&world, leg);
            let Some((upper, lower)) = ik::solve(&nodes, &local[f], leg, target, pole) else {
                return Err(format!("the leg of bone {foot} has no length"));
            };
            local[f][leg.upper].0 = upper;
            local[f][leg.lower].0 = lower;
            let under =
                parent_of(&nodes, foot).map_or(IDENTITY, |p| ik::world(&nodes, &local[f])[p].0);
            local[f][foot].0 = unit(hamilton(conj(under), world[foot].0));
        }
        let moved = |f: usize| by.get(f).is_some_and(|b| b.0 != 0.0);
        for bone in [leg.upper, leg.lower, foot] {
            let kind = Kind::Rotation;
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
            let was = |f: usize| crate::value_at(kind, &had, f as f32).unwrap_or(IDENTITY);
            let want: Vec<[f32; 4]> = (0..frames)
                .map(|f| match (moved(f), body.overlay) {
                    (false, _) => was(f),
                    (true, true) => hamilton(conj(rest.rotation), local[f][bone].0),
                    (true, false) => local[f][bone].0,
                })
                .collect();
            // A key on the last frame left alone keeps the shape before it.
            let mut like: BTreeMap<usize, Key> = had.iter().map(|k| (k.frame, *k)).collect();
            for f in
                (0..frames).filter(|f| !moved(*f) && (moved(f + 1) || (*f > 0 && moved(f - 1))))
            {
                like.entry(f)
                    .or_insert_with(|| key_at(kind, &had, f, f as f64, f as f64, 1.0));
            }
            let like: Vec<Key> = like.into_values().collect();
            doc.tracks
                .insert((bone, kind), Arc::new(fit(kind, &like, &want)));
        }
    }
    Ok(())
}
