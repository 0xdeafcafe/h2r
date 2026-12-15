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

[Halopedia’s Guardian map overview and lore](https://www.halopedia.org/Guardian_%28map%29#Universe_and_lore) place Forerunner structures among large trees. The Halo 3 Guardian survey uses that context only for named structural metals and architectural panels beginning with `guardian_` in the map's own shader folder. The allowlist in `normalize.jq` leaves shared stains, trees, ground, lights and unlisted panels unresolved. A faction name in a decal path does not identify the material beneath it.

Halo 3 conversion can partition one shader across lightmap pages and vertex lighting. Within each map, the normalizer removes the final `@pageN` or `@vertex` suffix and sums area, triangle count and area share by base shader. Each family contributes one observation. Guardian alone supports a descriptive Forerunner fit for one map. Its two settings share ambiguous observations. Neither setting supplies independent validation, and the report leaves both test scores null.

Run `bash scripts/incursion/surfaces/normalize-test.sh` to check exact path matches, nearby exclusions, game boundaries, Halo 3 survey scope and conservation of area across shader partitions using synthetic rows.

The split holds out whole maps within the selected game. The baseline uses the same training maps. The report counts unknown faction rows separately and omits them from the fit. Read `support` before using a profile. Only `trained` cells have predictions. A `holdout_only` or `absent` cell receives no prediction and contributes no score. The counts under `coverage` distinguish direct setting evidence from ambiguous mass. A null `test_game` means there was no supported holdout. With no eligible data the report has `available: false` and contains no model or predictions.

For `-game halo2`, missions that share or may share floor geometry stay together. The linked pairs are `01a_tutorial` and `01b_spacestation`, `05a_deltaapproach` and `05b_deltatowers`, `06a_sentinelwalls` and `06b_floodzone`, and `07a_highcharity` and `07b_forerunnership`. Each other map forms its own unit. The report lists `split_units` in order of their first member in the seeded map ordering. With two or more units the first fifth, rounded up, goes into the holdout. Area totals, training weights and errors remain per map and setting for each faction.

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
