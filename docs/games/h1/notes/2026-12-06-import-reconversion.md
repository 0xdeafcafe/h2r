# Halo 1 import: where a map's time goes, and the conversion memo

Evidence for [asset-store.md](../asset-store.md), "Conversion memo".

## 2026-12-06: Blood Gulch and Beaver Creek, every key already stored

Commit: the `h2` in the main checkout's `target/release` (built 04:36 from
master before `140f1a05c5`; no stage timings in its output).
Store: a clone of an imported store (`cp -cR` of a 30-source store,
56,820 index lines). The machine was building in other worktrees, so
times move by about 30 % between runs.

```sh
h2 import halo1 disc/halo1.iso --data <clone> --disc disc/halo2.iso --force \
   --only bloodgulch --only beavercreek [--no-cards]
```

| Run | Wall | Keys |
|---|---|---|
| both maps, with cards | 17.6 s (cards 4.0 s + 3.7 s) | bloodgulch new 0 reused 4,764; beavercreek new 0 reused 4,368 variant 332 (the binary is newer than the clone's import) |
| both maps, `--no-cards` | 9.7 s | bloodgulch reused 4,764; beavercreek reused 4,700 |
| bloodgulch alone | 3.2 s | reused 4,764 |
| beavercreek alone | 2.8 s | reused 4,700 |

Every key of the second and later runs is `reused`: each one was converted
and then thrown away, because its inputs hash (or, for an asset, the
converted bytes) matched a stored copy.

### Main-thread time by stage

`/usr/bin/sample` at 1 ms over each run (`--no-cards`), inclusive samples of
the outermost frame per row:

| Stage | Blood Gulch | Beaver Creek | Both, one run |
|---|---|---|---|
| total (main thread) | 2.12 s | 1.90 s | 6.98 s |
| open the map (`H1Map::from_bytes`) | 0.04 | 0.06 | 0.19 |
| **assets** (`h1_convert::store::to_store`) | 0.29 | 0.30 | 0.66 |
| of which shaders | 0.25 | 0.26 | 0.58 |
| of which bitmaps, sounds, models, graphs | 0.04 | 0.03 | 0.07 |
| **objects** (`h1_objects::to_store`) | 0.81 | 0.75 | 2.03 |
| of which `Converter::object` | 0.64 | 0.54 | 1.69 |
| of which inputs hashes (`inputs_for`, nearly all `refs::scan`) | 0.35 | 0.31 | 0.79 |
| objects: globals sheets | 0.04 | 0.04 | 0.13 |
| **level**: `prepare_mp` | 0.24 | 0.14 | 0.57 |
| level: `level_set` | 0.26 | 0.22 | 0.75 |
| level: `Store::add_level` (closure through the repo) | 0.20 | 0.17 | 1.54 |
| `Store::commit`, every call (index text built twice per call) | 0.25 | 0.24 | 1.49 |

Read:

- What a memo can skip is the assets and objects rows: about 1.1 s of a
  map's 2 s here, half of it the object converter and a third the inputs
  hashes, which scanned every tag of an object's closure again for each
  object (`refs::scan`'s null-reference check walks the whole tag list).
- The asset stage is the shaders. Bitmaps, sounds and models together are
  under 0.1 s a map: they store what they read with little work.
- The level stage and `Store::commit` are per level and are not
  reconversion. `commit` formats the 56,820-line index twice per call
  (`index_text`, `compute_revision`) and is called several times per map;
  `add_level` reads every tag of the closure back from the repository. Both
  are left as they are here.

Per-stage key counts are not in this binary's output. The import prints them
per map since the memo landed (the second line, "assets ... objects ...
level ..."; [asset-store.md](../asset-store.md), "Import CLI").

### To reproduce the after side

The lane that wrote the memo had no build. With an `h2` from the memo
commit, on a fresh clone of the same store:

```sh
cp -cR <store data> <clone>
h2 import halo1 disc/halo1.iso --data <clone> --disc disc/halo2.iso --force \
   --only bloodgulch --only beavercreek --no-cards                 # time, memo hits
h2 import halo1 ... --force --only bloodgulch --only beavercreek \
   --no-cards --verify-memo                                         # 0 mismatched
```

`--force` empties the memo first, so the first map converts everything and
the second puts what it shares with the first from the memo. Add the
numbers below as a dated entry.
