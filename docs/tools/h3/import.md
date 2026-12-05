# Halo 3 in the tag store: one map, Halo 2 engine

Status: Partly built. Slices 0 to 5 are built and pass their tests ([map-format.md](map-format.md), [tags.md](tags.md), [bitmaps.md](bitmaps.md), [geometry.md](geometry.md), [lighting.md](lighting.md)), with the gaps slice 10 lists; slice 6's scenario, level entry, discovery and fog are built, its round in each sandbox not yet played ([scenario.md](scenario.md)); slice 9's ambient sound converts and each cluster names its entry, not yet heard in game ([sound.md](sound.md)); slice 7's instance physics is built (a player stands on instance floors in game); slice 8's sky, scenery and devices are built, static and without decals, its disc tier not yet run ([objects.md](objects.md)); slices 10 to 12 are not.
Code: `crates/tools/h3map` (reader, typed definitions: [tags.md](tags.md)), `crates/tools/h3convert` (structure BSP: [geometry.md](geometry.md); scenario: [scenario.md](scenario.md)), `crates/apps/cmd-h1/src/h3_store_import.rs` and `h3_store_level.rs` (`h2 import halo3`), `crates/formats/xma` (XMA2 decoder), `crates/tools/h3-assets` (bitmaps and sounds: [bitmaps.md](bitmaps.md), [sound.md](sound.md)).
Switch: none. The level takes the `game.sandbox` setting like a Halo 1 level ([asset-store.md](../h1/asset-store.md)).

A Halo 3 (Xbox 360) multiplayer map, read from the owner's `halo3.iso`, has its visible assets imported once into the tag store under `halo3\`, beside Halo 2's and Halo 1's. The level then builds on load like a Halo 1 level. It is drawn with Halo 3's own materials ported natively and lit by Halo 3's own SH lighting through Halo 2's renderer, under Halo 2 fog, with a Halo 1, Halo 2 or (later) Halo 3 sandbox. The Halo 3 executable is not recompiled or decompiled: it is the spec for the native ports, read in Ghidra.

| Owner's pick | Choice |
|---|---|
| First map | Guardian: indoor, four material families, no water |
| Materials | Hand-ported to Rust + WGSL, one family at a time, like Halo 1's nine families |
| Static lighting | Halo 3's SH data goes into Halo 2's renderer, through the lightmap bundle of [gpu-lightmaps.md](../../rewrites/native-render/lighting/gpu-lightmaps.md) |
| Fog | Halo 2's, authored per level |
| Material passes | Halo 3's albedo pass and lighting pass fused into one forward WGSL pass per material; same maths, Halo 2's frame ([materials.md](materials.md)) |
| HDR | Halo 3 surfaces apply Halo 3's own exposure, then write into Halo 2's LDR frame. An HDR frame with tone mapping for Halo 2 maps is a debug-menu row ([debug-menu.md](../../extensions/debug-menu/debug-menu.md)), off by default |
| Sound | Our own XMA2 decoder in Rust; no external tool |
| Milestone 1 | Guardian playable with the Halo 1 and Halo 2 sandboxes, with its ambient sound |

## Pipeline

```mermaid
flowchart LR
  iso[halo3.iso] --> xdvdfs[XDVDFS at the XGD2 game partition]
  xdvdfs --> map[guardian.map + shared.map + mainmenu.map]
  map --> h3map[h3map: header, sections, tag index, zone/play pages]
  h3map --> conv[per-tag converters]
  conv --> store[tag store: halo3\ keys]
  conv --> lm[lightmap bundle: SH layers]
  store --> level[level entry: scenario + BSP]
  level --> build[build on load, per sandbox]
  xex[default.xex] --> ghidra[Ghidra via XEXLoaderWV] -.spec.-> conv
```

## The source data

| Part | What it is | Our work |
|---|---|---|
| Disc | Xbox 360 XGD2; the game partition is an XDVDFS volume at a fixed offset | Teach `crates/formats/xiso` the offset |
| Map container | Cache version 11, big-endian; header, four sections (debug, resource, tag, locale), each mapped by a per-section mask | `h3map` |
| Tags | Uncompressed memory image; every tag of a multiplayer map is in its own file | Typed definitions, our own |
| Resources | `zone` lists resources, `play` lists pages; a page is stored or raw Deflate, and may live in `shared.map` or `mainmenu.map` | `h3map` opens the shared maps too |
| Bitmaps | Xenos 2D-tiled DXT and DXN | Untile, then the store's `bitm` |
| Geometry | `render_geometry` with compressed positions and texcoords (bounds in the compression info) | To Halo 2 `sbsp` clusters, instances baked into them, instanced collision ([geometry.md](geometry.md)) |
| Collision | `collision_bsp`; Halo 3's MOPP | Convert the BSP, regenerate the MOPP with `mopp::build_structure` |
| Static lighting | Per-texel SH lightmaps, per-vertex SH for instances, dominant light | Write SH layers into the lightmap bundle |
| Materials | `rm*` tags pick options from a `render_method_definition`; `rmt2` names compiled Xenos shaders | Native families; the microcode is read as spec |
| Sky | A `scen` in the scenario's `skies` block; `sky_atm_parameters` | Its render model as a Halo 2 `sky ` ([objects.md](objects.md)); Halo 2 fog authored for the level |
| Sound | XMA2 in `snd!` resources, reached through the `ugh!` gestalt | `crates/formats/xma` decodes; `h3-assets` stores Xbox ADPCM ([sound.md](sound.md)) |

