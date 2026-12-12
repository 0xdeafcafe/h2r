# Object evidence

Evidence and measurements for [objects.md](../objects.md). Nothing here states what the code does; the design page does.

## 2026-12-12

At `6ae32b6cf6`, a direct read of the owner's Halo 3 Xbox 360 disc found 143 phantom children across the eleven multiplayer maps. All 143 had their parent phantom's index at child `+0x1e`. In 48 cases this differed from the force selected by the material. Every material named an in-range force.

To reproduce, read each `phmo` block at `+0x18c` in map order. For each phantom follow the type and index at `+0x10/+0x12` to the sphere, pill, box or polyhedron. Compare that child's `+0x1e` with the position in the phantom block. Follow the child's material index at `+4` to `materials` (root `+0x64`, stride 12), take its signed 16-bit index at `+8` and read the marker at `phantom_types[index] +8` (root `+0x34`, stride 0x68).

| Guardian model | Child order | Force markers in child order |
|---|---|---|
| `holy_light_guardian` | `rise_out`, `rise_up` | `out`, `up` |
| `man_cannon_guardian_ii` | large launch box, small trigger, two exit boxes | `out`, `up`, `out2`, `out3` |
| `man_cannon_guardian_iii` | small trigger, large launch box, two exit boxes | `up`, `out`, `out2`, `out3` |

Both man cannons have zero direction acceleration on `up`. The `out` acceleration and speed limit are both 11.2 for II and 9.3 for III. Construct's `rise_out` and `rise_up` also resolve to the matching markers through their materials. Halo 2 reads the same material field in `havok_agent::phantom_release` at `0x1d2154`. The Guardian bindings are covered by `disc_guardian_lift_and_cannons_bind_forces_to_their_materials` in `h3-convert`.

A second check at `e63b955110` read the Halo 2 multiplayer store. To reproduce, follow the `phmo` tag rows in the `cache_type 1` map manifests, deduplicating by path and variant. Read each type 6 element (root `+0x108`, stride 0x20), follow its `+0xc` child and compare the wrapper's `+0x1c` to the child's material at `+4`.

All 38 wrappers across 24 distinct model paths agreed with their child materials. All 38 children had the wrapper index at `+0x1e`, with 14 differing from the material's force index. Dune's watchtower base has wrapper indices 0 and 1, callback keys 1 and 2, and force indices 1 and 0. The [retail callback code](../../../formats/tags/collision.md#phantom-types) confirms the key lookup on entry, update and exit.

## 2026-12-05

Method: reads of `guardian.map` on the owner's `halo3.iso`, by script and by the disc-tier tests. Reproduce: `cargo xtask test --disc -p h3-convert` (the rows that name a `disc_*` test), or the script named in the row.

### Evidence

| Fact | Label |
|---|---|
| Halo 3 object header: `+0x00` type, `+0x04` bounding radius, `+0x08` offset, `+0x34` the `hlmt` reference | Code, `h3-map` `defs/scen.txt`; every read checks the reference's group (`objects::reference`) |
| Halo 3 `hlmt`: render model `+0x00`, collision `+0x10`, animation `+0x20`, physics `+0x30` | Assembly's retail Halo 3 plugin; checked by group on every read |
| The `hlmt` materials are read by index with no bound check | E `0x000d8ae0` |
| Render model side streams: slot 2 vertex colour (declaration 14, 12 bytes, channels in `[0, 1]`), slot 3 PRT (9: `ceil(n / 4)` 4-byte elements; 10: 4 bytes; 11: 12 bytes, one per vertex) | V, every Guardian render model ([notes/2026-12-05-model-vertex-streams.md](2026-12-05-model-vertex-streams.md)); `disc_guardian_s_render_models_read_with_their_side_streams` |
| Machine type platform has no behaviour of its own | E `0x001153ee`, `0x0011557e` (`tags::defs` `devi.txt`) |
| Crates get rigid bodies from their `phmo`; motion 5 is Havok's fixed motion | E `0x001c35f0`, the table at `0x001d5bd4` ([collision.md](../../../formats/tags/collision.md), "Which objects get bodies") |
| Retail crate placements, palettes, `bloc`, `hlmt +0x20` and BSP physics slots | V, `objects_tests::disc_retail_crates_are_laid_out_as_the_conversion_writes_them` (`$H2_DISC`) |
