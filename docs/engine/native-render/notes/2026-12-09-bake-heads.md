# The bake's head steps: the sun's rays made on the cores beside the device, the paths' inputs beside the sun

Supports [gpu-lightmaps.md](../lighting/gpu-lightmaps.md) ("The bake",
step 4) and [gpu-paths.md](../lighting/gpu-paths.md) ("Memory profiles",
the phases table).

## 2026-12-09

Branch `rush/lm-heads` off `e615de9f1b`, commits `d6d7c27e5b` (the
rework), `7011a036a7` (the tests) and the docs commit beside this note.
The same Mac as [2026-12-09-bake-critical-path.md](2026-12-09-bake-critical-path.md):
an M1 Max of 10 cores, idle (load 5 to 8).

What changed: a group's sun visibility no longer walks the texels on the
bake's one thread, pushing a ray and a 12-byte owner entry a ray and
tracing each full batch only once the next texel would overflow it (the
device idle while the rays were made, the CPU idle while they traced).
The covered texels are listed once, a batch is a run of them whose rays
cannot pass `sun::BATCH_RAYS`, each batch's rays are made on the cores
(`texel_rays` itself untouched) and grouped while the batch before traces,
one batch in flight under the tracer's turn, and the batch's texels, in
texel order, say whose hits are whose: no owner vector, about 185 MB of
writes a Coagulation rebake fewer. Where the bake is not paced, the
paths' inputs (`PathTracer::prepare`, the old `prep` step) are made on a
thread beside the sun's rays, so the device takes the sun's batches while
the cores make both. A paced bake runs the suns then the paths in turn as
before, its spans and its duty cycle one thread's.

The bundle is unchanged by construction: a ray's hit never depended on
its batch, each texel's rays are the same rays (`texel_rays`), its counts
the same integers, `V` and `fill_void` the same arithmetic in the same
order. The test `a_rays_batch_mates_do_not_change_its_visibility` holds
it on three pages whose texels cross a batch boundary.

### What to read at merge

Rebake the three BSPs of `$RUSH_KEEP/lm-speed/ref/hashes-before.txt`
(coagulation, midship, 05a_deltaapproach, BSP 0 each) into a data root of
your own and check the `.h2lm` and `.h2lb` SHA-256 hashes against the
file, relative to `<data root>/lightmaps`:

```sh
h2 lighting lightmaps coagulation --bsp 0 --tier standard --data <dir>
(cd <dir>/lightmaps && shasum -a 256 $(find . -name '*.h2lm' -o -name '*.h2lb'))
```

Then read the phase lines of a Coagulation rebake (transport and fit
cached), `grep -E 'phases, memory|sun phases|baked in' <log>`. Before the
branch, on this Mac at load 5 to 8:

```text
sun 0.91 s, paths 2.44 s (prep 0.28, submit 0.14, wait 1.79, read 0.23),
steps 1.66 s wall (last group 0.34 s), waited 0.26 s; 2 groups
baked in 5.2 s
```

After it, `sun` should fall to near its `sun phases` line's `device`
plus `fill` (the rays' making hidden on the cores and behind the device),
`paths`' `prep` should move into the sun's span (the phases line's
`paths` keeps counting it), and `waited`, `steps` and `last` should be
about what they were. If `device` is most of `sun` and `make` is small,
the step is the device's own time; if `count` or `submit` stands out,
the batches are too small or too many.

The `sun phases` line's meaning: `make` the texels' rays made on the
cores with their per-texel counts, `submit` the batches grouped, uploaded
and submitted, `device` the waits for the device, `count` the hits read
back, a card's back face flipped, and counted a texel, `fill` `V` and
`fill_void`; then the rays and the submits (about 15 a Coagulation group
at Standard, one a batch of up to `sun::BATCH_RAYS` rays).

### What to sweep

| Constant | Default | Try |
|---|---|---|
| `sun::BATCH_RAYS` (rays a batch holds at most) | `gpu::BATCH`, 1 Mi | 256 Ki, 512 Ki: more submits, each sooner on the device |
| `sun::MAKE_RUN` (texels a making task takes) | 4096 | 1024, 16 384: the cores' balance against the gathering |

A sweep must leave the hashes above as they were.

### What is left

The paths' `read` (0.23 s: the sums filtered on the device and the layers
read back) still ends a group's head on the bake's thread; it could run
beside the next group's sun, handing the layers over late. The last
group's finishing (0.34 s) has nothing beside it, and the second group's
head still waits 0.26 s for the first's finishing: those are the next
two places a 4 s Standard rebake can come from, with the 0.9 s of read
and write around the bake.
