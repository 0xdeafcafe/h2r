//! Where everything stands at one moment: every bone of every person, and
//! the props, some of them in a hand.
//!
//! ```text
//!  what they do ─> layers mixed ─> on the stage ─> bones turned by hand
//!      ─> lids, lips, jaw ─> nod ─> look ─> reach ─> props held ─> Standing
//! ```

use std::sync::Arc;

use film_stage::math::{self, Frame, Vec3};
use film_stage::{Bone, Bones, Doing, Hand, Id, Layer, Moment, Part, Person, Prop, Target, View, What};
use frame_scene::NodeMatrix;
use scenario_edit::native_view::{invert, posed_nodes, rest_nodes};
use tags::anim_sample::{NodeTransform, Pose};

use crate::wardrobe::{Clip, Thing};

const FRAMES_A_SECOND: f64 = 30.0;

/// One thing on the stage.
pub struct Standing {
    pub what: What,
    pub thing: Arc<Thing>,
    pub place: Frame,
    /// Each node on the stage.
    pub nodes: Vec<NodeMatrix>,
    /// A prop at rest is drawn as its model has it.
    pub posed: bool,
}

pub fn frame(m: &NodeMatrix) -> Frame {
    Frame { axes: [m.forward, m.left, m.up], at: m.position, scale: m.scale }
}

pub fn matrix(f: &Frame) -> NodeMatrix {
    NodeMatrix { scale: f.scale, forward: f.axes[0], left: f.axes[1], up: f.axes[2], position: f.at }
}

impl Standing {
    /// The middle of it, on the stage.
    pub fn middle(&self) -> Vec3 {
        self.place.point(middle(&self.thing))
    }

    /// The nodes as the renderer takes them: under no placement.
    pub fn own_nodes(&self) -> Option<Vec<NodeMatrix>> {
        let back = invert(&matrix(&self.place));
        self.posed.then(|| self.nodes.iter().map(|n| back.compose(n)).collect())
    }
}

fn middle(thing: &Thing) -> Vec3 {
    thing.model.bounds.map_or([0.0; 3], |b| math::mix(b.min, b.max, 0.5))
}

/// The frame of a clip at `seconds`, and how much of the frame it goes back
/// to is over it: past its last frame one that goes round blends into that.
pub fn frame_at(clip: (usize, usize), seconds: f64, round: bool) -> (f32, f32) {
    let (count, back) = (clip.0 as f64, clip.1 as f64);
    let at = (seconds.max(0.0) * FRAMES_A_SECOND).min(1e9);
    if !round {
        return (at.min(count - 1.0) as f32, 0.0);
    }
    let at = if at >= count { back + (at - count) % (count - back).max(1.0) } else { at };
    (at.min(count - 1.0) as f32, (at - (count - 1.0)).max(0.0) as f32)
}

fn sample(clip: &Clip, seconds: f64, round: bool) -> Result<(Pose, f32), String> {
    let (at, over) = frame_at((clip.frames, clip.back), seconds, round);
    let mut theirs = clip.clip.sample(at).map_err(|e| e.to_string())?;
    if over > 0.0 {
        theirs.mix(&clip.clip.sample(clip.back as f32).map_err(|e| e.to_string())?, over);
    }
    let ours = clip.nodes.iter().map(|n| n.and_then(|n| theirs.nodes.get(n).copied()).unwrap_or_default());
    Ok((Pose { nodes: ours.collect() }, at))
}

