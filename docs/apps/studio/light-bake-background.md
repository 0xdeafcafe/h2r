# Bake in the background: the level's lighting kept current

Status: Built. Tested with a fake bake job, a fake runner and invented pages; not yet run on a real level, so how long a light's pages take is not measured.
Code: `crates/engine/level-light/src/bake_dirty.rs` (`Inputs`, `diff`, `Dirty`, `Piece`, `Areas`), `crates/engine/level-light/src/bake_sched.rs` (`Scheduler`, `Runner`, `Status`), `crates/apps/studio/src/app/light_bake_auto.rs` (`Auto`, `JobRunner`, `App::light_bake_scan`, `light_bake_auto_tick`), `crates/apps/studio/src/app/light_bake_auto/reach.rs` (`Surfaces`, `LightAreas`), `crates/apps/studio/src/app/light_bake_auto/kept.rs` (`Kept`), `crates/apps/cmd-live/src/lighting/pages.rs` (`Pages`, `lit_by`), `crates/apps/studio/src/app/light_bake/gate.rs` (`verdict`, `custom_manifest`, `App::light_bake_verdict`), `crates/apps/studio/src/app/light_bake.rs` (`Phases`, `LightBake::reload_refusal`), `crates/apps/studio/src/app/jobs/task.rs` (`ChildJob::started_line`), `crates/apps/studio/src/play/light_reload.rs` (`send_lighting_reload`), `crates/apps/studio/src/ui/screens/world/light/baked.rs` (`Baked::draw`), `crates/apps/studio/src/api/light_bake.rs` (`lighting.bake.status`, `lighting.bake.auto`); the baker's seam `crates/tools/light-bake/src/bsp.rs` (`bake_bsp_pages`), `crates/formats/level-packs/src/lightmap_bundle.rs` (`Bundle::carry_pages_from`, `Bundle::refile`), `crates/apps/cmd-live/src/lighting/gi/lightmaps.rs` (`--pages`). Tests: `level_light::bake_dirty::tests`, `level_light::bake_sched::tests`, `app::light_bake_auto::tests`, `cmd_live::lighting::pages::tests`, `app::light_bake::gate::tests`, `app::light_bake::tests` (`a_panicked_bake_keeps_start_first_panic_and_cleanup_apart`, `a_bakes_reload_only_applies_to_its_own_map`), `light_bake` bundle tests in `level_packs`.
Switch: none (`lighting.bake.auto {enabled: true}` opts in to baking by itself; off by default).

Part of the Light tool ([light-lens.md](light-lens.md), "Bake").

## Which maps bake

