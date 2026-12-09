# Play process memory and CPU: measurements

Evidence for [../app.md](../app.md) ("Hidden window") and
[../app-overlays.md](../app-overlays.md) ("Watermark"). Newest first.

## 2026-12-09: the shader data and the stage images: a same-day A/B

Before: `f1e664e8db`. Master: `5ef6a0c534`, the shader cache keeping
sources and stage images uploaded at the load. Two release builds of the
same disc, Studio's at-rest game on Coagulation,
`H2_LIGHTING_BACKGROUND_REBUILD=off` and `H2_MEM_SAMPLE=1M`, measured back
to back (load average 2 to 25), `footprint` read 1 to 3 minutes after the
load.

| | Before (3 runs) | Master (2 runs) |
|---|---:|---:|
| Process footprint (MB) | 2,280-2,439 | 2,169-2,300 |
| Tagged Rust heap (MiB) | 903 | 695-697 |
| Malloc Small dirty (MB) | 891-979 | 737-757 |
| Graphics: the device's own and the driver's (MB) | 937-948 | 979-990 |
| `render.shader_module.*` (MiB), live modules | 133, 283 | 65, 15 |
| `native.decoded_image_bytes` (MiB) | 129 | 0.4 |
| Studio footprint (MB) | 430-443 | 439-441 |

- The shader cache keeps 15 modules live where it kept 283; the 65 MiB
  that stays belongs to the pipelines still to be built from them.
- Warming every light and decorator stage image moves 40 to 190 MB onto
  the GPU (57 more textures) for the 129 MiB of decoded pixels it takes
  off the CPU.
- Studio does not change: neither fix touches it.
- With the background rebuild on (`lighting.background_rebuild`, its
  default until `9df2044d99`) the same at-rest game read 2,800-6,400 MB,
  peak 6,525, while it re-baked 38 disc maps after a `BAKE_VERSION` change.
- Until `9df2044d99` that setting gated the launch rebuild only. With it
  off, a boot to the main menu still started Dynamic lighting's own bake of
  the map on screen (`rebake: baking mainmenu BSP [0] beside the game`,
  from `game-render/src/dynamic_prep.rs`; that one failed on `first lightmap
  group belongs to another BSP checksum`), and its only holds were
  `--editor-live-only`, `lighting.live_only` and Studio's Environment tool.
  From `9df2044d99` the setting is off by default and stops both bakes;
  Studio's toggle pins it for each game it starts (`0024ac56b9`).

A third change was measured with these two and taken back out the same
day: rewritten maps served from a mapped file under
`<data>/metadata/rewritten`. With it the game read 1,853-1,904 MB (heap
522 MiB, base `1a983dfa4b`), but every game wrote the files, and 30 maps
came to 4.0 GB for about 300 MB: not adopted (`5ef6a0c534`).

Readings taken while other sessions' games and builds held the machine at
a load average of 50 to 100 scattered by 350 MB between runs of one
build. One game was killed by another booting on the same data folder.
Compare builds back to back, and repeat each.

Reproduce: `H2_BIN=<h2> H2_LIGHTING_BACKGROUND_REBUILD=off H2_MEM_SAMPLE=1M
h2-editor --serve --socket <sock> --pick coagulation`, then after a
minute `footprint <studio pid>`, `footprint <game pid>` (its child) and
`h2 agent host.memory.heap '{"top":40}'` on the game's agent socket.
Studio holds its game at tick 0, so wait on the phase alone.

## 2026-12-09: stage images decoded and uploaded at the load

Base `b37126ce80` (`lane-mem-light`). A release `h2 play` of the disc,
Coagulation queued from the menu through the agent (`game.load`), two
idle minutes at the slayer spawn, read with `h2 agent host.memory`:

| | Before (12-08 rows above) | This run |
|---|---:|---:|
| `native.decoded_image_bytes` | 130 MiB (Lockout, settled) to 440 MiB (campaign, growing) | 0.43 MiB |

- The world light set and every decorator bitmap decode and upload
  during the map load (`native_lights_glue`'s walk warms each
  `StageImage`, `native_decorators_glue::load` uploads its looks'
  stages); the model set stays lazy, and no bind of it fired in the
  window (no fallback line; `native.light_stage_texture_bytes` 0: no
  per-light pass drew from the idle spawn). Footprint numbers of this
  run are not comparable to the 12-08 rows (a fresh boot, no settle, no
  `H2_MEM_SAMPLE`).
- A debug build cannot reach a level in this window: the live-in check
  panics at level boot (`H2_GUEST_LIVE_IN` unset), and with
  `H2_GUEST_LIVE_IN=warn` the warn flood and slot re-copies push the
  load past `map_load`'s 180 s limit. Release builds check nothing.

## 2026-12-01: where a windowed game's memory and CPU go

Base `3371e10ef2`. Nothing here was run for this entry: it reads the
evidence the machine already held, on the development Mac (Apple
Silicon, shared and loaded). Absolute numbers are contended; re-measure
on the lab laptop before acting on a frame time.

## 2026-12-08: Studio's at-rest game on Coagulation

