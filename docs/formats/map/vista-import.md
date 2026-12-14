# A Halo 2 Vista map as an Xbox map (`pc-tags::import`)

Status: Partly built. Tags convert and the map builds on invented tags; no imported Vista map has been loaded by the game, and bitmap and geometry resources have no conversion yet, so a real map is refused.
Code: `crates/formats/pc-tags/src/import.rs` (`VistaImport`, `to_xbox_map`, `to_xbox_map_from`, `ImportReport`). Tests: `crates/formats/pc-tags/src/import_tests.rs`.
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
| Owned, group `mcsr` | `None`: the Xbox game has no mouse cursor | - |
| Not owned (the shared map's, or any other) | the base's | the base |

| Method | Gives |
|---|---|
| `keys()` | the map's own keys, less the `mcsr` tags |
| `groups()` | the base's group table |
| `low_detail_region(key)` | the base's for a key it serves; `None` for a converted tag |
| `report()` | the `ImportReport` of the reads so far |

| Rule | Meaning |
|---|---|
| Vista resources | a resource of a converted tag that neither step made (in the Vista map or a Vista shared cache) becomes `Origin::Local`: its bytes are copied into the new map, never left as a pointer into an Xbox cache |
| `shad` | converted; it keeps the part Vista compiled for it and is listed in `vista_shaders` |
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
- Bitmap, model, BSP, lightmap and particle-model resources are refused by `raws::to_xbox` until their conversion is written.
- A reference to an `mcsr` tag that survives conversion fails the build.

## Checked on the owner's maps

The ignored `the_owners_multiplayer_maps_import` reads every own and shared
key of each map of `H2_PC_MAPS` other than the main menu and shared caches
through `VistaImport` over the store at `H2_TAGS`
([switches](../../runtime/switches.md)). It prints per group the tags
converted, taken from the base and refused, with the first reason, and
fails only on a refusal other than the raw step's "no conversion yet".

## Not verified

- Whether a built map loads and plays in the game.
- Whether the Xbox store holds every shared tag and every `spas`, `vrtx` and `stem` a Vista map names.
- Whether a Vista `shad` with its Vista compiled part renders right on the Xbox engine.
- Sound resources of a Vista map (`snd!`, `ugh!`) taken as they are.

## Related

- [pc-layouts.md](../tags/pc-layouts.md): the tag conversion and `PcSource`.
- [pc-container.md](pc-container.md): the Vista container.
- [map-builder.md](map-builder.md): the Xbox map builder.
