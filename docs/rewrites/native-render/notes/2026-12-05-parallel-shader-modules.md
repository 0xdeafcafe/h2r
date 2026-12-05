# Object load: shader modules in parallel, 2026-12-05

Evidence for [native-objects.md](../objects/native-objects.md), "Shared
program resources". Nothing here states what the code does today; the
design page does.

## Before: one thread parses every source

Delta Halo (`05a_deltaapproach`) on a busy machine stopped with
`map load: objects still loading after 180 s`
(`crates/rewrites/render-bridge/src/map_load.rs`, `LIMIT`); on a quiet one
it fitted, only just.

- A 3 s stack sample of the wait: all 308 samples on the `native-objects
  load` thread in `load_objects` → `preload_model` →
  `LitObjects::add_model` → `LitObjects::program` → `Shared::shader` →
  `shader_cache::module` → `create_shader_module` → naga's WGSL parse and
  lower.
- Inside naga's lower, more than half the samples were in
  `mem_watch::heap::TaggedAllocator::alloc` (the system `malloc` it wraps
  plus two relaxed atomics on the thread's tag).
- After the load: `native_shader_module_parsed` 357,
  `native_shader_module_reused` 1806.
- At about 0.4 s a parse, 357 parses are about 140 s of the load, on one
  core.

What was ruled out:

| Idea | Why not |
|---|---|
| Raise `LIMIT` | hides the stall; the game still waits |
| One module with overrides for many programs | the sources are translated microcode, each program's own code, not one shader differing in constants |
| An untagged heap scope for naga | the tag's cost is two uncontended atomics and a trailer word; the time is in `malloc` itself, which an untagged scope still calls |

Not checked: whether the sampled build had naga optimised. `Cargo.toml`
sets no `[profile.dev.package.naga]` opt-level, so a `--profile dev` build
parses unoptimised, many times slower than `play` or `release`. If the
sample came from a dev build, `opt-level = 3` for `naga` (as for the codec
crates there) is the next step.

## After: the load reads ahead and workers parse

Commit `feb5908182`.
The load reads the next 32 definitions' models ahead of their upload and
queues their distinct sources on `cores - 2` workers (at most 8,
`H2_SHADER_THREADS`). Each worker allocates under its own heap tag, so the
workers do not contend on one tag's counters.

Expected, not yet measured: the parse time divides by the worker count
while cores are free (8 workers: about 140 s to under 20 s), leaving the
loader's own reading and uploading as the long pole. The counters read
the same as before (357 parsed, 1806 reused).

## How to measure

Same build, same map, with and without the workers. On the quiet laptop
through `h2 lab` for numbers that count, or locally for a first look:

```
H2_SHADER_THREADS=0 h2 play --level 05a_deltaapproach    # serial, as before
h2 agent load.progress      # sets_ms.objects: the objects set's ms to resident
h2 agent render.scene       # counters: native_shader_module_parsed, _reused, _refused

h2 play --level 05a_deltaapproach                        # workers (default)
h2 agent load.progress
h2 agent render.scene
```

- `sets_ms.objects` is the number to compare; `h2 agent load.timeline`'s
  stall segment has `finish_wait_ms`, the whole wait of the map load's end.
- `parsed` and `reused` must match between the two runs. `parsed` may be
  higher only by the sources of a model whose upload is refused part way
  (the workers parse all of its sources); more than that means a source
  was parsed twice.
- A screenshot at the spawn (`h2 agent host.screenshot '{}'`) must match between
  the two runs.
- For the busy-machine case, run the same pair with a parallel build
  going (`cargo check` of a large crate).
