# Covered sequences

Use a clean private Studio session with the Halo 2 source already open.
Follow the [socket and source checks](../README.md#sample-with-studio).
The sampler opens and closes each map and leaves the server running.
It writes one JSON record per sample to stdout and survey counts to stderr.

```sh
go run scripts/incursion/space/runs/main.go -pages 24 -rays 4800 -runs 16 "$SURVEY_SOCKET" ascension midship headlong lockout waterworks zanzibar > "$work/runs.jsonl"
```

All three limits apply per map. A page holds up to 200 drawn surfaces.
Only that prefix is surveyed. Increase the page budget for larger maps.
The ray budget must have room for a complete 130-ray attempt before
starting another seed. Some maps may yield few or no qualifying runs.

## Sampling

Start with the largest surfaces in the prefix that meet the area, coverage
and slope tests of the [point survey](../README.md#measurements). Skip
centres within 1.5 world units of a centre already tried in this BSP.
Verify the floor height and a ceiling within 16 units. Compare four axes
45 degrees apart starting with the longest projected edge. Prefer the
greatest ratio of longitudinal to transverse distance at eye level.
Score misses and hits beyond 24 as 24 solely for axis selection. Require
a ratio of at least 1.15, a combined longitudinal distance of at least
6 and at least one lateral hit within 16.

Trace a straight line up to 12 steps each way at 2 world units per step.
Require a drawn floor in the same BSP with an upward normal within 30
degrees of vertical and at most 0.85 change in height. Verify the direct
line between consecutive points 0.6 units above each floor. Stop at a
blocked line, side clearance below 0.25, ceiling below 1 or a point
within 2.5 of a previous run in the same BSP. Keep at least four
consecutive covered samples and up to two uncovered samples at each end.
A second covered segment after a gap belongs to a different run.

## Reading the rows

Group by `run` and order by zero-based `step`. The string `run` combines
`map`, numeric `bsp` and seed surface index. The string `id` appends
the step. `left` and `right` follow increasing step order. They are
lateral distances at 0.6 above the floor. `ceiling` measures height
from the floor including the initial 0.05 offset. Null means no hit.
`label` is `covered_run` for overhead hits up to and including 16,
`mouth` for the adjacent uncovered sample, or `open` one step beyond.

These are geometry proxies. A canopy or room can qualify. Rays include
invisible collision, miss objects outside the level collision and do
not establish full-body traversal. Endpoints may be truncated by any
stop condition. To predict future cover, withhold the target ceiling,
labels and future samples. Even the current mouth label reveals an
adjacent state. Hold out entire maps and report the selection bias
toward elongated covered spaces.

## Synthetic checks

```sh
go test scripts/incursion/space/runs/main.go scripts/incursion/space/runs/main_test.go
```
