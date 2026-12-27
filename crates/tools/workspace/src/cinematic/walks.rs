//! The animations a cinematic's actors go their ways by, and talk with: at
//! each tick the poses its Body track has there, mixed as the timeline mixes
//! them, with the mouth its Face track has laid over them and the first bone
//! put where the way is. Where the actor stands, what the animations move it
//! by themselves is kept: the way has the say only where there is one.
use std::collections::BTreeMap;

use anim_edit::{AnimDoc, Node};
use cine_edit::walk::{Step, Walk};
use map::{FourCC, TagId};
use tags::anim_keys::{Kind, Tolerance, lerp, reduce};
use tags::anim_move;
use tags::anim_sample::{NodeTransform, Pose, hamilton};

use crate::animation::alone::{self, Found};
use crate::animation::face::{Character, Mouth};
use crate::build::Cx;

const JMAD: FourCC = FourCC(*b"jmad");

/// A walk ready to go in a map.
pub(super) struct Made {
    pub graph: String,
    /// The graph whose skeleton it moves.
    like: TagId,
    doc: AnimDoc,
    /// What it moves the actor by.
    moves: Vec<anim_move::Step>,
}

/// The animations of `walks`, made of the map's own. `unit` is the character
/// of an object by its name. Everything that stands in the way is named at
/// once.
pub(super) fn made(
    cx: &Cx<'_>,
    walks: &[Walk],
    unit: impl Fn(&str) -> Option<TagId>,
) -> Result<Vec<Made>, Vec<String>> {
    // Each is read once, however many walks take from it.
    let mut read: BTreeMap<(&str, &str), Option<Found>> = BTreeMap::new();
    let mut problems = Vec::new();
    for play in walks.iter().flat_map(|w| &w.plays) {
        let key = (play.graph.as_str(), play.animation.as_str());
        if read.contains_key(&key) {
            continue;
        }
        let found = found(cx, key.0, key.1);
        read.insert(key, found.map_err(|why| problems.push(why)).ok());
    }
    let mut characters: BTreeMap<&str, Option<Character>> = BTreeMap::new();
    for object in walks.iter().filter_map(|w| w.face.as_deref()) {
        if characters.contains_key(object) {
            continue;
        }
        let found = unit(object).ok_or_else(|| "the map has nobody by that name".to_owned());
        let found = found.and_then(|id| Character::read(cx, id));
        if let Err(why) = &found {
            problems.push(format!("the mouth of {object}: {why}"));
        }
        characters.insert(object, found.ok());
    }
    let mut out = Vec::new();
    for walk in walks {
        let clips: Option<Vec<&Found>> = walk
            .plays
            .iter()
            .map(|p| {
                read.get(&(p.graph.as_str(), p.animation.as_str()))?
                    .as_ref()
            })
            .collect();
        // What isn't there has been named already.
        let Some(clips) = clips else { continue };
        let face = match &walk.face {
            None => None,
            Some(object) => match characters.get(object.as_str()) {
                Some(Some(face)) => Some(face),
                _ => continue,
            },
        };
        match make(cx, walk, &clips, face) {
            Ok(made) => out.push(made),
            Err(why) => problems.push(format!("{}: {why}", walk.graph)),
        }
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        problems.sort();
        problems.dedup();
        Err(problems)
    }
}

pub(super) fn install(cx: &mut Cx<'_>, made: &[Made]) -> Result<(), String> {
    for walk in made {
        alone::install(cx, &walk.graph, walk.like, &walk.doc, &walk.moves)?;
    }
    Ok(())
}

fn found(cx: &Cx<'_>, graph: &str, animation: &str) -> Result<Found, String> {
    let id = cx
        .find(&Cx::key(JMAD, graph))
        .ok_or_else(|| format!("no animation graph {graph:?}"))?;
    alone::find(cx, id, animation)
        .map_err(|why| format!("the animation {animation:?} in {graph}: {why}"))?
        .ok_or_else(|| format!("no animation {animation:?} in {graph}"))
}

