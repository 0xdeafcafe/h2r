//! The campaign squad arrays' reservation (docs/games/h1-runtime/ai-control.md, "Roster and storage").
//!
//! The arrays are the engine's AI pools (`engine::ai_pools`): this feature asks them for
//! [`squads::LIMIT`] squad rows and an actor-state row behind the group array for each actor
//! slot, and sets the squad header's count for each map before activation.

use engine::ai_pools::{self, Reservation, squads};
use hooks::{BuildError, Builder, Flow, Manifest, SnapshotPolicy, points};

/// What a converted campaign asks of the squad arrays.
pub const RESERVATION: Reservation = Reservation {
    squad_rows: squads::LIMIT as u32,
    group_tail_per_actor: squads::ACTOR_STATE_SIZE,
};

pub struct SquadStorage;

impl hooks::Feature for SquadStorage {
    fn manifest(&self) -> Manifest {
        Manifest::new("campaign-squad-pools", "Reserve native campaign squad storage")
            .doc("docs/games/h1-runtime/ai-control.md")
    }

    fn build(&self, b: &mut Builder<'_>) -> Result<(), BuildError> {
        // Built before the game's `ai-pools`, which makes the arrays with it.
        ai_pools::reserve(RESERVATION);
        b.raw().before(&points::AI_SQUADS_INITIALIZE, "set squad capacity before activation", |call| {
            let mut guest = call.ctx.runtime().memory();
            let made = ai_pools::squads_made(&*guest);
            if let Err(f) = made.and_then(|(count, rows)| squads::prepare(&mut *guest, count as usize, rows as usize)) {
                logging::gap!(
                    (),
                    "campaign-squad-pools gap: the squad arrays were not made with the reservation, or the scenario's squads pass its rows ({:#x}); the header keeps its count",
                    f.addr
                );
            }
            Ok(Flow::Continue)
        });
        // The script pools and the syntax bitmap a converted scenario needs
        // are sized for every map by the game's `hs-runtime` feature
        // (engine::hs_pool, engine::hs_syntax).
        b.snapshot(SnapshotPolicy::Stateless);
        Ok(())
    }
}
