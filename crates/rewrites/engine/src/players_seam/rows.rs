//! The players' rows as the driver's `World` rows (docs/rewrites/sim-world/sim-world.md,
//! "World rows and callouts"): rows 1, 2 and 18. The steps are `sim_players`,
//! pure over the stores; these bodies run them over the `Access` the driver
//! builds. Rows 1 and 18 take their stores out of the world for the system's
//! run and make the guest calls they still need as the declared callees of
//! [`super::calls`] ([`super::seams`]). A row's guest side is the seam in
//! [`super`].

use sim_objects::ObjectTable;
use sim_players::PlayersState;
use sim_players::input_random as random;
use sim_players::system::{Stores, after, before};
use sim_world::{Access, Rng, StoreId, Tick};

use super::calls;
use super::seams::{Seams, exchange};
use crate::sim_tick::{Callouts, RowFuture, WorldRow};

/// Row 1 (`players_before`): the spawn scans and the per-player records.
pub const BEFORE: WorldRow = WorldRow { body: before_body, callees: calls::BEFORE };
/// Row 2 (`input_random`): no callee.
pub const RANDOM: WorldRow = WorldRow { body: random_body, callees: &[] };
/// Row 18 (`players_after`): the counters, replies and records.
pub const AFTER: WorldRow = WorldRow { body: after_body, callees: calls::AFTER };

fn random_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, _: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        let input = a.read(StoreId::Input).input.random.clone().map(|sticks| random::RandomInput { sticks });
        random::input_random(a, input.as_ref());
        Ok(())
    })
}

/// The row's stores out of the world: the players, the object table and
/// the stream. Each is declared by the row's sets, or the access panics
/// with the row's and the store's names.
fn take(a: &mut Access<'_>) -> (PlayersState, ObjectTable, Rng) {
    a.write(StoreId::Players);
    a.write(StoreId::Objects);
    a.write(StoreId::Rng);
    let mut stores = (PlayersState::default(), ObjectTable::default(), Rng::new(0));
    exchange(a.lend(), &mut stores.0, &mut stores.1, &mut stores.2);
    stores
}

/// The stores back in the world.
fn put(a: &mut Access<'_>, mut stores: (PlayersState, ObjectTable, Rng)) {
    exchange(a.lend(), &mut stores.0, &mut stores.1, &mut stores.2);
}

fn before_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        let mut stores = take(a);
        let env = stores.0.env.clone();
        let done = {
            let mut st = Stores::new(&mut stores.0, &mut stores.1, &mut stores.2);
            before::run(&mut st, &env, &mut Seams::new(&mut *a, c)).await
        };
        put(a, stores);
        done
    })
}

fn after_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        let mut stores = take(a);
        let env = stores.0.env.clone();
        let done = {
            let mut st = Stores::new(&mut stores.0, &mut stores.1, &mut stores.2);
            after::run(&mut st, &env, &mut Seams::new(&mut *a, c)).await
        };
        put(a, stores);
        done
    })
}
