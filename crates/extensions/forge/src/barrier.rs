//! Enable sink for the collision-only block-out pieces.

use crate::{Endpoint, OpId, Session, World};

impl Session {
    /// Apply the barrier's enable level. The placement and its definition
    /// stay in the document when the live collision object is absent.
    pub fn set_barrier_enabled(
        &mut self,
        world: &mut impl World,
        id: OpId,
        enabled: bool,
    ) -> Result<(), String> {
        if !self
            .piece(Endpoint::Added(id))
            .is_some_and(|piece| piece.def.is_barrier())
        {
            return Err("That placement is not a barrier.".into());
        }
        let was_disabled = self.disabled_barriers.contains(&id);
        if was_disabled == !enabled {
            return Ok(());
        }
        if enabled {
            self.disabled_barriers.remove(&id);
        } else {
            self.disabled_barriers.insert(id);
        }
        let document = self.document().clone();
        if let Err(error) = self.update_world(world, &document, true) {
            if was_disabled {
                self.disabled_barriers.insert(id);
            } else {
                self.disabled_barriers.remove(&id);
            }
            return Err(error);
        }
        Ok(())
    }
}
