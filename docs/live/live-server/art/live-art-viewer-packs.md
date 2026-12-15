# Live art: the 3D viewer, map packs and mods

### In the 3D viewer

**Water, weather and haze.** The `water` class material ripples
(`water3d.ts`: a few procedural travelling waves bend its normal, no
pictures), is glassy, and at grazing angles reflects the sky's colour
(its clear colour, else its fog's) and turns opaque (Schlick
Fresnel). The weather (`weather3d.ts`) is GPU points in a box around what
the camera looks at, fixed in the world and wrapping as it moves: rain
falls as streaks, snow and motes drift; each point is drawn only inside
one of its system's boxes and outside its kept-out volumes (tested in the
vertex shader against float textures). The toolbar's Weather switch
shows when a level has some.

Both keep the view redrawing while shown,
and hold still when motion is reduced. A level's fog is its sky's
atmospheric fog (else its secondary fog) as the tag gives it: linear from
`start` to `end` past the camera, never thicker than its maximum density.
A level with no fog of its own (Zanzibar, Colossus, Foundation, the
converted Halo 1 maps) is drawn nearly clear, as the game draws it: only
the viewer's faint blue-grey haze, so far scenery still reads as far.

The
sky light's `glow` once gave such levels a haze in its colour, as thick
as its "density"; that record is the light's colour and power (its
radiosity parameters), and the haze drowned Halo 1's maps in cyan.

**Loading.** The viewer draws the level as soon as `map.glb` has loaded,
untextured (each look shows its class material), then fetches the
pictures sixteen at a time (`textures3d.ts` `deferTextures`,
`streamTextures`; `PICTURES_AT_ONCE` in `scene.ts`) and swaps each in
when it arrives: the images are decoded off the main thread
(`createImageBitmap`, no flip, no colour conversion). Player, weapon and
vehicle models wait for `map.glb` (`ModelLibrary.hold`), so they don't
share its bandwidth. Placed objects of one model are instanced (below).

