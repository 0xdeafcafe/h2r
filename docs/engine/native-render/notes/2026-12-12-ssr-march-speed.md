# Reflections Full: the march's walk, 2026-12-12

Measured (M3 Pro, Coagulation, Dynamic, Full): GPU pass `reflection_march`
1.31 ms a frame. Commit: the one that adds this page. Nothing here was run
(code-only lane); the estimate below is a guess until the measure at the end.

## What the label times

`reflection_march` is the whole layer-8 stage (`Stage::marches`,
`frame_graph.rs` `timed`), not the march alone: every draw of the layer's
passes (env-mapped glass, visors, water) with their combiners and texture
fetches, plus the march in each marked fragment. `reflection_copy` is a
separate label (one colour and one depth texture copy) and is not in the
1.31 ms. The march is a part of the number; the layer's other fragments and
vertex work are not touched by this change.

## Where the march's time goes

`xps_ssr_trace` (`shaders::psh::ssr::WGSL`) already walks in screen space
with a perspective-correct `1/z`, reads the depth copy with `textureLoad`
(no sampler, no filtering), exits on the viewport edge, on a ray at the
camera and on the first hit, and bisects only the crossing step. What is
left is the shape of the loop: each step computes its texel, loads it and
tests it, so a fragment waits on a texture latency up to 32 times, and an
unhit ray (a miss, the common case on a sky-facing visor) pays all of them.
The loop also re-read `textureDimensions` and the viewport's far edges at
every step.

## What changed

| Change | Effect on hits |
| --- | --- |
| The next step's depth texel is loaded before this step's test reads the one in hand (software pipelining) | None: each step's `t`, `s`, `z` and texel are the values the old loop computed. The last step loads its own texel again; a load past the viewport is clamped and unread, the old loop returned first |
| The copy's size, the viewport's far edges and `k1 - k0` are computed once | None: pure hoists; `k0 + dk * t` is the same expression |
| The bisection uses the same `dk` | None |

Not done, because the hits would not provably stay the same or the saving
is not there:

- A hierarchical walk over the cull pyramid (`cull_pyramid.wgsl`): it is a
  max-depth pyramid of the world pass's own depth, not of the copy, and a hit
  needs the ray behind the surface (scene depth below ray depth), which is
  bounded by the min of a span; a max pyramid skips no span safely. A
  min-depth pyramid of the copy is a new binding in group 2 and its own pass.
- Skipping the copy: it is already planned only for a view with a layer-8
  stage.
- An exit by reflection weight: the fetch runs before the pass's mask and
  tint combiners, so the weight is not known where the march starts.
- Rays that leave the screen or face the camera already return before the
  loop or on its first step.

## Estimate

The pipelining hides one load latency per step. Guess: 10 to 25 per cent of
the march's share of the 1.31 ms, 0.1 to 0.3 ms; the layer's other draw cost
is unchanged. Only a measure says.

## Tests

- `cargo xtask test -p shaders the_march_finds_the_hits_its_reference_does`
  (`crates/formats/shaders/tests/ssr.rs`): the old march kept as
  `REFERENCE_TRACE`, spliced over the new one in the same module, drawn over
  a floor, a wall and a pillar with a ray of its own at each of 4096 pixels,
  at the default cost and a coarse one, two ray sweeps: every pixel equal
  (the same texel of the same surface, or both the cube).
- The goldens `ssr_full`, `ssr_lake`, `ssr_pool`, `ssr_probe3` change (they
  hold `xps_ssr_trace`); `ssr_retail` does not.

## Measure

`h2 lab agent <job> profile.gpu '{"ticks":240,"passes":true}'`, label
`reflection_march`, on the same map and options, before and after.
