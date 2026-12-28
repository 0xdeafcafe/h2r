//! The person's movement on the character: live, a frame at a time, and a
//! whole take, worked out beside the page.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::Arc;

use mocap::{Bone, Clean, Frame, Guess, Joint, Live, Map, Pose, Skeleton, Solved};
use mocap_desk::Fit;
use scenario_edit::geometry::Camera;
use tags::anim_sample::{NodeTransform, Pose as Sample};

use super::{SEEN, Show, Step};
use crate::app::App;
use crate::app::anim::{FacePose, PoseModel};

/// How many ways of cleaning a take are kept: as it is, and as the camera saw
/// it.
const SOLVED: usize = 3;
/// How much of a new fit is taken up in a frame, live.
const EASE: f32 = 0.35;

/// The character's bones, and which joint of a person each stands for.
#[derive(Debug)]
pub(crate) struct Rig {
    /// The graph's document and the object: another character has others.
    of: (u64, u32),
    pub skeleton: Skeleton,
    pub map: Map,
}

/// What a take was worked out from.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    of: (u64, u32),
    take: u32,
    clean: Clean,
}

#[derive(Default)]
pub(crate) struct Motion {
    rig: Option<Arc<Rig>>,
    live: Option<((u64, u32), Live)>,
    /// As he is now, while a camera is on.
    pose: Option<Pose>,
    /// Another number for every pose.
    mark: u64,
    /// The last few that were worked out, the newest last.
    solved: Vec<(Key, Arc<Solved>)>,
    /// What is being worked out.
    waits: Option<(Key, Receiver<Solved>)>,
    fit: Option<Fit>,
}

impl Motion {
    /// The camera is off.
    pub fn still(&mut self) {
        (self.live, self.pose, self.fit) = (None, None, None);
        self.mark += 1;
    }

    /// He does what the person does in `frame`.
    pub fn follow(&mut self, rig: &Rig, frame: &Frame, height: Option<f32>) {
        if self.live.as_ref().is_none_or(|(of, _)| *of != rig.of) {
            self.live = Some((rig.of, Live::new(rig.skeleton.clone(), rig.map.clone())));
        }
        if let Some((_, live)) = &mut self.live {
            if let Some(height) = height {
                live.set_height(height);
            }
            self.pose = Some(live.step(frame));
            self.mark += 1;
        }
    }

    /// Take what was worked out.
    pub fn collect(&mut self) {
        let Some((_, waits)) = &self.waits else { return };
        match waits.try_recv() {
            Ok(solved) => {
                if let Some((key, _)) = self.waits.take() {
                    self.worked_out(key, Arc::new(solved));
                }
            }
            Err(TryRecvError::Empty) => crate::perf::keep_drawing("motion capture takes"),
            Err(TryRecvError::Disconnected) => self.waits = None,
        }
    }

    fn worked_out(&mut self, key: Key, solved: Arc<Solved>) {
        self.solved.retain(|(k, _)| *k != key);
        self.solved.push((key, solved));
        let over = self.solved.len().saturating_sub(SOLVED);
        self.solved.drain(..over);
        self.mark += 1;
    }

    /// The last fit, part of the way to `next`.
    pub fn eased(&mut self, next: Option<Fit>, at_once: bool) -> Option<Fit> {
        self.fit = match (self.fit, next) {
            (Some(was), Some(next)) if !at_once => Some(was.eased(next, EASE)),
            (_, Some(next)) => Some(next),
            // A blink of the camera leaves him where he stands.
            (was, None) => was,
        };
        self.fit
    }

    pub fn working(&self) -> bool {
        self.waits.is_some()
    }
}

/// `pose` as the character's own skeleton has it.
pub(super) fn sample(rig: &Rig, root: [f32; 3], rotations: &[[f32; 4]]) -> Sample {
    let first = rig.skeleton.bones.iter().position(|b| b.parent.is_none());
    let nodes = rig.skeleton.bones.iter().enumerate().map(|(n, bone)| {
        let add = if Some(n) == first { root } else { [0.0; 3] };
        NodeTransform {
            rotation: rotations.get(n).copied().unwrap_or(bone.rotation),
            translation: std::array::from_fn(|k| bone.translation[k] + add[k]),
            scale: 1.0,
            has_rotation: true,
            has_translation: true,
            has_scale: false,
        }
    });
    Sample { nodes: nodes.collect() }
}

