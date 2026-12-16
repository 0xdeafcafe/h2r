# 2026-12-15: the import after `materials/` is removed

With `<data>/materials` removed, every multiplayer map of the start import
converted whole to get its texture pack back: about 45 s a map, 18 minutes
for the 23 maps, every tag reused. This is where that time goes, and what
[Packs alone](../import.md#packs-alone) and the job pool do about it.

## Run (before)

| | |
|---|---|
| binary | the installed `h2` of 2026-12-15 04:43 (converter `h3.260`): no sound or bitmap memo, no cast receipts, so its bitmaps, sounds and cast are dearer than master's |
| store | an APFS clone (`cp -c -R`) of the owner's `tags/` (all 29 Halo 3 maps imported under `h3.262`), no `materials/` or `lightmaps/` |
| whole | the three maps' lines dropped from `tags/halo3/sources.txt`, so they convert whole with every tag reused, as a map with no pack did |
| command | `h2 import halo3 disc/halo3.iso --data <scratch> --map guardian --map construct --map chill --no-h3x --verbose` |
| machine | M1 Max, 10 cores, 64 GB, load average 15 from other sessions' games and builds: absolute times are about twice an idle run's |

## Result (before)

guardian 182.3 s, construct 102.3 s, chill 100.3 s (`new 0, reused` 3267 to
3349 each); run total 720 s.

| Step (three maps) | s | What a map with only its pack gone needs of it |
|---|---|---|
| level (objects, shaders, scenario) | 169.2 | its object render methods only: recorded in `halo3/jobs` |
| sounds | 99.5 | none |
| bitmaps | 91.0 | none |
| structure BSPs | 14.9 | the water surfaces: `structure::convert`, on the job's worker |
| hud | 4.0 | none |
| shared campaign characters (once per run, no cast receipts in this binary) | 333.4 | none |
| lightmap bundles + texture packs, wall | 22.4 | all |
| lightmap bundles, summed over threads | 15.2 | all |
| texture packs, summed over threads | 43.1 | all |

The jobs are about 20 s of thread time a map; the tag steps they wait on
are about 125 s a map here (45 s on the owner's idle machine with the
memos). The jobs ran only after every map's tags, on up to four threads.

## What changed

| Cost | Cut by |
|---|---|
| a multiplayer map whose pack alone is gone converting whole | `h3_store_parts::PACKS`: the map runs its job alone (water, bundles, packs) from the map set and its `jobs` line; no bitmap, sound, HUD, string, structure tag or level step |
| jobs waiting for every map's tags | the job pool (`h1_import::workers::pool`): a map's job starts as its tags are done and runs alongside the next maps' |
| four job threads | up to eight, no more than one per core (`JOB_WORKERS`) |

A store imported before `halo3/jobs` existed has no line for its maps: the
first import after `materials/` goes converts them whole, as before, and
records the lines; from then on only the jobs run.

## After

Not measured: lanes do not build `h2` (the `lane-no-wait` hook refuses
`cargo build` and background commands). Expected from the numbers above:
per map, the map read, SHA-256 and resource index on the import thread
(about a second) and about 25 s of job thread time (20 s of bundles and
packs, the structure conversion for water), eight at a time: about a
minute of wall time for the 23 multiplayer maps on an idle machine, against
18 minutes.

Reproduce on master: clone a store whose maps carry `halo3/jobs` lines
(imported once on this branch), remove `materials/`, and run the command
above with `--verbose`; `import.log`'s `timing:` block has the steps.
