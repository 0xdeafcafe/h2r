# Halo 1 levels in the tag store

Status: Built ([asset-store.md](asset-store.md) is the store).
Code: `crates/games/h1-convert/src/level.rs`, `crates/games/h1-convert/src/convert/multiplayer.rs`, `crates/games/h1-campaign/src/lib.rs` (`convert_set`), `crates/games/h1-import/src/import.rs`.
Switch: none.

A level is a scenario, its BSPs and lightmaps, and the few tags only it has.
`h1_convert::level::to_loose` turns what a level conversion made into
`Built` tags.

The multiplayer path (`convert::multiplayer::level_set`) starts
with an empty scenario. It assigns the Halo 1 scenario path to its `scnr`,
`sbsp` and `ltmp` and uses exported gameplay tags for the object templates,
shader programs and material indices. It writes the trees directly, without
opening a Halo 2 multiplayer map or building an intermediate map.

Both paths use `h1_convert::level::new_set` to reserve the exported gameplay
keys and allocate a fresh scenario. The campaign path
(`h1_campaign::convert_set`) gives each source BSP its own `sbsp` and `ltmp`
in source order. It reads materials, shader programs, AI templates and
the English locale from the [campaign exports](campaign/campaign-levels.md#built-from-scratch).
The disc executables and exported Halo 2 script tables supply the script catalogue.

| In the conversion's set | In the store |
|---|---|
| the scenario | `halo1\<Halo 1 scenario path>.scnr`: placements, palettes, scripts, AI, cutscenes, recordings, ambience palettes |
| a structure BSP | `halo1\<path>.sbsp`, a BSP-region tree: collision, MOPP, clusters, portals, sound clusters, each cluster's geometry a raw resource of the tag |
| its lightmap | `halo1\<path>.ltmp`, and its bitmap pages as `.bitm` (below) |
| a BSP descriptor of the scenario | one `Bsp` field; the build fills its three words |
| a tag the conversion built or edited | `halo1\<its name>.<group>`: a reference to it is a `Ref` |
| a shared Halo 2 tag | its retail key: a reference to it is a Halo 2 template, listed in `LevelTags::templates` |
| a datum word of the scenario's scripts | a `Ref` found by the untyped word scan in `h1_convert::scratch` |
| a [recorded animation](campaign/scripts-levels.md#level-data-the-scripts-name) | a `Data` relocation for the stream at `+0x2c` of each `0x34`-byte row in `scnr +0x110`. The scan skips the stream so input bytes matching a tag datum remain intact. |

The builder assembles the simulation table and sound gestalt from the selected
tags ("Per asset, per level, per build"). A datum that is no tag of the
set is an error naming the tag and the field.

The object converter marks temporary object, audio and cyclic references
with the low twelve bits of their slot in the salt. Installed tag salts add
the map's salt base to the slot. The two encodings stay distinct as a
campaign grows through thousands of tags. See `h1-objects/src/convert.rs`.

The import runs three steps per source (the table in
[asset-store.md](asset-store.md), "Import CLI"). The level step runs only
when no tag its Halo 1 scenario reaches errored.

For a multiplayer level, the importer walks the Elite biped's loose
dependencies on the campaign disc, including its body, collision, movement,
shield and animation graph. The source mission stays outside the level
list. Shared assets keep the multiplayer map's own variants.

The import builds the Elite first-person arms at
`halo1\characters\elite\fp\fp.mode`. The shoulder-cut mesh and its shader
come from the disc's first Elite biped by tag key. The importer exports
its shader and bitmaps even for a multiplayer-only import, then releases
the source cache. The converted cyborg hands supply the bind pose.

A later PC-only import can reuse the stored arms if the converter version
and cyborg bind pose match and all material dependencies are present.
Otherwise it requires the Halo 1 disc. A failed fit refuses the level.
[Node mapping and skin](objects/models.md#first-person-graphs).

## Model material selections

For a model with several images per material, the object converter
selects the shader entry's image unless the object overrides it.
`h1_objects::to_store` follows the `hlmt` to that `mode`, then to the
selected `shad` instances and their single-image `bitm` tags. This keeps
each Grunt armour texture paired with its own reflection and rank colour
masks. Models without a selection use the asset converter's shared copy.

## The closure test

The closure is the scenario's references through the Halo 1 map, each tag as
the key its converter gives it. A level whose closure holds an errored key is
listed in `errors.txt` with the keys, the report names each error, and the
conversion does not run. Past that test a failed conversion records its error
on the scenario's key (`Store::record_error`, `Store::refuse_conversion`).

No file in the store is written over, so a level an earlier import entered
stays listed and plays as it did; the report and `h2 h1 store errors` say the
new import failed. A level with no earlier import is not listed.

| Case | Result |
|---|---|
| a tag whose key the disc holds, met in a CE map | not converted; the report counts it |
| a `bitm` or `unic` no asset step gave (lightmap pages, the level's text) | put with the level (`level_made`); each `unic` of the level's text (`halo1\h1\<path>`) carries its rows as its payload (`LevelSet::payloads`), and a level `snd!`, `unic` or `sky ` without its payload is a named error at the import (`h1_store::PAYLOAD_GROUPS`, `h1_convert::level::to_loose`) |
| such a tag an earlier import or another map put | put again, so a converter change reaches it: the store's dedup reuses the copy with the same bytes, payload included (`Store::put_built`), and the level names it; other bytes are the level's variant. Only a key this source's asset or object step gave this run is that step's and stays (`level_held`). |
| the `char` its actors become, and the `bipd` an actor variant with its own colours names (keyed by the `actv` path, `Converter::actor_biped`); an `effe` or `jpt!` only its scripts name, and the particles, movement, contrails, point physics and lights (`prt3`, `pmov`, `cont`, `pphy`, `ligh`) such an effect is built with (d40's `large explosion small flare`) | put with the level |
| the `hmt ` pickup text, the machines and lights unique to a fixture placement, the `itmc` and `vehc` collections its spawns name (Halo 1 has no tag they convert from) | put with the level |
| an error recorded for a `char`, `hmt `, `itmc` or `vehc` by any level | does not refuse a level before its conversion runs (`only_level_made`) |
| any other key the level names that nothing put | a named error; `Store::add_level` refuses a closure naming a key the store lacks (a Halo 2 template when Halo 2 is not extracted) |
| a `halo1\` `snd!`, `unic` or `sky ` the closure reaches whose copy the level names (its variant, else the main file) has no payload | `Store::add_level` refuses the entry (`Error::NoPayload`), as `level_sandbox::settle` would at load |

No Halo 2 tag stands in for any of them. A Custom Edition map takes the
multiplayer path with the Halo 1 sandbox; its `mod2` models and bitmaps
convert like the disc's `mode` and `bitm`, and a Custom Edition campaign map
is a named error.

## What's left

| Item | State | Where |
|---|---|---|
| Xbox disc import on real data | written, not run | `h1_import_tests.rs` (`#[ignore]`) |
| Custom Edition campaign maps | named error | `crates/games/h1-import/src/import.rs` |
