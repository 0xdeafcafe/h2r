//! The engine that last moved each vehicle and biped, and the tick it did:
//! `world.object`'s `drive.moved_by` and `physics.moved_by`, and
//! `probe.move`'s rows (docs/extensions/agent/agent-api-world.md).

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use crate::movement::MovementModel;

static MOVERS: Mutex<Option<HashMap<u32, (u32, MovementModel)>>> = Mutex::new(None);

/// Entries past this are dropped whole (a long session's dead datums).
const KEPT: usize = 4096;

pub(crate) fn note(object: u32, tick: u32, model: MovementModel) {
    let mut movers = MOVERS.lock().unwrap_or_else(PoisonError::into_inner);
    let map = movers.get_or_insert_with(Default::default);
    if map.len() >= KEPT && !map.contains_key(&object) {
        map.clear();
    }
    map.insert(object, (tick, model));
}

/// The tick `object`'s update last moved it and the engine that did:
/// [`MovementModel::Halo2`] for Halo 2's update, otherwise the registered
/// step's model.
pub fn mover(object: u32) -> Option<(u32, MovementModel)> {
    MOVERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()?
        .get(&object)
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mover_is_the_last_engine_noted_for_the_object() {
        let object = 0xe7b2_0c41;
        assert_eq!(mover(object), None);
        note(object, 40, MovementModel::Halo1);
        note(object, 41, MovementModel::Halo2);
        assert_eq!(mover(object), Some((41, MovementModel::Halo2)));
    }
}
