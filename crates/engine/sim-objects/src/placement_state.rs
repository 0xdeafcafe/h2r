//! What the object placement system remembers between structures: the
//! structure its objects were last matched to. The pass that matches them to
//! a structure does nothing when the index is this one
//! (docs/engine/engine/world-teardown.md, "The table", row 57).

/// The placement system's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacementState {
    /// The structure the objects were last matched to.
    pub placed_structure: Option<u16>,
}

impl PlacementState {
    /// A new map has matched its objects to no structure yet.
    pub const fn for_new_map() -> Self {
        Self {
            placed_structure: None,
        }
    }

    /// The stored index: all ones for no structure.
    pub const fn structure_word(self) -> u16 {
        match self.placed_structure {
            Some(index) => index,
            None => u16::MAX,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_map_differs_from_every_structure() {
        let state = PlacementState::for_new_map();
        assert_eq!(state.placed_structure, None);
        assert_eq!(state.structure_word(), 0xffff);
        assert_eq!(
            PlacementState {
                placed_structure: Some(3)
            }
            .structure_word(),
            3
        );
    }
}