Guardian's material families: `shader` (most surfaces), `halogram`, `decal`, `terrain`.

## Lighting

| | Halo 3 data | Lightmap bundle ([gpu-lightmaps.md](../../rewrites/native-render/lighting/gpu-lightmaps.md)) |
|---|---|---|
| Basis | Linear SH in world space plus a dominant light intensity, sun folded in | Linear SH in the tangent frame, divided by `ambient`, sun in its own layers |
| Change | | A basis field (`halo3`), four `Rgba16Float` layers of linear SH with the dominant light, Halo 3's own charts, per-vertex streams ([lighting.md](lighting.md)) |

One WGSL lighting arm reads both Halo 2 bakes and Halo 3 imports. The lighting work owns the bundle format and the arm; the Halo 3 import only writes bundles.

## Sources

| Source | Use |
|---|---|
| Our `halo3.iso` and `default.xex` (in Ghidra) | Proof of layout and behaviour |
| Assembly's retail Halo 3 plugins and Blamite | Plugin names and layouts used as our own (the owner's permission), each layout proven on retail data by the tag round trip; code re-derived, never copied (GPL-3). Values outside the plugins (string-ID set bases, fixture offsets) come from retail data |
| blam-tags `halo3_mcc` definitions | Hints only: PC layouts, checked against 360 data |
| XEXLoaderWV | Ghidra loader for the XEX; no PDB or MAP input |
| FFmpeg's XMA2 decoder and `wmaprodata.h` | The decoder is our own code; its code tables are FFmpeg's data, so the `xma` crate is LGPL-2.1-or-later (`THIRD_PARTIES.md`) |

Not used: projects derived from leaked builds, a decompilation of retail `default.xex` with Bungie symbol names, and blam-tags' Xbox 360 cache code (written against a development build).

## Slices

| # | Slice | Proof |
|---|---|---|
| 0 | `default.xex` in a Ghidra project (XEXLoaderWV built for our pinned Ghidra), functions exported | Function count and the render entry points named |
| 1 | `h3map`: disc partition, header, sections, tag index, names, zone/play pages, shared maps | Every page of Guardian decompresses to its recorded size |
| 2 | Typed definitions: `scnr`, `sbsp`, `sLdT`, `mode`, `bitm`, `rm*`, `rmt2`, `rmdf`, `rmop`, `pixl`, `vtsh`, `skya`, `coll`, `phmo`, `scen` | Byte-identical round trip per tag |
| 3 | Bitmaps: untiling and formats into `bitm` ([bitmaps.md](bitmaps.md); partly built) | Studio render of Guardian's bitmaps |
| 4 | Geometry and collision into `sbsp`, MOPP regenerated | Walk the BSP headless |
| 5 | SH into the lightmap bundle (with the lighting work; [lighting.md](lighting.md), per-pixel part built) | Studio render against a Halo 3 capture |
| 6 | Playable Guardian: level entry and discovery; multiplayer placements (respawn-point scenery, starts, CTF flag spawns and returns, weapon and equipment placements with their mode, team and timing fields) to Halo 2 netgame flags and sandbox rows; Halo 2 fog | Guardian in the map list; a round in each sandbox: spawn, pick up a mapped weapon, score an objective, respawn |
| 7 | Instance physics: the BSP-physics rows of the instances, collision materials, flagged surfaces | Through the loaded map: a biped walks and a rigid body lands on an instance-only floor (agent API) |
| 8 | What the player sees beyond the BSP: the sky (a `scen` model), placed scenery and devices (man cannons, lift, halogram), decals (`decs` to `rmd `) ([objects.md](objects.md); built static, decals left out by name) | Studio and game captures of a skyline under Halo 2 fog, a lift ride, a decal on its surface |
| 9 | Ambient sound: the acoustics palette's two `lsnd` loops through `snd!`, `ugh!` and pages into the store, chosen per cluster | Heard in game: the loop seam and the indoor change |
| 10 | Correctness: bounded resource spans (one owner of the segment types), interleaved bitmaps (the level's reflection cubes), mip tails and cube mips, per-vertex SH (the draw-to-chart mapping is built, [lighting.md](lighting.md), "Draw to chart"), blended `rmsh` parts | Reads one byte into a neighbouring resource fail; faces and mips compared with retail |
| 11 | Material families: one fused, lit `shader` option set proven against retail first, then the rest of `shader`, `terrain`, `decal`, `halogram` ([materials.md](materials.md); spec tooling and the `shader` standard family built, not yet proven against retail) | Matched-exposure renders against retail: the common bumped wall, glass, a decal |
| 12 | Performance baseline at the first drawable frame (laptop, `h2 lab`): submitted and visible triangles, draws, CPU and GPU frame time, an enclosed view and a long sightline | Numbers in `notes/` |
| 13 | Later: the Halo 3 sandbox (weapons, vehicles, bipeds, `jmad`) | |

The store's prefix, folder names and `Game` enum are parameters: `h1store::key::Game` (`crates/tools/h1store/src/key.rs`), `Built::new_in` in `h1store::bridge` (the game's own keys are not templates), `Store::open_game`, and `Game::Halo3` in `crates/tools/workspace/src/sandbox.rs`. See [asset-store.md](../h1/asset-store.md), "One store, several games".

