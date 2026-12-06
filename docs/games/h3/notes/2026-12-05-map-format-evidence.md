# Map container evidence

Evidence and measurements for [map-format.md](../map-format.md). Nothing here states what the code does; the design page does.

## 2026-12-05

Method: reads of `guardian.map` on the owner's `halo3.iso`, by script and by the disc-tier tests. Reproduce: `cargo xtask test --disc -p h3-map` (the rows that name a `disc_*` test), or the script named in the row.

### Evidence

| Claim | Label | Where |
|---|---|---|
| Container, masks, index, names parse for a multiplayer map | V | `disc_guardian_opens` |
| `shared.map`, `campaign.map` have no tags, `mainmenu.map` does | V | `disc_resource_only_maps_open` |
| Every page of a multiplayer map inflates to its recorded size, from itself and both shared maps | V | `disc_every_guardian_page_decompresses_to_its_recorded_size` |
| Resource owners resolve by index and salt | V | `disc_guardian_opens` |
| Fixup spaces, segment fields, definition data | V (script); Test | [geometry.md](../geometry.md); `resource_data_follows_blocks_into_definition_and_page` |
| Layout of the synthetic container, page checks, bounds | Test | `crates/games/h3-map/src/tests.rs` |
| XGD2 partition offset | Test, V | `xiso::tests::finds_xgd2_partition`, `disc_lists_the_maps` |

Field layouts were re-derived from the retail files. Assembly's retail Halo 3 plugins and Blamite were read for names only; no code is copied. Leaked-build sources and blam-tags' Xbox 360 cache code are not used.
