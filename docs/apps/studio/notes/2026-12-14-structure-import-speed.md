# Structure import speed

How long `starter_map::build_with` takes over a mesh of a whole level, by
stage, before and after the work that brought it to the 2 to 3 s target.
The design is in [structure-import.md](../structure-import.md).

## How to run it

```sh
H2_DISC=disc/halo2.iso H2_STRUCTURE_OUT=/some/folder \
  cargo xtask test -p starter-map -p content-kit -p collision-build -p structure-import \
  --disc -E 'test(a_disc_level_goes_out_and_comes_back)'
```

The test prints `level timing:` with the report's rows
(`content_kit::stage::timing`); `H2_STRUCTURE_LEVEL` names another level.
The figures here have every crate on the import path at `opt-level = 2`:
`collision-build` and `structure-import` are so in the dev profile, and
`content-kit`, `h1-assets`, `h1-convert`, `tags`, `tag-repo-build`,
`starter-map`, `mesh-edit`, `mopp` and `scenario-edit` were for these runs
by a local `.cargo/config.toml` override. Unoptimised, the bitmaps stage
alone takes 2 to 7 s.

The machine was busy with other builds (load average 15 to 50 on 10
cores), one thread, so the seconds are high and the split is what to read.
A quiet release Studio reports its own through `structure.import`'s
`timings`.

## Stages

Seconds, one import. "Before" is commit `0e4e51b24a` from profile samples
(`sample`, 1 ms); "after" is commit `cf990f420a` from the report's rows.

| Stage | The `empty` template's base, before | after | A larger multiplayer level, before | after |
|---|---|---|---|---|
| Collision surfaces in | 9,526 | | 10,401 | |
| Collision compile and rooms (`compile`, `place`) | 2.04 | 0.74 | 0.80 | 0.47 |
| Light (`light`) | 0.81 | 0.00 | 0.37 | 0.00 |
| Base tags' closure (`closure`) | 0.65 | 0.72 | 0.64 | 0.74 |
| Kept source written as GLB | 0.37 | 0 | 0.42 | 0 |
| Pack (`pack`) | | 0.37 | | 0.41 |
| Structure write (`structure`) | | 0.14 | | 0.12 |
| Collision prepare (`collision`) | | 0.10 | | 0.14 |
| Bitmaps, render, read, the rest | | 0.22 | | 0.39 |
| In no stage (the base map and shared caches read and parsed) | | 0.41 | | 0.43 |
| Total | 4.84 | 2.66 | 3.46 | 2.72 |

An export of the same levels takes 0.19 s.

## What changed

| Change | Where | Effect |
|---|---|---|
| A leaf's reference sets carried down the tree, where each leaf clipped its ancestors' fragments again | `collision_build::tree::build` | compile about a third of its time, output identical to the bit (tests compare with the old code) |
| Side tests from a fragment's box before its points | `geom::Bounds`, `tree::choose` | part of the same |
| The import lights flat; Studio's GPU bake follows | `Brushed::lighting`, `light::bake_lit`, `App::bake_imported` | the light stage gone |
| A `.glb` import keeps the file's bytes | `starter_map::Mesh::read` | no GLB written on import |
| PNG at the fastest setting | `picture::encode_png` | an export takes 0.19 s, where the PNG encoding alone took about 0.4 s |
| The nearest face by a grid | `build::Near` | not measured apart: a campaign level stopped after 224 s with it where it took 387 s, both unoptimised |

## Not done

| Cost | Seconds | Why it stands |
|---|---|---|
| Base tags' closure | 0.7 | `content_kit::stage::memo` keeps it across builds in one process; a test process builds once, so these runs pay it. Not measured in Studio |
| The base map and shared caches read | 0.4 | Read from the disc on every build |
| Pack | 0.4 | Not profiled |

A campaign level (33,597 collision surfaces in) compiles in about 5 s a
round and still fails on its room count (529 after four rounds of
automatic planes); see
[the rooms run](2026-12-14-structure-import-rooms-run.md).
