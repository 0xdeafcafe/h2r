//! How far a clip moves the object that plays it, each frame
//! (docs/formats/tags/animation.md, "Animation data"). The bytes follow the
//! clip's streams and flag sets:
//!
//! ```text
//!   type 1   dx dy          8 bytes a frame
//!   type 2   dx dy dyaw    12
//!   type 3   dx dy dz dyaw 16
//! ```
//!
//! Units are the game's (one is ten feet), turns are radians, and x is
//! forward as the object faces at that frame.

use crate::anim::Animation;
use crate::{Error, Result};

/// One frame's move: x, y and z in units, then the turn in radians.
pub type Step = [f32; 4];

/// Bytes a frame for each type, 0 for none.
const STRIDES: [usize; 4] = [0, 8, 12, 16];

/// Where the clip's movement starts, from its first data byte: after its
/// two streams and two flag sets.
fn start(anim: &Animation) -> usize {
    let s = &anim.sizes;
    usize::from(s.static_size)
        + s.animated_size as usize
        + usize::from(s.static_flags)
        + usize::from(s.animated_flags)
}

/// What the clip moves its object by at each frame, from the resource that
/// holds it. Empty for a clip that stays where it is.
pub fn steps(anim: &Animation, resource: &[u8]) -> Result<Vec<Step>> {
    let kind = usize::from(anim.frame_info_type);
    let stride = *STRIDES
        .get(kind)
        .ok_or(Error::Invalid("a movement type past 3"))?;
    let size = usize::from(u16::from_le_bytes(anim.sizes.unknown));
    let frames = usize::try_from(anim.frame_count).unwrap_or(0);
    if size != frames * stride {
        return Err(Error::Invalid(
            "the movement's size is not its frames times its type's",
        ));
    }
    if stride == 0 {
        return Ok(Vec::new());
    }
    let from = (anim.data_offset as usize).checked_add(start(anim));
    let bytes = from
        .and_then(|from| resource.get(from..from.checked_add(size)?))
        .ok_or(Error::Invalid(
            "the movement is past the end of its resource",
        ))?;
    let float = |b: &[u8], i: usize| {
        f32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]])
    };
    let step = |b: &[u8]| match kind {
        1 => [float(b, 0), float(b, 1), 0.0, 0.0],
        2 => [float(b, 0), float(b, 1), 0.0, float(b, 2)],
        _ => [float(b, 0), float(b, 1), float(b, 2), float(b, 3)],
    };
    let steps: Vec<Step> = bytes.chunks_exact(stride).map(step).collect();
    if steps.iter().flatten().any(|v| !v.is_finite()) {
        return Err(Error::Invalid(
            "the movement holds a number that is not finite",
        ));
    }
    Ok(steps)
}

/// Where the steps have taken the object by each frame: x, y, z and the way
/// it faces, from the origin at the first. Each step goes the way the
/// object faces when it is taken.
pub fn path(steps: &[Step]) -> Vec<Step> {
    let mut at = [0.0f32; 4];
    let mut out = Vec::with_capacity(steps.len());
    for [dx, dy, dz, turn] in steps {
        out.push(at);
        let (s, c) = at[3].sin_cos();
        at = [
            at[0] + c * dx - s * dy,
            at[1] + s * dx + c * dy,
            at[2] + dz,
            at[3] + turn,
        ];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{AnimationType, DataSizes};
    use crate::wire::StringId;

    fn clip(kind: u8, frames: i16, size: u16) -> Animation {
        Animation {
            name: StringId(0),
            node_list_checksum: 0,
            checksums: [0; 2],
            anim_type: AnimationType::Base,
            frame_info_type: kind,
            unknown_12: 0,
            node_count: 1,
            frame_count: frames,
            flags: 0x10,
            unknown_18: [0; 8],
            unknown_20: 0,
            resource_index: 0,
            data_offset: 3,
            static_pose: -1,
            unknown_2e: 0,
            link_a: -1,
            link_b: -1,
            inline_size: 0,
            inline_address: 0,
            sizes: DataSizes {
                static_flags: 12,
                animated_flags: 12,
                unknown: size.to_le_bytes(),
                unknown_4: 0,
                static_size: 20,
                unknown_8: 0,
                animated_size: 40,
            },
            frame_events: vec![],
            sound_events: vec![],
            effect_events: vec![],
            extra_block_count: 0,
        }
    }

    /// A resource whose movement starts where [`clip`] puts it.
    fn resource(values: &[f32]) -> Vec<u8> {
        let mut out = vec![0xee; 3 + 20 + 40 + 24];
        out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        out
    }

    #[test]
    fn each_type_reads_its_own_numbers() {
        let two = steps(&clip(1, 2, 16), &resource(&[0.5, 0.1, 0.25, 0.0])).unwrap();
        assert_eq!(two, [[0.5, 0.1, 0.0, 0.0], [0.25, 0.0, 0.0, 0.0]]);
        let turns = steps(&clip(2, 1, 12), &resource(&[0.5, 0.1, 0.3])).unwrap();
        assert_eq!(turns, [[0.5, 0.1, 0.0, 0.3]]);
        let climbs = steps(&clip(3, 1, 16), &resource(&[0.5, 0.1, 0.2, 0.3])).unwrap();
        assert_eq!(climbs, [[0.5, 0.1, 0.2, 0.3]]);
        assert!(steps(&clip(0, 9, 0), &[]).unwrap().is_empty());
    }

    #[test]
    fn a_size_that_does_not_fit_is_refused() {
        assert!(steps(&clip(1, 2, 12), &resource(&[0.0; 4])).is_err());
        assert!(steps(&clip(1, 2, 16), &resource(&[0.0; 3])).is_err());
        assert!(steps(&clip(7, 2, 16), &resource(&[0.0; 4])).is_err());
        assert!(steps(&clip(1, 1, 8), &resource(&[f32::NAN, 0.0])).is_err());
    }

    #[test]
    fn the_path_goes_the_way_it_has_turned() {
        let quarter = std::f32::consts::FRAC_PI_2;
        let path = path(&[[1.0, 0.0, 0.0, quarter], [1.0, 0.0, 0.5, 0.0], [0.0; 4]]);
        let near = |a: Step, b: Step| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        assert!(near(path[0], [0.0; 4]), "{:?}", path[0]);
        assert!(near(path[1], [1.0, 0.0, 0.0, quarter]), "{:?}", path[1]);
        assert!(near(path[2], [1.0, 1.0, 0.5, quarter]), "{:?}", path[2]);
    }
}