/// How far a joint is moved to see which way that goes in a picture.
const SMALL: f32 = 0.01;
/// The game's own unit in metres, for a body with no legs to measure.
const UNIT: f32 = 3.048;

/// How many metres of the person one unit of his is: as their legs are to
/// his.
fn metres_in(rig: &Rig, frame: Option<&Frame>) -> f32 {
    let bone = |joint: Joint| {
        let (_, bone) = rig.map.bones.iter().find(|(j, _)| **j == joint)?;
        let [x, y, z] = rig.skeleton.bones.get(*bone)?.translation;
        Some((x * x + y * y + z * z).sqrt())
    };
    let theirs = |a: Joint, b: Joint| {
        let frame = frame?;
        let (a, b) = (frame.joints[a as usize], frame.joints[b as usize]);
        Some((0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt())
    };
    let legs = [(Joint::LeftHip, Joint::LeftKnee, Joint::LeftAnkle), (Joint::RightHip, Joint::RightKnee, Joint::RightAnkle)];
    let shares = legs.into_iter().filter_map(|(hip, knee, ankle)| {
        let (his, their) = (bone(knee)? + bone(ankle)?, theirs(hip, knee)? + theirs(knee, ankle)?);
        (his > 1e-3 && their > 0.1).then(|| their / his)
    });
    let shares: Vec<f32> = shares.collect();
    if shares.is_empty() { UNIT } else { shares.iter().sum::<f32>() / shares.len() as f32 }
}

/// The least step in space that is one across a picture, and one down it,
/// where `slope` is how far each axis goes there. None where a picture sees
/// no way to step.
fn across([x, y]: [[f32; 3]; 2]) -> Option<[[f32; 3]; 2]> {
    let dot = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| a[k] * b[k]).sum::<f32>();
    let (xx, xy, yy) = (dot(x, x), dot(x, y), dot(y, y));
    let whole = xx * yy - xy * xy;
    if !whole.is_finite() || whole.abs() < 1e-9 {
        return None;
    }
    let mix = |a: f32, b: f32| std::array::from_fn(|k| (a * x[k] + b * y[k]) / whole);
    Some([mix(yy, -xy), mix(-xy, xx)])
}

/// The two joints at the ends of each line that is drawn.
pub(crate) const LINES: [(Joint, Joint); 15] = [
    (Joint::Root, Joint::Spine),
    (Joint::Spine, Joint::CenterShoulder),
    (Joint::CenterShoulder, Joint::CenterHead),
    (Joint::CenterShoulder, Joint::LeftShoulder),
    (Joint::LeftShoulder, Joint::LeftElbow),
    (Joint::LeftElbow, Joint::LeftWrist),
    (Joint::CenterShoulder, Joint::RightShoulder),
    (Joint::RightShoulder, Joint::RightElbow),
    (Joint::RightElbow, Joint::RightWrist),
    (Joint::Root, Joint::LeftHip),
    (Joint::LeftHip, Joint::LeftKnee),
    (Joint::LeftKnee, Joint::LeftAnkle),
    (Joint::Root, Joint::RightHip),
    (Joint::RightHip, Joint::RightKnee),
    (Joint::RightKnee, Joint::RightAnkle),
];

/// Where each joint of his is in a picture of `camera`, 0 to 1.
pub(crate) type Places = [Option<[f32; 2]>; mocap::JOINTS];