fn make(
    cx: &Cx<'_>,
    walk: &Walk,
    clips: &[&Found],
    face: Option<&Character>,
) -> Result<Made, String> {
    let play = walk.plays.first().ok_or("it is made of nothing")?;
    let like = cx
        .find(&Cx::key(JMAD, &play.graph))
        .ok_or("its graph left the map")?;
    let nodes = alone::nodes(cx, like)?;
    let mouth = face.map(|f| f.on(&nodes)).transpose()?;
    let poses = bake(walk, clips, &nodes, mouth.as_ref())?;
    let moves = if walk.stands {
        travel(walk, clips)
    } else {
        Vec::new()
    };
    let keys = reduce(&poses, Tolerance::DEFAULT);
    Ok(Made {
        graph: walk.graph.clone(),
        like,
        doc: AnimDoc::from_reduced(Walk::ANIMATION.to_owned(), nodes, keys)?,
        moves,
    })
}

/// A pose for each step, of the skeleton `nodes`.
fn bake(
    walk: &Walk,
    clips: &[&Found],
    nodes: &[Node],
    mouth: Option<&Mouth>,
) -> Result<Vec<Pose>, String> {
    // Each clip's own place for a node, by its name.
    let places: Vec<Vec<Option<usize>>> = clips
        .iter()
        .map(|c| {
            let place = |n: &Node| c.nodes.iter().position(|o| o.name == n.name);
            nodes.iter().map(place).collect()
        })
        .collect();
    // Where the actor is when each of the Body track's clips starts: the
    // game stands it where the first bone of the last one got to. `got` is
    // that, of the clip on top at the step before.
    let mut stands: BTreeMap<usize, [f32; 2]> = BTreeMap::new();
    let mut got = [0.0; 2];
    let mut now = got;
    let mut poses = Vec::with_capacity(walk.steps.len());
    for step in &walk.steps {
        let mut pose = vec![NodeTransform::default(); nodes.len()];
        for p in &step.poses {
            let mut sampled = sample(clips[p.play], walk.plays[p.play].looped, p.frame)?;
            if walk.stands {
                let from = *stands.entry(p.clip).or_insert(got);
                let first = clips[p.play].nodes.iter().position(|n| n.parent < 0);
                if let Some(first) = first {
                    let [x, y, _] = &mut sampled.nodes[first].translation;
                    (*x, *y) = (*x + from[0], *y + from[1]);
                    now = [*x, *y];
                }
            }
            for (to, place) in pose.iter_mut().zip(&places[p.play]) {
                if let Some(at) = place {
                    mix(to, &sampled.nodes[*at], p.weight as f32);
                }
            }
        }
        got = now;
        poses.push(Pose { nodes: pose });
    }
    hold(&mut poses, nodes.len());

    for (pose, step) in poses.iter_mut().zip(&walk.steps) {
        if let Some(mouth) = mouth {
            mouth.over(pose, &step.mouth)?;
        }
        for (to, node) in pose.nodes.iter_mut().zip(nodes) {
            if node.parent < 0 {
                if !to.has_rotation || !to.has_translation {
                    let name = node.name.as_deref().unwrap_or_default();
                    return Err(format!("its animations don't move the first bone {name:?}"));
                }
                put(to, step);
            }
        }
    }
    // Two ways to write one turn: each frame's is the one near the last's.
    for i in 1..poses.len() {
        let (before, after) = poses.split_at_mut(i);
        for (a, b) in before[i - 1].nodes.iter().zip(&mut after[0].nodes) {
            let dot: f32 = a.rotation.iter().zip(&b.rotation).map(|(x, y)| x * y).sum();
            if dot < 0.0 {
                b.rotation = b.rotation.map(|v| -v);
            }
        }
    }
    Ok(poses)
}

/// A clip at a frame. Past the end a looped one goes on from where it loops
/// to, and another stays at its last.
fn sample(from: &Found, looped: bool, frame: f64) -> Result<Pose, String> {
    let (count, back) = (from.clip.frame_count() as f64, from.loops_from as f64);
    let frame = if looped && frame >= count {
        back + (frame - count) % (count - back)
    } else {
        frame
    };
    let mut pose = from.clip.sample(frame as f32).map_err(|e| e.to_string())?;
    let over = frame - (count - 1.0);
    if looped && over > 0.0 {
        let next = from.clip.sample(back as f32).map_err(|e| e.to_string())?;
        for (to, next) in pose.nodes.iter_mut().zip(&next.nodes) {
            mix(to, next, over as f32);
        }
    }
    Ok(pose)
}

