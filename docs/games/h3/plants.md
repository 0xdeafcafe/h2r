# Halo 3 plants: grass, ferns, vines and rubble

Status: Built. Not compiled, imported or seen in a game: see "Not verified".
Code: `crates/games/h3-convert/src/plants.rs` (reading), `plants/field.rs` (what becomes of a structure's plants), `plants/tags.rs` (the Halo 2 set), `crates/games/h3-import/src/h3_store_plants.rs` (storing). Tests: `plants_tests.rs`, `field_tests.rs`, `tags_tests.rs`; every map with `cargo xtask import-check --game halo3 --parts --part plants`.
Switch: none.

Halo 3 calls its plants decorators. A level's go one of two ways, by how far Halo 3 draws them.

```mermaid
flowchart LR
  dctr[dctr: texture, look, fade, model] --> read[plants::set, Source::shapes]
  sbsp[sbsp clusters: decorator_groups] --> inst[plants::packed, 16 bytes a plant]
  read --> choose[field::choose]
  inst --> choose
  choose -- near sets --> cache[PlantGrid at sbsp +0x234]
  choose -- far sets, wall sets --> geo[meshes in the cluster's sections]
  geo --> page[one lightmap page, a texel a plant]
  read --> decr[DECR and shad, listed at scnr +0x378]
  decr --> cache
```

## What Halo 3 stores

| Of a plant | Bytes | Read as |
|---|---|---|
| Place | 3 `u16` | the group's least corner and that many steps |
| Kind | `u8` | which of the model's subparts it shows |
| Motion | `u8` | how far it bends, or under the sun look how much sun it takes |
| Turn | 4 `i8` | a quaternion; its squared length is the plant's size |
| Light | 4 `u8` | red, green, blue and an exponent, baked, before exposure |

A model is one mesh of strips with no index buffer. Its texture is cut out by alpha.

## The two ways

`field::choose` decides a set at a time, for each structure.

| A set | Goes | Seen to |
|---|---|---|
| gone within `CACHE_REACH`, 24 units | Halo 2's decorator cache | 8, 16 or 24 units, the least that holds its fade |
| seen further | the cluster's own geometry | any distance, with no fade |
| hanging, or whose plants point more sideways than up | the cluster's own geometry | any distance, with no fade |

A structure takes `BAKED_TRIANGLES` of baked plants at most. Sets are taken whole, those seen furthest first, then the walls' with the fewest triangles first. A set with no room goes in the cache, and a far one is then a named loss with its plant count.

Plants in the cache can be edited with ick's plant brush. Baked plants are part of the structure and cannot.

## The set

`plants::tags::set` writes a `DECR` with one class of models.

| Variants | Size | Weight |
|---|---|---|
| one a kind, which imported plants name | 0.15 to 1.0 | 0, never chosen by chance |
| one a kind again, for ick's brush | 0.35 to 0.65 | 1 |

- The shader is a copy of Halo 2's own decorator model shader (`tags::TEMPLATE`) with the set's texture.
- A two sided set has each triangle twice, once each way round.
- A texture Halo 3 keeps as linear light (`curve` 3, the ivy's) is stored again in gamma 2 as `<path>_gamma`, the way Halo 2 reads every picture (`h3_map::bitmap::Level::linear_to_gamma`).
- The level's list has a place for every `dctr` of the map, in tag order. One that does not convert leaves its place empty.

## Light

| Way | Carries |
|---|---|
| Cache | a colour a plant. `h3_tags::plant_light` picks the byte that shows a middling albedo as Halo 3's tone curve does at the level's own exposure. That is the middle of what the camera moves between, so each view moves the kept light to its own exposure along the same curve (`h3_render::exposure::Driver::frame`, `native_render::plant_light`) |
| Geometry | a texel a plant in one lightmap page after the structure's own, the same whichever way a surface faces |

The shaded and sun looks are worked out once a plant, as the mean over its vertices, from the sky's sun.

## Limits

| Halo 2 | Holds | Past it |
|---|---|---|
| Sets a level | 128 | the set's plants are a loss |
| Kinds a set | 32 (64 variants) | the set is a loss |
| Indices a set | 32,767 | the set is a loss |
| Plants an 8-unit cell | 32,767 | the set is a loss on that structure |
| Turn, size | 16 steps each | rounded |

## What is not carried

- Wind: Halo 2's native draw does not bend model plants, so every plant stands still. A named loss.
- The alpha cut is Halo 2's and the native material's, not Halo 3's lower one, so thin leaves lose a little of their edge.
- Dynamic lights on the plants of the cache.
- A set whose model is blank on the disc: Halo 3 draws none of it either. A note, with the count.

## Not verified

- No import or game run has drawn a plant.
- The way round of the quaternion. The `structure` part compares leaning plants with the ground under them, both ways round, and fails if the other fits better.
- The scale of the sun look's own light (**S**: the sun's colour over pi). A capture of an underwater plant settles it.
- Which way Halo 2's decorator pass culls a one sided set (**S**: as the structure, counter-clockwise about the normal).
- The cost of `BAKED_TRIANGLES` in frame time. No measurement backs the number.
