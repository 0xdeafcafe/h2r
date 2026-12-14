# Exporting a cache for another engine (`h2 cache export`)

Status: Partly built. The Xbox and port targets are built; the MCC target is refused, as nothing writes its container or its tag layouts.
Code: `crates/formats/map/src/target.rs` (`CacheTarget`), `crates/formats/tags/src/cache_export.rs` (`export`, `export_map`), `crates/apps/h2-tools/src/cache_cmd.rs`. Tests: `crates/formats/tags/src/cache_export/tests.rs`.
Switch: none.

| Target | Engine | What the export does | State |
|---|---|---|---|
| `xbox` | retail Halo 2 on the Xbox (build `02.09.27.09809`) | takes out what this engine added, holds the map to retail's bounds, lays it out again | Built |
| `port` | this engine | checks the map reads and its checksum holds; writes the source's bytes | Built |
| `mcc` | Halo 2 in The Master Chief Collection (PC) | refused | Design, [MCC](#mcc) |

```mermaid
flowchart LR
  M[map file] --> D[TagSet::from_map]
  D --> E[cache_export::export]
  E --> B[TagSet::build]
  B --> R[read back, checksum]
  R --> O[cache file]
  M -- port --> O
```

A map this engine builds is retail's v8 container with more in it
([map-builder.md](map-builder.md)). An export is a pass over the builder's
`TagSet` before it is laid out, so it works on a decomposed map file
(`export_map`) and on a set a build pipeline holds (`export`). The rule that
must hold: an export for retail of a retail map that gained only this
engine's content is the retail map again, byte for byte (**Test**
`a_retail_map_that_gained_our_tags_exports_back_byte_for_byte`).

## What this engine adds, and what the Xbox export does with it