impl App {
    /// The bones of who is on the page, matched to a person's joints.
    pub(crate) fn mocap_rig(&mut self) -> Result<Arc<Rig>, String> {
        let c = self.pose_character().map_err(|_| "Choose who you become first".to_owned())?;
        let of = (c.doc, c.object.0);
        if let Some(rig) = self.mocap.motion.rig.as_ref().filter(|r| r.of == of) {
            return Ok(rig.clone());
        }
        let nodes = self.anim_doc(c.doc).map_err(|e| e.to_string())?.nodes();
        if nodes.len() != c.rest.len() {
            return Err("His bones and his model do not agree".to_owned());
        }
        let bones = nodes.iter().zip(&c.rest).map(|(node, rest)| Bone {
            name: node.name.clone().unwrap_or_default(),
            parent: usize::try_from(node.parent).ok(),
            rotation: rest.rotation,
            translation: rest.translation,
        });
        let skeleton = Skeleton { bones: bones.collect() };
        let map = Map::guess(&skeleton);
        let rig = Arc::new(Rig { of, skeleton, map });
        self.mocap.motion.rig = Some(rig.clone());
        Ok(rig)
    }

    /// The take in front on the character's bones, worked out beside the
    /// page: while a change is worked out, the last one that was.
    pub(crate) fn mocap_solved(&mut self) -> Option<Arc<Solved>> {
        let clean = self.mocap.clean()?.clone();
        self.mocap_solved_as(clean)
    }

    /// The same as the camera saw it: nothing smoothed, no foot held and
    /// nothing put right.
    fn mocap_as_seen(&mut self) -> Option<Arc<Solved>> {
        let clean = self.mocap.clean()?;
        let raw = Clean {
            smooth_body: 0.0,
            smooth_arms: 0.0,
            smooth_head: 0.0,
            keep_snap: false,
            plants: Some(Vec::new()),
            looping: false,
            limit_bends: false,
            keep_arms_out: false,
            fixes: Vec::new(),
            settled: Vec::new(),
            ..clean.clone()
        };
        self.mocap_solved_as(raw)
    }

    fn mocap_solved_as(&mut self, clean: Clean) -> Option<Arc<Solved>> {
        let rig = self.mocap_rig().ok()?;
        let taken = self.mocap.taken()?.clone();
        let key = Key { of: rig.of, take: taken.id, clean };
        let motion = &mut self.mocap.motion;
        if let Some((_, solved)) = motion.solved.iter().find(|(k, _)| *k == key) {
            return Some(solved.clone());
        }
        // A page has one thread.
        if !cfg!(feature = "native") {
            let solved = Arc::new(mocap::solve(&taken.take, &key.clean, &rig.skeleton, &rig.map));
            motion.worked_out(key, solved.clone());
            return Some(solved);
        }
        if motion.waits.is_none() {
            let (send, waits) = channel();
            let (take, clean) = (taken.take, key.clean.clone());
            let made = std::thread::Builder::new().name("motion capture".into()).spawn(move || {
                // Nobody waits for it when the page was closed.
                let _ = send.send(mocap::solve(&take, &clean, &rig.skeleton, &rig.map));
            });
            if made.is_ok() {
                motion.waits = Some((key.clone(), waits));
            }
        }
        // The last one of the same take, and of the same kind.
        let raw = |k: &Key| k.clean.smooth_body == 0.0 && k.clean.smooth_arms == 0.0 && !k.clean.limit_bends;
        let same = |k: &Key| k.of == key.of && k.take == key.take && raw(k) == raw(&key);
        motion.solved.iter().rev().find(|(k, _)| same(k)).map(|(_, s)| s.clone())
    }

    /// The same now, however long it takes: what is written into a package
    /// has every change in it.
    pub(crate) fn mocap_solved_now(&mut self) -> Result<Arc<Solved>, String> {
        let rig = self.mocap_rig()?;
        let taken = self.mocap.taken().cloned().ok_or("Record a take first")?;
        let clean = self.mocap.clean().cloned().ok_or("Record a take first")?;
        let key = Key { of: rig.of, take: taken.id, clean };
        if let Some((_, solved)) = self.mocap.motion.solved.iter().find(|(k, _)| *k == key) {
            return Ok(solved.clone());
        }
        let solved = Arc::new(mocap::solve(&taken.take, &key.clean, &rig.skeleton, &rig.map));
        self.mocap.motion.waits = None;
        self.mocap.motion.worked_out(key, solved.clone());
        Ok(solved)
    }