Every
art URL the site builds carries the manifest's `source` stamp (`?v=<first
16 characters>`, `web/src/map/geometry.ts`); the picture and sky URLs
keep it. The art server (`crates/live/live-server/src/art.rs`) answers a
stamped request with `Cache-Control: private, max-age=31536000,
immutable` and anything else with `no-cache`, and sends a file's `.br`
copy to a browser that takes Brotli, else its `.gz` copy to one that takes
gzip ([Packing](live-art-pipeline.md#packing)). The glTF loader (`web/src/viewer/gltf.ts`)
has meshoptimizer's decoder; the pictures get the GPU's most anisotropic
filtering (up to 16) and mipmaps.

A new extraction
has a new stamp, so nothing stale is kept. Measured on a 10-core Mac,
Chrome, cache off, median of five (time to the first drawn frame /
fully textured, ms):

| | before 13 | 13, uncompressed |
|---|---|---|
| Outskirts, local | 489 / 504 | 307 / 663 |
| Zanzibar, local | 373 / 379 | 211 / 380 |
| Outskirts, 100 Mbit/s | 2443 / 2461 | 1823 / 2702 |
| Zanzibar, 100 Mbit/s | 690 / 695 | 498 / 862 |
| Outskirts, 25 Mbit/s | 6953 / 6968 | 6052 / 7162 |
| Zanzibar, 25 Mbit/s | 1421 / 1426 | 919 / 1468 |

The geometry is most of the wait; gzip takes Outskirts' to about a third
on the wire.

**Performance (measured 2026-11-19).** `bun run bench:viewer` (in `web/`,
after `bun run build`; `web/bench/viewer.bench.ts`) serves the built site
locally with the API and art from live.forbes.red, opens a game's page
with `?view=3d&perf` in headless Chrome and reports the load (requests,
bytes on the wire, ms to the first frame with the level and to fully
textured; median of cold runs, then one warm) and, with the replay
playing, draw calls, triangles and CPU ms per frame in `update()` and in
`draw()` (three.js's submission, not GPU time), with AO on and off.
It also reports GPU ms per frame (a timer query) and the frames a second
a paused view draws. `--profile` adds the functions the page spent its time in; `--census`
the visible meshes; `--timeline` every request; `--why` what asks a paused
view to redraw; `--pre JS` runs JS on the scene before measuring. `?perf` puts the scene on
`window.h2Viewer`; the scene marks `h2-viewer:first-map-frame` and
`h2-viewer:textured` with User Timing. On a 10-core Mac (cold, cache
off; load times swing with the network, by a second or two):

| | before | after |
|---|---|---|
| Old Mombasa (AI, 5 zones): first frame / textured | 5037 / 17017 ms | 2385 / 6398 ms |
| Old Mombasa, AO on: draw calls, draw ms | 3762, 19.6 (p95 20.9) | 1931, 9.8 (p95 10.5) |
| Old Mombasa: update ms | 1.3 (p95 18.3) | 1.1 (p95 1.3) |
| Cyclotron (4 players): first frame / textured | 1654 / 5011 ms | 1413 / 2838 ms |
| Cyclotron, AO on: draw calls, draw ms | 931, 5.1 (p95 5.5) | 497, 3.2 (p95 3.4) |

What changed: the ambient occlusion reads the depth the scene was drawn
with (the composer's target has a depth texture, `aopass.ts`) instead of
drawing the whole scene again for its own depth and normals, which also
had three look each mesh's program up again (skinned, instanced and plain
meshes shared that one material); the world matrices are updated once a
frame, not once per pass and again for the labels; floor probes for
bipeds' feet (`ground.ts`) go to a grid of the level's triangles
(`floorgrid.ts`) rather than raycasting every triangle of the level (the
update's 12 to 18 ms spikes on a campaign level); pictures sixteen at a
time (each is a round trip of 100 to 300 ms to the art host, so six at a
time was latency-bound: a campaign level's 197 took 12 s), and models
after the level. The sun's shadow map keeps the level's casters
(`web/src/viewer/shadowcache.ts`: drawn again only when the level, zones,
sun, height cut or opening sweep change) and draws only the moving casters
each frame; the occlusion is worked out at half size each way
(`AO_SCALE`, `aopass.ts`). What is left, by the profile: three's per-object
program checks (`getProgram`) between skinned and plain meshes. A campaign level with its AI is ~1900 draw
calls, of which the AI's skinned meshes are about 450 (223 meshes, drawn
and shadowed).

A paused or resting view draws only what changed: ambient motion alone
(water, weather, a model's clip running by itself) at about 30 frames a
second (`AMBIENT_FRAME_MS` in `scene.ts`), nothing at all when the game's
own animation pins every pose. A page opened on the 3D view loads the
viewer's chunk at once and the other route chunks after the level's
pictures (`web/src/index.tsx`). Numbers and what was left undone:
[viewer perf, 2026-12-14](../../notes/2026-12-14-viewer-perf.md).

`web/src/viewer/textures3d.ts` keeps both materials of every textured
mesh (the look and the class material its primitive's `flat` names), so
the toolbar's **Textures** button swaps them at once; the choice is kept
in `localStorage` under `h2.viewer.textures` (`on` unless `off`).

`web/src/viewer/scenario3d.ts` draws the `scenario` node: placements of the
same model, kind and zone become one `InstancedMesh`; the placement nodes
stay in the tree, hidden. The Show menu has **Objects** and a switch per
kind present; an object is hidden with its zone (`extras.bsp`). For frames
that move objects (`Frame.objects`: `{k, i, p, f, u, gone?}`, kind and
index as in `extras`, game coordinates), `ViewerScene.scenarioObjects` is:

```ts
// The placement's node, taken out of its batch and shown (unless its kind,
// the layer or its zone is hidden), or undefined when the level has no
// such placement. The caller then owns its position, quaternion and
// visibility; its scale is the placement's.
scenarioObjects.find(kind: string, index: number): THREE.Object3D | undefined
// The same from frame entries: moves each (game axes, as machines), hides
// the `gone`, shows them again when they come back. Returns whether
// anything changed (the scene redraws itself).
scenarioObjects.apply(list: readonly ObjectPose[]): boolean
// Every handed-out object back where the scenario placed it, in its batch
// (after a seek, or when the frames stop sending objects).
scenarioObjects.restAll(): void
```

### Map pack

The nine Multiplayer Map Pack maps ([map-pack.md](../../../formats/content/map-pack.md)) get the
same art as the disc's multiplayer maps (preview, `map.glb`, `sky.glb`,
views) under their own stems (`containment`, `deltatap`, ...), and the
playlist builder's catalogue lists each under the English name and
description its map list record gives (Containment, Sanctuary, ...),
with its map id. They are found in two places (`live_mappack`):

- `h2 live assets extract --mappack <iso>`: the map pack disc's
  `/demos/dlc/<package>/*.map`, named by the package's `patch_v3.lvl`
  record for the map (turned into a version 2 record:
  map-pack.md section 1).
- Where `h2 import-mappack` installed them under a runtime data root:
  `<data>/disk/Partition1/TDATA/4D530064/$c/<offer>/`, each package's
  map and its version 2 `patch.lvl` (name at `+0x114`, 32 UTF-16 units;
  description at `+0x354`, 128; map id at `+0x10c`). `h2 live assets
  extract` reads the default data root unless `--installed <data>` names
  another; `h2 play --live-local` reads the default one.

Each map opens with the retail disc's shared maps, like a disc map. A map
whose stem the disc (or an earlier source) already has is not added
again. The maps found are part of the art's cache key, so installing the
map pack later extracts again.

Nothing of them is in the repository.

### Halo 1 maps

The Halo 1 maps found as Halo 2 cache files under the runtime data root
(`live_halo1::installed`; the store import, `h2 import halo1`, keeps
levels as tags, [asset-store.md](../../../games/h1/asset-store.md)) get the same art as the
disc's maps: `map.glb`, `sky.glb`, the views and a preview, extracted by
the same code (`live_halo1`). They are real Halo 2 cache files, opened
with the Halo 2 disc's shared maps.

- **Where.** `h2 live assets extract` reads them from the data root its
  `--installed DATA` names (default: the one `h2 play` uses);
  `h2 play --live-local` reads the default data root. Campaign levels are
  `<data>/campaigns/halo1/<level>.map`, named by that folder's
  `campaign.toml` and pictured by its `cards/<level>.png`; the store import
  removes those maps for the levels the store holds, which are drawn as
  [Store levels](#store-levels). Multiplayer maps
  are the `<data>/maps/<dir>/manifest.toml` packages with a variant whose
  `origin.game` is `halo1`: the Halo 1 sandbox's map (`h1/`) when there is
  one, else the first (the level is the same in both), named and pictured
  by the package (`name`, `image`).
- **`--halo1 ISO`** runs the store import into that data root first (a
  source the store has recorded is skipped) and then extracts. Without it the
  extractor uses whatever is converted already; it never reads the Halo 1
  disc itself.
- **Names.** Each map is keyed by the name the game reports it by, the
  cache header's short name (`+0x198`): `h1_<map>` for a multiplayer map,
  the level's own name for a campaign level. So a live game or recording on
  one finds its geometry as a Halo 2 game does. A stem the Halo 2 disc (or
  the map pack) already has is never taken by a Halo 1 map. The game's
  staged copy of a converted multiplayer map
  (`<data>/disk/.../$c/<offer>/`, beside `h2recomp-map.toml`, which
  `live_mappack` finds like a map pack map) gives way to the Halo 1 entry.
- **Manifest.** The entry carries `"game": "halo1"` and `"name"` (the
  package's or campaign list's). `map/<stem>/preview` is the import's PNG,
  copied as it is; a map without one lists `map/<stem>/preview` under
  `skipped`. Halo 1 maps are not in the catalogue (`catalog.json`): their map
  list records are the import's, not the disc's.
- **Cache key.** Each map's path, size and header join the art's cache
  key, so a new conversion extracts again and an unchanged one does not.
  The store import records no per-map outcome here, so no map is listed as
  failed.
- **Frame.** Halo 1 levels are low-poly: a canyon floor is a few dozen
  large triangles, one or two to a frame grid cell, which [the
  frame](#pipeline) (step 3, at least 3 triangles a dense cell) would leave
  out. For a Halo 1 map any triangle makes a cell dense
  (`Level::with_sparse_frame`); Halo 2's maps keep the rule as it was.
- **Shared blocks.** The converter places identical tag blocks once, so a
  converted render model's blocks may lie in another tag's payload.
  `tags::model::RenderModelGeometry::read_in` then decodes the model
  against the whole metadata from the tag's address (as
  `collision::Bsp::read` does for collision); the extractor passes the
  metadata it has read already.
- **What differs.** The campaign levels' scripts are the converter's; when
  they do not decompile, no BSP is flagged cinematic and the level lists
  `map/<stem>/cinematic` under `skipped` (all its BSPs are drawn). Nothing
  of the maps is in the repository; the tests build invented packages.

### Store levels

The Halo 1 and Halo 3 levels the tag store builds (`<data>/tags/<game>/levels/<stem>.toml`,
[asset-store.md](../../../games/h1/asset-store.md)) get the same art as the
disc's maps, extracted by the same code (`live_store_levels`). Each level's
image is built as the game builds it
(`SandboxLevels::image`, a hit when the game or Studio built it already) and
opened as the game opens it (`vfs::store_map::open_image`); the extractor
reads maps from files, so `live_store_levels::write` lays each image down
under `<data>/live-art-levels/` for the run and removes it after.

- **Names.** A level is keyed by its qualified map name,
  `level_store::key::Game::map_name`: `halo1_<stem>`, `halo3_<stem>`. The
  game reports the same name: `live_telemetry::game_info` takes the active
  cache slot's file (`d:\maps\halo3_guardian.map`) when it is the header's
  bare stem behind one more `<game>_` word, so `GameInfo.map` is
  `halo3_guardian` and never meets Halo 2's `zanzibar` or `beavercreek`.
  A Halo 2 map, or a slot that cannot be read, keeps the header's name.
- **One level, one entry.** A Halo 1 level the store builds is added before
  the converter's maps ([Halo 1 maps](#halo-1-maps)), and a converted map
  whose stem is the same level (`a10`, `h1_a10` beside `halo1_a10`,
  `live_art::halo1_base`) is left out.
- **Manifest.** The entry carries `"game": "halo1"` or `"halo3"` and
  `"name"` (the level's English name from `LevelInfo`, else any language it
  has). `map/<stem>/preview` is `level_store::preview_path`'s picture, as
  stored; a Halo 1 campaign level without one takes its card from the
  import, `<data>/campaigns/halo1/cards/<level>.png`
  (`live_store_levels::preview`), so its art needs no converted `.map`. A
  level with neither lists it under `skipped`. Store levels are not
  in the catalogue (`catalog.json`).
- **Cache key.** Each level's header, size and image build id (what it was
  built from: tags, sandbox, packages) join the art's cache key, so a
  re-imported or rebuilt level extracts again and an untouched store does
  not. A level whose image does not build is left out and said.
- **Looks.** A store level's materials are not Halo 2 `shad` tags, so
  `live_looks` asks `live_store_looks::resolve` first (the same call
  textures the model sources' materials, the sky's among them):
  - *Halo 3.* A material is a stored Halo 3 shader (`rmsh`,
    `h3_tags::shader::Halo3Shader`) that names its maps by key; the built
    map holds no Halo 3 bitmap. The pixels are in the level's texture packs
    (`<data>/materials/<stem>-bsp<N>/textures.h2tp`,
    `level_packs::texture_pack`, one per BSP, opened for the thread that
    loads the level: `live_store_levels::texture_packs`, `live_store_looks::activate`).
    The picture is the first map the packs hold of the material's albedo
    (BC blocks decoded, a linear map encoded as sRGB): the first drawn
    layer's base map, then its detail map, the second and third detail
    maps, then the self-illumination map, each tiled by its own transform
    scale. A standard material with the default albedo is tinted by
    `albedo_color`; a `constant_color` albedo ignores the maps and a
    material with no map at all is a flat picture of `albedo_color` (the
    mid-grey of a missing picture is gone). The base map cuts out when the
    material is alpha tested. A blended material (glass, water, halogram)
    and a normal-only map get no picture, except in a sky, where every
    layer keeps its picture and blends by its blend mode
    (`live_store_looks::sky_blend`: additive, alpha, opaque in
    `asset.extras.blend`); a sky layer with no map stays empty for the
    sky's own colours.
  - *Halo 1.* A material is a Halo 1 shader tag (`senv`, `soso`;
    `h1_contract::shaders`) in the map; its base map is a converted `bitm`,
    decoded as any Halo 2 bitmap, tiled once per texture coordinate. The
    transparent groups get no picture.
  - Scenery, machines and other placed objects take their pictures through
    the same call (Halo 3's object materials are in every BSP's pack), and
    the geometry, the 2D views (drawn from the textured mesh), the sky and
    the features come from the shared extractor as for Halo 2.
- **Gaps.** A level's pictures that are not found are named in the
  manifest's `map/<stem>/shaders` note by reason (`halo 3 shader: base map
  not in the texture pack`, `halo 1 shader: no base map`). Not drawn from
  the packs: the detail maps' multiplication, bump maps and the glow,
  the terrain's blend of layers (its first drawn layer stands for the
  surface), and decal and effect layers (`live_layers`), which keep Halo 2's
  reading. A map whose load fails or panics (a reader that assumes Halo 2's
  tags) is listed under `skipped` as `map/<stem>/geometry` with the reason;
  the rest of the art builds. A Halo 3 level's preview is the disc's wide
  JPEG (`preview.jpg`, 463x152, Bungie's mark in its lower right corner)
  covered to Halo 2's 220x207 and cropped to its centre, which leaves the
  mark out, written as WebP (`live_art::halo1_preview`,
  `content::map_list::picture_rgba`).
- **Where.** The `--installed DATA` data root (default: the one `h2 play`
  uses); `h2 play --live-local` reads the default. Levels the store lacks
  are not drawn; run `h2 import` first.

### Mods

The Mods catalogue serves each release's cover and gallery from Live. On the
uploader's machine, `h2 live mods capture PACK_ID|MAP_ID` starts a private
headless game for each member. The CLI gets a Live capture permit and uses
the game agent to load the installed package, place the camera at player
starts and capture three rendered views.

The game binds the exact package,
tick, camera and PNG digest to the returned frame. For a pack, the CLI also
selects three member views for the release gallery. Private captures enter
the review queue and appear in the gallery after approval.

The site labels
retail map art when it uses it as a fallback.
[Capture options](../../../runtime/switches.md#tools) · [Gallery API](../api/live-api-content.md#verified-screenshot-uploads)

Installed mods, the map packages under `<data>/maps/`
([maps.md](../../../formats/content/maps.md)), get art of their own, extracted from the
patched map the game would load (`live_mods`), so the 3D view of a game
on a mod draws the mod's level, objects, scripted spawns and pictures,
not the retail map's.

- **Where.** The same data root as the map pack and Halo 1 maps:
  `--installed DATA` (default: the one `h2 play` uses), and the default
  data root for `h2 play --live-local`. Every valid package with patch
  layers is a mod; converted Halo 1 maps (packages with a variant per
  sandbox) are left to the Halo 1 section above.
- **Resolving.** Each package goes through `content::Library` as the
  game's package backend resolves it: its layers over the disc's map of
  its `[base] map` (or the map pack map `h2 import-mappack` installed),
  the base checked against the package's SHA-256, or its own whole map for
  a derived map. An offset-patched (PPF, IPS) result is written once into
  `<out>.mods/` beside the output while the extraction runs and removed
  after; a materialised (BPS) result is read from `<data>/maps/cache/`. A
  package that does not resolve (no base, a base that differs, a damaged
  patch) is left out with a `mods:` notice.
- **Keys.** A mod's stem is `mod-<first 16 hex digits of its MapId>`,
  never its base map's name, so it never stands in for the retail map and
  two mods of one map are two entries. Its manifest entry carries `name`
  (the package's), `map_id` (all 64 hex digits, as games report it),
  `base` (the map it is played as) and `sha256` (of the patched map). The
  art's cache key covers every installed mod's `MapId`, which hashes the
  base's SHA-256 and every layer's, so a new, changed or removed mod
  extracts again, and one that fails to resolve does not make every start
  extract again.
- **Content.** Everything is read from the patched map: the BSPs, the
  scenario's placements and netgame equipment (however many the mod has,
  wherever it moved them, whatever tags it names), machines, scripted
  spawns, the sky and weather, and the pictures (bitmap tags and their
  pixel data, the mod's own tags and retail-named tags it changed alike).
  Pictures are cached per level by tag ID while it is extracted and
  written under `map/<stem>/`, so no picture is shared by name with the
  base map's. The shared maps (`shared`, `single_player_shared`) are the
  disc's, as in the game.
- **In the web.** A game's view looks its art up by `map_id` first
  (`map/views.ts` `mapFilesFor`) and draws the mod's entry when there is
  one, else the base map's (when the package says its geometry is the
  base's) or nothing.
- **Shaders.** A solid shader whose base map cannot be found or decoded
  (a mod's own template among them) is drawn in its surface class's
  colour, and the level lists `map/<stem>/shaders` under `skipped`: how
  many and which templates.
