# Render parity against the D3D path

Status: built. `scripts/render-parity` compares the native renderer's frames with reference frames from an old D3D-path build.

| Step | Command | Output |
|---|---|---|
| Capture | `scripts/render-parity capture [--frames] <h2-binary> <image-dir> <out-dir> [maps...]` | `<out-dir>/<map>-<view>.png`, `<map>.log`, `panics.txt` |
| Compare | `scripts/render-parity compare <ref-dir> <new-dir> <report-dir>` | `<report-dir>/<map>-<view>-diff.png`, `report.md` |

## Capture

For each map (default: ascension lockout zanzibar coagulation beavercreek 01b_spacestation 03a_oldmombasa) the script runs `h2 serve` headless on the fast tier with `H2_LEVEL=<map>`, `H2_BOOT_GFX=<tmp>`, `H2_BOOT_GFX_EVERY=never` and its own `H2_AGENT` socket. It passes `--out` only if `serve --help` lists it, so the old reference build works too.

Per map it waits for `session.wait {"until":{"phase":"gameplay","map_ticks":300}}`, then for each view sets the camera, waits two ticks, runs `render.capture {}` and copies the PNG. Views are `render.spawn_view` indexes 0 and 1 (`spawn0`, `spawn1`) plus the fixed eyes in `scripts/render-parity.views` (`<map> <name> <eye_x> <eye_y> <eye_z> <yaw> <pitch> <fov>`, through `render.view`). The script uses only `session.wait`, `render.spawn_view`, `render.view` and `render.capture`, which both commit `d9ff26d71` and master have.

Every wait is bounded (`H2_PARITY_BOOT_SECS`, default 420, for gameplay; `H2_PARITY_CALL_SECS`, default 60, per call). A server that exits or hangs is killed and named in `panics.txt`, with the first `panicked at` line of the map's log. The script refuses to start beside a running game.

## Frame-writer mode

The reference build's `serve` ignores `H2_BOOT_GFX` and its `render.capture {}` returns an all-black PNG, so reference frames are taken with `capture --frames`. It starts the game with `H2_BOOT_GFX=<tmp>`, `H2_BOOT_GFX_EVERY=1` and the run command (`--tier fast --out <image-dir>`, with `H2_LEVEL` and `H2_AGENT` as above) instead of `serve`, and uses no `render.capture`. For each view it notes the highest `frame-NNNNN.png` in the frame dir, sets the camera, waits to `map_ticks + 3`, then copies the newest frame numbered above the noted one (once the writer has moved on a second) to `<out-dir>/<map>-<view>.png`. The frame dir is emptied after each view and removed after each map. The wait for a new frame is bounded by `H2_PARITY_CALL_SECS`.

Use the mode for both sides, so the sizes match: `H2_BOOT_GFX` writes presented frames on master too ([switches](../runtime/switches.md), `H2_BOOT_GFX`), at the resolution setting's size. `compare` also resamples the larger PNG of a pair to the smaller one's size with `sips` when the sizes differ, writing the copy under the report dir.

## Compare

For each PNG in the reference directory the script runs `h2 agent frame compare <ref> <new> --diff <report-dir>/<map>-<view>-diff.png` (no game needed; the binary is `$H2` or `target/play/h2`). `report.md` lists map, view, differing %, `max_channel`, `mean` and `within_bar` (the bar in [agent-api-render-checks.md](../extensions/agent/agent-api-render-checks.md)), worst first, with the reference, new and diff paths.

## Reference frames

Reference frames from the old build live in Git LFS under `docs/images/parity/`, one directory per reference commit, named `<map>-<view>.png`.