## Import CLI

```sh
h2 import halo3 [iso] [--map NAME]... [--data DIR] [--disc halo2.iso] [--force] [--dry-run]
```

| Part | Behaviour |
|---|---|
| `[iso]` | default `disc/halo3.iso` |
| `--disc` | the Halo 2 disc, whose global materials the collision materials index: `$H2_DISC`, else `halo2.iso` beside the Halo 3 disc, else `disc/halo2.iso` |
| `--map NAME` | a map of the disc, repeatable; default `guardian`. The import opens it and the shared maps its `play` tag names (`h3map::disc::open_set`) |
| steps | per map: every `bitm` through `h3_assets::store::to_store`, then the background sounds and sound environments the acoustics palettes name, with every sound they name ([sound.md](sound.md)), then every structure BSP through `h3convert::structure::convert` and `to_store` (an `sbsp` and an `ltmp`), then each BSP's lightmap bundle through `h3convert::lighting::convert` to `<data>/lightmaps/<map>-bsp<N>/` ([lighting.md](lighting.md), "The bundle") and the maps its native materials read through `h3convert::textures::pack` to `<data>/materials/<map>-bsp<N>/textures.h2tp` ([materials.md](materials.md), "The texture pack"), then the level: the stored Halo 3 shaders of the materials a native family covers and placeholder shaders for the rest ([materials.md](materials.md), "The stored material"), the scenario through `h3convert::scenario::convert`, the entry `halo3/levels/<map>.toml` ([scenario.md](scenario.md), "The import's level step"); each is put under `halo3\` into the Halo 3 store (`Store::open_game(Game::Halo3, <data>/tags)`) |
| needs | Halo 2 extracted into the store (`h2 tags extract`): the level is written over `beavercreek`'s elements, reads `beavercreek`'s copies of the shared Halo 2 tags and names Halo 2's multiplayer collections; without it the level is refused, named. The level's content (`content/halo3/levels/<map>.toml`) and the sandbox rows are read from the checkout |
| errors | a tag that does not convert (an interleaved bitmap, an image with no pixels in the file, a BSP the writer refuses), and each placement or field the scenario conversion leaves out, is a named error recorded under its key and the map's stem in `<store>/halo3/errors.txt`; the import goes on. The exit is non-zero only when the disc or a map cannot be read |
| rerun | a map whose SHA-256 is in `halo3/sources.txt` under the current converter (`halo3/converter`, `h3.<n>`) is skipped; `--force` converts again and every unchanged key is reused |
| output | per map: bitmaps and structure tags new and reused, the looping sounds, sounds (ADPCM size, longest permutation) and environments, the error count, the lightmap bundles and texture packs written, the level's starts, flags, items, starting equipment, native Halo 3 shaders and placeholder shaders, then each error, what each sound lost, each item's `row` (role, Halo 2 tag, Halo 1 tag) and each unmapped entry |

The command is `crates/apps/cmd-h1/src/h3_store_import.rs`, in the crate of `h2 import halo1`: the two commands share the store, the disc helpers and the `import` dispatch (`h1_cmd::run_import`), and a separate crate would only repeat those. The disc-tier tests (`h3_store_import_tests.rs`, `$H3_ISO`) import Guardian into a temporary store, empty (the level refused) and over an extracted Halo 2 (`$H2_TAGS`; entered and built on load under both sandboxes).

## Not verified

- The Deflate wrapper on every page kind, and the layout of interleaved bitmaps ([bitmaps.md](bitmaps.md), "Not verified").
- Whether the engine draws Halo 3 polygon and object counts at frame rate. Halo 3 levels and models carry several times Halo 2's triangles; a performance pass (measured on the laptop through `h2 lab`) follows the first playable Guardian.
