//! The players' rows as the driver's `World` rows (docs/engine/sim-world.md,
//! "World rows and callouts"): row 2 here; the steps are `sim_players`,
//! pure over the stores, and these bodies run them over the `Access` the
//! driver builds. A row's guest side is the seam in [`super`].

use sim_players::input_random as random;
use sim_world::{Access, StoreId, Tick};

use crate::sim_tick::{Callouts, RowFuture, WorldRow};

/// Row 2 (`input_random`): no callee.
pub const RANDOM: WorldRow = WorldRow { body: random_body, callees: &[] };

fn random_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, _: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        let input = a.read(StoreId::Input).input.random.clone().map(|sticks| random::RandomInput { sticks });
        random::input_random(a, input.as_ref());
        Ok(())
    })
}