| Added | Where | Xbox export |
|---|---|---|
| Tags of groups retail lacks (`clds`, `wrld`, a converter's store entries) | the tag index | removed, with the group's record; an alias of a removed tag goes with it |
| References to those tags | tag references, datums, mark-and-datum pairs | nulled (below) |
| Engine extension areas ([tag-definitions.md](../tags/tag-definitions.md), "Engine extensions") | past the retail root of a group with `retail=` | removed (below) |
| Index tables moved into the metadata ([map-builder.md](map-builder.md), "Adding tags to a pinned map") | the end of the ordinary metadata | dropped; the builder writes the index in the index region when it fits there again |
| Raised bounds: file size, tag memory, netgame equipment | `map::writer`, `map::limits` | retail's set on the `TagSet`; an entry count over retail's is a refusal |
| Records after the map's end (areas, the Forge record) | after the declared file | not carried: the builder writes the declared file only |

A group is retail's when it is one of the 119 records of a retail group
table (`map::target::is_retail_group`; **V** the same table in both maps of
`h2x/`). `map::target::retail_groups` is that table, for a set built from
nothing.

### References

| The reference is | In | Found by | Becomes |
|---|---|---|---|
| a tag reference | a built tag | its `TagRef` fixup | null |
| a datum | a built tag | its `TagId` fixup | null; two zero words when a mark precedes it |
| a tag reference | a pinned tag, or metadata no tag owns | the removed tag's group and datum as two consecutive words, at any offset | `ffffffff ffffffff` |
| a mark and a datum (`cache_export::MARKS`: `H1MV`) | either | the mark and the datum as two consecutive words | two zero words, as retail leaves the pair |
| the datum alone, at a 4-byte boundary | a pinned tag | the word | left, and listed in `Report::suspect` |

A pinned tag's bytes are not described, so a lone word equal to a datum is
not known to be a reference; 64 matching bits are. A `TagOffset` into a
removed tag (an array of a kept tag inside it) stops the export.

### Extension areas

A map carries no format table ([source-formats.md](../tags/source-formats.md)),
so a root is known to have an area by its signature word: `h2ex` at
`retail` with the root running to Halo 3's end, or at `h1` with the root
running to the definition's size (`cache_export::area_end`). This is the
one reader of the signature.

| Root | Export | `Area::cut` |
|---|---|---|
| built, and the area ends it | cut back to the retail size; the area's fixups and their arrays go | true |
| pinned, or built as one block in its source layout | the area zeroed where it lies; its arrays stay in place with nothing naming them | false |

### Compaction of a pinned map

The removed tags' slots at the end of the index are popped, so the entry
table is as long as it was. The group and entry tables an earlier build
moved into the metadata are zeroed out of the unowned ranges
(`Report::stale_index`), and the metadata ends on the page after its last
byte in use (`Report::freed`). The string table keeps every string: a
pinned tag may hold any index.

The file keeps the source's layout otherwise. A build that added a tag to a
retail map moved the name tables behind the raw data and zeroed the index
bytes after the entries (`PinnedImage::clear_index_tail`); the export does
not move them back. `derelict.map` of `h2x/` with the sky package's
`sky\clouds.clds` exports with the tag gone and every byte of tag memory
equal to the disc's; the file differs in the header, the position of the
name tables (0x40a00 bytes longer) and the zeroed index tail (**V**
`h2 package build content/sky`, `h2 cache export --target xbox`, `cmp`).

## Bounds

| Bound | `xbox` | `port` | Enforced by |
|---|---|---|---|
| File size, multiplayer and main menu | `0x05000000` | `0x0c800000` | `TagSet::file_size_limit`, at layout |
| File size, campaign | `0x11800000` | `0x11800000` | the same |
| Tag memory (header `+0x1c`) | the largest map of the type that shipped for the Xbox: the disc's (`writer::retail_max_metadata_size`), and for multiplayer `target::XBOX_SHIPPED_MULTIPLAYER_METADATA` (**V** `highplains2` of `h2x/`) | the disc's largest plus the arena's growth (`writer::max_metadata_size`) | `TagSet::metadata_limit`, at layout |
| Netgame equipment entries | 100 | 255 | `Report::refused`, before layout |

`TagSet::metadata_limit` replaces the builder's own bound, which lets a map
stay as large as its source: an export's source is this engine's map, so
its size is no evidence retail loads it. The multiplayer bound is above the
disc's because maps shipped later are: the Map Pack's `turf`
([map-builder.md](map-builder.md), "Layout") and `highplains2`, the largest
on file. The Map Pack's `gemini` and `triplicate` have not been measured
against it.

## Commands

```sh
h2 cache check maps/riverworld.map                 # what an Xbox export would change or refuse
h2 cache export maps/riverworld.map --target xbox --out /tmp/xbox/riverworld.map
h2 cache export maps/riverworld.map --target port --out /tmp/port/riverworld.map
```

| Command | Does |
|---|---|
| `export MAP --target T --out FILE` | writes the export and prints its report; `--json` prints it as JSON, `--force` overwrites |
| `check MAP [--target T]` | prints the report (default target `xbox`), lays the export out in memory to test the bounds, writes nothing; fails when the target cannot run the map |

`MAP` is a map file. A report with a refusal writes nothing.

## Rules and limits

- The export removes this engine's content; it does not convert content
  retail cannot run. A converted Halo 1 or Halo 3 tag keeps the marker
  words its converter wrote in retail padding, its values a retail field
  reads differently (a function kind, a weapon type past retail's) and its
  shader references; with its `rmsh` or `h1mv` entry removed it has a null
  reference where the entry was.
- Retail's tag memory bound is per cache type, from the disc, not a
  constant of the loader ([map-format.md](map-format.md), "Growing the
  metadata").
- A map whose scenario or globals is of a group retail lacks, or whose BSP
  region holds such a tag, stops the export.

## MCC

Halo 2 in The Master Chief Collection reads a different container and PC
tag layouts. `export` answers `cache_export::MCC_REFUSAL` for it.

| Part | Xbox v8 (built) | Halo 2 Vista v8 | MCC |
|---|---|---|---|
| Version, build string | 8, `02.09.27.09809` | 8, `11081.07.04.30.0934.main` (**V** `h2pc/`) | 13 (10 on older builds), empty (**S**) |
| Header | `0x800` | `0x800`, its own field offsets (the build string at `+0x12c`, **V**) | its own layout, compressed sections (**S**) |
| Tag index pointers | virtual addresses from `0x80061000` | offsets from the index start (**V**) | as Vista (**S**) |
| Tags in the shared maps | none: shared maps hold raw data only | index slots from 10000 name tags of `shared.map` (**V** the globals datum of `needle.map`) | as Vista (**S**) |
| Group table | 119 groups | 120: adds `pixl` and `mcsr`, lacks `fkcu` (**V**) | as Vista (**S**) |
| Shaders | NV2A programs in `vrtx` and `spas` | DirectX 9 programs, `pixl` tags | as Vista (**S**) |

The **S** rows are from public descriptions of the format and have no MCC
map on the owner's machine to verify them.

## Not verified

- No exported map has been loaded by retail Halo 2 on an Xbox or in an
  emulator. The byte-for-byte test shows a retail map survives the round
  trip; it does not show retail accepts a map whose tags this engine's
  tools built.
- Real maps exported so far: two retail maps of `h2x/` and a map this
  engine built, byte for byte, and one retail map with a `clds` tag added
  ("Compaction of a pinned map"). No real map with a cleared reference,
  an extension area or a converted Halo 1 or Halo 3 tag has been exported;
  those are shown on synthetic maps only.
- Whether retail tolerates a null slot where a removed tag sat in the
  middle of the index, beyond the null slots retail maps already have.
