//! An object's two LOD fades by its scaled camera distance, as `0x0004baf0`
//! computes them (docs/rewrites/engine/occlusion-culling.md, "The
//! per-object render setup"): the visible fade from the model's disappear
//! and begin-fade distances (`hlmt +0x28`, `+0x2c`), the detail fade from
//! its last LOD distance widened by seven radii. The object setup
//! (`render_bridge::native_scene_lists::setup`) takes the first, the object
//! shadows' eligibility (`0x0003d7f0`,
//! `scene_extract::layout::nearby_casters`) the second.

/// The byte `0x0004baf0` stores for a fade: the CRT helper `0x00322b0c`
/// truncates the x87 product with 255 (`0x0045dc38`); `None` outside a
/// byte.
pub fn fade_byte(v: f32) -> Option<u8> {
    let scaled = f64::from(v) * 255.0;
    (0.0..=255.0).contains(&scaled).then_some(scaled as u8)
}

/// The two LOD fades as seen at the section builder's caller. Keep the
/// original comparison order around the clamp and near/far transitions.
pub fn fades(
    distance: f32,
    radius_span: f32,
    range_end: f32,
    minimum: f32,
    near: f32,
    near_start: f32,
    one: f32,
) -> (f32, f32) {
    let detail = if distance >= range_end + radius_span {
        0.0
    } else if distance > range_end {
        let factor = one - (distance - range_end) / radius_span;
        if factor < 0.0 {
            0.0
        } else if factor > one {
            one
        } else if minimum >= factor {
            0.0
        } else {
            factor
        }
    } else {
        one
    };
    // `0x0004bc4e`..`0x0004bc86`: the disappear distance is tested first
    // (`comiss` distance, near; `jb`), then the begin-fade distance, so a
    // model whose begin-fade distance is not below its disappear distance
    // is gone from the disappear distance on.
    let visible = if near <= 0.0 {
        one
    } else if distance >= near {
        0.0
    } else if distance > near_start {
        one - (distance - near_start) / (near - near_start)
    } else {
        one
    };
    (visible, detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `0x0004bc04`..`0x0004bc48` with a last LOD distance of 10 and a
    /// radius of 1 (a span of 7, `0x0045dda8`): whole to 10, falling to
    /// the floor 0.095 (`0x0045df60`), gone from 17.
    #[test]
    fn the_detail_fade_falls_over_seven_radii_past_the_last_lod_distance() {
        let detail = |d: f32| fades(d, 7.0, 10.0, 0.095, 0.0, 0.0, 1.0).1;
        assert_eq!(detail(10.0), 1.0);
        assert_eq!(detail(13.5), 0.5);
        assert_eq!(detail(16.4), 0.0, "below the floor");
        assert_eq!(detail(17.0), 0.0);
        assert_eq!(fade_byte(0.5), Some(127), "truncated");
        assert_eq!(fade_byte(1.0), Some(255));
        assert_eq!(fade_byte(-0.5), None);
    }
}
