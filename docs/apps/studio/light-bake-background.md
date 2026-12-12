# Bake in the background: the level's lighting kept current

Status: Built. Tested with a fake bake job and a fake runner; not yet run on a real level.
Code: `crates/engine/level-light/src/bake_dirty.rs` (`Inputs`, `diff`, `Dirty`, `Piece`, `Areas`), `crates/engine/level-light/src/bake_sched.rs` (`Scheduler`, `Runner`, `Status`), `crates/apps/studio/src/app/light_bake_auto.rs` (`Auto`, `JobRunner`, `App::light_bake_scan`, `light_bake_auto_tick`), `crates/apps/studio/src/app/light_bake/gate.rs` (`verdict`, `custom_manifest`, `App::light_bake_verdict`), `crates/apps/studio/src/ui/light_env.rs` (`foot`), `crates/apps/studio/src/api/light_bake.rs` (`lighting.bake.status`, `lighting.bake.auto`); the baker's seam `crates/tools/light-bake/src/bsp.rs` (`bake_bsp_pages`), `crates/formats/level-packs/src/lightmap_bundle.rs` (`Bundle::carry_pages_from`), `crates/apps/cmd-live/src/lighting/gi/lightmaps.rs` (`--pages`). Tests: `level_light::bake_dirty::tests`, `level_light::bake_sched::tests`, `app::light_bake_auto::tests`, `app::light_bake::gate::tests`, `light_bake` bundle tests in `level_packs`.
Switch: none (`lighting.bake.auto {enabled: true}` opts in to baking by itself; off by default).

Part of the Environment tool ([light-lens.md](light-lens.md), "Bake").

## Which maps bake

Studio bakes custom maps only: a map made with File > New map, which ships
no lightmap of its own. Halo 1, 2 and 3 maps, and every map built from one
(a patch, a conversion, a download, a mode of a map), keep the lighting they
shipped with and are never baked by Studio.

The answer comes from the map's data (`app::light_bake::gate`): the package
that serves the map under `<data>/maps`, chosen as the bake process chooses
it (`content::Library::choose`), and its `manifest.toml` read whole. There is
no list of games or maps and no file-name rule. Anything not known to be a
Studio map is refused.

```text
map ──> Library::choose ──> no package: the disc's map ─────────> refused
                        └─> manifest.toml ──> does not read ────> refused
                                          └─> custom_manifest ──> bakes
```

