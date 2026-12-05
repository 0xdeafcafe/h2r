# Bitmap evidence

Evidence and measurements for [bitmaps.md](../bitmaps.md). Nothing here states what the code does; the design page does.

## 2026-12-05

Method: reads of `guardian.map` on the owner's `halo3.iso`, by script and by the disc-tier tests. Reproduce: `cargo xtask test --disc -p h3map -p h3-assets` (the rows that name a `disc_*` test), or the script named in the row.

### Evidence

| Claim | Label | Where |
|---|---|---|
| Tile offsets for 1 to 16 byte blocks | Test | `xenos::tests::known_offsets`, `offsets_do_not_collide` |
| Tile then untile is the identity; short surfaces are refused | Test | `tile_then_untile_round_trips`, `untile_refuses_a_short_surface` |
| Level pitch, height and tail rules | Test | `xenos::tests` (`mip_pitches_are_powers_of_two`, tall, wide and thin chains, `packed_from_thresholds`) |
| Datum, segment, hires and refusal rules | Test | `bitmap_tests::locate_*` |
| Every format's decode, endian swap, cube, array, volume | Test | `bitmap_tests.rs` |
| Halo 2 layout, swizzle, linear fallback, normals, refusals, store | Test | `h3-assets/src/tests.rs` |
| Every Guardian bitmap locates, untiles and decodes, except the empty and interleaved ones | S: seen on a contact sheet of 44 decoded images from a Python mirror of this reader; verify with `disc_every_guardian_bitmap_decodes` | `h3map` disc tier |
| Every Guardian bitmap converts, except the named refusals | S | `h3-assets` `disc_every_guardian_bitmap_converts` |

The maths is written from the layout and checked against Guardian's data. Blamite was read for names only; no code is copied.
