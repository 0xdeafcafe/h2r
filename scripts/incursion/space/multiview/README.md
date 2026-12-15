# Studio spatial sampling

Use a private Studio agent socket with the Halo 2 source already open and no
documents. From the repository root, give each map fresh output paths.

```sh
go run scripts/incursion/space/multiview/main.go -socket "$SOCKET" -map 05a_deltaapproach -out delta.jsonl -angles delta-angles.jsonl
go run scripts/incursion/space/multiview/main.go -socket "$SOCKET" -map midship -out midship.jsonl
```

The command checks `session.status`, opens one map, queries
`collision.surfaces` and `collision.at`, then closes the document. The
`known` table in `main.go` supplies defaults for 16 maps. For another map
specify both `-mode original|mp|campaign` and
`-faction human|covenant|forerunner`. Factions describe the map broadly.
The trainer holds out entire maps. Keep every BSP and angle from the same
map together and keep angle rows separate from primary training rows.

| Mode | Surface pages | Limit |
| --- | --- | --- |
| original | all drawn surfaces | 128 per map |
| mp | all drawn surfaces | 192 per map |
| campaign | up to 12 dispersed pages of 200 per BSP, stopping above 300 candidates or after one page for small BSPs | 80 per BSP, stopping after two BSPs yield at least 50 each |

Use `-bsp 2` to sample just campaign BSP 2. Campaign offsets follow
`floor(matching / 12) * ((page * 5) % 12)` from page zero.

Candidates have at least three corners, slope at most 30 degrees, area at
least 0.5 square world units and coverage at least 0.5. Larger faces come
first. Keep centres at least 1.5 world units apart within each pass.
A downward ray must return to the same face within 0.025 of its expected
0.6 distance. Upward clearance starts 0.05 above the centre and includes
that offset. Opposed lateral rays at height 0.6 run perpendicular to the
longest projected edge. Skip centres under 1 overhead or 0.25 on either
side. Distances use world units. Null means no hit. Rays query the entire
map. These measurements favour broad surfaces and do not establish routes.

Optional `-angles` records eight opposed pairs per selected centre, rotating
by 22.5 degrees per index from the primary pair. Extra pairs retain close
hits. Campaign takes up to 24 per BSP with finite overhead first. Multiplayer
alternates open and covered (ceiling at most 16), starting open, taking up
to 24 per map. Each group sorts by FNV-1a 64 of its historical ID.

## Differences from exploratory captures

Outputs use fresh files, one map per call. Stable IDs combine map, BSP,
structure or instance number and local surface. The original MP check only
tested ground distance and campaign checked BSP and surface. The shared
check also verifies instance and global row index, so some centres may
differ. The index is excluded from emitted IDs. MP ranking retains
`map-index` in original mode and `map-bsp-surface-index` in mp mode.
The same session supplies the primary pair and angle zero. There is no
second MP session to check recapture drift. No mesh or position is exported.
