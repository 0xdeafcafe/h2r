# Halo 1 multiplayer: the converted structure BSP

The structure BSP built for a converted map. Part of [multiplayer-sandbox.md](multiplayer-sandbox.md).

## The converted structure BSP (**Built** as `h1_convert::structure`)

`convert::multiplayer::level_set` reserves fresh `sbsp` and `ltmp` slots
under the Halo 1 scenario path. `Structure::write` writes both trees,
each cluster's render geometry as a raw `blkh` block, and one BSP section.
The scenario descriptor points to these tags and carries fixups for the
file offset, size and address that the build supplies.

- **Render geometry.** Each Halo 1 lightmap material is a mesh, split by Halo 1 cluster into one section per cluster, with triangles wound for Halo 2 (decided once per level) and the streams position, texture, frame, lightmap coordinate and incident light direction. Stream formats and limits: [reference](notes/2026-12-05-multiplayer-structure-reference.md#render-geometry).
- **The wide render path** (`h1_convert::structure::wide`). A level with a cluster past one section's `u16` indices (more than 65,535 vertices or indices) is not refused: every cluster becomes one run with `u32` indices, written through the neutral entry as a render-only `wgeo` tag at the `sbsp`'s path (`structure::wide::write_wgeo`, [wide-geometry.md](../../../engine/wide-geometry.md#the-neutral-entry)), which a build from the store reaches as the BSP's companion, and the `sbsp` keeps each cluster's part table as a wide twin's does (ranges zero, no subparts, indices or vertices, the visibility code over the parts' boxes, the run's bounds). A level under the cap converts as before. Either way the map's notes say which path it took (`render: retail sections ...`, or `render: wide sections ... (cluster N holds V vertices and I indices, past one section's 65535 (u16)); no leaf triangles ...`): the `sbsp`'s leaf triangles name a `u16` triangle of a section that holds none, so object lighting finds no triangle under an object on a wide level. Each campaign BSP takes the same path on its own (`h1_campaign::structure::Prepared::write_wide`, its scenario slot the Halo 1 BSP index). A collision BSP past a `u16` field takes the neutral wide form (`collision::convert_level`, `LevelBsp::Wide`). The tree checks, the leaf triangles and the placement searches read either form (`collision::Tree`). Its `wgeo` tag carries the collision block (`structure::wide::write_wgeo`, beside the wide render's sections when the level has them), and its `sbsp` keeps the empty collision header a wide twin keeps, its leaf runs over the wide BSP's leaves and the type 7 MOPP the `wgeo` writer gives (`LevelBsp::mopp`, `Structure::write_wide_collision`). Solid scenery merges into such a level in the wide form (`scenery_collision::merge_wide`, over `level_geo::wide_bsp::WideBsp`); a retail level is widened for the merge and narrowed back after its last piece (`scenery_collision::narrow`, `wide_bsp::to_tags`), a field past its `u16` refused by name. The map loads once admission takes a `wgeo` collision block (the `hit_readers` and `physics` caps, [wide-geometry.md](../../../engine/wide-geometry.md#admission)). A campaign BSP past a `u16` field is still refused (`collision::past_u16`).

- **Every render field retail fills.** Part kinds, bounding spheres, cluster section info, compression and lighting flags, the cluster tail and predicted resources, and a visibility MOPP with a reorder table per section (without them the engine's volume pass faults). `tests/render_fields.rs` surveys retail and fails if a converted map differs. Every field, address and test: [reference](notes/2026-12-05-multiplayer-structure-reference.md#every-render-field-retail-fills).

- **Bitmap images say "not cached".** Every converted image has `0xffffffff` at `+0x20..+0x33` (`IMAGE_NONE_WORDS`), as every retail image does; any other value reads as resident in a texture cache slot. Evidence: [reference](notes/2026-12-05-multiplayer-structure-reference.md#bitmap-images-say-not-cached).

- **Clusters and portals** (`h1_convert::clusters`). Halo 2 draws a structure by flooding portals from the camera's cluster, so Halo 1's clusters, portals and leaves are kept, each surface goes to every cluster it is in, and the visibility rows carry over in the original cluster order. Portal layout, the flood model (`h1_convert::flood`) and its proofs: [reference](notes/2026-12-05-multiplayer-structure-reference.md#clusters-and-portals).

- **Materials** (`h1_convert::textures`). Each render material names its rebuilt source shader; collision palette entries keep the source shader and translate its physical material into the globals index. Both palettes keep source order, and a missing shader stops conversion. Source and layout: [reference](notes/2026-12-05-multiplayer-structure-reference.md#materials).

- **Halo 1's own textures** (`h1_convert::textures`). The structure's shaders are rebuilt as `shad` records on the appropriate Halo 2 stem with Halo 1's converted bitmaps (`textures::plan`, `Retexture::install`). Map offsets per `senv` field: [reference](notes/2026-12-05-multiplayer-structure-reference.md#halo-1s-own-textures).

- **Terrain detail blend and shader image list (Built).** `senv +0xb0` and `+0xf4` pick the detail blend and micro detail operations; non-default ones get their own colour pass, and the rebuild fills the `shad +0x2c` image list. Formulas, the disc survey and tests: [reference](notes/2026-12-05-multiplayer-structure-reference.md#terrain-detail-blend-and-shader-image-list).

- **The sky is Halo 1's** (`h1_convert::sky`). Each converted cluster keeps Halo 1's sky index (`+0x6e`), a cluster with none takes the nearest cluster's through portals, and one no sky reaches names none (`0xff`). The scenario references each converted Halo 1 sky in source order, up to 128 (the cluster's signed byte). Engine reads and the a10 cryo bay finding: [reference](notes/2026-12-05-multiplayer-structure-reference.md#the-sky-is-halo-1s).

- **Lightmap** (Halo 1's own). One group and a page of its own per lit cluster, packed from the texels each cluster's charts read (`clusters::lightmap_pages`, `h1bitmaps::atlas`); the pages keep Halo 1's R5G6B5 format and swizzle at half Halo 1's light (`h1bitmaps::atlas::to_halo2_light`), and every texel no lit triangle covers (Halo 1's padding, the pieces' borders, the black between them) takes its nearest covered texel's light (`h1bitmaps::atlas::fill_uncovered`). The packing, the light maths and the page sizes: [reference](notes/2026-12-05-multiplayer-structure-reference.md#lightmap). The `ltmp` root's `+0x38` holds `h1lm` (`structure::LTMP_HALO1_MARKER`), a word Halo 2 never reads (every load through `[0x004e0344]` reads `+0x34`, `+0x80` and `+0x84` only); it tells the engine to light objects Halo 1's way ([h1-shaders.md](../../../engine/native-render/h1-shaders.md)).

  **Colour pages with no palette (E).** Halo 2's pages are P8 with a palette per cluster, but nothing in the engine needs P8, so pages stay as Halo 1 stored them. Addresses: [reference](notes/2026-12-05-multiplayer-structure-reference.md#colour-pages-with-no-palette).

  **Every converted image is a cache resource (`0x200`).** Without the bit the texture cache hands back a null texture and a converted level draws without light; `h1bitmaps` sets it on every converted image (`IMAGE_CACHED`). The a10 capture and addresses: [reference](notes/2026-12-05-multiplayer-structure-reference.md#every-converted-image-is-a-cache-resource).

**Proof (tests).** `structure_tests.rs` round-trips invented levels through Halo 2's decoders, and the ignored `beavercreek_converts_onto_its_halo_2_base_and_reads_back` converts the real map. Both use a stand-in MOPP block, and nothing written for play does. Counts: [reference](notes/2026-12-05-multiplayer-structure-reference.md#proof-tests).

Not covered by the engine reading and left empty: root blocks at `+0x4c` and `+0x1d0`, which every retail multiplayer BSP fills (survey: [multiplayer.md](multiplayer.md), "Open items"). `+0x94` (one zeroed element) and `+0x148` (a sound cluster) are written (`structure.rs`). No direct read of the empty ones from the active BSP pointer was found; if the game faults on load, they are the first suspects.

## What's left

| Item | State | Where |
|---|---|---|
| Root blocks `+0x4c`, `+0x1d0` | Written empty; no engine reader found | `structure.rs` |
| Cluster split | A guess ("clusters whose centre lies ...") decides thousands of cases | `clusters.rs` |
| Windowed boot of every map | Only a game run proves the engine loads the converted `sbsp`/`ltmp` | game run |
