//! 343 Guilty Spark as numbers: where he hovers, how he is turned, how bright
//! his eye is ([`Body`]), where that eye is on the window ([`monitor`]),
//! where he hangs ([`place`]), the way between that and his place in the status
//! bar ([`nest`]), the light he points with ([`beam`]), the
//! ring that goes out from him ([`pulse`]) and when he makes a sound ([`sound`]) (docs/apps/studio/spark.md). Nothing here knows a window or a clock: the
//! same steps give the same pose.

pub mod beam;
mod body;
pub mod monitor;
pub mod nest;
pub mod place;
pub mod pulse;
pub mod sound;

pub use body::{Body, FLOAT, FRAME, Mood, Pose, Want};

/// A flat shape with one colour a corner: red, green, blue and how solid.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub points: [[f32; 2]; 4],
    pub inks: [[f32; 4]; 4],
}

pub(crate) fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
