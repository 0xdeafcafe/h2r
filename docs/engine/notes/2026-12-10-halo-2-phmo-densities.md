# Halo 2 physics-model densities (2026-12-10)

What the retail `phmo` tags say a vehicle, crate or hand-held object weighs per cubic world unit, and so how it floats. Behind `sim_objects::phmo_floats` ([water.md](../native-render/water.md), "Waves as simulation state").

## Method

Measured on the disc's own tags at parent commit `55da7b9af1`, before the reader was written (no cargo ran in the lane): `h2 collision <map> <tag> --group phmo --obj FILE` writes each convex shape as a mesh (boxes and polyhedra exactly; spheres and pills tessellated, so a little under their volume), and the volume is the sum of the meshes' signed tetrahedra. The mass is the tag's root `mass` (equal to the sum of its rigid bodies' masses on every row). The Rust reader computes the same quantities from the tag's bytes; its table is the ignored disc test `phmo_floats_disc_table` (`crates/engine/sim-bridge/tests/phmo_floats_disc.rs`), which asserts each density within 0.02 of this table and prints its own.

Reproduce: `cargo xtask test -p sim-bridge --disc -E 'test(phmo_floats_disc)' -- --nocapture` with `H2_DISC` set.

## Units

| Quantity | Value |
|---|---|
| shape lengths | world units, 1 wu = 3.048 m |
| `phmo` mass | kilograms (a mass is a Havok kg; unverified against the engine's Havok scale) |
| water | 1000 kg / m^3 = 28,316.85 mass per wu^3 |
| density against water's 1 | `mass / (volume_wu3 * 28316.85)` |

Halo 1's source (`h1_sim::floats`) gives `phys` mass over its point volumes (`mass / density`) over the part's `water_density`, both in the part's own units; Halo 3's `vehi` extension carries the class value of the model's water material. Both are a body's density against water's 1, the quantity `buoyancy::Floater::density` is, so the three sources feed one step. The 3.048 conversion is what decides float or sink: the same masses and volumes with 1 wu = 1 m put the Warthog at 6.5 and everything on the disc under water.

## Table

| Tag | Mass | Volume (wu^3) | kg / m^3 | Density | Box (wu) |
|---|---|---|---|---|---|
| warthog | 3,855.4 | 0.593 | 229.5 | 0.230 | 1.80 x 0.86 x 0.54 |
| ghost | 1,526.1 | 0.239 | 225.8 | 0.226 | 1.21 x 1.07 x 0.46 |
| banshee | 3,355.3 | 2.237 | 53.0 | 0.053 | 1.66 x 2.29 x 1.09 |
| scorpion | 52,011.3 | 5.154 | 356.4 | 0.356 | 3.13 x 2.26 x 1.09 |
| wraith | 26,569.0 | 2.657 | 353.2 | 0.353 | 2.76 x 2.87 x 0.87 |
| spectre | 9,038.6 | 1.391 | 229.5 | 0.230 | 1.89 x 1.53 x 0.80 |
| pelican | 80,000 | 44.147 | 64.0 | 0.064 | 10.00 x 7.68 x 3.07 |
| phantom | 80,000 | 242.366 | 11.7 | 0.012 (floor 0.05) | 10.82 x 6.74 x 8.14 |
| crate_packing (and crate_tech) | 592.3 | 0.0911 | 229.5 | 0.230 | 0.45 cube |
| crate_packing_giant | 4,738.5 | 0.729 | 229.5 | 0.230 | 0.90 cube |
| crate_space | 2,266.9 | 0.349 | 229.5 | 0.230 | 0.85 x 0.50 x 0.90 |
| drum_55gal, fusion_coil | 186.1 | 0.0286 | 229.5 | 0.230 | 0.28 x 0.28 x 0.45 |
| drum_12gal | 2.05 | 0.0014 | 53.0 | 0.053 | 0.11 x 0.11 x 0.16 |
| blitzcan | 4.41 | 0.0029 | 53.0 | 0.053 | 0.20 x 0.07 x 0.21 |
| gravity_hammer | 57.5 | 0.0088 | 229.5 | 0.230 | 0.25 x 0.21 x 0.88 |
| plasma_cannon (fixed) | 30.7 | 0.0205 | 53.0 | 0.053 | 0.32 x 0.44 x 0.35 |
| assault_bomb | 0.552 | 0.0004 | 53.0 | 0.053 | 0.10 cube |
| ball (oddball) | 0.402 | 0.0003 | 49.5 (sphere mesh, 53.0 exact) | 0.050 | 0.09 cube |
| jackal_shield | 2.08 | 0.0165 | 4.4 | 0.004 (floor 0.05) | 0.08 x 0.86 x 0.59 |

The box column is the extent of every convex shape of the tag in one space; the reader's box is the heaviest body's (and the bodies on its node), so a multi-body model is a little narrower.

Most weapons have no `phmo` (the battle rifle and the rest are `coll` only): they have no body to float.

## What the numbers say

- Mass over volume per cubic world unit is a few round numbers across the disc: 6,500 (Warthog, Spectre, crates, drums, the hammer: 229.5 kg/m^3 once a wu is 3.048 m), 1,500 (banshee, small gear, the bomb: 53.0), 10,000 (scorpion and wraith). They read as the authoring tool's material densities; the tool fixes a mass from a volume and a density, so a density from the tag is the material, not a measurement of the model.
- Every retail body is under water's density, so every vehicle and crate floats. The ghost floats at the Warthog's density. There is no per-class override: nothing the numbers show needs one.
- The hulls are convex solids, not shells: a hollow hull is already counted at the density its mass over its hull volume gives, which is the density a floating hull has.
- The step's push is `mass / density * frac * g` per body, so a body wholly under is lifted at `g / density` (18 wu/s^2 for the Warthog against gravity's 4.17) and settles with its box under by a share of its height that grows as the density rises. A very light body (the phantom's 0.012) would turn the step's spring faster than the tick on a hand-sized box, so the density has the floor `phmo_floats::MIN_DENSITY` (0.05, the oddball's), which only the phantom and the jackal shield reach.
- Densities are the shape-volume density, not the box's: the Warthog's hull fills 0.71 of its box, so its box is lifted as a 0.23 body though the box it stands in is 0.16 of water's.