/// `thing` as `person` has it, before the head and the hands go to anything.
/// `clip` finds an animation, or says it is not there yet.
fn acted(person: &Person, thing: &Thing, clip: &mut dyn FnMut(&str) -> Option<Arc<Clip>>) -> Result<(Frame, Bones), String> {
    let mut pose = Pose { nodes: vec![NodeTransform::default(); thing.skeleton.len()] };
    let mut place = Frame::standing(person.at, person.facing, [0.0; 2], 1.0);
    for Layer { doing, weight } in &person.doing {
        let weight = weight.clamp(0.0, 1.0);
        if weight <= 0.0 {
            continue;
        }
        match doing {
            Doing::Animation { name, seconds, round, moves } => {
                let Some(clip) = clip(name) else { continue };
                let (sampled, at) = sample(&clip, *seconds, *round)?;
                if clip.overlay {
                    pose.add_overlay(&sampled, weight).map_err(|e| e.to_string())?;
                } else {
                    pose.mix(&sampled, weight);
                }
                if let Some(gone) = clip.path.get(at as usize).filter(|_| *moves) {
                    let by = [gone[0], gone[1], gone[2]].map(|v| v * weight);
                    place = place.with(&Frame::standing(by, (gone[3] * weight).to_degrees(), [0.0; 2], 1.0));
                }
            }
            Doing::Bones(bones) => {
                let mut given = Pose { nodes: vec![NodeTransform::default(); thing.skeleton.len()] };
                for bone in bones {
                    let at = thing.names.iter().position(|n| n.as_deref().is_some_and(|n| film_stage::body::plain_name(n) == film_stage::body::plain_name(&bone.bone)));
                    let Some(node) = at.and_then(|at| given.nodes.get_mut(at)) else {
                        return Err(format!("it has no bone {}", bone.bone));
                    };
                    *node = NodeTransform {
                        rotation: bone.rotation.unwrap_or(node.rotation),
                        translation: bone.translation.unwrap_or(node.translation),
                        scale: bone.scale.unwrap_or(node.scale),
                        has_rotation: bone.rotation.is_some(),
                        has_translation: bone.translation.is_some(),
                        has_scale: bone.scale.is_some(),
                    };
                }
                pose.mix(&given, weight);
            }
        }
    }
    let nodes = posed_nodes(&thing.skeleton, &pose, &matrix(&place))?;
    let rest = rest_nodes(&thing.model, &NodeMatrix::IDENTITY);
    let bones = nodes.iter().enumerate().map(|(i, node)| Bone {
        name: thing.names.get(i).cloned().flatten().unwrap_or_default(),
        parent: usize::try_from(thing.skeleton[i].parent).ok(),
        frame: frame(node),
        rest: rest.get(i).map(frame).unwrap_or_default(),
    });
    let mut bones = Bones(bones.collect(), thing.tips);
    for turned in &person.turns {
        let Some(at) = bones.named(&[&film_stage::body::plain_name(&turned.bone)]) else {
            return Err(format!("it has no bone {}", turned.bone));
        };
        bones.turn_in_parent(at, &math::quat(turned.turn));
    }
    Ok((place, bones))
}

/// The things of a moment that are there to stand, and why others are not.
pub struct Cast<'a> {
    pub moment: &'a Moment,
    pub view: View,
    pub people: Vec<(&'a Person, Arc<Thing>)>,
    pub props: Vec<(&'a Prop, Arc<Thing>)>,
}

struct Places<'a> {
    view: View,
    people: Vec<(Id, Frame, Bones)>,
    props: Vec<(&'a Prop, Vec3, Frame)>,
}

fn part(bones: &Bones, place: &Frame, part: Part) -> Vec3 {
    let of = |bone: Option<usize>| bone.map(|i| bones.0[i].frame.at);
    let found = match part {
        Part::Head => bones.face().or_else(|| of(bones.head())),
        Part::Chest => of(bones.chest()),
        Part::LeftHand => bones.holds(Hand::Left).map(|f| f.at),
        Part::RightHand => bones.holds(Hand::Right).map(|f| f.at),
        Part::Feet => bones.feet(),
    };
    found.unwrap_or(place.at)
}

impl Places<'_> {
    fn find(&self, target: &Target) -> Option<Vec3> {
        Some(match target {
            Target::At(at) => *at,
            Target::Ahead(far) => math::add(self.view.eye, math::scale(self.view.axes[0], *far)),
            Target::Camera => self.view.eye,
            Target::Person { id, part: which } => {
                let (_, place, bones) = self.people.iter().find(|p| p.0 == *id)?;
                part(bones, place, *which)
            }
            Target::Prop { id, at } => {
                let (prop, middle, frame) = self.props.iter().find(|p| p.0.id == *id)?;
                match at {
                    Some(at) if prop.held.is_none() => Frame::standing(prop.at, prop.facing, prop.tip, prop.scale).point(*at),
                    _ => frame.point(*middle),
                }
            }
        })
    }
}

/// Where a prop's model is: its lowest point on the place it stands, or at
/// the hand that has it.
fn prop_frame(prop: &Prop, thing: &Thing, hand: Option<&Frame>) -> Frame {
    let own = Frame::standing(prop.at, prop.facing, prop.tip, prop.scale);
    match hand {
        Some(hand) => Frame { scale: 1.0, ..*hand }.with(&own),
        None => {
            let foot = thing.model.bounds.map_or(0.0, |b| b.min[2]);
            own.with(&Frame { at: [0.0, 0.0, -foot], ..Frame::default() })
        }
    }
}

/// Everything in its place, what the camera is sharp on, and what could not
/// be done, in plain words. An arm that is too short points at what it
/// reaches for, and nothing is said of it.
pub struct Set {
    pub standing: Vec<Standing>,
    /// How far before the camera it is sharp.
    pub sharp: Option<f32>,
    pub cannot: Vec<String>,
    /// What a body has no part for, as a jaw under a helmet: the picture is
    /// whole, and the rest is done.
    pub without: Vec<String>,
}

