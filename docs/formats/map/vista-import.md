# A Halo 2 Vista map as an Xbox map (`vista-mcc-tags::import`)

Status: Partly built. The owner's two Vista multiplayer maps import whole and build as Xbox-layout maps that read back. Both load in the game, reach gameplay and draw their level; whether the sky draws with own pictures laid out swizzled is not yet seen ([In the game](#in-the-game)). Shaders no rule fits are approximated, lightmap pages are quantised to their palettes, and tags only Vista's shared map holds are left out.
Code: `crates/formats/vista-mcc-tags/src/import.rs` (`VistaImport`, `to_xbox_map`, `to_xbox_map_from`, `to_xbox_map_over_store`, `ImportReport`, `Reached`), `crates/formats/vista-mcc-tags/src/import_sounds.rs` (`settle`, `Settled`), `crates/formats/vista-mcc-tags/src/import_shaders.rs` (`to_xbox_shader`, `nearest_template`, `How`, `Usual`, `Learned`). `crates/apps/h2-tools/src/cache_import.rs` (`h2 cache import`), `crates/apps/ark-install/src/vista.rs` (the `halo2-vista` converter of `h2 import`). Tests: `crates/formats/vista-mcc-tags/src/import_tests.rs`, `crates/formats/vista-mcc-tags/src/import_sounds_tests.rs`, `crates/formats/vista-mcc-tags/src/import_shaders_tests.rs`.
Switch: none.

`to_xbox_map` turns a Vista map into an Xbox-layout map. Each tag the Vista
map owns goes to the Xbox layout; every other tag, and every tag whose
Vista form is not a conversion of the Xbox one, comes from the Xbox tag
store (the base). The closure is laid out by
`tag_repo_build::build::from_source` ([map-builder.md](map-builder.md)).

```text
Vista map --VistaMccSource--> own tag --convert::to_xbox--> --raws::to_xbox--> Xbox-layout tag --+
                                                                                          |
Xbox tag store (base) --> shared keys, spas / vrtx / stem ---------------------------------+--> VistaImport
                                                                                          |
  globals, scenario, shared ugh! --walk closure--> refusals? --> from_source --> settle own sounds --> TagSet::build --> bytes
```

## How a key reads

`VistaImport` is a `tags::repo::TagSource` over a `VistaMccSource` and the base.

