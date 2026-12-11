# h3-sim

Halo 3 biped movement as a native sim system, beside Halo 2's shields and damage ([h3-bipeds.md](../../../docs/games/h3/bipeds.md)).

## Layout

- `src/seam.rs`: `register`, the `MovementStep` `sim-objects` dispatches to under the `halo3` key.
- `src/lookup.rs`: the marker lookup at object creation: a definition in Halo 3's format (`bipd·h3`, `sim_tags::formats`) has Halo 3's data.
- `src/state.rs`: the per-biped state and its saved layout.
- `src/store.rs`: `H3Store`, the world's `H3` section (saved, hashed).
- `src/biped.rs`: the step the biped update branches to: the ground mode runs, any other mode, or no ground contact, answers `Unported`.
- `src/equipment/`: Halo 3's deployable equipment ([equipment.md](../../../docs/games/h3/equipment.md)): `params` (the kinds and the `eqip` extension's numbers), `rules` (the use and each kind's tick), `state` (the saved item state), and the `EquipmentStep` registered.
- `src/ground.rs`: the ground mode's maths (root motion to velocity, slopes, adhesion, crouch), fused where the XEX fuses.

## Tests

`cargo xtask test -p h3-sim`.
