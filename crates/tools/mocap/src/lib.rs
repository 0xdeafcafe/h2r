//! Markerless motion capture data, cleanup and rig fitting.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const FPS: u32 = 30;
pub const TAKE_FORMAT: u32 = 1;
pub const JOINTS: usize = 17;

/// Apple Vision's 3D joints. The discriminants index the arrays in a frame.
#[repr(usize)]
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Joint {
    Root,
    Spine,
    CenterShoulder,
    CenterHead,
    TopHead,
    LeftShoulder,
    LeftElbow,
    LeftWrist,
    RightShoulder,
    RightElbow,
    RightWrist,
    LeftHip,
    LeftKnee,
    LeftAnkle,
    RightHip,
    RightKnee,
    RightAnkle,
}

impl Joint {
    pub const ALL: [Self; JOINTS] = [
        Self::Root,
        Self::Spine,
        Self::CenterShoulder,
        Self::CenterHead,
        Self::TopHead,
        Self::LeftShoulder,
        Self::LeftElbow,
        Self::LeftWrist,
        Self::RightShoulder,
        Self::RightElbow,
        Self::RightWrist,
        Self::LeftHip,
        Self::LeftKnee,
        Self::LeftAnkle,
        Self::RightHip,
        Self::RightKnee,
        Self::RightAnkle,
    ];
}

pub type Part = Joint;
/// Unit quaternion in xyzw order.
pub type Quat = [f32; 4];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub time: f64,
    /// Metres, hip-relative, with X to camera right, Y up, Z towards the camera.
    pub joints: [[f32; 3]; JOINTS],
    /// Camera-space hip location in metres, in the same axes.
    pub root: [f32; 3],
    /// Visibility in 0..=1. Zero marks a missing measurement.
    pub seen: [f32; JOINTS],
    /// Image positions in 0..=1, origin at the top left.
    pub flat: [[f32; 2]; JOINTS],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Camera(String),
    File(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Take {
    pub format: u32,
    pub name: String,
    pub source: Source,
    pub height: f32,
    pub frames: Vec<Frame>,
}

impl Take {
    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        rmp_serde::to_vec(self).map_err(|error| error.to_string())
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let take: Self = rmp_serde::from_slice(bytes).map_err(|error| error.to_string())?;
        if take.format != TAKE_FORMAT {
            return Err(format!(
                "This take uses an unsupported format ({})",
                take.format
            ));
        }
        Ok(take)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Foot {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hand {
    Open,
    #[default]
    Relaxed,
    Closed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plant {
    pub foot: Foot,
    pub from: f64,
    pub to: f64,
    pub hold: bool,
    pub ease: u32,
}

impl Default for Plant {
    fn default() -> Self {
        Self {
            foot: Foot::Left,
            from: 0.0,
            to: 0.0,
            hold: true,
            ease: 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Clean {
    /// Smoothing strengths from 0 to 1.
    pub smooth_body: f32,
    pub smooth_arms: f32,
    pub smooth_head: f32,
    pub keep_snap: bool,
    /// None detects contacts. Some uses the edited list, including an empty one.
    pub plants: Option<Vec<Plant>>,
    /// Source timestamps in seconds, inclusive.
    pub trim_start: Option<f64>,
    pub trim_end: Option<f64>,
    pub looping: bool,
    pub join: u32,
    pub stay_on_spot: bool,
    pub left_hand: Hand,
    pub right_hand: Hand,
    pub limit_bends: bool,
    pub keep_arms_out: bool,
}

impl Default for Clean {
    fn default() -> Self {
        Self {
            smooth_body: 0.40,
            smooth_arms: 0.25,
            smooth_head: 0.30,
            keep_snap: true,
            plants: None,
            trim_start: None,
            trim_end: None,
            looping: false,
            join: 8,
            stay_on_spot: true,
            left_hand: Hand::Relaxed,
            right_hand: Hand::Relaxed,
            limit_bends: true,
            keep_arms_out: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    pub rotation: Quat,
    pub translation: [f32; 3],
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Skeleton {
    /// Nodes in animation graph order, with transforms local to their parent.
    pub bones: Vec<Bone>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Map {
    pub bones: BTreeMap<Part, usize>,
    pub missing: Vec<Part>,
}

impl Map {
    pub fn guess(_skeleton: &Skeleton) -> Self {
        Self {
            bones: BTreeMap::new(),
            missing: Joint::ALL.to_vec(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Guess {
    pub part: Part,
    pub from: f64,
    pub to: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Solved {
    pub name: String,
    pub fps: u32,
    pub root: Vec<[f32; 3]>,
    pub rotations: Vec<Vec<Quat>>,
    pub guesses: Vec<Guess>,
    pub plants: Vec<Plant>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    pub root: [f32; 3],
    pub rotations: Vec<Quat>,
}

pub fn solve(take: &Take, _clean: &Clean, _skeleton: &Skeleton, _map: &Map) -> Solved {
    Solved {
        name: take.name.clone(),
        fps: FPS,
        root: Vec::new(),
        rotations: Vec::new(),
        guesses: Vec::new(),
        plants: Vec::new(),
    }
}

pub struct Live {
    skeleton: Skeleton,
}

impl Live {
    pub fn new(skeleton: Skeleton, _map: Map) -> Self {
        Self { skeleton }
    }

    pub fn step(&mut self, frame: &Frame) -> Pose {
        Pose {
            root: frame.root,
            rotations: self
                .skeleton
                .bones
                .iter()
                .map(|bone| bone.rotation)
                .collect(),
        }
    }
}
