# The main menu's scene in the browser

Status: Partly built, not yet run in a browser. After Play and the boot load, the site draws the main menu scenario's structure BSPs with their lightmap pages and base maps from the visitor's disc, on WebGPU, the camera on a slow orbit. It leaves out the shader templates' programs, base map scales, detail maps, the sky, objects and the menu itself.
Code: `crates/apps/play-web/src/scene.rs` (`load`), `src/render.rs` (`Renderer`), `src/camera.rs` (`Orbit`), `src/web.rs` (`start`, `Viewer::frame`); `web/src/halo2/MenuScene.tsx`, `web/src/halo2/menuSceneWorker.ts`, `web/src/halo2/sceneFiles.ts`; `scripts/play-web.sh`. Tests: `crates/apps/play-web/src/scene/tests.rs`, `src/render/tests.rs`, `src/camera.rs` (`mod tests`), `web/test/halo2/sceneFiles.test.ts`.
Switch: none.

The first frame of Halo 2 the site draws itself: the level geometry the
main menu stands in, read from the visitor's own `mainmenu.map` (and
`shared.map` for raw pointers into it) by the format and asset crates, and
drawn by our own renderer on wgpu's WebGPU backend in a worker. No guest
code runs and nothing from the disc leaves the browser.

| Piece | Where | What it does |
|---|---|---|
| The scene | `play-web/src/scene.rs` | every BSP of the scenario as one vertex and index list, draws grouped by base map, lightmap page and blend, textures decoded to RGBA8 |
| The renderer | `play-web/src/render.rs` | one pipeline for opaque parts, one blended; the same code draws to the canvas and to a texture in the host tests |
| The camera | `play-web/src/camera.rs` | an orbit inside the scene's box, 120 s a turn, looking at its centre |
| The module | `play-web/src/web.rs` | wasm-bindgen exports: `start(canvas, spec)` and `Viewer::frame(time, width, height)` |
| The worker | `web/src/halo2/menuSceneWorker.ts` | holds the Files, answers the module's reads with `FileReaderSync`, calls `frame` each animation frame |
| The screen | `web/src/halo2/MenuScene.tsx` | the full-screen canvas over Home, status and errors, Esc or Back to return |

## How it works

```mermaid
sequenceDiagram
    participant H as Home.tsx
    participant S as MenuScene.tsx
    participant W as menuSceneWorker.ts
    participant M as play-web.wasm
    H->>H: Loading.tsx finishes (onDone)
    H->>S: mount over the page
    S->>W: start: OffscreenCanvas, Files, spec
    W->>M: start(canvas, spec)
    M->>M: WebGPU adapter and device (async)
    M->>W: h2scene.readAt(handle, offset, len)
    W-->>M: bytes (FileReaderSync)
    M-->>W: Viewer
    W-->>S: ready, stats
    loop each animation frame
        W->>M: viewer.frame(t, width, height)
    end
```

1. `Home.tsx` mounts `MenuScene` when the boot load's `onDone` fires, and
   pauses its menu under it. Without `navigator.gpu` the screen says so and
   starts nothing.
2. `sceneSources` (`sceneFiles.ts`) takes the boot load's main menu and
   shared maps (`bootSources`) and the Files the disc worker holds them in
   (`Opened.file`), and numbers each distinct file from 1: a disc image is
   one file with every map `inside` it.
3. The canvas goes to the worker as an OffscreenCanvas. The worker imports
   `scene/play-web.js` at run time and calls `start`.