| Key | `read` gives | `raw` serves |
|---|---|---|
| Owned by the Vista map | `convert::to_xbox`, then `raws::to_xbox` ([vista-mcc-layouts.md](../tags/vista-mcc-layouts.md#converting-a-tag)); kept, so a second read is the same tree | resources the two steps made, by hash; the rest from the Vista map |
| Owned, group `spas`, `vrtx` or `stem` | the base's tag of the same key; none is an error naming the key | the base |
| Owned, group `shad`, and the base holds the key | the base's: a shader compiled against Vista's templates does not fit the Xbox ones, and the store's is the Xbox build of it | the base |
| Owned, group `mcsr` | `None`: the Xbox game has no mouse cursor | - |
| Not owned (the shared map's, or any other) | the base's | the base |

| Method | Gives |
|---|---|
| `keys()` | the map's own keys, less the `mcsr` tags |
| `groups()` | the base's group table |
| `low_detail_region(key)` | the base's for a key it serves; `None` for a converted tag |
| `roots()` | the globals, the scenario and every sound gestalt the map names in the shared map (the base's); the map's own gestalt is not a root |
| `closure(roots)` | `Reached`: every tag the roots reach, and every tag that does not import with its reason (the walk keeps on past a failure) |
| `report()` | the `ImportReport` of the reads so far |

| Rule | Meaning |
|---|---|
| Vista resources | a resource of a converted tag that neither step made (in the Vista map or a Vista shared cache) becomes `Origin::Local`: its bytes are copied into the new map, never left as a pointer into an Xbox cache |
| Structure BSPs | a Vista map holds an `sbsp` and its `ltmp` as ordinary tags, and its scenario's descriptor (`scnr +0x210`, 12 bytes) as zeros. The Xbox game loads a BSP as a region the descriptor names and returns to the menu on a zero one. `region_bsps` marks both tags `Region::Bsp` and gives each scenario element that names an `sbsp` its descriptor back (`Value::Bsp`); the builder lays the region and fills the descriptor ([map-builder.md](map-builder.md)) |
| Lightmap bitmaps | a `bitm` an own `ltmp` names (`raws::lightmap_pages` over every own `ltmp`, read once on the first own `bitm`) goes through `raws::to_xbox_with_lightmap`: each page P8 through the palette its render infos name, as the Xbox game draws it ([Lightmap pages](#lightmap-pages)) |
| `shad` the base lacks | converted, then refitted onto the base's template ([Shaders](#shaders)) and listed in `vista_shaders`; a shader no rule fits is refused |
| A failed conversion | an error naming the tag, recorded in `refused` |

## Shaders

A shader's compiled part (`shad +0x20`) indexes its bitmaps, colours and
vectors through its template's bindings (`stem +0x58`), and Vista's
templates bind other slots than the Xbox ones of the same name.
`import_shaders::to_xbox_shader` takes the own `shad` (Xbox layout), the
Vista template it names (from the map, else a Vista cache at hand; none
when only Vista's `shared.map` holds it), the base's template of that key
(else the one `nearest_template` names) and what the base's shaders on a
template usually hold (`Usual`), and tries the rules in order:

| `How` | When | The shader |
|---|---|---|
| `Copied` | the two templates' postprocesses are equal | as Vista has it, naming the Xbox template |
| `Recoloured` | equal but for the colour bindings' target and lane | colours permuted; each colour animation's target, first and second parameter become the paired Xbox binding's target low byte, high byte and lane |
| `Reslotted { dropped_animations }` | every slot the Xbox template binds is fed by one Vista slot | bitmaps, colours and vectors re-slotted (a slot no binding reads: null bitmap, zero); LODs, layers, passes, implementations, properties and animations empty; parameter bitmaps re-indexed; predicted bitmaps rebuilt |
| `Approximated { resolved, by_role, defaulted, dropped_animations }` | some slots no Vista slot feeds (rule 4b), or no Vista template (rule 5: every slot unfed) | as `Reslotted` for the fed slots; an unfed bitmap slot takes the shader's runtime map of the slot's role when it has one, else the usual bitmap; an unfed colour or vector the usual value |
| refused | otherwise | an error naming the slots two Vista slots feed, Vista slots past the shader's arrays, unfed slots of a template no base shader names, or slots no base shader holds |

Bindings pair within the k-th implementation of passes with the same
`spas`:

| Binding | Paired by |
|---|---|
| bitmap, vector | target, the n-th of a target with the n-th (both platforms encode them alike) |
| colour | lane, in order: Vista target bits 5-7 (`0x40`, `0x60`, `0x80`) are Xbox lanes 2, 3, 4; Vista bits 0-4 are a D3D constant register |

| Vista-only template | `nearest_template` |
|---|---|
| `opaque\tex_bump_env_dbl_spec` | `opaque\tex_bump_env` |
| `opaque\tex_bump_no_alpha` | `opaque\tex_bump` |

`Usual` reads every `shad` of the base once, on the first approximated
shader, and groups them by template:

| Per slot | Learned |
|---|---|
| bitmap | the commonest bitmap, with its commonest image and LOD offset; a role when the slot holds that runtime map (`shad +0x0c`: base `+0x00`, self-illumination `+0x08`, alpha test `+0x2c`, specular `+0x34`) in most base shaders that have the map, the highest share first |
| colour, vector | the commonest value |

A role-filled bitmap slot has image 0 and LOD offset 0. Every approximated
shader is listed by `h2 cache import` with its counts. A fed bitmap slot keeps its Vista LOD offset, which is the Vista/MCC
bitmap's size.

The ignored `the_owners_shaders_refit` refits every own `shad` of each map
of `H2_VISTA_MAPS` onto the template of the store at `H2_TAGS`
([switches](../../runtime/switches.md)). It prints per map the shaders
each rule fits (approximated with and without a Vista template apart),
the slots approximated by role and by the usual value, each refusal
reason, and, for the shaders the store
holds by name, how many refits equal the store's tag, whole and in the
postprocess. It fails on a panic only.

The Vista export runs the same rules the other way
([cache-targets.md](cache-targets.md), "Shaders without a Vista
template"):

| | Import (`to_xbox_shader`) | Export (`to_vista_shader`) |
|---|---|---|
| Shader compiled for | the Vista template | the Xbox template |
| Fitted onto | the base's template of that key, else `nearest_template` | the donor template `nearest_vista_template` scores best |
| Rules | `Copied`, `Recoloured`, `Reslotted`, `Approximated` | `Copied`, `Reslotted`, `Approximated` |
| `Usual` from | the base's shaders (`Usual::of`) | the donor maps' shaders (`Usual::from_shaders`) |
| Colour lanes | Vista by target bits, Xbox by lane byte | the same, sides swapped |

## Building the map

| Option | From |
|---|---|
| `name`, `cache_type` | the Vista header |
| `scenario`, `globals` | the Vista index's datums, by key (globals the shared map holds come from the base) |
| `strings`, `header_template`, `low_detail`, `index_word_14` | the caller's `template` |
| Roots | the globals, the scenario and every `ugh!` key the map names in the shared map |

`to_xbox_map` reads the closure once before building and keeps on past a
failure. Any tag that fails fails the call with one line per tag. The set
is laid out from that closure (`tag_repo_build::build::to_tag_set`).
`to_xbox_map_from` takes a `VistaMccSource` already set up (other layouts,
caches).

| A key the closure reaches that is in | Result |
|---|---|
| the Vista map or the base | read as [How a key reads](#how-a-key-reads) says |
| neither (a tag only Vista's shared map holds), named by a tag | left out of the map; each reference to it is null; listed in `absent` with the first tag naming it |
| neither, and a root | fails the call |

`to_xbox_map_over_store(map, caches, store)` is `to_xbox_map` over the tag
store at `store`:

| Input | Is |
|---|---|
| base | `TagRepo::gameplay(store, cache type)`: the store as the shared map of the Vista map's mode reads it, so the sounds and the gestalt taken from the base are one map's |
| `strings` | the store's |
| `index_word_14` | the shared map's |
| `header_template`, `low_detail` | none: every low-detail picture is laid into the new map's own region |

A main menu has no gameplay view and is refused.

| A `snd!` taken from the base that | Result |
|---|---|
| the Xbox shared map's manifest lists | its indices are the base gestalt's: kept |
| another Xbox map of the store lists (Vista's shared map holds sounds the Xbox one leaves to its levels) | read as that map reads it (`TagRepo::for_map`) and settled from that map's gestalt, as an own sound is ([Sounds](#sounds)); counted in `store_sounds` |
| no map of the store with a gestalt lists | the call fails naming each |

| `ImportReport` field | Holds |
|---|---|
| `converted` | own tags converted |
| `from_base` | keys read from the base, sorted |
| `dropped` | own `mcsr` tags |
| `vista_shaders` | own `shad` tags refitted, each with its `How`, sorted |
| `refused` | tags that did not import, with the reason |
| `absent` | tags only Vista's shared map holds, left out, each with the tag naming it |
| `sounds` | own sounds settled into the map's gestalt ([Sounds](#sounds)) |
| `store_sounds` | sounds of other Xbox maps settled into it (`to_xbox_map_over_store`) |
| `lightmap_pages_p8` | own lightmap pages made P8 |
| `lightmap_pages` | each own lightmap page not exactly Vista's in the Xbox form (`LightmapPage::approximated`), with its bitmap and `PageHow` |

## Lightmap pages

The game draws a lightmap page only as P8 through an `ltmp` palette, or
32-bit with palette `-1`. Vista's pages are 32-bit with the palettes
kept, so each is quantised: every texel becomes its nearest palette entry
([vista-mcc-bitmaps.md](../tags/vista-mcc-bitmaps.md#lightmap-pages)). On the owner's
two multiplayer maps 2 to 5% of texels are entries and 97 to 99% of lit
texels are within 4 per channel ([note](../tags/notes/2026-12-15-vista-lightmap-pages.md)),
so nearly every page is listed in `lightmap_pages`.

| Page | In the Xbox map | Listed |
|---|---|---|
| named with a palette | P8 through the first palette named | when a texel is not its entry, or more palettes are named |
| named with palette `-1` only | 32-bit, as Vista has it | no |
| named by no render info | 32-bit; nothing draws it | yes |

## Sounds

| Gestalt (`ugh!`) | Covers | In the Xbox map |
|---|---|---|
| the shared map's (named, served by the base) | every sound the map names in the shared map | a root: the map's one gestalt |
| the map's own | only the map's own sounds | not a root; `settle` appends its rows to the one gestalt |

A `snd!` is 20 bytes of indices into its map's one gestalt. Between
`to_tag_set` and `TagSet::build`, `to_xbox_map_from` calls
`import_sounds::settle` with the map's own gestalt and every own `snd!`
the built set holds.

| Per sound, `settle` | With |
|---|---|
| appends the rows it names to the set's gestalt | playback, scale, pitch ranges, permutations, chunks, custom playback, extra info, promotion, import names |
| copies resources into the set | the chunks' |
| rewrites the sound's 20 bytes | the new indices |

The merge is `tag_writers::sounds::repo::RepoSounds` over `merge_sound`
([sound.md](../tags/sound.md)); playbacks, scales, parameters and import
names are deduplicated against the base's rows. With no gestalt in the
set (a main menu), the own sounds make a new one.

| `snd!` compression, encoding | Bytes the chunks hold | Settled |
|---|---|---|
| 1, 0 or 1 (Xbox ADPCM), rate selector 0 to 2 | Xbox ADPCM blocks, the same bytes as Xbox | yes |
| 1 or 4, 2 (codec), first chunk starts with the ASF header GUID | WMA in ASF | yes |
| 1 or 4, 2 (codec), first chunk starts with `MEDIATYPE_Audio` | WMA packets behind a 0x5c-byte `AM_MEDIA_TYPE` header (a main menu's music) | refused |
| any other | - | refused |

A refused sound fails the import with a line naming it; every refusal is
listed and nothing is merged. More than one own gestalt with own sounds
in the set fails the import.

## The command

```sh
h2 cache import ~/halo2-vista/maps/riverworld.map --out /tmp/port/riverworld.map
```

`h2 cache import` (`crates/apps/h2-tools/src/cache_import.rs`) runs
`to_xbox_map_over_store` and writes the map.

| Flag | Is |
|---|---|
| `MAP` | a Halo 2 Vista map; an MCC map is refused |
| `-o, --out <FILE>` | the cache file to write (required; `--force` overwrites) |
| `--tags <DIR>` | the Xbox tag store (default: the data root's) |
| `--caches <PATH>` | the folder of the Vista `mainmenu.map`, `shared.map` and `single_player_shared.map` the map's raw pointers name (default: `MAP`'s folder) |
| `--json` | the report as JSON |

The report gives the own tags converted, the tags taken from the store,
the sounds merged, the shaders refitted by `How` with a line per
approximated shader, the lightmap pages made P8 with a line for each of
the first twelve approximated (all of them with `--json`), the cursors dropped and each tag left out with the tag naming it.

## In the product

`h2 import` takes a folder of Vista maps (`Kind::Halo2Vista`) as the part
Halo 2 Vista ([h2 import](../../apps/cli/import.md)). The package
`content/halo2-vista` holds one `convert` item naming the `halo2-vista`
converter (`crates/apps/ark-install/src/vista.rs`, `Vista`), which keeps
each map as a level of the tag store as the Map Pack's maps are
(`workspace::converted::store_converted`).

| Step | What it does |
|---|---|
| Input | the first folder of Vista maps the scan found; its identity is the Vista shared caches' names, sizes and header checksums |
| Units | one per campaign or multiplayer map (header cache type); its key is the map's name, size and header checksum; its output is `<store>/maps/<stem>.converted` |
| Skipped | a stem the store holds from the Xbox disc's extract, or from another converter: one line says that map is used, and it is no unit |
| Convert | `to_xbox_map_over_store` over the data root's store, with the folder's Vista shared caches; then `store_converted(store, stem, bytes, xbox caches, "halo2-vista")`, the Xbox shared caches read from the Halo 2 disc |
| Line | `halo2 vista: <stem>: N converted, N from the store, N sounds, shaders <how> N, absent N (<group> N, ...)` |
| Failure | the error of `to_xbox_map_over_store` or `store_converted` is the unit's; nothing falls back, and the unit waits for a changed key or `--force` |

With no folder (`h2 package prepare`, which does not scan) the package
keeps the levels it converted before, or is off and says why.

## Rules and limits

- `to_xbox_map_over_store` places the locale tables of globals taken from the base (`tag_repo_build::locales::place`, as `from_repo` does); `to_xbox_map` does not, and the locale tables of a Vista map's own globals are copied as they are.
- A BSP or lightmap whose geometry `raws::to_xbox` refuses ([vista-mcc-layouts.md](../tags/vista-mcc-layouts.md#converting-raw-resources)) fails the import.
- A tag only Vista's shared map holds (it is in neither the map nor the store) is left out and listed; what it placed in the level (a scenery, a sound scenery, a crate) is missing from the imported map.
- A reference to an `mcsr` tag is null in the built map.

## Checked on the owner's maps

Three ignored tests run on the maps of `H2_VISTA_MAPS` over the store at
`H2_TAGS` ([switches](../../runtime/switches.md)); the main menu and
shared caches are skipped by the first two.

| Test | Does | Fails when |
|---|---|---|
| `the_owners_multiplayer_maps_import` | walks `closure(roots())` through `VistaImport`; prints per group the tags converted, taken from the base and refused | any tag is refused |
| `the_owners_multiplayer_maps_build_over_the_store` | `to_xbox_map_over_store`, then reads the result as an Xbox map | a map does not build, or has no scenario or globals |
| `the_owners_shaders_refit` | refits every own `shad` (also the ones the import takes from the store) and compares with the store's of the same name | never: it measures |

**V** those tests, both multiplayer maps:

| Map | Own tags | Closure | Refused | Absent | Built map | Own sounds settled | Sounds from other Xbox maps |
|---|---|---|---|---|---|---|---|
| multiplayer 1 | 229 | 4013 | 0 | 2 (`scen`, `ssce`) | 60.7 MB, 4696 tags | 2 | 4 |
| multiplayer 2 | 329 | 4223 | 0 | 2 (`scen`, `bloc`) | 63.9 MB, 4907 tags | 8 | 6 |

Own shaders by rule (`the_owners_shaders_refit`); "equal" is against the
store's shader of the same name, where it has one:

| Map | Own `shad` | Copied (equal) | Recoloured (equal) | Reslotted (equal) | Approximated | No Vista template |
|---|---|---|---|---|---|---|
| main menu | 102 | 9 (8 of 9) | 40 (30 of 40) | 22 (0 of 22) | 31 | 0 |
| multiplayer 1 | 56 | 9 (2 of 3) | 6 (3 of 3) | 26 (0 of 16) | 12 | 3 |
| multiplayer 2 | 96 | 4 (3 of 4) | 5 (2 of 2) | 73 (0 of 53) | 9 | 5 |

No re-slotted shader equals the store's shader of its name; why is not
known.

## In the game

**V** 2026-12-15, a debug `h2 serve` on the clang tier over a data root
holding both imported levels, driven with `game.load` and
`session.when` ([agent-api-host.md](../../extensions/agent/agent-api-host.md#loading-a-level)):

| Step | Multiplayer 1 | Multiplayer 2 |
|---|---|---|
| `game.load` resolves the stem | yes, as a multiplayer level | yes |
| The structure BSP loads as a region | yes | yes |
| Phase `gameplay`, 90 ticks | yes; no panic, no unmapped read | yes |
| HUD, first-person weapon | draw | draw |
| The level's own geometry | draws, textured and lightmapped; no material rejected | draws; 274 of 276 materials (2 rejected: "stage 0 bitmap is a linear texture"), 2 parts of one cluster have no opaque program |
| The sky | does not draw: its dome's own stage picture was linear ([Linear pictures](#linear-pictures)) | does not draw, the same |

### Linear pictures

The levels above were built when `vista_mcc_bitmap::from_vista_mcc` laid every
one-level uncompressed picture out linear. A level's sky dome borrows a
store `shad` whose stage 2 names a picture the Vista map owns, a single
power-of-two X8R8G8B8 level, so it went linear. The object pass refuses a
linear stage image (`crates/engine/native-render/src/stage_images.rs`,
`decode`), the dome's layer-15 pass does not compile, and its part has no
draw.

The plan then meets only the camouflage and overlay parts compiled
over every part of the model in that layer, and names the cause
`LayerPlanRefusal::Shader` ("pass 0: Shader" in the gap line,
`crates/engine/native-render/src/object_program_gpu.rs`,
`plan_layer_record`), not the compile refusal. The two rejected materials
of the second level are the same cause.

`from_vista_mcc` lays out a power-of-two picture swizzled and only a
non-power-of-two one linear, as the Xbox maps do outside the HUD and UI
([vista-mcc-bitmaps.md](../tags/vista-mcc-bitmaps.md#layout-on-the-xbox)).

## Not verified

- How close the quantised lightmaps are to Vista's on screen, the water in play, sounds, and a full match: only frames at a spawn point were looked at.
- Why a re-slotted `shad` differs from the store's of the same name, and whether it draws the same.
- Whether a refitted or approximated `shad` renders right on the Xbox engine.
- Whether a settled own sound plays in the game.
- Whether the sky and the two rejected materials draw with their pictures swizzled: the levels have not been built and loaded again.

## Related

- [vista-mcc-layouts.md](../tags/vista-mcc-layouts.md): the tag conversion and `VistaMccSource`.
- [vista-mcc-container.md](vista-mcc-container.md): the Vista container.
- [map-builder.md](map-builder.md): the Xbox map builder.
