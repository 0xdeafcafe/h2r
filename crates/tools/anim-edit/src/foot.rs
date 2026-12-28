//! Feet that stay where they are put. A clip that was blended, retimed or
//! made for another body slides its feet; each run on the ground gets one
//! place, and the leg is bent to it ([`ik::solve`]).

use std::collections::BTreeMap;

use tags::anim_keys::Kind;

use crate::{AnimDoc, Node};
use crate::clip::{Body, ease_over};
use crate::ik::{self, Limb, add, len, scale, sub};
use crate::rig::Joints;
use crate::worn::{Local, rekey, worn};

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

/// Whether `limb` is a leg.
pub(crate) fn is_foot(nodes: &[Node], limb: &Limb) -> bool {
    nodes[limb.end].name.as_deref().is_some_and(|n| n.to_ascii_lowercase().contains("foot"))
}

fn legs(doc: &AnimDoc) -> Vec<Limb> {
    ik::limbs(doc.nodes()).into_iter().filter(|l| is_foot(doc.nodes(), l)).collect()
}

/// A leg, how long it is, and where its foot is over the ground at each
/// frame.
struct Walked {
    foot: usize,
    length: f32,
    ground: Vec<[f32; 3]>,
}

fn walked(doc: &AnimDoc, body: &Body, travel: [f32; 3]) -> Result<Vec<Walked>, String> {
    let legs = legs(doc);
    if legs.is_empty() {
        return Err("the skeleton has no foot under a calf and a thigh".into());
    }
    let places: Vec<_> = worn(doc, body)?
        .iter()
        .map(|local| ik::world(doc.nodes(), local))
        .collect();
    let one = |leg: Limb| {
        let long = |w: &[([f32; 4], [f32; 3])]| {
            len(sub(w[leg.upper].1, w[leg.lower].1)) + len(sub(w[leg.lower].1, w[leg.end].1))
        };
        Walked {
            foot: leg.end,
            length: places.first().map_or(0.0, |w| long(w)),
            ground: places
                .iter()
                .enumerate()
                .map(|(f, w)| add(w[leg.end].1, scale(travel, f as f32)))
                .collect(),
        }
    };
    Ok(legs.into_iter().map(one).collect())
}

/// When one foot is down.
fn down(leg: &Walked) -> Vec<Contact> {
    let (length, ground) = (leg.length, &leg.ground);
    let lowest = ground.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
    let low = |f: usize| ground[f][2] - lowest <= LOW * length;
    let still = |f: usize| len(sub(ground[f], ground[f - 1])) <= SLOW * length;
    let mut out = Vec::new();
    let mut from = None;
    for f in 0..=ground.len() {
        let on = f < ground.len() && low(f);
        if let Some(start) = from.filter(|_| !on || !still(f)) {
            if f - start >= FRAMES {
                out.push(Contact {
                    foot: leg.foot,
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
    out
}

/// When each foot is on the ground: near its lowest and hardly moving,
/// while the game moves the model `travel` a frame.
pub fn contacts(doc: &AnimDoc, body: &Body, travel: [f32; 3]) -> Result<Vec<Contact>, String> {
    Ok(walked(doc, body, travel)?.iter().flat_map(down).collect())
}

/// A foot that is on the ground and yet moves over it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slide {
    pub foot: usize,
    /// Where it is furthest from where it came down, and how far.
    pub frame: usize,
    pub by: f32,
}

/// Whether the body has feet and none of them is under a calf and a thigh,
/// as an Elite's is under a third bone: nothing says when one slides.
pub fn feet_not_followed(doc: &AnimDoc) -> bool {
    let named = |n: &Node| n.name.as_deref().is_some_and(|n| n.to_ascii_lowercase().contains("foot"));
    legs(doc).is_empty() && doc.nodes().iter().any(named)
}

/// A foot down may move this much of the leg's length before it shows.
const SLIDES: f32 = 0.06;

/// The feet that slide while they are on the ground: one for each time a
/// foot is down, at its furthest. None for a body with no such leg: a
/// vehicle, or one whose feet [`feet_not_followed`] says can't be judged.
pub fn slides(doc: &AnimDoc, body: &Body, travel: [f32; 3]) -> Result<Vec<Slide>, String> {
    if legs(doc).is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for leg in walked(doc, body, travel)? {
        for c in down(&leg) {
            let far = |f: usize| len(sub(leg.ground[f], leg.ground[c.from]));
            let worst = (c.from..=c.to).max_by(|a, b| far(*a).total_cmp(&far(*b)));
            let Some(frame) = worst.filter(|f| far(*f) > SLIDES * leg.length) else {
                continue;
            };
            out.push(Slide {
                foot: c.foot,
                frame,
                by: far(frame),
            });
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
    let limits = doc.limits().clone();
    let joints = Joints {
        nodes: &nodes,
        rest: body.rest,
        limits: &limits,
    };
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
            joints
                .reach(
                    &mut local[f],
                    &[leg.upper, leg.lower, foot],
                    target,
                    Some(pole),
                )
                .map_err(|_| format!("the leg of bone {foot} has no length"))?;
        }
        let moved = |f: usize| by.get(f).is_some_and(|b| b.0 != 0.0);
        for bone in [leg.upper, leg.lower, foot] {
            rekey(doc, body, bone, Kind::Rotation, &local, &moved);
        }
    }
    Ok(())
}
