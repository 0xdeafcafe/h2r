//! The character with the person's face: the mouth as the game opens it, and
//! the lips, brows, lids and the turn of the head moved here, so that a
//! person sees what the camera reads. Only the mouth is the game's; how far
//! the rest goes is ick's own, and the page says so.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use map::TagId;
use mocap::face::{Channel, FaceFrame, Live, Overlay, Track, head_rotation};
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::{Matrix, Piece};

use super::super::App;
use super::super::anim::PoseModel;
use super::super::lipsync_face::{FaceView, face_camera, head_node, rest_frame, subtree};
use super::super::pose::{IDENTITY, rotate, side_of};
use super::super::pose_brow::{REACH, named};
use super::{Step, Taken};

type Bounds = ([f32; 3], [f32; 3]);

/// Room for a head that turns, times what holds it still.
const ROOM: f32 = 1.7;
/// What the camera calls a face, of a head with its hair: how wide, how high
/// and how far under the middle, as shares of it.
const FACE: [f32; 3] = [0.9, 0.72, 0.08];
/// How far a corner of the mouth goes, of the width of the head.
const CORNER: f32 = 0.05;
/// How far a lid comes down when no lower one is there to meet, of the
/// height of the head.
const LID: f32 = 0.03;
/// Pictures before the one in front that steady where the face is.
const BEFORE: usize = 8;

/// What a head is framed by, of the model it was measured from.
pub(super) type Framed = (Arc<Piece>, Bounds);

/// The character as he is now.
pub struct Face {
    pub model: PoseModel,
    /// The camera that has his head alone, on a square picture.
    pub camera: Camera,
    /// Another one for every other face.
    pub mark: u64,
    /// Why his mouth does not move as the game's does.
    pub note: Option<&'static str>,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|k| a[k] * b[k]).sum()
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|k| a[k] - b[k])
}

fn size((lo, hi): Bounds) -> [f32; 3] {
    sub(hi, lo)
}

/// The middle of what a camera calls the face.
fn middle(bounds: Bounds) -> [f32; 3] {
    let high = size(bounds)[2];
    let mut at: [f32; 3] = std::array::from_fn(|k| (bounds.0[k] + bounds.1[k]) * 0.5);
    at[2] -= high * FACE[2];
    at
}

/// The words of a node's name.
fn words(name: &str) -> Vec<String> {
    name.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).map(str::to_owned).collect()
}

/// The nodes a face has besides its jaw. A model without them keeps them
/// still.
#[derive(Default)]
struct Parts {
    /// Left, inner, node.
    brows: Vec<(bool, usize)>,
    /// Left, upper, node.
    lids: Vec<(bool, bool, usize)>,
    corners: Vec<(bool, usize)>,
}

impl Parts {
    fn of(names: &[Option<String>]) -> Self {
        let mut parts = Self::default();
        for (node, name) in names.iter().enumerate() {
            let Some(name) = name.as_deref() else { continue };
            if let Some((left, _)) = named(name) {
                parts.brows.push((left, node));
                continue;
            }
            let words = words(name);
            let has = |any: &[&str]| any.iter().any(|w| words.iter().any(|x| x == w));
            let Some(left) = words.iter().find_map(|w| side_of(w)) else { continue };
            if has(&["eyelid", "lid"]) && (has(&["upper"]) || has(&["lower"])) {
                parts.lids.push((left, has(&["upper"]), node));
            } else if has(&["mouth", "lip", "lips"]) && !has(&["upper", "lower"]) {
                parts.corners.push((left, node));
            }
        }
        parts
    }
}

