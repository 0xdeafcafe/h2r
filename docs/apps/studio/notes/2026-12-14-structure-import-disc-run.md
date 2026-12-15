# Structure import and export: the disc run

Measured 2026-12-14 on the development Mac. Base `fd14990760`. The design is
[../structure-import.md](../structure-import.md).

## How to run it

```sh
H2_DISC=disc/halo2.iso H2_STRUCTURE_OUT=/some/folder \
  cargo xtask test -p starter-map -p content-kit -p collision-build -p structure-import \
  --disc -E 'package(starter-map) & binary(disc)'
```

`crates/tools/starter-map/tests/disc.rs` holds both tests.
`H2_STRUCTURE_OUT` keeps the log and the GLB files; keep it outside the
repository, since one of the files is a level of the disc.

## A room made in code

A 30 m room with a 4 m cube: 174 triangles, two materials with a picture
and one with none. Template `empty`, multiplayer.

| Step | Result |
|---|---|
| `build_with` | 87 faces (every pair of triangles joined), 348 drawn vertices, 12 collision surfaces |
| Materials | 2 `picture` (64 by 64; 100 by 60 fitted to 128 by 64), 1 `dev` with its problem row |
| `write`, `load_mesh` | `structure.glb` and `structure.yaml` kept; 174 triangles read back |
| `level::export` | 174 triangles, 3 materials, 3 pictures |
| `restructure` with the exported scene | 3 `picture` materials, no shader matched, no problem |
| Placements before and after | 16 spawns, 17 flags, 2 items: equal |
| `level::export` again | 174 triangles, 3 materials |

## A level of the disc

The base map of the `empty` template, its first structure.

| Step | Result |
|---|---|
| `level::export` | 111 meshes, 18,379 triangles, 25 materials, each with a picture; no note |
| `glb::write` | 5.3 MB; read back with 18,379 triangles |
| `build_with` over the same base | 18,379 drawn triangles, 46,239 drawn vertices, 11,045 collision surfaces |
| Materials | 25 `shader`: every material found the shader it is named for |
| Overlaps on one plane | 8 faces under another, left out of collision; none cut |
| `level::export` of the new map | 18,379 triangles, 25 materials |

The two tests take 11 s and 25 s in a debug build.

## The files, read by another reader

The Khronos glTF validator (`gltf-validator` 2.0, from npm) reads all five
GLB files the run keeps with 0 errors and 0 warnings. The room as written
by `glb::write` has two infos (a texture coordinate set no material uses,
and the 100 by 60 picture).

## Not measured

Nothing here was opened in Studio, in Blender or in a game. The quick
lightmap of the imported level was not looked at.
