# Incursion surface study

The local Director proposes routes and tunnel sections. This separate experiment predicts finish proportions for a faction and setting. Only diagnostic predictions enter the place report. The live kit keeps its authored finishes.

## Replay the Halo 2 profile

The Director's Halo 2 report uses [halo2-surfaces.json](../../../content/incursion/halo2-surfaces.json). Its [numeric replay](halo2-cells.json) contains classified Halo 2 survey totals. Start in the checkout root.

```sh
root=$PWD
work=$(mktemp -d "$TMPDIR/incursion-halo2.XXXXXXXX")
(cd "$work" && go run "$root/scripts/incursion/surfaces/train.go" -game halo2 -replay "$root/scripts/incursion/surfaces/halo2-cells.json")
cmp "$work/profile.json" "$root/content/incursion/halo2-surfaces.json"
go test scripts/incursion/surfaces/train.go scripts/incursion/surfaces/train_test.go
```

## Fit six separate game and mode profiles

Set `full` to an absolute directory containing Studio surveys at `halo1/<map>.json`, `halo2/<map>.json` and `halo3/<map>.json`. Supply one inventory array per game alongside those directories, named `halo1-inventory.json`, `halo2-inventory.json` and `halo3-inventory.json`. Each entry identifies the exact map name returned by Studio, its mode (`sp` campaign or `mp` multiplayer) and a survey status.

```json
[{"map":"halo3_guardian","mode":"mp","status":"ok"}]
```

Run from the checkout root with Bash, jq and Go. Repeat the command as the inventories fill.

```sh
bash scripts/incursion/surfaces/fit-games.sh "$full"
```

Read `$full/surfaces/summary.json` for all six results. Each `surfaces/<game>/<mode>/` contains per-map `coverage.json`, normalized `game.jsonl`, replayable `cells.json`, fitted `profile.json` and `train.log`. Each invocation rebuilds these results from the inventories. The command exits nonzero after reporting incomplete coverage. Missing, invalid or refused surveys stay out of training even if an old file exists. Only `ok` entries qualify. Entries marked `nonplayable` are listed separately and excluded from the gameplay denominator. Duplicate map names, imported aliases in the same inventory and survey files absent from the inventory invalidate that game's input.

Set `"custom": true` on community maps such as Yoyorast Island v2. Both the summary and coverage reports list their count in `custom` and their names in `custom_maps`. They contribute no rows, holdout scores or expected surveys, regardless of survey status. Developer DLC remains eligible under the same rules as disc maps. The inventory's `source` field appears in map coverage so the included DLC can be checked.

Each fit and its training-mean baseline use only that game and mode. Mode-tagged version 3 replays require the matching `-game` and `-mode`. The driver verifies each replay byte for byte. It uses whole Studio surveys of the installed BSPs. Keep local box samples outside these inventories. Halo 3 conversion can cover only part of a campaign mission. Faction support requires a recognized token or one of the explicit context rules. No other game supplies missing examples or weights. A split can have complete surveys but no eligible examples, or a fit with no independent holdout. Check `available`, `support`, `test_game` and `unsupported_holdout_cells` separately from survey completeness.

For each faction and setting, `direct_context_groups` in the mode profile and summary counts training maps with at least one unambiguous setting hint. A `trained` cell has direct evidence. An `indirect_only` cell draws all its training mass from ambiguous rows split across both settings. It still receives a prediction and participates in the reported errors. Interpret those predictions as extrapolations. Held-out observations never count as training support. A `holdout_only` or `absent` cell has no prediction.

Campaign holdouts keep the linked Halo 2 missions below together. The same rule joins the Halo 1 return visits `a10/d40`, `a50/d20` and `b40/c40`. Halo 3 groups `040_voi`, `050_floodvoi` and `110_hc` together. The first two share Voi. Floodgate references shaders under Cortana's `110_hc` folder, and the [production notes](https://www.halopedia.org/Floodgate#Production_notes) describe shared design work on the ship sequence. This precaution makes no assumption that the shipped missions contain identical floor polygons.

Multiplayer maps remain individual units. The reported errors compare supported held-out map cells with the same split's training mean. They measure inferred finish proportions only.

```sh
bash scripts/incursion/surfaces/fit-games-test.sh
bash scripts/incursion/surfaces/normalize-test.sh
go test scripts/incursion/surfaces/train.go scripts/incursion/surfaces/train_test.go
```

## Fit separate games

Set `corpus` to a directory containing normalized `game.jsonl`. Each output directory receives its own version 2 numeric replay and report.

```sh
root=$PWD
out=$(mktemp -d "$TMPDIR/incursion-surfaces.XXXXXXXX")
for game in halo1 halo2 halo3
do
  mkdir "$out/$game"
  (cd "$out/$game" && go run "$root/scripts/incursion/surfaces/train.go" -game "$game" -corpus "$corpus" -save cells.json)
done
```

The game filter selects the exact `game` field before hashing, counting or fitting. The survey path must end in `<game>/<map>.json`. SHA-256 covers selected lines in source order with one LF terminator each. Concept notes are outside this material survey. Replays require the same game option and all groups must belong to that game.

The normalizer treats eight Halo 1 shader variants as Forerunner context evidence. B40 uses generator panels, exterior panels, exterior floor plate and narrow exterior strips. C20 uses two copper flat variants, copper generator panels and wide strips. Their names match families in the B30 survey, and both surveys also contain B30 shaders. The exact paths in `normalize.jq` keep cliff surfaces, generic lights and fungal effects unresolved. These context labels are estimates. Shared families across maps limit independence even with map holdouts. Halo 3 reports cover the converted BSP set, which can include only part of a mission.

