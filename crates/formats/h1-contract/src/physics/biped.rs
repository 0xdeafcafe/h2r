//! The `biped` part: `bipd +0x2f0` to the end of the root, then the contact
//! points' elements. Two references (an unused damage effect and the
//! footsteps) are cleared to null; the converter converts what they name.
//!
//! Offsets below count from the part's start; each names its `bipd`
//! offset. The step's readers are the biped update `0x4c980` and its
//! callees (docs/rewrites/notes/2026-12-05-h1-physics-reference.md, "Biped
//! step").

use super::{Resolve, Result, Words, lay, split};
use super::Error;

/// The part's name in errors.
pub const PART: &str = "biped";
/// Where the part starts in `bipd`.
pub const START: usize = 0x2f0;
/// The end of `bipd`'s root (V: on every disc biped the first block's
/// elements start here, and the contact points' follow it on the 35 that
/// have any; `tests/physics_disc.rs`).
pub const END: usize = 0x4f4;
/// The part's root bytes.
pub const ROOT_LEN: usize = END - START;

/// `bipd +0x2f0`, `f32`.
pub const MOVING_TURNING_SPEED: usize = 0x00;
/// `bipd +0x2f4`, `u32`.
pub const FLAGS: usize = 0x04;
/// `bipd +0x2f8`, `f32`.
pub const STATIONARY_TURNING_THRESHOLD: usize = 0x08;
/// `bipd +0x30c`, `u16[4]`: the A to D function inputs.
pub const FUNCTION_INPUTS: usize = 0x1c;
/// `bipd +0x314`, a `jpt!` reference the tag definition marks unused.
pub const UNUSED_DAMAGE: usize = 0x24;
/// `bipd +0x324`, `f32` each: bank angle, apply time, decay time, pitch
/// ratio, maximum velocity, maximum sidestep velocity, acceleration,
/// deceleration, angular velocity maximum, angular acceleration maximum,
/// crouch velocity modifier.
pub const BANK_ANGLE: usize = 0x34;
/// `bipd +0x334`, `f32`.
pub const MAXIMUM_VELOCITY: usize = 0x44;
/// `bipd +0x338`, `f32`.
pub const MAXIMUM_SIDESTEP_VELOCITY: usize = 0x48;
/// `bipd +0x33c`, `f32`.
pub const ACCELERATION: usize = 0x4c;
/// `bipd +0x340`, `f32`.
pub const DECELERATION: usize = 0x50;
/// `bipd +0x344`, `f32`.
pub const ANGULAR_VELOCITY_MAXIMUM: usize = 0x54;
/// `bipd +0x348`, `f32`.
pub const ANGULAR_ACCELERATION_MAXIMUM: usize = 0x58;
/// `bipd +0x34c`, `f32`.
pub const CROUCH_VELOCITY_MODIFIER: usize = 0x5c;
/// `bipd +0x358`, `f32` each: maximum slope angle, downhill falloff angle,
/// downhill cutoff angle, downhill velocity scale, uphill falloff angle,
/// uphill cutoff angle, uphill velocity scale.
pub const MAXIMUM_SLOPE_ANGLE: usize = 0x68;
/// `bipd +0x38c`, the footsteps (`foot`) reference.
pub const FOOTSTEPS: usize = 0x9c;
/// `bipd +0x3b4`, `f32`.
pub const JUMP_VELOCITY: usize = 0xc4;
/// `bipd +0x3d4`, `f32` each: maximum soft and hard landing time, minimum
/// soft, minimum hard, maximum hard and death hard landing velocity.
pub const MAXIMUM_SOFT_LANDING_TIME: usize = 0xe4;
/// `bipd +0x400`, `f32` each: standing and crouching camera height, crouch
/// transition time.
pub const STANDING_CAMERA_HEIGHT: usize = 0x110;
/// `bipd +0x424`, `f32` each: standing and crouching collision height,
/// collision radius.
pub const STANDING_COLLISION_HEIGHT: usize = 0x134;
/// `bipd +0x458`, `f32`.
pub const AUTOAIM_WIDTH: usize = 0x168;
/// `bipd +0x4c8`, `f32` each, the values the tag's post-processing caches:
/// cosine of the stationary turning threshold, crouch transition velocity,
/// cosine of the maximum slope angle, negative sines of the downhill
/// falloff and cutoff angles, sines of the uphill falloff and cutoff
/// angles.
pub const CACHED: usize = 0x1d8;
/// `bipd +0x4e4`, `i16`.
pub const PELVIS_NODE: usize = 0x1f4;
/// `bipd +0x4e6`, `i16`.
pub const HEAD_NODE: usize = 0x1f6;
/// `bipd +0x4e8`, block of [`CONTACT_POINT_LEN`]: each a marker name at
/// `+0x20` (V: "left foot", "right foot" on every disc biped that has
/// them).
pub const CONTACT_POINTS: usize = 0x1f8;