Studio bakes maps made with File > New scenario. A level made in ick can carry a
lightmap tag for its chart layout. Halo 1, 2 and 3 maps, and every map built from one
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
| `[package] tool = "studio"` (File > New scenario writes it; a download drops it) | "was not made with Studio's File > New scenario" |
| `[base] derived = true` (the package carries its whole map; the disc's is not read) | "patches a disc map" |
| no `[[variant]]` | "is a converted map" |
| no `[package] mode` | "is a mode of another map" |
| no `[package] copy_of` ([a level started from another](design/games.md#a-level-of-your-own)) | "is a copy of another level" |
| no `[[forge]]` | "is a Forge map" |

Every way in asks the same gate (`App::light_bake_verdict`, kept 2 s or until
Studio writes a package):

| Way in | A map that is not custom |
|---|---|
| `App::light_bake_start` (Bake, `lighting.bake`, the queue, this page's scheduler) | REFUSED with the reason |
| a structure import's bake (`App::bake_imported`: `structure.import`, File > New map from mesh, Replace structure from mesh; [structure-import.md](structure-import.md#lighting)) | no bake; the import stands, lit flat, and answers `bake: {skipped}` with the reason |
| the `bake-lightmaps` background job (`job.start`) | REFUSED before any job or log; it needs `map` |
| `lighting.bake {ask}`, `lighting.view {confirm}` | REFUSED; no confirm is armed |
| Generate lightmaps (`light_queue`) | its list and `All custom` hold levels made in ick only; a queue naming any other map is REFUSED whole |
| this page's scheduler (`light_bake_auto_tick`) | nothing scanned, dirty, asked or started; `lighting.bake.status` `phase` `not_custom` with `refused` |
| the recipe (`App::light_recipe_write`, `lighting.recipe.set`) | REFUSED: it feeds no bake |
| `lighting.lightmaps` and the Bake section | `custom` false with `refused`; no BSP rows, no Bake; the shading views stay in the World toolbar |
| the Light tool's Baked light, BSP editing's "Needs rebake" | not shown |

Bakes are offline, in a process of Studio's own. The game's own rebuild
(`lighting.background_rebuild`) is off by default.

The level's lightmap bundle (`.h2lm`) is kept track of as you edit and never baked by itself: once edits settle,
the World shows a "Lighting out of date · Bake ✕" chip, and nothing starts
until **Bake** is pressed (below, "Asking, not baking"). A bundle is drawn
where Lightmaps is Rebaked
([graphics-options.md](../../engine/native-render/post/graphics-options.md),
"Lighting"): Retail keeps the map's own lighting and Evolve binds no baked
layer. Each piece that finishes reloads the paired game's lighting as a bake
from the Light tool does. A line in its Baked light says where it stands, in
the editor's words.

| Line | When |
|---|---|
| `Lighting up to date` | every BSP has a bundle of the state its inputs name |
| `Lighting out of date · updates when you stop editing` | edits are waiting out the debounce (2 s from the last) |
| `Lighting the level · starts in a moment`, `Lighting the level for the first time… 40%` | a BSP has no bundle |
| `Updating lighting for 3 areas… 40%` | a piece is baking; the count is the dirty areas, a dirty whole BSP as one |
| `Lighting out of date · updates when you save` | a level too big to chase every edit (below) |
| `Lighting could not update: <why>` | the last bake failed; the next edit tries again |
| `Lighting up to date where you edited · the rest is out of date` | a light's edit is baked on the pages it falls on alone (below, "The rest") |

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
| the recipe (sun disc, sky gain, shade density, density, texels per metre) | the map | each BSP, from its caches (no retrace) |
| a sky and its sun | the map | each BSP, from its caches |
| a `ligh` definition, or a light fixture placed, moved or removed | the pages it falls on, old place and new | those pages; the BSPs while the pages are not read or for a light in more than one BSP |
| the same of a light drawn live only, or one the bake does not model | nothing | none |
| a BSP's structure | that BSP | the whole BSP and its retrace |
| a material's look | the BSPs it appears in | the whole BSP (see below) |
| no bundle, or one of another state at open | each such BSP | the BSP |

**What an edit leaves alone.** A bundle is named by a hash of every light of
the scenario, so any light's edit names a new file for every BSP. A BSP the
edit does not reach keeps its bundle: Studio files it under the new name
(`Bundle::refile`, `light_bake_auto/kept.rs`), on a thread, while no bake
runs. One that cannot be filed is marked out of date, with the reason in
`scan_error`.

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

**A light's pages.** Studio reads the triangles on each lightmap page once
the level's first scan is in, on a thread (`light_bake_auto/reach.rs`,
`Surfaces`), and again when a BSP's structure changes. An area is a page
here: `cmd_live::lighting::pages::lit_by` takes the light as the bake does and
answers the pages with a triangle its shape touches, a sphere by the
triangle's box, a frustum by its six sides. Facing and walls are not asked,
so the pages are never too few. An edit saved while the pages are being read
is taken in once they are; `lighting.bake.status` says so (`page_seam`,
`page_seam_why`).

**The rest.** The pages baked hold the light's direct light and every bounce
of the level as it is. The others are carried, so what bounces from the
edit onto them is missing. The bundle names them (`Manifest::carried`), so
the mark outlasts a reopen:

```text
bake --pages A ──> bundle { A: this state, the rest: carried } ──> phase "rest", rest [{bsp, pages}]
lighting.bake.auto {ask: "bake"}, Bake lightmaps, Generate lightmaps ──> the BSP whole ──> up to date
enabled: true, no edit for 30 s ─────────────────────────────────────> the same
```

The chip stays down for the rest. A bundle with carried pages never stands
for a whole bake of its state (`h2 lighting lightmaps`, whatever its tier).

Materials are not in the state hash, so a material edit does not by itself
name a new bundle or retrace; the model marks the BSPs dirty and the baker
needs the materials' look in the hash and the transport's key before that
mends anything.

## A bake's phases

A bake's life is read from its job's log as five phases, each kept apart
(`app::light_bake::Phases`; `lighting.bake.result` answers them as
`lifecycle`, apart from each BSP's compute `phases`), so a failure says where
it happened:

| Phase | Read from | `lifecycle` |
|---|---|---|
| Worker start | the job's `h2 started, pid N` line, logged once the process runs (`app/jobs/task.rs`, `ChildJob::started_line`) | `started_ms` |
| First panic | the first stderr line with `panicked at`, and its message on the next line | `panic {at_ms, text}` |
| Cleanup | the job's end line once its process is reaped: `success`, `failed` or `stopped` | `cleanup {at_ms, how}` |
| Output | the bundles the log names | `output` |
| Reload | the paired game's `lighting.reload` of this bake | `reload {state: waiting, applied, skipped, not_applied}` |

A failed bake's `error` is its first panic when it has one: the stderr
after it is the unwind's (`note: run with RUST_BACKTRACE=1`).

**A reload only applies to its own map.** A bake that ends well asks the
paired game to reload (`light_bake_settle`), and the reload goes only when
the game plays the baked map (`LightBake::reload_refusal`, compared as
`MapMatch` does: no case, no path or `.map`). A game on another map, or
one whose map is not known, is not asked: the reload reads
`refused` with the reason, the bake's `lifecycle.reload` reads `skipped`
(`Play::send_lighting_reload`, `play/light_reload.rs`), and the game's
next load of the baked map reads the bundle. Studio's own World retakes
the bundle only when the bake is of the open map. `lighting.reload`
with no bake behind it is sent as asked.

## The scan, priority and large levels

**The scan** reads the open map's source (`App::light_bake_scan`), so what
the bake sees is the saved state: a scenario edit counts once it is saved
(`App::light_bake_saved`), as the bake process loads the map with the packages
over the disc.

**Priority.** Studio runs the `bake-lightmaps` background job through
`JobRunner::ask`. A first bake or a stale bundle gets the full GPU share.
For edited pages Studio passes `--gpu-share low` and `--memory low` and runs
the process under `nice -n 10`.

The background job waits for a manual bake and for the
[Generate lightmaps queue](light-lens.md#generate-lightmaps) to finish
(`Queue::active`). The editor does not publish its own frame times through
`H2_BAKE_PRESSURE`.

**Large levels.** A level whose whole bake is estimated over 240 s (the BSP
count times the last whole-BSP bake, 6 s before one is timed) is
`on_save`: edits only mark, and a save lets the work start. `lighting.bake.auto`
pins either mode.
