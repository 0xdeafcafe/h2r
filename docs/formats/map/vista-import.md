# A Halo 2 Vista map as an Xbox map (`pc-tags::import`)

Status: Partly built. Tags convert and the map builds on invented tags. On the owner's two multiplayer maps the closure reaches about 3900 tags and four do not import (the BSP, the lightmap and two or three tags of Vista's shared map), so no real map builds yet; no imported map has been loaded by the game.
Code: `crates/formats/pc-tags/src/import.rs` (`VistaImport`, `to_xbox_map`, `to_xbox_map_from`, `ImportReport`, `Reached`). Tests: `crates/formats/pc-tags/src/import_tests.rs`.
Switch: none.

`to_xbox_map` turns a Vista map into an Xbox-layout map. Each tag the Vista
map owns goes to the Xbox layout; every other tag, and every tag whose
Vista form is not a conversion of the Xbox one, comes from the Xbox tag
store (the base). The closure is laid out by
`tag_repo_build::build::from_source` ([map-builder.md](map-builder.md)).

```text
Vista map --PcSource--> own tag --convert::to_xbox--> --raws::to_xbox--> Xbox-layout tag --+
                                                                                          |
Xbox tag store (base) --> shared keys, spas / vrtx / stem ---------------------------------+--> VistaImport
                                                                                          |
         globals, scenario, ugh! --walk closure--> refusals? --> from_source --> TagSet::build --> bytes
```

## How a key reads

`VistaImport` is a `tags::repo::TagSource` over a `PcSource` and the base.

| Key | `read` gives | `raw` serves |
|---|---|---|
| Owned by the Vista map | `convert::to_xbox`, then `raws::to_xbox` ([pc-layouts.md](../tags/pc-layouts.md#converting-a-tag)); kept, so a second read is the same tree | resources the two steps made, by hash; the rest from the Vista map |
| Owned, group `spas`, `vrtx` or `stem` | the base's tag of the same key; none is an error naming the key | the base |
| Owned, group `shad`, and the base holds the key | the base's: a shader compiled against Vista's templates does not fit the Xbox ones, and the store's is the Xbox build of it | the base |
| Owned, group `mcsr` | `None`: the Xbox game has no mouse cursor | - |
| Not owned (the shared map's, or any other) | the base's | the base |

| Method | Gives |
|---|---|
| `keys()` | the map's own keys, less the `mcsr` tags |
| `groups()` | the base's group table |
| `low_detail_region(key)` | the base's for a key it serves; `None` for a converted tag |
| `roots()` | the globals, the scenario and every sound gestalt the map owns or names, as `from_repo` picks them |
| `closure(roots)` | `Reached`: every tag the roots reach, and every tag that does not import with its reason (the walk keeps on past a failure) |
| `report()` | the `ImportReport` of the reads so far |

| Rule | Meaning |
|---|---|
| Vista resources | a resource of a converted tag that neither step made (in the Vista map or a Vista shared cache) becomes `Origin::Local`: its bytes are copied into the new map, never left as a pointer into an Xbox cache |
| `shad` the base lacks | converted; it keeps the part Vista compiled for it and is listed in `vista_shaders` |
| A failed conversion | an error naming the tag, recorded in `refused` |

## Building the map

| Option | From |
|---|---|
| `name`, `cache_type` | the Vista header |
| `scenario`, `globals` | the Vista index's datums, by key (globals the shared map holds come from the base) |
| `strings`, `header_template`, `low_detail`, `index_word_14` | the caller's `template` |
| Roots | the globals, the scenario and every `ugh!` key the map owns or names in the shared map, as `from_repo` picks them |

`to_xbox_map` reads the closure once before building and keeps on past a
failure. Any tag that fails, or a key in neither the Vista map nor the base,
fails the call with one line per tag. `to_xbox_map_from` takes a
`PcSource` already set up (other layouts, caches).

| `ImportReport` field | Holds |
|---|---|
| `converted` | own tags converted |
| `from_base` | keys read from the base, sorted |
| `dropped` | own `mcsr` tags |
| `vista_shaders` | own `shad` tags converted |
| `refused` | tags that did not import, with the reason |

## Rules and limits

- Locale tables are not placed (`from_repo` runs `tag_repo_build::locales::place`; this path does not).
- A BSP or lightmap whose geometry `raws::to_xbox` refuses ([pc-layouts.md](../tags/pc-layouts.md#converting-raw-resources)) fails the import.
- A tag only Vista's shared map holds (it is in neither the map nor the store) fails the import.
- An own sound keeps its indices into the Vista map's own gestalt; nothing merges that gestalt with the base's.
- A reference to an `mcsr` tag that survives conversion fails the build.

## Checked on the owner's maps

The ignored `the_owners_multiplayer_maps_import` walks `closure(roots())`
of each map of `H2_PC_MAPS` other than the main menu and shared caches,
through `VistaImport` over the store at `H2_TAGS`
([switches](../../runtime/switches.md)). It prints per group the tags
converted, taken from the base and refused, with the first reason, and
fails on a refusal in a group outside its `KNOWN_REFUSED` list (**V** that
test).

| Map | Own tags | Closure | Do not import |
|---|---|---|---|
| multiplayer 1 | 229 | 3845 | 4: the `sbsp`, the `ltmp`, a `scen` and an `ssce` of Vista's shared map |
| multiplayer 2 | 329 | 3962 | 4: the `sbsp`, the `ltmp`, a `scen` and a `bloc` of Vista's shared map |

The measured run refused the `sbsp` for its decorator streams (descriptors
inline in the section) and the `ltmp` for its colour stream (Vista `0x2e`);
[pc-geometry.md](../tags/pc-geometry.md) has rules for both, and the run
has not been repeated with them.

The BSP and lightmap name most of a map's own shaders and bitmaps, so the
closure grows when they convert.

## Not verified

- Whether a built map loads and plays in the game.
- Whether the Xbox store holds every `spas` and `stem` the maps' own shaders name: the closure does not reach them until the BSP converts.
- Whether a Vista `shad` with its Vista compiled part renders right on the Xbox engine.
- Whether an own sound plays: its bytes are Xbox ADPCM on file, but its gestalt rows are not merged.

## Related

- [pc-layouts.md](../tags/pc-layouts.md): the tag conversion and `PcSource`.
- [pc-container.md](pc-container.md): the Vista container.
- [map-builder.md](map-builder.md): the Xbox map builder.
