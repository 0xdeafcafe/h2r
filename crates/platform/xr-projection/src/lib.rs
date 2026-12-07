//! Host and reloadable XR projection math. Angles are OpenXR radians in
//! left, right, up, down order. See docs/dev/build-iteration-plan.md.

use std::f32::consts::PI;

pub type EyeFovs = [[f32; 4]; 2];
pub const OVERSCAN_DEGREES: f32 = 20.0;
pub const MAX_OVERSCAN_DEGREES: f32 = 30.0;
pub const FOV_LIMIT: f32 = 85.0 * PI / 180.0;

pub fn widen([left, right, up, down]: [f32; 4], degrees: f32) -> [f32; 4] {
    let amount = degrees * PI / 180.0;
    [
        (left - amount).max(-FOV_LIMIT),
        (right + amount).min(FOV_LIMIT),
        (up + amount).min(FOV_LIMIT),
        (down - amount).max(-FOV_LIMIT),
    ]
}

pub fn project(fovs: EyeFovs, degrees: f32) -> EyeFovs {
    fovs.map(|eye| widen(eye, degrees))
}

/// Both spans must stay finite, ordered and strictly inside the tangent poles.
pub fn valid(fovs: EyeFovs) -> bool {
    fovs.iter().all(|eye| {
        eye.iter()
            .all(|angle| angle.is_finite() && angle.abs() <= FOV_LIMIT)
            && eye[0] < eye[1]
            && eye[3] < eye[2]
            && (2.0 / (eye[1].tan() - eye[0].tan())).is_finite()
            && (2.0 / (eye[2].tan() - eye[3].tan())).is_finite()
    })
}

pub const ABI_VERSION: u32 = 1;
pub const PROJECT_OK: u32 = 0;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Header {
    pub version: u32,
    pub size: u32,
}

#[repr(C)]
pub struct Api {
    pub header: Header,
    /// `input` is one readable stereo pair and `output` one writable pair.
    /// The caller keeps them live and disjoint for the duration of the call.
    pub project:
        unsafe extern "C" fn(input: *const EyeFovs, degrees: f32, output: *mut EyeFovs) -> u32,
}

#[cfg(test)]
mod module;

#[cfg(test)]
#[test]
fn a_subnormal_tangent_span_cannot_overflow_the_lens_scale() {
    let mut eyes = [[-0.8, 0.65, 0.76, -0.83], [-0.65, 0.8, 0.76, -0.83]];
    assert!(valid(eyes));
    eyes[1][0] = 0.0;
    eyes[1][1] = f32::from_bits(1);
    assert!(!valid(eyes));
}
