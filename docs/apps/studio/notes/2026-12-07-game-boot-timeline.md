# The game's boot at rest: timeline and the first win, 2026-12-07

Where the time goes between Studio starting its game at rest and the
game's first frame of the map, and what the first change took out.
Design: [game-view.md](../game-view.md#the-game-at-rest).

## How it was measured

`h2 play <disc> --level ascension --editor --no-audio --editor-size 1280x720
--editor-hold --no-halo3` as `Launch::command` builds it, with `H2_TIER=clang`,
`H2_OPT=2` and the shared image (`/Volumes/Builds/h2recomp/image`), M1 Max,
Metal, release `h2` from a worktree at `origin/master` of the same day.
Each stderr line was stamped as it arrived, and the agent socket polled
for `present >= 12` (`/tmp/fb-lane/timed.py`, kept out of the repo); the
level's own phases come from `h2 agent loads` (`load.timeline`).

**The machine was not quiet.** Other sessions were compiling: load average
65 to 90 on 10 cores for every run below. Wall times are inflated and
only the comparison between two runs back to back means anything; the
numbers for a quiet Mac are in
[2026-12-05-load-cpu-waits.md](../../../runtime/notes/2026-12-05-load-cpu-waits.md)
(first present 1.1 s, activation 2.2 s on lab-mac). Reproduce:

```sh
python3 -I timed.py ./h2 run.log --no-halo3        # nav worker on (before)
H2_BOTS_NAV_AUTO=0 python3 -I timed.py ./h2 run.log --no-halo3   # (after)
h2 agent loads                                      # `launch` steps, sets_ms
```

## The timeline before

Seconds from the process's start, on the loaded machine (run 4; runs 1 to 3
within 5 % of it).

| At | Phase | What ran |
|---|---|---|
| 0.00 to 0.12 | imports | halo2, map pack, halo1 "up to date" (three stamp reads). Halo 3 off by `--no-halo3` |
| 0.12 to 0.48 | store levels | "Finishing: store levels", 46,172 tags indexed: runs when its stamp is pending, 0.6 to 1.6 s; absent from two of five runs |
| 0.48 to 1.02 | image | window and Metal (0.5 s), then `tier: running the clang module` (no rebuild: the stamp matched) |
| 1.02 to 2.07 | package set, map stage, map list install | "new maps: 47 in the map list", 1.0 s |
| 2.07 to 2.85 | map select, campaigns, game variants, HUD swaps | menu lists, all on the way to a level that never shows them |
| 2.85 to 2.96 | agent, VR listener, debug menu | cheap |
| 2.95 | hook plan | 221 features, 980 hooked points, built and installed in under 0.1 s |
| 2.96 to 4.12 | guest init, campaign pictures, vfs cache kept, level request | `entry 0x002d0aee`; "12 level pictures at 4x for the menu" 0.2 s; the cache slots are kept (`map_copy ... no copy`) |
| 4.12 to 4.25 | options, HUD kits, hold | `level_boot: ascension loaded at present 0`, sim unmounted |
| **4.25 to 57.3** | **the level's native sets** | `finish_wait` 53 s: objects set 53 s (47.7 s of worker CPU), pipelines 97 s CPU, **bot visibility grids 55.8 s CPU**, world 7 s |
| 57.3 to 58.7 | first frames | `present 1` at 58.3, `present 13` (the picture is live) at 58.7 |

Live, Theater, coop, telemetry and the host lobby are not in the table:
they start nothing in an editor launch (`theater: not recording`, no
session, `telemetry: off`). Audio is `--no-audio`. The intro and main menu
do not run (`in place of the main menu`), and the map's bytes are Studio's
own (`H2_MAP_DIR`). None of them is a cost to cut.

## What the numbers say

- **Launch to "level loaded": 4.2 s here, about 3.4 s with the nav worker
  off.** Spread thinly: imports 0.12 s, store-levels finishing 0.6 s when
  pending, window 0.5 s, the package and map-list prep 1.0 s, the menu lists
  and campaigns 0.8 s, guest init and the level request 1.2 s. Nothing is a
  single big cost; the menu-only prep (`new maps`, `map select`,
  `campaigns`, the campaign pictures) is about 2 s of it and is shared with
  the package maps' install, so it stays until a level kind says it is not
  needed.
