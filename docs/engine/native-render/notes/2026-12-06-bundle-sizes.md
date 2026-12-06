# Lightmap bundle sizes and bake times on the lab Mac

Supports [lighting-tiers.md](../lighting/lighting-tiers.md) ("Budget") and
[gpu-lightmaps.md](../lighting/gpu-lightmaps.md) ("The layout").

## 2026-12-06

How: the `run.log`, `bake.tsv` and `meta.json` of two `h2 lab bake` jobs on
the M1 Max, both at Standard (1x, one sun layer). No game was run for this
entry. To reproduce:

```sh
h2 lab bake --host lab-mac --branch master --map 05a_deltaapproach \
    --map 08a_deltacliffs --tier standard --name "Bake: Delta" --wait
```

Job 0049, commit `663b433a78` (05a, 08a). Job 0044, commit `df13afd5de`
(03a; that job later stopped at the 12 GiB limit on a BSP not listed).

| BSP | Pages | Covered texels | Bundle bytes | Bytes a covered texel | Implied coverage |
|---|---:|---:|---:|---:|---:|
| 05a_deltaapproach 0 | 149 | 1,062,246 | 118,025,612 | 111 | 24.0% |
| 05a_deltaapproach 1 | 74 | 323,396 | 47,580,680 | 147 | 18.1% |
| 08a_deltacliffs 0 | 617 | 322,414 | 100,916,105 | 313 | 8.5% |
| 08a_deltacliffs 1 | 110 | 396,719 | 68,428,782 | 173 | 15.5% |
| 03a_oldmombasa 0 | 541 | 1,249,149 | 177,357,946 | 142 | 18.8% |
| 03a_oldmombasa 1 | 246 | 655,324 | 122,368,676 | 187 | 14.3% |
| 03a_oldmombasa 2 | 279 | 566,871 | 83,204,823 | 147 | 18.2% |
| 03a_oldmombasa 3 | 166 | 862,541 | 175,878,110 | 204 | 13.1% |

"Implied coverage" is covered texels over page texels, the page texels
taken as the bytes over 26.7 (20 bytes a texel with one sun, mips adding a
third). It is a supposition until `h2 lighting lightmaps --census` prints
each page's own share, and it reads low for a BSP with two sun layers.

Job 0049's times and memory:

| | 05a BSP 0 | 05a BSP 1 | 08a BSP 0 | 08a BSP 1 |
|---|---:|---:|---:|---:|
| Transport, s | 109.2 | 102.1 | 32.7 | 6.5 |
| Fit, s | 1.4 | 2.0 | 2.4 | 1.3 |
| Receivers, sun, paths, finish, s | 5.9 | 1.9 | 3.1 | 2.5 |
| Whole BSP with the read, s | 117.0 | 106.3 | 38.6 | 10.6 |

The job's peak footprint was 6.82 GB (`peak_footprint_bytes`) and its run
took 253 s for the five BSPs. The transport is 93% of 05a BSP 0's time.

The tracer's rate on the same Mac is 29.5 M rays a second
([gpu-ray-rate.md](gpu-ray-rate.md)).