pub fn stand(cast: &Cast<'_>, clip: &mut dyn FnMut(&Person, &str) -> Option<Arc<Clip>>) -> Set {
    let (mut cannot, mut without) = (Vec::new(), Vec::new());
    let mut places = Places { view: cast.view, people: Vec::new(), props: Vec::new() };
    for (person, thing) in &cast.people {
        match acted(person, thing, &mut |name| clip(person, name)) {
            Ok((place, bones)) => places.people.push((person.id, place, bones)),
            Err(why) => cannot.push(format!("{}: {why}", person.object)),
        }
    }
    let hand_of = |places: &Places<'_>, prop: &Prop| {
        let (id, hand) = prop.held?;
        places.people.iter().find(|p| p.0 == id)?.2.holds(hand)
    };
    for (prop, thing) in &cast.props {
        let hand = hand_of(&places, prop);
        places.props.push((*prop, middle(thing), prop_frame(prop, thing, hand.as_ref())));
    }
    // What everyone turns to is where it was before anyone turned, so that
    // the order of the people does not matter.
    let mut done = Vec::new();
    for (person, thing) in &cast.people {
        let Some((_, place, bones)) = places.people.iter().find(|p| p.0 == person.id) else { continue };
        let mut bones = bones.clone();
        bones.blink(person.blink);
        bones.lips(person.mouth);
        if person.mouth.open > 0.0 && !bones.open_jaw(person.mouth.open) {
            without.push(format!("{}: it has no jaw to talk with", person.object));
        }
        if let Some((expression, amount)) = person.expression
            && amount > 0.0
            && !bones.express(expression, amount)
        {
            without.push(format!("{}: it has no face to do that with", person.object));
        }
        bones.nod(person.nod);
        if let Some(look) = &person.look {
            match places.find(&look.at) {
                Some(at) => bones.look(at, look.head, look.eyes),
                None => cannot.push(format!("{}: what it looks at is not on the stage", person.object)),
            }
        }
        for reach in &person.reach {
            match places.find(&reach.to) {
                Some(to) if bones.has_arm(reach.hand) => {
                    bones.reach(reach.hand, to, reach.weight);
                }
                Some(_) => without.push(format!("{}: it has no arm to reach with", person.object)),
                None => cannot.push(format!("{}: what it reaches for is not on the stage", person.object)),
            }
        }
        done.push((person.id, *place, bones, Arc::clone(thing)));
    }
    let mut standing = Vec::new();
    for (id, place, bones, thing) in &done {
        let nodes = bones.0.iter().map(|b| matrix(&b.frame)).collect();
        standing.push(Standing { what: What::Person(*id), thing: Arc::clone(thing), place: *place, nodes, posed: true });
    }
    places.people = done.into_iter().map(|(id, place, bones, _)| (id, place, bones)).collect();
    for (prop, thing) in &cast.props {
        let hand = hand_of(&places, prop);
        if prop.held.is_some() && hand.is_none() {
            cannot.push(format!("{}: the hand that holds it is not on the stage", prop.object));
            continue;
        }
        let place = prop_frame(prop, thing, hand.as_ref());
        let nodes = rest_nodes(&thing.model, &matrix(&place));
        if let Some(held) = places.props.iter_mut().find(|p| p.0.id == prop.id) {
            held.2 = place;
        }
        standing.push(Standing { what: What::Prop(prop.id), thing: Arc::clone(thing), place, nodes, posed: false });
    }
    let focus = cast.moment.focus.as_ref();
    let sharp = focus.and_then(|f| places.find(&f.on)).map(|at| cast.view.depth(at));
    if focus.is_some() && sharp.is_none() {
        cannot.push("what the camera is sharp on is not on the stage".to_owned());
    }
    Set { standing, sharp: sharp.filter(|far| *far > 0.0), cannot, without }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_holds_its_end_or_goes_round() {
        assert_eq!(frame_at((30, 0), 0.5, false), (15.0, 0.0));
        assert_eq!(frame_at((30, 0), 9.0, false), (29.0, 0.0));
        assert_eq!(frame_at((30, 0), 1.5, true), (15.0, 0.0));
        assert_eq!(frame_at((30, 10), 1.0, true).0, 10.0, "from the frame it goes back to");
        assert_eq!(frame_at((1, 0), 5.0, true).0, 0.0);
    }

    #[test]
    fn a_frame_is_a_matrix_and_back() {
        let one = Frame::standing([1.0, 2.0, 3.0], 30.0, [10.0, 5.0], 2.0);
        assert_eq!(frame(&matrix(&one)), one);
    }
}
