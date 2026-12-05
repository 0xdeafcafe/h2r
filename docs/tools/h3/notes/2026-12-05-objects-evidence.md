# Object evidence

Evidence and measurements for [objects.md](../objects.md). Nothing here states what the code does; the design page does.

## 2026-12-05

Method: reads of `guardian.map` on the owner's `halo3.iso`, by script and by the disc-tier tests. Reproduce: `cargo xtask test --disc -p h3convert` (the rows that name a `disc_*` test), or the script named in the row.

### Evidence

| Fact | Label |
|---|---|
| Halo 3 object header: `+0x00` type, `+0x04` bounding radius, `+0x08` offset, `+0x34` the `hlmt` reference | Code, `h3map` `defs/scen.txt`; every read checks the reference's group (`objects::reference`) |
| Halo 3 `hlmt`: render model `+0x00`, collision `+0x10`, animation `+0x20`, physics `+0x30` | Assembly's retail Halo 3 plugin; checked by group on every read |
| The `hlmt` materials are read by index with no bound check | E `0x000d8ae0` |
| Render model side streams: slot 2 vertex colour (declaration 14, 12 bytes, channels in `[0, 1]`), slot 3 PRT (9: `ceil(n / 4)` 4-byte elements; 10: 4 bytes; 11: 12 bytes, one per vertex) | V, every Guardian render model ([notes/2026-12-05-model-vertex-streams.md](notes/2026-12-05-model-vertex-streams.md)); `disc_guardian_s_render_models_read_with_their_side_streams` |
| Machine type platform has no behaviour of its own | E `0x001153ee`, `0x0011557e` (`tags::defs` `devi.txt`) |
| Crates get rigid bodies from their `phmo`; motion 5 is Havok's fixed motion | E `0x001c35f0`, the table at `0x001d5bd4` ([collision.md](../../formats/tags/collision.md), "Which objects get bodies") |
| Retail crate placements, palettes, `bloc`, `hlmt +0x20` and BSP physics slots | V, `objects_tests::disc_retail_crates_are_laid_out_as_the_conversion_writes_them` (`$H2_DISC`) |