/// Put `track` and the turn `angles` (roll, yaw, pitch) on `nodes`, which are
/// a model's as it rests with its mouth open already.
fn act(names: &[Option<String>], parents: &[i16], nodes: &mut [Matrix], bounds: Bounds, track: &Track, angles: [f32; 3]) {
    let [_, wide, high] = size(bounds);
    let parts = Parts::of(names);
    let was: Vec<[f32; 3]> = nodes.iter().map(|n| n.position).collect();
    let mut go = |node: usize, by: [f32; 3]| {
        for (n, under) in subtree(parents, node).into_iter().enumerate() {
            if under && let Some(m) = nodes.get_mut(n) {
                m.position = std::array::from_fn(|k| m.position[k] + by[k]);
            }
        }
    };
    let pick = |left: bool, a: Channel, b: Channel| track.get(if left { a } else { b });
    for left in [true, false] {
        let own: Vec<usize> = parts.brows.iter().filter(|b| b.0 == left).map(|b| b.1).filter(|n| *n < was.len()).collect();
        let up = pick(left, Channel::LeftBrowUp, Channel::RightBrowUp) - pick(left, Channel::LeftBrowDown, Channel::RightBrowDown);
        if let [a, b, ..] = own[..] {
            let between = sub(was[a], was[b]);
            let long = dot(between, between).sqrt();
            for node in own {
                go(node, [0.0, 0.0, up * REACH * long]);
            }
        }
        let shut = pick(left, Channel::LeftBlink, Channel::RightBlink);
        let lid = |upper: bool| parts.lids.iter().find(|l| (l.0, l.1) == (left, upper)).map(|l| l.2).filter(|n| *n < was.len());
        if let Some(upper) = lid(true) {
            let far = lid(false).map_or(high * LID, |lower| (was[upper][2] - was[lower][2]).max(0.0));
            go(upper, [0.0, 0.0, -shut * far]);
        }
    }
    // Left is +y.
    let out = (track.get(Channel::Wide) - track.get(Channel::Pucker)) * CORNER * wide;
    for (left, node) in parts.corners {
        go(node, [0.0, if left { out } else { -out }, 0.0]);
    }
    let Some(head) = head_node(names).filter(|n| *n < nodes.len()) else { return };
    let turn = head_rotation(IDENTITY, angles);
    let pivot = nodes[head].position;
    for (n, under) in subtree(parents, head).into_iter().enumerate() {
        if under && let Some(m) = nodes.get_mut(n) {
            let arm = rotate(turn, sub(m.position, pivot));
            m.position = std::array::from_fn(|k| pivot[k] + arm[k]);
            (m.forward, m.left, m.up) = (rotate(turn, m.forward), rotate(turn, m.left), rotate(turn, m.up));
        }
    }
}

/// Where a square picture goes over the person's so that the face in it is
/// on theirs: its top left and its size, as shares of the person's, which is
/// `shape` times as wide as high. In the square the face's middle is at
/// `middle` and a unit of the model is `unit` of its height.
fn laid(overlay: &Overlay, middle: [f32; 2], unit: f32, shape: f32) -> Option<[[f32; 2]; 2]> {
    let high = overlay.scale / unit;
    let size = [high / shape, high];
    let sound = high.is_finite() && high > 0.0 && size[0].is_finite();
    sound.then(|| [std::array::from_fn(|k| overlay.position[k] - middle[k] * size[k]), size])
}