4. `start` makes the instance, adapter and device asynchronously
   (`new_instance_with_webgpu_detection`, WebGL2-sized limits with the
   adapter's texture sizes), configures a plain (not sRGB) canvas format,
   then runs `scene::load` over `PageFile`s read through `h2scene.readAt`,
   and uploads the result.
5. `scene::load` opens the map with `map::Map::from_region`, makes the map
   its own `Local` and `MainMenu` resource file and the shared maps theirs
   (`assets::ResourceFiles::set_reader`), and reads each BSP of the
   scenario with `h2_web::boot`'s readers:
   - each material's shader (`bsp_shaders`, `shader_bitmaps`) gives its
     base map, the first bitmap whose name reads as one (`is_base_map_name`,
     as `native-render/src/load.rs` picks it);
   - the lightmap's first group, when its checksum matches the BSP's, gives
     each cluster's and instance's page and palette; a P8 page goes through
     its palette;
   - clusters are drawn where they are; instanced geometry is placed by
     its rows and position, with its own lightmap coordinates from its run
     of a lightmap bucket.
6. Each frame the worker calls `Viewer::frame` with its clock and the
   canvas's device pixels; the module resizes the surface when they change,
   draws and presents. Nothing in the module starts a thread, blocks or
   reads the environment.

The shading is the lightmap layer's in gamma space, as the Xbox's D3D draws
without sRGB: base map times lightmap page, doubled. A material with no
base map is white; an unlit surface samples a half-grey page, so it shows
its base map as it is. Transparent parts (part kind 4) draw after the
opaque ones, blended by the base map's alpha, without writing depth. Both
faces are drawn, since the orbit can see a surface from behind.

## Interfaces

| Export (`play-web.js`) | Does |
|---|---|
| `default()` | wasm-bindgen's init: fetches `play-web_bg.wasm` beside the script |
| `start(canvas: OffscreenCanvas, spec: string)` | resolves to a `Viewer`, or rejects with the reason (no adapter, a map that does not open, nothing to draw) |
| `Viewer.frame(timeMs, width, height)` | draws one frame |
| `Viewer.stats()` | `scene::Stats` as JSON: scenario, BSPs, sections, instances, vertices, triangles, draws, base maps, lightmap pages, texture bytes, problems |

`spec` is `{"mainmenu", "shared", "single_player_shared"}`, each
`{handle, inside}` as `h2_web::boot::Place` reads it, the shared maps
`null` when absent. The module imports `h2scene.readAt(handle, offset, len)
-> Uint8Array` and `h2scene.size(handle) -> number` from the worker's
global scope.

| Message | From, to | Carries |
|---|---|---|
| `start` | page, worker | the OffscreenCanvas (transferred), the Files, the spec, the module's URL, the first size |
| `size` | page, worker | the canvas's device pixels, from a `ResizeObserver` (the ratio capped at 2) |
| `ready` | worker, page | the stats |
| `error` | worker, page | the message the screen shows |

## Rules and limits

- Only the main menu map is needed. A shared map that is not on the disc
  is left out; a raw pointer into it fails as a missing resource, counted
  in the stats' problems, and the draw goes on without it.
- The load fails when the map does not open, its scenario names no BSP, or
  nothing decodes; every other failure is a counted problem.
- Textures over 2048 texels a side drop their top levels (`MAX_TEXTURE`),
  and the device's own limit drops more. Only a bitmap's first image,
  first face and first slice is drawn.
- The scene is read again from the disc: the boot load (h2-web) counts what
  it reads and keeps nothing, and the two modules share no memory.
- The module has `h2-web` linked without its `module` feature, so its
  plain `h2w_*` result and allocator exports are in `play-web.wasm` too;
  nothing calls them.
- Not drawn yet: the shader templates' own passes, base map scales and
  detail maps, per-vertex and baked vertex colours, the sky, the
  scenario's objects and the menu's camera points.

## Building it

| Step | Command |
|---|---|
| The module | `scripts/play-web.sh` (needs the `wasm32-unknown-unknown` target and `wasm-bindgen-cli` 0.2.130); writes `web/public/halo2/scene/play-web.js` and `play-web_bg.wasm` |
| Host tests | `cargo xtask test -p play-web` |
| CI | `.github/workflows/ci.yml` job `wasm32` checks `play-web`; `.github/workflows/pages.yml` step "Build the main menu scene for the browser" builds it, with `continue-on-error` until it has passed once |

Without the module the scene screen says the module isn't in this build of
the site, and Esc returns to the menu.

## Not verified

- `play-web` has not been built for `wasm32-unknown-unknown` here: the
  wasm-bindgen imports, `wgpu::SurfaceTarget::OffscreenCanvas` and the web
  limits are read from the sources, not compiled.
- WebGPU in a dedicated worker on an OffscreenCanvas: expected in Chrome
  and Edge; Safari and Firefox untested. `requestAnimationFrame` in a
  worker falls back to a timer where it is missing, and either parks while
  the page is hidden (`frameClock`, `web/src/halo2/workerFrames.ts`).
- No retail main menu has been drawn: what the orbit shows of it, its
  load time, its texture memory, and whether its base maps and pages
  decode, are unknown. The host tests draw the invented textured floor of
  `scenario-edit`'s fixture.

## Related

- [web-play.md](../h2-web/web-play.md): the site, the boot load and the plan for playing in the browser.
- [wasm32-port.md](../../runtime/web-runtime/wasm32-port.md): which crates build for wasm32.
- [native-world.md](../../rewrites/native-render/world/native-world.md): the native renderer's world, whose loads this follows.
