# Exporting a cache for another engine (`h2 cache export`)

Status: Partly built. The Xbox and port targets are built. The Vista and MCC export of a tag set is built (`vista_mcc_tags::export`) and refuses every tag whose raw resources or form it cannot convert; no exported map has been loaded by either engine.
Code: `crates/formats/map/src/target.rs` (`CacheTarget`), `crates/formats/tags/src/cache_export.rs` (`export`, `export_map`), `crates/formats/vista-mcc-tags/src/export.rs` (`to_vista_mcc_map`), `crates/apps/h2-tools/src/cache_cmd.rs`. Tests: `crates/formats/tags/src/cache_export/tests.rs`, `crates/formats/vista-mcc-tags/src/export_tests.rs`.
Switch: none.

| Target | Engine | What the export does | State |
|---|---|---|---|
| `xbox` | retail Halo 2 on the Xbox (build `02.09.27.09809`) | takes out what this engine added, holds the map to retail's bounds, lays it out again | Built |
| `port` | this engine | checks the map reads and its checksum holds; writes the source's bytes | Built |
| `vista` | Halo 2 Vista (Vista/MCC) | converts the tag set to the Vista/MCC layouts, takes templates from donor maps, writes the Vista/MCC container | Partly built, [Vista and MCC](#vista-and-mcc) |
| `mcc` | Halo 2 in The Master Chief Collection (Vista/MCC) | as `vista`, with the MCC layouts and container | Partly built, [Vista and MCC](#vista-and-mcc), [MCC](#mcc) |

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
engine's content has the retail map's index and tag memory again, byte for
byte (**Test**
`a_retail_map_that_gained_our_tags_exports_back_to_its_tag_memory`). A
retail map with nothing of ours exports as the same file (**Test**
`a_retail_map_exports_unchanged_and_clean`).

## What this engine adds, and what the Xbox export does with it

| Added | Where | Xbox export |
|---|---|---|
| Tags of groups retail lacks (`clds`, `wrld`, `wthr`, a converter's store entries) | the tag index | removed, with the group's record; an alias of a removed tag goes with it |
| References to those tags | tag references, datums, mark-and-datum pairs | nulled (below) |
| Engine extension areas ([tag-definitions.md](../tags/tag-definitions.md), "Engine extensions") | past the retail root of a group with `retail=` | removed (below) |
| Index tables moved into the metadata ([map-builder.md](map-builder.md), "Adding tags to a pinned map") | the end of the ordinary metadata | dropped; the builder writes the index in the index region when it fits there again |
| Raised bounds: file size, tag memory, netgame equipment, object placements per type | `map::writer`, `map::limits` | retail's set on the `TagSet`; an entry count over retail's is a refusal |
| Records after the map's end (areas, the Forge record) | after the declared file | not carried: the builder writes the declared file only |
| Script calls retail has not, pictures over the disc's largest, clouds with depth | `scnr`, `bitm` | not this export's: `workspace::xbox::make` puts them right before it ([xbox-export.md](../../apps/studio/xbox-export.md)) |

`cache_export::counts` answers how many entries of each limited kind a set
has and the most the target takes, for whoever shows them before an export is
refused.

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
| Object names | 640 | 2,048 | the same |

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
h2 cache export maps/riverworld.map --target vista --target-maps ~/halo2-vista/maps --out /tmp/vista/riverworld.map
```

| Command | Does |
|---|---|
| `export MAP --target T --out FILE` | writes the export and prints its report; `--json` prints it as JSON, `--force` overwrites |
| `check MAP [--target T]` | prints the report (default target `xbox`), lays the export out in memory to test the bounds, writes nothing; fails when the target cannot run the map |
| `import MAP --out FILE` | writes a Halo 2 Vista map as a cache file for this engine, over the Xbox tag store ([vista-import.md](vista-import.md#the-command)) |
| `info MAP` | says which container a cache file is (Xbox, Halo 2 Vista or MCC), its header's sizes, how many tags are its own and how many the shared map's, and whether its checksum holds ([vista-mcc-container.md](vista-mcc-container.md)); `--json` prints it as JSON |

| `export MAP --target vista\|mcc --out FILE` | reads `MAP` as tags with the Xbox shared caches of `--caches PATH`, a folder or the Halo 2 disc image (default: `MAP`'s folder), and writes the Vista/MCC cache (`cache_vista_mcc.rs`, [Vista and MCC](#vista-and-mcc)). `--target-maps DIR` gives the target game's maps: the donors of templates, passes and the cursor, and the string ids the map starts from. `--shared` leaves every tag those maps name in the shared map to it; without it the map holds every tag. `--disc ISO\|XBE` gives the Xbox disc or its `default.xbe`, whose scene palette P8 bump pictures, and as an approximation P8 pictures that are not lightmap pages, widen through (default: `$H2_DISC`, then the disc in `disc/`; with none, each such picture is refused saying to pass it). `check` runs the same export and writes nothing |

`MAP` is a map file. A report with a refusal writes nothing. A Vista/MCC export
prints, after its report, what it carried as the Xbox map had it: the
shaders' compiled part, script opcodes and WMA framing.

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

## Vista and MCC

`vista_mcc_tags::export::to_vista_mcc_map(src, roots, opts)` takes the closure of
`roots` (and the scenario and globals) in a `TagSource` holding Xbox-layout
tags and returns the map file and an `ExportReport`. `ExportOptions` gives
the kind (Vista or MCC), the header fields, the donor maps and the shared
map's keys and datums.

```mermaid
flowchart LR
  S[TagSource, Xbox layout] --> W[walk the closure]
  W -->|key in shared| SH[shared slot]
  W -->|spas vrtx stem mcsr| D[donor map, VistaMccSource]
  W -->|group this engine added| X[removed, references nulled]
  W -->|else| C[cut to retail root, convert::to_vista_mcc, raws::to_vista_mcc]
  C --> L[lay::to_vista_mcc_set]
  D --> L
  SH --> L
  L --> B[VistaMccSet::build]
```

| A key is | Becomes | Report |
|---|---|---|
| in `ExportOptions::shared` | a shared slot at its datum; not read or converted | `shared` |
| of `spas`, `vrtx`, `stem` or `mcsr` | the first donor's tag of that key, read with `VistaMccSource` (already Vista/MCC layout); the keys it names are taken from the donors too, else read from the source | `from_donor` |
| a `shad` whose template no donor holds and `shared` does not name | refitted onto the nearest template a donor holds, or the one taking the most roles of its maps, then converted as any other (see "Shaders without a Vista template") | `refitted`, `converted`; `approximated` when not exact |
| of a group neither retail nor Vista/MCC has (`clds`, `wrld`, `wthr`, a converter's entries), or an alias of one | left out; a reference to it is nulled as the Xbox export nulls it (group and datum `-1`; a mark and datum zero; a bare datum `-1`) | `removed` |
| any other | read from the source, its root cut back to the group's `retail=` size, `convert::to_vista_mcc`, then `raws::to_vista_mcc`; the keys the converted tag names are followed (a Vista `wgit`'s cursor among them) | `converted` |

Raw resources reach `to_vista_mcc_set` through a `TagSource` that serves the
bytes `raws::to_vista_mcc` made (by hash), then a donor's, then the source's.

| Approximated (exported, listed in `ExportReport::approximated` with why) | How |
|---|---|
| a refitted `shad` whose `How` is `Approximated` | slots the donor template binds that no slot of the shader's own feeds take the shader's map of their role or the donors' usual ("Shaders without a Vista template") |
| a `bitm` with a P8 image that is not a lightmap page (no `ltmp` read before it names the bitmap) | widened through the scene palette, as P8 bump is ([vista-mcc-bitmaps.md](../tags/vista-mcc-bitmaps.md), "P8 on Vista") |

| Refused (the call fails listing every one) | Why |
|---|---|
| a `spas`, `vrtx`, `stem` or `mcsr` no donor holds and `shared` does not name, a `wgit`'s cursor among them | NV2A programs have no Vista/MCC form; Xbox maps have no cursor |
| a tag not in the source | named with the tag that names it |
| a `shad` whose template no donor holds, when no donor holds any template | the shader names its template and why; the template is not refused again |
| a group outside the Vista/MCC group table (`fkcu`) | no Vista/MCC form |
| what `convert::to_vista_mcc` refuses: `jmad` it cannot split, MCC `snd!` and `ugh!` | [vista-mcc-layouts.md](../tags/vista-mcc-layouts.md), "Converting a tag" |
| what `raws::to_vista_mcc_with_palettes` refuses: a P8 bump picture, or a P8 picture that is not a lightmap page of an `ltmp` read before it, with no disc palette given (`--disc`); a P8 lightmap page named with no palette or with two; a vertex kind with no settled conversion; every MCC resource of `bitm`, `mode`, `sbsp`, `ltmp`, `PRTM`, `DECR` | [vista-mcc-layouts.md](../tags/vista-mcc-layouts.md), "Converting raw resources" |
| what `to_vista_mcc_set` or `VistaMccSet::build` refuses | [vista-mcc-layouts.md](../tags/vista-mcc-layouts.md), "Laying out a Vista/MCC map" |

A donor of the other kind is an error before anything is read. Tests:
`src/export_tests.rs` (**Test**), invented tags, layouts and edits on Vista
and MCC: a two-tag set exports and reads back with `VistaMccMap` and `VistaMccSource`,
a port-only tag is removed and its reference nulled, a `spas` comes from
a donor, a missing template and a `wgit`'s cursor are refused by name in
one error, a shader with no donor template at all is refused naming its
template, an approximated refit says how it was picked and filled, and a
shared key becomes a shared slot. The refit itself:
`src/import_shaders_tests.rs` (**Test**), the `to_vista_shader`,
`nearest_vista_template` and `by_role_vista_shader` cases.

### Shaders without a Vista template

A Vista map compiles its shaders against the templates the Vista maps
hold. An Xbox shader whose template no donor and no shared key holds is
refitted onto one a donor does hold, the import's rule turned around
([vista-import.md](vista-import.md), "Shaders"). `export::Templates` reads
every donor `stem` and `shad` once, on the first such shader.

| Step | What | Code |
|---|---|---|
| 1 | the donor template nearest the shader's own: the most of its slots fed through passes of the same `spas`, then the fewest left to approximate, then the longest shared path; a template one of whose slots two Xbox slots feed, or that no Xbox slot feeds, is never nearest | `import_shaders::nearest_vista_template` |
| 2 | the shader fitted onto it: `Copied` when the compiled parts are equal, `Reslotted` when every slot the template binds is fed, else `Approximated`, the unfed slots given the shader's own map of their role or what the donors' shaders on that template usually hold | `import_shaders::to_vista_shader`, `Usual::from_shaders` |
| 2b | when step 1 finds none, or step 2 refuses: the import's rule for a shader with no template. Of every donor template, the one whose bound bitmap slots usually hold the most roles (base, self-illumination, alpha test, specular) of which the shader has a map, then the most slots donor shaders hold, then the most donor shaders, then the longest shared path. Every slot `Approximated`: a bitmap slot takes the shader's map of its role, else the donors' usual bitmap; a colour or vector the usual value; a slot no donor shader holds a null bitmap or zero. Refused only when no donor holds a template | `import_shaders::by_role_vista_shader` |
| 3 | the shader, naming the donor template, converted as any other; the template and the usual bitmaps it gained come from the donors | `export::to_vista_mcc_map_with` |

`ExportReport::refitted` lists each: the shader, its own template, the one
it took, the `How` with its counts and the `Pick` (`Passes`, step 1, or
`Roles` with the roles taken and the slots no donor shader holds, step
2b). Each `Approximated` one is also in `ExportReport::approximated`. `h2-tools cache export` prints one
line per shader (`crates/apps/h2-tools/src/cache_vista_mcc.rs`, `refit_line`) and
the same fields under `refitted` with `--json` (`pick`, `roles`,
`unheld`), then every approximated tag with why (`approximated`, a list of
`tag` and `why`). The look is the donor
template's: a pass the Xbox template has and the donor's lacks is gone, and
a defaulted slot is the donors' usual value, not the shader's. Colour
animations are dropped, as `Reslotted` drops them on import; `Recoloured`
is the import's alone.

## MCC

Halo 2 in The Master Chief Collection reads its own container
([vista-mcc-container.md](vista-mcc-container.md)) and Vista/MCC tag layouts. `cache_export::export`
on an Xbox `TagSet` answers `cache_export::VISTA_MCC_REFUSAL` for `vista` and
`mcc`; the export to either is [Vista and MCC](#vista-and-mcc).

| Part of an Xbox map | What MCC needs | Groups | State |
|---|---|---|---|
| Container | its header, index pointers as offsets, BSPs and lightmaps as ordinary tags, regions on `0x80` | all | Built (`vista_mcc_map::build`) |
| Tags of the same layout | a copy with datums, string ids and addresses renumbered | about 50, e.g. `weap`, `proj`, `effe`, `scen` | Built (`to_vista_mcc_set`) |
| Tags with fields added | bytes appended or inserted from a table; structs holding runtime pointers widened to 64 bits | `bitm`, `shad`, `wgit`, `hudg`, `sbsp`, `scnr`, `char`, `lsnd`, `matg`, `sncl`, `bipd`, `crea`, `phmo`, `phys`, `coll`, `ltmp`, `vehi` | Built (`convert::to_vista_mcc`) |
| Bitmap pixels | unswizzled, 16-bit formats widened, P8 bump through the disc's bump palette, P8 lightmap pages through their `ltmp` palette, stored as zlib chunks | `bitm` | Built for Vista (`raws::to_vista_mcc`); MCC refused |
| Geometry | compressed vertices unpacked to floats | `mode`, `sbsp`, `ltmp`, `PRTM`, `DECR` | Built for Vista for the settled vertex kinds (`raws::to_vista_mcc`); MCC refused |
| Animations | the raw resource split into data on each animation | `jmad` | Built (`tags::vista_mcc_anim`) |
| Sounds | the gestalt laid out again with a codec table | `snd!`, `ugh!` | Design; refused |
| Scripts | function opcodes renumbered by name | `scnr` | Design; not done, the scenario's opcodes are copied as they are |
| Shader templates and passes | none of the map's own: NV2A programs have no Vista/MCC form, so the export names the target's by tag path | `stem`, `spas`, `vrtx` | Built: from donor maps or `shared` |
| Shaders | a copy where the Vista/MCC template has the Xbox template's shape; compiled again against the Vista/MCC template where it has not (the bump-mapped opaque templates) | `shad` | copy Built; compiling again Design |

The export takes the target's `shared.map` as an input: the templates and
passes a shader names are that map's tags, at its slots
(`ExportOptions::shared`), or a donor map's.

What Halo 2 Vista changes from the Xbox is **V** on `h2x/` and `h2pc/`
(every Vista tag of a group walked with the layout until it ends at the
tag's size). What MCC changes from Vista is **S**: from public
descriptions of its layouts, with no MCC map on the owner's machine to
verify them.

## Not verified

- No exported map has been loaded by retail Halo 2 on an Xbox or in an
  emulator. The tests show a retail map's tag memory survives the round
  trip, and the disc tests put exported maps through retail's own loading
  code on the interpreter
  ([xbox-export.md](../../apps/studio/xbox-export.md#tried-on-the-originals-loader)).
  Neither shows what the game does with the tags once they are loaded.
- Real maps exported so far: two retail maps of `h2x/` and a map this
  engine built, byte for byte, and one retail map with a `clds` tag added
  ("Compaction of a pinned map"). No real map with a cleared reference,
  an extension area or a converted Halo 1 or Halo 3 tag has been exported;
  those are shown on synthetic maps only.
- Whether retail tolerates a null slot where a removed tag sat in the
  middle of the index, beyond the null slots retail maps already have.
- No map exported by `to_vista_mcc_map` has been loaded by Halo 2 Vista or MCC;
  the tests read it back with this repository's own reader only.
- Every MCC-only part (the MCC edits, the v13 container, its mask and
  shared base) comes from public descriptions; no MCC file has been read.
- Whether a donor map's template, pass or cursor suits a converted shader
  that names it by path.
- `h2 cache export --target vista` on a real map: the command is tested on
  its arguments and report only.
