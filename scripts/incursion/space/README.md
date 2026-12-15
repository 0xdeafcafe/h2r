# Incursion spatial study

This offline model estimates the distribution of lateral clearance and local overhead cover at sampled collision surfaces. It uses scalar distances and a map-level faction label. It stores no mesh, coordinates, imagery or tag data.

## Sample with Studio

Use a clean private Studio session. Set `H2_EDITOR` to its matching editor binary, `SURVEY_SOCKET` to its socket and `H2_DISC` to the installed Halo 2 Xbox disc image. Start in the checkout root. Check that the session has no open or dirty documents and both collision methods are ready. The sampler opens each map in turn and closes the last map.

```sh
set -e
root=$PWD
work=$(mktemp -d "$TMPDIR/incursion-space.XXXXXXXX")
"$H2_EDITOR" call --socket "$SURVEY_SOCKET" session.status '{}' | jq -e 'all(.docs[]; .open==false and .dirty==false)'
"$H2_EDITOR" call --socket "$SURVEY_SOCKET" session.methods '{}' | jq -e 'any(.[]; .name=="collision.at" and .status=="ready") and any(.[]; .name=="collision.surfaces" and .status=="ready")'
"$H2_EDITOR" call --socket "$SURVEY_SOCKET" source.open "$(jq -nc --arg path "$H2_DISC" '{path:$path}')"
go run scripts/incursion/space/sample/main.go "$SURVEY_SOCKET" ascension midship headlong lockout waterworks zanzibar > "$work/space.jsonl"
```

Close the private server after sampling. Keep the same shell for training.

```sh
(cd "$work" && go run "$root/scripts/incursion/space/train.go")
(cd scripts/incursion/space && GO111MODULE=off go test ./...)
```

The trainer reads `space.jsonl` in its working directory and writes `space-profile.json` there. To replay a saved survey, use its directory as `work`.

## Measurements

The sampler pages through drawn collision surfaces across all BSPs. Eligible faces have at least 50% coverage, area at least 0.5 square world units and an upward normal within 30 degrees of vertical. The sampler visits larger faces first, skipping centres within 1.5 world units of a prior selection. It accepts up to 128 samples per map.

A downward ray from 0.6 world units above each candidate must confirm floor height within 0.025. A vertical ray starts 0.05 above the floor and includes that offset in ceiling height. Two side rays at 0.6 above the floor run perpendicular to the longest horizontally projected polygon edge. Samples require at least 1 unit overhead and 0.25 on either side. Each record identifies its map and collision surface. Distances are uncapped in the sample file. Null means the ray missed.

Training uses the nearer side hit and includes hits at exactly 16 world units. The same inclusive horizon defines overhead cover. More distant hits and misses share a category. The side axis depends on polygon winding and geometry. These rays can hit invisible boundaries. Large surfaces have priority and inaccessible rooftops may qualify. The sample does not establish route width, reachability or player behaviour.

## Interpretation

Ascension, Lockout and Waterworks represent Forerunner settings. Headlong and Zanzibar represent human settings. Midship alone represents Covenant architecture. Individual surfaces can differ from their map label. A single Covenant map cannot establish consistency across maps.

The network uses the faction label to predict a joint distribution over six clearance bins and two cover states. Within each bin, the fraction of predicted mass carrying a ceiling hit gives conditional cover probability. Zero-count bins require extrapolation.

Each validation fold withholds an entire map from the network and both baselines. Compare conditional cover Brier scores against the training hit rate and a clearance-only frequency. Lower scores are better. Maps have equal weight, and nearby samples are correlated. The saved weights come from a separate fit on all maps.

## Replay without the game

The included [survey](space.jsonl) stores the three distances, an identifier, map and context for each sample. Run from the checkout root to validate it and reproduce the map folds in a scratch directory.