Base `08c7b6e158`. Studio's background game (`h2 play --editor
--level coagulation`), 30 min old, and a fresh one started under
`MallocStackLogging=lite` and `H2_MEM_SAMPLE=256K`. Studio's own side:
[../../studio/notes/2026-12-08-studio-memory.md](../../studio/notes/2026-12-08-studio-memory.md).

| | MiB |
|---|---:|
| Footprint (peak 3.5 GiB) | 2,511 |
| Rust heap, all tags | 1,343 |
| `unscoped` | 455-506 |
| `assets.map_rewrite` (+ 171 MiB rewritten map caches) | 207 |
| `native.world.load` | 177 |
| `native.objects.load` | 148 |
| `render.shader_module.0`-`7` | 133 |
| `native.light_models.load` | 63 |
| Metal (`metal.current_allocated_bytes`) | 965 |

| Owner (malloc stacks) | MiB |
|---|---:|
| `vfs::Vfs::format_cache_device` (rewritten map image) | 124 |
| `PackageRewrite::load` overlay, `kits::Cards::register_large` | 108 |
| `level_packs::lightmap_bundle::Bundle::read` | 98 |
| decoded textures, CPU copies | 83-130 |
| naga IR (WGSL parse, validation, constant evaluation) | ~150 |
| XBE guest mapping (`load_xbe_with`, profile registry) | 72 + 216 |
| `LitObjects::add_model`, `lit_model` | 67 |

- Leak: `+[GCController controllers]` from
  `input::backend::game_controller` (`AppleSource::refresh`) ran with no
  autorelease pool, so each poll kept an NSArray: 1.18 M live after
  30 min, growing about 380 a second. Fixed with a pool around the
  refresh.
- naga IR stays live while a `wgpu::ShaderModule` does (wgpu's Metal
  backend keeps the module to write MSL per pipeline); 282 modules were
  live.
- Footprint was flat between 2.4 and 2.6 GiB over 30 min apart from the
  leak: the size is load-time copies, not growth.
- `gfx.churn_bind_groups` was 297,771 (`native world program textures`
  all but 1,000) against 6,669 live, and flat once settled: the groups
  are made and dropped during the load. Peak footprint 3.5 GiB.

Lighting's live CPU heap after its GPU upload, 356 MiB:

| Owner | MiB | Allocations |
|---|---:|---:|
| light stage images, `native_lights_glue::models::load` (`ModelsOut::images`, kept in an `Arc` for later binds) | 98 | 3,204 |
| light stage images, `native_lights_glue::load` | 42 | 795 |
| lightmap bundle texels (`lightmap_bundle::unpack_texels`, `read_halo2`, `read_shade`) | 105 | 3,345 |
| `light_models::DeviceBuffer::get` (wgpu buffer handles) | 22 | 40,208 |
| `sun_casters::Cutout` (`caster_cutouts`) | 20 | 464 |
| `level_world::install_light` | 13 | 31,681 |
| `LiveBounce::poll_readback` | 12 | 1 |

- The bundle stays whole for the object lighting query
  (`engine::sim_lightmap::bundle::install`, `relight::ObjectLight`).
  Under Lighting Dynamic that query (`ObjectLight::at_dynamic`) reads
  only page sizes, the first sun and the transfer, no texel; otherwise
  it samples mip 0.

Lighting's GPU share, read from the code (not measured; no per-owner GPU
census exists): about 430 MiB of the 965 MiB under Dynamic, range
330-560.

| Owner | MiB | Source |
|---|---:|---|
| local light shadow array (`LocalShadowMaps`, 1024² Depth32F a layer, power-of-two layers, `BYTE_BUDGET` 2 GiB) | 128-256 | estimate (face count unknown) |
| baked lightmap pages, all six layers, both arms (`bundle_world::upload_page`) | ~90 | estimate (texel count unknown) |
| sun cascades, 2048² × 3 Depth32F (`SunShared::new`), made in every Lighting mode | 48 | constants |
| live bounce pages, sun map, roof map, attached cubes | ~56 | constants and estimate |
| clouds (paint cube, noise volumes, history) | ~30 | constants and estimate |
| froxel grid, atmosphere LUTs, cloud shadow, other | ~17 | constants |

- Under Dynamic the second arm reads only the live ambient, so the baked
  red, green, blue, sun and shade layers (18 of 22 bytes a texel) are
  unread while resident.

After the fixes (base `704a479a42`, same map, Studio's at-rest game,
3 min after load):

| | Before | After |
|---|---:|---:|
| Game footprint (MB) | 2,511 | 2,168 |
| Game peak (MB) | 3,500 | 2,532 |
| Malloc Small dirty (MB) | 954 | 776 |
| Studio footprint (MB) | 1,283 | 293 |
| `gfx.churn_bind_groups` | 297,771 | 3,344 |

| Largest remaining heap owners | MiB |
|---|---:|
| `assets.map_rewrite` (rewrite image 81 in one block, overlay 80, `Cards::register_large` 33) | 194 |
| `game_core::new_maps::install` (baked packages, whole) | 64 |
| `render.shader_module.*` (naga IR) | ~125 |
| light and world stage images, `decode_texture` | ~85 |
| `ObjectLight::new` | 18 |

- `mem_watch::relieve` (`malloc_zone_pressure_relief`, every 10 s from
  the monitor) hands freed malloc pages back; without it the freed
  load-time heap stays dirty.
- Metal: 742 MB unmapped graphics plus 242 MB IOAccelerator, not yet
  split by owner.

### Memory

Source: the memory flight recorder of a windowed `h2 play` (pid 13299,
244 rows, 40 min: Lockout, then the main menu) under
`<data>/logs/mem/reports/`, and the watchdog report of pid 87631
(`mem-87631-*-2.json`, `footprint` output). Tags are live Rust heap
bytes per `mem_watch::scope`; categories overlap, so never add tags and
GPU bytes together.

| Lockout, settled (row 30) | MiB |
|---|---:|
| Process footprint | 2,569-2,662 |
| Rust heap, all tags | 1,657-1,777 |
| `native.objects.load` | 706 |
| `unscoped` | 420-538 |
| `native.light_models.load` | 322 |
| `assets.map_rewrite` | 81 |
| `assets.bitmap` | 53 |
| `native.lights.load`, `world.load`, `layers.load`, other | about 75 |
| Metal allocated (`metal.current_allocated_bytes`) | 800 |

| Lockout census (row 30) | Count |
|---|---:|
| `native.object_programs` | 32,169 |
| `wgpu.bind_group_count` | 20,965 |
| `wgpu.buffer_count` | 20,471 |
| `native.light_model_entries` | 121 (2.7 MiB each) |
| `native.decoded_image_bytes` | 130 MiB (CPU copies, all scopes) |
| `native.object_geometry_buffer_bytes` | 65 MiB |

| Main menu, same process after the match | MiB |
|---|---:|
| Footprint | 2,114-2,703 |
| Rust heap | 876-900 (`unscoped` 448-472, `objects.load` 153) |
| Metal | 496-508 |

- At boot, before any map: Rust heap 225 MiB tagged, footprint 94 MiB
  (mostly untouched allocations).
- A headless `h2 sim run` (pid 48585, Ascension, fast tier): footprint
  177 MiB (72 untagged, 52 Malloc Small, 45 Malloc Large) plus 675 MiB
  clean mapped disc. The sim side is small; the windowed game's
  2 GiB is the native renderer's loads and Metal.
- pid 87631 (`h2 play`, campaign, 4.3 GiB, growing 1 GiB/min at 3.5 min):
  Malloc Small 2,741 MiB dirty with 1,897 MiB reclaimable, 811 MiB
  graphics, 658 MiB Malloc Large; `native.object_programs` 16,732 and
  `native.decoded_image_bytes` 440 MiB.
- The largest owner, `native.objects.load`, is 22 KiB of live heap per
  object program on Lockout; the loader builds one program per model,
  material and pass for every object definition in the tag index, each
  with its own texture bind group. Which allocations make up the 22 KiB
  needs `H2_MEM_SAMPLE` stacks (below).

### CPU

Source: two `sample <pid> 3` reports of windowed games in the session's
keep folder (`sample-cairo9.txt`, pid 76983, 01b_spacestation, window
hidden; `sample-outskirts.txt`, pid 26309, 03a, window visible), split
per thread by self time with waits removed.

| Thread | Cairo, hidden | Outskirts, shown |
|---|---:|---:|
| `guest` | 97% | 92% |
| main (winit) | 71% | 8% |
| `render` | 6% | 3% |
| `dsound-output`, CoreAudio IO, others | under 5% each | under 7% each |

- Hidden window: 601 of 3,009 main-thread samples in `request_redraw`
  from `about_to_wait` (the debug menu, watermark and display-grid asks,
  238 + 191 + 172) and 858 in the event-loop waker timer, with only 208
  in `Shell::redraw`, which returned at once on wgpu's `Occluded`. Fixed
  by `RedrawGate` (`shell.rs`).
- Outskirts' game thread: 2,421 of 3,036 samples under `sim_bridge`,
  1,111 in `ObjectTable::import` from `sim_ai_entries::run_entry` and 575
  in `resync_in_place` from callouts. Both builds predate `ca85d61f0d`
  and `a93a8d2685` (2026-11-30), which keep the table between entries and
  read only written slots; not re-measured since.
- The play window's overlay read `gfx 0` and `draws 0` under the native
  renderer: those were D3D-era phases and counters nothing records now.
  Fixed: the panel shows `game` and `shown` (`ShownSpread`).

### Reproduce

```sh
h2 mem postmortem --pid <pid>        # or read the recorder rows: tags, probes, gpu
sample <pid> 3 -file /tmp/s.txt      # per thread; idle = __psynch_cvwait, semaphore waits, mach_msg receive
H2_MEM_SAMPLE=1M h2 play disc/halo2.iso --tier fast --level lockout
h2 agent host.memory.heap '{"top":40}'   # stacks inside native.objects.load, native.light_models.load, unscoped
```