| `custom_manifest` asks | Refused as |
|---|---|
| `[package] tool = "studio"` (File > New map writes it; a download drops it) | "was not made with Studio's File > New map" |
| `[base] derived = true` (the package carries its whole map; the disc's is not read) | "patches a disc map" |
| no `[[variant]]` | "is a converted map" |
| no `[package] mode` | "is a mode of another map" |
| no `[[forge]]` | "is a Forge map" |

Every way in asks the same gate (`App::light_bake_verdict`, kept 2 s or until
Studio writes a package):

| Way in | A map that is not custom |
|---|---|
| `App::light_bake_start` (Bake, the Lightmaps window, `lighting.bake`, the queue, this page's scheduler) | REFUSED with the reason |
| the `bake-lightmaps` console job (`job.start`) | REFUSED before any job or log; it needs `map` |
| `lighting.bake {ask}`, `lighting.view {confirm}` | REFUSED; no confirm is armed |
| Generate lightmaps (`light_queue`) | its list and `All custom maps` hold custom maps only; a queue naming any other map is REFUSED whole |
| this page's scheduler (`light_bake_auto_tick`) | nothing scanned, dirty, asked or started; `lighting.bake.status` `phase` `not_custom` with `refused` |
| the recipe (`App::light_recipe_write`, `lighting.recipe.set`) | REFUSED: it feeds no bake |
| `lighting.lightmaps` and the Lightmaps window | `custom` false with `refused`; no BSP rows, no Bake; the shading views stay |
| the Environment tool's Bake section, BSP editing's "Needs rebake" | not shown |

The editor's own game never bakes either: Studio starts it with
`lighting.background_rebuild` off for the run, whatever the "Live light only"
toggle (`play::launch::Launch::command`).

The level's lighting (the Dynamic bundle and the live bounce `.h2lb` beside
it) is kept track of as you edit and never baked by itself: once edits settle,
the World shows a "Lighting out of date · Bake ✕" chip, and nothing starts
until **Bake** is pressed (below, "Asking, not baking"). Until a bake lands the viewport shows
Dynamic's no-bake path, the sky's sun and the sky term ([dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md),
"No bake"); each piece that finishes reloads the paired
game's lighting as a bake from the lens does. The Environment tool's foot
line says where it stands, in the editor's words.

| Foot line | When |
|---|---|
| `Lighting up to date` | every BSP has a bundle of the state its inputs name |
| `Lighting out of date · updates when you stop editing` | edits are waiting out the debounce (2 s from the last) |
| `Lighting the level · starts in a moment`, `Lighting the level for the first time… 40%` | a BSP has no bundle |
| `Updating lighting for 3 areas… 40%` | a piece is baking; the count is the dirty areas, a dirty whole BSP as one |
| `Lighting out of date · updates when you save` | a level too big to chase every edit (below) |
| `Lighting could not update: <why>` | the last bake failed; the next edit tries again |

```text
scan (the session, the package set or the recipe changed)  ──> Inputs { recipe, structure checksums, light state, materials }
Inputs(last scan) ── diff ──> Edit { cause, reach } ──> Dirty (per BSP: whole | areas)
Scheduler::tick: settled? one piece at a time? ──> bake-lightmaps --bsp N (whole BSP: full share) | --bsp N --pages .. --gpu-share low --memory low (niced)
done ──> Dirty::clean (what was edited since stays dirty) ──> reload the paired game's lighting ──> next piece
an edit to the baking BSP ──> the bake is cancelled and planned again after the debounce
```

**What an edit invalidates** (`level_light::bake_dirty`). The bake's inputs
are a value, so an edit is the difference of two of them and no tool has a
hook to forget:

| Edit | Reach | Smallest bake today |
|---|---|---|
| the recipe (sun disc, sky gain, fill, shade, density, calibration) | the map | each BSP, from its caches (no retrace) |
| a sky and its sun | the map | each BSP, from its caches |
| a `ligh` definition, or a light fixture placed, moved or removed | the areas it reaches, old place and new | those areas' pages when the page seam resolves them, else the BSPs |
| a BSP's structure | that BSP | the whole BSP and its retrace |
| a material's look | the BSPs it appears in | the whole BSP (see below) |
| no bundle, or one of another state at open | each such BSP | the BSP |

## Asking, not baking

Baking in the editor made it lag, so the scheduler is held unless baking is
asked for. The scan, the diff and the dirty areas work as above; only the
start is gated (`Auto::enabled` false, the default):

```text
edits settle (2 s) ──> chip "Lighting out of date · Bake ✕" (Auto::ask_up; lighting.bake.status phase asking, ask true)
Bake               ──> the held scheduler is let go, bakes the dirty work, is held again when clean or failed
Esc or ✕           ──> chip down (phase held) until new edits or the next Stop
```

`lighting.bake.auto {enabled: true}` restores baking by itself (no chip, the
Play hold below still applies); `{ask: "bake" | "dismiss"}` answers the chip.
The foot line reads `Lighting out of date` while work waits.

## While a game is played

No bake runs while Studio's own game is booting or
playing (Play, Walk here or Launch), where it made the game lag.
`Auto::playing` follows `PlayState`:

```text
Play  ──> scheduler held; a piece under way is stopped, stays dirty; the chip is hidden
          lighting.bake.status phase: waiting_for_stop, foot line "Lighting out of date · updates after you stop the game"
Stop  ──> dirty work: the chip is back (ask: true, phase: asking); with
          `enabled: true` the scheduler is let go and bakes
```

Scans go on during Play, so edits made then are dirty when the chip comes. `lighting.bake.status` reports
`playing`, `ask` and the phases `waiting_for_stop`, `asking` and `held`.
Code: `light_bake_auto_tick`, `light_bake_ask_accept`,
`light_bake_ask_dismiss`; the chip is `ui::play::lighting_chip`. Tests:
`app::light_bake_auto::tests` (`play_holds_the_background_bake_…`,
`stop_raises_the_ask_…`).

## What the baker can and cannot do

It bakes whole BSPs, one at a time. A BSP's caches serve every edit that
leaves its geometry alone: the transport (`transport.h2gi`) and the
receivers' cache do not depend on the lights, so a sun or recipe edit costs a
BSP's paths, about 6 s at Standard. A geometry edit changes the structure
checksum both caches are keyed by, so that BSP traces again.

`h2 lighting lightmaps --bsp N --pages A,B,C`
(`light_bake::bake_bsp_pages`) bakes only those lightmap pages and carries the
rest from the BSP's newest bundle of another state (`Bundle::carry_pages_from`),
when that bundle has the same suns and density and the receivers' cache is
written.

What is missing for Studio to use it is a table from area (cluster) to
lightmap pages. The bake knows a page's triangles and a cluster lookup, but
no stage writes the pairing, so `Areas::pages_of` answers none and a local
edit bakes its BSP (`page_seam` in `lighting.bake.status` is false). A
moved light is also not bounded to the areas by its range yet
(`Areas::fixture_reach`). Materials are not in the state hash, so a material
edit does not by itself name a new bundle or retrace; the model marks the
BSPs dirty and the baker needs the materials' look in the hash and the
transport's key before that mends anything.

## The scan, priority and large levels

**The scan** reads the open map's source (`App::light_bake_scan`), so what
the bake sees is the saved state: a scenario edit counts once it is saved
(`App::light_bake_saved`), as the bake process loads the map with the packages
over the disc.

**Priority.** A background bake is the console job `bake-lightmaps`
(`JobRunner::ask`). A whole BSP (a first bake, a stale bundle) runs at the
full share: about 40 s for Coagulation's BSP 0, where the low share took over
20 minutes. An edit's pages run with `--gpu-share low` (small submissions
with a rest after each, about 12% of the device) and `--memory low`, under
`nice -n 10` as the game's rebake runs.
It never starts while a bake from the lens runs (one GPU bake at a time) and
starts the next piece when one ends. While the [Generate lightmaps](light-lens.md#generate-lightmaps)
queue has work the background bake pauses (`Queue::active`). Not yet read: the editor's own frame
time as the `H2_BAKE_PRESSURE` file the share backs off by.

**Large levels.** A level whose whole bake is estimated over 240 s (the BSP
count times the last whole-BSP bake, 6 s before one is timed) is
`on_save`: edits only mark, and a save lets the work start. `lighting.bake.auto`
pins either mode.
