//! The water's counts for `render.stats`' `water`
//! (docs/extensions/agent/agent-api-render.md, "render.stats";
//! docs/engine/native-render/world/native-water-fog.md, "Water counts").
//!
//! Three tables, each by name:
//!
//! | Table | What | Written by |
//! |---|---|---|
//! | `found` | the water surfaces the loaded BSP holds: `edge_materials`, `edge_parts` (layer 6), `pool_shaders` (sorted layer 15), `oceans` (1 when the active BSP has a water definition, whatever its shader) | the world's load, replaced per BSP ([`set_found`]) |
//! | `drawn` | `edge_views` (a view's layer-6 stage pushed), `ocean_stages` (an ocean stage pushed), `oceans` (one per frame the ocean's pass records on the GPU) and the program it drew with (`oceans_mirror`, `oceans_retail`, `oceans_mirror_no_stage`), `oceans_block_cold` | the draws, since the start ([`drawn`]) |
//! | `refused` | each water draw not made, by reason: a retail gate (`ocean_still`, `ocean_occluded`, `ocean_empty_block`, `ocean_no_shader`), the sea being another game's water (`ocean_replaced`) or a gap (`ocean_gap:<cause>`, `ocean_load`, `edge_load:<cause>`) | the draws and the load, since the start ([`refused`]) |

use std::collections::BTreeMap;
use std::sync::Mutex;

/// The three tables (`render.stats`' `water`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WaterCounts {
    pub found: BTreeMap<String, u64>,
    pub drawn: BTreeMap<String, u64>,
    pub refused: BTreeMap<String, u64>,
}

static COUNTS: Mutex<Option<WaterCounts>> = Mutex::new(None);

fn with(f: impl FnOnce(&mut WaterCounts)) {
    let mut counts = COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    f(counts.get_or_insert_with(WaterCounts::default));
}

/// The loaded BSP holds `n` water surfaces of `kind`.
pub fn set_found(kind: &str, n: u64) {
    with(|c| {
        c.found.insert(kind.to_owned(), n);
    });
}

/// One water draw of `kind` made.
pub fn drawn(kind: &str) {
    with(|c| *c.drawn.entry(kind.to_owned()).or_default() += 1);
}

/// `n` water draws not made, for `reason`.
pub fn refused(reason: &str, n: u64) {
    with(|c| *c.refused.entry(reason.to_owned()).or_default() += n);
}

/// The tables now; `None` before anything was counted.
pub fn snapshot() -> Option<WaterCounts> {
    COUNTS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Found is replaced per load; drawn and refused add up.
    #[test]
    fn found_replaces_and_the_draws_add_up() {
        set_found("water_stats_test_parts", 3);
        set_found("water_stats_test_parts", 5);
        drawn("water_stats_test_view");
        drawn("water_stats_test_view");
        refused("water_stats_test_reason", 2);
        refused("water_stats_test_reason", 1);
        let c = snapshot().expect("counted");
        assert_eq!(c.found["water_stats_test_parts"], 5);
        assert_eq!(c.drawn["water_stats_test_view"], 2);
        assert_eq!(c.refused["water_stats_test_reason"], 3);
    }
}