    /// The frame of the clip at the playhead.
    pub(crate) fn mocap_frame(&self, solved: &Solved) -> usize {
        let start = self.mocap.clean().and_then(|c| c.trim_start).unwrap_or(0.0) as f32;
        let at = ((self.mocap.head - start).max(0.0) * solved.fps as f32).round() as usize;
        at.min(solved.rotations.len().saturating_sub(1))
    }

    /// The take as Clean up shows it on him: cleaned, or as the camera saw it.
    fn mocap_shown(&mut self) -> Option<Arc<Solved>> {
        if self.mocap.show == Show::Before { self.mocap_as_seen() } else { self.mocap_solved() }
    }

    /// The number of the pose he has now: another for every other.
    pub(crate) fn mocap_mark(&mut self) -> u64 {
        let frame = match self.mocap.step {
            Step::SetUp | Step::Record => 0,
            Step::CleanUp => self.mocap_shown().map_or(0, |s| self.mocap_frame(&s) as u64 + 1),
            Step::PutIn => {
                let _joined = self.mocap_joining();
                let over = self.mocap.joined().over.clone();
                let put = &mut self.mocap.put;
                let now = (put.mark, put.his, put.head.to_bits(), over);
                if put.drawn.as_ref() != Some(&now) {
                    put.drawn = Some(now);
                    self.mocap.motion.mark += 1;
                }
                0
            }
        };
        // The mark goes up by one at a time and a take is no longer than this.
        self.mocap.motion.mark << 20 | frame.min((1 << 20) - 1)
    }

    /// He as the person has him now, or as the take has him at the playhead,
    /// or at rest.
    pub(crate) fn mocap_drawn(&mut self) -> Result<FacePose, String> {
        let c = self.pose_character().map_err(|e| e.to_string())?;
        let (doc, object) = (c.doc, c.object);
        let rig = self.mocap_rig()?;
        let pose = match self.mocap.step {
            Step::SetUp | Step::Record => self.mocap.motion.pose.as_ref().map(|p| sample(&rig, p.root, &p.rotations)),
            Step::CleanUp => self.mocap_shown().and_then(|s| {
                let at = self.mocap_frame(&s);
                Some(sample(&rig, s.root.get(at).copied()?, s.rotations.get(at)?))
            }),
            // While it is worked out he is at rest.
            Step::PutIn => self.mocap_in_game(&rig).ok(),
        };
        match pose {
            Some(pose) => self.anim_doc_drawn(doc, object, pose, 0.0),
            None => self.anim_doc_at_rest(doc, object),
        }
        .map_err(|e| e.to_string())
    }

    /// Where the joints of `model` are in a picture `size` large.
    pub(crate) fn mocap_places(&mut self, model: &PoseModel, camera: &Camera, size: [f32; 2]) -> Places {
        let mut places: Places = [None; mocap::JOINTS];
        let Ok(rig) = self.mocap_rig() else { return places };
        for (joint, bone) in &rig.map.bones {
            let Some(bone) = rig.skeleton.bones.get(*bone) else { continue };
            let node = model.piece.node_names.iter().position(|n| n.as_deref() == Some(bone.name.as_str()));
            let at = node.and_then(|n| model.nodes.get(n)).map(|m| m.position);
            places[*joint as usize] = at.and_then(|p| camera.project(p, size[0] / size[1].max(1.0)));
        }
        places
    }

    /// What the camera guessed at the playhead, each with its number in the
    /// clip's list.
    pub(crate) fn mocap_guessed(&mut self) -> Vec<(usize, Guess)> {
        let Some(solved) = self.mocap_solved() else { return Vec::new() };
        // Half a frame: the end of one is on a frame of the take.
        let (at, near) = (f64::from(self.mocap.head), 0.5 / f64::from(mocap::FPS));
        let there = |g: &Guess| (g.from - near..=g.to + near).contains(&at);
        solved.guesses.iter().cloned().enumerate().filter(|(_, g)| there(g)).collect()
    }

