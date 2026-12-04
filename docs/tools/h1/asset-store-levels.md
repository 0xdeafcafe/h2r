# Halo 1 levels in the tag store

Status: Built (slice 5 of [asset-store.md](asset-store.md)); the Xbox disc import is written and not run on real data, the Custom Edition import is run.
Code: `crates/tools/h1convert/src/level.rs`, `crates/tools/h1convert/src/fresh.rs` (`Prepared::level_set`), `crates/tools/h1campaign/src/lib.rs` (`convert_set`), `crates/apps/cmd-h1/src/h1_store_import.rs`.
Switch: none.

A level is a scenario, its BSPs and lightmaps, and the few tags only it has.
`h1convert::level::to_loose` turns what a level conversion made into
`Built` tags. The conversions are the ones that wrote a Halo 2 map:
`h1convert::convert::Prepared::level_set` (a multiplayer map, the Halo 1
sandbox) and `h1campaign::convert_set` (a campaign level). Each stops where
the old path began to build its map: a `TagSet` of the tags it made, the
base's tags it edited, and the scenario and BSPs as block trees.

| In the conversion's set | In the store |
|---|---|
| the scenario | `halo1\<Halo 1 scenario path>.scnr`: placements, palettes, scripts, AI, cutscenes, recordings, ambience palettes |
| a structure BSP | `halo1\<path>.sbsp`, a BSP-region tree: collision, MOPP, clusters, portals, sound clusters, each cluster's geometry a raw resource of the tag |
| its lightmap | `halo1\<path>.ltmp`, and its bitmap pages as `.bitm` (below) |
| a BSP descriptor of the scenario | one `Bsp` field; the build fills its three words |
| a tag the conversion built or edited | `halo1\<its name>.<group>`: a reference to it is a `Ref` |
| any other tag (the retail base's) | its retail key: a reference to it is a Halo 2 template, listed in `LevelTags::templates` |
| a datum word of the scenario's scripts | a `Ref`; the scenario's words are read untyped, as `h1convert::scratch` reads them |

The simulation table and the sound gestalt are not in the set: they are made
at build ("Per asset, per level, per build"). A datum that is no tag of the
set is an error naming the tag and the field.

The import's steps per source, each recording its named errors in the store:

| Step | Entry | Put |
|---|---|---|
| assets | `h1convert::store::to_store`, each tag of a handled group | the keys of "Assets into the store" |
| objects | `h1objects::to_store::to_store`, each object tag | the keys of slice 4 |
| level | the closure test, the conversion, `to_loose`, `Store::put_built`, `Store::add_level` | the scenario, BSPs, lightmaps and level-only tags, then the entry |

In a Custom Edition map a tag whose key the disc holds is not converted
(the report counts it). The level step runs only when no tag its Halo 1
scenario reaches errored: the closure is the scenario's references through
the Halo 1 map, each tag as the key its converter gives it. Such a level is
listed in `errors.txt` with the keys, the report names each error, and the
conversion does not run. Past that test a conversion that fails records its
error on the scenario's key (`Store::record_error`, `Store::refuse_level`).
A `bitm` or `unic` the level's tags name that the store does not hold (the
lightmap's pages, the level's own text), the `char` its actors become, an
`effe` or `jpt!` only its scripts name, and the `hmt ` pickup text and the
`itmc` and `vehc` collections its spawns name (Halo 1 has no tag they
convert from), are put with the level (`level_made`). An error recorded for
a `char`, `hmt `, `itmc` or `vehc`, by any level, does not refuse a level before its
conversion runs (`only_level_made`); any other key
the level names that nothing put is a named error, and `Store::add_level`
refuses a closure that names a key the store lacks (a Halo 2 template when
Halo 2 is not extracted). No Halo 2 tag stands in for any of them.

A Custom Edition map is converted by the multiplayer path with the Halo 1
sandbox. Its `mod2` models and its bitmaps convert like the disc's `mode` and
`bitm`; a Custom Edition campaign map is a named error.
