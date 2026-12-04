//! The frame types the guest's Direct3D device and `FrameScene` share
//! (docs/rewrites/frame-scene/frame-scene.md): the carried part of a frame by slot
//! ([`carried`]), the render camera ([`camera`]), the view and object
//! keys ([`keys`]) and the display's gamma ramp ([`display`]).
//!
//! `d3d` records the carried part and classifies its draws against the
//! scene's cameras; `frame_scene` holds them in the sealed scene and
//! re-exports this crate's modules under its own paths. Plain data: no
//! guest addresses, no GPU, no dependency on either side.

pub mod camera;
pub mod carried;
pub mod display;
pub mod draw_reach;
pub mod keys;
pub mod sky_clouds;
pub mod vr_resolution;
pub mod vr_tuning;
pub mod world_scale;

pub use camera::{Camera, D24_SCALE, Mat4, RenderCamera, mul, transform, w_depth};
pub use carried::{
    AuxTarget, CameraUse, Carried, CarriedOp, CarriedSummary, GuestOp, OpCounts, Readback, SideTarget, Slot, SlotAt,
    SlotEvent, SlotTracker, TargetRef, TargetRole, TargetSample,
};
pub use keys::{InstanceKey, ViewKey, ViewKind};
