//! Sky model strip admission at the indexed issue inside the sky stencil bracket.
//!
//! A strip the stage takes draws from the item extracted at its issue
//! (`SkyItem`: the view's node rows, the section's decompression, the
//! material pass). A strip it refuses keeps its guest draw and is counted
//! `scene_kept_sky_<cause>` ([`counters`]); one it takes is
//! `sky_plan_admitted` (docs/graphics/retire-d3d.md, "By caller").

use std::collections::BTreeMap;
use std::sync::Mutex;

pub use scene_extract::layout::sky::{Refusal, SkyItem};

static OUTCOMES: Mutex<BTreeMap<&'static str, u64>> = Mutex::new(BTreeMap::new());

/// What the sky model producer did with the frame's sky, by step and by
/// the shape of each planned draw (`sky_<step>`).
static STEPS: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());

/// Counts one step of the sky's frame: why it stopped (`no_sky`,
/// `rest_pose_held`, `no_layer_15_part`, `pipeline_held`), or how far it
/// went (`pushed`, and `draw_<shape>` for each planned draw,
/// [`draw_shape`]): `sky_<step>` in [`counters`].
pub fn step(step: impl Into<String>) {
    *STEPS.lock().unwrap_or_else(|e| e.into_inner()).entry(step.into()).or_default() += 1;
}

/// The shape of a planned sky draw as the device will issue it: depth
/// compare, depth write, blend, colour channels and the W clamp. A sky
/// that is in the scene and never shows is read from these.
pub fn draw_shape(compare: impl std::fmt::Debug, depth_write: bool, blend: bool, colour_bits: u32, clamp: bool) -> String {
    format!("draw_{compare:?}_zw{}_blend{}_rgba{colour_bits:x}_clamp{}", u8::from(depth_write), u8::from(blend), u8::from(clamp))
}

/// Counts one strip's admission: `admitted`, or the cause it keeps its
/// guest draw under. The device can still decline the external pass during
/// attachment and resource reservation (`native_sky_*`).
pub fn count(outcome: &'static str) {
    let mut counts = OUTCOMES.lock().unwrap_or_else(|e| e.into_inner());
    *counts.entry(outcome).or_default() += 1;
}

/// `sky_plan_admitted` and `scene_kept_sky_<cause>`.
pub fn counters() -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = OUTCOMES.lock().unwrap_or_else(|e| e.into_inner())
        .iter().map(|(&outcome, &n)| (counter_name(outcome), n)).collect();
    out.extend(STEPS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(k, &n)| (format!("sky_{k}"), n)));
    out
}

/// The counter of `outcome`: `sky_plan_admitted`, or the kept strip's
/// `scene_kept_sky_<cause>`.
pub fn counter_name(outcome: &str) -> String {
    if outcome == "admitted" {
        "sky_plan_admitted".to_owned()
    } else {
        format!("scene_kept_sky_{outcome}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_strip_is_counted_scene_kept_by_its_cause() {
        assert_eq!(counter_name("admitted"), "sky_plan_admitted");
        assert_eq!(counter_name("cull"), "scene_kept_sky_cull");
        let read = |name: &str| counters().into_iter().find(|(k, _)| k == name).map_or(0, |(_, n)| n);
        let before = read("scene_kept_sky_range");
        count("range");
        assert_eq!(read("scene_kept_sky_range"), before + 1);
        assert!(counters().iter().all(|(k, _)| k == "sky_plan_admitted" || k.starts_with("scene_kept_sky_") || k.starts_with("sky_")));
    }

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