- **"Level loaded" to the first frame: 53 s here.** This is the whole
  problem. `load.timeline`'s stall segment counted `setup_visibility_worker_ns`
  55.8 s and `setup_nav_worker_ns` 105 ms to 112 s across runs: the bots'
  nav worker (`bots_nav_auto`, started at boot for the level) decoded the
  map's visibility grids in the background while the objects and pipeline
  sets waited for the same cores and the VFS lock. A game at rest runs no
  bot.

## The change, and the same run after it

Run 5, nav worker off (`H2_BOTS_NAV_AUTO=0`, what the new boot does for a
held editor game until Play), same machine, same minute:

| Phase | Before | After |
|---|---|---|
| process start to `level loaded` | 4.25 s | 3.64 s |
| `finish_wait` (the level's sets) | 53,069 ms | 2,524 ms |
| objects set | 53,069 ms | 2,524 ms |
| world, lights, post | 10,281, 5,516, 10,284 ms | 468, 239, 471 ms |
| objects worker CPU | 47.7 s | 2.4 s |
| pipelines worker CPU | 97.3 s | 5.4 s |
| first frame (`present 1`) | 58.3 s | 6.2 s |
| `present 13` | 58.7 s | 6.8 s |

The second is 8 to 9 times shorter on a machine that stayed at load 66.
On a quiet Mac the sets cost about 2.2 s (2026-12-05 note) and the boot
before them 1 to 2 s; this is the number still to measure there with the
`launch` timeline below.

## What changed

1. **`load.timeline` has a `launch` field** (`now_ms`, `steps`) on every
   answer, so a game held at rest (which never ticks, and so never closes
   its `boot` load) reads its launch. New steps and marks: `hook plan
   build`, `hook plan install`, `agent listening`, `level requested`,
   `level loaded`, `first present`, `first level frame`
   (`agent::loads::launch_timeline`; test
   `agent::tests::loads::the_launch_reads_before_the_first_tick`).
2. **The bots' nav worker waits for Play in a held editor game**
   (`sim_mount::defers_bot_nav`, `sim_mount::on_next_mount`, `boot`'s
   `DEFERRED_NAV`). `sim.mount {mounted: true}` starts it for the level, as a
   boot would have. `--bots N` starts it at once; every other game starts
   it at boot as before. Tests: `sim_mount::tests::only_a_held_editor_game_without_bots_defers_the_nav_worker`,
   `sim_mount::tests::work_left_for_play_runs_once_at_the_next_mount`.

## Not taken, with why

| Candidate | Measured | Why not |
|---|---|---|
| Skip the imports' up-to-date checks (`--no-import`) | 0.12 s for halo2, map pack, halo1; halo3 the same | Cheap already. The store-levels finishing step (0.6 s, intermittent) is the one that costs, and it is the step that keeps a stale store from booting wrong; Studio does not run it itself |
| No Live, Theater, coop, telemetry, host lobby | none run in an editor launch | nothing to cut |
| Audio deferred to Play | `--no-audio` | already off (`--no-audio`, "Light" in game-view.md); an audio start at Play is a separate feature |
| Skip the menu lists, campaign pictures | about 2 s | `new_maps::install_at_boot` fills the VFS's level paths and `mounted_packages`, and the kits rewrite of mainmenu feeds the level lists' card datums; a Halo 1, Halo 3 or package level needs them. The campaign pictures alone are skipped ([Menu work at launch](../game-view.md#menu-work-at-launch)), unmeasured |
| A pruned lift plan for the editor profile (`profile_cases`) | not on the path | one image serves every profile; a second image is the cost of a second 16-minute build for no start-up the table above shows |
| Prelinked or cached image | `tier: running the clang module` at 1.0 s, 0.5 s of it the window | the module is mapped, not rebuilt, when its stamp matches |
| Map from Studio's built bytes | already (`H2_MAP_DIR`, the launch copy) | |
| Objects set loads every definition in the tag index, one at a time | 2.4 s worker CPU after the change | open item 3 of the 2026-12-05 note; loading the scenario's palette first and the rest after the first frame would cut it, and wants a quiet Mac to see it |

## Open

- A quiet-Mac run of the same command with `h2 agent loads` read at the
  first frame, for the table above (the lab, `h2 lab run --serve`).
- Store-levels finishing runs intermittently on this machine's data
  (stamp pending after a run that did not finish it); worth its own look.
- `lighting rebuild: 88 steps ... running in the background` started right
  after the level loads in every run, and `halo3_*` imports come "imported
  first" with it. It competes with the first frames the same way the nav
  worker did; deferring it to the first Lighting edit is the next candidate.
