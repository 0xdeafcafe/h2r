# The lab: lightmap bakes

Status: Removed. `h2 lab bake` is refused: it ran `h2 lighting lightmaps`, which is gone because a retail map is never rebaked ([gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md#retail-is-never-rebaked)); the host's job code is left until a custom-map bake needs it. Below is what it was.

Status (was): Built. No test runs a real bake through the lab (see [Not verified](#not-verified)).
Code: `crates/apps/h2-lab/src/bake.rs` (the client's flags, the verb's arguments, the summary), `run_bake` in `crates/apps/h2-lab/src/host.rs`, the request `proto::BakeReq`. Tests: `lab::bake::tests`, `lab::proto::tests` (`a_bake_request_*`), `lab::host::tests` (`a_bake_*`).
Switch: none. Part of [The lab](lab.md).

`h2 lab bake` bakes lightmap bundles on the lab host into the host Mac's
own data root, where its `h2 play` reads `<data>/lightmaps`. Bundles are
derived from the disc and stay on the machine that baked them
([gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md#install)),
so the player's Mac bakes its own.

```sh
h2 lab bake --host lab-mac --branch master --all --tier standard --name "Lightmaps: Standard"
h2 lab bake --host lab-mac --branch master --map 05a_deltaapproach --map 03a_oldmombasa \
    --tier final --name "Lightmaps: Delta" --wait
```

| Flag | Becomes |
|---|---|
| `--name TEXT` | required job label |
| `--map MAP`, repeated, or `--all` | every BSP of those maps, or of every map on the disc but `shared` and `single_player_shared` |
| `--tier preview\|standard\|final` | the tier; none bakes at the recipe's (`content/lighting`: Final). `preview` writes the Preview bundle, then the Standard one over it, and logs a `phases` line for each |
| `--memory low\|balanced\|high` | the bake's memory profile, passed to `h2 lighting lightmaps --memory`; none bakes under the host's `lighting.bake_memory` setting (`balanced`). Every profile writes the same bundle, so a BSP baked under one is kept under another with `--resume` ([gpu-paths.md](../../engine/native-render/lighting/gpu-paths.md#memory-profiles)) |
| `--branch`, `--rev`, `--current`, `--no-sync`, `--feature`, `--build-env` | the image, as for a run |
| `--mem-limit SIZE` | the footprint cap (the host default, 12 GiB, when absent) |
| `--note TEXT`, `--wait [--to DIR]` | as for a run; `--wait` prints `bake.tsv` |

## How it works

The host builds the image like a build job, installs the disc folder
(`h2 import --disc <folder> --yes`, [lab-runs.md](lab-runs.md#installing-the-disc-folder))
so the Halo 1 and Halo 3 maps the bake names exist, then runs one process:

```text
nice -n 15 <image h2> lighting lightmaps [<map>...] --all --resume
    --summary runs/<id>/bake.tsv [--tier T] [--memory M] --disc <disc> [--out <image>]
```

The verb's `--all` takes every BSP of each map, or every map when none is
named. The host passes no `--data`, so the bake takes the game's default
data root (`content::store::default_data_root`), and keeps `H2_DATA` and
the other `proto::OWN_DATA_ENV` variables of the host's environment, as an
`--own-data` run does. Every other `H2_*` is dropped and the image's build
variables are set. The verb boots the game to its files and bakes the maps
as the game serves them, one BSP at a time, then exits before the game runs
([gpu-lightmaps.md, "Install"](../../engine/native-render/lighting/gpu-lightmaps.md#install)).

## Rules and limits

| Rule | How |
|---|---|
| Consent and queue | the player is asked first, as `bake lightmaps` (`build, bake` with an uncached build), on their own data; never offered alongside their game, since a bake takes the GPU and gigabytes for minutes a BSP. It queues behind other jobs under the one activity lock |
| Stop | `h2 lab stop <id>` ends the process group; a BSP stopped part way writes nothing (`Bundle::write` stages and renames) |
| Resume | `--resume`: a BSP whose bundle of this state at the tier asked (or higher) is there is kept without reading its geometry, so the job run again carries on; the trace cache `transport.h2gi` is reused across tiers, and the receivers' cache `receivers-<density>x.h2gi` across tiers of one density |
| Memory | one BSP at a time; the host samples the process's footprint as it does a game's and stops it past `--mem-limit` |
| GPU share | the verb's default, `--gpu-share full`: a lab bake takes the whole GPU and paces nothing. The paced share is the in-game rebake's ([gpu-lightmaps.md, "Rebake from the game"](../../engine/native-render/lighting/gpu-lightmaps.md#rebake-from-the-game)); [Measuring the rebake beside a game](#measuring-the-rebake-beside-a-game) says how to check it on the lab |
| Progress | `run.log`: `lightmaps: <map> BSP <n>: baking at <tier>` as each starts, the trace and fit times with a `transport phases:` line where the transport was traced, the bake's line with a `phases, memory <profile>:` line of each step's seconds under it (receivers, paths and finish split into their parts, and the wall time of the groups' last steps: [gpu-paths.md](../../engine/native-render/lighting/gpu-paths.md#memory-profiles)), then `lightmaps: <map> BSP <n> <tier>: <status> in <s> s, <bytes> bytes`. A BSP's seconds include its transport where it was traced; a rebake of the same disc reads `transport.h2gi` and its receivers' cache |
| Results | `runs/<id>/bake.tsv`, a row a BSP as it ends: `map`, `bsp`, `tier`, `seconds`, `bytes`, `status` (`baked`, `kept`, `none`: no lightmap, `failed`; `bsp` is `-` when the map failed before its BSPs were read). `h2 lab runs` and `wait` show the counts, seconds and gigabytes written, and each BSP that failed |

A BSP that fails is a `failed` row and the next goes on; the job then
exits 1.

## Measuring the rebake beside a game

`h2 lab bake` bakes with no game running. The rebake from the game
(`lighting.rebake`, `--gpu-share low`) is checked with a game job on the
lab host, at the player's resolution, and the agent API
([agent-api.md](../../extensions/agent/agent-api.md)):

| Step | What to read |
|---|---|
| Before | the frame stats over 10 s of play on the level: fps, p50, p99, max |
| `lighting.rebake {all: true}` on a BSP with no `transport.h2gi` | `lighting.state`'s `rebake`: `percent` keeps moving, `bsp_seconds_left` |
| During the transport and the paths | the frame stats over 10 s windows: within about 3 ms of before at p50 and no p99 spike over a frame; `profile.gpu` for the frame's GPU time |
| After | `log_tail`'s `gpu share low:` line: pieces, device seconds, rested, held for the game; the BSP's seconds against the same BSP's `h2 lab bake` (about 8 times its GPU steps) |

An unpaced bake on an M1 at 2560x1662 left the game at 1.4 fps (p50
620 ms, p99 1437 ms) while it ticked at 30.

The bundle's state hash includes the recipe resolved over the binary's
checkout's `content/lighting`. A bake from one commit and a game from
another match only while that recipe is the same in both.

## Not verified

The request checks, the command line, the consent request and the summary
are unit tested. A real bake through the lab, and the game loading what it
wrote, need the lab Mac.

## Related

- [gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md): the bake, the bundle and who bakes
- [lab-runs.md](lab-runs.md#playing-on-your-own-data): own-data runs, whose environment a bake keeps
- [lab-consent.md](lab-consent.md): consent, game opens and memory limits
