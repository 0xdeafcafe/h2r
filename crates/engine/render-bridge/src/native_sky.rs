//! The sky strip's extraction (docs/graphics/retire-d3d.md, "By caller"):
//! a strip draws from the item extracted at its issue (`SkyItem`: the
//! view's node rows, the section's decompression, the material pass). A
//! strip the extraction refuses is the caller's to name: it is an
//! `unimplemented!` at the call site, with the [`Refusal`] in its message.

pub use scene_extract::layout::sky::{Refusal, SkyItem};

use std::collections::BTreeMap;
use std::sync::Mutex;

/// What the sky model producer did with the frame's sky, by step and by
/// the shape of each planned draw (`sky_<step>`).
static STEPS: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());

/// Counts one step of the sky's frame: why it stopped (`no_sky`,
/// `rest_pose_held`, `no_layer_15_part`, `pipeline_held`), or how far it
/// went (`pushed`, and `draw_<shape>` for each planned draw,
/// [`draw_shape`]): `sky_<step>` in [`counters`].
///
/// The first time each step is reached it is logged by name
/// (`sky step: <step>`), so a sky that stops without a gap is read from
/// the log: `no_sky` (the view's sky byte `[0x004b9ee9]` or index
/// `[0x004b9eec]` is unset), `rest_pose_held`, `no_layer_15_part`,
/// `pipeline_held`; and `pushed` when it draws.
pub fn step(step: impl Into<String>) {
    let step = step.into();
    logging::debug_once!(target: "native_sky", key: step, "sky step: {step}");
    *STEPS.lock().unwrap_or_else(|e| e.into_inner()).entry(step).or_default() += 1;
}

/// The shape of a planned sky draw as the device will issue it: depth
/// compare, depth write, blend, colour channels and the W clamp. A sky
/// that is in the scene and never shows is read from these.
pub fn draw_shape(compare: impl std::fmt::Debug, depth_write: bool, blend: bool, colour_bits: u32, clamp: bool) -> String {
    format!("draw_{compare:?}_zw{}_blend{}_rgba{colour_bits:x}_clamp{}", u8::from(depth_write), u8::from(blend), u8::from(clamp))
}

/// `sky_<step>` for `render.scene`.
pub fn counters() -> Vec<(String, u64)> {
    STEPS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(k, &n)| (format!("sky_{k}"), n)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_and_a_draws_shape_are_counted_under_sky() {
        #[derive(Debug)]
        struct LessEqual;
        let shape = draw_shape(LessEqual, false, true, 0xf, true);
        assert_eq!(shape, "draw_LessEqual_zw0_blend1_rgbaf_clamp1");
        step(shape.clone());
        step("rest_pose_held");
        let read = |name: &str| counters().into_iter().find(|(k, _)| k == name).map_or(0, |(_, n)| n);
        assert!(read(&format!("sky_{shape}")) >= 1);
        assert!(read("sky_rest_pose_held") >= 1);
    }
}
