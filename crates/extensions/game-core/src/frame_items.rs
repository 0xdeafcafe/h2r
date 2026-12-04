//! The main loop's items as frame ledger rows
//! (docs/extensions/agent/agent-api-sim.md, "Frame rows"): an observer pair
//! on each item of one main-loop iteration (`0x0012b450`, the table in
//! docs/extensions/game/high-framerate.md, "In the guest") that charges the
//! item's own time to `timeline::frame_rows`, where the ledger takes it as
//! `sim_frame_loop_<item>_ns` when the frame closes. An item inside another
//! (the director inside the frame update) is not counted in it.
//!
//! The observers read no guest memory and change nothing the game sees.
//! The tick (`GAME_UPDATE_TICKS`) is the ledger's tick step and the render
//! is the frame step, so neither is an item here.

use guest_layout::points::{self, Point};
use hooks::{Builder, Feature, Manifest};

pub const ID: &str = "frame-items";

/// The items, in the order the loop runs them, with the row each charges.
pub const ITEMS: &[(&Point, &str)] = &[
    (&points::LOOP_TRANSITION_MAP, "transition_map"),
    (&points::LOOP_TRANSITION_STATE, "transition_state"),
    (&points::LOOP_INPUT_POLL, "input_poll"),
    (&points::LOOP_INPUT_DECODE, "input_decode"),
    (&points::LOOP_FRAME_TIMING, "frame_timing"),
    (&points::NETWORK_PRE_UPDATE, "network_receive"),
    (&points::LOOP_TICK_BUDGET, "tick_budget"),
    (&points::PLAYER_CONTROL_PREPARE, "control_prepare"),
    (&points::NETWORK_POST_UPDATE, "network_send"),
    (&points::GAME_UPDATE_FRAME, "frame_update"),
    (&points::CAMERA_DIRECTOR, "director"),
    (&points::CAMERA_OBSERVER, "observer"),
    (&points::LOOP_RUMBLE, "rumble"),
    (&points::SOUND_UPDATE, "sound"),
];

pub struct FrameItems;

impl Feature for FrameItems {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "The main loop's items as frame ledger rows").doc("docs/extensions/agent/agent-api-sim.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), hooks::BuildError> {
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        for &(point, row) in ITEMS {
            b.raw().observe_before(point, "time the loop item", move |_| timeline::frame_rows::enter(row));
            b.raw().observe_after(point, "time the loop item", move |_| timeline::frame_rows::exit(row));
        }
        Ok(())
    }
}

pub fn install(registry: &mut hooks::Registry) -> anyhow::Result<()> {
    registry.add(&FrameItems).map_err(|e| anyhow::anyhow!("frame items: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_has_its_own_point_and_row() {
        let mut rows: Vec<_> = ITEMS.iter().map(|(_, r)| *r).collect();
        rows.sort_unstable();
        rows.dedup();
        assert_eq!(rows.len(), ITEMS.len());
        let mut at: Vec<_> = ITEMS.iter().map(|(p, _)| p.base).collect();
        at.sort_unstable();
        at.dedup();
        assert_eq!(at.len(), ITEMS.len());
    }

    #[test]
    fn the_feature_hooks_each_item_before_and_after() {
        use hooks::{Base, Registry, Switches};
        let mut registry = Registry::new(Switches::defaults());
        install(&mut registry).unwrap();
        let plan = registry.build(&Base).unwrap();
        for &(point, _) in ITEMS {
            let chain = &plan.chains[&point.base];
            assert_eq!(chain.observe_before.len(), 1, "{}", point.name);
            assert_eq!(chain.observe_after.len(), 1, "{}", point.name);
        }
    }
}