[Halopedia’s Guardian map overview and lore](https://www.halopedia.org/Guardian_%28map%29#Universe_and_lore) place Forerunner structures among large trees. The Halo 3 Guardian survey uses that context only for named structural metals and architectural panels beginning with `guardian_` in the map's own shader folder. The allowlist in `normalize.jq` leaves trees, ground, lights and unlisted panels unresolved.

[Halopedia’s account of The Ark](https://www.halopedia.org/The_Ark_%28level%29) identifies `070_waste` and describes a Forerunner wall and facility amid the desert. Within that survey, the normalizer assigns Forerunner context to an exact list of local `070_waste` shaders for metals A through D and architectural panels, including column, floor, catwalk, alcove, wall and trim variants. This is a setting-based estimate. Terrain, lights and ambiguous shapes such as `waste_metal_finger` and `waste_metal_bowlspike` stay unresolved. Other folders receive no Ark context.

Halo 3 conversion can partition one shader across lighting charts. Within each map, the normalizer removes the final `@pageN`, `@vertex` or `@none` suffix defined in [the converter](../../../crates/games/h3-convert/src/shader.rs) and sums area, triangle count and area share by base shader. Each family contributes one observation. Separate settings on one map share ambiguous observations and cannot supply independent validation.

All Halo 3 surveys exclude decals and stains before labeling. A faction name on an overlay cannot identify the supporting surface. The [Halo 3 evidence table](halo3-context.md) gives the setting, source and permitted architectural matches for each playable map. Location-based attribution requires a local shader folder and a matching material family. Borrowed finishes need their own faction evidence. A shared map name such as Lockout cannot import a Halo 2 context label.

Run `bash scripts/incursion/surfaces/normalize-test.sh` to check exact path matches, nearby exclusions, game boundaries, Halo 3 survey scope and conservation of area across shader partitions using synthetic rows.

The split holds out whole maps within the selected game. The baseline uses the same training maps. The report counts unknown faction rows separately and omits them from the fit. Read `support` before using a profile. Only `trained` cells have predictions. A `holdout_only` or `absent` cell receives no prediction and contributes no score. The counts under `coverage` distinguish direct setting evidence from ambiguous mass. A null `test_game` means there was no supported holdout. With no eligible data the report has `available: false` and contains no model or predictions.

For `-game halo2 -mode sp`, shared locations and material libraries motivate
the same conservative holdout groups as the [route trainer](../space/composition/README.md).

| Family | Members |
|---|---|
| Cairo | `01a_tutorial`, `01b_spacestation` |
| Mombasa | `03a_oldmombasa`, `03b_newmombasa` |
| Gas mine | `04a_gasgiant`, `04b_floodlab` |
| Delta | `05a_deltaapproach`, `05b_deltatowers` |
| Sentinel wall | `06a_sentinelwalls`, `06b_floodzone` |
| High Charity | `00a_introduction`, `07a_highcharity`, `07b_forerunnership` |
| Control room | `08a_deltacliffs`, `08b_deltacontrol` |

With `-game halo2` and no mode, only the 01, 05, 06 and 07 pairs stay
together and the introduction remains independent. The report lists `split_units` in order of their first member in the seeded map ordering. With two or more units the first fifth, rounded up, goes into the holdout. Area totals, training weights and errors remain per map and setting for each faction.

## Replay the mixed-source study

Run from the checkout root with Go. The replay contains area sums, counts, source hashes and split groups. It contains no meshes, textures, artwork or note text.

```sh
root=$PWD
work=$(mktemp -d "$TMPDIR/incursion-replay.XXXXXXXX")
cd "$work"
go run "$root/scripts/incursion/surfaces/train.go" -replay "$root/scripts/incursion/surfaces/cells.json"
cmp profile.json "$root/content/incursion/surface-profiles.json"
```

## Collect a fresh sample

Use a private Studio agent server with no open documents. Set `H2_EDITOR` to its matching editor binary, `SURVEY_SOCKET` to its private socket and `H2_DISC` to the local game image. From the checkout root run `bash scripts/incursion/surfaces/survey-disc.sh "$RUSH_KEEP/surface-survey"`. Use a new directory for each run. Studio inspects each campaign and multiplayer BSP. Menu and shared stores are outside this survey. The normalizer rejects truncated material lists, failed sections and unbalanced area totals. It can also read existing Studio surveys in `surveys/halo1` when run separately.

The second input is optional. Place `concept.jsonl` beside `game.jsonl`. Each line holds a unique source observation with `id`, `source`, `text` and `faction`. Prefix the ID with `book-`, `h2-` or `h3-` to identify the source family. The text is a human or reviewer description. Retain the source URL for deduplication. Use `unknown` when attribution is uncertain. Derived encyclopedia summaries stay outside the fit.

Run `go run /path/to/train.go -save cells.json` in the input directory. Review `profile.json` before updating the embedded model. Test the trainer with `go test train.go train_test.go` from this folder.

## Interpret the results

The five inputs identify one of three factions and one of two settings. Ten hidden units feed four output probabilities. Metal, masonry, panel and light are coarse roles inferred from tokens. Terms in the full shader path can refer to a material family, location or effect. Faction attribution can come from the map context. Ambiguous setting labels split their mass evenly. A concept mention has no measured area.

Each eligible map or concept family contributes one distribution per supported faction and setting. The fit reserves whole maps and concept families. The evaluation compares mean absolute error per role with a single distribution averaged over training data. Lower is better. Inspect `test_game` and `test_concept` separately. Shared shaders can recur across maps. A score measures these inferred proportions only. It cannot establish architectural quality, visual fidelity or playable routes.
