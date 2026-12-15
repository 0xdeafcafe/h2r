# Halo 3 texture packs: repeated bytes on disk

## 2026-12-14

Measured on one store after importing 010–040 and the 11 multiplayer maps
(converter `h3.245`). Sizes came from `du` and `stat`; texture duplicates were
found by hashing each texture in each `textures.h2tp`, and whole-file
duplicates with `cmp -i 12`, which skips the header checksum.

| | bytes |
|---|---|
| `<data>/materials` | 16.8 GB |
| textures repeated in an earlier pack | 13.5 GB |
| whole packs equal apart from the header | 1.84 GB (`030_outskirts-bsp1`/`2`, `-bsp3`/`4`, `-bsp5`/`6`, `040_voi-bsp0`/`-source-bsp0`) |
| `010_jungle-bsp1` repeated from `bsp0` | 357 of 359 MB |

The repeats come from one pack being written per BSP slot and per source BSP
(`h3_store_level.rs` `convert_and_enter`, `h3_store_import.rs`
`texture_packs`). Neighbouring slots share most of their textures.
`h3_store_packs::PackFiles` clones a pack that is equal apart from its
header, which covers only the whole-file case.

Proposal, not built: keep each texture once in the content-addressed raw
store (`<data>/tags/raw`, `put_raw`), and make each pack an index of a
header, the lightmap checksum and a raw key per texture. Every reader would
change: `native_world_glue::halo3_textures`, the web runtime's content
([web-content.md](../../../apps/web-runtime/web-content.md)) and live art
(`live_store_looks`). Raw pruning (`named_raws`) would also have to count
pack keys as references.

## 2026-12-15

Built as proposed: a pack is an index of raw keys (pack version 2, with no
CONVERTER raise; an import rewrites version 1 packs in place) and the raw
prune counts its hashes ([import.md](../import.md), "Texture
packs share their pixels"). Not re-measured on a full store yet; by the
table above a full disc's packs should take about 3.3 GB of pixels (16.8
less the 13.5 GB of repeats) plus 52 bytes a map for the indexes. The
import's `texture packs: <n> MiB of maps, <m> MiB of it new in the store`
line gives the figure for a run.
