# Snowbound under the halo3 sandbox: where its tag memory goes

Base: master `c3ade7bd76`. Read only: from the converted store at the owner's data root, no build, no game, no cargo. Reproduce: `python3 -I scripts/h3-tag-memory.py snowbound` (and `deadlock`, `zanzibar`).

`level_sandbox::build_file` for `snowbound` under `halo3` stops with `0xf2d000 used of 0xe2c000` (`map::writer::max_metadata_size(Multiplayer)`: retail's largest multiplayer `+0x1c`, `0x62c000`, plus `arena::GROWTH`, `0x800000`). The report's "metadata 0x4f9000" is not the whole of it: tag memory is the index, the BSP region and the ordinary metadata.

## The split

| Part | Bytes | Share of the bound | Source |
|---|---|---|---|
| BSP region (`snowbound.sbsp`, one structure BSP) | `0xa32412` (10.2 MiB) | 71% | `h3-convert` structure conversion; the same under every sandbox |
| Ordinary metadata, the halo3 sandbox's closure | about `0x4f9000` (5.0 MiB) | 35% | store tags (about `0x3f7000`) plus per-build parts |
| Bound | `0xe2c000` (14.2 MiB) | | |

The sandbox closure here is the level's scenario and globals with each role the level reaches swapped to `content/halo3/sandboxes/halo3.sandbox.yaml`'s tag, plus the sheets (scoreboard, materials, damage). It is an emulation: it lands `0x100000` under the real metadata, which is the per-build parts (sound gestalt, locale rows, bitmap blocks, edited `scnr` and `matg`) and the index.

## The BSP region

Snowbound's `sbsp` is the largest of the eleven (deadlock `0x808ffa`, zanzibar and guardian about `0x6a0000`). By root block:

| Block | Bytes |
|---|---|
| `instanced_geometry_definitions` (`+0x138`, 207 definitions, each with its own collision BSP) | `0x57c848` |
| `collision_bsp` (`+0x14`) | `0x2eb1cc` |
| `data_4c` (`+0x4c`) | `0xf70f8` |
| level MOPP (`+0x1e0`) | `0x61fa0` |
| `structure_leaves` (`+0x2c`) | `0x565c0` |

All 207 definitions are placed (550 instances) and no two are byte-identical, so there is nothing to drop or share inside it.

## The halo3 sandbox's metadata

Tag bytes of the closure by group: `coll` `0xe1000`, `effe` `0x75000`, `jmad` `0x53000`, `rmsh` `0x45000`, `mode` `0x41000`, `prt3` `0x38000`, `bitm` `0x34000`, `vrtx` `0x2c000`, `phmo` `0x2a000`. By folder, Halo 3 objects: warthog `0x47678`, Spartan `0x41bf0`, wraith `0x41720`, rifles `0x2e262`, shade `0x22da6`, scorpion `0x21aba`, Elite `0x1b9f8`. The multiplayer globals' vehicle and weapon lists reach every vehicle role Halo 2's list has, as retail Lockout does with no vehicle on the map (`h2 tags lockout vehi`: warthog, ghost, scorpion, wraith, turret), so a vehicle-less map still carries them. Halo 2 tags left reachable after the swaps (spectre, `h_turret_ap`, plasma turret, `brute_plasma_rifle` first-person graphs) are `0x45000` in all. Per-tag alignment is not a cost (3,541 trees at 4, 96 at 16). The sound gestalt is not the surplus: retail's `ugh!` is 170 to 185 KB for 1,350 sounds.

## Why nothing here was pruned

No tag the halo3 build carries is unreachable or duplicated: every Halo 3 item is a role of the multiplayer lists or a placement, the Elite's 24 first-person graphs are the Elite player's, and Halo 2's 480 multiplayer dialog sounds (eight languages) are retail's own. Cutting the roles Snowbound does not place (about `0x120000` of Halo 3 vehicles) would remove vehicle choices a game type can make, and the Halo 2 sandbox keeps them. The overage is `0x101000`; the BSP alone is `0xa32000`.

## Ways out, for the owner

| Way | Cost | Check |
|---|---|---|
| Measure the pool the loader leaves after a load (`[0x4e6440] - [0x4e642c]`, [scenario-editor.md](../../../tools/scenario-edit/scenario-editor.md) §6) and set the multiplayer bound from it | raising `max_metadata_size` is a change to [map-format.md](../../../formats/map/map-format.md#growing-the-metadata), which says the bound is empirical and the pool unmeasured | a game run per map |
| Raise `arena::GROWTH` | more guest RAM; the arena patch and the snapshot size move | a game run |
| Shrink the converted collision (definitions, level MOPP) | converter work in `h3-convert::structure` | the disc test, then a play check |
| A per-level halo3 sandbox `keep` list that drops the vehicle roles the level does not place | changes what game types can spawn | the owner's call |

Not adopted by this lane: none of these was run, and the lane had no game.

## The bound, measured (2026-12-10)

`memory.tags` on riverworld under `halo3` (local `h2 serve`, master
`bff2b38dcb`): `base 0x80061000`, arena `low_bound 0x61000`,
`high_bound 0x3945000`, `header_total 0xa40000`, and after the load
`low_cursor == high_cursor == 0xaa1000`: `0x12c1e0` has handed every free
page to the pool. A multiplayer map loads into the same arena as a
campaign, so the multiplayer bound is the campaign's (`0xc24000 + GROWTH =
0x1424000`): a map at it leaves the pool what retail's largest campaign
left it. Snowbound's `0xf2d000` fits with `0x4f7000` to spare
(`map::writer::MULTIPLAYER_METADATA_BOUND`).

Reproduce: `h2 serve --settings <dir>` with `game.sandbox = halo3`,
`h2 agent game.load '{"scenario":"riverworld"}'`, `h2 agent memory.tags '{}'`.
