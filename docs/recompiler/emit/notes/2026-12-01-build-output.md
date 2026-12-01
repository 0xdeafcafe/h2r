# What a clang build writes, and what it keeps

Evidence for [build-cache.md](../build-cache.md). Read-only measurements of
existing build output; no build was run for them.

## 2026-12-01

Commit `3371e10ef2`. The coordinator's image dir
`/Volumes/Builds/h2recomp/image` (clang tier, `H2_OPT=2`, tiers on: 62 hot
sources at `-O2 -gline-tables-only`, the rest `-O1`; arm64) and the shared
object cache `~/Library/Caches/h2recomp/obj` (a link to
`/Volumes/Builds/h2recomp/obj`). Sizes from `du`, `size -m` and file sizes;
the scripts are below.

### One image dir

| Path | Size | Files | What it is | Read by |
|---|---:|---:|---|---|
| `src/` shards | 415.7 MB | 877 | generated C: median 487 KB, p10 187 KB, p90 714 KB, max 1.50 MB | clang, the next emit (unchanged files are not rewritten), `perf::symbolize` |
| `src/h2gen_registry.c` | 5.3 MB | 1 | entry, resume and index tables | clang |
| `pin/arm64/` | 487 MB | 879 | hard links to the cache's objects (no extra blocks on one volume) | the link |
| `libh2gen-arm64.a` | 465 MB | 1 | a static library of the same objects | nothing |
| `libh2game.dylib` | 278.5 MB | 1 | the module | the game |
| `obj/` | 489 MB | 2840 | fast-tier objects, about three versions per shard, from fast builds run without `H2_OBJ_CACHE` | the fast tier |
| `fast/` | 150 MB | 13 | the fast tier's module | the game |

Inside the objects: `__TEXT` 284.4 MB, `__DWARF` 161.7 MB (line tables;
33% of the object bytes), `__LD` 1.0 MB. The dylib is `__text` 275.2 MB,
`__const` 9.2 MB and `__LINKEDIT` 7.1 MB; its DWARF stays in the objects
(the debug map names the pins).

Why 4.6 MB of XBE becomes about 280 MB of module: the C holds 928,754
instruction markers, one per lifted guest instruction. Each instruction is
447 bytes of C and 296 bytes of arm64 code, about 74 host instructions:
in-place lazy flags, `H2_LD`/`H2_ST` with their fast-memory checks, access
accounting and the block clock, all inline. Shrinking that changes the
generated code, so it is outside this note.

Every arm64 shard includes `arm_neon.h` (3.19 MB, through
`h2sse_native.h`) and about 190 KB of the project's headers. 572 of 877
shards use SSE and 520 use native x87. The front end is 11% of clang's
time ([build-perf.md](build-perf.md)); a precompiled header was estimated
at under 5% in [2026-11-29-perf-drive.md](2026-11-29-perf-drive.md) and is
not proposed.

### After a one-function change

From the code (`emit::write_module_with_hot`, `compile::build_tiered`,
`compile::host_dylib`): the emit rewrites the changed shard (about
0.5 MB), `manifest.tsv` (27 KB), and `h2gen_registry.c` (5.3 MB) only
when entries or resumes move. Clang compiles that shard, plus the
registry (a 10 MB object) when it changed. Then, before this change,
libtool read every pin and wrote the whole 465 MB archive again, and
`ar t` listed it before and after; the link writes the 278.5 MB dylib.
Without the archive an incremental build writes about 280 MB instead of
about 745 MB.

### The shared object cache

7.53 GB in 14,497 files, with no cap set: no `h2 build` path pruned it
(only `h2 emit` and the fast tier, and only with `H2_OBJ_CACHE_MAX`).

| Kind | Objects | Size |
|---|---:|---:|
| `arm64` (clang) | 8,036 | 5,224 MB |
| `x86_64-linux` (hosts) | 2,767 | 1,645 MB |
| `clif-aarch64` (fast tier) | 3,665 | 656 MB |
| `.tmp` left by killed compiles | 29 | 0 |

Versions kept per shard and kind: 4 for 1,341 of them, 9 for 529, 1 for
485. By modification time (refreshed on every reuse) 0.96 GB was used in
the last day, 1.78 GB in three, 4.02 GB in seven. A 4 GiB cap keeps
everything used in the last 8.7 days.

Header and generator churn: in the seven days to this commit, 5 commits
changed the generated-code headers (each recompiles every shard) and 15
changed emit, lift, ir or opt.

### Reproduce

```sh
cd /Volumes/Builds/h2recomp/image
du -sh src pin obj fast; ls -la libh2gen-arm64.a libh2game.dylib
size -m libh2game.dylib
for f in pin/arm64/*.o; do size -m "$f"; done | awk -F'[(,:]' '/Section/{s[$2]+=$NF} END{for(k in s) print k, s[k]}'
grep -o '/\* 0x[0-9a-f]\{7,8\} \*/' src/shard_*.c | wc -l
ls /Volumes/Builds/h2recomp/obj | awk -F. '{n[$2]++} END{for(k in n) print n[k], k}'
git log --since='7 days ago' --oneline -- crates/recompiler/emit/c crates/recompiler/simd/c crates/recompiler/x87/include crates/runtime/runtime/include/h2abi.h | wc -l
```