impl Taken {
    /// Where the face is at `at` seconds, steadied by what came before it.
    fn overlay(&self, at: f32, head: [f32; 2]) -> Option<Overlay> {
        let time = self.span[0] + f64::from(at) + 1e-4;
        let n = self.take.observations.partition_point(|o| o.time <= time).checked_sub(1)?;
        let mut live = Live::default();
        let faces = self.take.observations[n.saturating_sub(BEFORE)..=n].iter().map(|o| o.face.as_ref());
        faces.fold(None, |_, face: Option<&FaceFrame>| face.and_then(|f| live.update(f, None, head).1))
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The person's face now, or at the playhead.
    pub fn faces_person(&self) -> Option<&FaceFrame> {
        match self.faces.step {
            Step::SetUp | Step::Record => self.faces.live.as_ref(),
            Step::CleanUp | Step::PutIn => self.faces.taken()?.at(self.faces.head()),
        }
    }

    /// Everything the character's face does now.
    fn faces_track(&mut self) -> Track {
        match self.faces.step {
            Step::SetUp | Step::Record => self.faces.expression.as_ref().map(|s| s.track.clone()).unwrap_or_default(),
            step => {
                let tick = super::super::lips::tick_at(self.faces.head());
                let Ok(made) = self.faces_made() else { return Track::default() };
                let Some(sample) = made.samples.get(tick.min(made.samples.len().saturating_sub(1))) else { return Track::default() };
                if step == Step::CleanUp {
                    return sample.track.clone();
                }
                // There he does only what is written into the line.
                let edits = self.faces.doc().map(|d| d.edits.now());
                let bound = edits.filter(|e| !e.only_open).map(|e| e.binding.as_slice()).unwrap_or_default();
                let mut track = Track::default();
                for channel in std::iter::once(Channel::Open).chain(bound.iter().map(|b| b.channel)) {
                    track.set(channel, sample.track.get(channel));
                }
                track
            }
        }
    }

    /// `actor` with the person's face.
    pub fn faces_drawn(&mut self, actor: TagId) -> Result<Face, String> {
        let track = self.faces_track();
        let angles = match (self.faces.step, &self.faces.laid) {
            // Before the first count nothing is measured but the turn.
            (Step::SetUp | Step::Record, Some(laid)) => laid.angles.map(Option::unwrap_or_default),
            _ => Channel::HEAD.map(|c| track.get(c)),
        };
        let face = self.face_pose_with(actor, track.get(Channel::Open), None, true).map_err(|e| e.to_string())?;
        let note = match face.drive.kind() {
            "none" => Some("This face has no mouth that moves. The line still gets how open yours is"),
            _ if face.drive.schematic() => Some("Only the jaw moves on this face"),
            _ => None,
        };
        let notes = face.pose.notes;
        let mut model = face.pose.model.ok_or_else(|| notes.join(". "))?;
        let bounds = match &self.faces.framed {
            Some((piece, bounds)) if Arc::ptr_eq(piece, &model.piece) => *bounds,
            _ => {
                let bounds = rest_frame(&model.piece).0;
                self.faces.framed = Some((model.piece.clone(), bounds));
                bounds
            }
        };
        let [_, wide, high] = size(bounds);
        self.faces.head_size = Some([wide * FACE[0], high * FACE[1]]);
        let parents: Vec<i16> = model.piece.skeleton.iter().map(|n| n.parent).collect();
        act(&model.piece.node_names, &parents, &mut model.nodes, bounds, &track, angles);
        let mut mark = DefaultHasher::new();
        self.anim_graph_key(actor).hash(&mut mark);
        for value in Channel::ALL.map(|c| track.get(c)).into_iter().chain(angles) {
            ((value * 256.0).round() as i32).hash(&mut mark);
        }
        let camera = face_camera(bounds, &FaceView { zoom: ROOM, ..FaceView::default() }, [1024; 2]);
        Ok(Face { model, camera, mark: mark.finish(), note })
    }

    /// Where the picture of `face` goes over the person's, which is `shape`
    /// times as wide as high.
    pub fn faces_laid(&self, face: &Face, shape: f32) -> Option<[[f32; 2]; 2]> {
        let (_, bounds) = self.faces.framed.as_ref()?;
        let head = self.faces.head_size?;
        let overlay = match self.faces.step {
            Step::SetUp | Step::Record => self.faces.laid.clone()?,
            Step::CleanUp | Step::PutIn => self.faces.taken()?.overlay(self.faces.head(), head)?,
        };
        let at = middle(*bounds);
        let half = size(*bounds)[2] * 0.5;
        let see = |z: f32| face.camera.project([at[0], at[1], at[2] + z], 1.0);
        let (top, foot) = (see(half)?, see(-half)?);
        laid(&overlay, see(0.0)?, (foot[1] - top[1]) / (2.0 * half), shape)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(at: [f32; 3]) -> Matrix {
        Matrix { position: at, ..Matrix::IDENTITY }
    }

    fn names(all: &[&str]) -> Vec<Option<String>> {
        all.iter().map(|n| Some((*n).to_owned())).collect()
    }

    const BOUNDS: Bounds = ([-0.5, -0.5, 1.0], [0.5, 0.5, 2.0]);

    #[test]
    fn the_character_is_laid_on_the_face() {
        // A face in the middle of a wide picture, half as high as it.
        let overlay = Overlay { position: [0.5, 0.5], angles: [None; 3], scale: 0.5 };
        // A unit is a quarter of the square: the square is twice as high.
        let [at, size] = laid(&overlay, [0.5, 0.5], 0.25, 2.0).unwrap();
        assert_eq!((at, size), ([0.0, -0.5], [1.0, 2.0]));
        assert!(laid(&overlay, [0.5, 0.5], 0.0, 2.0).is_none());
    }

    #[test]
    fn a_blink_shuts_the_lid_of_its_own_eye() {
        let names = names(&["head", "f_l_eyelid_upper", "f_l_eyelid_lower", "f_r_eyelid_upper"]);
        let rest = [node([0.0, 0.0, 1.0]), node([0.5, 0.2, 1.6]), node([0.5, 0.2, 1.5]), node([0.5, -0.2, 1.6])];
        let mut nodes = rest;
        let mut track = Track::default();
        track.set(Channel::LeftBlink, 1.0);
        act(&names, &[-1, 0, 0, 0], &mut nodes, BOUNDS, &track, [0.0; 3]);
        assert!((nodes[1].position[2] - 1.5).abs() < 1e-5, "it meets the lower one");
        assert!((nodes[3].position[2] - 1.6).abs() < 1e-5, "the other eye stays open");
    }

    #[test]
    fn the_head_turns_about_its_own_node() {
        let names = names(&["body", "head", "f_l_eyelid_upper"]);
        let mut nodes = [node([0.0; 3]), node([0.0, 0.0, 1.0]), node([1.0, 0.0, 1.0])];
        // Yaw to the left: what is in front goes to +y.
        act(&names, &[-1, 0, 1], &mut nodes, BOUNDS, &Track::default(), [0.0, std::f32::consts::FRAC_PI_2, 0.0]);
        assert_eq!(nodes[0].position, [0.0; 3]);
        assert_eq!(nodes[1].position, [0.0, 0.0, 1.0]);
        assert!((nodes[2].position[1] - 1.0).abs() < 1e-5, "{:?}", nodes[2].position);
    }
}