/// Bytes of one contact point.
pub const CONTACT_POINT_LEN: usize = 0x40;
/// The blocks the part keeps.
pub const KEPT: [(usize, usize); 1] = [(CONTACT_POINTS, CONTACT_POINT_LEN)];

/// The `biped` part, read: the words the step reads by name, the rest by
/// offset through [`Biped::word`].
#[derive(Clone, Debug, PartialEq)]
pub struct Biped {
    pub flags: u32,
    pub moving_turning_speed: f32,
    pub stationary_turning_threshold: f32,
    pub maximum_velocity: f32,
    pub maximum_sidestep_velocity: f32,
    pub acceleration: f32,
    pub deceleration: f32,
    pub jump_velocity: f32,
    /// Standing height, crouching height, radius.
    pub collision: [f32; 3],
    pub pelvis_node: i16,
    pub head_node: i16,
    /// The contact points' marker names.
    pub contact_points: Vec<String>,
    root: Vec<u8>,
}

impl Biped {
    /// Reads the part.
    pub fn read(d: &[u8]) -> Result<Self> {
        let blocks = split(PART, d, ROOT_LEN, &KEPT)?;
        let w = Words(d);
        Ok(Biped {
            flags: w.u32(FLAGS),
            moving_turning_speed: w.f32(MOVING_TURNING_SPEED),
            stationary_turning_threshold: w.f32(STATIONARY_TURNING_THRESHOLD),
            maximum_velocity: w.f32(MAXIMUM_VELOCITY),
            maximum_sidestep_velocity: w.f32(MAXIMUM_SIDESTEP_VELOCITY),
            acceleration: w.f32(ACCELERATION),
            deceleration: w.f32(DECELERATION),
            jump_velocity: w.f32(JUMP_VELOCITY),
            collision: w.vec3(STANDING_COLLISION_HEIGHT),
            pelvis_node: w.i16(PELVIS_NODE),
            head_node: w.i16(HEAD_NODE),
            contact_points: blocks[0].chunks(CONTACT_POINT_LEN).map(|c| Words(c).name(0x20)).collect(),
            root: d[..ROOT_LEN].to_vec(),
        })
    }

    /// The `f32` at part offset `at` of the root.
    pub fn word(&self, at: usize) -> Option<f32> {
        self.root.get(at..at + 4).map(|b| f32::from_le_bytes(b.try_into().expect("4 bytes")))
    }
}

/// The part from a `bipd` tag's data.
pub fn part(tag: &[u8], resolve: &Resolve<'_>) -> Result<Vec<u8>> {
    let r = tag.get(START..END).ok_or(Error::TooShort { part: PART, len: tag.len(), need: END })?;
    lay(PART, r.to_vec(), &[UNUSED_DAMAGE, FOOTSTEPS], &[CONTACT_POINTS], &KEPT, resolve)
}