    /// Where a joint of the take is at the playhead, in metres from the hips.
    pub(crate) fn mocap_joint(&self, joint: Joint) -> Option<[f32; 3]> {
        let taken = self.mocap.taken()?;
        mocap::joints_at(&taken.take, self.mocap.clean()?, self.mocap.head.into())[joint as usize]
    }

    /// For each joint, how many metres of the take a drag over all the width,
    /// and all the height, of a picture of `camera` is: straight across the
    /// view, as deep as the joint is.
    pub(crate) fn mocap_metres(&mut self, model: &PoseModel, camera: &Camera, size: [f32; 2]) -> Result<Vec<Option<[[f32; 3]; 2]>>, String> {
        let rig = self.mocap_rig()?;
        let taken = self.mocap.taken().ok_or("Record a take first")?;
        let metre = metres_in(&rig, taken.take.frames.get(taken.at(self.mocap.head)));
        let aspect = size[0] / size[1].max(1.0);
        let of = |joint: Joint| {
            let (_, bone) = rig.map.bones.iter().find(|(j, _)| **j == joint)?;
            let name = rig.skeleton.bones.get(*bone)?.name.as_str();
            let node = model.piece.node_names.iter().position(|n| n.as_deref() == Some(name))?;
            let at = model.nodes.get(node)?.position;
            let here = camera.project(at, aspect)?;
            let mut slope = [[0.0; 3]; 2];
            for k in 0..3 {
                let mut beside = at;
                beside[k] += SMALL;
                let there = camera.project(beside, aspect)?;
                (slope[0][k], slope[1][k]) = ((there[0] - here[0]) / SMALL, (there[1] - here[1]) / SMALL);
            }
            // The game counts forward, left and up; a frame left, up and
            // towards the camera.
            Some(across(slope)?.map(|[x, y, z]| [y * metre, z * metre, x * metre]))
        };
        Ok(Joint::ALL.iter().map(|j| of(*j)).collect())
    }

    /// The person at the playhead, or in front of the camera.
    pub(crate) fn mocap_person(&self) -> Option<&Frame> {
        match self.mocap.step {
            Step::SetUp | Step::Record => self.mocap.live.as_ref(),
            Step::CleanUp | Step::PutIn => {
                let taken = self.mocap.taken()?;
                taken.take.frames.get(taken.at(self.mocap.head))
            }
        }
    }

    /// Where his picture goes over the person's, both `size` large: its top
    /// left and its size, as shares of the person's picture.
    pub(crate) fn mocap_laid(&mut self, places: &Places, his: [f32; 2], person: [f32; 2]) -> Option<[[f32; 2]; 2]> {
        let frame = self.mocap_person()?.clone();
        let pairs: Vec<_> = places
            .iter()
            .enumerate()
            .filter_map(|(n, place)| {
                let at = (*place)?;
                let weight = if frame.seen[n] >= SEEN { frame.seen[n] } else { 0.0 };
                let scaled = |p: [f32; 2], by: [f32; 2]| [p[0] * by[0], p[1] * by[1]];
                Some((scaled(at, his), scaled(frame.flat[n], person), weight))
            })
            .collect();
        let live = self.mocap.looking();
        let fit = self.mocap.motion.eased(Fit::of(&pairs), !live)?;
        let share = |v: f32, k: usize| v / person[k].max(1.0);
        Some([[share(fit.shift[0], 0), share(fit.shift[1], 1)], [share(his[0] * fit.scale, 0), share(his[1] * fit.scale, 1)]])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_across_a_picture_goes_that_far_and_no_way_else() {
        let slope = [[0.0, -2.0, 0.5], [0.1, 0.0, -4.0]];
        let [right, down] = across(slope).unwrap();
        let seen = |step: [f32; 3]| slope.map(|s| (0..3).map(|k| s[k] * step[k]).sum::<f32>());
        for (seen, want) in [(seen(right), [1.0, 0.0]), (seen(down), [0.0, 1.0])] {
            assert!((seen[0] - want[0]).abs() < 1e-4 && (seen[1] - want[1]).abs() < 1e-4, "{seen:?}");
        }
        assert_eq!(across([[1.0, 0.0, 0.0], [2.0, 0.0, 0.0]]), None);
    }
}