```sh
root=$PWD
work=$(mktemp -d "$TMPDIR/incursion-space.XXXXXXXX")
jq -s -f scripts/incursion/space/check.jq scripts/incursion/space/space.jsonl
cp scripts/incursion/space/space.jsonl "$work/"
(cd "$work" && go run "$root/scripts/incursion/space/train.go")
```

## Two-sided clearance

The [local model](local/main.go) fits the probability of cover from the shorter and longer side rays. Sorting makes the result independent of left and right. Each distance saturates at 16 world units and uses a logarithmic scale. The model sees neither faction nor map identity. Each validation fold trains on the other maps, then compares predictions with the same nearest-side frequency baseline. The final fit uses every map.

With the scratch directory from the replay above, run the following to compare the exported weights, validation results and source hash.

```sh
(cd "$work" && go run "$root/scripts/incursion/space/local/main.go")
cmp "$work/local-profile.json" content/incursion/local-cover.json
```

The [Director](../../../docs/apps/studio/incursion-neural.md) uses the estimate as a small influence on whether to cover a passage. The connection between a local ceiling hit and a whole tunnel is a design choice. The survey contains no player decisions.

## Learn from distinct places

A Studio floor sample gives a location within a BSP. Several samples can describe nearly identical spaces. The [distinct sampler](distinct/main.go) recognises equal profiles at a quarter of a world unit, independent of which side is left. Side distances saturate at 16, and ceiling misses or more distant hits have a separate code. This is a geometric proxy. Two genuinely different rooms can have the same three readings.

The area labels describe the observations. Overhead means a ceiling hit within 16 world units. Confined means both sides hit within four units. One side means exactly one did. The six combinations are `overhead_confined`, `one_sided_overhang`, `overhead_open_sides`, `exposed_confined`, `exposed_one_side` and `exposed`. Neither these labels nor the faction tags enter the cover predictors.

Use four files in a survey directory.

| File | Meaning |
|---|---|
| `mp.jsonl` | Further multiplayer samples beyond the six in `space.jsonl` |
| `campaign.jsonl` | Campaign samples with BSP identifiers |
| `angles.jsonl` | [Eight opposing ray pairs](angles/README.md) per selected floor |
| `runs.jsonl` | [Ordered stations](runs/README.md) from both sides of covered stretches |

From the checkout root, provide the survey directory and a fresh output directory.

```sh
bash scripts/incursion/space/replay.sh "$RUSH_KEEP/corpus/segments" "$RUSH_KEEP/corpus/segment-replay"
```

The `within` fit removes repeated profiles on each map independently. The `global` fit also removes repeats across maps, rotating map priority. Since the fingerprint includes the ceiling target, global thinning couples the representation of one map to the others. Treat that fit as a sensitivity check. For model selection use the within-map fit on the unthinned held-out samples in `compare.json`, including both original and new map groups. Original samples are biased towards large floors.

The [angular model](angles/README.md) consumes each set of sixteen horizontal rays as one example. The [sequence model](sequence/README.md) predicts the next overhead measurement in either travel direction. All views and windows on the same map stay together for testing. Rays do not verify body clearance, pathfinding or artistic style. These study commands write separate profiles and never install weights.

For a new survey, [multiview](multiview/main.go) opens one map through Studio. Use a clean private session with the disc source open as above. Write each map to its own fresh files, then concatenate the primary rows for each group and the angular rows for all groups. The angular subset may include the original six maps. Keep the primary rows of those six out of `mp.jsonl`, since replay reads them directly from this directory.

```sh
go run scripts/incursion/space/multiview/main.go -socket "$SURVEY_SOCKET" -map 05a_deltaapproach -out "$work/delta.jsonl" -angles "$work/delta-angles.jsonl"
```

The replay groups Delta Halo and Regret as `delta_pair` before training. Their BSPs include matching surface measurements. Both missions stay on the same side of each split, with original names retained in `source_map`. Coverage counts for the trained models refer to validation groups, which can include two maps.