/// What the animations of `walk` move the actor by at each step, mixed as
/// their poses are.
fn travel(walk: &Walk, clips: &[&Found]) -> Vec<anim_move::Step> {
    let frame = |step: usize, clip: usize| {
        let poses = &walk.steps.get(step)?.poses;
        poses.iter().find(|p| p.clip == clip).map(|p| p.frame)
    };
    let step = |i: usize| {
        let mut by = [0.0; 4];
        for p in &walk.steps[i].poses {
            // One that is not there at the next step goes on as it did.
            let next = frame(i + 1, p.clip).unwrap_or_else(|| {
                let before = i.checked_sub(1).and_then(|i| frame(i, p.clip));
                p.frame + before.map_or(1.0, |before| p.frame - before)
            });
            let own = moved(clips[p.play], walk.plays[p.play].looped, p.frame, next);
            for (by, own) in by.iter_mut().zip(own) {
                *by += (own - *by) * p.weight as f32;
            }
        }
        by
    };
    (0..walk.steps.len()).map(step).collect()
}

/// What a clip moves its object by from one frame to another, as the object
/// faces at the first. Past the end a looped one goes on, and another stays
/// where it is.
fn moved(from: &Found, looped: bool, frame: f64, to: f64) -> anim_move::Step {
    let count = from.clip.frame_count();
    let mut by = [0.0; 4];
    let mut at = frame;
    while !from.moves.is_empty() && at < to {
        let n = at as usize;
        let n = match looped {
            true if n >= count => from.loops_from + (n - count) % (count - from.loops_from),
            false if n + 1 >= count => break,
            _ => n,
        };
        let next = (at.floor() + 1.0).min(to);
        let part = from.moves[n].map(|v| v * (next - at) as f32);
        by = anim_move::after(by, part);
        at = next;
    }
    by
}

/// `t` of `from` over `to`, for the channels `from` has.
fn mix(to: &mut NodeTransform, from: &NodeTransform, t: f32) {
    let over = |kind: Kind, has: bool, a: [f32; 4], b: [f32; 4]| {
        if has && t < 1.0 {
            lerp(kind, a, b, t)
        } else {
            b
        }
    };
    let wide = |[x, y, z]: [f32; 3]| [x, y, z, 0.0];
    if from.has_rotation {
        to.rotation = over(Kind::Rotation, to.has_rotation, to.rotation, from.rotation);
        to.has_rotation = true;
    }
    if from.has_translation {
        let [x, y, z, _] = over(
            Kind::Translation,
            to.has_translation,
            wide(to.translation),
            wide(from.translation),
        );
        to.translation = [x, y, z];
        to.has_translation = true;
    }
    if from.has_scale {
        let one = |v: f32| [v, 0.0, 0.0, 0.0];
        to.scale = over(Kind::Scale, to.has_scale, one(to.scale), one(from.scale))[0];
        to.has_scale = true;
    }
}

/// Gives a channel only some of the poses have the value it had last, or the
/// first it gets: one animation needn't move what another does.
fn hold(poses: &mut [Pose], nodes: usize) {
    let mut held = vec![NodeTransform::default(); nodes];
    for pose in poses.iter().rev() {
        for (held, node) in held.iter_mut().zip(&pose.nodes) {
            mix(held, node, 1.0);
        }
    }
    for pose in poses {
        for (held, node) in held.iter_mut().zip(&mut pose.nodes) {
            mix(held, node, 1.0);
            *node = *held;
        }
    }
}

/// Puts a bone that hangs from nothing where the way is.
fn put(node: &mut NodeTransform, step: &Step) {
    let (sin, cos) = step.yaw.sin_cos();
    let [x, y, z] = node.translation.map(f64::from);
    let turned = [cos * x - sin * y, sin * x + cos * y, z];
    node.translation = std::array::from_fn(|i| (turned[i] + step.position[i]) as f32);
    let (sin, cos) = (step.yaw / 2.0).sin_cos();
    let turned = hamilton([0.0, 0.0, sin as f32, cos as f32], node.rotation);
    let length = turned.iter().map(|v| v * v).sum::<f32>().sqrt();
    node.rotation = turned.map(|v| v / length);
}
