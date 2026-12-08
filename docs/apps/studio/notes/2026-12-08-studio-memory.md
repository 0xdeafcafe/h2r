# Studio memory: where a headless Studio on Coagulation goes

Measured 2026-12-08 on the development Mac (M1 Max, 64 GiB). Base
`08c7b6e158`. The game Studio starts at rest is covered in
[../../app/notes/play-memory-cpu.md](../../app/notes/play-memory-cpu.md).

## Totals

| Process | Footprint | Peak |
|---|---:|---:|
| `h2-editor --serve --pick coagulation`, 30 min | 1,283 MiB | 2.3 GiB |
| another `--serve` on Coagulation | 1,722 MiB | |
| the game it starts at rest (`h2 play --editor`) | 2,511 MiB | 3.5 GiB |

After the graph index, on-demand render loads and bake release
(base `704a479a42`): Studio 293 MiB, its game 2,168 MiB.

Opening a map costs Studio plus the game that Studio starts in the
background, about 4 GiB together. Both load the same map separately.

## Owners (`MallocStackLogging=lite`, `malloc_history -allBySize`)

1,047 MiB of live malloc in 4.8 M allocations, 2 min after open:

| Owner | MiB | Allocations |
|---|---:|---:|
| `studio::app::graph`: `load_or_build`, `Index::derive`, `Index::read` | ~600 | ~4.9 M |
| `level_packs::lightmap_bundle::Bundle::read` | 104 | 3,300 |
| decoded textures (`gfx::texture::decode_texture`, `stage_image`) | 130 | 1,600 |
| `level_packs::live_bounce::LiveBounce::read` (`retake_bake`) | 90 | 140 |
| `native_render::load::expand_levels` (lightmap) | 28 | 210 |
| `native_render::program::stereo_fragment` (WGSL text) | 19 | 220 |

- The graph index holds every tag path as its own `String` in
  `files`, `used_by`, `held_by`, `reach`, `assets` and each map's
  `tags` (`crates/apps/studio/src/app/graph.rs`, `Index`). The same
  path is cloned once per map and per edge: 2.2 M allocations in
  `derive` alone. It is built at startup (`App::start_index`) whether
  or not the Library or graph methods are used.
- The lightmap bundle (105 MiB) and the live bounce (90 MiB, its
  surfels and pages) stay on the CPU after upload in `NativeLoad::bake`
  (`crates/tools/scenario-edit/src/native_view.rs`), for the next
  `upload` and the state compare in `take_bake`. The game holds 12 MiB
  of live bounce at the same point.
- The recorder tags these as `unscoped` (460-740 MiB): the index
  thread has no `mem_watch::scope`.

## Reproduce

```sh
MallocStackLogging=lite H2_BIN=<h2> h2-editor --serve --socket <sock> --pick coagulation
malloc_history <pid> -allBySize > ed.txt     # after load; aggregate by owning frame
H2_MEM_SAMPLE=256K h2-editor --serve ...      # then: h2-editor call --socket <sock> host.memory.heap '{"top":128}'
```
